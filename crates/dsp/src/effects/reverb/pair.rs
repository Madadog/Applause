//! **Twice eight lines**, for a tail that wanders without going out of tune,
//! and for two rooms with a door between them.
//!
//! Each eight are mixed by a Hadamard matrix, and then the two eights are
//! turned into one another by an angle. An eighth of a turn makes one network
//! of sixteen of them; nothing at all makes two that know nothing of each
//! other; and in between some of what is in one goes through to the other each
//! time round and some of that comes back (Das and Abel's grouped networks).
//! All of it is a turning of sixteen numbers, so nothing is lost or gained but
//! by what the lines are told to lose.
//!
//! What wanders is the matrix and not the lines: before they are mixed, pairs
//! of them are turned into one another by angles that go to and fro. A line
//! that gets longer lowers whatever is in it. This does not, and it needs no
//! reading between two samples, which would eat the top (Schlecht and Habets).

use std::f32::consts::FRAC_PI_4;

use super::tank::{Lengths, Loss, Rows, Tank, Times, Turns};
use super::{hadamard, size, Eight, Mode, Settings, Smear};

/// The lines of the smooth one, in ms: every other one in the other eight.
const SMOOTH: [Eight; 2] = [
    [31.3, 36.7, 43.1, 50.9, 59.3, 69.7, 82.1, 96.7],
    [33.9, 39.7, 46.7, 54.7, 64.1, 75.7, 89.3, 104.9],
];
/// The lines of the two rooms.
const ROOMS: [Eight; 2] = [
    [19.3, 23.1, 27.7, 31.9, 35.3, 40.9, 45.1, 50.3],
    [47.9, 56.3, 64.7, 75.1, 84.7, 95.9, 108.1, 121.3],
];

/// How far a pair is turned at most, and how often a second.
const FAR: f32 = 2.4;
const PACE: f32 = 0.12;

/// The angle a door opened so far turns by.
fn angle(door: f32) -> f32 {
    FRAC_PI_4 * door.clamp(0.0, 1.0).powf(1.5)
}

/// How the sound in two rooms goes down: what of each one's energy is lost and
/// what goes through the door, a second.
#[derive(Clone, Copy, Debug)]
pub struct Fall {
    /// The two speeds there are, slowest first, and how much of each is heard.
    speeds: [f32; 2],
    parts: [f32; 2],
}

impl Fall {
    /// Rooms that ring for `first` and `second` seconds by themselves.
    pub(super) fn new(first: f32, second: f32, door: f32, room: f32) -> Self {
        let through = angle(door).sin().powi(2);
        let round = ROOMS.map(|ms| ms.iter().sum::<f32>() / 8.0 * 0.001 * size(room));
        let loses = |seconds: f32| 6.0 * std::f32::consts::LN_10 / seconds.max(0.02);
        // So much each time round, and it is round many times a second.
        let goes = -(1.0 - through).ln();
        let (out, back) = (goes / round[0], goes / round[1]);
        let (a, d) = (-loses(first) - out, -loses(second) - back);
        let mean = 0.5 * (a + d);
        let q = (0.25 * (a - d).powi(2) + out * back).sqrt().max(1e-6);
        // All of it begins in the first. The second is heard through the door,
        // and what is in it is spread over longer lines.
        let own = (a - mean) / q;
        let other = through * out / q * round[0] / round[1];
        Self {
            speeds: [mean + q, mean - q],
            parts: [0.5 * (1.0 + own + other), 0.5 * (1.0 - own - other)],
        }
    }

    /// How loud it is `t` seconds on, in dB under where it began.
    pub fn at(&self, t: f32) -> f32 {
        let power =
            self.parts[0] * (self.speeds[0] * t).exp() + self.parts[1] * (self.speeds[1] * t).exp();
        10.0 * power.max(1e-20).log10()
    }
}

pub(in super::super) struct Pair {
    sr: f32,
    smear: Smear,
    lines: Rows<16>,
    long: Lengths<16>,
    write: usize,
    loss: Loss<16>,
    turns: Turns<8>,
    /// How much goes through from one eight to the other: cosine, sine, and
    /// how loud each eight is.
    mix: [f32; 4],
    mix_to: [f32; 4],
    mix_by: [f32; 4],
    /// 1 for the smooth one: what goes in goes into both.
    both: f32,
}

