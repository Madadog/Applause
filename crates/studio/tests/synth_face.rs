//! **The synth's window, with a hand on the mouse.**

use applause_studio_shared as _;

use applause_model::ids::ProcessorId;
use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
use applause_session::synth::matrix::{Dest, Source};
use applause_session::synth::param as p;
use applause_studio::{app, App, Intent};
use egui::{pos2, vec2, PointerButton, Pos2, Rect};
use egui_kittest::{kittest::Queryable, Harness};

const ID: ProcessorId = ProcessorId(900);

struct Rig {
    h: Harness<'static, App>,
}

impl Rig {
    fn new() -> Self {
        let mut a = App::new();
        a.dispatch(vec![Intent::act("track.add-midi")]);
        let track = a.session.document().tracks[0].id;
        a.session.edit(PluginCommand::Insert {
            track,
            slot: PluginSlot::Instrument,
            id: ID,
            plugin: PluginRef::Builtin(BuiltinId::PolySynth),
        });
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
        let synth = self.h.state().session.document().processor(ID)?;
        let mut params = synth.params.iter();
        params.find(|(id, _)| *id == param).map(|p| p.1)
    }

    /// What slot `n` has in it.
    fn cord(&self, n: u32) -> (Source, Dest, f32) {
        let at = |id: u32| self.set(id).unwrap_or(0.0) as f32;
        let to = Dest::at(at(p::dest(n)));
        (Source::at(at(p::source(n))), to, to.reach(at(p::amount(n))))
    }

    fn touched(&self) -> usize {
        let doc = self.h.state().session.document();
        doc.processor(ID).unwrap().params.len()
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

    fn button(&mut self, pos: Pos2, pressed: bool) {
        self.h.event(egui::Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        });
        self.h.run_steps(1);
    }

    fn to(&mut self, at: Pos2) {
        self.h.event(egui::Event::PointerMoved(at));
        self.h.run_steps(1);
    }

    fn click(&mut self, at: Pos2) {
        self.to(at);
        self.button(at, true);
        self.button(at, false);
        // Long enough for the next one not to be the second half of a double.
        self.h.run_steps(30);
    }

    fn drag(&mut self, from: Pos2, to: Pos2) {
        self.to(from);
        self.button(from, true);
        for k in 1..=10 {
            self.to(from + (to - from) * (k as f32 / 10.0));
        }
        self.button(to, false);
        self.h.run_steps(30);
    }
}

#[test]
fn a_chip_dropped_on_a_knob_moves_it_until_it_is_pulled_out() {
    let mut rig = Rig::new();
    rig.drag(rig.at("LFO 2 moves"), rig.at("resonance"));
    let (from, to, by) = rig.cord(0);
    assert_eq!((from, to), (Source::Lfo2, Dest::Resonance));
    assert!(by > 0.0);
    // The same again is nothing, and another goes beside it.
    rig.drag(rig.at("LFO 2 moves"), rig.at("resonance"));
    assert_eq!(rig.cord(1).0, Source::Off);
    rig.drag(rig.at("Velocity moves"), rig.at("osc 1 wave"));
    assert_eq!(rig.cord(1), (Source::Velocity, Dest::Wave, 1.0));
    rig.undo();
    assert_eq!(rig.cord(1).0, Source::Off);

    let tag = rig.at("mod 1 amount");
    rig.drag(tag, tag + vec2(0.0, 60.0));
    assert!(rig.cord(0).2 < by);
    rig.undo();
    assert!((rig.cord(0).2 - by).abs() < 1e-6, "one thing to undo");
    rig.click(rig.at("Disconnect LFO 2 from Resonance"));
    assert_eq!(rig.cord(0).0, Source::Off);
    assert!(rig.h.query_by_label("mod 1 amount").is_none());
}

#[test]
fn a_chip_has_a_list_of_everything_it_can_move() {
    let mut rig = Rig::new();
    rig.click(rig.at("Wheel moves"));
    rig.h.get_by_label("Pan").click();
    rig.h.run_steps(4);
    assert_eq!((rig.cord(0).0, rig.cord(0).1), (Source::Wheel, Dest::Pan));
    // A ninth has nowhere to go.
    for to in [
        "Pitch", "Width", "Sub", "Noise", "Cross", "Ring", "Drive", "Volume",
    ] {
        rig.click(rig.at("Wheel moves"));
        rig.h.get_by_label(to).click();
        rig.h.run_steps(30);
    }
    assert_eq!(rig.cord(7).1, Dest::Drive);
    assert_eq!(rig.touched(), 24);
}

