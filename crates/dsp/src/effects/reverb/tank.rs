//! What every tail of the [`Reverb`](super::Reverb) can be asked, and what the
//! ones with many lines share: their memory, and what each line loses.

use std::f32::consts::TAU;

use super::{Settings, SPLITS};

/// How long everything rings, as the knobs have it now.
#[derive(Clone, Copy, Debug)]
pub(in super::super) struct Times {
    /// Seconds at the bottom, in the middle and at the top.
    pub decays: [f32; 3],
    /// How many times as long the second room rings.
    pub beyond: f32,
    pub door: f32,
    pub rough: f32,
    /// 1 while everything in it is held.
    pub held: f32,
}

/// Something that rings.
pub(in super::super) trait Tank {
    /// Lay it out for `set`; `jump` is for when nothing is sounding in it.
    fn lay(&mut self, set: &Settings, jump: bool);
    /// What is kept each time round.
    fn time(&mut self, times: &Times);
    /// Be at once where it is going.
    fn jump(&mut self);
    /// Whether it is as long as it is to be.
    fn is_laid(&self) -> bool;
    /// Where everything goes in the next `n` samples.
    fn wander(&mut self, n: f32, depth: f32);
    /// `n` samples with nothing in it: only what wanders goes on wandering.
    fn wait(&mut self, n: usize);
    /// The end of a stretch of wandering: exactly where it was going.
    fn arrive(&mut self, depth: f32);
    fn step(&mut self, input: [f32; 2]) -> [f32; 2];
    /// The most samples from something going in to the last of it coming out,
    /// or going round again.
    fn longest(&self) -> usize;
    /// Give all its memory to be emptied, and forget the rest.
    fn empty(&mut self, empty: &mut dyn FnMut(&mut [f32]));
}

/// Memory for `N` lines, one after another, each as long as a power of two.
///
/// Every line is written at a place of its own: were they all at the same one
/// they would push one another out of the processor's nearest memory.
#[derive(Default)]
pub(super) struct Rows<const N: usize> {
    pub buf: Vec<f32>,
    mask: usize,
}

impl<const N: usize> Rows<N> {
    pub fn new(samples: f32) -> Self {
        let n = (samples as usize + 8).next_power_of_two();
        Self {
            buf: vec![0.0; n * N],
            mask: n - 1,
        }
    }

    pub fn len(&self) -> usize {
        self.mask + 1
    }

    #[inline]
    fn place(&self, k: usize, at: usize) -> usize {
        k * (self.mask + 1) + (at.wrapping_add(k * 1_031) & self.mask)
    }

    #[inline]
    pub fn put(&mut self, k: usize, write: usize, x: f32) {
        let place = self.place(k, write);
        self.buf[place] = x;
    }

    #[inline]
    pub fn at(&self, k: usize, write: usize, delay: usize) -> f32 {
        self.buf[self.place(k, write.wrapping_sub(delay))]
    }

    /// Between two samples, unless it is exactly on one.
    #[inline]
    pub fn between(&self, k: usize, write: usize, delay: f32) -> f32 {
        let whole = delay as usize;
        let f = delay - whole as f32;
        let b = self.at(k, write, whole);
        if f == 0.0 {
            return b;
        }
        let a = self.at(k, write, whole - 1);
        let (c, d) = (self.at(k, write, whole + 1), self.at(k, write, whole + 2));
        let c1 = 0.5 * (c - a);
        let c2 = a - 2.5 * b + 2.0 * c - 0.5 * d;
        let c3 = 0.5 * (d - a) + 1.5 * (b - c);
        ((c3 * f + c2) * f + c1) * f + b
    }
}

/// How long `N` lines are, and on their way to be.
pub(super) struct Lengths<const N: usize> {
    pub at: [f32; N],
    pub to: [f32; N],
    by: [f32; N],
}

impl<const N: usize> Lengths<N> {
    pub fn new() -> Self {
        Self {
            at: [8.0; N],
            to: [8.0; N],
            by: [0.0; N],
        }
    }

    pub fn jump(&mut self) {
        (self.at, self.by) = (self.to, [0.0; N]);
    }

    /// Like tape: slowly enough to be a slide and not a click.
    pub fn wander(&mut self, n: f32) {
        for k in 0..N {
            let by = self.to[k] - self.at[k];
            self.by[k] = match by.abs() < 1.0 {
                true => by / n,
                false => {
                    let want = (by * 0.0005).clamp(-0.2, 0.2);
                    self.by[k] + (want - self.by[k]) * 0.1
                }
            };
        }
    }

    #[inline]
    pub fn step(&mut self) {
        for (at, by) in self.at.iter_mut().zip(&self.by) {
            *at += by;
        }
    }

