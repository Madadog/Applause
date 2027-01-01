//! **The panel of LFOs and macros**, and giving a control to one.

use applause_studio_shared as _;

use applause_model::automation::AutomationTarget;
use applause_model::ids::TrackId;
use applause_model::movers::{Lfo, LfoShape, MoverKind, Turn};
use applause_model::track::TrackCommand;
use applause_model::Document;
use applause_studio::fixture::Shape;
use applause_studio::modulation::By;
use applause_studio::{App, Intent};
use applause_time::MusicalTime;
use egui::{pos2, vec2};
use egui_kittest::{kittest::Queryable, Harness};

type Rig = Harness<'static, App>;

fn app() -> Rig {
    let mut app = App::demo(Shape::demo());
    app.mixer = false;
    let mut h = Harness::builder()
        .with_size(vec2(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
    h.run();
    h
}

fn doc(h: &Rig) -> &Document {
    h.state().session.document()
}

fn track(h: &Rig, name: &str) -> TrackId {
    doc(h).tracks.iter().find(|t| t.name == name).unwrap().id
}

fn press(h: &mut Rig, label: &str) {
    h.get_by_label(label).click();
    h.run_steps(3);
}

fn act(h: &mut Rig, id: &str) {
    h.state_mut().dispatch(vec![Intent::act(id)]);
    h.run_steps(3);
}

/// Take hold of the middle of what has this label and pull it.
fn pull(h: &mut Rig, label: &str, by: egui::Vec2) {
    let from = h.get_by_label(label).rect().center();
    h.drag_at(from);
    h.run_steps(2);
    for k in 1..=4 {
        h.hover_at(from + by * k as f32 / 4.0);
        h.run_steps(1);
    }
    h.drop_at(from + by);
    h.run_steps(2);
}

#[test]
fn an_lfo_is_made_given_the_fader_that_was_touched_and_taken_away_again() {
    let mut h = app();
    let keys = track(&h, "Keys 1");
    let before = doc(&h).clone();
    act(&mut h, "view.toggle-modulation");
    press(&mut h, "+ LFO");
    assert_eq!(doc(&h).movers()[0].name, "LFO 1");
    assert!(h.query_by_label("+ Volume").is_none(), "nothing was touched yet");

    h.state_mut().dispatch(vec![Intent::Command(vec![TrackCommand::SetGain { id: keys, db: -7.0 }.into()])]);
    h.run_steps(2);
    press(&mut h, "+ Volume");
    let lane = |h: &Rig| doc(h).track(keys).unwrap().lanes.iter().find(|l| !l.moves.is_empty()).cloned();
    let was = lane(&h).unwrap();
    assert_eq!((was.target, was.moves[0].depth), (AutomationTarget::TrackGain, 0.25));
    assert!(h.query_by_label("+ Volume").is_none(), "it has that one now");

    // How much there is of it, in one step.
    pull(&mut h, "Amount LFO 1", vec2(0.0, 85.0));
    let value = doc(&h).movers()[0].value;
    assert!((value - 0.5).abs() < 0.06, "{value}");
    h.state_mut().session.undo();
    assert_eq!(doc(&h).movers()[0].value, 1.0);

    press(&mut h, "No longer move Keys 1: Volume");
    assert!(lane(&h).is_none());
    assert_eq!(doc(&h).track(keys).unwrap().lanes.len(), before.track(keys).unwrap().lanes.len());
}

#[test]
fn a_right_click_on_a_control_has_a_new_macro_move_it_in_one_step() {
    let mut h = app();
    let keys = track(&h, "Keys 1");
    let before = doc(&h).clone();
    h.state_mut().dispatch(vec![Intent::act("view.toggle-mixer")]);
    h.run_steps(3);
    let at = h.get_by_label("Pan Keys 1").rect().center();
    h.hover_at(at);
    for pressed in [true, false] {
        let (button, modifiers) = (egui::PointerButton::Secondary, Default::default());
        h.event(egui::Event::PointerButton { pos: at, button, pressed, modifiers });
    }
    h.run_steps(3);
    press(&mut h, "Move With ⏵");
    press(&mut h, "New Macro Knob");
    assert!(h.state().modulation, "the panel opens to set it up");
    let lanes = &doc(&h).track(keys).unwrap().lanes;
    assert!(lanes.iter().any(|l| l.target == AutomationTarget::TrackPan && l.moves.len() == 1));
    assert_eq!(doc(&h).movers()[0].kind, MoverKind::Macro);
    h.state_mut().session.undo();
    assert_eq!(*doc(&h), before);
}

#[test]
fn the_panel_shows_what_each_of_them_moves() {
    let mut h = app();
    let (keys, guitar) = (track(&h, "Keys 1"), track(&h, "Gtr 2"));
    let (gain, pan) = (AutomationTarget::TrackGain, AutomationTarget::TrackPan);
    h.state_mut().dispatch(vec![Intent::Move(keys, gain, By::Lfo)]);
    let id = doc(&h).movers()[0].id;
    let lfo = Lfo { shape: LfoShape::Triangle, turn: Turn::Beats(MusicalTime::BEAT * 2), ..Lfo::default() };
    let kind = MoverKind::Lfo(lfo);
    let amount = AutomationTarget::Mover { mover: id };
    h.state_mut().dispatch(vec![
        Intent::Command(vec![applause_model::movers::MoverCommand::SetKind { id, kind }.into()]),
        Intent::Move(guitar, pan, By::Old(id)),
        Intent::Move(guitar, gain, By::Macro),
    ]);
    let less = applause_model::movers::MoverCommand::SetValue { id, value: 0.3 };
    h.state_mut().dispatch(vec![Intent::Command(vec![less.into()])]);
    let id = doc(&h).movers()[1].id;
    h.state_mut().dispatch(vec![
        Intent::Move(TrackId::MASTER, amount, By::Old(id)),
        Intent::Command(vec![applause_model::movers::MoverCommand::SetValue { id, value: 0.4 }.into()]),
        Intent::Automate(keys, gain),
    ]);
    h.event(egui::Event::PointerMoved(pos2(640.0, 4.0)));
    h.run_steps(4);
    h.snapshot("modulation");
}
