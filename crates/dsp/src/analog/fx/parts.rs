//! **What the effects are built from**: their memory, filters, wobbles, hiss,
//! the curves that bend and the way to bend them without folding anything back
//! down.
//!
//! # Memory
//!
//! An [`Effect`](super::Effect) makes one block of samples in `prepare`, as
//! big as the hungriest model at the hungriest quality needs, and every model
//! takes its delay lines out of it ([`Take`]) when it is chosen. Only one model
//! sounds at a time, so the block is the most any of them needs, not the sum.
//!
//! # Bending without folding
//!
//! [`Over`](super::over::Over) takes a stretch of the sound to two, four or eight
//! times the rate through half-band filters designed for this (equiripple, by the
//! Parks and McClellan exchange): the first is level to 19 kHz of 48 and 90 dB down
//! from 29 kHz, the others are 90 dB down and more. Its delay is a whole number of
//! samples ([`Over::late`](super::over::Over::late)), so whatever is mixed with
//! what went round it lines up. [`Adaa`] averages a curve over each step between two samples
//! rather than reading it at each (Parker, Zavalishin and Le Bivic, DAFx 2016),
//! which takes as much again off what would fold.

use std::f32::consts::{PI, TAU};

use super::over::{FINE, RUN};
use super::sums::{exp, ln};
use crate::parts::whole::fract;

// ---------------------------------------------------------------- memory --

/// Hands out the parts of the one block of memory, in order. Counting with a
/// fresh one is how `prepare` learns how big the block must be.
#[derive(Debug, Default)]
pub(super) struct Take {
    pub(super) used: usize,
}

impl Take {
    /// A ring of at least `n` samples.
    pub(super) fn line(&mut self, n: usize) -> Line {
        let len = n.max(4).next_power_of_two();
        let at = self.used;
        self.used += len;
        Line {
            at,
            mask: len - 1,
            w: 0,
        }
    }

    /// `n` samples in a row, for a part that keeps its own places.
    pub(super) fn span(&mut self, n: usize) -> usize {
        let at = self.used;
        self.used += n;
        at
    }
}

/// A ring of samples in the block: the newest is 0 back.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Line {
    at: usize,
    mask: usize,
    w: usize,
}

impl Line {
    #[inline(always)]
    pub(super) fn push(&mut self, mem: &mut [f32], x: f32) {
        self.w = (self.w + 1) & self.mask;
        mem[self.at + self.w] = x;
    }

    /// Every sample of it set to `v`.
    pub(super) fn fill(&self, mem: &mut [f32], v: f32) {
        mem[self.at..=self.at + self.mask].fill(v);
    }

    /// The most a read may be behind, with room for a cubic around it.
    pub(super) fn most(&self) -> f32 {
        (self.mask - 3) as f32
    }

    /// `back` samples ago.
    #[inline(always)]
    pub(super) fn tap(&self, mem: &[f32], back: usize) -> f32 {
        mem[self.at + (self.w.wrapping_sub(back) & self.mask)]
    }

    /// Between two samples, in a straight line. `back` is at least 0.
    #[inline(always)]
    pub(super) fn lin(&self, mem: &[f32], back: f32) -> f32 {
        let i = back as usize;
        let f = back - i as f32;
        let a = self.tap(mem, i);
        a + f * (self.tap(mem, i + 1) - a)
    }

    /// As it will be once `more` samples have been pushed. What it is asked for
    /// must be older than those: `back` is at least `more`.
    #[inline]
    pub(super) fn ahead(&self, more: usize) -> Line {
        Line {
            w: self.w + more,
            ..*self
        }
    }

    /// `to.len()` samples next to one another, the first of them `back` ago and
    /// the last no newer than the newest.
    #[inline]
    pub(super) fn stretch(&self, mem: &[f32], back: usize, to: &mut [f32]) {
        debug_assert!(back + 1 >= to.len());
        let ring = &mem[self.at..=self.at + self.mask];
        let from = self.w.wrapping_sub(back) & self.mask;
        let first = to.len().min(ring.len() - from);
        let (a, b) = to.split_at_mut(first);
        a.copy_from_slice(&ring[from..from + first]);
        b.copy_from_slice(&ring[..b.len()]);
    }

