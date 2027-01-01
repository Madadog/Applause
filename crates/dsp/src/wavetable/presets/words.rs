//! The words the sounds are written in.

use std::sync::Arc;

use super::super::board::{board, dest, source};
use super::super::filters::Kind;
use super::super::graph::{self, Sketch};
use super::super::lfo::{Drawn, Point};
use super::super::own::formula::Formula;
use super::super::own::{Between, Own, Table, Wave, LONG};
use super::super::params::Module;
use super::super::params::{self, envelope, filter, hiss, knob, lfo, osc, side, sub, turns};
use super::super::{cloud, copies, rack, tables, warps};
use crate::effects::delay::DIVISIONS;
use crate::effects::lfo::ROUNDS;
use crate::parts::env::knob as env;

/// A sound being written down.
pub struct Sound {
    pub sets: Vec<(u32, f32)>,
    slots: u32,
    own: Own,
}

/// One of its oscillators.
pub struct Osc<'a> {
    sound: &'a mut Sound,
    n: usize,
}

/// An effect.
pub struct Unit<'a> {
    sound: &'a mut Sound,
    n: usize,
}

/// Something that can move something, or be moved: from 1, as they are shown.
pub fn env_of(n: usize) -> usize {
    source::ENV + n - 1
}
pub fn lfo_of(n: usize) -> usize {
    source::LFO + n - 1
}
/// Knob `k`, from 0, of what oscillator `n` is.
pub fn own_of(n: usize, m: Module, k: usize) -> usize {
    dest::own(n - 1, m) + k
}
pub fn osc_of(n: usize, what: usize) -> usize {
    dest::osc(n - 1, what)
}
pub fn filter_of(n: usize, what: usize) -> usize {
    dest::filter(n - 1, what)
}

/// Oscillator `n` as something that moves others, and what of it is moved at the
/// speed of sound.
pub fn out_of(n: usize) -> usize {
    source::OSC + n - 1
}
pub fn phase_of(n: usize) -> usize {
    dest::push(n - 1, dest::TURNS)
}
pub fn frequency_of(n: usize) -> usize {
    dest::push(n - 1, dest::FREQUENCY)
}
pub fn ring_of(n: usize) -> usize {
    dest::push(n - 1, dest::RING)
}

/// An effect's knob among what can be moved.
pub fn effect(id: u32) -> usize {
    let at = rack::MOVED.iter().position(|m| *m == id);
    dest::EFFECTS + at.expect("one that can be moved")
}

impl Sound {
    pub fn new(volume: f32) -> Self {
        Self {
            sets: vec![(params::VOLUME, volume)],
            slots: 0,
            own: Own::default(),
        }
    }

    /// Turn a knob, or turn it again.
    pub fn set(&mut self, id: u32, value: f32) -> &mut Self {
        match self.sets.iter_mut().find(|s| s.0 == id) {
            Some(s) => s.1 = value,
            None => self.sets.push((id, value)),
        }
        self
    }

    /// What there is of it that is not a knob.
    pub fn state(&self) -> Option<Vec<u8>> {
        (self.own != Own::default()).then(|| self.own.to_bytes())
    }

