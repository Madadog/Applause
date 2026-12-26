//! **What has no pitch**, as a spectrum: consonants whose throat is moved,
//! breath that is put in, and a voice that is only the shape of something else.
//!
//! These have no periods to cut them up by, so they are looked at through one
//! window, half as long as a voice's; and no harmonics to read a throat off, so
//! that is the mean over a band as wide as an ear's.
//!
//! Loudness here is *density*: so much power for so much of the spectrum. It is
//! what makes a hum with ten harmonics and a hiss with none as loud as one
//! another when they are given the same shape.

use std::f64::consts::TAU;

use super::frame::{back, Frame};
use super::singer::{Desk, Sum, Throat};
use super::tape::Tape;

pub struct Plain {
    n: usize,
    /// How long the window is.
    long: usize,
    window: Vec<f32>,
    re: Vec<f32>,
    im: Vec<f32>,
    /// The voice's density at each bin.
    density: Vec<f32>,
    sums: Vec<f64>,
}

impl Plain {
    pub fn new(look: usize) -> Self {
        let n = 2 * look;
        let long = look;
        let w = |k: usize| 0.5 - 0.5 * (TAU * k as f64 / long as f64).cos();
        Self {
            n,
            long,
            window: (0..long).map(|k| w(k) as f32).collect(),
            re: vec![0.0; n],
            im: vec![0.0; n],
            density: vec![0.0; n / 2 + 1],
            sums: vec![0.0; n / 2 + 2],
        }
    }

    /// Take apart the sound about sample `t`.
    pub fn take(&mut self, desk: &mut Desk, tapes: [&Tape; 2], t: i64) {
        let (n, half) = (self.n, self.long / 2);
        for (tape, to) in tapes.into_iter().zip([&mut self.re, &mut self.im]) {
            let x = tape.piece(t - half as i64, self.long);
            to[half..n - half].fill(0.0);
            for k in 0..half {
                to[k] = x[half + k] * self.window[half + k];
                to[n - half + k] = x[k] * self.window[k];
            }
        }
        desk.ways[1].fft.forward(&mut self.re, &mut self.im);
    }

    /// Its density, smoothed.
    pub fn measure(&mut self, rate: f32) {
        let n = self.n;
        let by = 4.0 / (3.0 * self.long as f64);
        let mut sum = 0.0;
        for k in 0..=n / 2 {
            let c = (n - k) % n;
            let p = self.re[k] * self.re[k]
                + self.im[k] * self.im[k]
                + self.re[c] * self.re[c]
                + self.im[c] * self.im[c];
            self.sums[k] = sum;
            sum += f64::from(p) * by;
        }
        self.sums[n / 2 + 1] = sum;
        let bin = rate / n as f32;
        for k in 0..=n / 2 {
            let wide = ((80.0 / bin) + 0.06 * k as f32) as usize + 1;
            let (a, b) = (k.saturating_sub(wide), (k + wide + 1).min(n / 2 + 1));
            self.density[k] = ((self.sums[b] - self.sums[a]) / (b - a) as f64) as f32;
        }
    }

    /// The same of a voice, from its harmonics, its throat as `throat` says and
    /// its pitch `by` times what it was.
    pub fn measure_voice(&mut self, frame: &Frame, throat: Throat, by: f32, rate: f32) {
        let points = frame.n as f32;
        let level = 4.0 / (frame.f as f32 * points * points);
        let bin = rate / self.n as f32;
        let per = 1.0 / (frame.f as f32 * rate);
        let top = 0.497 / frame.f as f32;
        for (k, d) in self.density.iter_mut().enumerate() {
            let x = throat.place(k as f32 * bin, by) * per;
            *d = match x > top {
                true => 0.0,
                false => level * (2.0 * frame.loud_at(x)).exp(),
            };
        }
    }

    /// Give what was taken, and [measured](Self::measure), another throat.
    pub fn reshape(&mut self, throat: Throat, rate: f32) {
        let n = self.n;
        let bin = rate / n as f32;
        for k in 1..n / 2 {
            let x = throat.place(k as f32 * bin, 1.0) / bin;
            let gain = match x < (n / 2) as f32 {
                true => {
                    let near = self.density[(x + 0.5) as usize];
                    (near / self.density[k].max(1e-20)).clamp(1e-4, 1e4).sqrt()
                }
                false => 0.0,
            };
            for k in [k, n - k] {
                self.re[k] *= gain;
                self.im[k] *= gain;
            }
        }
    }

    /// Give the density itself another throat, for [`wear`](Self::wear).
    pub fn bend(&mut self, throat: Throat, rate: f32) {
        if throat.is_own() {
            return;
        }
        let n = self.n;
        let bin = rate / n as f32;
        for (k, s) in self.sums.iter_mut().enumerate().take(n / 2 + 1) {
            let x = (throat.place(k as f32 * bin, 1.0) / bin + 0.5) as usize;
            *s = self.density.get(x).copied().map_or(0.0, f64::from);
        }
        for (d, s) in self.density.iter_mut().zip(&self.sums) {
            *d = *s as f32;
        }
    }

    /// Give what was taken, which is as dense everywhere, the voice's density,
    /// and at each frequency (Hz) so much of it as `gain` says.
    pub fn wear(&mut self, voice: &Plain, rate: f32, gain: impl Fn(f32) -> f32) {
        let n = self.n;
        let bin = rate / n as f32;
        self.re[0] = 0.0;
        self.im[0] = 0.0;
        for k in 1..=n / 2 {
            let g = voice.density[k].sqrt() * gain(k as f32 * bin);
            self.re[k] *= g;
            self.im[k] *= g;
            if k < n / 2 {
                self.re[n - k] *= g;
                self.im[n - k] *= g;
            }
        }
    }

    /// Put it back, a hop either side of `t`.
    pub fn lay(&mut self, desk: &mut Desk, gain: [f32; 2], t: i64, sum: &mut Sum) {
        let (n, hop) = (self.n, desk.hop);
        back(&mut desk.ways[1].fft, &mut self.re, &mut self.im);
        let half = self.long / 2;
        let by = 1.0 / n as f32;
        for (k, rise) in desk.rise.iter().enumerate() {
            let d = k as i64 - hop as i64;
            let at = d as usize & (n - 1);
            let w = rise * by / self.window[(half as i64 + d) as usize].max(0.02);
            sum.add(
                t + d,
                [self.re[at] * w * gain[0], self.im[at] * w * gain[1]],
            );
        }
    }
}
