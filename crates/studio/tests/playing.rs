//! **Notes played on the computer's keyboard**, and a tempo tapped.

mod rig;

use applause_studio_shared as _;

use applause_model::clip::ClipCommand;
use applause_model::plugin::BuiltinId;
use applause_model::transport::TransientCommand;
use applause_studio::theme::Theme;
use applause_studio::Intent;
use egui_kittest::kittest::Queryable;
use egui::{Key, Modifiers};

use rig::{Rig, CHORDS};

fn rig() -> Rig {
    let mut rig = Rig::playing(CHORDS, BuiltinId::PolySynth, &[], Theme::Dark);
    rig.h.state_mut().dispatch(vec![Intent::act("view.toggle-keyboard")]);
    rig.h.run_steps(3);
    rig
}

#[test]
fn letters_are_keys_of_a_piano_until_it_is_switched_off() {
    let mut rig = rig();
    let entries = rig.h.state().session.history().depth();
    rig.h.key_down(Key::Z);
    rig.h.key_down(Key::C);
    rig.h.run_steps(2);
    assert_eq!(rig.h.state().playing.down(), [60, 64]);

    // The octave of a key that is down is not changed under it.
    rig.h.key_press(Key::CloseBracket);
    rig.h.run_steps(2);
    rig.h.key_down(Key::B);
    rig.h.run_steps(2);
    assert_eq!(rig.h.state().playing.down(), [60, 64, 79]);
    rig.h.key_up(Key::Z);
    rig.h.key_up(Key::C);
    rig.h.run_steps(2);
    assert_eq!(rig.h.state().playing.down(), [79]);

    rig.h.key_press(Key::Minus);
    rig.h.run_steps(2);
    assert!(rig.h.state().playing.velocity < 100, "softer");
    assert_eq!(rig.h.state().session.history().depth(), entries, "none of it was a shortcut");

    // Held down while it is switched off: let go of all the same.
    rig.h.key_press_modifiers(Modifiers::COMMAND, Key::K);
    rig.h.run_steps(2);
    assert!(!rig.h.state().playing.on);
    assert!(rig.h.state().playing.down().is_empty());
}

#[test]
fn the_upper_rows_are_an_octave_over_the_lower_and_where_they_meet_one_note_is_one() {
    let mut rig = rig();
    for (key, pitch) in [(Key::S, 61), (Key::M, 71), (Key::Q, 72), (Key::Num2, 73), (Key::U, 83), (Key::P, 88)] {
        rig.h.key_down(key);
        rig.h.run_steps(2);
        assert_eq!(rig.h.state().playing.down(), [pitch], "{key:?}");
        rig.h.key_up(key);
        rig.h.run_steps(2);
    }
    // The comma goes on past M, to the note Q is.
    rig.h.key_down(Key::Comma);
    rig.h.key_down(Key::Q);
    rig.h.run_steps(2);
    rig.h.key_up(Key::Q);
    rig.h.run_steps(2);
    assert_eq!(rig.h.state().playing.down(), [72], "one of the two still holds it");
}

#[test]
fn the_toolbars_switch_turns_it_on_and_its_menu_moves_the_octave() {
    let mut rig = rig();
    let app = rig.h.state_mut();
    app.dispatch(vec![Intent::act("view.toggle-keyboard")]);
    let track = app.session.document().tracks[0].id;
    app.driver.edit.selection.select_track(track);
    rig.h.run_steps(3);
    assert!(!rig.h.state().playing.on);
    rig.h.get_by_label("Play on the computer keyboard").click();
    rig.h.run_steps(3);
    assert!(rig.h.state().playing.on);
    rig.h.get_by_label("Play on the computer keyboard").hover();
    rig.h.run_steps(8);
    rig.h.snapshot("computer-keyboard");
    rig.h.get_by_label("Play on the computer keyboard").click_secondary();
    rig.h.run_steps(3);
    for _ in 0..2 {
        rig.h.get_by_label("Higher octave").click();
        rig.h.run_steps(3);
    }
    rig.h.get_by_label("Lower velocity").click();
    rig.h.run_steps(3);
    rig.h.get_by_label("The Z key is C6");
    assert_eq!((rig.h.state().playing.octave, rig.h.state().playing.velocity), (6, 95));
    rig.h.snapshot("computer-keyboard-menu");
}