    /// What [`lin`](Self::lin) at `back` gives before each of the next `to.len()`
    /// samples is pushed, all of which `back` is longer than.
    #[inline(always)]
    pub(super) fn steady(&self, mem: &[f32], back: f32, to: &mut [f32]) {
        let i = back as usize;
        let f = back - i as f32;
        let n = to.len();
        let mut line = [0.0; RUN + 1];
        self.stretch(mem, i + 1, &mut line[..=n]);
        for (to, w) in to.iter_mut().zip(line.windows(2)) {
            *to = w[1] + f * (w[0] - w[1]);
        }
    }

    /// [`lin`](Self::lin) for each of the last `n` samples pushed, `back` being
    /// from that sample. Whatever is past `n` in what comes back means nothing.
    #[inline(always)]
    pub(super) fn lins(&self, mem: &[f32], back: &[f32; RUN], n: usize) -> [f32; RUN] {
        let ring = &mem[self.at..=self.at + self.mask];
        let (mut a, mut b, mut f) = ([0.0f32; RUN], [0.0f32; RUN], [0.0f32; RUN]);
        for k in 0..n {
            let i = back[k] as usize;
            f[k] = back[k] - i as f32;
            let at = self.w.wrapping_sub(i + n - 1 - k);
            (a[k], b[k]) = (ring[at & self.mask], ring[at.wrapping_sub(1) & self.mask]);
        }
        std::array::from_fn(|k| a[k] + f[k] * (b[k] - a[k]))
    }

    /// [`cubic`](Self::cubic), likewise.
    #[inline(always)]
    pub(super) fn cubics(&self, mem: &[f32], back: &[f32; RUN], n: usize) -> [f32; RUN] {
        let ring = &mem[self.at..=self.at + self.mask];
        let mut near = [[0.0f32; RUN]; 4];
        let mut f = [0.0f32; RUN];
        for k in 0..n {
            let i = back[k] as usize;
            f[k] = back[k] - i as f32;
            let at = self.w.wrapping_sub(i + n - 1 - k).wrapping_add(1);
            for (j, near) in near.iter_mut().enumerate() {
                near[k] = ring[at.wrapping_sub(j) & self.mask];
            }
        }
        let [a, b, c, d] = near;
        let mut out = [0.0f32; RUN];
        for k in 0..RUN {
            out[k] = through_four([a[k], b[k], c[k], d[k]], f[k]);
        }
        out
    }

    /// Every one of `x`, the last of them the newest.
    #[inline]
    pub(super) fn push_all(&mut self, mem: &mut [f32], x: &[f32]) {
        let ring = &mut mem[self.at..=self.at + self.mask];
        let from = (self.w + 1) & self.mask;
        let first = x.len().min(ring.len() - from);
        let (a, b) = x.split_at(first);
        ring[from..from + first].copy_from_slice(a);
        ring[..b.len()].copy_from_slice(b);
        self.w = (self.w + x.len()) & self.mask;
    }

    /// [`lin`](Self::lin) as it will be once `more` samples have been pushed,
    /// none of which it reads: `back` is at least `more`.
    #[inline]
    pub(super) fn lin_ahead(&self, mem: &[f32], more: usize, back: f32) -> f32 {
        debug_assert!(back >= more as f32);
        let then = Line {
            w: self.w + more,
            ..*self
        };
        then.lin(mem, back)
    }

    /// Between two samples, by the cubic through the four nearest
    /// (Catmull-Rom): what a delay that moves needs to keep its top. `back` is
    /// at least 1.
    #[inline(always)]
    pub(super) fn cubic(&self, mem: &[f32], back: f32) -> f32 {
        let i = back as usize;
        let near = [
            self.tap(mem, i - 1),
            self.tap(mem, i),
            self.tap(mem, i + 1),
            self.tap(mem, i + 2),
        ];
        through_four(near, back - i as f32)
    }
}