    /// Oscillator `n`, from 1.
    pub fn osc(&mut self, n: usize) -> Osc<'_> {
        self.set(osc(n - 1, knob::ON), 1.0);
        Osc {
            sound: self,
            n: n - 1,
        }
    }

    /// The one underneath, so many octaves down.
    pub fn sub(&mut self, wave: usize, octave: i32, level: f32) -> &mut Self {
        self.set(params::SUB + sub::ON, 1.0)
            .set(params::SUB + sub::WAVE, wave as f32)
            .set(params::SUB + sub::OCTAVE, octave as f32)
            .set(params::SUB + sub::LEVEL, level)
    }
    /// Not through the filters.
    pub fn sub_past(&mut self) -> &mut Self {
        self.set(params::SUB + sub::PAST, 1.0)
    }

    pub fn noise(&mut self, colour: f32, level: f32) -> &mut Self {
        self.set(params::NOISE + hiss::ON, 1.0)
            .set(params::NOISE + hiss::COLOUR, colour)
            .set(params::NOISE + hiss::LEVEL, level)
            .set(params::NOISE + hiss::WIDTH, 0.7)
    }

    pub fn filter(&mut self, n: usize, kind: Kind, hz: f32, resonance: f32) -> &mut Self {
        self.set(filter(n - 1, side::KIND), kind as u8 as f32)
            .set(filter(n - 1, side::CUTOFF), hz)
            .set(filter(n - 1, side::RESONANCE), resonance)
    }
    pub fn of_filter(&mut self, n: usize, what: u32, v: f32) -> &mut Self {
        self.set(filter(n - 1, what), v)
    }
    pub fn drive(&mut self, n: usize, v: f32) -> &mut Self {
        self.of_filter(n, side::DRIVE, v)
    }
    pub fn track(&mut self, n: usize, v: f32) -> &mut Self {
        self.of_filter(n, side::KEY_TRACK, v)
    }

    /// A slot: `from` moves `to` by `by`.
    pub fn slot(&mut self, from: usize, to: usize, by: f32) -> &mut Self {
        let (b, n) = (board(), self.slots);
        self.slots += 1;
        self.set(b.source(n), from as f32)
            .set(b.dest(n), to as f32)
            .set(b.amount(n), by)
    }
    /// The last slot, as far as `from` says and bent by `curve`.
    pub fn via(&mut self, from: usize, curve: f32) -> &mut Self {
        let (b, n) = (board(), self.slots - 1);
        let (via, bend) = (b.via(n).expect("a second"), b.curve(n).expect("a curve"));
        if from != 0 {
            self.set(via, from as f32);
        }
        if curve != 0.0 {
            self.set(bend, curve);
        }
        self
    }
    /// Two slots: `from` moves `to` by `low`, and by `high` once `by` is all the
    /// way up. Half way there it is as if the amount were half way.
    pub fn swells(
        &mut self,
        by: usize,
        from: usize,
        to: usize,
        [low, high]: [f32; 2],
    ) -> &mut Self {
        let dest = &board().dests[to];
        let [a, half, b] = [low, 0.5 * (low + high), high].map(|x| dest.reach(x));
        let curve = ((b - a) / (half - a) - 1.0).log2() / 5.0;
        self.slot(from, to, low)
            .slot(by, to, dest.amount(b - a))
            .via(from, curve)
    }
    /// A slot that moves a pitch by so many semitones, or a cutoff by so many
    /// octaves.
    pub fn slide(&mut self, from: usize, to: usize, by: f32) -> &mut Self {
        self.slot(from, to, board().dests[to].amount(by))
    }
    /// Envelope `e` opens filter `n` by so many octaves.
    pub fn opens(&mut self, e: usize, n: usize, octaves: f32) -> &mut Self {
        self.slide(env_of(e), filter_of(n, dest::CUTOFF), octaves)
    }

    /// Envelope `n`; the first is how loud the note is.
    pub fn env(&mut self, n: usize, e: Env) -> &mut Self {
        for (k, x) in e.0.into_iter().enumerate() {
            self.set(envelope(n - 1) + k as u32, x);
        }
        self
    }

    /// LFO `n`, `hz` times a second: which wave is its place in the list.
    pub fn lfo(&mut self, n: usize, wave: usize, hz: f32) -> &mut Self {
        self.set(lfo(n - 1) + turns::WAVE, wave as f32)
            .set(lfo(n - 1) + turns::RATE, hz)
    }
    /// Once in so long of the song.
    pub fn synced(&mut self, n: usize, wave: usize, round: &str) -> &mut Self {
        let at = ROUNDS.iter().position(|r| r.0 == round).expect(round);
        self.set(lfo(n - 1) + turns::WAVE, wave as f32)
            .set(lfo(n - 1) + turns::SYNC, 1.0)
            .set(lfo(n - 1) + turns::DIVISION, at as f32)
    }
    pub fn of_lfo(&mut self, n: usize, what: u32, v: f32) -> &mut Self {
        self.set(lfo(n - 1) + what, v)
    }
    /// What LFO `n` goes along; it only goes up.
    pub fn drawn(&mut self, n: usize, points: &[Point]) -> &mut Self {
        self.own.lfos[n - 1] = Drawn::of(points);
        self.set(lfo(n - 1) + turns::WAVE, 0.0)
            .set(lfo(n - 1) + turns::GOES, 1.0)
    }

    pub fn unit(&mut self, n: usize) -> Unit<'_> {
        self.set(rack::unit(n) + rack::ON, 1.0);
        Unit { sound: self, n }
    }
    /// The one that is there most: so far apart, so much of it.
    pub fn chorus(&mut self, depth: f32, mix: f32) -> &mut Self {
        self.unit(rack::at::CHORUS).knob(1, depth).knob(4, mix);
        self
    }
    /// `kind`: Classic, Room, Hall, Plate.
    pub fn reverb(&mut self, kind: usize, seconds: f32, mix: f32) -> &mut Self {
        let unit = self.unit(rack::at::REVERB).knob(0, kind as f32);
        unit.knob(2, seconds).knob(7, mix);
        self
    }
    pub fn delay(&mut self, length: &str, feedback: f32, mix: f32) -> &mut Self {
        let at = DIVISIONS.iter().position(|d| d.0 == length).expect(length);
        let unit = self.unit(rack::at::DELAY).knob(1, at as f32);
        unit.knob(4, feedback).knob(9, mix);
        self
    }
    /// `curve`: Soft, Tape, Tube, Clip, Fold.
    pub fn distort(&mut self, curve: usize, drive: f32, tone: f32, mix: f32) -> &mut Self {
        let unit = self.unit(rack::at::DISTORTION).knob(0, curve as f32);
        unit.knob(1, drive).knob(2, tone).knob(4, mix);
        self
    }
    pub fn phaser(&mut self, hz: f32, depth: f32, mix: f32) -> &mut Self {
        let unit = self.unit(rack::at::PHASER).knob(2, hz);
        unit.knob(3, depth).knob(5, mix);
        self
    }

    /// The graph inside each note, drawn: after everything that says what goes where
    /// without it.
    pub fn graph(&mut self, draw: impl FnOnce(&mut Sketch)) -> &mut Self {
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
    pub fn fx(&mut self, n: usize, knobs: [f32; 4]) -> &mut Self {
        for (k, v) in knobs.into_iter().enumerate() {
            self.set(graph::SHAPE.fx_knob(n - 1, k), v);
        }
        self
    }

    /// One note at a time, and how long it takes from one to the next.
    pub fn legato(&mut self, glide: f32) -> &mut Self {
        self.set(params::PLAY, 2.0).set(params::GLIDE, glide)
    }
    pub fn mono(&mut self, glide: f32) -> &mut Self {
        self.set(params::PLAY, 1.0).set(params::GLIDE, glide)
    }
    pub fn vibrato(&mut self, depth: f32, hz: f32) -> &mut Self {
        self.set(params::VIBRATO, depth)
            .set(params::VIBRATO_RATE, hz)
    }
}

