//! **Shift picks everything in between**: tracks by their headers, their rows
//! and their strips, clips across tracks, and the arrow keys.

use applause_studio_shared as _;

use applause_model::clip::ClipCommand;
use applause_model::ids::{ClipId, TrackId};
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::Command;
use applause_studio::App;
use applause_time::MusicalTime;
use egui::{pos2, Key, Modifiers, PointerButton, Pos2, Rect};
use egui_kittest::{kittest::Queryable, Harness};

const BAR: MusicalTime = MusicalTime(MusicalTime::BEAT.0 * 4);

/// Five tracks, "T1" to "T5", with a clip in each of the first two bars: 11 and
/// 12 on the first, and so on.
fn song(mixer: bool) -> Harness<'static, App> {
    let mut a = App::new();
    a.mixer = mixer;
    let mut cmds: Vec<Command> = Vec::new();
    for t in 1..=5u64 {
        let (id, kind, name) = (TrackId(t), TrackKind::Midi, format!("T{t}"));
        cmds.push(TrackCommand::Add { id, kind, name }.into());
        for b in 1..=2u64 {
            cmds.push(
                ClipCommand::AddMidi {
                    track: id,
                    clip: ClipId(t * 10 + b),
                    start: MusicalTime(BAR.0 * (b as i64 - 1)),
                    len: BAR,
                }
                .into(),
            );
        }
    }
    a.session.edit_all(cmds);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 900.0))
        .build_ui_state(|ui, app: &mut App| app.frame(ui), a);
    applause_studio::app::setup(&h.ctx);
    h.run();
    h
}

fn click(h: &mut Harness<'static, App>, at: Pos2, modifiers: Modifiers) {
    h.hover_at(at);
    h.step();
    h.input_mut().modifiers = modifiers;
    for pressed in [true, false] {
        h.input_mut().events.push(egui::Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers,
        });
    }
    h.step();
    h.input_mut().modifiers = Modifiers::NONE;
    h.run();
}

fn header(h: &Harness<'static, App>, t: u64) -> Rect {
    h.get_by_label(&format!("Track T{t}")).rect()
}

fn tracks(h: &Harness<'static, App>) -> Vec<u64> {
    let sel = &h.state().driver.edit.selection;
    sel.tracks().sorted().map(|t| t.0).collect()
}

fn clips(h: &Harness<'static, App>) -> Vec<u64> {
    let sel = &h.state().driver.edit.selection;
    sel.clips().sorted().map(|c| c.0).collect()
}

const BOTH: Modifiers = Modifiers {
    shift: true,
    ..Modifiers::COMMAND
};

#[test]
fn shift_on_a_header_selects_up_to_it() {
    let mut h = song(false);
    let on = |h: &Harness<'static, App>, t| header(h, t).right_top() + egui::vec2(-60.0, 8.0);
    let at = on(&h, 2);
    click(&mut h, at, Modifiers::NONE);
    assert_eq!(tracks(&h), [2]);
    let at = on(&h, 4);
    click(&mut h, at, Modifiers::SHIFT);
    assert_eq!(tracks(&h), [2, 3, 4]);
    let at = on(&h, 1);
    click(&mut h, at, Modifiers::SHIFT);
    assert_eq!(tracks(&h), [1, 2], "from the same track as before");
    let at = on(&h, 4);
    click(&mut h, at, Modifiers::COMMAND);
    let at = on(&h, 5);
    click(&mut h, at, BOTH);
    assert_eq!(tracks(&h), [1, 2, 4, 5]);

    // And a verb is for all of them.
    h.state_mut().dispatch(vec![applause_studio::Intent::act(
        "track.toggle-mute-selected",
    )]);
    h.run();
    let muted = |h: &Harness<'static, App>| -> Vec<bool> {
        let doc = h.state().session.document();
        doc.tracks.iter().map(|t| t.mute).collect()
    };
    assert_eq!(muted(&h), [true, true, false, true, true]);
}