#[test]
fn what_is_no_key_of_the_piano_is_a_shortcut_still_and_a_name_can_be_typed() {
    let mut rig = rig();
    rig.h.key_press(Key::Space);
    rig.h.run_steps(2);
    assert!(rig.h.state().session.transient().playing);
    rig.h.key_down(Key::X);
    rig.h.run_steps(2);
    assert_eq!(rig.h.state().playing.down(), [62]);
    // The palette takes the keyboard, and with it the note.
    rig.h.key_press_modifiers(Modifiers::COMMAND, Key::P);
    rig.h.run_steps(3);
    assert!(rig.h.state().playing.down().is_empty());
}

#[test]
fn what_is_typed_is_recorded_on_the_selected_track() {
    let mut rig = rig();
    let track = rig.h.state().session.document().tracks[0].id;
    let notes = |rig: &Rig| {
        let doc = rig.h.state().session.document();
        let clips = &doc.track(track).unwrap().clips;
        let struck = |v: f32| (v - 100.0 / 127.0).abs() < 1e-3;
        let notes = clips.iter().flat_map(|c| &c.notes);
        notes.filter(|n| n.pitch == 72 && struck(n.velocity)).count()
    };
    assert_eq!(notes(&rig), 0);
    rig.h.state_mut().driver.edit.selection.select_track(track);
    rig.h.state_mut().dispatch(vec![
        // No track is armed, and so it arms this one.
        Intent::act("transport.record"),
        Intent::Live(TransientCommand::Play),
    ]);
    assert_eq!(rig.h.state().capture_warning(), None, "these keys are as good as a port");
    rig.play(0.3);
    rig.h.key_down(Key::Q);
    rig.play(0.3);
    rig.h.key_up(Key::Q);
    rig.play(0.3);
    rig.h.state_mut().dispatch(vec![Intent::act("transport.record")]);
    rig.play(0.2);
    assert_eq!(notes(&rig), 1);
}

/// A note played and recorded on the first track, and the song stopped.
fn take(rig: &mut Rig) {
    let track = rig.h.state().session.document().tracks[0].id;
    rig.h.state_mut().driver.edit.selection.select_track(track);
    rig.h.state_mut().dispatch(vec![
        Intent::act("transport.record"),
        Intent::Live(TransientCommand::Play),
    ]);
    rig.play(0.2);
    rig.h.key_down(Key::Q);
    rig.play(0.2);
    rig.h.key_up(Key::Q);
    rig.play(0.2);
    rig.h.state_mut().dispatch(vec![Intent::act("transport.stop")]);
    rig.run(0.1);
}

#[test]
fn stopping_switches_record_off_and_says_what_was_recorded() {
    let mut rig = rig();
    // On a track with nothing on it, or it would be a take of what is there.
    let app = rig.h.state_mut();
    let track = app.session.document().tracks[0].clone();
    for clip in &track.clips {
        app.session.edit(ClipCommand::Remove { track: track.id, clip: clip.id });
    }
    take(&mut rig);
    let app = rig.h.state();
    assert!(!app.session.transient().recording, "the next Play is to listen");
    let said = format!("Recorded 1 note on {}: press Play to listen", track.name);
    assert_eq!(app.status, said);
    assert!(app.driver.edit.selection.clip().is_some(), "what was recorded is in hand");
}

#[test]
fn record_stays_on_for_whoever_wants_take_after_take() {
    let mut rig = rig();
    rig.h.state_mut().dispatch(vec![Intent::act("transport.keep-record-on")]);
    take(&mut rig);
    assert!(rig.h.state().session.transient().recording);
}

#[test]
fn a_tapped_tempo_is_one_step_back() {
    let mut rig = Rig::playing(CHORDS, BuiltinId::PolySynth, &[], Theme::Dark);
    let entries = rig.h.state().session.history().depth().0;
    let was = rig.h.state().session.document().tempo.bpm_at_tick(Default::default());
    // A frame here is a quarter of a second.
    for _ in 0..5 {
        rig.h.key_press_modifiers(Modifiers::SHIFT, Key::T);
        rig.h.run_steps(2);
    }
    let bpm = |rig: &Rig| rig.h.state().session.document().tempo.bpm_at_tick(Default::default());
    assert_ne!(bpm(&rig), was);
    assert_eq!(rig.h.state().session.history().depth().0, entries + 1);
    rig.h.state_mut().dispatch(vec![Intent::act("edit.undo")]);
    assert_eq!(bpm(&rig), was);
}