impl Unit<'_> {
    /// Its `k`th knob.
    pub fn knob(self, k: usize, v: f32) -> Self {
        self.sound.set(rack::own(self.n, k), v);
        self
    }
    /// Which it is in the row, from 1.
    pub fn place(self, at: usize) -> Self {
        self.sound.set(rack::unit(self.n) + rack::PLACE, at as f32);
        self
    }
}

/// A ratio as its two knobs: under 1 there is only a half, and what is over it.
fn coarse_and_fine(ratio: f32) -> (f32, f32) {
    let round = |x: f32| (x * 1_000.0).round() / 1_000.0;
    match ratio < 1.0 {
        true => (0.0, round(ratio - 0.5)),
        false => (ratio.floor(), round(ratio.fract())),
    }
}

fn place(names: Vec<&str>, name: &str) -> f32 {
    names.iter().position(|n| *n == name).expect(name) as f32
}

impl Osc<'_> {
    pub fn set(self, what: u32, value: f32) -> Self {
        self.sound.set(osc(self.n, what), value);
        self
    }
    /// It only moves others.
    pub fn unheard(self) -> Self {
        self.set(knob::ON, 0.0)
    }
    fn module(self, m: Module) -> Self {
        self.set(knob::MODULE, m as u8 as f32)
    }
    pub fn table(self, name: &str, position: f32) -> Self {
        let table = place(tables::names(), name);
        self.set(knob::TABLE, table).set(knob::POSITION, position)
    }
    /// A table of its own, of `long` frames, from a formula.
    pub fn formula(self, name: &str, text: &str, long: usize, position: f32) -> Self {
        let formula = Formula::new(text).expect(text);
        let last = (long - 1).max(1) as f32;
        let frame = |k: usize| Wave::of(&formula.wave(LONG, k as f32 / last));
        let mut table = Table::new(name, (0..long).map(frame).collect());
        table.between = Between::Fade;
        self.sound.own.tables[self.n] = Some(Arc::new(table));
        self.set(knob::TABLE, tables::OWN as f32)
            .set(knob::POSITION, position)
    }
    /// Saw at two thirds, pulse at the top.
    pub fn analog(self, shape: f32, pulse: f32, sync: f32) -> Self {
        let new = self.module(Module::Analog).set(knob::SHAPE, shape);
        new.set(knob::PULSE, pulse).set(knob::SYNC, sync)
    }
    /// A sine pushed by one at `ratio`, by `depth`.
    pub fn stack(self, ratio: f32, depth: f32) -> Self {
        let (coarse, fine) = coarse_and_fine(ratio);
        let new = self.module(Module::Stack).set(knob::DEPTH_1, depth);
        new.set(knob::COARSE_1, coarse).set(knob::FINE_1, fine)
    }
    /// And a second one: `wiring` in a row, side by side, or one on both.
    pub fn second(self, wiring: usize, ratio: f32, depth: f32) -> Self {
        let (coarse, fine) = coarse_and_fine(ratio);
        let new = self
            .set(knob::WIRING, wiring as f32)
            .set(knob::DEPTH_2, depth);
        new.set(knob::COARSE_2, coarse).set(knob::FINE_2, fine)
    }
    /// `wave`: Saw, Square, Pulse, Two humps, Edge.
    pub fn bent(self, wave: usize, bend: f32, peak: f32) -> Self {
        let new = self.module(Module::Bent).set(knob::FIRST, wave as f32);
        new.set(knob::BEND, bend).set(knob::RESONANCE, peak)
    }
    pub fn harmonics(self, count: f32, tilt: f32, odd: f32, stretch: f32) -> Self {
        let new = self.module(Module::Harmonics).set(knob::COUNT, count);
        new.set(knob::TILT, tilt)
            .set(knob::ODD, odd)
            .set(knob::STRETCH, stretch)
    }
    pub fn formant(self, at: f32, height: f32) -> Self {
        self.set(knob::PEAK, at).set(knob::HEIGHT, height)
    }
    /// `kind`: Hiss, Held, Crackle, Chaos.
    pub fn noise(self, kind: usize, colour: f32, focus: f32, density: f32) -> Self {
        let new = self.module(Module::Noise).set(knob::KIND, kind as f32);
        new.set(knob::COLOUR, colour)
            .set(knob::SMOOTH, focus)
            .set(knob::DENSITY, density)
    }
    pub fn pluck(self, bright: f32, ring: f32, colour: f32, place: f32) -> Self {
        let new = self.module(Module::Pluck).set(knob::DAMPING, bright);
        new.set(knob::DECAY, ring)
            .set(knob::PLUCK, colour)
            .set(knob::PICK, place)
    }
    /// Its table in grains, from about here and no further from there than that:
    /// `long`, 0 to 1, as the knob has it.
    pub fn cloud(self, place: f32, spread: f32, long: f32) -> Self {
        let new = self.module(Module::Cloud).set(knob::PLACE, place);
        new.set(knob::STRAY, spread).set(knob::LONG, long)
    }
    /// So many of them another note, of those the list has under that name.
    pub fn scatter(self, notes: &str, x: f32) -> Self {
        let notes = place(cloud::NAMES.to_vec(), notes);
        self.set(knob::NOTES, notes).set(knob::SCATTER, x)
    }
    pub fn level(self, x: f32) -> Self {
        self.set(knob::LEVEL, x)
    }
    pub fn pan(self, x: f32) -> Self {
        self.set(knob::PAN, x)
    }
    pub fn semis(self, x: i32) -> Self {
        self.set(knob::COARSE, x as f32)
    }
    pub fn cents(self, x: f32) -> Self {
        self.set(knob::FINE, x)
    }
    /// So many copies, so far apart in hundredths, and so wide.
    pub fn copies(self, n: usize, cents: f32, width: f32) -> Self {
        let new = self.set(knob::COPIES, n as f32);
        new.set(knob::DETUNE, cents).set(knob::WIDTH, width)
    }
    pub fn apart(self, name: &str) -> Self {
        self.set(knob::APART, place(copies::NAMES.to_vec(), name))
    }
    pub fn fan(self, x: f32) -> Self {
        self.set(knob::FAN, x)
    }
    pub fn warp(self, name: &str, amount: f32) -> Self {
        let kind = place(warps::names(), name);
        self.set(knob::WARP_A, kind).set(knob::AMOUNT_A, amount)
    }
    pub fn again(self, name: &str, amount: f32) -> Self {
        let kind = place(warps::names(), name);
        self.set(knob::WARP_B, kind).set(knob::AMOUNT_B, amount)
    }
    /// To the second filter as far as this, and past both as far as that.
    pub fn to(self, x: f32) -> Self {
        self.set(knob::TO, x)
    }
    pub fn past(self, x: f32) -> Self {
        self.set(knob::PAST, x)
    }
    /// Every note begins here in the wave.
    pub fn phase(self, turns: f32) -> Self {
        self.set(knob::PHASE, turns).set(knob::CHANCE, 0.0)
    }
}

