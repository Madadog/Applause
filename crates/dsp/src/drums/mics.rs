//! **The microphones, and the room they stand in** — what makes eighteen drums
//! one kit.
//!
//! A drum on its own, up close, is not how anybody has ever heard one. A
//! recorded kit is a pair of microphones a metre over everything, with the
//! close ones mixed in underneath, in a room that answers; and the snare buzzes
//! whenever anything else is hit. So the drums of [`super::struck`] are put
//! where they stand ([`stands`]) and heard three ways:
//!
//! * **close**: what the voices themselves add to the output;
//! * **overheads** ([`Mics::hear`]): each drum reaches the left and the right
//!   one after as long as the sound takes, and as much weaker as it is further.
//!   That is the whole of the picture's width and depth: there is no effect in
//!   it;
//! * **the room**: the overheads' signal off the walls, a few echoes and then a
//!   field of twelve delays that feed each other, the high end dying first. It
//!   can be leaned on by a compressor of its own, which is the sound of a big
//!   rock kit.
//!
//! And the **buzz**: kick and toms shake the snare's wires.
//!
//! The older kits use none of this and pay nothing for it: it wakes when a
//! struck drum is heard, and sleeps once the room has died away.

use super::parts::{fall, relax, Pass, Rng, Svf};
use super::specs;
use super::struck::Wash;
use super::voice::TICK;
use super::Slot;

/// What a kit has its microphones set to, with the master knobs added.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MicKnobs {
    /// `0..=1` each.
    pub over: f32,
    pub room: f32,
    /// Seconds for the room to fall 60 dB.
    pub secs: f32,
    /// How hard the room is leaned on.
    pub squash: f32,
    pub buzz: f32,
}

/// The longest a sound takes to a microphone, in samples at any rate.
const REACH: usize = 2_048;
/// How far the snare's lower head has to be thrown before the wires leave it.
const LIFT: f32 = 0.06;
/// Below this the room is empty (-110 dB).
const EMPTY: f32 = 3e-6;

/// Where a slot's drum stands, in metres: to the right as the audience sees it,
/// towards them, and up.
pub fn stands(slot: Slot) -> [f32; 3] {
    use Slot::*;
    match slot {
        Kick | Kick2 => [0.0, 0.35, 0.30],
        Snare | Snare2 | Rim => [0.22, -0.10, 0.65],
        ClosedHat | OpenHat => [0.62, -0.05, 0.95],
        LowTom => [-0.58, -0.10, 0.65],
        MidTom => [-0.18, 0.35, 0.90],
        HighTom => [0.20, 0.35, 0.90],
        Crash => [0.60, 0.40, 1.25],
        Ride => [-0.68, 0.20, 1.05],
        Splash => [-0.20, 0.50, 1.25],
        Clap => [0.10, 0.60, 1.10],
        Bells => [0.25, 0.45, 0.95],
        Shakers => [-0.70, 0.55, 1.15],
        Hands => [0.75, 0.50, 0.80],
        Latin => [0.80, 0.30, 1.05],
    }
}
/// The two overheads.
pub const PAIR: [[f32; 3]; 2] = [[-0.62, 0.0, 1.95], [0.62, 0.0, 1.95]];

const LINES: usize = 12;
/// Milliseconds round each way through the room. Unrelated, so that no echo
/// lines up with another.
const WALLS: [f32; LINES] = [
    11.3, 13.9, 16.7, 19.1, 22.9, 25.7, 29.3, 32.9, 36.1, 40.7, 44.3, 49.1,
];
/// The first echoes: after how long (ms), how strong, and from which overhead
/// to which ear. The floor first, then the walls.
const ECHOES: [(f32, f32, usize, usize); 10] = [
    (3.1, 0.55, 0, 0),
    (3.4, 0.55, 1, 1),
    (7.9, 0.42, 1, 0),
    (8.7, 0.42, 0, 1),
    (12.3, 0.36, 0, 0),
    (13.1, 0.34, 1, 1),
    (17.9, -0.30, 1, 0),
    (19.3, -0.28, 0, 1),
    (24.1, 0.24, 0, 0),
    (26.3, 0.24, 1, 1),
];

