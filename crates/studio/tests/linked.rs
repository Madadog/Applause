//! **Linked clips, and repeats pulled out of a clip's end**, by hand on the
//! timeline.

use applause_studio_shared as _;

mod song;

use egui::{vec2, Modifiers};
use song::*;

const CTRL_SHIFT: Modifiers = Modifiers { shift: true, ..Modifiers::COMMAND };

#[test]
fn the_end_of_a_clip_pulled_with_ctrl_lays_repeats_and_leaves_it_as_long_as_it_was() {
    let mut s = Song::new();
    let depth = s.depth();
    let end = s.at(BASS, 4.0) - vec2(2.0, 0.0);
    s.drag(end, s.at(BASS, 14.0), Modifiers::COMMAND);
    assert_eq!(s.spans(BASS), [(0.0, 4.0), (4.0, 4.0), (8.0, 4.0), (12.0, 2.0)]);
    assert_eq!(s.depth(), depth + 1);
    assert!(s.doc().linked(RIFF).is_empty(), "copies, each its own");
    assert_eq!(s.app().driver.edit.selection.clips().len(), 3, "what was laid is held");
    s.undo();
    assert_eq!(s.spans(BASS), [(0.0, 4.0)]);
}

#[test]
fn without_ctrl_the_same_drag_makes_the_clip_longer() {
    let mut s = Song::new();
    let end = s.at(BASS, 4.0) - vec2(2.0, 0.0);
    s.drag(end, s.at(BASS, 8.0), Modifiers::NONE);
    assert_eq!(s.spans(BASS), [(0.0, 8.0)]);
}

#[test]
fn a_recording_repeats_too() {
    let mut s = Song::new();
    let end = s.at(VOICE, 12.0) - vec2(2.0, -6.0);
    s.drag(end, s.at(VOICE, 18.0), Modifiers::COMMAND);
    assert_eq!(s.spans(VOICE), [(8.0, 4.0), (12.0, 4.0), (16.0, 2.0)]);
}

#[test]
fn with_shift_as_well_they_are_linked_and_change_together() {
    let mut s = Song::new();
    let end = s.at(BASS, 4.0) - vec2(2.0, 0.0);
    s.drag(end, s.at(BASS, 12.0), CTRL_SHIFT);
    let all = s.doc().linked(RIFF);
    assert_eq!(all.len(), 3);
    let last = all[2].1;
    s.select_notes(last);
    s.act("note.transpose-octave-up");
    for (_, clip) in &all {
        let pitches: Vec<u8> = s.clip(*clip).notes.iter().map(|n| n.pitch).collect();
        assert_eq!(pitches, [48, 48, 55, 53], "clip {clip}");
    }
    s.select(&[last]);
    s.act("clip.unlink");
    assert_eq!(s.doc().linked(RIFF).len(), 2);
}

#[test]
fn a_clip_dragged_with_ctrl_and_shift_leaves_a_linked_copy_also_on_another_track() {
    let mut s = Song::new();
    let from = s.at(BASS, 2.0);
    s.drag(from, s.at(BASS, 10.0), CTRL_SHIFT);
    assert_eq!(s.spans(BASS), [(0.0, 4.0), (8.0, 4.0)]);
    s.drag(from, s.at(KEYS, 22.0), CTRL_SHIFT);
    assert_eq!(s.spans(KEYS), [(0.0, 16.0), (20.0, 4.0)]);
    let all = s.doc().linked(RIFF);
    assert_eq!(all.iter().map(|(t, _)| *t).collect::<Vec<_>>(), [BASS, BASS, KEYS]);
}

#[test]
fn the_verbs_say_what_they_do() {
    let mut s = Song::new();
    s.select(&[RIFF]);
    s.act("clip.duplicate-linked");
    s.act("clip.duplicate-linked");
    assert_eq!(s.spans(BASS), [(0.0, 4.0), (4.0, 4.0), (8.0, 4.0)]);
    s.act("clip.select-linked");
    assert_eq!(s.app().driver.edit.selection.clips().len(), 3);
    // One that is cut goes its own way, and the others stay together.
    let last = s.doc().linked(RIFF)[2].1;
    s.select(&[last]);
    let half = s.at(BASS, 10.0);
    s.act("view.toggle-knife");
    s.click(half, egui::PointerButton::Primary, 1, Modifiers::NONE);
    assert_eq!(s.spans(BASS), [(0.0, 4.0), (4.0, 4.0), (8.0, 2.0), (10.0, 2.0)]);
    assert_eq!(s.doc().linked(RIFF).len(), 2);
    assert_eq!(s.clip(RIFF).notes.len(), 4);
}

/// With the tool for time a drag over a clip picks out the time there and leaves the clip,
/// Delete empties it, and a click puts the playhead there.
#[test]
fn time_is_picked_out_over_a_clip_and_deleted() {
    let mut s = Song::new();
    s.act("view.toggle-range");
    let was = s.spans(BASS);
    s.drag(s.at(BASS, 1.0), s.at(BASS, 3.0), Modifiers::NONE);
    assert_eq!(s.spans(BASS), was, "nothing is moved");
    s.act("edit.delete");
    assert_eq!(s.spans(BASS)[..2], [(0.0, 1.0), (3.0, 1.0)]);
    s.undo();
    s.act("edit.delete-time-here");
    assert_eq!(s.spans(BASS)[..2], [(0.0, 1.0), (1.0, 1.0)]);
    s.undo();
    s.click(s.at(BASS, 6.0), egui::PointerButton::Primary, 1, Modifiers::NONE);
    let head = s.h.state().session.transient().playhead.beats();
    assert!((head - 6.0).abs() < 0.1, "{head}");
    // Away again, and a drag moves the clip.
    s.act("view.toggle-range");
    s.drag(s.at(BASS, 2.0), s.at(BASS, 4.0), Modifiers::NONE);
    assert_ne!(s.spans(BASS), was);
}

#[test]
fn a_clip_is_repeated_up_to_the_songs_end_or_the_next_clip() {
    let mut s = Song::new();
    let depth = s.depth();
    s.select(&[RIFF]);
    s.act("clip.repeat-to-end");
    let all = s.spans(BASS);
    let end = |(from, long): (f64, f64)| from + long;
    let last = all.iter().copied().map(end).fold(0.0, f64::max);
    let song = [BASS, VOICE].iter().flat_map(|t| s.spans(*t)).map(end).fold(0.0, f64::max);
    assert!(all.len() > 2, "{all:?}");
    assert_eq!((last, s.depth()), (song, depth + 1), "{all:?}");
    // There is nowhere for it to go now.
    s.act("clip.repeat-to-end");
    assert_eq!(s.spans(BASS), all);
    s.undo();
    // With a clip further on, up to that one.
    s.select(&[RIFF]);
    let from = s.at(BASS, 10.0);
    s.drag(s.at(BASS, 2.0), from, egui::Modifiers { shift: true, ..Modifiers::NONE });
    let two = s.spans(BASS);
    assert_eq!(two.len(), 2, "{two:?}");
    s.select(&[RIFF]);
    s.act("clip.repeat-to-end");
    let all = s.spans(BASS);
    assert!(all.windows(2).all(|w| end(w[0]) == w[1].0), "{all:?}");
}
