//! **The wavetable synth's window, with a hand on the mouse**: drawing in a
//! table and in an LFO, dropping chips, pushing one oscillator with another,
//! picking sounds; whether every knob can be got at; and what a frame of it
//! costs with everything in use.
//!
//! `cargo test -p applause-studio --test wavetable -- --nocapture` for the frame
//! times.

use applause_studio_shared as _;

/// The time this thread was given, which a busy machine does not stretch.
#[path = "../../dsp/tests/measure/clock.rs"]
mod clock;

use std::time::Duration;

use applause_model::ids::ProcessorId;
use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot, State};
use applause_session::wavetable::own::{waves, Between, Own, LONG};
use applause_session::wavetable::params::{self as p, cell, filter, knob, lfo, osc, side, turns};
use applause_session::wavetable::params::{way, Module};
use applause_session::wavetable::{board, dest, filters, graph, presets, rack, source, tables};
use applause_studio::{app, App, Intent};
use egui::{vec2, PointerButton, Pos2, Rect};
use egui_kittest::{kittest::Queryable, Harness};

const ID: ProcessorId = ProcessorId(900);

struct Hand {
    h: Harness<'static, App>,
}

impl Hand {
    fn new() -> Self {
        let mut a = App::new();
        a.dispatch(vec![Intent::act("track.add-midi")]);
        let track = a.session.document().tracks[0].id;
        a.session.edit(PluginCommand::Insert {
            track,
            slot: PluginSlot::Instrument,
            id: ID,
            plugin: PluginRef::Builtin(BuiltinId::Wavetable),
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

    /// With this page of the window open.
    fn on(page: &str) -> Self {
        let mut hand = Self::new();
        hand.press_on(&[page]);
        hand
    }

    /// Click these, one after another.
    fn press_on(&mut self, names: &[&str]) {
        for name in names {
            self.click(self.at(name));
        }
    }

    /// Pick `what` from the list called `list`.
    fn pick(&mut self, list: &str, what: &str) {
        self.click(self.at(list));
        let row = self.h.query_all_by_label(what).last();
        let at = row
            .unwrap_or_else(|| panic!("{what} in {list}"))
            .rect()
            .center();
        self.click(at);
    }

    fn state(&self) -> Option<State> {
        let doc = self.h.state().session.document();
        doc.processor(ID)?.state.clone()
    }

    /// What was drawn.
    fn own(&self) -> Own {
        Own::of(self.state().as_deref())
    }

    fn set(&self, param: u32) -> Option<f32> {
        let synth = self.h.state().session.document().processor(ID)?;
        let mut params = synth.params.iter();
        params.find(|(id, _)| *id == param).map(|p| p.1 as f32)
    }

    /// What slot `n` has in it: from what, to what, and how far.
    fn wire(&self, n: u32) -> (usize, usize, f32) {
        let b = board();
        let at = |id: u32| self.set(id).unwrap_or(0.0);
        let to = b.dest_at(at(b.dest(n)));
        let by = b.dests[to].reach(at(b.amount(n)));
        (b.source_at(at(b.source(n))), to, by)
    }

    fn touched(&self) -> usize {
        let doc = self.h.state().session.document();
        doc.processor(ID).unwrap().params.len()
    }

    /// Turn a knob without a hand.
    fn dispatch(&mut self, param: u32, value: f32) {
        let state = self.h.state_mut();
        let track = state.session.document().tracks[0].id;
        state.session.edit(PluginCommand::SetParam {
            track,
            slot: PluginSlot::Instrument,
            param,
            value: value.into(),
        });
        self.h.run_steps(1);
    }

    fn undo(&mut self) {
        self.h.state_mut().dispatch(vec![Intent::act("edit.undo")]);
        self.h.run_steps(2);
    }

    fn there(&self, label: &str) -> bool {
        self.h.query_all_by_label(label).next().is_some()
    }

    fn rect(&self, label: &str) -> Rect {
        self.h.get_by_label(label).rect()
    }

    fn at(&self, label: &str) -> Pos2 {
        self.rect(label).center()
    }

    fn press(&mut self, pos: Pos2, button: PointerButton, pressed: bool) {
        self.h.event(egui::Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: Default::default(),
        });
        self.h.run_steps(1);
    }

    fn to(&mut self, at: Pos2) {
        self.h.event(egui::Event::PointerMoved(at));
        self.h.run_steps(1);
    }

    fn once(&mut self, at: Pos2, button: PointerButton) {
        self.to(at);
        self.press(at, button, true);
        self.press(at, button, false);
    }

    fn click(&mut self, at: Pos2) {
        self.once(at, PointerButton::Primary);
        // Long enough for the next one not to be the second half of a double.
        self.h.run_steps(30);
    }

    fn double(&mut self, at: Pos2) {
        self.once(at, PointerButton::Primary);
        self.once(at, PointerButton::Primary);
        self.h.run_steps(30);
    }

    /// Along a line that may have a corner in it.
    fn drag_by(&mut self, way: &[Pos2]) {
        self.to(way[0]);
        self.press(way[0], PointerButton::Primary, true);
        for pair in way.windows(2) {
            for k in 1..=10 {
                self.to(pair[0] + (pair[1] - pair[0]) * (k as f32 / 10.0));
            }
        }
        self.press(way[way.len() - 1], PointerButton::Primary, false);
        self.h.run_steps(30);
    }

    fn drag(&mut self, from: Pos2, to: Pos2) {
        self.drag_by(&[from, to]);
    }
}

#[test]
fn a_stroke_in_a_table_makes_it_ones_own_and_is_one_thing_to_undo() {
    let mut hand = Hand::on("Tables page");
    let frame = hand.rect("The frame, to draw in");
    let at = |x: f32, y: f32| frame.lerp_inside(vec2(x, 0.5 - 0.5 * y / 1.08));
    hand.drag_by(&[at(0.25, 0.5), at(0.5, 0.5), at(0.5, -0.5), at(0.75, -0.5)]);
    assert_eq!(hand.set(osc(0, knob::TABLE)), Some(tables::OWN as f32));
    let own = hand.own();
    let table = own.tables[0].clone().expect("it is one's own");
    let built = tables::bank(tables::FIRST).unwrap();
    assert_eq!(table.long, built.frames(), "with all of its other frames");
    let wave = table.wave(0);
    for (x, y) in [(0.3, 0.5), (0.45, 0.5), (0.6, -0.5), (0.7, -0.5)] {
        let is = wave[(x * LONG as f32) as usize];
        assert!((is - y).abs() < 0.03, "{is} at {x}");
    }
    hand.undo();
    assert_eq!(hand.touched(), 0, "one thing to undo");
    assert!(hand.state().is_none());

    // With lines it is the last that counts, and it keeps to the rules.
    hand.press_on(&["Draw straight lines"]);
    hand.pick("Ruled along", "in 4");
    hand.pick("Ruled up", "in 4");
    hand.drag_by(&[at(0.02, 0.03), at(0.4, -0.9), at(0.48, 0.96)]);
    let wave = hand.own().tables[0].clone().unwrap().wave(0);
    for x in [0.1, 0.25, 0.4] {
        let is = wave[(x * LONG as f32) as usize];
        assert!((is - 2.0 * x).abs() < 0.01, "{is} at {x}");
    }
    hand.undo();
    assert!(hand.state().is_none());

    hand.press_on(&["Draw in steps"]);
    hand.drag(at(0.05, 0.5), at(0.9, 0.5));
    let wave = hand.own().tables[0].clone().unwrap().wave(0);
    assert!(wave.iter().all(|x| (x - 0.5).abs() < 0.01));
}

#[test]
fn a_harmonic_is_drawn_as_high_as_the_hand_goes() {
    let mut hand = Hand::on("Tables page");
    hand.press_on(&["Put a plain wave here"]);
    hand.click(hand.at("Sine"));
    let sine = hand.own().tables[0].clone().unwrap();
    let bars = hand.rect("Harmonic levels");
    // The third of thirty-two, half way up the sixty decibels.
    hand.click(bars.lerp_inside(vec2(2.5 / 32.0, 0.5)));
    let table = hand.own().tables[0].clone().unwrap();
    let all = table.frame(0);
    let level = |k: usize| 20.0 * waves::polar(all[k - 1]).0.log10();
    assert!(
        (level(3) - level(1) + 30.0).abs() < 1.0,
        "{}",
        level(3) - level(1)
    );
    assert!(level(2) < -80.0);
    // Where it begins: a quarter of a turn on.
    let bars = hand.rect("Harmonic phases");
    hand.click(bars.lerp_inside(vec2(2.5 / 32.0, 0.25)));
    let table = hand.own().tables[0].clone().unwrap();
    let phase = waves::polar(table.frame(0)[2]).1;
    assert!((phase - 0.5).abs() < 0.03, "{phase}");
    hand.undo();
    hand.undo();
    assert_eq!(hand.own().tables[0].as_deref(), Some(&*sine));
}

#[test]
fn frames_are_added_moved_let_go_of_and_deleted() {
    let mut hand = Hand::on("Tables page");
    hand.press_on(&["Put a plain wave here", "Begin again with one sine"]);
    let long = |hand: &Hand| hand.own().tables[0].as_ref().map(|t| t.long);
    assert_eq!(long(&hand), Some(1));
    for _ in 0..3 {
        hand.press_on(&["Add a frame"]);
    }
    hand.press_on(&["Put a plain wave here"]);
    hand.click(hand.at("Saw"));
    let keys = |hand: &Hand| {
        let own = hand.own();
        let table = own.tables[0].as_ref().unwrap();
        table.keys.iter().map(|k| k.at).collect::<Vec<_>>()
    };
    assert_eq!((long(&hand), keys(&hand)), (Some(4), vec![0, 1, 2, 3]));
    let saw = hand.own().tables[0].as_ref().unwrap().keys[3].wave.clone();

    // The last to the front.
    let row = hand.rect("Frame");
    let frame = |k: usize| row.left_center() + vec2(64.0 * (k as f32 + 0.5), 0.0);
    hand.drag(frame(3), frame(0));
    assert_eq!(hand.own().tables[0].as_ref().unwrap().keys[0].wave, saw);
    hand.undo();
    assert_eq!(hand.own().tables[0].as_ref().unwrap().keys[3].wave, saw);

    // The two in the middle come between the others, by their harmonics.
    for k in [1, 2] {
        hand.click(frame(k));
        hand.press_on(&["Let go of the frame"]);
    }
    assert_eq!((long(&hand), keys(&hand)), (Some(4), vec![0, 3]));
    hand.press_on(&["Between frames: Harmonics"]);
    let own = hand.own();
    assert_eq!(own.tables[0].as_ref().unwrap().between, Between::Harmonics);
    hand.press_on(&["Delete the frame"]);
    assert_eq!((long(&hand), keys(&hand)), (Some(3), vec![0, 2]));
    // And over as many as there can be.
    hand.pick("How many frames", "256");
    assert_eq!((long(&hand), keys(&hand)), (Some(256), vec![0, 255]));
    assert!(
        hand.state().unwrap().len() < 10_000,
        "two waves are two waves"
    );
}

#[test]
fn a_formula_makes_a_frame_or_all_of_them_and_says_what_is_wrong() {
    let mut hand = Hand::on("Tables page");
    let write = |hand: &mut Hand, text: &str| {
        hand.click(hand.at("Formula"));
        let all = egui::Modifiers::COMMAND;
        hand.h.key_press_modifiers(all, egui::Key::A);
        hand.h.run_steps(1);
        hand.h.event(egui::Event::Text(text.into()));
        hand.h.run_steps(2);
    };
    write(&mut hand, "sin(x) *");
    hand.press_on(&["Make every frame by the formula"]);
    assert!(hand.state().is_none(), "there is nothing to make");
    write(&mut hand, "square(x + t / 2)");
    hand.press_on(&["Make every frame by the formula"]);
    let own = hand.own();
    let table = own.tables[0].as_ref().unwrap();
    let first = tables::bank(tables::FIRST).unwrap().frames();
    assert_eq!((table.long, table.keys.len()), (first, first));
    assert!(table.wave(0)[100] > 0.9);
    assert!(table.wave(first - 1)[100] < -0.9);
    hand.undo();
    assert!(hand.state().is_none());
}

#[test]
fn a_table_is_asked_for_in_the_file_browser_and_played_once_it_is_there() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Squares.wav");
    let all = (1..=3)
        .map(|k| waves::plain(k))
        .map(|w| applause_session::wavetable::own::Wave::of(&w));
    let table = applause_session::wavetable::own::Table::new("Squares", all.collect());
    applause_session::wavetables::to_file(&path, &table).unwrap();

    let mut hand = Hand::on("Tables page");
    hand.press_on(&["Table of oscillator 2", "Import a table", "As the file is"]);
    let files = hand.h.state_mut().files.as_mut().expect("it asks which");
    files.name = path.to_string_lossy().into_owned();
    hand.h.run_steps(3);
    hand.press_on(&["Import"]);
    hand.h.run_steps(3);
    let own = hand.own();
    let back = own.tables[1].as_ref().expect("the second oscillator's");
    assert_eq!((back.name.as_str(), back.long), ("Squares", 3));
    assert_eq!(hand.set(osc(1, knob::TABLE)), Some(tables::OWN as f32));
    assert_eq!(hand.set(osc(1, knob::ON)), Some(1.0));
    hand.undo();
    assert_eq!(hand.touched(), 0, "one thing to undo");
}

/// What an oscillator plays becomes a table, warps and all, which it plays from then
/// on; and one that plays its table in grains goes on doing so with another.
#[test]
fn a_table_is_made_of_the_sound() {
    let mut hand = Hand::new();
    hand.dispatch(osc(1, knob::MODULE), Module::Stack as u8 as f32);
    hand.dispatch(osc(1, knob::DEPTH_1), 0.6);
    hand.press_on(&["Tables page", "Table of oscillator 2", "Make a table of the sound"]);
    let own = hand.own();
    let table = own.tables[1].as_ref().unwrap();
    assert_eq!((table.name.as_str(), table.long), ("FM stack", 64));
    assert_eq!(hand.set(osc(1, knob::MODULE)), Some(0.0));
    assert_eq!(hand.set(osc(1, knob::POSITION)), Some(0.6));
    hand.undo();
    assert!(hand.own().tables[1].is_none());
    assert_eq!(hand.set(osc(1, knob::MODULE)), Some(Module::Stack as u8 as f32));
    // There is nothing to be made of what is never the same twice.
    hand.dispatch(osc(1, knob::MODULE), Module::Cloud as u8 as f32);
    hand.h.run_steps(2);
    assert!(!hand.there("Make a table of the sound"));
    hand.click(hand.at("Change it: Upside down"));
    assert!(hand.own().tables[1].is_some());
    assert_eq!(hand.set(osc(1, knob::MODULE)), Some(Module::Cloud as u8 as f32));
}

/// Another sound like the one there is, as often as somebody likes, and each of them
/// one thing to undo.
#[test]
fn a_sound_is_varied_and_each_is_one_thing_to_undo() {
    let mut hand = Hand::new();
    let cutoff = |hand: &Hand| hand.set(osc(0, knob::POSITION));
    hand.press_on(&["Another sound like this one", "More"]);
    let first = cutoff(&hand);
    assert!(first.is_some_and(|x| x > 0.0 && x < 1.0), "{first:?}");
    hand.click(hand.at("A lot"));
    let second = cutoff(&hand);
    assert!(second != first && second.is_some());
    hand.undo();
    assert_eq!(cutoff(&hand), first);
    hand.undo();
    assert_eq!(cutoff(&hand), None);
}

#[test]
fn an_lfo_is_drawn_point_by_point() {
    let mut hand = Hand::on("LFO 1");
    hand.pick("LFO 1: Wave", "Drawn");
    let picture = hand.rect("LFO 1 drawing");
    let points = |hand: &Hand| hand.own().lfos[0].points.len();
    let before = points(&hand);
    hand.double(picture.lerp_inside(vec2(0.3, 0.25)));
    assert_eq!(points(&hand), before + 1);
    let made = hand.own().lfos[0].points.clone();
    let at = made.iter().position(|q| (q.x - 0.3).abs() < 0.03).unwrap();
    let point = hand.at(&format!("LFO 1 point {}", at + 1));
    hand.drag(point, point + vec2(0.0, 40.0));
    assert!(hand.own().lfos[0].points[at].y < made[at].y - 0.1);
    hand.undo();
    assert_eq!(hand.own().lfos[0].points, made, "one thing to undo");
    let ring = hand.at(&format!("LFO 1 bend {}", at + 1));
    hand.drag(ring, ring - vec2(0.0, 25.0));
    assert!(hand.own().lfos[0].points[at].bend != 0.0);
    hand.double(hand.at(&format!("LFO 1 point {}", at + 1)));
    assert_eq!(points(&hand), before, "two clicks take it away");

    // One that is no drawing becomes one.
    hand.press_on(&["LFO 2"]);
    let picture = hand.rect("LFO 2 drawing");
    hand.double(picture.lerp_inside(vec2(0.6, 0.5)));
    assert_eq!(hand.set(lfo(1) + turns::WAVE), Some(0.0));
    assert!(hand.own().lfos[1].points.len() > 3);
    hand.undo();
    assert!(hand.set(lfo(1) + turns::WAVE) != Some(0.0));

    // And in steps: across the middle, all as high.
    hand.press_on(&["Draw the LFO in steps"]);
    hand.drag(
        picture.lerp_inside(vec2(0.01, 0.2)),
        picture.lerp_inside(vec2(0.99, 0.2)),
    );
    let drawn = hand.own().lfos[1].clone();
    assert_eq!(drawn.points.len(), 17);
    assert!(drawn.points[..16].iter().all(|q| q.step && q.y > 0.75));
}

#[test]
fn a_chip_dropped_on_anything_moves_it_until_it_is_pulled_out() {
    let mut hand = Hand::new();
    // Its tab is what is dragged.
    hand.drag(hand.at("LFO 2"), hand.at("Oscillator 1: Position"));
    let to = dest::own(0, Module::Table);
    let (from, at, by) = hand.wire(0);
    assert_eq!((from, at), (source::LFO + 1, to));
    assert!(by > 0.0);
    // And so is what is in its picture.
    hand.drag(hand.at("Velocity moves"), place(&hand, "Oscillator 1 picture", 0));
    assert_eq!((hand.wire(1).0, hand.wire(1).1), (source::VELOCITY, to));
    hand.undo();
    assert_eq!(hand.wire(1).0, 0);

    // The list has it as well, and what else there is to say about it.
    hand.press_on(&["Modulation page"]);
    let b = board();
    let name = |id: u32| p::all().iter().find(|i| i.id == id).unwrap().name.clone();
    hand.pick(&name(b.via(0).unwrap()), "Wheel");
    assert_eq!(hand.set(b.via(0).unwrap()), Some(source::WHEEL as f32));
    let bend = hand.at(&name(b.curve(0).unwrap()));
    hand.drag(bend, bend - vec2(0.0, 30.0));
    assert!(hand.set(b.curve(0).unwrap()).unwrap() > 0.05);
    let bar = hand.at("Slot 1 amount");
    hand.drag(bar, bar - vec2(0.0, 20.0));
    assert!(hand.wire(0).2 > by);
    hand.press_on(&["Clear slot 1"]);
    assert_eq!(hand.wire(0).0, 0);
    assert_eq!(
        hand.set(b.via(0).unwrap()),
        Some(0.0),
        "with nothing left of it"
    );
}

/// The `k`th of the four places that a picture has for a chip.
fn place(hand: &Hand, picture: &str, k: usize) -> Pos2 {
    let rect = hand.rect(picture);
    rect.lerp_inside(vec2((k as f32 + 0.5) / 4.0, 0.5))
}

/// An oscillator is dragged on to another like anything else that moves
/// something, and there is nothing more to it: it need not be switched on, and
/// nobody hears it until somebody wants to.
#[test]
fn one_oscillator_is_dragged_on_to_another() {
    let mut hand = Hand::new();
    let two = "Oscillator 2: On";
    assert!(!hand.there("Oscillator 2: Position"));
    hand.drag(hand.at(two), place(&hand, "Oscillator 1 picture", 1));
    let phase = dest::push(0, dest::TURNS);
    assert_eq!(hand.wire(0), (source::OSC + 1, phase, 0.18));
    let on = |hand: &Hand, n: usize| hand.set(osc(n, knob::ON)).unwrap_or(0.0) == 1.0;
    assert!(!on(&hand, 1));
    // It is there to be set, but for how loud it is.
    assert!(hand.there("Oscillator 2: Position"));
    assert!(!hand.there("Oscillator 2: Level"));
    // What says how much of it there is is dropped on its tag.
    let b = board();
    let info = |id: u32| p::all().iter().find(|i| i.id == id).unwrap();
    let tag = hand.at(&info(b.amount(0)).name);
    hand.drag(hand.at("Envelope 2"), tag);
    assert_eq!(hand.set(b.via(0).unwrap()), Some((source::ENV + 1) as f32));
    // And it moves others when it is moved itself, heard or not.
    hand.drag(hand.at("LFO 1"), place(&hand, "Oscillator 2 picture", 2));
    assert_eq!(hand.wire(1).1, dest::push(1, dest::FREQUENCY));
    assert!(!on(&hand, 1));
    hand.press_on(&["Hear oscillator 2"]);
    assert!(on(&hand, 1) && hand.there("Oscillator 2: Level"));
    for _ in 0..4 {
        hand.undo();
    }
    assert_eq!(hand.touched(), 0, "a thing to undo each");
}

/// What something is connected to is turned on with it, if it is not there.
#[test]
fn what_is_connected_works() {
    let mut hand = Hand::new();
    hand.drag(hand.at("LFO 1"), place(&hand, "Oscillator 3 picture", 3));
    assert_eq!(hand.wire(0).1, dest::push(2, dest::RING));
    assert_eq!(hand.set(osc(2, knob::ON)), Some(1.0));
    hand.undo();
    assert_eq!(hand.touched(), 0, "one thing to undo");
    // A filter that has no kind gets one.
    hand.drag(hand.at("Noise"), hand.at("Filter 1 response"));
    assert_eq!(hand.wire(0).0, source::NOISE);
    assert_eq!(hand.wire(0).1, dest::filter(0, dest::CUTOFF));
    let kind = filters::Kind::Low24 as u8 as f32;
    assert_eq!(hand.set(filter(0, side::KIND)), Some(kind));
}

/// A project from before what makes a sound could be in a slot has knobs for
/// it. Those have a tag as well, to be pulled out by.
#[test]
fn what_was_once_a_table_of_its_own_is_among_the_rest() {
    let mut hand = Hand::new();
    hand.dispatch(cell(0, 1), 0.4);
    let info = p::all().iter().find(|i| i.id == cell(0, 1)).unwrap();
    let tag = hand.at(&info.name);
    hand.drag(tag, tag - vec2(0.0, 20.0));
    assert!(hand.set(cell(0, 1)).unwrap() > 0.45);
    hand.press_on(&["Disconnect Oscillator 2 from Oscillator 1: Phase"]);
    assert_eq!(hand.set(cell(0, 1)), Some(0.0));
    assert!(!hand.there(&info.name));
}

#[test]
fn a_filter_is_dragged_by_its_node() {
    let mut hand = Hand::on("Filter 2");
    hand.pick("Filter 2: Kind", "Ladder");
    let node = hand.at("Filter 2 node");
    hand.drag(node, node + vec2(-50.0, -12.0));
    let at = |what: u32| hand.set(filter(1, what)).unwrap();
    assert!(at(side::CUTOFF) < 1_500.0, "{}", at(side::CUTOFF));
    assert!(at(side::RESONANCE) > 0.15, "{}", at(side::RESONANCE));
    hand.undo();
    assert_eq!(hand.touched(), 1);
}

#[test]
fn an_effect_is_moved_past_the_next() {
    let mut hand = Hand::on("Effects page");
    let names = rack::names();
    hand.press_on(&[&format!("{} later", names[0])]);
    let place = |hand: &Hand, n: usize| hand.set(rack::unit(n) + rack::PLACE);
    assert_eq!((place(&hand, 0), place(&hand, 1)), (Some(2.0), Some(1.0)));
    hand.undo();
    assert_eq!(hand.touched(), 0, "one thing to undo");
}

#[test]
fn a_sound_is_one_click_the_next_another_and_each_one_undo() {
    let mut hand = Hand::new();
    let all = presets();
    let on = |hand: &Hand, k: usize| {
        let same = |s: &(u32, f32)| hand.set(s.0).is_some_and(|v| (v - s.1).abs() < 1e-6);
        let drawn = hand.state().as_deref() == all[k].state.as_deref();
        drawn && all[k].sets.iter().all(same) && hand.touched() == all[k].sets.len()
    };
    let first = all.iter().position(|p| p.state.is_some()).unwrap();
    hand.click(hand.at("Which sound"));
    hand.h.get_by_label(all[first].name).scroll_to_me();
    hand.h.run_steps(4);
    hand.h.get_by_label(all[first].name).click();
    hand.h.run_steps(30);
    assert!(on(&hand, first), "with what is drawn in it");
    hand.click(hand.at("Next sound"));
    assert!(on(&hand, first + 1), "with nothing left of the last");
    hand.click(hand.at("Last sound"));
    assert!(on(&hand, first));
    for _ in 0..3 {
        hand.undo();
    }
    assert_eq!(hand.touched(), 0);
    assert!(hand.state().is_none());
}

/// What goes where from a box of the graph, as the project has it.
fn goes(hand: &Hand, from: u8) -> Vec<u8> {
    let rest = |id| p::all().iter().find(|i| i.id == id).unwrap().default;
    let plan = graph::sketch(|id| hand.set(id).unwrap_or_else(|| rest(id)));
    let all = plan.ways().into_iter().filter(|f| f.from == from);
    all.map(|f| f.to).collect()
}

/// Both filters, a source in shares, an effect in one of them.
#[test]
fn the_graph_shows_the_shares_and_a_wire_takes_their_place() {
    use graph::{fx, FILTER_1, FILTER_2, OSC};
    let mut hand = Hand::new();
    hand.dispatch(filter(0, side::KIND), 1.0);
    hand.dispatch(filter(1, side::KIND), 1.0);
    hand.dispatch(osc(0, knob::TO), 0.25);
    hand.press_on(&["Graph page"]);
    assert_eq!(goes(&hand, OSC), [FILTER_1, FILTER_2]);
    hand.pick("Oscillator 1 to Filter 2", "Drive");
    assert_eq!(goes(&hand, OSC), [FILTER_1, fx(0)]);
    assert_eq!(goes(&hand, fx(0)), [FILTER_2]);
    let sketch = graph::sketch(|id| hand.set(id).unwrap_or(0.0));
    let ways = sketch.ways();
    let level = |to: u8| sketch.level(ways.iter().find(|f| f.from == OSC && f.to == to).unwrap());
    assert!((level(FILTER_1) - 0.75).abs() < 0.01 && (level(fx(0)) - 0.25).abs() < 0.01);
    hand.click(hand.at("Drive box"));
    hand.drag(hand.at("LFO 1"), hand.at("effect 1 knob 1"));
    assert_eq!((hand.wire(0).0, hand.wire(0).1), (source::LFO, dest::FX));
    hand.click(hand.at("Take it out"));
    assert_eq!((goes(&hand, fx(0)), hand.wire(0).0), (vec![], 0));
    // And nothing of the graph is left.
    assert_eq!(goes(&hand, OSC), [FILTER_1, FILTER_2]);
    assert!(!hand.there("Take the whole graph out"));
}

type Left = Vec<&'static applause_session::ParamInfo>;

/// Take out of `left` all that are to be seen now.
fn look(hand: &Hand, left: &mut Left) {
    left.retain(|i| {
        // What is picked of a few has its values in its names.
        let first = i.choices.first();
        let pill = first.is_some_and(|c| hand.there(&format!("{}: {}", i.name, c.1)));
        !(pill || hand.there(&i.name))
    });
}

#[test]
fn every_knob_can_be_got_at() {
    let mut hand = Hand::new();
    let mut left: Left = p::all()
        .iter()
        // The slots are in the list, which has the rest of one when something
        // is in it; and what pushes what is in those.
        .filter(|i| !(p::ROUTES..rack::unit(0)).contains(&i.id))
        .filter(|i| !(cell(0, 0)..=way(2, 6)).contains(&i.id))
        // The graph is drawn: see the test of it.
        .filter(|i| !graph::SHAPE.ids().contains(&i.id))
        .collect();
    let modules = Module::NAMES;
    for n in 0..3 {
        hand.dispatch(osc(n, knob::ON), 1.0);
        for m in 0..modules.len() {
            hand.dispatch(osc(n, knob::MODULE), m as f32);
            look(&hand, &mut left);
        }
        // What does nothing as things are is not there: there are copies to
        // set once there are several, and a second warp after a first.
        hand.dispatch(osc(n, knob::COPIES), 3.0);
        hand.dispatch(osc(n, knob::MODULE), Module::Table as u8 as f32);
        hand.dispatch(osc(n, knob::WARP_A), 1.0);
        look(&hand, &mut left);
        hand.dispatch(osc(n, knob::WARP_B), 1.0);
        look(&hand, &mut left);
        hand.press_on(&[&format!("More of oscillator {}", n + 1)]);
        look(&hand, &mut left);
        hand.press_on(&[&format!("More of oscillator {}", n + 1)]);
    }
    // And it can go past the filters, or to the second, once there are two.
    for n in 0..2 {
        let name = format!("Filter {}", n + 1);
        hand.press_on(&[&name]);
        look(&hand, &mut left);
        hand.pick(&format!("{name}: Kind"), "Ladder");
        look(&hand, &mut left);
    }
    for n in 0..3 {
        look(&hand, &mut left);
        hand.press_on(&[&format!("More of oscillator {}", n + 1)]);
        look(&hand, &mut left);
    }
    for (tab, on) in [("Sub", p::SUB), ("Noise", p::NOISE)] {
        hand.press_on(&[tab]);
        hand.dispatch(on, 1.0);
        look(&hand, &mut left);
    }
    hand.dispatch(p::VIBRATO, 0.5);
    look(&hand, &mut left);
    for n in 1..=4 {
        hand.press_on(&[&format!("Envelope {n}")]);
        look(&hand, &mut left);
    }
    for n in 0..4 {
        hand.press_on(&[&format!("LFO {}", n + 1)]);
        look(&hand, &mut left);
        for sync in [1.0, 2.0] {
            hand.dispatch(lfo(n) + turns::SYNC, sync);
            look(&hand, &mut left);
        }
    }
    hand.press_on(&["Effects page"]);
    for n in 0..rack::UNITS {
        hand.dispatch(rack::unit(n) + rack::ON, 1.0);
    }
    look(&hand, &mut left);
    let left: Vec<&str> = left.iter().map(|i| i.name.as_str()).collect();
    assert!(left.is_empty(), "{left:?}");
    let face = applause_studio::faces::place(&hand.h.ctx, ID).unwrap();
    println!("{} by {}", face.width(), face.height());
}

/// Every oscillator on, both filters, all the slots and every effect in use.
fn busy() -> Vec<(u32, f32)> {
    let mut sets = Vec::new();
    for n in 0..3 {
        sets.extend([
            (osc(n, knob::ON), 1.0),
            (osc(n, knob::TABLE), 5.0 + 9.0 * n as f32),
            (osc(n, knob::POSITION), 0.2 + 0.3 * n as f32),
            (osc(n, knob::COPIES), 5.0),
            (osc(n, knob::WARP_A), 2.0),
            (osc(n, knob::AMOUNT_A), 0.4),
        ]);
    }
    for to in 0..5 {
        for from in 0..7 {
            sets.push((cell(to, from), 0.5 - 0.03 * (to * 7 + from) as f32));
        }
    }
    for n in 0..2 {
        sets.extend([
            (filter(n, side::KIND), 9.0),
            (filter(n, side::RESONANCE), 0.6),
        ]);
    }
    sets.extend((0..rack::UNITS).map(|n| (rack::unit(n) + rack::ON, 1.0)));
    let b = board();
    for n in 0..b.slots {
        let to = 1 + (n as usize * 11) % (b.dests.len() - 1);
        let d = &b.dests[to];
        sets.extend([
            (b.source(n), (1 + n % 28) as f32),
            (b.dest(n), to as f32),
            (b.amount(n), d.amount(d.usual)),
            (b.via(n).unwrap(), (n % 5) as f32),
        ]);
    }
    sets
}

/// What `faces_speed.rs` asks of every face as it starts, asked of every page
/// with everything in use. The time is to be the same; a page with a hundred
/// and sixty places to pick from may take more shapes.
#[test]
fn with_everything_in_use_it_is_drawn_in_a_fraction_of_a_frame() {
    let pages: [&[&str]; 8] = [
        &[],
        &["Envelope 1"],
        &["LFO 1"],
        &["Sub", "Key curve"],
        &["Noise", "More of oscillator 1", "More of oscillator 2"],
        &["Modulation page"],
        &["Effects page"],
        &["Tables page"],
    ];
    for page in pages {
        let mut hand = Hand::new();
        for (param, value) in busy() {
            hand.dispatch(param, value);
        }
        hand.press_on(page);
        let mut frames = |open: bool| {
            hand.h.state_mut().editors.retain(|_| false);
            if open {
                hand.h.state_mut().editors.push(ID);
            }
            hand.h.run_steps(10);
            let took = (0..30)
                .map(|_| {
                    let began = clock::now();
                    hand.h.step();
                    began.elapsed()
                })
                .min();
            (took.unwrap(), hand.h.output().shapes.len())
        };
        let mut shapes = 0;
        let (cost, most) = clock::over(Duration::from_millis(14), || {
            let (closed, bare) = frames(false);
            let (open, all) = frames(true);
            shapes = all - bare;
            (closed, open)
        });
        println!("{page:?}: {cost:?} and {shapes} shapes");
        assert!(cost < most, "{page:?}: {cost:?} of {most:?}");
        assert!(shapes < 800, "{page:?}: {shapes}");
    }
}
