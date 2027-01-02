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

    /// How many knobs are said to be somewhere a new one's are not.
    fn touched(&self) -> usize {
        let fresh = applause_session::fresh(BuiltinId::PolySynth);
        let is_new = |(id, v): &(u32, f64)| fresh.contains(&(*id, *v as f32));
        let doc = self.h.state().session.document();
        let params = &doc.processor(ID).unwrap().params;
        params.iter().filter(|p| !is_new(p)).count()
    }

    /// Set by some other hand than the one on the window.
    fn put(&mut self, sets: &[(u32, f32)]) {
        let track = self.h.state().session.document().tracks[0].id;
        let set = |&(param, value): &(u32, f32)| {
            PluginCommand::SetParam {
                track,
                slot: PluginSlot::Instrument,
                param,
                value: value.into(),
            }
            .into()
        };
        let sets: Vec<applause_model::Command> = sets.iter().map(set).collect();
        self.h.state_mut().session.edit_all(sets);
        self.h.run_steps(4);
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

    /// The part of an oscillator's picture that takes a chip for its wave, and
    /// the part that takes one for its phase.
    fn halves(&self, picture: &str) -> [Pos2; 2] {
        let rect = self.rect(picture);
        [0.25, 0.75].map(|x| pos2(rect.min.x + x * rect.width(), rect.center().y))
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
    rig.drag(rig.at("LFO 2"), rig.at("resonance"));
    let (from, to, by) = rig.cord(0);
    assert_eq!((from, to), (Source::Lfo2, Dest::Resonance));
    assert!(by > 0.0);
    // The same again is nothing, and another goes beside it.
    rig.drag(rig.at("LFO 2"), rig.at("resonance"));
    assert_eq!(rig.cord(1).0, Source::Off);
    rig.drag(rig.at("Velocity moves"), rig.halves("osc 1 wave")[0]);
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
    // Whatever tab is open has the same list.
    rig.click(rig.at("LFO 1"));
    rig.click(rig.at("LFO 1 moves"));
    rig.h.get_by_label("Sub").click();
    rig.h.run_steps(30);
    assert_eq!((rig.cord(1).0, rig.cord(1).1), (Source::Lfo1, Dest::Sub));
    // There is room for sixteen, and one more has nowhere to go.
    let others = Dest::ALL.into_iter().filter(|d| *d != Dest::Pan);
    for to in others.take(15) {
        rig.click(rig.at("Wheel moves"));
        rig.h.get_by_label(to.name()).click();
        rig.h.run_steps(30);
    }
    assert!((0..16).all(|n| rig.cord(n).0 != Source::Off));
    assert_eq!(rig.touched(), 48);
}

#[test]
fn a_chip_is_dropped_on_a_fader_the_pitch_and_the_low_cut_too() {
    let mut rig = Rig::new();
    rig.drag(rig.at("LFO 2"), rig.at("sub"));
    rig.drag(rig.at("Envelope 3"), rig.at("osc 2 semitones"));
    rig.drag(rig.at("Key moves"), rig.at("low cut node"));
    let cords = [0, 1, 2].map(|n| (rig.cord(n).0, rig.cord(n).1));
    let want = [
        (Source::Lfo2, Dest::Sub),
        (Source::FreeEnv, Dest::Pitch2),
        (Source::Key, Dest::LowCut),
    ];
    assert_eq!(cords, want);
}

#[test]
fn a_fader_goes_as_far_as_the_hand() {
    let mut rig = Rig::new();
    let fader = rig.rect("osc 2 level");
    let from = fader.center();
    rig.drag(from, from - vec2(0.0, 20.0));
    let a = rig.set(p::OSC_LEVEL_2).unwrap();
    rig.drag(from, from - vec2(0.0, 20.0));
    let b = rig.set(p::OSC_LEVEL_2).unwrap();
    assert!(
        (b - 2.0 * a).abs() < 0.01 && (0.15..0.4).contains(&a),
        "{a} {b}"
    );
    let node = rig.at("low cut node");
    rig.drag(node, node + vec2(120.0, 0.0));
    let cut = rig.set(p::LOW_CUT).unwrap();
    assert!((80.0..300.0).contains(&cut), "{cut}");
}

#[test]
fn what_would_do_nothing_is_not_there() {
    let mut rig = Rig::new();
    let there = |rig: &Rig, name: &str| rig.h.query_by_label(name).is_some();
    let of_no_use = [
        "detune",
        "osc 2 detune",
        "pulse width",
        "osc 2 pulse width",
        "sub wave",
        "noise colour",
        "arp rate",
    ];
    for name in of_no_use {
        assert!(!there(&rig, name), "{name}");
    }
    // With copies of the first the second has them too, and says so: what
    // they are like is the first's until it has some of its own.
    rig.put(&[(p::UNISON, 4.0)]);
    assert!(there(&rig, "detune") && !there(&rig, "osc 2 detune"));
    let knob = rig.at("osc 2 unison");
    rig.drag(knob, knob - vec2(0.0, 60.0));
    assert!(rig.set(p::UNISON_2).unwrap() > 1.0);
    assert!(there(&rig, "osc 2 detune"));
    rig.put(&[
        (p::WAVE, 3.0),
        (p::WAVE_2, 4.0),
        (p::SUB_LEVEL, 0.5),
        (p::NOISE, 0.5),
        (p::PLAY, 3.0),
    ]);
    for name in of_no_use.into_iter().filter(|n| *n != "pulse width") {
        assert!(there(&rig, name), "{name}");
    }
    // A square has no width until something makes a pulse of it.
    assert!(!there(&rig, "pulse width"));
    rig.drag(rig.at("LFO 1"), rig.halves("osc 1 wave")[0]);
    assert!(there(&rig, "pulse width"));
}

#[test]
fn an_oscillator_is_dragged_on_to_another_by_its_name_and_that_is_all() {
    let mut rig = Rig::new();
    rig.drag(rig.at("Osc 2 moves"), rig.halves("osc 1 wave")[1]);
    let (from, to, by) = rig.cord(0);
    assert_eq!((from, to), (Source::Osc2, Dest::Phase));
    assert!(by > 0.1);
    assert_eq!(rig.touched(), 3, "nothing has to be turned on for it");
    // On to itself, and what is in the mix on to the filter.
    rig.drag(rig.at("Osc 1 moves"), rig.halves("osc 1 wave")[1]);
    assert_eq!((rig.cord(1).0, rig.cord(1).1), (Source::Osc1, Dest::Phase));
    rig.drag(rig.at("Noise moves"), rig.at("cutoff"));
    assert_eq!(
        (rig.cord(2).0, rig.cord(2).1),
        (Source::Noise, Dest::Cutoff)
    );
    // What it is like can be set although none of it is heard.
    assert!(rig.h.query_by_label("noise colour").is_some());
    rig.click(rig.at("Sub moves"));
    rig.h.get_by_label("Volume").click();
    rig.h.run_steps(30);
    assert_eq!((rig.cord(3).0, rig.cord(3).1), (Source::Sub, Dest::Volume));
    assert!(rig.h.query_by_label("sub wave").is_some());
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
    rig.click(rig.at("Envelope 3"));
    let end = rig.at("env 3 end");
    rig.drag(end, end + vec2(30.0, 0.0));
    assert!(rig.set(p::MENV_RELEASE).unwrap() > 0.3);
    assert_eq!(rig.touched(), 1, "the one that is picked, and nothing else");
}

/// A new one lets go in 50 ms, and says so; a project that says nothing hears
/// what it was saved with. And an envelope is let go of where its decay ends,
/// however short that is, with room to take hold of both.
#[test]
fn a_new_one_lets_go_quickly_and_is_drawn_with_nothing_between() {
    let mut rig = Rig::new();
    assert_eq!(rig.set(p::RELEASE), Some(f64::from(p::FRESH_RELEASE)));
    let infos = rig.h.state().session.params(ID).to_vec();
    let release = infos.iter().find(|i| i.id == p::RELEASE).unwrap();
    assert_eq!((release.value, release.default), (0.25, 0.05));

    rig.put(&[(p::SUSTAIN, 0.0), (p::RELEASE, 0.001)]);
    rig.h.run_steps(30);
    let gap = rig.at("amp end").x - rig.at("amp sustain corner").x;
    assert!((18.0..40.0).contains(&gap), "{gap}");
    let end = rig.at("amp end");
    rig.drag(end, end + vec2(300.0, 0.0));
    assert_eq!(rig.set(p::RELEASE), Some(20.0), "as far as it goes");
}

#[test]
fn the_shape_of_an_lfo_is_picked_from_its_picture() {
    let mut rig = Rig::new();
    rig.click(rig.at("LFO 2"));
    rig.click(rig.at("lfo 2 shape: Chance"));
    assert_eq!(rig.set(p::LFO_2_SHAPE), Some(5.0));
    // In time with the song, the rate is a length.
    rig.click(rig.at("lfo 2 sync: Song"));
    assert_eq!(rig.set(p::LFO_2_SYNC), Some(1.0));
    let knob = rig.at("lfo 2 division");
    rig.drag(knob, knob - vec2(0.0, 30.0));
    assert!(rig.set(p::LFO_2_DIVISION).is_some());
    // By the note, it is so many times that, and every note has its own.
    rig.click(rig.at("lfo 2 sync: Note"));
    let knob = rig.at("lfo 2 times the note");
    rig.drag(knob, knob - vec2(0.0, 30.0));
    assert!(rig.set(p::LFO_2_RATIO).unwrap() > 3.0);
    assert!(rig.h.query_by_label("lfo 2 runs").is_none());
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
    let mut rig = Rig::new();
    // With something for each of them to do.
    rig.put(&[
        (p::WAVE, 4.0),
        (p::WAVE_2, 4.0),
        (p::UNISON, 3.0),
        (p::UNISON_2, 3.0),
        (p::SUB_LEVEL, 0.5),
        (p::NOISE, 0.5),
        (p::PLAY, 3.0),
    ]);
    // The graph has a page of its own. The slots are the tags, the line the waves are on is their picture, and what
    // is picked by its name has its own name before it.
    let infos = rig.h.state().session.params(ID).to_vec();
    let names = infos.iter().map(|i| i.name.clone());
    let mut missing: Vec<String> = names
        .filter(|n| !n.starts_with("effect ") && !n.starts_with("wire "))
        .filter(|n| !n.starts_with("mod ") && !n.ends_with("morph") && n != "wave")
        .collect();
    let tabs = [
        "Amp envelope",
        "Filter envelope",
        "Envelope 3",
        "LFO 1",
        "LFO 2",
    ];
    for tab in tabs {
        rig.click(rig.at(tab));
        for synced in [0.0, 1.0, 2.0, 3.0] {
            rig.put(&[(p::LFO_SYNC, synced), (p::LFO_2_SYNC, synced)]);
            missing.retain(|name| {
                let info = infos.iter().find(|i| i.name == *name).unwrap();
                let one = |n: &str| rig.h.query_by_label(n).is_some();
                let first = info.choices.first().map(|(_, l)| format!("{name}: {l}"));
                !one(name) && !first.is_some_and(|l| one(&l) || one(&l.to_lowercase()))
            });
        }
    }
    assert!(missing.is_empty(), "{missing:?}");
    let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0));
    let face = applause_studio::faces::place(&rig.h.ctx, ID).unwrap();
    assert!(face.height() < screen.height() - 170.0, "{face:?}");
}