pub struct Mics {
    sr: f32,
    /// Whether there is anything to do at all, and whether everything below has
    /// been forgotten.
    awake: bool,
    asleep: bool,
    quiet: u32,
    /// What is on its way to the overheads, round and round. `at` is now.
    over: [Vec<f32>; 2],
    at: usize,
    /// By slot and microphone: how many samples away, and how much arrives.
    paths: [[(usize, f32); 2]; super::SLOTS],
    /// An overhead mix is not where the bottom end comes from.
    thin: [Svf; 2],
    dull: [f32; 2],
    dull_k: f32,
    /// What the overheads heard, for the echoes.
    past: [Vec<f32>; 2],
    past_at: usize,
    echoes: [(usize, f32, usize, usize); 10],
    /// The field: a row is what all twelve were given at one moment, and each
    /// is read as far back as it is long.
    field: Vec<[f32; LINES]>,
    field_at: usize,
    long: [usize; LINES],
    keep: [f32; LINES],
    damp: [f32; LINES],
    damp_k: f32,
    secs: f32,
    loud: f32,
    /// What the compressor on the room turns it to, and by how much a sample.
    lean: [f32; 2],
    now: [f32; 4],
    // --- the buzz ---
    shaken: Vec<f32>,
    wires: Wash,
    swing: f32,
    felt: [f32; TICK],
    heard: [f32; TICK],
    tick: usize,
}

impl Mics {
    pub fn new(sr: f32, max_block: usize) -> Mics {
        let long = (max_block + REACH).next_power_of_two();
        let ms = |ms: f32| ((ms * 0.001 * sr) as usize).max(1);
        let paths = std::array::from_fn(|i| {
            let at = stands(super::INFO[i].slot);
            PAIR.map(|mic| {
                let far: f32 = at.iter().zip(&mic).map(|(a, b)| (a - b) * (a - b)).sum();
                let far = far.sqrt();
                // Less what they all share: half a metre of nothing happening.
                let late = ((far - 0.5) / 343.0 * sr) as usize;
                (late.min(REACH - 1), 1.1 / far)
            })
        });
        Mics {
            sr,
            awake: false,
            asleep: true,
            quiet: 0,
            over: std::array::from_fn(|_| vec![0.0; long]),
            at: 0,
            paths,
            thin: [Svf::new(Pass::High, 150.0, 0.6, sr); 2],
            dull: [0.0; 2],
            dull_k: 1.0 - relax(1.0 / (std::f32::consts::TAU * 13_000.0), sr),
            past: std::array::from_fn(|_| vec![0.0; ms(30.0).next_power_of_two()]),
            past_at: 0,
            echoes: ECHOES.map(|(t, g, from, to)| (ms(t), g, from, to)),
            field: vec![[0.0; LINES]; ms(50.0).next_power_of_two()],
            field_at: 0,
            long: WALLS.map(ms),
            keep: [0.0; LINES],
            damp: [0.0; LINES],
            damp_k: 1.0 - relax(1.0 / (std::f32::consts::TAU * 4_800.0), sr),
            secs: 0.0,
            loud: 0.0,
            lean: [1.0, 0.0],
            now: [0.0; 4],
            shaken: vec![0.0; max_block],
            wires: Wash::OFF,
            swing: 0.0,
            felt: [0.0; TICK],
            heard: [0.0; TICK],
            tick: 0,
        }
    }