    pub fn arrive(&mut self) {
        for k in 0..N {
            if (self.to[k] - self.at[k]).abs() < 0.01 {
                self.at[k] = self.to[k];
            }
        }
    }
}

/// What each of `N` lines keeps each time round: of its middle, and more or
/// less of its bottom and top.
pub(super) struct Loss<const N: usize> {
    keep: [[f32; N]; 3],
    to: [[f32; N]; 3],
    by: [[f32; N]; 3],
    low: [f32; N],
    high: [f32; N],
    poles: [f32; 2],
}

impl<const N: usize> Loss<N> {
    pub fn new(sr: f32) -> Self {
        Self {
            keep: [[0.0; N]; 3],
            to: [[0.0; N]; 3],
            by: [[0.0; N]; 3],
            low: [0.0; N],
            high: [0.0; N],
            poles: SPLITS.map(|hz| 1.0 - (-TAU * hz / sr).exp()),
        }
    }

    /// Line `k` is so many seconds long and is to die away in `decays`.
    pub fn aim(&mut self, k: usize, long: f32, decays: [f32; 3], held: f32) {
        let [low, middle, high] = decays.map(|seconds| {
            let g = 10f32.powf(-3.0 * long / seconds.max(0.02));
            // A breath under one, so that nothing can ever grow.
            g + (0.999_999 - g) * held
        });
        (self.to[0][k], self.to[1][k], self.to[2][k]) = (middle, low - middle, high - middle);
    }

    /// How much of the power in the middle the lines `k` keep, on average.
    pub fn kept(&self, k: std::ops::Range<usize>) -> f32 {
        let n = k.len() as f32;
        self.to[0][k].iter().map(|g| g * g).sum::<f32>() / n
    }

    pub fn wander(&mut self, n: f32) {
        for b in 0..3 {
            for k in 0..N {
                self.by[b][k] = (self.to[b][k] - self.keep[b][k]) / n;
            }
        }
    }

    pub fn arrive(&mut self) {
        self.keep = self.to;
    }

    pub fn forget(&mut self) {
        (self.low, self.high) = ([0.0; N], [0.0; N]);
    }

    #[inline]
    pub fn step(&mut self, x: &[f32; N]) -> [f32; N] {
        let [low, high] = self.poles;
        for b in 0..3 {
            for k in 0..N {
                self.keep[b][k] += self.by[b][k];
            }
        }
        let mut out = [0.0; N];
        for k in 0..N {
            self.low[k] += (x[k] - self.low[k]) * low;
            self.high[k] += (x[k] - self.high[k]) * high;
            out[k] = x[k] * self.keep[0][k]
                + self.low[k] * self.keep[1][k]
                + (x[k] - self.high[k]) * self.keep[2][k];
        }
        out
    }
}

/// Angles that go to and fro, each at a pace of its own, as what turns by them
/// needs them: a cosine and a sine.
///
/// Between one look and the next both go in a straight line, which is a hair
/// inside the circle: turning by them can lose a millionth and never gain.
pub(super) struct Turns<const N: usize> {
    phase: [f32; N],
    pub cos: [f32; N],
    pub sin: [f32; N],
    cos_by: [f32; N],
    sin_by: [f32; N],
}

impl<const N: usize> Turns<N> {
    pub fn new() -> Self {
        Self {
            phase: std::array::from_fn(|k| (k as f32 * 0.381_966).fract()),
            cos: [1.0; N],
            sin: [0.0; N],
            cos_by: [0.0; N],
            sin_by: [0.0; N],
        }
    }

    /// `rest` is where they are when nothing wanders, `far` how far they go to
    /// either side of it, and `pace` how often a second the slowest does.
    pub fn wander(&mut self, n: f32, sr: f32, rest: f32, far: f32, pace: f32) {
        for k in 0..N {
            let own = pace * (1.0 + (k as f32 * 0.618_034).fract());
            self.phase[k] = (self.phase[k] + own * n / sr).fract();
            let (sin, cos) = (rest + far * (self.phase[k] * TAU).sin()).sin_cos();
            self.cos_by[k] = (cos - self.cos[k]) / n;
            self.sin_by[k] = (sin - self.sin[k]) / n;
        }
    }

    #[inline]
    pub fn step(&mut self) {
        for k in 0..N {
            self.cos[k] += self.cos_by[k];
            self.sin[k] += self.sin_by[k];
        }
    }

    /// Exactly back on the circle.
    pub fn arrive(&mut self) {
        for k in 0..N {
            let r = 1.0 / self.cos[k].hypot(self.sin[k]).max(0.5);
            (self.cos[k], self.sin[k]) = (self.cos[k] * r, self.sin[k] * r);
        }
    }
}
