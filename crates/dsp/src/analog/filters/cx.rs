//! **Complex numbers**, as few as a filter's response needs: each model's
//! small-signal analysis is written with these at `s = jω`.

use std::ops::{Add, Div, Mul, Neg, Sub};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cx {
    pub re: f64,
    pub im: f64,
}

impl Cx {
    pub const ONE: Cx = Cx { re: 1.0, im: 0.0 };
    pub const ZERO: Cx = Cx { re: 0.0, im: 0.0 };

    pub fn new(re: f64, im: f64) -> Self {
        Self { re, im }
    }

    /// `jω`.
    pub fn j(w: f64) -> Self {
        Self { re: 0.0, im: w }
    }

    pub fn re(re: f64) -> Self {
        Self { re, im: 0.0 }
    }

    pub fn norm(self) -> f64 {
        self.re * self.re + self.im * self.im
    }

    /// `1 / (1 + self / w)`: a one-pole low pass at `w`.
    pub fn low(self, w: f64) -> Cx {
        Cx::ONE / (Cx::ONE + self * (1.0 / w))
    }

    /// `(self / w) / (1 + self / w)`: a one-pole high pass at `w`.
    pub fn high(self, w: f64) -> Cx {
        Cx::ONE - self.low(w)
    }

    pub fn db(self) -> f32 {
        (10.0 * self.norm().max(1e-24).log10()) as f32
    }
}

impl Add for Cx {
    type Output = Cx;
    fn add(self, o: Cx) -> Cx {
        Cx::new(self.re + o.re, self.im + o.im)
    }
}

impl Sub for Cx {
    type Output = Cx;
    fn sub(self, o: Cx) -> Cx {
        Cx::new(self.re - o.re, self.im - o.im)
    }
}

impl Mul for Cx {
    type Output = Cx;
    fn mul(self, o: Cx) -> Cx {
        Cx::new(
            self.re * o.re - self.im * o.im,
            self.re * o.im + self.im * o.re,
        )
    }
}

impl Mul<f64> for Cx {
    type Output = Cx;
    fn mul(self, o: f64) -> Cx {
        Cx::new(self.re * o, self.im * o)
    }
}

impl Div for Cx {
    type Output = Cx;
    fn div(self, o: Cx) -> Cx {
        let n = o.norm().max(1e-300);
        Cx::new(
            (self.re * o.re + self.im * o.im) / n,
            (self.im * o.re - self.re * o.im) / n,
        )
    }
}

impl Neg for Cx {
    type Output = Cx;
    fn neg(self) -> Cx {
        Cx::new(-self.re, -self.im)
    }
}