    /// One drum's signal, `from` samples into the block being made.
    pub fn hear(&mut self, slot: Slot, x: &[f32], from: usize) {
        self.awake = true;
        let mask = self.over[0].len() - 1;
        for (over, (late, gain)) in self.over.iter_mut().zip(self.paths[slot as usize]) {
            let start = (self.at + from + late) & mask;
            let first = (over.len() - start).min(x.len());
            let (a, b) = x.split_at(first);
            // Rounded to a millionth, so that the sum is exact and comes out
            // the same whichever drum is added first. Which that is depends on
            // the block, the drums not being equally far away.
            let add = |to: &mut [f32], x: &[f32]| {
                for (o, x) in to.iter_mut().zip(x) {
                    *o += (x * gain + 12.0) - 12.0;
                }
            };
            add(&mut over[start..start + first], a);
            add(&mut over[..b.len()], b);
        }
        use Slot::*;
        if matches!(slot, Kick | Kick2 | LowTom | MidTom | HighTom) {
            let to = &mut self.shaken[from..from + x.len()];
            to.iter_mut().zip(x).for_each(|(o, x)| *o += x);
        }
    }

    pub fn awake(&self) -> bool {
        self.awake
    }

    /// Add what the microphones hear of this block.
    pub fn run(&mut self, l: &mut [f32], r: &mut [f32], k: MicKnobs) {
        if !self.awake {
            return;
        }
        self.set(k.secs);
        let want = [k.over, k.room, k.squash, k.buzz];
        let glide = 1.0 - relax(0.005, self.sr);
        let (rise, sink) = (1.0 - relax(0.002, self.sr), 1.0 - relax(0.14, self.sr));
        let rest_after = (0.1 * self.sr) as u32;
        let mask = self.over[0].len() - 1;
        let was = self.past[0].len() - 1;
        for i in 0..l.len() {
            let raw = [0, 1].map(|side: usize| std::mem::take(&mut self.over[side][self.at]));
            let shaken = std::mem::take(&mut self.shaken[i]);
            self.at = (self.at + 1) & mask;
            // Asked sample by sample, so that when it wakes and when it rests
            // do not depend on where a block ends.
            let silent = raw == [0.0; 2] && shaken == 0.0;
            if self.asleep {
                if silent {
                    self.quiet = self.quiet.saturating_add(1);
                    continue;
                }
                // From silence there is nothing to glide from.
                (self.asleep, self.now) = (false, want);
            }
            for (now, want) in self.now.iter_mut().zip(want) {
                *now += (want - *now) * glide;
            }
            let [over, room, squash, buzz] = self.now;
            let mut x = [0.0f32; 2];
            for side in 0..2 {
                let v = self.thin[side].step(raw[side]);
                self.thin[side].settle();
                self.dull[side] += (v - self.dull[side]) * self.dull_k;
                x[side] = crate::fd(self.dull[side]);
            }
            if buzz > 0.0 {
                let v = self.buzz(shaken) * buzz;
                x[0] += v;
                x[1] += v;
            }
            let mut y = [x[0] * over, x[1] * over];
            if room > 0.0 {
                let w = self.room(x, was);
                let key = w[0].abs().max(w[1].abs());
                self.loud += (key - self.loud) * if key > self.loud { rise } else { sink };
                // Five to one over a twelfth, and the level it takes given back.
                // Worked out now and then and glided to, being a power.
                if self.past_at.is_multiple_of(TICK) {
                    let over = (self.loud * 12.0).max(1.0);
                    let want = 1.0 + squash * (2.4 * over.powf(-0.8) - 1.0);
                    self.lean[1] = (want - self.lean[0]) / TICK as f32;
                }
                self.lean[0] += self.lean[1];
                let gain = self.lean[0];
                y[0] += w[0] * room * gain;
                y[1] += w[1] * room * gain;
            }
            l[i] += y[0];
            r[i] += y[1];
            if silent && x.iter().chain(&y).all(|x| x.abs() < EMPTY) {
                self.quiet += 1;
                if self.quiet > rest_after {
                    self.rest();
                }
            } else {
                self.quiet = 0;
            }
        }
        // Nothing more is on its way, however far off it was heard.
        self.awake = !(self.asleep && self.quiet > REACH as u32);
    }