#[test]
fn shift_on_a_strip_does_the_same() {
    let mut h = song(true);
    let strip =
        |h: &Harness<'static, App>, t: u64| h.get_by_label(&format!("Strip T{t}")).rect().center();
    let at = strip(&h, 5);
    click(&mut h, at, Modifiers::NONE);
    let at = strip(&h, 3);
    click(&mut h, at, Modifiers::SHIFT);
    assert_eq!(tracks(&h), [3, 4, 5]);
}

#[test]
fn shift_on_the_timeline_selects_clips_across_tracks() {
    let mut h = song(false);
    let on = |h: &Harness<'static, App>, t: u64, beat: f64| {
        let r = header(h, t);
        let x = h.state().view.x_of(MusicalTime::from_beats(beat));
        pos2(r.max.x + 2.0 + x, r.center().y)
    };
    let at = on(&h, 2, 1.0);
    click(&mut h, at, Modifiers::NONE);
    assert_eq!(clips(&h), [21]);
    let at = on(&h, 4, 1.0);
    click(&mut h, at, Modifiers::SHIFT);
    assert_eq!(clips(&h), [21, 31, 41]);
    assert_eq!(tracks(&h), [2, 3, 4]);
    let at = on(&h, 1, 6.0);
    click(&mut h, at, Modifiers::SHIFT);
    assert_eq!(clips(&h), [11, 12, 21, 22]);

    // Where there is no clip it is the tracks that are meant.
    let at = on(&h, 3, 13.0);
    click(&mut h, at, Modifiers::SHIFT);
    assert_eq!(tracks(&h), [2, 3]);
}

#[test]
fn a_rubber_band_with_shift_adds_to_what_there_was() {
    for (held, want) in [
        (Modifiers::NONE, vec![32]),
        (Modifiers::SHIFT, vec![11, 32]),
    ] {
        let mut h = song(false);
        let on = |h: &Harness<'static, App>, t: u64, beat: f64| {
            let r = header(h, t);
            let x = h.state().view.x_of(MusicalTime::from_beats(beat));
            pos2(r.max.x + 2.0 + x, r.center().y)
        };
        let at = on(&h, 1, 1.0);
        click(&mut h, at, Modifiers::NONE);
        // From the empty bars after the clips of the third track back into the
        // last of them.
        let (from, to) = (on(&h, 3, 11.0), on(&h, 3, 7.0));
        h.hover_at(from);
        h.step();
        h.input_mut().modifiers = held;
        h.drag_at(from);
        h.step();
        for at in [from + (to - from) * 0.5, to] {
            h.hover_at(at);
            h.step();
        }
        h.drop_at(to);
        h.step();
        h.input_mut().modifiers = Modifiers::NONE;
        h.run();
        assert_eq!(clips(&h), want, "{held:?}");
    }
}

#[test]
fn shift_and_the_arrows_draw_the_selection_out() {
    let mut h = song(false);
    let at = header(&h, 2).right_top() + egui::vec2(-60.0, 8.0);
    click(&mut h, at, Modifiers::NONE);
    h.key_press(Key::ArrowDown);
    h.run();
    assert_eq!(tracks(&h), [3]);
    h.key_press_modifiers(Modifiers::SHIFT, Key::ArrowDown);
    h.run();
    h.key_press_modifiers(Modifiers::SHIFT, Key::ArrowDown);
    h.run();
    assert_eq!(tracks(&h), [3, 4, 5]);
    h.key_press_modifiers(Modifiers::SHIFT, Key::ArrowUp);
    h.run();
    assert_eq!(tracks(&h), [3, 4]);
}

// ---------------------------------------------------------------------------
// A stretch of time
// ---------------------------------------------------------------------------

/// Where a beat is on a track's row.
fn on(h: &Harness<'static, App>, t: u64, beat: f64) -> Pos2 {
    let r = header(h, t);
    let x = h.state().view.x_of(MusicalTime::from_beats(beat));
    pos2(r.max.x + 2.0 + x, r.center().y)
}

