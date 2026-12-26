//! **How far a sound is turned for beginning, and for dying away.**
//!
//! Both are read off the *ratio* of two envelopes and never off a level, so a
//! quiet hit is shaped exactly like a loud one:
//!
//! * the sound against an envelope that takes its time to come up. They are
//!   apart while something begins, and together once it has;
//! * an envelope that takes its time to go down against the sound. They are
//!   apart while something dies away.
//!
//! A sound that stands still is at the same place by all of them, and is not
//! turned at all.

use super::super::level::{log2, DB};

/// The left and the right of all of it or of what is low, and of what is high.
pub const LANES: usize = 4;
pub type Four = [f32; LANES];
/// Samples at once.
pub const MANY: usize = 16;

/// How fast the slow one comes back down to a sound that has gone, in ms: soon
/// enough for the next of a row of sixteenths.
const LETS: f32 = 25.0;
/// How fast the steps of a level that goes down are rounded off, in ms.
const ROUNDS: f32 = 8.0;
/// How long the gain takes to follow, in ms: a jump would be a click.
const CLOSES: f32 = 0.4;

/// What is set, but for how much of it there is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Set {
    pub attack_ms: f32,
    pub sustain_ms: f32,
    /// From 0, only what is sudden, to 1, everything that moves.
    pub sensitivity: f32,
    /// What is under this is let be, in dB.
    pub quiet_db: f32,
}

/// The most that both together turn it, in octaves: 24 dB.
const MOST: f32 = 24.0 / DB;

/// [`Set`] as what is done to each sample.
#[derive(Clone, Copy, Default)]
pub struct Law {
    /// How much of the way up goes each sample, and what is left of the way
    /// down.
    rises: f32,
    lets: f32,
    slow: f32,
    rounds: f32,
    closes: f32,
    /// One over how many octaves apart is all of it, for either.
    begins: f32,
    dies: f32,
    floor: f32,
}

impl Law {
    pub fn new(set: &Set, sr: f32) -> Self {
        let left = |ms: f32| (-1.0 / (ms * 0.001 * sr).max(0.2)).exp();
        let whole = 4.0f32.powf(set.sensitivity - 1.0);
        Self {
            rises: 1.0 - left(set.attack_ms),
            lets: left(LETS),
            slow: left(set.sustain_ms),
            rounds: left(ROUNDS),
            closes: 1.0 - left(CLOSES),
            begins: whole,
            dies: whole / 1.5,
            floor: 10f32.powf(set.quiet_db / 20.0),
        }
    }

    /// Towards `to`, by `part` of the way.
    pub fn nearer(&mut self, to: &Law, part: f32) {
        let on = |x: &mut f32, to: f32| *x += (to - *x) * part;
        on(&mut self.rises, to.rises);
        on(&mut self.slow, to.slow);
        on(&mut self.begins, to.begins);
        on(&mut self.dies, to.dies);
        on(&mut self.floor, to.floor);
    }
}

/// All of it from as far apart as that is, and most of it from half as far.
#[inline(always)]
fn part(apart: f32) -> f32 {
    let left = if apart < 1.0 { 1.0 - apart } else { 0.0 };
    1.0 - left * left
}

/// Where the envelopes of four sounds are.
#[derive(Clone, Copy)]
pub struct Envelopes {
    up: Four,
    down: Four,
    round: Four,
    pub gain: Four,
}

impl Envelopes {
    /// Where silence leaves them.
    pub fn silent(law: &Law) -> Self {
        let floor = [law.floor; LANES];
        Self {
            up: floor,
            down: floor,
            round: floor,
            gain: [0.0; LANES],
        }
    }

    /// No more than [`MANY`] samples, at these levels, and `much` is how far
    /// the beginning and the dying away are turned at most, in octaves. The
    /// levels become gains, in octaves too.
    #[inline(always)]
    pub fn run(&mut self, law: &Law, level: &mut [Four], much: &[[Four; 2]]) {
        let most = |a: f32, b: f32| if a > b { a } else { b };
        let mut begins = [[1.0; LANES]; MANY];
        let mut dies = [[1.0; LANES]; MANY];
        let n = level.len();
        let (mut ups, mut downs, mut rounds) = (self.up, self.down, self.round);
        for ((level, begins), dies) in level.iter().zip(&mut begins).zip(&mut dies) {
            for i in 0..LANES {
                let x = most(level[i], law.floor);
                let up = ups[i] + (x - ups[i]) * law.rises;
                let let_go = x + (ups[i] - x) * law.lets;
                ups[i] = if x > ups[i] { up } else { let_go };
                // Neither of these is ever under the sound.
                downs[i] = most(x + (downs[i] - x) * law.slow, x);
                rounds[i] = most(x + (rounds[i] - x) * law.rounds, x);
                begins[i] = most(x / ups[i], 1.0);
                dies[i] = most(downs[i] / rounds[i], 1.0);
            }
        }
        (self.up, self.down, self.round) = (ups, downs, rounds);
        for (x, whole) in [(&mut begins, law.begins), (&mut dies, law.dies)] {
            for x in x.as_flattened_mut() {
                *x = part(log2(*x) * whole);
            }
        }
        let mut gain = self.gain;
        for k in 0..n.min(MANY) {
            for i in 0..LANES {
                let to = much[k][0][i] * begins[k][i] + much[k][1][i] * dies[k][i];
                let to = most(-most(-to, -MOST), -MOST);
                let by = to - gain[i];
                let next = gain[i] + by * law.closes;
                gain[i] = if by.abs() < 1e-6 { to } else { next };
            }
            level[k] = gain;
        }
        self.gain = gain;
    }

    /// Whether they are all where silence leaves them.
    pub fn rest(&self, law: &Law) -> bool {
        let near = law.floor * 1.01;
        let low = |x: &Four| x.iter().all(|x| *x < near);
        low(&self.up) && low(&self.down) && self.gain.iter().all(|x| x.abs() < 1e-4)
    }
}

/// What is done to a sound whose level is `level`, a value every `1 / rate`
/// seconds, in dB: what a picture of one hit is drawn from. `attack` and
/// `sustain` are what the knobs say, in dB.
pub fn picture(set: &Set, attack: f32, sustain: f32, level: &[f32], rate: f32) -> Vec<f32> {
    let law = Law::new(set, rate);
    let much = [[[attack / DB; LANES], [sustain / DB; LANES]]; MANY];
    let mut envelopes = Envelopes::silent(&law);
    let mut out = Vec::with_capacity(level.len());
    for level in level.chunks(MANY) {
        let mut four: Vec<Four> = level.iter().map(|x| [*x; LANES]).collect();
        envelopes.run(&law, &mut four, &much);
        out.extend(four.iter().map(|x| DB * x[0]));
    }
    out
}
