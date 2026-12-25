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
