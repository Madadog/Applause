//! **The complex oscillator's timbre folder**, kept from folding back.
//!
//! The folder is a sine of its input (`fold`), so a sine through it at a
//! high setting has partials far past the one it was given: at three times
//! over, a 10 kHz sine reaches 70 kHz before they fall 30 dB. Two things
//! keep that from coming back down:
//!
//! - Its antiderivative is taken (Parker, Zavalishin and Le Bihan 2016;
//!   Esqueda, Bilbao and Välimäki 2016): what comes out is the mean of the
//!   fold over the sample just gone, as if heard through a low pass one
//!   sample long. A hard sync makes the input jump; through that low pass the
//!   jump is a ramp a sample long from the old fold to the new, worked out
//!   exactly, and the ramp's corners (in its slope, its curve and the curve's
//!   slope, at each end) are band limited as any other corner is.
//! - At Good it runs at twice the oscillator's rate, with Best's corners, and
//!   comes back down through a short half-band low pass (`Halve`). Good
//!   runs at 96 kHz, which is not enough for what a sync at 10 kHz makes of
//!   it: that folded back 38 dB down at the top octave, and does 76 dB down
//!   this way. Best runs at 192 kHz already, and at Eco the whole
//!   oscillator runs as at Good.
//!
//! It comes out a quarter of a sample (at the oscillator's rate) later than
//! the oscillator's other outputs at Good, and in step with them otherwise.

use super::down::Halve;
use super::edges::{Edges, Kernel};
use super::sin_turn;
use crate::parts::whole::fract;

/// Where the folder's input jumped in a sample: samples ago (0 to 1), and
/// from what to what, each as its value, slope and curve (per sample).
pub type Jump = (f32, [f32; 3], [f32; 3]);

/// The folder and what it remembers.
#[derive(Clone, Debug)]
pub struct Folder {
    memory: Memory,
    /// At twice the rate: its corners, and the way back down.
    high: Edges,
    halve: Halve,
}

impl Default for Folder {
    fn default() -> Self {
        Self {
            memory: Memory::default(),
            high: Edges::default(),
            // From 192 kHz: passes 20, stops from 76 (what would fold back
            // below 28, which the voice's own decimator takes from there).
            halve: Halve::new(19, 7.0),
        }
    }
}

/// What the folder remembers, at whatever rate it runs.
#[derive(Clone, Copy, Debug)]
struct Memory {
    /// The last input and its antiderivative.
    x: f32,
    area: f32,
    /// The corners at the end of the last jump's ramp, for the next sample:
    /// samples ago, and how much the slope, the curve and the curve's slope
    /// change there.
    after: (f32, [f32; 3]),
}

impl Default for Memory {
    fn default() -> Self {
        Self {
            x: 0.0,
            area: fold_area(0.0),
            after: (0.0, [0.0; 3]),
        }
    }
}

impl Folder {
    /// One sample at the oscillator's rate: the fold of `x` to be finished by
    /// `edges` (its corners are added to them).
    #[inline]
    pub fn once(&mut self, edges: &mut Edges, k: &Kernel, x: f32, jump: Option<Jump>) -> f32 {
        self.memory.step(edges, k, x, jump)
    }

    /// One sample at the oscillator's rate made of two at twice it: `mid`
    /// half a sample ago, `end` now, each with the jump in its half. Its
    /// corners are band limited by `high` (Best's), and what it gives back
    /// is finished.
    #[inline]
    pub fn twice(
        &mut self,
        high: &Kernel,
        (mid, mid_jump): (f32, Option<Jump>),
        (end, end_jump): (f32, Option<Jump>),
    ) -> f32 {
        let e = &mut self.high;
        let a = self.memory.step(e, high, mid, mid_jump);
        let a = e.push(a);
        let b = self.memory.step(e, high, end, end_jump);
        let b = e.push(b);
        self.halve.run(a, b)
    }

    /// Silence, at once.
    pub fn clear(&mut self) {
        self.memory = Memory::default();
        self.high.clear();
        self.halve.clear();
    }
}

impl Memory {
    #[inline]
    fn step(&mut self, e: &mut Edges, k: &Kernel, x: f32, jump: Option<Jump>) -> f32 {
        // The end of the last sample's ramp, a sample after it began.
        let (ago, change) = std::mem::take(&mut self.after);
        if change[0] != 0.0 {
            e.bend(k, ago, -change[0]);
            e.curve(k, ago, -change[1]);
            e.third(k, ago, -change[2]);
        }
        let x0 = std::mem::replace(&mut self.x, x);
        let a = fold_area(x);
        let a0 = std::mem::replace(&mut self.area, a);
        let Some((ago, from, to)) = jump else {
            return mean(x0, a0, x, a);
        };
        // The jumps in the fold's value, slope and curve are jumps in the
        // ramp's slope, curve and the curve's slope, at both of its ends.
        let (b, n) = (folded(from), folded(to));
        let change = [n[0] - b[0], n[1] - b[1], n[2] - b[2]];
        e.bend(k, ago, change[0]);
        e.curve(k, ago, change[1]);
        e.third(k, ago, change[2]);
        self.after = (ago, change);
        (1.0 - ago) * mean(x0, a0, from[0], fold_area(from[0]))
            + ago * mean(to[0], fold_area(to[0]), x, a)
    }
}

/// The mean of the fold along a straight line from `x0` to `x`, given the
/// antiderivative at both.
#[inline]
fn mean(x0: f32, a0: f32, x: f32, a: f32) -> f32 {
    let dx = x - x0;
    if dx.abs() > 1e-3 {
        (a - a0) / dx
    } else {
        fold(0.5 * (x + x0))
    }
}

/// The fold of an input given as its value, slope and curve: the same of
/// what comes out.
#[inline]
fn folded(x: [f32; 3]) -> [f32; 3] {
    let (sin, cos) = (fold(x[0]), fold(x[0] + 1.0));
    let h = std::f32::consts::FRAC_PI_2;
    [
        sin,
        h * cos * x[1],
        -h * h * sin * x[1] * x[1] + h * cos * x[2],
    ]
}

/// The folder: a sine of its input, which folds back what goes past ±1.
#[inline]
pub fn fold(x: f32) -> f32 {
    let t = x * 0.25;
    sin_turn(fract(t))
}

/// Its antiderivative.
#[inline]
pub fn fold_area(x: f32) -> f32 {
    // −cos, as a sine a quarter turn on.
    let t = x * 0.25 + 0.25;
    -sin_turn(fract(t)) * (2.0 / std::f32::consts::PI)
}