fn band(h: &mut Harness<'static, App>, from: Pos2, to: Pos2, held: Modifiers) {
    h.hover_at(from);
    h.step();
    h.input_mut().modifiers = held;
    h.drag_at(from);
    h.step();
    for at in [from + (to - from) * 0.5, to] {
        h.hover_at(at);
        h.step();
    }
    h.drop_at(to);
    h.step();
    h.input_mut().modifiers = Modifiers::NONE;
    h.run();
}

fn right_click(h: &mut Harness<'static, App>, at: Pos2) {
    h.hover_at(at);
    h.step();
    for pressed in [true, false] {
        h.input_mut().events.push(egui::Event::PointerButton {
            pos: at,
            button: PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    h.step();
    h.run();
}

/// The selected stretch, in beats.
fn stretch(h: &Harness<'static, App>) -> Option<(f64, f64)> {
    let beats = |t: MusicalTime| t.0 as f64 / MusicalTime::BEAT.0 as f64;
    let span = h.state().driver.edit.selection.span();
    span.map(|(a, b)| (beats(a), beats(b)))
}

/// Where the clips of a track begin, in bars from 0, in order.
fn starts(h: &Harness<'static, App>, t: u64) -> Vec<f64> {
    let doc = h.state().session.document();
    let clips = &doc.track(TrackId(t)).expect("the track").clips;
    let mut v: Vec<f64> = (clips.iter())
        .map(|c| c.start.0 as f64 / BAR.0 as f64)
        .collect();
    v.sort_by(f64::total_cmp);
    v
}

#[test]
fn a_rubber_band_picks_out_the_time_it_went_over_on_the_grid() {
    let mut h = song(false);
    // From nothing after the clips back into the second bar.
    let (from, to) = (on(&h, 2, 12.04), on(&h, 3, 3.96));
    band(&mut h, from, to, Modifiers::NONE);
    assert_eq!(stretch(&h), Some((4.0, 12.0)));
    assert_eq!(tracks(&h), [2, 3]);

    // Alt lets the ends go free.
    band(&mut h, from, to, Modifiers::ALT);
    let (a, b) = stretch(&h).expect("a stretch");
    assert!((a - 3.96).abs() < 0.05 && a != 4.0, "{a}");
    assert!((b - 12.04).abs() < 0.05 && b != 12.0, "{b}");

    // Shift draws it out, and does not shrink it.
    let (from, to) = (on(&h, 4, 15.0), on(&h, 4, 13.0));
    band(&mut h, from, to, Modifiers::SHIFT);
    let (a, b) = stretch(&h).expect("a stretch");
    assert!((a - 3.96).abs() < 0.05 && b == 15.0, "{a} {b}");

    // A clip picked by itself puts it away, and so does nothing at all.
    let at = on(&h, 2, 1.0);
    click(&mut h, at, Modifiers::NONE);
    assert_eq!(stretch(&h), None);
    let (from, to) = (on(&h, 2, 12.0), on(&h, 3, 9.0));
    band(&mut h, from, to, Modifiers::NONE);
    assert!(stretch(&h).is_some());
    let at = on(&h, 5, 14.0);
    click(&mut h, at, Modifiers::NONE);
    assert_eq!(stretch(&h), None);
}

#[test]
fn time_is_repeated_opened_up_and_cut_out_from_the_menu_on_the_stretch() {
    for (row, want) in [
        // Bar 3 was empty, and so is what follows its second time.
        ("Repeat Time", vec![0.0, 1.0, 3.0]),
        ("Insert Silence", vec![0.0, 3.0]),
        ("Delete Time", vec![0.0]),
    ] {
        let mut h = song(false);
        let before = h.state().session.document().clone();
        let depth = h.state().session.history().depth().0;
        // Bars 2 and 3 of the third track: a clip and an empty bar.
        let (from, to) = (on(&h, 3, 12.0), on(&h, 3, 4.0));
        band(&mut h, from, to, Modifiers::NONE);
        assert_eq!(stretch(&h), Some((4.0, 12.0)));
        let at = on(&h, 3, 10.0);
        right_click(&mut h, at);
        h.get_by_label("Selected: bar 2 to bar 4");
        h.get_by_label(row).click();
        h.run();
        assert_eq!(starts(&h, 3), want, "{row}: the track it was dragged over");
        assert_eq!(starts(&h, 5), want, "{row}: and every other");
        assert_eq!(h.state().session.history().depth().0, depth + 1, "{row}: one step");
        h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
        h.run();
        assert_eq!(*h.state().session.document(), before, "{row}: undone");
    }
}

#[test]
fn the_key_for_repeating_time_again_is_a_third_time() {
    let mut h = song(false);
    let (from, to) = (on(&h, 1, 8.0), on(&h, 1, 12.0));
    band(&mut h, from, to, Modifiers::NONE);
    assert_eq!(stretch(&h), Some((8.0, 12.0)));
    // Now the bar with a clip in it.
    let (from, to) = (on(&h, 1, 8.02), on(&h, 1, 4.0));
    band(&mut h, from, to, Modifiers::NONE);
    for (n, at) in [(3, 8.0), (4, 12.0)] {
        h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::D);
        h.run();
        assert_eq!(starts(&h, 1).len(), n);
        assert_eq!(starts(&h, 4).len(), n);
        assert_eq!(stretch(&h), Some((at, at + 4.0)));
    }
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::Delete);
    h.run();
    assert_eq!(starts(&h, 1).len(), 3);
    assert_eq!(stretch(&h), None);
}

#[test]
fn the_stretch_goes_along_with_the_clips_it_was_picked_out_with() {
    let mut h = song(false);
    let (from, to) = (on(&h, 2, 8.02), on(&h, 2, 4.0));
    band(&mut h, from, to, Modifiers::NONE);
    assert_eq!(stretch(&h), Some((4.0, 8.0)));
    let (from, to) = (on(&h, 2, 5.0), on(&h, 2, 9.0));
    band(&mut h, from, to, Modifiers::NONE);
    assert_eq!(starts(&h, 2), [0.0, 2.0], "it was a clip that was dragged");
    assert_eq!(stretch(&h), Some((8.0, 12.0)));
    let step = h.state().driver.edit.snap.grid.0 as f64 / MusicalTime::BEAT.0 as f64;
    h.key_press(Key::ArrowLeft);
    h.run();
    assert_eq!(stretch(&h), Some((8.0 - step, 12.0 - step)));
}

#[test]
fn the_ruler_offers_the_loops_time_when_no_stretch_is_selected() {
    let mut h = song(false);
    let (start, end) = (MusicalTime(BAR.0), MusicalTime(BAR.0 * 2));
    h.state_mut()
        .session
        .edit(applause_model::transport::TransportCommand::SetLoop { start, end });
    h.run();
    let row = header(&h, 1);
    let ruler = pos2(on(&h, 1, 2.0).x, row.min.y);
    // The strip above the lanes over the first track: up until it answers.
    let mut found = false;
    for up in (8..120).step_by(8) {
        right_click(&mut h, ruler - egui::vec2(0.0, up as f32));
        if h.query_by_label("Loop: bar 2 to bar 3").is_some() {
            found = true;
            break;
        }
        h.key_press(Key::Escape);
        h.run();
    }
    assert!(found, "the ruler's menu says what the loop is");
    assert!(h.query_by_label("Split at the Selection's Ends").is_none());
    h.get_by_label("Repeat Time").click();
    h.run();
    assert_eq!(starts(&h, 2), [0.0, 1.0, 2.0]);
    let doc = h.state().session.document();
    assert_eq!(doc.loop_region, Some((start, end)), "the loop stays on the first time");
}