/// The cubic (Catmull-Rom) through four samples, `f` of the way from the second
/// to the third.
#[inline(always)]
pub(super) fn through_four([a, b, c, d]: [f32; 4], f: f32) -> f32 {
    let c1 = 0.5 * (c - a);
    let c2 = a - 2.5 * b + 2.0 * c - 0.5 * d;
    let c3 = 0.5 * (d - a) + 1.5 * (b - c);
    ((c3 * f + c2) * f + c1) * f + b
}

// --------------------------------------------------------------- chance --

/// White noise from a 32-bit xorshift: cheap, and the same every time for one
/// seed.
#[derive(Clone, Copy, Debug)]
pub(super) struct Noise(pub(super) u32);

impl Noise {
    pub(super) fn new(seed: u32) -> Self {
        // Never zero, and two seeds near each other far apart.
        Noise(seed.wrapping_mul(0x9E37_79B9) | 1)
    }

    /// Evenly from −1 to 1.
    #[inline(always)]
    pub(super) fn next(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        (x as i32) as f32 * (1.0 / 2_147_483_648.0)
    }

    /// Nearer the middle, as the hiss of a circuit is: the sum of two, with
    /// the spread of one even draw.
    #[inline(always)]
    pub(super) fn hiss(&mut self) -> f32 {
        (self.next() + self.next()) * 0.707
    }
}

/// Wanders slowly and smoothly: noise through two poles at `hz`, for drift,
/// wow and flutter that do not repeat. About ±1.
#[derive(Clone, Copy, Debug)]
pub(super) struct Drift {
    noise: Noise,
    a: f32,
    b: f32,
    by: f32,
    gain: f32,
}

impl Drift {
    pub(super) fn new(seed: u32, hz: f32, rate: f32) -> Self {
        let by = 1.0 - (-TAU * hz / rate).exp();
        Drift {
            noise: Noise::new(seed),
            a: 0.0,
            b: 0.0,
            by,
            // Two poles of white noise have a spread of sqrt(by / 4) or so.
            gain: 1.7 / (by * 0.25).sqrt().max(1e-9),
        }
    }

    #[inline(always)]
    pub(super) fn next(&mut self) -> f32 {
        self.a += self.by * (self.noise.next() - self.a);
        self.b += self.by * (self.a - self.b);
        (self.b * self.gain).clamp(-2.0, 2.0)
    }
}

// ------------------------------------------------------------ wobbles --

/// A phase from 0 to 1 going round at a rate.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Phase(pub(super) f32);

impl Phase {
    #[inline(always)]
    pub(super) fn step(&mut self, hz: f32, rate: f32) -> f32 {
        let p = self.0;
        self.0 += hz / rate;
        self.0 = fract(self.0);
        p
    }
}

/// From −1 to 1 and back in a turn: 0 at phase 0, rising.
#[inline(always)]
pub(super) fn triangle(p: f32) -> f32 {
    let q = fract(p + 0.75);
    4.0 * (q - 0.5).abs() - 1.0
}

/// A sine of a phase from 0 to 1, from a parabola twice over: within 0.1%,
/// cheaper than `sin`, and smooth.
#[inline(always)]
pub(super) fn sine(p: f32) -> f32 {
    let x = fract(p);
    let x = if x > 0.5 { x - 1.0 } else { x } * 2.0; // −1..1 is −π..π
    let y = 4.0 * x * (1.0 - x.abs());
    0.225 * (y * y.abs() - y) + y
}

// -------------------------------------------------------------- filters --

/// Under this a state is made nothing: 300 dB down, far under hearing, and
/// far above the numbers too small for the processor's usual form
/// (*denormals*, under 1.2e-38), which it works out a hundred times more
/// slowly. Everything that rings dies away towards them.
pub(super) const QUIET: f32 = 1e-15;

