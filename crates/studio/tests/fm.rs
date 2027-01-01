//! **The FM synth's window, with a hand on the mouse**: turning the matrix,
//! pulling arrows, dropping chips, picking patterns; whether every knob can be
//! got at; what a frame of it costs with everything in use; and what it looks
//! like.
//!
//! `cargo test -p applause-studio --test fm -- --nocapture` for the frame times.

mod rig;

use applause_studio_shared as _;

/// The time this thread was given, which a busy machine does not stretch.
#[path = "../../dsp/tests/measure/clock.rs"]
mod clock;

use std::time::Duration;

use applause_model::ids::ProcessorId;
use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
use applause_session::fm::algorithms::ALGORITHMS;
use applause_session::fm::params::{self as p, cell, knob, op};
use applause_session::fm::presets::presets;
use applause_session::fm::{board, dest, graph, source};
use applause_session::parts::env::knob as env;
use applause_studio::theme::Theme;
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
            plugin: PluginRef::Builtin(BuiltinId::Fm),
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

    /// With the matrix as dots and arrows.
    fn map() -> Self {
        let mut hand = Self::new();
        hand.click(hand.at("Map of who modulates whom"));
        hand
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

    /// One of a list that drops down.
    fn pick(&mut self, list: &str, name: &str) {
        self.click(self.at(list));
        let all = self.h.get_all_by_label(name);
        let at = all.last().unwrap().rect().center();
        self.click(at);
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
fn a_cell_is_dragged_up_and_down_and_cleared_with_two_clicks() {
    let mut hand = Hand::new();
    let at = hand.at("3 → 1");
    hand.drag(at, at - vec2(0.0, 40.0));
    let up = hand.set(cell(0, 2)).unwrap();
    assert!((0.1..0.9).contains(&up), "{up}");
    hand.undo();
    assert_eq!(hand.touched(), 0, "one thing to undo");
    hand.drag(at, at + vec2(0.0, 40.0));
    assert!(hand.set(cell(0, 2)).unwrap() < -0.1, "and it goes under");
    hand.double(at);
    assert_eq!(hand.set(cell(0, 2)).unwrap_or(0.0), 0.0);

    // Nothing is nothing, also where it begins with something.
    hand.double(hand.at("2 → 1"));
    assert_eq!(hand.set(cell(0, 1)), Some(0.0));
    let itself = hand.at("4 feedback");
    hand.drag(itself, itself - vec2(0.0, 40.0));
    assert!(hand.set(cell(3, 3)).unwrap() > 0.1);
    // What is heard of one is there and beside its wave, and is one knob.
    let heard = hand.at("Operator 5 heard");
    hand.drag(heard, heard - vec2(0.0, 40.0));
    assert!(hand.set(op(4, knob::OUTPUT)).unwrap() > 0.1);
}

#[test]
fn a_cell_has_the_menu_every_knob_has() {
    let mut hand = Hand::new();
    let shown = |hand: &Hand| hand.h.query_all_by_label_contains("utomat").count();
    let before = shown(&hand);
    hand.once(hand.at("6 → 2"), PointerButton::Secondary);
    hand.h.run_steps(4);
    assert!(shown(&hand) > before);
}

#[test]
fn an_arrow_is_pulled_from_one_operator_to_another() {
    let mut hand = Hand::map();
    let dot = |n: usize| format!("Operator {n}: pull an arrow");
    hand.drag(hand.at(&dot(5)), hand.at(&dot(3)));
    let first = hand.set(cell(2, 4)).unwrap();
    assert!(first > 0.0);
    assert_eq!(hand.touched(), 1);
    // The same again is nothing, and let go of over nobody it is nothing.
    hand.drag(hand.at(&dot(5)), hand.at(&dot(3)));
    assert_eq!(hand.set(cell(2, 4)), Some(first));
    let middle = hand.at(&dot(5)) + (hand.at(&dot(1)) - hand.at(&dot(5))) * 0.5;
    hand.drag(hand.at(&dot(5)), middle);
    assert_eq!(hand.touched(), 1);

    // Out and back again is itself.
    let at = hand.at(&dot(7));
    hand.click(at);
    assert_eq!(hand.touched(), 1, "a click is not an arrow");
    hand.drag_by(&[at, at - vec2(50.0, 0.0), at]);
    assert!(hand.set(cell(6, 6)).unwrap() > 0.0);

    // The number on it is a knob.
    let badge = hand.at("5 → 3");
    hand.drag(badge, badge - vec2(0.0, 30.0));
    assert!(hand.set(cell(2, 4)).unwrap() > first);
    hand.undo();
    assert_eq!(hand.set(cell(2, 4)), Some(first), "one thing to undo");
    hand.double(hand.at("5 → 3"));
    assert_eq!(hand.set(cell(2, 4)).unwrap_or(0.0), 0.0);
    assert!(!hand.there("5 → 3"), "and it is gone");
}

#[test]
fn a_pattern_is_one_click_and_one_undo() {
    let mut hand = Hand::new();
    let cell = hand.at("7 → 6");
    hand.drag(cell, cell - vec2(0.0, 40.0));
    for a in ALGORITHMS.iter().take(3) {
        hand.click(hand.at("Patterns to begin with"));
        hand.click(hand.at(&format!("Pattern: {}", a.name)));
        for (param, value) in a.sets() {
            let is = hand.set(param).unwrap_or_else(|| {
                let all = p::all().iter();
                let mut one = all.filter(|i| i.id == param);
                one.next().unwrap().default
            });
            assert!((is - value).abs() < 1e-6, "{}: {param}", a.name);
        }
        hand.undo();
        assert_eq!(hand.touched(), 1, "{}", a.name);
    }
}

#[test]
fn a_chip_dropped_on_anything_moves_it_until_it_is_pulled_out() {
    let mut hand = Hand::new();
    let to = |what: usize, n: usize| dest::op(what, n);
    hand.drag(hand.at("LFO 2 moves"), hand.at("Operator 1: Level"));
    let (from, at, by) = hand.wire(0);
    assert_eq!((from, at), (source::LFO + 1, to(dest::LEVEL, 0)));
    assert!(by > 0.0);
    // The same again is nothing; a cell and a picture take one too.
    hand.drag(hand.at("LFO 2 moves"), hand.at("Operator 1: Level"));
    assert_eq!(hand.wire(1).0, 0);
    hand.drag(hand.at("Velocity moves"), hand.at("8 → 2"));
    assert_eq!(hand.wire(1).0, source::VELOCITY);
    assert_eq!(hand.wire(1).1, dest::CELLS + 8 + 7);
    hand.drag(hand.at("Macro 2 moves"), hand.at("Operator 1 wave"));
    assert_eq!(hand.wire(2).0, source::MACROS + 1);
    assert_eq!(hand.wire(2).1, to(dest::PLACE, 0));
    hand.undo();
    assert_eq!(hand.wire(2).0, 0);

    let b = board();
    let info = |id: u32| p::all().iter().find(|i| i.id == id).unwrap();
    let amount = &info(b.amount(0)).name;
    let tag = hand.at(amount);
    hand.drag(tag, tag + vec2(0.0, 60.0));
    assert!(hand.wire(0).2 < by);
    hand.undo();
    assert!((hand.wire(0).2 - by).abs() < 1e-6, "one thing to undo");
    hand.click(hand.at("Disconnect LFO 2 from Operator 1: Level"));
    assert_eq!(hand.wire(0).0, 0);
    assert!(!hand.there(amount));
}

/// The tab of one is its chip, and so is its dot.
#[test]
fn an_operator_goes_on_to_a_knob_as_any_chip_does() {
    let mut hand = Hand::new();
    hand.drag(hand.at("Operator 4"), hand.at("Operator 1: Level"));
    let to = |what: usize, n: usize| dest::op(what, n);
    assert_eq!(hand.wire(0).0, source::OP + 3);
    assert_eq!(hand.wire(0).1, to(dest::LEVEL, 0));
    assert!(hand.wire(0).2 > 0.0);
    assert!(hand.there("Operator 1 wave"), "and is not picked for that");
    hand.undo();
    assert_eq!(hand.touched(), 0, "one thing to undo");

    // What has to be on for it comes on with it.
    hand.drag(hand.at("Operator 4"), hand.at("Cutoff"));
    assert_eq!(hand.wire(0).0, source::OP + 3);
    assert_eq!(hand.wire(0).1, dest::CUTOFF);
    assert_eq!(hand.set(p::FILTER), Some(2.0));
    hand.undo();
    assert_eq!(hand.touched(), 0);
    hand.drag(hand.at("LFO 1 moves"), hand.at("The filter"));
    assert_eq!(hand.wire(0).1, dest::CUTOFF);
    assert_eq!(hand.set(p::FILTER), Some(2.0));
    hand.undo();

    // All it can move is under the other button.
    hand.once(hand.at("Operator 6"), PointerButton::Secondary);
    hand.h.run_steps(4);
    hand.h.get_by_label("Pitch").click();
    hand.h.run_steps(30);
    assert_eq!(hand.wire(0).0, source::OP + 5);
    assert_eq!(hand.wire(0).1, dest::PITCH);

    let mut hand = Hand::map();
    hand.drag(hand.at("Operator 5: pull an arrow"), hand.at("Resonance"));
    assert_eq!(hand.wire(0).0, source::OP + 4);
    assert_eq!(hand.wire(0).1, dest::RESONANCE);
    hand.drag(hand.at("Filter page"), hand.at("Volume"));
    assert_eq!(hand.wire(1).0, source::FILTER);
    assert_eq!(hand.wire(1).1, dest::VOLUME);
}

/// Wherever an operator is drawn, another that is let go of on it modulates it.
#[test]
fn an_operator_on_an_operator_is_the_matrix() {
    let mut hand = Hand::new();
    hand.drag(hand.at("Operator 6"), hand.at("Operator 2"));
    assert!(hand.set(cell(1, 5)).unwrap() > 0.0);
    assert_eq!(hand.touched(), 1);
    assert_eq!(hand.wire(0).0, 0);
    // Anything else moves its level.
    hand.drag(hand.at("Wheel moves"), hand.at("Operator 2"));
    assert_eq!(hand.wire(0).1, dest::op(dest::LEVEL, 1));

    let mut hand = Hand::map();
    let dot = |n: usize| format!("Operator {n}: pull an arrow");
    hand.drag(hand.at(&dot(3)), hand.at(&dot(6)));
    assert!(hand.set(cell(5, 2)).unwrap() > 0.0, "up as well as down");
    hand.drag(hand.at("Operator 8"), hand.at(&dot(1)));
    assert!(hand.set(cell(0, 7)).unwrap() > 0.0);
    assert_eq!(hand.touched(), 2);
    assert_eq!(hand.wire(0).0, 0);

    // One that is off is on for that, and the whole of it is one thing.
    hand.click(hand.at(&dot(4)));
    hand.click(hand.at("Operator 4: On"));
    assert_eq!(hand.set(op(3, knob::ON)), Some(0.0));
    hand.drag(hand.at(&dot(4)), hand.at(&dot(5)));
    assert!(hand.set(cell(4, 3)).unwrap() > 0.0);
    assert_eq!(hand.set(op(3, knob::ON)), Some(1.0));
    hand.undo();
    assert_eq!(hand.set(op(3, knob::ON)), Some(0.0));
    hand.click(hand.at("Table of who modulates whom"));
    let at = hand.at("4 → 2");
    hand.drag(at, at - vec2(0.0, 30.0));
    assert!(hand.set(cell(1, 3)).unwrap() > 0.1);
    assert_eq!(hand.set(op(3, knob::ON)), Some(1.0));
    hand.undo();
    assert_eq!(hand.set(op(3, knob::ON)), Some(0.0));
    assert_eq!(hand.set(cell(1, 3)).unwrap_or(0.0), 0.0);
}

/// One that is off and moves something can be set like any other, and what is off
/// and moves nothing cannot.
#[test]
fn an_operator_that_moves_something_is_there_without_being_on() {
    let mut hand = Hand::new();
    hand.click(hand.at("Operator 3"));
    hand.click(hand.at("Operator 3: On"));
    let level = hand.at("Operator 3: Level");
    hand.drag(level, level + vec2(0.0, 40.0));
    assert_eq!(hand.touched(), 1);
    hand.drag(hand.at("Operator 3"), hand.at("Volume"));
    assert_eq!(hand.wire(0).0, source::OP + 2);
    assert_eq!(hand.set(op(2, knob::ON)), Some(0.0), "nor is it turned on");
    hand.drag(level, level + vec2(0.0, 40.0));
    assert!(hand.set(op(2, knob::LEVEL)).unwrap() < 0.9);
}

#[test]
fn a_chip_has_a_list_of_everything_it_can_move() {
    let mut hand = Hand::new();
    hand.click(hand.at("Wheel moves"));
    hand.h.get_by_label("Pitch").click();
    hand.h.run_steps(30);
    assert_eq!(hand.wire(0).0, source::WHEEL);
    assert_eq!(hand.wire(0).1, dest::PITCH);
    // An operator's are under its name.
    hand.click(hand.at("Wheel moves"));
    let heading = hand.h.get_all_by_label_contains("Operator 6").last();
    let heading = heading.unwrap().rect().center();
    hand.click(heading);
    hand.h.get_by_label("Level").click();
    hand.h.run_steps(30);
    assert_eq!(hand.wire(1).1, dest::op(dest::LEVEL, 5));
}

#[test]
fn an_operator_is_picked_by_its_number_and_its_wave_and_envelope_dragged() {
    let mut hand = Hand::new();
    hand.click(hand.at("Operator 4"));
    hand.click(hand.at("Next wave"));
    assert_eq!(hand.set(op(3, knob::WAVE)), Some(1.0));
    hand.click(hand.at("Next wave"));
    let picture = hand.rect("Operator 4 wave");
    let from = picture.center();
    hand.drag(from, from + vec2(0.4 * picture.width(), 0.0));
    let place = hand.set(op(3, knob::PLACE)).unwrap();
    assert!((0.3..0.6).contains(&place), "{place}");
    hand.undo();
    assert_eq!(hand.set(op(3, knob::PLACE)), None, "one thing to undo");

    let before = hand.touched();
    let corner = hand.at("Operator 4 sustain corner");
    hand.drag(corner, corner + vec2(20.0, 20.0));
    let at = |hand: &Hand, what: u32| hand.set(op(3, knob::ENVELOPE) + what);
    assert!(at(&hand, env::FALL).unwrap() > 1.5);
    assert!(at(&hand, env::SUSTAIN).unwrap() < 0.7);
    assert_eq!(hand.touched(), before + 2);
    hand.undo();
    assert_eq!(hand.touched(), before);
    let bend = hand.at("Operator 4 rise");
    hand.drag(bend, bend - vec2(0.0, 25.0));
    assert!(at(&hand, env::RISES).unwrap() > 0.2, "up is up");
    // And by its number over the table.
    hand.click(hand.at("Operator 7, from"));
    assert!(hand.there("Operator 7 wave"));
}

#[test]
fn the_filter_is_dragged_by_its_node() {
    let mut hand = Hand::new();
    assert!(!hand.there("filter node"), "there is nothing to drag yet");
    hand.click(hand.at("Filter: Low 24"));
    assert_eq!(hand.set(p::FILTER), Some(2.0));
    let node = hand.at("filter node");
    hand.drag(node, node + vec2(-60.0, -8.0));
    let (hz, q) = (
        hand.set(p::CUTOFF).unwrap(),
        hand.set(p::RESONANCE).unwrap(),
    );
    assert!(hz < 3_000.0 && q > 0.9, "{hz} {q}");
    hand.undo();
    assert_eq!(hand.touched(), 1);
}

#[test]
fn the_filter_is_on_as_soon_as_a_knob_of_it_is_turned() {
    let mut hand = Hand::new();
    let cutoff = hand.at("Cutoff");
    hand.drag(cutoff, cutoff + vec2(0.0, 40.0));
    assert_eq!(hand.set(p::FILTER), Some(2.0));
    assert!(hand.set(p::CUTOFF).unwrap() < 10_000.0);
    hand.undo();
    assert_eq!(hand.touched(), 0, "one thing to undo");
    // Its envelope can move something else, and says nothing about it.
    let attack = hand.at("Filter envelope: Attack");
    hand.drag(attack, attack - vec2(0.0, 40.0));
    assert_eq!((hand.touched(), hand.set(p::FILTER)), (1, None));
}

#[test]
fn an_lfo_is_free_in_the_songs_time_or_the_notes() {
    let mut hand = Hand::new();
    hand.click(hand.at("LFOs page"));
    assert!(hand.there("LFO 2: Rate") && !hand.there("LFO 2: Times the note"));
    hand.pick("LFO 2: Sync", "Note");
    let sync = p::lfo(1) + p::lfo::SYNC;
    assert_eq!(hand.set(sync), Some(2.0));
    let times = hand.at("LFO 2: Times the note");
    hand.drag(times, times - vec2(0.0, 40.0));
    assert!(hand.set(p::lfo(1) + p::lfo::RATIO).unwrap() > 3.0);
    assert!(
        !hand.there("LFO 2: Runs: Together"),
        "it has no song to keep to"
    );
    // What moves its rate has the same knob.
    hand.drag(hand.at("Key moves"), hand.at("LFO 2: Times the note"));
    assert_eq!(hand.wire(0).1, dest::LFO_RATE + 1);
    hand.pick("LFO 2: Sync", "Song");
    assert_eq!(hand.set(sync), Some(1.0));
    assert!(hand.there("LFO 2: Division"));
}

#[test]
fn a_sound_is_one_click_the_next_another_and_each_one_undo() {
    let mut hand = Hand::new();
    let all = presets();
    let on = |hand: &Hand, k: usize| {
        let same = |s: &(u32, f32)| hand.set(s.0).is_some_and(|v| (v - s.1).abs() < 1e-6);
        all[k].sets.iter().all(same) && hand.touched() == all[k].sets.len()
    };
    hand.click(hand.at("Which sound"));
    hand.h.get_by_label("Growl").scroll_to_me();
    hand.h.run_steps(4);
    hand.h.get_by_label("Growl").click();
    hand.h.run_steps(30);
    let at = all.iter().position(|p| p.name == "Growl").unwrap();
    assert!(on(&hand, at));
    hand.click(hand.at("Next sound"));
    assert!(on(&hand, at + 1), "with nothing left of the last");
    hand.click(hand.at("Last sound"));
    assert!(on(&hand, at));
    for _ in 0..3 {
        hand.undo();
    }
    assert_eq!(hand.touched(), 0);
}

#[test]
fn every_knob_can_be_got_at() {
    let mut hand = Hand::new();
    let mut left: Vec<&applause_session::ParamInfo> = p::all()
        .iter()
        // The slots are the tags, which are there when something is in them.
        // And the graph has a page of its own, whose knobs are there with a box.
        .filter(|i| i.id < p::ROUTES)
        .collect();
    let look = |hand: &Hand, left: &mut Vec<&applause_session::ParamInfo>| {
        left.retain(|i| {
            // What is picked of a few has its values in its names.
            let first = i.choices.first();
            let pill = first.is_some_and(|c| hand.there(&format!("{}: {}", i.name, c.1)));
            !(pill || hand.there(&i.name))
        });
    };
    for page in ["Filter", "LFOs", "Free envelope", "Playing"] {
        hand.click(hand.at(&format!("{page} page")));
        look(&hand, &mut left);
        for sync in ["Song", "Note"].iter().filter(|_| page == "LFOs") {
            for n in 1..=3 {
                hand.pick(&format!("LFO {n}: Sync"), sync);
            }
            look(&hand, &mut left);
        }
    }
    for n in 1..=8 {
        hand.click(hand.at(&format!("Operator {n}")));
        look(&hand, &mut left);
        hand.click(hand.at(&format!("Operator {n}: Tuned by: Hz")));
        look(&hand, &mut left);
    }
    let left: Vec<&str> = left.iter().map(|i| i.name.as_str()).collect();
    assert!(left.is_empty(), "{left:?}");
    let face = applause_studio::faces::place(&hand.h.ctx, ID).unwrap();
    println!("{} by {}", face.width(), face.height());
}

/// Every operator another wave, half the matrix in use, and nine slots.
fn busy() -> Vec<(u32, f32)> {
    let mut sets = Vec::new();
    for k in 0..8 {
        let x = k as f32;
        sets.extend([
            (cell((k * 3 + 1) % 8, k), 0.5 - 0.13 * x),
            (cell(k, (k * 5 + 2) % 8), 0.1 + 0.1 * x),
            (cell(k, k), if k % 3 == 0 { -0.4 } else { 0.25 }),
            (op(k, knob::OUTPUT), if k % 2 == 0 { 0.5 } else { 0.0 }),
            (op(k, knob::WAVE), 5.0 + 3.0 * x),
            (op(k, knob::PLACE), 0.4),
            (op(k, knob::PLACE_ENV), 0.3),
            (op(k, knob::PLACE_LFO), 0.2),
            (op(k, knob::COARSE), x),
            (op(k, knob::ENVELOPE + env::ATTACK), 0.02 * (x + 1.0)),
            (op(k, knob::ENVELOPE + env::SUSTAIN), 0.1 * (x + 1.0)),
        ]);
    }
    sets.extend([(p::FILTER, 2.0), (p::CUTOFF, 2_500.0), (p::VOLUME, -9.0)]);
    let wires = [
        (source::LFO, dest::op(dest::PLACE, 2)),
        (source::LFO + 1, dest::CUTOFF),
        (source::VELOCITY, dest::op(dest::LEVEL, 2)),
        (source::MACROS, dest::DEPTH),
        (source::LFO + 2, dest::CELLS + 1),
        (source::WHEEL, dest::op(dest::OUTPUT, 2)),
        (source::KEY, dest::DRIVE),
        (source::OP_ENV + 2, dest::CELLS + 26),
        (source::PRESSURE, dest::VOLUME),
    ];
    for (n, (from, to)) in wires.into_iter().enumerate() {
        let (b, n) = (board(), n as u32);
        let dest = &b.dests[to];
        sets.extend([
            (b.source(n), from as f32),
            (b.dest(n), to as f32),
            (b.amount(n), dest.amount(dest.usual)),
        ]);
    }
    sets
}

/// What `faces_speed.rs` asks of every face as it starts, asked with everything
/// in use and either picture of the matrix. The time is to be the same; two
/// dozen arrows with their numbers and nine wires may take more shapes.
#[test]
fn with_everything_in_use_it_is_drawn_in_a_fraction_of_a_frame() {
    for (map, page) in [(false, 0), (true, 1), (false, 3), (true, 2)] {
        let mut hand = Hand::new();
        let track = hand.h.state().session.document().tracks[0].id;
        let set = |(param, value): (u32, f32)| {
            PluginCommand::SetParam {
                track,
                slot: PluginSlot::Instrument,
                param,
                value: value.into(),
            }
            .into()
        };
        let sets: Vec<_> = busy().into_iter().map(set).collect();
        let state = hand.h.state_mut();
        state.session.edit_all(sets);
        let face = &mut state.faces.state(ID).fm;
        (face.map, face.page, face.op) = (map, page, 2);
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
        println!("map {map}, page {page}: {cost:?} and {shapes} shapes");
        assert!(cost < most, "{cost:?} of {most:?}");
        assert!(shapes < 800, "{shapes}");
    }
}

/// What goes where from a box of the graph, as the project has it.
fn goes(hand: &Hand, from: u8) -> Vec<u8> {
    let rest = graph::Sketch::empty(&graph::SHAPE);
    let plan = graph::plan(|id| hand.set(id).unwrap_or_else(|| rest.at(id)));
    let all = plan.feeds().iter().filter(|f| f.from == from);
    all.map(|f| f.to).collect()
}

#[test]
fn an_effect_is_put_into_every_note_and_taken_out_again() {
    let mut hand = Hand::new();
    hand.click(hand.at("Graph page"));
    hand.pick("Operator 1 to Filter", "Folder");
    assert_eq!(goes(&hand, graph::OP), [graph::fx(0)]);
    assert_eq!(goes(&hand, graph::fx(0)), [graph::FILTER]);
    assert_eq!(goes(&hand, graph::OP + 1), [graph::FILTER]);
    // Its knob is moved as any other is, and by what it is called.
    hand.click(hand.at("Folder box"));
    hand.drag(hand.at("Velocity moves"), hand.at("effect 1 knob 1"));
    assert_eq!((hand.wire(0).0, hand.wire(0).1), (source::VELOCITY, dest::FX));
    assert!(hand.there("Disconnect Velocity from Folder folds"));
    hand.drag(hand.rect("Wire from Operator 2").center(), hand.at("Out box"));
    assert_eq!(goes(&hand, graph::OP + 1), [graph::FILTER, graph::OUT]);
    hand.click(hand.at("Folder box"));
    hand.click(hand.at("Take it out"));
    assert_eq!(goes(&hand, graph::OP), [graph::FILTER]);
    assert_eq!(hand.wire(0).0, 0, "what moved it is gone with it");
    hand.undo();
    assert_eq!(goes(&hand, graph::OP), [graph::fx(0)], "one thing to undo");
    hand.click(hand.at("Take the whole graph out"));
    assert_eq!(goes(&hand, graph::OP + 1), [graph::FILTER]);
}

/// One test for all of them, for the reason `faces_pictures.rs` gives.
#[test]
fn it_looks_like_this_with_notes_in_it() {
    let mut seen = egui_kittest::SnapshotResults::new();
    for (theme, map) in [(Theme::Dark, false), (Theme::Light, true)] {
        let mut rig = rig::Rig::playing(rig::CHORDS, BuiltinId::Fm, &busy(), theme);
        let id = rig.processor;
        let face = &mut rig.h.state_mut().faces.state(id).fm;
        (face.op, face.map) = (2, map);
        rig.play(2.6);
        rig.picture();
        let name = format!("face-fm-{}", theme.name().to_lowercase());
        seen.add(rig.h.try_snapshot(name));
    }
    let sound = presets().iter().find(|p| p.name == "Broken Speaker").unwrap();
    let mut rig = rig::Rig::playing(rig::CHORDS, BuiltinId::Fm, &sound.sets, Theme::Dark);
    let id = rig.processor;
    rig.h.state_mut().faces.state(id).fm.graph = true;
    rig.play(2.6);
    rig.picture();
    seen.add(rig.h.try_snapshot("fm-graph"));
}
