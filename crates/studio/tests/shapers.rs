//! **The windows of the effects for notes**, the mixer with one in it, and the
//! list they are chosen from: by hand and as pictures.

mod rig;

use applause_studio_shared as _;

use applause_model::plugin::{BuiltinId, PluginSlot, ShaperId};
use applause_session::shapers::arpeggiator::param as a;
use applause_session::shapers::each::{chord as c, range as r, velocity as v};
use applause_studio::theme::Theme;
use applause_studio::Intent;
use egui::{pos2, Event, Modifiers, PointerButton, Pos2};
use egui_kittest::kittest::Queryable;

use rig::{Rig, CHORDS};

fn press(rig: &mut Rig, pos: Pos2, button: PointerButton, pressed: bool) {
    rig.h.event(Event::PointerMoved(pos));
    rig.h.step();
    rig.h.event(Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers: Modifiers::NONE,
    });
    rig.h.step();
}

fn click(rig: &mut Rig, pos: Pos2, button: PointerButton) {
    press(rig, pos, button, true);
    press(rig, pos, button, false);
    rig.h.run_steps(2);
}

fn named(rig: &Rig, name: &str) -> egui::Rect {
    rig.h.get_by_label(name).rect()
}

fn set(rig: &Rig, param: u32) -> Option<f64> {
    let doc = rig.h.state().session.document();
    let params = &doc.processor(rig.processor).unwrap().params;
    params.iter().find(|p| p.0 == param).map(|p| p.1)
}

#[test]
fn the_six_of_them_at_work() {
    let mut seen = egui_kittest::SnapshotResults::new();
    let rhythm: Vec<_> = [100.0, 0.0, 60.0, 80.0, 0.0, 100.0, 40.0, 70.0]
        .into_iter()
        .enumerate()
        .map(|(k, v)| (a::STEP + k as u32, v))
        .collect();
    for (id, name, sets) in [
        (ShaperId::Arpeggiator, "arpeggiator", rhythm),
        (ShaperId::Chord, "chord", vec![(c::STRUM, 40.0)]),
        (ShaperId::Scale, "scale", vec![(0, 9.0), (1, 2.0)]),
        (ShaperId::NoteEcho, "note-echo", vec![(3, 7.0), (1, 5.0)]),
        (
            ShaperId::Velocity,
            "velocity",
            vec![(v::CURVE, 40.0), (v::SPREAD, 20.0)],
        ),
        (
            ShaperId::KeyRange,
            "key-range",
            vec![(r::LOWEST, 60.0), (r::HIGHEST, 84.0)],
        ),
    ] {
        let mut rig = Rig::new(CHORDS, BuiltinId::Shaper(id), &sets, Theme::Dark);
        rig.play(1.0);
        rig.picture();
        seen.add(rig.h.try_snapshot(format!("face-{name}")));
    }
}

#[test]
fn a_rhythm_is_drawn_and_a_step_taken_out() {
    let id = BuiltinId::Shaper(ShaperId::Arpeggiator);
    let mut rig = Rig::new(CHORDS, id, &[], Theme::Dark);
    let grid = named(&rig, "The rhythm");
    let at = |k: f32, y: f32| pos2(grid.min.x + grid.width() * (k + 0.5) / 8.0, y);
    click(&mut rig, at(3.0, grid.center().y), PointerButton::Secondary);
    assert_eq!(set(&rig, a::STEP + 3), Some(0.0));
    // Drawn along the middle, in one thing to undo.
    let mid = grid.center().y;
    press(&mut rig, at(0.0, mid), PointerButton::Primary, true);
    rig.h.event(Event::PointerMoved(at(2.0, mid)));
    rig.h.step();
    press(&mut rig, at(2.0, mid), PointerButton::Primary, false);
    for k in 0..3 {
        let v = set(&rig, a::STEP + k).expect("it was drawn on");
        assert!((40.0..60.0).contains(&v), "step {k} is at {v}");
    }
    rig.h.state_mut().dispatch(vec![Intent::act("edit.undo")]);
    assert_eq!(set(&rig, a::STEP), None);
    assert_eq!(set(&rig, a::STEP + 3), Some(0.0));
}

#[test]
fn a_chord_has_a_button_and_a_range_is_dragged_along_the_keys() {
    let id = BuiltinId::Shaper(ShaperId::Chord);
    let mut rig = Rig::new(CHORDS, id, &[], Theme::Dark);
    let at = named(&rig, "Chord: Min 7").center();
    click(&mut rig, at, PointerButton::Primary);
    let notes = [0, 1, 2].map(|k| set(&rig, c::NOTE + k));
    assert_eq!(notes, [Some(3.0), Some(7.0), Some(10.0)]);
    let at = named(&rig, "The one that belongs in the key").center();
    click(&mut rig, at, PointerButton::Primary);
    let notes = [0, 1, 2].map(|k| set(&rig, c::NOTE + k));
    assert_eq!(notes, [Some(2.0), Some(4.0), Some(0.0)]);

    let id = BuiltinId::Shaper(ShaperId::KeyRange);
    let mut rig = Rig::new(CHORDS, id, &[], Theme::Dark);
    let keys = named(&rig, "What is held and what is played");
    let at = |part: f32| pos2(keys.min.x + keys.width() * part, keys.max.y - 4.0);
    press(&mut rig, at(0.75), PointerButton::Primary, true);
    rig.h.event(Event::PointerMoved(at(0.5)));
    rig.h.step();
    press(&mut rig, at(0.25), PointerButton::Primary, false);
    let (low, high) = (
        set(&rig, r::LOWEST).unwrap(),
        set(&rig, r::HIGHEST).unwrap(),
    );
    assert!(
        (40.0..46.0).contains(&low) && (83.0..90.0).contains(&high),
        "{low} to {high}"
    );
}

#[test]
fn it_is_drawn_over_the_instrument_and_chosen_from_a_list_of_its_own() {
    let mut seen = egui_kittest::SnapshotResults::new();
    let id = BuiltinId::Shaper(ShaperId::Arpeggiator);
    let mut rig = Rig::new(CHORDS, id, &[], Theme::Dark);
    let app = rig.h.state_mut();
    app.mixer = true;
    let doc = app.session.document();
    let order: Vec<_> = (doc.track(CHORDS).unwrap().chain())
        .map(|(slot, _)| slot)
        .collect();
    assert!(matches!(order[0], PluginSlot::Fx(_)));
    assert_eq!(order[1], PluginSlot::Instrument);
    rig.h.run_steps(3);
    seen.add(rig.h.try_snapshot("note-effect-in-the-mixer"));

    let app = rig.h.state_mut();
    app.dispatch(vec![Intent::FillNotes(CHORDS)]);
    rig.h.run_steps(3);
    assert!(rig.h.query_by_label("Reverb").is_none());
    seen.add(rig.h.try_snapshot("note-effect-list"));
    click_label(&mut rig, "Scale");
    let doc = rig.h.state().session.document();
    let last = doc.track(CHORDS).unwrap().fx.last().unwrap();
    assert!(last.plugin.shapes_notes());
}

fn click_label(rig: &mut Rig, name: &str) {
    let at = named(rig, name).center();
    click(rig, at, PointerButton::Primary);
}
