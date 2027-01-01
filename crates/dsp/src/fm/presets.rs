//! **The sounds it comes with**, each nothing but the knobs it moves from where
//! they rest.
//!
//! They are written down in the words FM is talked about in: an operator has a
//! ratio, and one pushes another by an index, in radians, which is what every
//! table of sidebands goes by. Each begins with its volume, which is what makes
//! it as loud as the next: `print_the_levels` in `tests/fm_presets.rs` works
//! that out again after a sound has been changed.

use std::sync::LazyLock;

use super::board::{board, dest, source};
use super::graph::{self, Kind as Fx, Sketch, FILTER, OP, OUT};
use super::params::{self, cell, env, knob, op};
use crate::effects::lfo::ROUNDS;
use crate::parts::tables;
use crate::shelf::Preset;

/// The families, in the order they are listed.
pub const FAMILIES: [&str; 11] = [
    "Electric pianos",
    "Organs",
    "Basses",
    "Bells",
    "Mallets",
    "Brass and reeds",
    "Plucks and strings",
    "Pads",
    "Leads",
    "Growls and voices",
    "Drums and effects",
];

pub fn presets() -> &'static [Preset] {
    static ALL: LazyLock<Vec<Preset>> = LazyLock::new(made);
    &ALL
}

/// A sound being written down.
struct Sound {
    sets: Vec<(u32, f32)>,
    slots: u32,
}

/// One of its operators.
struct Op<'a> {
    sound: &'a mut Sound,
    n: usize,
}

impl Sound {
    fn new(volume: f32) -> Self {
        let mut new = Self {
            sets: Vec::new(),
            slots: 0,
        };
        // What is there from the start is not wanted by everybody.
        new.set(params::VOLUME, volume)
            .set(cell(0, 1), 0.0)
            .set(op(0, knob::OUTPUT), 0.0);
        new
    }

    /// Turn a knob, or turn it again.
    fn set(&mut self, id: u32, value: f32) -> &mut Self {
        match self.sets.iter_mut().find(|s| s.0 == id) {
            Some(s) => s.1 = value,
            None => self.sets.push((id, value)),
        }
        self
    }

    /// Operator `n`, from 1, at `ratio` times the note.
    fn op(&mut self, n: usize, ratio: f32) -> Op<'_> {
        let (coarse, fine) = params::coarse_and_fine(ratio);
        Op {
            sound: self,
            n: n - 1,
        }
        .set(knob::COARSE, coarse)
        .set(knob::FINE, (fine * 1_000.0).round() / 1_000.0)
    }

    /// Operator `n` where it is whatever the note.
    fn fixed(&mut self, n: usize, hz: f32) -> Op<'_> {
        Op {
            sound: self,
            n: n - 1,
        }
        .set(knob::FIXED, 1.0)
        .set(knob::HZ, hz)
    }

    /// Operator `from` pushes `to` by an index of so many radians.
    fn push(&mut self, from: usize, to: usize, radians: f32) -> &mut Self {
        self.set(cell(to - 1, from - 1), amount(radians))
    }

    /// A slot: `from` moves `to` by `by` of its reach.
    fn slot(&mut self, from: usize, to: usize, by: f32) -> &mut Self {
        let (b, n) = (board(), self.slots);
        self.slots += 1;
        self.set(b.source(n), from as f32)
            .set(b.dest(n), to as f32)
            .set(b.amount(n), by)
    }

    /// A slot that moves a pitch by so many semitones.
    fn slide(&mut self, from: usize, to: usize, semitones: f32) -> &mut Self {
        self.slot(from, to, board().dests[to].amount(semitones))
    }

    /// `kind` from 1: Low 12, Low 24, Ladder, Band, High, Notch.
    fn filter(&mut self, kind: u32, hz: f32, q: f32) -> &mut Self {
        self.set(params::FILTER, kind as f32)
            .set(params::CUTOFF, hz)
            .set(params::RESONANCE, q)
    }

    /// The filter's envelope, and how many octaves it opens it.
    fn opens(&mut self, octaves: f32, e: Env) -> &mut Self {
        self.set(params::FILTER_ENV, octaves)
            .envelope(params::FILTER_ENVELOPE, e)
    }

    fn free(&mut self, e: Env) -> &mut Self {
        self.envelope(params::FREE_ENVELOPE, e)
    }

    fn envelope(&mut self, first: u32, e: Env) -> &mut Self {
        for (k, x) in e.0.into_iter().enumerate() {
            self.set(first + k as u32, x);
        }
        self
    }

    fn lfo(&mut self, n: usize, hz: f32, shape: f32, fade: f32) -> &mut Self {
        let first = params::lfo(n - 1);
        self.set(first + params::lfo::RATE, hz)
            .set(first + params::lfo::SHAPE, shape)
            .set(first + params::lfo::FADE, fade)
    }

    /// LFO `n` goes round once in so long of the song: a place in
    /// [`ROUNDS`](crate::effects::lfo::ROUNDS).
    fn synced(&mut self, n: usize, shape: f32, round: &str) -> &mut Self {
        let first = params::lfo(n - 1);
        let at = ROUNDS.iter().position(|r| r.0 == round).expect(round);
        self.set(first + params::lfo::SYNC, 1.0)
            .set(first + params::lfo::SHAPE, shape)
            .set(first + params::lfo::DIVISION, at as f32)
    }

    /// The graph inside each note, drawn: after everything that says what goes where
    /// without it.
    fn graph(&mut self, draw: impl FnOnce(&mut Sketch)) -> &mut Self {
        let at = |id: u32| {
            let set = self.sets.iter().find(|s| s.0 == id);
            let rest = || params::all().iter().find(|p| p.id == id);
            set.map_or_else(|| rest().map_or(0.0, |p| p.default), |s| s.1)
        };
        let mut sketch = graph::sketch(at);
        draw(&mut sketch);
        for (id, v) in sketch.changes() {
            self.set(id, v);
        }
        self
    }
    /// The three knobs of its effect `n`, from 1, and its mix.
    fn fx(&mut self, n: usize, knobs: [f32; 4]) -> &mut Self {
        for (k, v) in knobs.into_iter().enumerate() {
            self.set(graph::SHAPE.fx_knob(n - 1, k), v);
        }
        self
    }

    fn copies(&mut self, n: u32, cents: f32, spread: f32) -> &mut Self {
        self.set(params::COPIES, n as f32)
            .set(params::DETUNE, cents)
            .set(params::SPREAD, spread)
    }

    /// One note at a time, and how long it takes from one to the next.
    fn legato(&mut self, glide: f32) -> &mut Self {
        self.set(params::PLAY, 2.0).set(params::GLIDE, glide)
    }
}

/// An index in radians as an amount in the matrix.
fn amount(radians: f32) -> f32 {
    let turns = radians.abs() / std::f32::consts::TAU;
    let a = (turns / params::MOST_TURNS).sqrt().copysign(radians);
    (a * 1_000.0).round() / 1_000.0
}

impl Op<'_> {
    fn set(self, what: u32, value: f32) -> Self {
        self.sound.set(op(self.n, what), value);
        self
    }
    /// How much of it is heard.
    fn out(self, x: f32) -> Self {
        self.set(knob::OUTPUT, x)
    }
    fn cents(self, x: f32) -> Self {
        self.set(knob::DETUNE, x)
    }
    /// How much softer a soft note is.
    fn soft(self, x: f32) -> Self {
        self.set(knob::VELOCITY, x)
    }
    /// How much quieter an octave up is, and how much quicker.
    fn keys(self, above: f32, quicker: f32) -> Self {
        self.set(knob::KEY_ABOVE, above)
            .set(knob::KEY_TIME, quicker)
    }
    fn pan(self, x: f32) -> Self {
        self.set(knob::PAN, x)
    }
    fn phase(self, turns: f32) -> Self {
        self.set(knob::PHASE, turns)
    }
    /// Another wave than a sine, and how far through its table.
    fn wave(self, name: &str, place: f32) -> Self {
        let n = tables::LIST.iter().position(|t| t.name == name);
        self.set(knob::WAVE, n.expect(name) as f32)
            .set(knob::PLACE, place)
    }
    /// How far its envelope takes it through the table.
    fn sweeps(self, by: f32) -> Self {
        self.set(knob::PLACE_ENV, by)
    }
    fn env(self, e: Env) -> Self {
        self.sound.envelope(op(self.n, knob::ENVELOPE), e);
        self
    }
}