    /// The snare's wires, shaken by whatever else is hit. It is worked out a
    /// tick at a time and so a tick late, which is a third of a millisecond.
    fn buzz(&mut self, x: f32) -> f32 {
        let out = self.heard[self.tick];
        self.felt[self.tick] = x;
        self.tick += 1;
        if self.tick == TICK {
            self.tick = 0;
            let sink = fall(0.35, self.sr);
            for x in &mut self.felt {
                self.swing = x.abs().max(self.swing * sink);
                // A little is not enough to lift them.
                *x = (self.swing - LIFT).max(0.0);
            }
            self.heard = [0.0; TICK];
            if self.swing > LIFT {
                if !self.wires.on() {
                    self.wires = Wash::steady(&specs::BUZZ, self.sr, &mut Rng::new(77));
                }
                self.wires.add(&mut self.heard, Some(&self.felt));
            } else if self.swing < 1e-9 {
                self.swing = 0.0;
            }
        }
        out
    }

    fn set(&mut self, secs: f32) {
        let secs = secs.clamp(0.08, 4.0);
        if secs == self.secs {
            return;
        }
        self.secs = secs;
        self.keep = self.long.map(|n| fall(secs, self.sr).powi(n as i32));
    }

    fn room(&mut self, x: [f32; 2], mask: usize) -> [f32; 2] {
        for (past, x) in self.past.iter_mut().zip(x) {
            past[self.past_at] = x;
        }
        let mut y = [0.0f32; 2];
        for (late, gain, from, to) in self.echoes {
            y[to] += self.past[from][(self.past_at.wrapping_sub(late)) & mask] * gain;
        }
        self.past_at = (self.past_at + 1) & mask;
        let wide = self.field.len() - 1;
        let at = self.field_at;
        let (mut heard, mut back) = ([0.0f32; LINES], [0.0f32; LINES]);
        for i in 0..LINES {
            heard[i] = self.field[at.wrapping_sub(self.long[i]) & wide][i];
        }
        for i in 0..LINES {
            self.damp[i] += (heard[i] - self.damp[i]) * self.damp_k;
            // Highs die first, but not to nothing.
            heard[i] = self.damp[i] * 0.85 + heard[i] * 0.15;
        }
        // What is heard by each line is every line, turned about: none of the
        // energy is lost except where `keep` takes it.
        let all = heard.iter().sum::<f32>() * (2.0 / LINES as f32);
        let [a, b] = y.map(|y| y * 0.5);
        let into = [a, b, -a, -b, a, b, -a, -b, a, b, -a, -b];
        for i in 0..LINES {
            back[i] = (heard[i] - all) * self.keep[i] + into[i];
        }
        self.field[at] = back;
        self.field_at = (at + 1) & wide;
        let side = |s: usize| {
            (heard[s] + heard[4 + s] + heard[8 + s]) - (heard[2 + s] + heard[6 + s] + heard[10 + s])
        };
        [y[0] * 0.8 + side(0), y[1] * 0.8 + side(1)]
    }

    /// Back to the state it was made in, without letting go of any memory.
    fn rest(&mut self) {
        self.past.iter_mut().for_each(|v| v.fill(0.0));
        self.field.fill([0.0; LINES]);
        (self.past_at, self.field_at) = (0, 0);
        self.thin = [Svf::new(Pass::High, 150.0, 0.6, self.sr); 2];
        (self.dull, self.damp, self.loud) = ([0.0; 2], [0.0; LINES], 0.0);
        self.lean = [1.0, 0.0];
        (self.wires, self.swing, self.tick) = (Wash::OFF, 0.0, 0);
        (self.felt, self.heard) = ([0.0; TICK], [0.0; TICK]);
        self.quiet = 0;
        self.asleep = true;
    }
}