#[test]
fn a_wave_is_dragged_from_one_to_the_next_and_named() {
    let mut rig = Rig::new();
    let picture = rig.rect("osc 1 wave");
    let from = picture.center() - vec2(0.0, 15.0);
    rig.drag(from, from + vec2(0.125 * picture.width(), 0.0));
    let at = |rig: &Rig, wave: u32, morph: u32| {
        let part = |id: u32, rest: f64| rig.set(id).unwrap_or(rest) as f32;
        p::place(part(wave, 1.0), part(morph, 0.0))
    };
    let place = at(&rig, p::WAVE, p::MORPH);
    assert!((2.4..2.8).contains(&place), "{place}");
    rig.undo();
    assert_eq!(rig.touched(), 0);
    rig.click(rig.at("osc 2: square"));
    assert_eq!(at(&rig, p::WAVE_2, p::MORPH_2), 3.0);
}

#[test]
fn the_filter_and_the_envelopes_are_dragged_in_their_pictures() {
    let mut rig = Rig::new();
    let node = rig.at("filter node");
    rig.drag(node, node + vec2(-80.0, -20.0));
    let (hz, q) = (rig.set(p::CUTOFF).unwrap(), rig.set(p::RESONANCE).unwrap());
    assert!(hz < 3_000.0 && q > 1.5, "{hz} {q}");
    rig.undo();
    assert_eq!(rig.touched(), 0);

    let corner = rig.at("amp sustain corner");
    rig.drag(corner, corner + vec2(30.0, 20.0));
    assert!(rig.set(p::DECAY).unwrap() > 0.15);
    assert!(rig.set(p::SUSTAIN).unwrap() < 0.6);
    rig.undo();
    rig.click(rig.at("Free envelope"));
    let end = rig.at("free end");
    rig.drag(end, end + vec2(30.0, 0.0));
    assert!(rig.set(p::MENV_RELEASE).unwrap() > 0.3);
    assert_eq!(rig.touched(), 1, "the one that is picked, and nothing else");
}

#[test]
fn the_shape_of_an_lfo_is_picked_from_its_picture() {
    let mut rig = Rig::new();
    rig.click(rig.at("lfo 2 shape"));
    rig.h.get_by_label("Chance").click();
    rig.h.run_steps(4);
    assert_eq!(rig.set(p::LFO_2_SHAPE), Some(5.0));
    // In time with the song, the rate is a length.
    let on = rig.at("lfo 2 sync");
    rig.click(on);
    assert_eq!(rig.set(p::LFO_2_SYNC), Some(1.0));
    let knob = rig.at("lfo 2 division");
    rig.drag(knob, knob - vec2(0.0, 30.0));
    assert!(rig.set(p::LFO_2_DIVISION).is_some());
}

#[test]
fn a_sound_is_one_click_the_next_another_and_each_one_undo() {
    let mut rig = Rig::new();
    rig.click(rig.at("Which sound"));
    rig.h.get_by_label("Warm Pad").scroll_to_me();
    rig.h.run_steps(4);
    rig.h.get_by_label("Warm Pad").click();
    rig.h.run_steps(30);
    let all = applause_session::synth::presets::all();
    let at = all.iter().position(|p| p.name == "Warm Pad").unwrap();
    let on = |rig: &Rig, k: usize| {
        let same = |s: &(u32, f32)| rig.set(s.0).is_some_and(|v| v as f32 == s.1);
        all[k].sets.iter().all(same) && rig.touched() == all[k].sets.len()
    };
    assert!(on(&rig, at));
    rig.click(rig.at("Next sound"));
    assert!(on(&rig, at + 1), "with nothing left of the last");
    rig.click(rig.at("Last sound"));
    assert!(on(&rig, at));
    for _ in 0..3 {
        rig.undo();
    }
    assert_eq!(rig.touched(), 0);
    rig.click(rig.at("Last sound"));
    assert!(on(&rig, all.len() - 1) || on(&rig, at - 1));
}

#[test]
fn every_knob_is_on_the_one_page() {
    let rig = Rig::new();
    let session = &rig.h.state().session;
    let infos = session.params(ID);
    let mut missing: Vec<&str> = infos
        .iter()
        // The slots are the tags, and what is picked of three or six has its
        // value in its names.
        .filter(|i| !i.name.starts_with("mod ") && i.choices.is_empty())
        .map(|i| i.name.as_str())
        .filter(|name| rig.h.query_by_label(name).is_none())
        .collect();
    // The line the wave is on is its picture, and only one envelope is on top.
    missing.retain(|n| !n.ends_with("morph"));
    missing.retain(|n| !n.starts_with("filter ") && !n.starts_with("free "));
    assert!(missing.is_empty(), "{missing:?}");
    let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0));
    let face = applause_studio::faces::place(&rig.h.ctx, ID).unwrap();
    assert!(face.height() < screen.height() - 170.0, "{face:?}");
}