// -- the graph --

use applause_session::synth::graph::{self, fx, Kind, Plan, Sketch, AMP, FILTER, NOISE, OSC_1, OSC_2, OUT};

impl Rig {
    /// The graph as the project has it.
    fn plan(&self) -> Plan {
        let rest = Sketch::empty(&graph::SHAPE);
        graph::plan(|id| self.set(id).map_or_else(|| rest.at(id), |v| v as f32))
    }

    fn goes(&self, from: u8) -> Vec<u8> {
        let plan = self.plan();
        let all = plan.feeds().iter().filter(|f| f.from == from);
        all.map(|f| f.to).collect()
    }

    fn pick(&mut self, button: &str, row: &str) {
        self.click(self.at(button));
        self.h.get_by_label(row).click();
        self.h.run_steps(30);
    }
}

#[test]
fn the_first_page_has_the_simple_ways_round() {
    let mut rig = Rig::new();
    rig.click(rig.at("Oscillator 2 past the filter"));
    assert_eq!(rig.goes(OSC_2), [AMP]);
    rig.pick("Effect after the amp", "Resonator");
    assert_eq!(rig.plan().kinds[0], Kind::Comb);
    assert_eq!((rig.goes(AMP), rig.goes(fx(0))), (vec![fx(0)], vec![OUT]));
    rig.pick("Effect before the filter", "Folder");
    assert_eq!((rig.goes(OSC_1), rig.goes(NOISE)), (vec![fx(1)], vec![fx(1)]));
    // What went past goes past still, and back to where the others go.
    assert_eq!(rig.goes(OSC_2), [AMP]);
    rig.click(rig.at("Oscillator 2 past the filter"));
    assert_eq!(rig.goes(OSC_2), [fx(1)]);
    rig.pick("Effect after the filter", "Drive");
    assert_eq!(rig.goes(FILTER), [fx(2)]);
    // Another in its place, and then none of them: nothing is left.
    rig.pick("Effect after the filter", "Phaser");
    assert_eq!(rig.plan().kinds[2], Kind::Phaser);
    for spot in ["before the filter", "after the filter", "after the amp"] {
        rig.pick(&format!("Effect {spot}"), "Take it out");
    }
    assert!(!rig.plan().used);
    assert_eq!(rig.plan().kinds, [Kind::None; 6]);
    rig.undo();
    assert_eq!(rig.plan().kinds[0], Kind::Comb, "one thing to undo");
}