/// `x`, or nothing if it is under [`QUIET`].
#[inline(always)]
pub(super) fn flush(x: f32) -> f32 {
    if x.abs() < QUIET {
        0.0
    } else {
        x
    }
}

/// [`flush`] for what is worked out in `f64`, whose own smallest numbers are
/// as far below as it reaches.
#[inline]
pub(super) fn flush64(x: f64) -> f64 {
    if x.abs() < 1e-30 {
        0.0
    } else {
        x
    }
}

/// One pole's share a sample, for a corner at `hz`.
#[inline]
pub(super) fn share(hz: f32, rate: f32) -> f32 {
    1.0 - (-TAU * hz.max(0.0) / rate).exp()
}

/// One pole, lows through.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Low {
    pub(super) y: f32,
}

impl Low {
    #[inline(always)]
    pub(super) fn run(&mut self, x: f32, by: f32) -> f32 {
        self.y = flush(self.y + by * (x - self.y));
        self.y
    }
}

/// What a capacitor in series lets through: highs, and no DC.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct High {
    pub(super) low: f32,
}

impl High {
    #[inline(always)]
    pub(super) fn run(&mut self, x: f32, by: f32) -> f32 {
        self.low = flush(self.low + by * (x - self.low));
        x - self.low
    }
}

/// The trapezoidal state-variable filter (Zavalishin, *The Art of VA Filter
/// Design*): two poles that can be moved every sample. [`Svf::set`] works out
/// its coefficients; `run` gives low, band and high at once.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Svf {
    s1: f32,
    s2: f32,
    g: f32,
    k: f32,
    a1: f32,
}

impl Svf {
    pub(super) fn set(&mut self, hz: f32, q: f32, rate: f32) {
        let g = (PI * hz.clamp(1.0, 0.49 * rate) / rate).tan();
        let k = 1.0 / q.max(0.05);
        self.g = g;
        self.k = k;
        self.a1 = 1.0 / (1.0 + g * (g + k));
    }

    /// Low, band and high.
    #[inline(always)]
    pub(super) fn run(&mut self, x: f32) -> (f32, f32, f32) {
        // `2·v1 − s1` and `2·v2 − s2`, multiplied out: so the next sample waits for
        // five of these sums and not for nine.
        let into = self.a1 * self.g * (x - self.s2);
        let v1 = self.a1 * self.s1 + into;
        let v2 = self.s2 + self.g * v1;
        self.s1 = flush((2.0 * self.a1 - 1.0) * self.s1 + (into + into));
        self.s2 = flush(self.s2 + 2.0 * self.g * v1);
        (v2, v1, x - self.k * v1 - v2)
    }

    #[inline(always)]
    pub(super) fn low(&mut self, x: f32) -> f32 {
        self.run(x).0
    }

    /// Lows lifted or cut by `gain` (linear) below the corner, highs as they
    /// are.
    #[inline(always)]
    pub(super) fn shelf_low(&mut self, x: f32, gain: f32) -> f32 {
        let (l, _, _) = self.run(x);
        x + (gain - 1.0) * l
    }

    /// Highs lifted or cut by `gain` (linear) above the corner.
    #[inline(always)]
    pub(super) fn shelf_high(&mut self, x: f32, gain: f32) -> f32 {
        let (_, _, h) = self.run(x);
        x + (gain - 1.0) * h
    }

    /// A bell at the corner, `gain` linear at its top.
    #[inline(always)]
    pub(super) fn bell(&mut self, x: f32, gain: f32) -> f32 {
        let (_, b, _) = self.run(x);
        x + (gain - 1.0) * self.k * b
    }
}

/// Q of pair `k` of the poles of a Butterworth filter of even `order`.
pub(super) fn butterworth_q(order: usize, k: usize) -> f32 {
    let theta = PI * (2 * k + 1) as f32 / (2 * order) as f32;
    1.0 / (2.0 * theta.sin())
}