/// The nine knobs of an envelope.
#[derive(Clone, Copy)]
struct Env([f32; env::COUNT as usize]);

/// Up in `attack`, down to `sustain` in `decay`, and gone in `release`.
fn adsr(attack: f32, decay: f32, sustain: f32, release: f32) -> Env {
    Env([0.0, attack, decay, sustain, 1.0, sustain, release, 0.0, 0.6])
}

/// Struck: most of it gone in a third of `seconds`, and all of it in half as
/// much again. Let go, it is damped.
fn struck(seconds: f32) -> Env {
    let release = (0.3 * seconds).clamp(0.02, 0.35);
    Env([
        0.0,
        0.001,
        0.35 * seconds,
        0.3,
        1.15 * seconds,
        0.0,
        release,
        0.0,
        0.7,
    ])
}

/// Struck, and left to ring when it is let go.
fn rings(seconds: f32) -> Env {
    let mut e = struck(seconds);
    e.0[env::RELEASE as usize] = 0.5 * seconds;
    e
}

impl Env {
    fn after(mut self, delay: f32) -> Self {
        self.0[env::DELAY as usize] = delay;
        self
    }
    /// By way of `level`, and on from there in `seconds`.
    fn by_way_of(mut self, level: f32, seconds: f32) -> Self {
        self.0[env::MIDDLE as usize] = level;
        self.0[env::FALL as usize] = seconds;
        self
    }
    fn bent(mut self, rises: f32, falls: f32) -> Self {
        self.0[env::RISES as usize] = rises;
        self.0[env::FALLS as usize] = falls;
        self
    }
}

/// The shapes of an LFO, by number.
const TRIANGLE: f32 = 1.0;
const FALL: f32 = 3.0;
const CHANCE: f32 = 5.0;
const SINE: f32 = 0.0;

/// Where operator `n`, from 1, is among what a slot can move.
fn of(what: usize, n: usize) -> usize {
    dest::op(what, n - 1)
}
/// And how far `from` pushes `to`.
fn pushing(from: usize, to: usize) -> usize {
    dest::CELLS + 8 * (to - 1) + from - 1
}

fn made() -> Vec<Preset> {
    let mut all = Vec::new();
    let mut add = |family: usize, name: &'static str, volume: f32, write: fn(&mut Sound)| {
        let mut sound = Sound::new(volume);
        write(&mut sound);
        all.push(Preset {
            name,
            family: FAMILIES[family],
            sets: sound.sets,
            state: None,
        });
    };
    pianos(&mut |a, b, c| add(0, a, b, c));
    organs(&mut |a, b, c| add(1, a, b, c));
    basses(&mut |a, b, c| add(2, a, b, c));
    bells(&mut |a, b, c| add(3, a, b, c));
    mallets(&mut |a, b, c| add(4, a, b, c));
    blown(&mut |a, b, c| add(5, a, b, c));
    plucked(&mut |a, b, c| add(6, a, b, c));
    pads(&mut |a, b, c| add(7, a, b, c));
    leads(&mut |a, b, c| add(8, a, b, c));
    voices(&mut |a, b, c| add(9, a, b, c));
    drums(&mut |a, b, c| add(10, a, b, c));
    within(&mut |family, a, b, c| add(family, a, b, c));
    all.sort_by_key(|p| FAMILIES.iter().position(|f| *f == p.family));
    all
}

