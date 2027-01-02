//! **The song's sections by hand**: dragged into another order, copied, and the
//! markers between them moved.

use applause_studio_shared as _;

mod song;

use applause_edit::ops::sections;
use egui_kittest::kittest::Queryable as _;
use egui::{pos2, vec2, Key, Modifiers, PointerButton, Pos2};
use song::*;

/// In the lane under the ruler, at a beat.
fn lane(s: &Song, beat: f64) -> Pos2 {
    pos2(s.x(beat), 61.0 + applause_studio::arrange::top_h(true, false, false) - 9.0)
}

fn names(s: &Song) -> Vec<(String, f64)> {
    sections::sections(s.doc()).into_iter().map(|p| (p.name, p.start.beats())).collect()
}

fn named(all: &[(&str, f64)]) -> Vec<(String, f64)> {
    all.iter().map(|(n, at)| (n.to_string(), *at)).collect()
}

/// What the history calls the last thing done.
fn last_step(s: &Song) -> String {
    let (states, now) = s.app().session.history().states();
    applause_edit::steps::what(states[now - 1].document, states[now].document)
}

#[test]
fn a_section_dragged_before_another_takes_what_is_in_it_along() {
    let mut s = Song::new();
    assert_eq!(names(&s), named(&[("Verse", 0.0), ("Chorus", 8.0)]), "nothing is after the End");
    let depth = s.depth();
    let from = lane(&s, 10.0);
    s.drag(from, lane(&s, 1.0), Modifiers::NONE);
    assert_eq!(names(&s), named(&[("Chorus", 0.0), ("Verse", 8.0)]));
    assert_eq!(s.spans(BASS), [(8.0, 4.0)]);
    assert_eq!(s.spans(VOICE), [(0.0, 4.0)]);
    assert_eq!(s.spans(KEYS), [(0.0, 8.0), (8.0, 8.0)], "cut where the two met");
    assert_eq!(s.depth(), depth + 1);
    assert_eq!(last_step(&s), "Sections put in another order");
    s.undo();
    assert_eq!(names(&s), named(&[("Verse", 0.0), ("Chorus", 8.0)]));
    assert_eq!(s.spans(KEYS), [(0.0, 16.0)]);
}

#[test]
fn let_go_of_where_it_is_or_given_up_it_stays() {
    let mut s = Song::new();
    let depth = s.depth();
    let from = lane(&s, 10.0);
    s.drag(from, lane(&s, 14.0), Modifiers::NONE);
    s.hold(from, lane(&s, 1.0));
    s.h.key_press(Key::Escape);
    s.h.step();
    s.let_go(lane(&s, 1.0));
    assert_eq!(s.depth(), depth);
}

#[test]
fn with_shift_a_copy_goes_there() {
    let mut s = Song::new();
    let from = lane(&s, 2.0);
    s.drag(from, lane(&s, 15.5), Modifiers::SHIFT);
    assert_eq!(names(&s), named(&[("Verse", 0.0), ("Chorus", 8.0), ("Verse", 16.0)]));
    assert_eq!(s.spans(BASS), [(0.0, 4.0), (16.0, 4.0)]);
}

#[test]
fn the_side_of_a_section_moves_only_the_marker() {
    let mut s = Song::new();
    let from = lane(&s, 8.0) + vec2(2.0, 0.0);
    s.drag(from, from + vec2(s.app().view.px_per_beat as f32 * 2.0, 0.0), Modifiers::NONE);
    assert_eq!(names(&s), named(&[("Verse", 0.0), ("Chorus", 10.0)]));
    assert_eq!(s.spans(VOICE), [(8.0, 4.0)]);
    // A marker after the end of the song is still there to be taken hold of.
    let from = lane(&s, 16.0) + vec2(3.0, 0.0);
    s.drag(from, from - vec2(s.app().view.px_per_beat as f32 * 2.0, 0.0), Modifiers::NONE);
    assert_eq!(names(&s), named(&[("Verse", 0.0), ("Chorus", 10.0), ("End", 14.0)]));
}