// ---------------------------------------------------------------- curves --

/// A curve that bends, and the area under it from 0, for [`Adaa`] (which
/// starts at 0 with nothing under it).
pub(super) trait Curve {
    fn f(x: f64) -> f64;
    /// The antiderivative of `f`.
    fn area(x: f64) -> f64;
}

/// `x / sqrt(1 + x²)`: soft, symmetric, gives at ±1.
pub(super) struct Root;
impl Curve for Root {
    #[inline(always)]
    fn f(x: f64) -> f64 {
        x / (1.0 + x * x).sqrt()
    }
    #[inline(always)]
    fn area(x: f64) -> f64 {
        (1.0 + x * x).sqrt() - 1.0
    }
}

/// `x / (1 + |x|)`: a knee that comes slowly, as a transistor pair's does.
pub(super) struct Knee;
impl Curve for Knee {
    #[inline(always)]
    fn f(x: f64) -> f64 {
        x / (1.0 + x.abs())
    }
    #[inline(always)]
    fn area(x: f64) -> f64 {
        let a = x.abs();
        a - ln(1.0 + a)
    }
}

/// `tanh`: what a pair of transistors or a tape does to a loud signal.
pub(super) struct Tanh;
impl Curve for Tanh {
    #[inline(always)]
    fn f(x: f64) -> f64 {
        let e = exp(-2.0 * x.abs().min(300.0));
        let y = ((1.0 - e) / (1.0 + e)).copysign(x);
        // Near nothing the two would cancel.
        if x.abs() < 1e-3 {
            x - x * x * x / 3.0
        } else {
            y
        }
    }
    #[inline(always)]
    fn area(x: f64) -> f64 {
        // ln cosh, without overflowing for what is loud.
        let a = x.abs();
        a + ln(1.0 + exp(-2.0 * a.min(300.0))) - std::f64::consts::LN_2
    }
}

/// A curve averaged over each step from one sample to the next, which is
/// what it would have given had it been read everywhere between them and the
/// average kept: half a sample late, and far less folded.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Adaa {
    x: f64,
    area: f64,
}

impl Adaa {
    /// `x` in place, no more than [`FINE`] of it: eight at a time, since what
    /// each of them needs of the one before is only where it was.
    #[inline(always)]
    pub(super) fn run_all<C: Curve>(&mut self, x: &mut [f32]) {
        const PAD: usize = 8;
        let n = x.len();
        let (mut at, mut under) = ([0.0f64; 1 + FINE + PAD], [0.0f64; 1 + FINE + PAD]);
        (at[0], under[0]) = (self.x, self.area);
        for (at, x) in at[1..].iter_mut().zip(x.iter()) {
            *at = f64::from(*x);
        }
        for i in (1..=n).step_by(8) {
            let at: &[f64; 8] = at[i..i + 8].try_into().unwrap();
            let under: &mut [f64; 8] = (&mut under[i..i + 8]).try_into().unwrap();
            for k in 0..8 {
                under[k] = C::area(at[k]);
            }
        }
        for (i, x) in x.chunks_mut(8).enumerate() {
            let i = 8 * i;
            let at: &[f64; 9] = at[i..i + 9].try_into().unwrap();
            let under: &[f64; 9] = under[i..i + 9].try_into().unwrap();
            let mut y = [0.0f32; 8];
            for k in 0..8 {
                let dx = at[k + 1] - at[k];
                let mean = (under[k + 1] - under[k]) / dx;
                let here = C::f(0.5 * (at[k + 1] + at[k]));
                y[k] = (if dx.abs() > 1e-5 { mean } else { here }) as f32;
            }
            x.copy_from_slice(&y[..x.len()]);
        }
        (self.x, self.area) = (at[n], under[n]);
    }
}

/// Straight up to 1, then bending over towards 2 and never past it: a
/// circuit's rail, which touches nothing that fits.
#[inline(always)]
pub(super) fn rail(x: f32) -> f32 {
    let a = x.abs();
    if a <= 1.0 {
        x
    } else {
        (2.0 - 1.0 / a).copysign(x)
    }
}