#[test]
fn wires_are_drawn_from_box_to_box() {
    let mut rig = Rig::new();
    rig.click(rig.at("Graph page"));
    rig.pick("Filter to Amp", "Folder");
    assert_eq!((rig.goes(FILTER), rig.goes(fx(0))), (vec![fx(0)], vec![AMP]));
    // A new wire goes there as well; one that is pulled goes there instead.
    rig.drag(rig.rect("Wire from Oscillator 1").center(), rig.at("Folder box"));
    let mut both = rig.goes(OSC_1);
    both.sort_unstable();
    assert_eq!(both, [FILTER, fx(0)]);
    rig.drag(rig.at("Noise to Filter"), rig.at("Amp box"));
    assert_eq!(rig.goes(NOISE), [AMP]);
    // Nothing goes round.
    rig.drag(rig.at("Wire from Folder"), rig.at("Filter box"));
    assert_eq!(rig.goes(fx(0)), [AMP]);

    // Something moves it, and is gone with it.
    rig.click(rig.at("Folder box"));
    rig.drag(rig.at("LFO 2"), rig.at("effect 1 knob 1"));
    assert_eq!((rig.cord(0).0, rig.cord(0).1), (Source::Lfo2, Dest::Fx1));
    rig.click(rig.at("Take it out"));
    assert_eq!(rig.goes(FILTER), [AMP]);
    assert_eq!(rig.cord(0).0, Source::Off);

    rig.click(rig.at("Take the whole graph out"));
    assert!(!rig.plan().used);
    rig.undo();
    assert_eq!(rig.goes(NOISE), [AMP]);
}