#[test]
fn a_double_click_selects_the_time_of_it_and_its_clips() {
    let mut s = Song::new();
    let at = lane(&s, 10.0);
    s.click(at, PointerButton::Primary, 2, Modifiers::NONE);
    let sel = &s.app().driver.edit.selection;
    assert_eq!(sel.span().map(|(a, b)| (a.beats(), b.beats())), Some((8.0, 16.0)));
    assert_eq!(sel.clips().len(), 1);
}

#[test]
fn the_verbs_move_it_one_further_each_time_and_take_it_out() {
    let mut s = Song::new();
    let at = lane(&s, 2.0);
    s.click(at, PointerButton::Primary, 1, Modifiers::NONE);
    s.act("section.duplicate");
    assert_eq!(last_step(&s), "Section added: Verse");
    assert_eq!(names(&s), named(&[("Verse", 0.0), ("Verse", 8.0), ("Chorus", 16.0)]));
    s.act("section.move-later");
    assert_eq!(names(&s), named(&[("Verse", 0.0), ("Chorus", 8.0), ("Verse", 16.0)]));
    s.act("section.move-later");
    assert_eq!(names(&s).len(), 3, "it is the last");
    s.act("section.move-earlier");
    s.act("section.move-earlier");
    s.act("section.delete");
    assert_eq!(last_step(&s), "Section taken out: Verse");
    assert_eq!(names(&s), named(&[("Verse", 0.0), ("Chorus", 8.0)]));
    s.act("section.loop");
    assert!(s.doc().loop_region.is_some());
}

#[test]
fn two_clicks_where_there_is_none_ask_for_a_name() {
    let mut s = Song::new();
    let at = lane(&s, 20.0) + vec2(40.0, 0.0);
    s.click(at, PointerButton::Primary, 2, Modifiers::NONE);
    assert!(s.app().palette.is_open());
}

#[test]
fn two_clicks_further_along_in_a_section_begin_another_there() {
    let mut s = Song::new();
    let at = lane(&s, 12.5);
    s.click(at, PointerButton::Primary, 2, Modifiers::NONE);
    assert!(s.app().palette.is_open());
    s.h.key_press(Key::Enter);
    s.h.run_steps(2);
    let starts: Vec<f64> = names(&s).into_iter().map(|n| n.1).collect();
    assert_eq!(starts, [0.0, 8.0, 12.0]);
}

#[test]
fn a_usual_name_is_pressed_instead_of_typed() {
    let mut s = Song::new();
    let at = lane(&s, 12.5);
    s.click(at, PointerButton::Primary, 2, Modifiers::NONE);
    s.h.get_by_label("Bridge").click();
    s.h.run_steps(3);
    assert!(!s.app().palette.is_open());
    assert_eq!(names(&s), named(&[("Verse", 0.0), ("Chorus", 8.0), ("Bridge", 12.0)]));
}

#[test]
fn two_clicks_before_the_first_section_ask_what_that_part_is_called() {
    let mut s = Song::new();
    let at = lane(&s, 2.0);
    s.click(at, PointerButton::Primary, 1, Modifiers::NONE);
    s.act("marker.remove-selected");
    let first = names(&s)[0].clone();
    assert_eq!((first.1, s.doc().markers.len()), (0.0, 2), "the verse has no name now");
    s.h.run_steps(40);
    let at = lane(&s, 1.0);
    s.click(at, PointerButton::Primary, 2, Modifiers::NONE);
    assert!(s.app().palette.is_open());
}

#[test]
fn a_loop_drawn_near_the_lines_of_bars_is_of_whole_bars() {
    let mut s = Song::new();
    s.h.state_mut().view.px_per_beat = 8.0;
    s.h.run_steps(2);
    // Three points off, where the grid has lines of its own in between.
    let (from, to) = (pos2(s.x(4.0) + 3.0, 69.0), pos2(s.x(12.0) - 3.0, 69.0));
    s.drag(from, to, Modifiers::ALT);
    assert_eq!(s.doc().loop_region.map(|(a, b)| (a.beats(), b.beats())), Some((4.0, 12.0)));
}