/// Gives way smoothly and only in odd harmonics up to the third while it is
/// under 1.5, then holds at ±1: for a loop that must not run away and must
/// fold nothing back below a third of the rate.
#[inline(always)]
pub(super) fn cubic_soft(x: f32) -> f32 {
    let x = x.clamp(-1.5, 1.5);
    // Not `x − c·x³`: for what is small, its cube is a denormal.
    x * (1.0 - (4.0 / 27.0) * x * x)
}

// ------------------------------------------------------- oversampling --

/// One side of each half-band filter, from the middle outwards (the middle is
/// a half, every second tap is nothing). Designed for this by the exchange
/// method: the first is level within 0.0005 dB to 19 kHz of 96 and 90 dB down
/// from 29; the second is level to 19 kHz of 192 and 90 dB down from 77.
pub(super) const SHARP: [f32; 13] = [
    3.165_074_7e-1,
    -1.008_035_5e-1,
    5.517_460_9e-2,
    -3.427_434e-2,
    2.204_834_1e-2,
    -1.413_894_6e-2,
    8.840_349e-3,
    -5.298_218_6e-3,
    2.992_706e-3,
    -1.560_44e-3,
    7.282_021_6e-4,
    -2.875_736_3e-4,
    8.659_504e-5,
];
pub(super) const LOOSE: [f32; 4] = [3.030_872e-1, -6.750_892e-2, 1.684_300_5e-2, -2.436_709e-3];

// ------------------------------------------------------------ helpers --

/// From a knob in percent to 0..1.
#[inline]
pub(super) fn pc(v: f32) -> f32 {
    (v * 0.01).clamp(0.0, 2.0)
}

/// What the dry and the wet are each multiplied by at `mix` (0..1), as loud
/// together at any. Worked out once a block.
pub(super) fn mix_gains(mix: f32) -> (f32, f32) {
    let m = mix.clamp(0.0, 1.0);
    ((0.5 * PI * m).cos(), (0.5 * PI * m).sin())
}

/// `dry` mixed with `wet`, in place, by [`mix_gains`].
#[inline(always)]
pub(super) fn blended(dry: &mut [f32], wet: &[f32], (d, w): (f32, f32)) {
    for (dry, wet) in dry.iter_mut().zip(wet) {
        *dry = d * *dry + w * *wet;
    }
}

/// One value on its way to another, a little each sample, so that a knob
/// turned between blocks does not click.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Ease {
    pub(super) now: f32,
}

impl Ease {
    /// `by` is a [`share`]; the first time it lands at once.
    #[inline(always)]
    pub(super) fn to(&mut self, to: f32, by: f32) -> f32 {
        self.now = flush(self.now + by * (to - self.now));
        self.now
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sine_is_within_a_thousandth_of_one() {
        for i in 0..1000 {
            let p = i as f32 / 1000.0;
            assert!((sine(p) - (TAU * p).sin()).abs() < 1.2e-3, "{p}");
        }
    }

    #[test]
    fn the_triangle_starts_at_nothing_and_rises() {
        assert!(triangle(0.0).abs() < 1e-6);
        assert!((triangle(0.25) - 1.0).abs() < 1e-6);
        assert!((triangle(0.75) + 1.0).abs() < 1e-6);
    }

    #[test]
    fn a_line_reads_what_was_put_in() {
        let mut take = Take::default();
        let mut line = take.line(10);
        let mut mem = vec![0.0; take.used];
        for i in 0..20 {
            line.push(&mut mem, i as f32);
        }
        assert_eq!(line.tap(&mem, 0), 19.0);
        assert_eq!(line.tap(&mem, 5), 14.0);
        assert!((line.lin(&mem, 2.5) - 16.5).abs() < 1e-6);
        assert!((line.cubic(&mem, 3.25) - 15.75).abs() < 1e-5);
    }
}