/// The nine knobs of an envelope.
#[derive(Clone, Copy)]
pub struct Env([f32; env::COUNT as usize]);

/// Up in `attack`, down to `sustain` in `decay`, and gone in `release`.
pub fn adsr(attack: f32, decay: f32, sustain: f32, release: f32) -> Env {
    Env([0.0, attack, decay, sustain, 1.0, sustain, release, 0.0, 0.6])
}

/// Struck: most of it gone in a third of `seconds`, and all of it in half as
/// much again. Let go, it is damped.
pub fn struck(seconds: f32) -> Env {
    let release = (0.3 * seconds).clamp(0.02, 0.35);
    let fall = 1.15 * seconds;
    Env([
        0.0,
        0.001,
        0.35 * seconds,
        0.3,
        fall,
        0.0,
        release,
        0.0,
        0.7,
    ])
}

/// Struck, and left to ring when it is let go.
pub fn rings(seconds: f32) -> Env {
    let mut e = struck(seconds);
    e.0[env::RELEASE as usize] = 0.5 * seconds;
    e
}

impl Env {
    pub fn after(mut self, delay: f32) -> Self {
        self.0[env::DELAY as usize] = delay;
        self
    }
    pub fn bent(mut self, rises: f32, falls: f32) -> Self {
        self.0[env::RISES as usize] = rises;
        self.0[env::FALLS as usize] = falls;
        self
    }
}

/// The waves of an LFO, by number.
pub const SINE: usize = 1;
pub const TRIANGLE: usize = 2;
pub const CHANCE: usize = 6;
pub const WANDER: usize = 7;

/// The points of a drawing: a corner, one the line bends after, and one that
/// stays.
pub fn p(x: f32, y: f32) -> Point {
    Point::new(x, y)
}
pub fn b(x: f32, y: f32, bend: f32) -> Point {
    Point::bent(x, y, bend)
}
pub fn s(x: f32, y: f32) -> Point {
    Point::stay(x, y)
}
/// So many steps, each as high as it says.
pub fn steps(all: &[f32]) -> Vec<Point> {
    let n = all.len() as f32;
    let each = all.iter().enumerate().map(|(k, y)| s(k as f32 / n, *y));
    each.chain([p(1.0, all[all.len() - 1])]).collect()
}
