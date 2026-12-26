//! **A filter of two poles, on one side**: the keyboards are one sound until
//! something turns it.
//!
//! It holds what it holds in double precision. The lowest of them take off what is
//! under thirty hertz at a hundred thousand samples a second and more, and what
//! single precision rounds away there comes back as a rumble.

use crate::effects::common::{biquad_coeffs, FilterMode};

#[derive(Clone, Copy, Debug, Default)]
pub struct Two {
    c: [f64; 5],
    s: [f64; 2],
}

impl Two {
    pub(crate) fn new(mode: FilterMode, rate: f32, hz: f32, q: f32, db: f32) -> Self {
        let mut two = Two::default();
        two.set(mode, rate, hz, q, db);
        two
    }

    /// Another filter, with what it holds.
    pub(crate) fn set(&mut self, mode: FilterMode, rate: f32, hz: f32, q: f32, db: f32) {
        self.c = biquad_coeffs(mode, rate, hz.min(0.45 * rate), q, db).map(f64::from);
    }

    /// How loud it lets `hz` through, in dB.
    pub fn level(&self, hz: f32, rate: f32) -> f32 {
        let w = std::f64::consts::TAU * f64::from(hz / rate);
        let [b0, b1, b2, a1, a2] = self.c;
        let size = |c: [f64; 3]| {
            let re = c[0] + c[1] * w.cos() + c[2] * (2.0 * w).cos();
            let im = c[1] * w.sin() + c[2] * (2.0 * w).sin();
            re.hypot(im)
        };
        (20.0 * (size([b0, b1, b2]) / size([1.0, a1, a2])).log10()) as f32
    }

    pub fn clear(&mut self) {
        self.s = [0.0; 2];
    }

    /// Numbers too small to be quick, to nothing.
    pub fn settle(&mut self) {
        for s in &mut self.s {
            if s.abs() < 1e-18 {
                *s = 0.0;
            }
        }
    }

    #[inline(always)]
    pub fn one(&mut self, x: f64) -> f64 {
        let [b0, b1, b2, a1, a2] = self.c;
        let y = b0 * x + self.s[0];
        self.s[0] = b1 * x - a1 * y + self.s[1];
        self.s[1] = b2 * x - a2 * y;
        y
    }

    pub fn run(&mut self, x: &mut [f32]) {
        for x in x {
            *x = self.one(f64::from(*x)) as f32;
        }
    }
}
