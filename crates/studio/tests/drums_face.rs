//! **The drum machine's window, with a hand on the mouse.**

use applause_studio_shared as _;

use applause_model::ids::ProcessorId;
use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
use applause_session::drums::param::{self as p, of};
use applause_session::drums::Slot;
use applause_studio::{app, App, Intent};
use egui::{vec2, Modifiers, PointerButton, Pos2, Rect};
use egui_kittest::{kittest::Queryable, Harness};

const ID: ProcessorId = ProcessorId(900);
/// A kit of objects, and the one of circuits that a new machine has.
const STUDIO: f64 = 20.0;

struct Rig {
    h: Harness<'static, App>,
}

impl Rig {
    fn new(sets: &[(u32, f64)]) -> Self {
        let mut a = App::new();
        a.dispatch(vec![Intent::act("track.add-midi")]);
        let track = a.session.document().tracks[0].id;
        let slot = PluginSlot::Instrument;
        a.session.edit(PluginCommand::Insert {
            track,
            slot,
            id: ID,
            plugin: PluginRef::Builtin(BuiltinId::DrumMachine),
        });
        for &(param, value) in sets {
            a.session.edit(PluginCommand::SetParam {
                track,
                slot,
                param,
                value,
            });
        }
        a.editors.push(ID);
        let mut h = Harness::builder()
            .with_size(vec2(1280.0, 800.0))
            .with_step_dt(1.0 / 60.0)
            .build_ui_state(|ui, app: &mut App| app.frame(ui), a);
        app::setup(&h.ctx);
        h.run_steps(4);
        Self { h }
    }

    fn set(&self, param: u32) -> Option<f64> {
        let drums = self.h.state().session.document().processor(ID)?;
        let mut params = drums.params.iter();
        params.find(|(id, _)| *id == param).map(|p| p.1)
    }

    /// Everything that is not where it rests.
    fn moved(&self) -> Vec<(u32, f64)> {
        let session = &self.h.state().session;
        let drums = session.document().processor(ID).unwrap();
        let infos = session.params(ID);
        let rest = |id: u32| infos.iter().find(|i| i.id == id).unwrap().default;
        let mut all: Vec<_> = drums.params.to_vec();
        all.retain(|(id, v)| (*v as f32 - rest(*id)).abs() > 1e-6);
        all.sort_by_key(|(id, _)| *id);
        all
    }

    fn sounding(&self) -> Option<u8> {
        self.h.state().session.auditioning().map(|a| a.pitch)
    }

    fn undo(&mut self) {
        self.h.state_mut().dispatch(vec![Intent::act("edit.undo")]);
        self.h.run_steps(2);
    }

    fn rect(&self, label: &str) -> Rect {
        self.h.get_by_label(label).rect()
    }

    fn at(&self, label: &str) -> Pos2 {
        self.rect(label).center()
    }

    fn there(&self, label: &str) -> bool {
        self.h.query_by_label(label).is_some()
    }

    fn button(&mut self, pos: Pos2, pressed: bool, modifiers: Modifiers) {
        self.h.event(egui::Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers,
        });
        self.h.run_steps(1);
    }

    fn to(&mut self, at: Pos2) {
        self.h.event(egui::Event::PointerMoved(at));
        self.h.run_steps(1);
    }

    /// Press there, and say what sounded while it was held.
    fn press(&mut self, at: Pos2) -> Option<u8> {
        self.to(at);
        self.button(at, true, Modifiers::NONE);
        self.h.run_steps(2);
        let sounded = self.sounding();
        self.button(at, false, Modifiers::NONE);
        self.h.run_steps(30);
        assert_eq!(self.sounding(), None, "it was let go");
        sounded
    }

    fn drag(&mut self, from: Pos2, to: Pos2) {
        self.to(from);
        self.button(from, true, Modifiers::NONE);
        for k in 1..=10 {
            self.to(from + (to - from) * (k as f32 / 10.0));
        }
        self.button(to, false, Modifiers::NONE);
        self.h.run_steps(30);
    }
}