type Add<'a> = &'a mut dyn FnMut(&'static str, f32, fn(&mut Sound));

#[rustfmt::skip]
fn pianos(add: Add) {
    // Two bodies a hair apart, and a tine that is gone at once.
    add("Struck Tines", -4.0, |s| {
        s.op(1, 1.0).out(0.62).soft(0.35).keys(-1.0, 0.3).env(rings(3.2)).cents(-2.0);
        s.op(2, 1.0).soft(0.5).keys(-4.0, 0.5).env(struck(1.6));
        s.op(3, 1.0).out(0.62).soft(0.3).keys(-1.0, 0.3).env(rings(2.6)).cents(2.0);
        s.op(4, 14.0).soft(0.6).keys(-6.0, 0.6).env(struck(0.35));
        s.op(5, 1.0).out(0.35).soft(0.5).env(struck(0.5));
        s.op(6, 7.0).soft(0.7).keys(-6.0, 0.5).env(struck(0.12));
        s.push(2, 1, 1.3).push(4, 3, 0.75).push(6, 5, 1.1);
        s.slot(source::MACROS, pushing(4, 3), 0.25);
    });
    add("Bright Tines", 0.7, |s| {
        s.op(1, 1.0).out(0.6).soft(0.35).keys(-1.0, 0.3).env(rings(2.8)).pan(-0.25);
        s.op(2, 1.0).soft(0.6).keys(-4.0, 0.5).env(struck(1.1));
        s.op(3, 2.0).out(0.42).soft(0.4).keys(-2.0, 0.3).env(rings(2.0)).pan(0.25);
        s.op(4, 14.0).soft(0.7).keys(-6.0, 0.6).env(struck(0.5));
        s.op(5, 1.0).out(0.4).soft(0.6).env(struck(0.8)).cents(4.0);
        s.op(6, 9.0).soft(0.8).keys(-6.0, 0.5).env(struck(0.15));
        s.push(2, 1, 2.6).push(4, 3, 1.1).push(6, 5, 1.6).push(2, 2, 0.4);
    });
    // A reed is nearer a square: twice the note pushes it.
    add("Reed Piano", -3.7, |s| {
        s.op(1, 1.0).out(0.7).soft(0.35).keys(-1.0, 0.4).env(rings(2.2));
        s.op(2, 2.0).soft(0.6).keys(-3.0, 0.5).env(struck(1.4));
        s.op(3, 1.0).out(0.3).soft(0.6).env(struck(0.25));
        s.op(4, 5.0).soft(0.6).keys(-6.0, 0.4).env(struck(0.12));
        s.push(2, 1, 1.5).push(4, 3, 1.8);
        // A tremolo that is there from the start.
        s.lfo(2, 5.4, SINE, 0.0).slot(source::LFO + 1, dest::VOLUME, 0.05);
    });
    add("Glass Keys", -2.0, |s| {
        s.op(1, 1.0).out(0.6).soft(0.3).env(rings(3.4)).cents(-3.0);
        s.op(2, 3.0).soft(0.5).keys(-4.0, 0.4).env(struck(1.4));
        s.op(3, 1.0).out(0.5).soft(0.3).env(rings(3.0)).cents(3.0);
        s.op(4, 7.0).soft(0.5).keys(-5.0, 0.4).env(struck(0.9));
        s.op(5, 4.0).out(0.22).soft(0.6).keys(-3.0, 0.4).env(rings(1.6));
        s.push(2, 1, 0.9).push(4, 3, 0.55);
    });
    // Strings struck by a hammer: a thump, and harmonics that go one by one.
    add("Hammered Wire", -1.7, |s| {
        s.op(1, 1.0).out(0.66).soft(0.35).keys(-1.0, 0.5).env(rings(4.0)).cents(-1.5);
        s.op(2, 1.0).soft(0.6).keys(-4.0, 0.6).env(struck(1.8));
        s.op(3, 1.0).out(0.5).soft(0.35).keys(-1.0, 0.5).env(rings(3.0)).cents(1.5);
        s.op(4, 3.0).soft(0.6).keys(-4.0, 0.6).env(struck(1.0));
        s.op(5, 2.0).out(0.28).soft(0.5).keys(-2.0, 0.5).env(rings(2.0));
        s.op(6, 6.0).soft(0.7).keys(-6.0, 0.6).env(struck(0.3));
        s.fixed(7, 180.0).out(0.3).soft(0.7).env(struck(0.07));
        s.fixed(8, 311.0).soft(0.5).env(struck(0.05));
        s.push(2, 1, 2.6).push(2, 2, 0.6).push(4, 3, 1.3).push(6, 5, 0.9).push(8, 7, 3.0);
    });
    // A string struck where it is held: hard, nasal, and stopped at once.
    add("Pinched Clav", -0.2, |s| {
        s.op(1, 1.0).out(0.7).soft(0.35).keys(-1.0, 0.4).env(struck(1.3));
        s.op(2, 3.0).soft(0.5).keys(-3.0, 0.4).env(struck(1.0));
        s.op(3, 2.0).out(0.4).soft(0.5).env(struck(0.8));
        s.op(4, 5.0).soft(0.6).keys(-5.0, 0.4).env(struck(0.35));
        s.op(5, 1.0).soft(0.5).keys(-3.0, 0.3).env(struck(0.9));
        s.push(2, 1, 1.9).push(5, 1, 1.4).push(4, 3, 1.8).push(5, 5, 0.9);
        s.filter(5, 90.0, 0.7);
    });
}

#[rustfmt::skip]
fn organs(add: Add) {
    // Sines at the lengths of pipes, and a click where the key makes contact.
    add("Nine Bars", -5.9, |s| {
        let bars = [(0.5, 0.62), (1.5, 0.4), (1.0, 0.62), (2.0, 0.48), (3.0, 0.34), (4.0, 0.34)];
        for (n, (ratio, out)) in bars.into_iter().enumerate() {
            s.op(n + 1, ratio).out(out).soft(0.0).env(adsr(0.004, 0.1, 1.0, 0.03));
        }
        s.op(7, 6.0).out(0.24).soft(0.0).env(struck(0.35));
        s.fixed(8, 1_900.0).soft(0.0).env(struck(0.02));
        s.push(8, 7, 6.0).push(8, 4, 2.0);
        // A cabinet that turns, on the wheel.
        s.lfo(1, 6.4, SINE, 0.0).set(params::VIBRATO, 0.05);
        s.slot(source::WHEEL, dest::VIBRATO, 0.1);
        s.lfo(2, 6.4, TRIANGLE, 0.0).slot(source::LFO + 1, dest::VOLUME, 0.012);
    });
    add("Rock Bars", -9.0, |s| {
        let bars = [(0.5, 0.55), (1.5, 0.5), (1.0, 0.6), (2.0, 0.5), (3.0, 0.4), (4.0, 0.42)];
        for (n, (ratio, out)) in bars.into_iter().enumerate() {
            s.op(n + 1, ratio).out(out).soft(0.0).env(adsr(0.003, 0.1, 1.0, 0.03));
        }
        s.op(8, 1.0).soft(0.0).env(adsr(0.003, 0.1, 1.0, 0.03));
        s.push(8, 3, 1.2).push(8, 4, 0.7).push(3, 1, 0.5).push(8, 8, 0.6);
        s.filter(1, 5_200.0, 0.7).set(params::DRIVE, 0.45);
        s.lfo(1, 6.9, SINE, 0.0).set(params::VIBRATO, 0.08);
        s.lfo(2, 6.9, TRIANGLE, 0.0).slot(source::LFO + 1, dest::CUTOFF, 0.05);
    });
    // Pipes speak: a breath of the wrong note before the right one.
    add("Pipe Loft", -3.4, |s| {
        s.op(1, 1.0).out(0.6).soft(0.0).env(adsr(0.05, 0.2, 0.95, 0.12)).pan(-0.3);
        s.op(2, 2.0).out(0.42).soft(0.0).env(adsr(0.035, 0.2, 0.95, 0.1)).pan(0.3).cents(2.0);
        s.op(3, 4.0).out(0.3).soft(0.0).env(adsr(0.025, 0.2, 0.9, 0.09)).pan(-0.2).cents(-3.0);
        s.op(4, 0.5).out(0.5).soft(0.0).env(adsr(0.09, 0.2, 1.0, 0.16)).pan(0.2);
        s.op(5, 1.0).soft(0.0).env(adsr(0.03, 0.2, 0.8, 0.1));
        s.op(6, 3.0).soft(0.0).env(struck(0.14));
        s.push(5, 1, 0.7).push(5, 2, 0.4).push(6, 1, 1.1).push(6, 2, 0.6).push(5, 4, 0.3);
    });
    add("Toy Organ", -4.4, |s| {
        s.op(1, 1.0).out(0.6).soft(0.0).env(adsr(0.012, 0.1, 1.0, 0.05)).wave("Soft square", 0.55);
        s.op(2, 2.0).out(0.4).soft(0.0).env(adsr(0.012, 0.1, 1.0, 0.05)).wave("Four corners", 0.33);
        s.op(3, 1.0).out(0.35).soft(0.0).env(adsr(0.012, 0.1, 1.0, 0.05)).cents(7.0);
        s.lfo(1, 5.6, TRIANGLE, 0.2).set(params::VIBRATO, 0.12);
    });
}

#[rustfmt::skip]
fn basses(add: Add) {
    // The one everybody had: three on one, all of them gone quickly.
    add("Solid Bass", 2.4, |s| {
        s.op(1, 1.0).out(0.8).soft(0.25).env(adsr(0.001, 0.5, 0.45, 0.07).by_way_of(0.6, 2.0));
        s.op(2, 1.0).soft(0.4).env(struck(0.55));
        s.op(3, 1.0).soft(0.4).env(struck(0.35));
        s.op(4, 3.0).soft(0.6).env(struck(0.09));
        s.op(5, 0.5).out(0.4).soft(0.1).env(adsr(0.001, 0.4, 0.7, 0.07));
        s.push(2, 1, 2.6).push(3, 2, 1.8).push(3, 3, 0.8).push(4, 1, 1.6);
        s.legato(0.0);
    });
    // The thumb, and then the string.
    add("Slap Bass", 2.4, |s| {
        s.op(1, 1.0).out(0.8).soft(0.3).env(struck(1.8));
        s.op(2, 2.0).soft(0.6).env(struck(0.7));
        s.op(3, 1.0).soft(0.5).env(struck(0.4));
        s.op(4, 7.0).soft(0.8).env(struck(0.05));
        s.op(5, 3.0).out(0.3).soft(0.6).env(struck(0.25));
        s.op(6, 11.0).soft(0.7).env(struck(0.03));
        s.push(2, 1, 1.9).push(3, 1, 2.6).push(4, 1, 1.4).push(6, 5, 3.0).push(3, 3, 0.7);
        s.set(params::PLAY, 1.0);
    });
    add("Wooden Bass", 2.8, |s| {
        s.op(1, 1.0).out(0.85).soft(0.3).env(struck(1.5));
        s.op(2, 1.0).soft(0.5).env(struck(0.5));
        s.op(3, 2.0).out(0.25).soft(0.5).env(struck(0.35));
        s.fixed(4, 95.0).out(0.4).soft(0.5).env(struck(0.05));
        s.fixed(5, 700.0).soft(0.6).env(struck(0.02));
        s.push(2, 1, 1.3).push(5, 4, 2.6).push(5, 1, 0.5);
        s.set(params::PLAY, 1.0);
        s.slide(source::OP_ENV + 4, dest::PITCH, 0.6);
    });
    add("Round Sub", -0.2, |s| {
        s.op(1, 1.0).out(0.85).soft(0.1).env(adsr(0.004, 0.3, 0.9, 0.09));
        s.op(2, 1.0).soft(0.3).env(adsr(0.004, 0.25, 0.35, 0.09));
        s.push(2, 1, 1.0).push(2, 2, 0.3);
        s.legato(0.06);
        s.slot(source::MACROS, pushing(2, 1), 0.4);
    });
    // Two pushed in opposite ways, so that what one gains the other loses.
    add("Rubber Bass", 3.9, |s| {
        s.op(1, 1.0).out(0.7).soft(0.2).env(adsr(0.002, 0.4, 0.7, 0.08));
        s.op(2, 1.0).soft(0.3).env(adsr(0.03, 0.35, 0.25, 0.08));
        s.op(3, 1.0).out(0.5).soft(0.2).env(adsr(0.002, 0.4, 0.7, 0.08)).cents(5.0);
        s.op(4, 2.0).soft(0.3).env(adsr(0.05, 0.4, 0.2, 0.08));
        s.push(2, 1, 3.4).push(4, 3, -2.2).push(2, 2, 0.5);
        s.legato(0.05);
    });
    add("Reese Row", -1.4, |s| {
        s.op(1, 1.0).out(0.6).soft(0.1).env(adsr(0.003, 0.3, 1.0, 0.1)).wave("Soft saw", 0.9);
        s.op(2, 1.0).out(0.6).soft(0.1).env(adsr(0.003, 0.3, 1.0, 0.1)).wave("Soft saw", 0.9).cents(-14.0);
        s.op(3, 0.5).out(0.6).soft(0.1).env(adsr(0.003, 0.3, 1.0, 0.1));
        s.op(4, 1.0).soft(0.1).env(adsr(0.003, 0.3, 1.0, 0.1)).cents(11.0);
        s.push(4, 1, 0.8).push(4, 2, -0.8);
        s.filter(2, 900.0, 0.9).set(params::DRIVE, 0.35).set(params::KEY_TRACK, 0.3);
        s.lfo(2, 0.23, TRIANGLE, 0.0).slot(source::LFO + 1, dest::CUTOFF, 0.08);
        s.legato(0.04);
    });
}

#[rustfmt::skip]
fn bells(add: Add) {
    // 3.5 to 1 is the bell; what is over it hums and beats.
    add("Tall Bell", -2.2, |s| {
        s.op(1, 1.0).out(0.6).soft(0.3).keys(-1.0, 0.3).env(rings(6.0)).cents(-2.0);
        s.op(2, 3.5).soft(0.4).keys(-4.0, 0.3).env(rings(4.0));
        s.op(3, 1.0).out(0.5).soft(0.3).keys(-1.0, 0.3).env(rings(5.0)).cents(3.0);
        s.op(4, 3.5).soft(0.4).keys(-4.0, 0.3).env(rings(2.6)).cents(-6.0);
        s.op(5, 0.5).out(0.3).soft(0.3).env(rings(7.0));
        s.op(6, 7.21).soft(0.6).env(struck(0.3));
        s.push(2, 1, 1.9).push(4, 3, 1.3).push(6, 1, 1.2).push(6, 5, 0.8);
    });
    add("Small Bells", 3.5, |s| {
        s.op(1, 2.0).out(0.5).soft(0.4).keys(-2.0, 0.3).env(rings(3.0)).pan(-0.4);
        s.op(2, 5.4).soft(0.5).keys(-5.0, 0.3).env(rings(1.2));
        s.op(3, 2.0).out(0.4).soft(0.4).keys(-2.0, 0.3).env(rings(2.4)).pan(0.4).cents(5.0);
        s.op(4, 8.2).soft(0.5).keys(-6.0, 0.3).env(rings(0.7));
        s.op(5, 1.0).out(0.3).soft(0.4).env(rings(2.0));
        s.push(2, 1, 1.2).push(4, 3, 0.9);
    });
    // Rubbed and not struck: two of each, a hertz apart.
    add("Singing Bowl", 0.5, |s| {
        s.op(1, 1.0).out(0.6).soft(0.2).env(Env([0.0, 0.3, 3.0, 0.7, 9.0, 0.0, 4.0, 0.0, 0.5]));
        s.fixed(2, 1.1).soft(0.0).env(adsr(1.0, 1.0, 1.0, 4.0));
        s.op(3, 2.71).out(0.34).soft(0.4).env(Env([0.0, 0.1, 2.0, 0.6, 7.0, 0.0, 3.0, 0.0, 0.5])).pan(-0.5);
        s.op(4, 5.15).out(0.2).soft(0.5).env(rings(4.0)).pan(0.5);
        s.fixed(5, 0.7).soft(0.0).env(adsr(0.5, 1.0, 1.0, 4.0));
        s.op(6, 1.0).out(0.2).soft(0.3).env(rings(1.5)).cents(4.0);
        s.push(2, 1, 0.5).push(5, 3, 0.9).push(5, 4, 1.2);
    });
    // Ratios nobody would call a chord, and more of them after it is struck
    // than when.
    add("Dark Gong", -2.2, |s| {
        s.op(1, 1.0).out(0.6).soft(0.2).env(Env([0.0, 0.004, 3.0, 0.5, 8.0, 0.0, 3.5, 0.0, 0.5]));
        s.op(2, 1.41).soft(0.3).env(Env([0.0, 0.5, 2.0, 0.6, 6.0, 0.0, 3.0, 0.0, 0.5]));
        s.op(3, 1.19).out(0.45).soft(0.2).env(Env([0.0, 0.01, 2.0, 0.6, 7.0, 0.0, 3.0, 0.0, 0.5])).pan(-0.4);
        s.op(4, 2.76).soft(0.4).env(Env([0.0, 0.25, 1.5, 0.5, 5.0, 0.0, 2.5, 0.0, 0.5]));
        s.op(5, 0.5).out(0.5).soft(0.2).env(rings(9.0)).pan(0.3);
        s.push(2, 1, 2.8).push(4, 3, 2.2).push(4, 2, 0.8).push(4, 5, 0.6);
    });
    add("Ice Chimes", 4.3, |s| {
        s.op(1, 3.0).out(0.42).soft(0.3).keys(-3.0, 0.2).env(rings(2.6)).pan(-0.6);
        s.op(2, 4.0).out(0.36).soft(0.4).keys(-3.0, 0.2).env(rings(2.2).after(0.06)).pan(0.6);
        s.op(3, 6.0).out(0.3).soft(0.5).keys(-4.0, 0.2).env(rings(1.8).after(0.13)).pan(-0.2);
        s.op(4, 1.0).out(0.45).soft(0.2).env(rings(3.0));
        s.op(5, 7.03).soft(0.6).keys(-5.0, 0.2).env(rings(0.9));
        s.push(5, 1, 0.8).push(5, 2, 0.6).push(5, 3, 0.5).push(5, 4, 0.35);
    });
}

#[rustfmt::skip]
fn mallets(add: Add) {
    // A bar of wood is tuned so that the second tone is two octaves up.
    add("Wooden Bars", 2.5, |s| {
        s.op(1, 1.0).out(0.7).soft(0.35).keys(-0.5, 0.6).env(rings(0.9));
        s.op(2, 4.0).out(0.34).soft(0.5).keys(-2.0, 0.6).env(rings(0.3));
        s.op(3, 9.2).out(0.2).soft(0.7).keys(-5.0, 0.6).env(struck(0.08));
        s.fixed(4, 1_250.0).soft(0.7).env(struck(0.015));
        s.push(4, 1, 1.0).push(4, 2, 1.3).push(2, 1, 0.35);
    });
    // Metal ones ring, and a motor turns under them.
    add("Slow Vibes", -1.7, |s| {
        s.op(1, 1.0).out(0.7).soft(0.35).keys(-0.5, 0.3).env(rings(4.5));
        s.op(2, 4.0).out(0.26).soft(0.5).keys(-3.0, 0.4).env(rings(1.6));
        s.op(3, 10.0).out(0.14).soft(0.7).keys(-6.0, 0.4).env(rings(0.3));
        s.op(4, 4.0).soft(0.6).keys(-4.0, 0.4).env(struck(0.3));
        s.push(4, 1, 0.6);
        s.lfo(2, 4.2, SINE, 0.0).set(params::lfo(1) + params::lfo::TOGETHER, 1.0);
        s.slot(source::LFO + 1, dest::VOLUME, 0.04);
        s.slot(source::WHEEL, dest::LFO_RATE + 1, 0.25);
    });
    add("Little Steel", 1.9, |s| {
        s.op(1, 4.0).out(0.6).soft(0.35).keys(-2.0, 0.4).env(rings(2.4));
        s.op(2, 11.02).out(0.24).soft(0.5).keys(-5.0, 0.4).env(rings(0.8));
        s.op(3, 1.0).out(0.3).soft(0.4).env(rings(0.6));
        s.op(4, 21.3).soft(0.7).keys(-8.0, 0.4).env(struck(0.04));
        s.push(4, 1, 0.9).push(2, 1, 0.25);
    });
    // A tongue of metal and the box it is on.
    add("Thumb Piano", 0.4, |s| {
        s.op(1, 1.0).out(0.7).soft(0.35).keys(-0.5, 0.5).env(rings(1.7));
        s.op(2, 6.3).out(0.16).soft(0.6).keys(-4.0, 0.6).env(rings(0.25));
        s.op(3, 2.0).soft(0.5).keys(-3.0, 0.5).env(struck(0.5));
        s.op(4, 13.0).soft(0.8).keys(-8.0, 0.5).env(struck(0.03));
        s.fixed(5, 210.0).out(0.3).soft(0.6).env(struck(0.06));
        s.push(3, 1, 0.7).push(4, 1, 1.4).push(4, 5, 1.0);
    });
    // The octave comes after the note does.
    add("Oil Drum", 2.2, |s| {
        s.op(1, 1.0).out(0.66).soft(0.3).env(rings(1.3));
        s.op(2, 2.0).out(0.5).soft(0.4).env(Env([0.0, 0.03, 0.4, 0.4, 1.2, 0.0, 0.5, 0.0, 0.6])).cents(4.0);
        s.op(3, 3.02).out(0.22).soft(0.5).env(Env([0.0, 0.05, 0.3, 0.3, 0.8, 0.0, 0.3, 0.0, 0.6]));
        s.op(4, 1.0).soft(0.5).env(struck(0.5));
        s.op(5, 5.3).soft(0.7).env(struck(0.05));
        s.push(4, 1, 1.2).push(4, 2, 0.8).push(5, 1, 1.6).push(1, 2, 0.4);
        s.lfo(1, 5.2, SINE, 0.15).set(params::VIBRATO, 0.08);
    });
}

#[rustfmt::skip]
fn blown(add: Add) {
    // What makes it brass is that it brightens as it swells.
    add("Brass Desk", -0.1, |s| {
        let swell = |a: f32| adsr(a, 0.35, 0.8, 0.12).bent(-0.2, 0.4);
        s.op(1, 1.0).out(0.6).soft(0.3).env(swell(0.045)).cents(-4.0).pan(-0.4);
        s.op(2, 1.0).soft(0.4).keys(-3.0, 0.0).env(adsr(0.075, 0.4, 0.62, 0.1));
        s.op(3, 1.0).out(0.6).soft(0.3).env(swell(0.06)).cents(4.0).pan(0.4);
        s.op(4, 1.0).soft(0.4).keys(-3.0, 0.0).env(adsr(0.1, 0.4, 0.55, 0.1));
        s.op(5, 0.5).out(0.3).soft(0.3).env(swell(0.07));
        s.push(2, 1, 3.4).push(4, 3, 3.0).push(2, 2, 0.5).push(4, 5, 1.8);
        s.lfo(1, 5.1, SINE, 0.6).set(params::VIBRATO, 0.06);
        s.slot(source::PRESSURE, dest::DEPTH, 0.2);
    });
    add("Lone Horn", 3.5, |s| {
        s.op(1, 1.0).out(0.75).soft(0.35).env(adsr(0.06, 0.5, 0.85, 0.15).bent(-0.2, 0.4));
        s.op(2, 1.0).soft(0.5).keys(-4.0, 0.0).env(adsr(0.11, 0.5, 0.6, 0.12));
        s.op(3, 3.0).soft(0.5).env(struck(0.12));
        s.push(2, 1, 1.9).push(3, 1, 0.45);
        s.lfo(1, 4.8, SINE, 0.7).set(params::VIBRATO, 0.14);
        s.legato(0.05);
    });
    add("Muted Brass", 7.3, |s| {
        s.op(1, 1.0).out(0.6).soft(0.3).env(adsr(0.02, 0.25, 0.75, 0.08));
        s.op(2, 1.0).soft(0.4).env(adsr(0.03, 0.3, 0.7, 0.08));
        s.op(3, 1.0).out(0.4).soft(0.3).env(adsr(0.03, 0.25, 0.75, 0.08)).wave("One formant", 0.42);
        s.op(4, 6.0).soft(0.4).keys(-5.0, 0.0).env(adsr(0.02, 0.3, 0.4, 0.08));
        s.push(2, 1, 2.6).push(4, 1, 0.7).push(2, 3, 0.8).push(2, 2, 0.7);
        s.filter(4, 1_500.0, 0.8);
        s.lfo(1, 5.6, SINE, 0.4).set(params::VIBRATO, 0.1);
    });
    // Odd harmonics: the one that pushes is twice the note.
    add("Hollow Reed", 0.5, |s| {
        s.op(1, 1.0).out(0.7).soft(0.25).env(adsr(0.035, 0.2, 0.9, 0.09));
        s.op(2, 2.0).soft(0.4).keys(-3.0, 0.0).env(adsr(0.05, 0.3, 0.7, 0.08));
        s.op(3, 4.0).soft(0.4).keys(-5.0, 0.0).env(struck(0.12));
        s.op(4, 5.0).soft(0.5).keys(-4.0, 0.0).env(adsr(0.02, 0.2, 0.3, 0.05));
        s.push(2, 1, 1.5).push(3, 1, 0.8).push(4, 1, 0.2);
        s.lfo(1, 4.7, SINE, 0.8).set(params::VIBRATO, 0.08);
        s.legato(0.02);
    });
    // Air is a noise that is let through round the note.
    add("Breath Flute", 1.2, |s| {
        s.op(1, 1.0).out(0.75).soft(0.25).env(adsr(0.06, 0.2, 0.9, 0.1));
        s.op(2, 2.0).out(0.24).soft(0.3).env(adsr(0.05, 0.2, 0.7, 0.09));
        s.op(3, 3.0).soft(0.0).env(adsr(0.02, 0.15, 0.35, 0.12));
        s.op(4, 5.7).soft(0.0).env(adsr(0.01, 0.12, 0.4, 0.1));
        s.push(4, 4, 11.0).push(4, 3, 7.0).push(3, 1, 0.35).push(4, 2, 0.5).push(1, 1, 0.25);
        s.lfo(1, 4.9, SINE, 0.5).set(params::VIBRATO, 0.12);
        s.legato(0.03);
    });
}

#[rustfmt::skip]
fn plucked(add: Add) {
    add("Nylon", -0.3, |s| {
        s.op(1, 1.0).out(0.75).soft(0.3).keys(-0.5, 0.5).env(rings(2.4));
        s.op(2, 1.0).soft(0.5).keys(-3.0, 0.5).env(struck(0.6));
        s.op(3, 3.0).soft(0.5).keys(-5.0, 0.5).env(struck(0.25));
        s.op(4, 2.0).out(0.22).soft(0.5).keys(-2.0, 0.5).env(rings(0.8));
        s.fixed(5, 160.0).out(0.24).soft(0.6).env(struck(0.05));
        s.push(2, 1, 1.5).push(3, 1, 0.8).push(3, 4, 0.5);
    });
    add("Silk Strings", 3.1, |s| {
        s.op(1, 1.0).out(0.65).soft(0.3).keys(-0.5, 0.4).env(rings(2.2));
        s.op(2, 1.0).soft(0.4).keys(-3.0, 0.5).env(struck(1.0));
        s.op(3, 2.0).out(0.34).soft(0.4).keys(-2.0, 0.4).env(rings(1.4)).cents(3.0);
        s.op(4, 5.0).soft(0.6).keys(-5.0, 0.5).env(struck(0.3));
        s.op(5, 9.0).soft(0.7).keys(-7.0, 0.5).env(struck(0.04));
        s.push(2, 1, 2.4).push(4, 3, 1.3).push(5, 1, 1.5).push(4, 1, 0.5);
        // The string is pulled sharp and lets go.
        s.free(struck(0.12)).slide(source::FREE_ENV, dest::PITCH, 0.35);
    });
    add("Harp", -1.8, |s| {
        s.op(1, 1.0).out(0.75).soft(0.3).keys(-0.5, 0.4).env(rings(3.4));
        s.op(2, 2.0).soft(0.5).keys(-4.0, 0.5).env(struck(0.8));
        s.op(3, 1.0).soft(0.4).keys(-3.0, 0.5).env(struck(0.35));
        s.op(4, 3.0).out(0.16).soft(0.5).keys(-3.0, 0.4).env(rings(1.2));
        s.push(2, 1, 0.75).push(3, 1, 0.9);
    });
    add("Digital Pluck", 7.1, |s| {
        s.op(1, 1.0).out(0.6).soft(0.3).env(rings(0.9)).wave("Resonant saw", 0.1).sweeps(0.7);
        s.op(2, 2.0).out(0.36).soft(0.3).env(rings(0.6)).wave("FM one to one", 0.0).sweeps(0.6).cents(6.0);
        s.op(3, 3.0).soft(0.5).env(struck(0.2));
        s.push(3, 1, 0.7).push(3, 2, 1.0);
        s.copies(2, 9.0, 0.8);
    });
    // Bowed, and so no attack to speak of; three of everybody.
    add("Bowed Row", 1.5, |s| {
        s.op(1, 1.0).out(0.6).soft(0.2).env(adsr(0.16, 0.4, 0.9, 0.3)).wave("Soft saw", 0.5);
        s.op(2, 1.0).soft(0.3).keys(-4.0, 0.0).env(adsr(0.2, 0.5, 0.7, 0.3));
        s.op(3, 2.0).out(0.3).soft(0.2).env(adsr(0.22, 0.4, 0.8, 0.25)).wave("Soft saw", 0.35).cents(3.0);
        s.push(2, 1, 0.9).push(2, 3, 0.5);
        s.copies(4, 14.0, 0.9);
        s.lfo(1, 5.3, SINE, 0.5).set(params::VIBRATO, 0.07);
    });
}

#[rustfmt::skip]
fn pads(add: Add) {
    add("Glass Pad", -2.0, |s| {
        s.op(1, 1.0).out(0.55).soft(0.1).env(adsr(0.7, 1.0, 0.9, 1.6)).cents(-5.0).pan(-0.5);
        s.op(2, 3.0).soft(0.1).keys(-3.0, 0.0).env(adsr(1.8, 2.0, 0.6, 1.8));
        s.op(3, 1.0).out(0.55).soft(0.1).env(adsr(0.9, 1.0, 0.9, 1.6)).cents(5.0).pan(0.5);
        s.op(4, 7.0).soft(0.1).keys(-4.0, 0.0).env(adsr(2.6, 2.0, 0.5, 1.8));
        s.op(5, 2.0).out(0.25).soft(0.1).env(adsr(1.4, 1.0, 0.9, 1.6));
        s.push(2, 1, 0.9).push(4, 3, 0.45);
        s.lfo(2, 0.17, TRIANGLE, 0.0).slot(source::LFO + 1, pushing(2, 1), 0.06);
        s.lfo(3, 0.11, SINE, 0.0).slot(source::LFO + 2, pushing(4, 3), 0.06);
    });
    // Two through the vowels at different speeds.
    add("Choir of Eight", 3.9, |s| {
        s.op(1, 1.0).out(0.6).soft(0.1).env(adsr(0.35, 0.6, 0.95, 0.7)).wave("Vowels", 0.3);
        s.op(2, 1.0).out(0.5).soft(0.1).env(adsr(0.5, 0.6, 0.95, 0.8)).wave("Vowels", 0.5).cents(6.0);
        s.op(3, 1.0).soft(0.1).env(adsr(0.6, 0.6, 0.9, 0.7));
        s.push(3, 1, 0.35).push(3, 2, 0.3);
        s.copies(4, 16.0, 1.0);
        s.lfo(1, 4.9, SINE, 0.7).set(params::VIBRATO, 0.1);
        s.lfo(2, 0.13, TRIANGLE, 0.0).slot(source::LFO + 1, of(dest::PLACE, 1), 0.18);
        s.lfo(3, 0.09, TRIANGLE, 0.0).slot(source::LFO + 2, of(dest::PLACE, 2), 0.22);
    });
    add("Warm Rows", 0.4, |s| {
        s.op(1, 1.0).out(0.6).soft(0.1).env(adsr(0.5, 1.0, 0.9, 1.0));
        s.op(2, 1.0).soft(0.1).keys(-4.0, 0.0).env(adsr(0.9, 1.5, 0.7, 1.0));
        s.op(3, 0.5).out(0.35).soft(0.1).env(adsr(0.7, 1.0, 1.0, 1.2));
        s.op(4, 2.0).out(0.26).soft(0.1).env(adsr(0.8, 1.0, 0.8, 1.0));
        s.push(2, 1, 1.6).push(2, 4, 0.8).push(2, 2, 0.3);
        s.copies(5, 17.0, 0.9);
        s.filter(1, 2_600.0, 0.6);
        s.lfo(2, 0.2, SINE, 0.0).slot(source::LFO + 1, pushing(2, 1), 0.05);
    });
    // Ratios that nearly fit, coming and going.
    add("Slow Metal", 0.1, |s| {
        s.op(1, 1.0).out(0.55).soft(0.1).env(adsr(0.8, 1.0, 0.9, 2.2)).pan(-0.3);
        s.op(2, 1.414).soft(0.1).env(adsr(3.0, 4.0, 0.4, 2.0));
        s.op(3, 2.0).out(0.4).soft(0.1).env(adsr(1.2, 1.0, 0.9, 2.2)).pan(0.3);
        s.op(4, 3.01).soft(0.1).env(adsr(1.5, 5.0, 0.5, 2.0));
        s.op(5, 0.5).out(0.4).soft(0.1).env(adsr(1.0, 1.0, 1.0, 2.5));
        s.push(2, 1, 0.9).push(4, 3, 1.1).push(4, 5, 0.6);
        s.lfo(2, 0.07, TRIANGLE, 0.0).slot(source::LFO + 1, pushing(2, 1), 0.12);
        s.lfo(3, 0.13, SINE, 0.0).slot(source::LFO + 2, dest::PAN, 0.2);
    });
    add("Drifting Fifths", 3.4, |s| {
        s.op(1, 1.0).out(0.5).soft(0.1).env(adsr(0.6, 1.0, 0.95, 1.5)).wave("Resonant triangle", 0.25);
        s.op(2, 1.5).out(0.4).soft(0.1).env(adsr(1.4, 1.0, 0.9, 1.5)).wave("Resonant triangle", 0.4).cents(-2.0);
        s.op(3, 0.5).out(0.45).soft(0.1).env(adsr(0.5, 1.0, 1.0, 1.5));
        s.op(4, 2.0).soft(0.1).env(adsr(2.0, 1.0, 0.8, 1.5));
        s.push(4, 1, 0.5).push(4, 2, 0.5);
        s.copies(3, 11.0, 0.9);
        s.lfo(2, 0.19, SINE, 0.0).slot(source::LFO + 1, of(dest::PLACE, 1), 0.2);
        s.lfo(3, 0.12, SINE, 0.0).slot(source::LFO + 2, of(dest::PLACE, 2), 0.25);
    });
}

#[rustfmt::skip]
fn leads(add: Add) {
    add("Clear Lead", 1.0, |s| {
        s.op(1, 1.0).out(0.7).soft(0.2).env(adsr(0.008, 0.3, 0.85, 0.12));
        s.op(2, 2.0).soft(0.3).keys(-2.0, 0.0).env(adsr(0.008, 0.4, 0.6, 0.12));
        s.op(3, 1.0).soft(0.3).keys(-2.0, 0.0).env(adsr(0.02, 0.4, 0.6, 0.12));
        s.push(2, 1, 0.9).push(3, 1, 1.2).push(3, 3, 0.4);
        s.lfo(1, 5.5, SINE, 0.4).set(params::VIBRATO, 0.16);
        s.legato(0.05);
        s.slot(source::MACROS, dest::DEPTH, 0.3);
    });
    // One operator, by itself, pushed by itself.
    add("Feedback Saw", -0.2, |s| {
        s.op(1, 1.0).out(0.6).soft(0.2).env(adsr(0.005, 0.3, 0.9, 0.1));
        s.op(2, 1.0).out(0.5).soft(0.2).env(adsr(0.005, 0.3, 0.9, 0.1)).cents(8.0);
        s.push(1, 1, 1.3).push(2, 2, 1.2);
        s.filter(2, 5_500.0, 0.8).opens(1.0, adsr(0.005, 0.5, 0.3, 0.2));
        s.lfo(1, 5.7, SINE, 0.5).set(params::VIBRATO, 0.15);
        s.legato(0.06);
    });
    add("Torn Sync", 7.5, |s| {
        s.op(1, 1.0).out(0.6).soft(0.2).env(adsr(0.003, 1.1, 0.25, 0.12)).wave("Synced saw", 0.12).sweeps(0.6);
        s.op(2, 1.0).soft(0.2).env(adsr(0.003, 0.5, 0.5, 0.12));
        s.push(2, 1, 0.5);
        s.filter(1, 9_000.0, 0.6);
        s.slot(source::WHEEL, of(dest::PLACE, 1), 0.4);
        s.lfo(1, 5.6, SINE, 0.5).set(params::VIBRATO, 0.12);
        s.legato(0.04);
    });
    add("Whistling Top", -0.4, |s| {
        s.op(1, 1.0).out(0.75).soft(0.15).env(adsr(0.03, 0.2, 0.95, 0.1));
        s.op(2, 1.0).soft(0.2).env(adsr(0.03, 0.2, 0.6, 0.1));
        s.op(3, 2.0).out(0.14).soft(0.2).env(adsr(0.05, 0.2, 0.9, 0.1));
        s.push(2, 1, 0.4);
        s.lfo(1, 5.9, SINE, 0.35).set(params::VIBRATO, 0.25);
        s.legato(0.08);
    });
}

#[rustfmt::skip]
fn voices(add: Add) {
    // A mouth that opens and shuts four times a bar.
    add("Vowel Bass", 6.7, |s| {
        s.op(1, 1.0).out(0.7).soft(0.15).env(adsr(0.003, 0.3, 1.0, 0.08)).wave("Vowels", 0.4);
        s.op(2, 1.0).soft(0.2).env(adsr(0.003, 0.5, 0.7, 0.08));
        s.op(3, 0.5).out(0.5).soft(0.1).env(adsr(0.003, 0.3, 1.0, 0.08));
        s.push(2, 1, 1.1).push(2, 2, 0.6);
        s.synced(2, TRIANGLE, "1/4");
        s.slot(source::LFO + 1, of(dest::PLACE, 1), 0.4);
        s.slot(source::MACROS, dest::DEPTH, 0.4);
        s.legato(0.05);
    });
    add("Growl", 4.1, |s| {
        s.op(1, 1.0).out(0.7).soft(0.15).env(adsr(0.003, 0.3, 1.0, 0.08));
        s.op(2, 1.0).soft(0.1).env(adsr(0.003, 0.3, 1.0, 0.08));
        s.op(3, 2.0).soft(0.1).env(adsr(0.003, 0.3, 1.0, 0.08));
        s.op(4, 0.5).out(0.4).soft(0.1).env(adsr(0.003, 0.3, 1.0, 0.08));
        s.push(2, 1, 4.2).push(3, 2, 1.9).push(3, 1, 1.2).push(2, 2, 0.9);
        s.filter(4, 850.0, 1.6).set(params::DRIVE, 0.5);
        s.synced(2, FALL, "1/4T");
        s.slot(source::LFO + 1, dest::DEPTH, 0.25);
        s.slot(source::LFO + 1, dest::CUTOFF, 0.12);
        s.legato(0.03);
    });
    add("Two Mouths", 4.5, |s| {
        s.op(1, 1.0).out(0.6).soft(0.15).env(adsr(0.02, 0.9, 0.4, 0.15)).wave("Two formants", 0.1).sweeps(0.7);
        s.op(2, 1.0).out(0.5).soft(0.15).env(adsr(0.15, 0.7, 0.6, 0.15)).wave("One formant", 0.6).sweeps(-0.45).cents(5.0);
        s.op(3, 1.0).soft(0.2).env(adsr(0.02, 0.5, 0.6, 0.15));
        s.push(3, 1, 0.8).push(3, 2, 0.6);
        s.lfo(1, 5.2, SINE, 0.4).set(params::VIBRATO, 0.1);
    });
    add("Robot Choir", 4.2, |s| {
        s.op(1, 1.0).out(0.6).soft(0.1).env(adsr(0.03, 0.3, 0.95, 0.15)).wave("Vowels", 0.7);
        s.op(2, 1.0).out(0.45).soft(0.1).env(adsr(0.03, 0.3, 0.95, 0.15)).wave("Vowels", 0.2).cents(-7.0);
        // It is turned up and down at a pitch that is not the note's.
        s.fixed(3, 62.0).soft(0.0).env(adsr(0.03, 0.3, 1.0, 0.2));
        s.op(1, 1.0).set(knob::MODE, 2.0);
        s.push(3, 1, 7.0);
        s.lfo(2, 3.0, CHANCE, 0.0).slot(source::LFO + 1, of(dest::PLACE, 1), 0.35);
        s.copies(2, 10.0, 0.7);
    });
}

#[rustfmt::skip]
fn drums(add: Add) {
    // The pitch falls into it, and a click is where it began.
    add("Deep Kick", 2.9, |s| {
        s.fixed(1, 46.0).out(0.9).soft(0.2).env(struck(0.55)).phase(0.0);
        s.fixed(2, 92.0).soft(0.3).env(struck(0.06));
        s.fixed(3, 2_100.0).out(0.12).soft(0.4).env(struck(0.012));
        s.push(2, 1, 1.4).push(3, 3, 5.0);
        s.free(struck(0.11)).slide(source::FREE_ENV, of(dest::OP_PITCH, 1), 24.0);
        s.slide(source::KEY, of(dest::OP_PITCH, 1), 12.0);
    });
    add("Hard Snare", 11.2, |s| {
        s.fixed(1, 186.0).out(0.46).soft(0.2).env(struck(0.16));
        s.fixed(2, 331.0).out(0.31).soft(0.3).env(struck(0.1));
        s.fixed(3, 1_730.0).out(0.7).soft(0.3).env(struck(0.26));
        s.fixed(4, 2_917.0).soft(0.0).env(adsr(0.001, 0.1, 1.0, 0.3));
        s.push(4, 4, 12.0).push(4, 3, 12.0).push(4, 2, 0.8);
        s.free(struck(0.03)).slide(source::FREE_ENV, dest::PITCH, 7.0);
        s.filter(5, 140.0, 0.7);
    });
    add("Shut Hat", 8.1, |s| {
        s.fixed(1, 5_300.0).out(1.0).soft(0.3).env(struck(0.09));
        s.fixed(2, 3_170.0).soft(0.0).env(adsr(0.001, 0.1, 1.0, 0.3));
        s.fixed(3, 7_411.0).soft(0.0).env(adsr(0.001, 0.1, 1.0, 0.3));
        s.push(2, 1, 7.0).push(3, 2, 8.0).push(3, 3, 11.0);
        s.filter(5, 6_500.0, 0.7);
        // The key says how long.
        s.slot(source::KEY, of(dest::TIME, 1), 0.5);
    });
    add("Cow Bell", 4.7, |s| {
        s.op(1, 2.12).out(0.75).soft(0.3).env(struck(0.5)).wave("Soft square", 0.6);
        s.op(2, 3.16).out(0.75).soft(0.3).env(struck(0.45)).wave("Soft square", 0.6);
        s.op(3, 5.1).soft(0.6).env(struck(0.03));
        s.push(3, 1, 1.5).push(3, 2, 1.5);
        s.filter(5, 480.0, 0.8);
    });
    add("Rolling Tom", 3.1, |s| {
        s.op(1, 0.5).out(0.85).soft(0.25).env(struck(0.7));
        s.op(2, 0.79).soft(0.4).env(struck(0.2));
        s.op(3, 6.1).soft(0.5).env(struck(0.02));
        s.push(2, 1, 1.2).push(3, 1, 2.0).push(3, 3, 4.0);
        s.free(struck(0.2)).slide(source::FREE_ENV, dest::PITCH, 6.0);
    });
    // Round and round and never quite the same.
    add("Between Stations", 4.5, |s| {
        s.op(1, 1.0).out(0.5).soft(0.0).env(adsr(0.3, 1.0, 1.0, 0.8)).pan(-0.4);
        s.op(2, 2.01).soft(0.0).env(adsr(0.3, 1.0, 1.0, 0.8));
        s.op(3, 3.98).soft(0.0).env(adsr(0.3, 1.0, 1.0, 0.8));
        s.op(4, 0.503).out(0.5).soft(0.0).env(adsr(0.3, 1.0, 1.0, 0.8)).pan(0.4);
        s.push(2, 1, 2.6).push(3, 2, 1.8).push(1, 3, 1.4).push(3, 4, 2.0).push(4, 2, 0.8);
        s.lfo(2, 0.31, CHANCE, 0.0).slot(source::LFO + 1, dest::DEPTH, 0.3);
        s.lfo(3, 0.17, TRIANGLE, 0.0).slot(source::LFO + 2, pushing(3, 2), 0.25);
        s.filter(4, 1_400.0, 0.9);
        s.slot(source::LFO + 2, dest::CUTOFF, 0.2);
    });
    add("Dropping Star", -0.5, |s| {
        s.op(1, 1.0).out(0.6).soft(0.0).env(rings(3.6));
        s.op(2, 1.5).soft(0.0).env(rings(3.0));
        s.op(3, 4.0).soft(0.0).env(rings(2.4));
        s.push(2, 1, 3.0).push(3, 2, 1.6).push(3, 1, 0.9);
        s.free(adsr(0.001, 3.0, 0.0, 1.0)).slide(source::FREE_ENV, dest::PITCH, 24.0);
        s.lfo(2, 11.0, SINE, 0.0).slide(source::LFO + 1, dest::PITCH, 0.7);
        s.copies(3, 20.0, 1.0);
    });
    add("Machine Room", 1.4, |s| {
        s.op(1, 1.0).out(0.5).soft(0.0).env(adsr(0.002, 0.1, 1.0, 0.2)).wave("Metal", 0.2);
        s.op(2, 1.33).soft(0.0).env(adsr(0.002, 0.1, 1.0, 0.2));
        s.op(3, 0.5).out(0.5).soft(0.0).env(adsr(0.002, 0.1, 1.0, 0.2));
        s.push(2, 1, 1.8).push(2, 3, 2.4).push(1, 3, 0.8);
        s.synced(2, CHANCE, "1/16");
        s.slide(source::LFO + 1, of(dest::OP_PITCH, 2), 12.0);
        s.slot(source::LFO + 1, of(dest::PLACE, 1), 0.4);
        s.lfo(3, 4.0, FALL, 0.0).slot(source::LFO + 2, dest::VOLUME, 0.05);
    });
}

/// With a graph: effects that every note has to itself.
#[rustfmt::skip]
fn within(add: &mut dyn FnMut(usize, &'static str, f32, fn(&mut Sound))) {
    // A piano through an amplifier of its own for every key: a chord growls and is no
    // mud.
    add(0, "Hot Tines", -10.9, |s| {
        s.op(1, 1.0).out(0.8).soft(0.5).env(rings(2.6)).keys(-0.2, 0.3);
        s.op(2, 1.0).soft(0.9).env(struck(1.6));
        s.op(3, 14.0).soft(0.9).env(struck(0.22));
        s.push(2, 1, 1.5).push(3, 1, 0.5);
        s.graph(|g| {
            g.insert_before(OUT, Fx::Drive);
        }).fx(1, [0.35, 0.35, 0.7, 1.0]);
        s.slot(source::VELOCITY, dest::FX, 0.35).slot(source::WHEEL, dest::FX, 0.3);
        s.copies(2, 5.0, 0.4);
    });
    // What growls is folded, and what is under it is not.
    add(2, "Folded Floor", -5.6, |s| {
        s.op(1, 1.0).out(0.7).soft(0.2).env(adsr(0.002, 0.5, 0.7, 0.1)).phase(0.0);
        s.op(2, 0.5).out(0.8).soft(0.1).env(adsr(0.002, 0.3, 0.9, 0.1)).phase(0.0);
        s.op(3, 1.0).soft(0.5).env(adsr(0.001, 0.35, 0.3, 0.1));
        s.push(3, 1, 1.2);
        s.filter(2, 1_500.0, 1.0);
        s.graph(|g| {
            let on = way(g, OP, FILTER);
            g.insert(on, Fx::Fold);
            g.send(OP + 1, OUT);
        });
        s.fx(1, [0.25, 0.2, 0.8, 1.0]);
        s.free(struck(0.5)).slot(source::FREE_ENV, dest::FX, 0.3);
        s.slot(source::WHEEL, dest::FX, 0.4);
        s.legato(0.03);
    });
    // A tick, and a pipe for every key that it sets going.
    add(3, "Glass Pipe", 0.9, |s| {
        s.op(1, 1.0).out(0.9).soft(0.5).env(struck(0.05));
        s.op(2, 5.13).soft(0.7).env(struck(0.03));
        s.push(2, 1, 3.0).push(2, 2, 1.5);
        s.graph(|g| {
            g.insert_before(OUT, Fx::Comb);
        });
        s.fx(1, [0.5, 0.82, 0.75, 0.9]);
        s.copies(2, 4.0, 0.7);
    });
    // Few steps to a turn, in tune with every key, and notches that walk through them.
    add(9, "Broken Speaker", 1.6, |s| {
        s.op(1, 1.0).out(0.7).soft(0.2).env(adsr(0.01, 0.4, 0.8, 0.15));
        s.op(2, 2.0).soft(0.3).env(adsr(0.01, 0.6, 0.6, 0.15));
        s.push(2, 1, 2.2).push(2, 2, 0.8);
        s.graph(|g| {
            g.insert_before(OUT, Fx::Phaser);
            let phaser = graph::fx(0);
            g.insert_before(phaser, Fx::Crush);
        });
        s.fx(1, [0.4, 0.7, 0.3, 0.5]).fx(2, [0.45, 0.6, 0.8, 1.0]);
        s.synced(2, SINE, "1/2").slot(source::LFO + 1, dest::FX, 0.3);
        s.lfo(3, 0.7, TRIANGLE, 0.0).slot(source::LFO + 2, dest::FX + 1, 0.2);
    });
}

/// The way there is from one box to another.
fn way(g: &Sketch, from: u8, to: u8) -> graph::Feed {
    let all = g.ways();
    *all.iter().find(|f| f.from == from && f.to == to).expect("a way")
}