/// How loud a wire is, beside the box it comes from.
#[test]
fn the_box_that_is_clicked_says_where_it_goes() {
    let mut rig = Rig::new();
    rig.click(rig.at("Graph page"));
    rig.click(rig.at("Oscillator 1 box"));
    rig.pick("Send Oscillator 1 to another as well", "Amp");
    let level = rig.at("wire 2 level");
    rig.drag(level, level + vec2(0.0, 40.0));
    assert!(rig.set(p::wire_level(1)).unwrap() < 0.9);
    rig.click(rig.at("Take out the wire to Amp"));
    assert_eq!(rig.goes(OSC_1), [FILTER]);
}

#[test]
fn another_sound_like_this_one_is_a_click_and_an_undo() {
    let mut rig = Rig::new();
    rig.click(rig.at("Which sound"));
    rig.h.get_by_label("Warm Pad").click();
    rig.h.run_steps(4);
    let all = applause_session::synth::presets::all();
    let sets = &all.iter().find(|p| p.name == "Warm Pad").unwrap().sets;
    let here = |rig: &Rig| sets.iter().all(|s| rig.set(s.0).is_some_and(|v| v as f32 == s.1));
    assert!(here(&rig));
    rig.click(rig.at("Another sound like this one"));
    rig.h.get_by_label("More").click();
    rig.h.run_steps(4);
    let cutoff = rig.set(p::CUTOFF);
    assert!(!here(&rig));
    // The menu stays open, for another.
    rig.h.get_by_label("A lot").click();
    rig.h.run_steps(4);
    assert_ne!(rig.set(p::CUTOFF), cutoff);
    rig.undo();
    assert_eq!(rig.set(p::CUTOFF), cutoff);
    rig.undo();
    assert!(here(&rig) && rig.touched() == sets.len());
}