#[test]
fn a_pad_is_played_by_pressing_it_and_is_the_drum_that_is_worked_on() {
    let mut rig = Rig::new(&[]);
    assert!(rig.there("Kick to hit"));
    let sounded = rig.press(rig.at("Open Hat pad"));
    assert_eq!(sounded, Some(Slot::OpenHat.note().0));
    assert!(rig.there("Open Hat to hit") && !rig.there("Kick to hit"));
    // So is a drum in the kit, and the drum itself.
    let kit = rig.rect("The kit");
    let snare = kit.center() + vec2(0.22, -0.32) * kit.height() / 1.12;
    assert_eq!(rig.press(snare), Some(Slot::Snare.note().0));
    assert!(rig.there("Snare to hit"));
    assert_eq!(rig.moved(), [], "to hit a drum changes nothing");
}

#[test]
fn a_tap_too_quick_to_be_drawn_is_heard_and_seen() {
    let mut rig = Rig::new(&[(p::KIT, STUDIO)]);
    let tap = |rig: &mut Rig, at: Pos2| {
        rig.to(at);
        // Both in one frame, where `event` would give each one of its own.
        let events = [true, false].map(|pressed| egui::Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        rig.h.input_mut().events.extend(events);
        let heard: Vec<u8> = (0..30)
            .filter_map(|_| {
                rig.h.step();
                rig.sounding()
            })
            .collect();
        assert_eq!(heard.len(), 1, "once");
        heard.first().copied()
    };
    let pad = rig.at("Snare pad");
    assert_eq!(tap(&mut rig, pad), Some(Slot::Snare.note().0));
    let drum = rig.rect("Snare to hit");
    let edge = drum.center() - vec2(0.3 * drum.width(), 0.0);
    assert_eq!(tap(&mut rig, edge), Some(Slot::Snare.note().0));
    assert!(rig.set(of(Slot::Snare, p::STRIKE)).unwrap() > 60.0);
}

#[test]
fn a_drum_is_muted_and_heard_alone_on_its_pad() {
    let mut rig = Rig::new(&[]);
    rig.press(rig.at("Mute Clap"));
    assert_eq!(rig.set(of(Slot::Clap, p::MUTE)), Some(1.0));
    rig.press(rig.at("Mute Clap"));
    rig.press(rig.at("Solo Kick"));
    rig.press(rig.at("Solo Snare"));
    let solo = |slot| (of(slot, p::SOLO), 1.0);
    assert_eq!(rig.moved(), [solo(Slot::Kick), solo(Slot::Snare)]);
    // Held with Ctrl it is the only one, as on a track.
    let clap = rig.at("Solo Clap");
    rig.to(clap);
    for down in [true, false] {
        rig.h.input_mut().modifiers = Modifiers::COMMAND;
        rig.button(clap, down, Modifiers::COMMAND);
    }
    rig.h.input_mut().modifiers = Modifiers::NONE;
    rig.h.run_steps(30);
    assert_eq!(rig.moved(), [solo(Slot::Clap)]);
    rig.undo();
    assert_eq!(rig.moved(), [solo(Slot::Kick), solo(Slot::Snare)]);
}

#[test]
fn a_level_is_dragged_on_its_pad_and_is_one_thing_to_undo() {
    let mut rig = Rig::new(&[]);
    let strip = rig.at("Ride pad level");
    rig.drag(strip, strip - vec2(40.0, 0.0));
    let level = rig.set(of(Slot::Ride, p::LEVEL)).unwrap();
    assert!((-40.0..-3.0).contains(&level), "{level}");
    assert_eq!(rig.moved().len(), 1);
    assert!(rig.there("Kick to hit"), "a level is not a hit");
    rig.undo();
    assert_eq!(rig.moved(), []);
}

#[test]
fn a_struck_drum_is_hit_where_it_is_touched() {
    let mut rig = Rig::new(&[(p::KIT, STUDIO)]);
    rig.press(rig.at("Snare pad"));
    let strike = of(Slot::Snare, p::STRIKE);
    let drum = rig.rect("Snare to hit");
    let middle = drum.center() - vec2(0.0, 8.0);
    let out = drum.width() * 0.335;
    assert!(rig.press(middle + vec2(-0.95 * out, 0.0)).is_some());
    let edge = rig.set(strike).unwrap();
    assert!(edge > 85.0, "{edge}");
    rig.press(middle);
    assert_eq!(rig.set(strike), Some(0.0));
    rig.undo();
    assert_eq!(rig.set(strike), Some(edge));
    // Its edge and its other head are pulled.
    let rim = rig.at("drum size");
    rig.drag(rim, rim + vec2(10.0, -10.0));
    assert!(rig.set(of(Slot::Snare, p::SIZE)).unwrap() > 20.0);
    let under = rig.at("other head");
    rig.drag(under, under - vec2(0.0, 15.0));
    assert!(rig.set(of(Slot::Snare, p::HEAD)).unwrap() > 20.0);

    rig.press(rig.at("Open Hat pad"));
    let hat = rig.at("Open Hat to hit") + vec2(-30.0, 0.0);
    assert!(rig.press(hat).is_some());
    let open = of(Slot::OpenHat, p::STRIKE);
    assert_eq!(rig.set(open), None, "only a drag opens it");
    rig.drag(hat, hat - vec2(0.0, 20.0));
    let half = rig.set(open).unwrap();
    assert!(half > 20.0);
    rig.drag(hat, hat - vec2(0.0, 20.0));
    assert!(rig.set(open).unwrap() > half);
    rig.undo();
    assert_eq!(rig.set(open), Some(half), "each is one thing to undo");

    rig.press(rig.at("Ride pad"));
    rig.press(rig.at("Ride to hit"));
    assert_eq!(rig.set(of(Slot::Ride, p::Y)), Some(100.0), "on its bell");
}

#[test]
fn only_the_knobs_that_do_something_are_there() {
    let mut rig = Rig::new(&[]);
    rig.press(rig.at("Snare pad"));
    assert!(rig.there("Snare wires"));
    assert!(!rig.there("Snare position") && !rig.there("Snare size"));
    // A struck model in a kit of circuits.
    rig.h.get_by_label("Which model").click();
    rig.h.run_steps(4);
    rig.h.get_by_label("Jazz").click();
    rig.h.run_steps(4);
    assert_eq!(rig.set(of(Slot::Snare, p::MODEL)), Some(13.0));
    let first = rig.rect("Snare position");
    assert!(first.left() < rig.rect("Snare level").left());
    assert!(rig.there("Snare size") && rig.there("Snare lower head"));
    // And back, whatever else was done to it.
    let knob = rig.at("Snare tone");
    rig.drag(knob, knob - vec2(0.0, 40.0));
    assert_eq!(rig.moved().len(), 2);
    rig.press(rig.at("As the kit has it"));
    assert_eq!(rig.moved(), []);
    assert!(!rig.there("As the kit has it"));
    rig.press(rig.at("Rim pad"));
    assert!(!rig.there("Rim "), "no knob without a name");
}

#[test]
fn the_two_knobs_of_a_circuit_are_a_field() {
    let mut rig = Rig::new(&[]);
    let field = rig.rect("Kick to hit");
    rig.drag(field.center(), field.center() + vec2(40.0, 30.0));
    let (x, y) = (rig.set(of(Slot::Kick, p::X)), rig.set(of(Slot::Kick, p::Y)));
    assert!(x.unwrap() > 40.0 && y.unwrap() < -30.0, "{x:?} {y:?}");
    rig.undo();
    assert_eq!(rig.moved(), []);
}

#[test]
fn a_hit_is_dragged_longer_and_higher_in_its_pictures() {
    let mut rig = Rig::new(&[]);
    let wave = rig.at("One hit");
    rig.drag(wave, wave + vec2(70.0, 0.0));
    let decay = rig.set(of(Slot::Kick, p::SLOT_DECAY)).unwrap();
    assert!((170.0..215.0).contains(&decay), "{decay}");
    let colours = rig.at("What it is made of");
    rig.drag(colours, colours - vec2(30.0, 0.0));
    let tune = rig.set(of(Slot::Kick, p::SLOT_TUNE)).unwrap();
    assert!((-12.0..-5.0).contains(&tune), "{tune}");
    assert_eq!(rig.moved().len(), 2);
    rig.undo();
    rig.undo();
    assert_eq!(rig.moved(), [], "each is one thing to undo");
}

#[test]
fn a_kit_is_picked_from_the_list_or_one_after_another() {
    let mut rig = Rig::new(&[]);
    rig.press(rig.at("Next kit"));
    assert_eq!(rig.moved(), [(p::KIT, 1.0)]);
    rig.h.get_by_label("Which kit").click();
    rig.h.run_steps(4);
    rig.h.get_by_label("Jazz Brushes").click();
    rig.h.run_steps(4);
    assert_eq!(rig.moved(), [(p::KIT, 18.0)], "the kit and nothing else");
    rig.press(rig.at("Sliders"));
    assert!(!rig.there("The kit") && rig.there("kit"));
}