impl Pair {
    pub fn new(sr: f32) -> Self {
        let longest = ROOMS[1][7] * 0.001 * size(1.0) * sr;
        Self {
            sr,
            smear: Smear::new(sr),
            lines: Rows::new(longest + 4.0),
            long: Lengths::new(),
            write: 0,
            loss: Loss::new(sr),
            turns: Turns::new(),
            mix: [0.0; 4],
            mix_to: [0.0; 4],
            mix_by: [0.0; 4],
            both: 0.0,
        }
    }
}

impl Tank for Pair {
    fn lay(&mut self, set: &Settings, jump: bool) {
        self.both = (set.mode == Mode::Smooth) as u8 as f32;
        let lines = if set.mode == Mode::Smooth {
            SMOOTH
        } else {
            ROOMS
        };
        for k in 0..16 {
            let ms = lines[k / 8][k % 8] * size(set.room);
            self.long.to[k] = (ms * 0.001 * self.sr).round().max(8.0);
        }
        if jump {
            self.long.jump();
            self.smear.lay(set.mode.shape(), self.sr);
        }
    }

    fn time(&mut self, times: &Times) {
        let one = self.both > 0.0;
        for k in 0..16 {
            let by = if k < 8 || one { 1.0 } else { times.beyond };
            let long = self.long.at[k] / self.sr;
            let decays = times.decays.map(|t| t * by);
            self.loss.aim(k, long, decays, times.held);
        }
        let turn = if one { FRAC_PI_4 } else { angle(times.door) };
        let (sin, cos) = turn.sin_cos();
        (self.mix_to[0], self.mix_to[1]) = (cos, sin);
        if times.held == 0.0 {
            // As loud for something that goes on, however long it lasts.
            let kept = self.loss.kept(if one { 0..16 } else { 0..8 });
            let loud = if one { 0.33 } else { 0.4 };
            let level = loud * (1.0 - kept).max(1e-4).sqrt();
            let second = if one { 1.0 } else { sin };
            (self.mix_to[2], self.mix_to[3]) = (level, level * second);
        }
    }

    fn jump(&mut self) {
        self.loss.arrive();
        self.mix = self.mix_to;
    }

    fn is_laid(&self) -> bool {
        self.long.at == self.long.to
    }

    fn wander(&mut self, n: f32, depth: f32) {
        self.long.wander(n);
        self.loss.wander(n);
        self.turns.wander(n, self.sr, 0.0, depth * FAR, PACE);
        for k in 0..4 {
            self.mix_by[k] = (self.mix_to[k] - self.mix[k]) / n;
        }
    }

    fn wait(&mut self, n: usize) {
        for _ in 0..n {
            self.turns.step();
        }
    }

    fn arrive(&mut self, _depth: f32) {
        self.long.arrive();
        self.loss.arrive();
        self.turns.arrive();
        self.mix = self.mix_to;
    }

    fn longest(&self) -> usize {
        self.smear.longest() + self.lines.len()
    }

    fn empty(&mut self, empty: &mut dyn FnMut(&mut [f32])) {
        self.smear.empty(empty);
        empty(&mut self.lines.buf);
        self.loss.forget();
    }

    #[inline]
    fn step(&mut self, input: [f32; 2]) -> [f32; 2] {
        let w = self.write;
        self.write = w.wrapping_add(1);
        let x = self.smear.step(w, input);

        self.long.step();
        self.turns.step();
        for (mix, by) in self.mix.iter_mut().zip(&self.mix_by) {
            *mix += by;
        }
        let out: [f32; 16] = std::array::from_fn(|k| self.lines.between(k, w, self.long.at[k]));
        let kept = self.loss.step(&out);
        let mut halves: [Eight; 2] = [[0.0; 8]; 2];
        for (h, half) in halves.iter_mut().enumerate() {
            for k in 0..4 {
                let (a, b) = (kept[8 * h + k], kept[8 * h + k + 4]);
                let (cos, sin) = (self.turns.cos[4 * h + k], self.turns.sin[4 * h + k]);
                half[k] = cos * a - sin * b;
                half[k + 4] = sin * a + cos * b;
            }
            *half = hadamard(*half);
        }
        let [cos, sin, near, far] = self.mix;
        for k in 0..8 {
            let (a, b) = (halves[0][k], halves[1][k]);
            let to = super::fd(cos * a - sin * b + x[k]);
            self.lines.put(k, w, to);
            let to = super::fd(sin * a + cos * b + x[k ^ 3] * self.both);
            self.lines.put(k + 8, w, to);
        }
        let side = |s: usize| {
            let of = |h: usize| out[h + s] - out[h + s + 2] + out[h + s + 4] - out[h + s + 6];
            of(0) * near + of(8) * far
        };
        [side(0), side(1)]
    }
}
