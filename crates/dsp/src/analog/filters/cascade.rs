//! **Four poles in a row with one feedback around them**: the transistor
//! ladder and the chips that followed it.
//!
//! Two kinds of stage, after how the current that charges each capacitor is
//! made:
//!
//! - **Ladder** (Moog). Each stage is a differential pair whose output also
//!   loads it: `ẏᵢ = ω·(f(yᵢ₋₁) − f(yᵢ))`, the bottom pair taking
//!   `f(x − k·y₄)` (Huovilainen, DAFx 2004; Stinchcombe's analysis of the
//!   ladder). Five curves: the bottom pair bends first.
//! - **Transconductor** (OTA chips: Roland's IR3109, the CEM3320, the
//!   SSM2040). Each stage is an amplifier with its own output fed back,
//!   `ẏᵢ = ω·f(yᵢ₋₁ − yᵢ)`, so each one bends on what is left between its
//!   input and its output.
//!
//! Both have a curve where the feedback is summed (`input`) and one in the
//! feedback itself (`feedback`: the CEM3320's resonance VCA). Linearly they
//! are the same filter, `H = L⁴ / (1 + k·L⁴)` with `L = 1/(1 + s/ω)`: it sings
//! at `k = 4`, exactly at `ω`, and its pass band falls as `1/(1 + k)`. The
//! outputs of all five points can be mixed, which is how the Xpander makes its
//! fifteen modes (Zavalishin, *The Art of VA Filter Design*, on pole mixing).
//!
//! # Solving it
//!
//! For the length of a sample every curve is a line through the origin
//! ([`circuit`](crate::parts::circuit)), so each stage's output is a multiple
//! of the one before, and the whole loop collapses to one unknown (Zavalishin's
//! zero-delay feedback). Eco has a line only for one curve, the model's `main`,
//! and lets the others through as they are.

use super::curves::{
    begin, charge, line, lines, only, rest_of, rest_tangent, tangent, turned, Bend,
};
use super::cx::Cx;
use super::num::{Num, Numbers, Turn};
use super::{is_none, BEST, ECO};
use crate::parts::circuit::{Charge, Line, Middle, Share, Tangent};

/// Which curve Eco keeps: the input's or the feedback's.
pub const INPUT: usize = 0;
pub const FEEDBACK: usize = 1;
pub const FIRST_STAGE: usize = 2;

#[derive(Clone, Copy, Debug)]
pub struct Cascade<T = f32> {
    /// Ladder stages rather than transconductors.
    pub ladder: bool,
    /// `[input, feedback, stage 1..4]`.
    pub bend: [Bend<T>; 6],
    /// Each stage's cutoff, as a share of the nominal one.
    pub mism: [T; 4],
    /// How much of `[after the sum, stage 1, 2, 3, 4]` is heard.
    pub taps: [T; 5],
    /// Which bend Eco keeps.
    pub main: usize,
    sound: Middle<T>,
    feeds: Tangent<T>,
    stage: Charge<4, T>,
    line: [Line<T>; 6],
}

impl Cascade {
    pub fn new(ladder: bool) -> Self {
        Self {
            ladder,
            bend: [Bend::LINE; 6],
            mism: [1.0; 4],
            taps: [0.0, 0.0, 0.0, 0.0, 1.0],
            main: INPUT,
            sound: Middle::silence(),
            feeds: Tangent::rest(),
            stage: Charge::empty(),
            line: [Line::rest(); 6],
        }
    }

    pub fn clear(&mut self) {
        self.sound = Middle::silence();
        self.feeds = Tangent::rest();
        self.stage = Charge::empty();
        self.line = [Line::rest(); 6];
    }
}

impl<T: Num> Cascade<T> {
    /// The four stages half way through a sample, with each curve `j` letting
    /// the share `l[j]` through.
    ///
    /// The shares come undivided so that their divisions join the one each
    /// stage makes anyway. Each stage is `eᵢ + mᵢ·(what drives it)`, the first
    /// driven by `d`, what comes out of the input's curve; the last is gathered
    /// as a tree, `(e₃ + m₃e₂) + m₃m₂·(e₁ + m₁e₀)`, rather than stage by stage,
    /// since the next sample waits for it.
    #[inline(always)]
    fn solve(&self, x: T, g: T, k: T, l: &[Share<T>; 6]) -> [T; 4] {
        let (pi, qi) = l[INPUT];
        let (pf, qf) = l[FEEDBACK];
        // What drives the next stage, as `e + m·d`, and the stage's own output
        // as `ey + my·(what drives it)`.
        let mut e = [T::all(0.0); 4];
        let (mut m, mut ey, mut my) = (e, e, e);
        for i in 0..4 {
            let gi = g * self.mism[i];
            let (p, q) = l[FIRST_STAGE + i];
            let inv = T::all(1.0) / (q + gi * p);
            let (pp, qq) = (p * inv, q * inv);
            ey[i] = qq * self.stage.now[i];
            if self.ladder {
                // yᵢ = sᵢ + gᵢ·(zᵢ₋₁ − zᵢ), zᵢ = (p/q)·yᵢ the current it passes.
                my[i] = qq * gi;
                e[i] = pp * self.stage.now[i];
                m[i] = pp * gi;
            } else {
                // yᵢ = sᵢ + gᵢ·(p/q)·(yᵢ₋₁ − yᵢ).
                my[i] = gi * pp;
                e[i] = ey[i];
                m[i] = my[i];
            }
        }
        // What drives the last stage, `e2s + m2s·d`, by the tree.
        let e1s = e[1] + m[1] * e[0];
        let m1s = m[1] * m[0];
        let e2s = (e[2] + m[2] * e[1]) + (m[2] * m[1]) * e[0];
        let m2s = m[2] * m1s;
        let (e3, m3) = (ey[3] + my[3] * e2s, my[3] * m2s);
        // d = (pi/qi)·(x − k·(pf/qf)·y₃) and y₃ = e3 + m3·d, times qi·qf.
        let d = (pi * (qf * x - k * pf * e3)) / (qi * qf + k * pi * pf * m3);
        [
            ey[0] + my[0] * d,
            ey[1] + my[1] * (e[0] + m[0] * d),
            ey[2] + my[2] * (e1s + m1s * d),
            e3 + m3 * d,
        ]
    }

    /// The share each curve lets through with `y` in the capacitors. What the
    /// feedback's lets through is wanted by the input's: `given`, or waited for.
    #[inline(always)]
    fn shares<const Q: u8>(
        &self,
        x: T,
        k: T,
        y: [T; 4],
        given: Option<Tangent<T>>,
    ) -> [Share<T>; 6] {
        let one = T::all(1.0);
        let mut to = [(one, one); 6];
        let [input, feedback, stages @ ..] = &self.bend;
        if Q == ECO {
            match self.main {
                FEEDBACK => to[FEEDBACK] = feedback.share(y[3]),
                _ => to[INPUT] = input.share(x - k * y[3]),
            }
            return to;
        }
        to[FEEDBACK] = feedback.share(y[3]);
        let fed = match given {
            Some(tangent) => tangent.of(y[3]),
            None => feedback.through(to[FEEDBACK], y[3]),
        };
        let v = x - k * fed;
        to[INPUT] = input.share(v);
        if self.ladder {
            for i in 0..4 {
                to[FIRST_STAGE + i] = stages[i].share(y[i]);
            }
        } else {
            let mut drives = input.through(to[INPUT], v);
            for i in 0..4 {
                to[FIRST_STAGE + i] = stages[i].share(drives - y[i]);
                drives = y[i];
            }
        }
        to
    }

    /// See [`Circuit::remembered`](super::Circuit::remembered).
    #[inline(always)]
    pub fn remembered(&mut self, by: &mut impl Turn<T, T>) {
        self.stage = charge(&self.stage, by);
        self.sound = Middle(by.one(self.sound.0));
        rest_tangent(&mut self.feeds, by);
        rest_of(&mut self.line, by);
    }

    /// One sample, `g` and `k` being those half way through it.
    #[inline(always)]
    pub fn tick<const Q: u8>(&mut self, x: T, g: T, k: T) -> T {
        let given = self.bend[FEEDBACK].goes_by(self.feeds);
        let coming = self.stage.coming();
        let mut shares = self.shares::<Q>(x, k, coming, given);
        if Q != ECO {
            self.feeds = self.bend[FEEDBACK].tangent(coming[3], shares[FEEDBACK]);
        }
        let l = match (Q, self.main) {
            (ECO, FEEDBACK) => only(FEEDBACK, &mut self.line, &shares),
            (ECO, _) => only(INPUT, &mut self.line, &shares),
            _ => lines(&mut self.line, &shares),
        };
        let mid = self.sound.of(x);
        let y = self.stage.settle(self.solve(mid, g, k, &l));
        if Q == BEST {
            shares = self.shares::<Q>(x, k, y, None);
            begin(&mut self.line, &shares);
        }
        let t = &self.taps;
        let out = t[1] * y[0] + t[2] * y[1] + t[3] * y[2] + t[4] * y[3];
        if is_none(t[0]) {
            return out;
        }
        // After the sum, which is no capacitor: worked out from them.
        let ((pi, qi), (pf, qf)) = (shares[INPUT], shares[FEEDBACK]);
        out + t[0] * (pi * (qf * x - k * pf * y[3])) / (qi * qf)
    }
}

impl<T: Num> Numbers<T> for Cascade<T> {
    type With<U: Num> = Cascade<U>;

    #[inline(always)]
    fn turned<U: Num>(&self, by: &mut impl Turn<T, U>) -> Cascade<U> {
        Cascade {
            ladder: self.ladder,
            bend: turned(&self.bend, by),
            mism: by.each(&self.mism),
            taps: by.each(&self.taps),
            main: self.main,
            sound: Middle(by.one(self.sound.0)),
            feeds: tangent(&self.feeds, by),
            stage: charge(&self.stage, by),
            line: line(&self.line, by),
        }
    }
}

impl Cascade {
    /// The linear circuit at `s` (in units of the cutoff's ω).
    pub fn response(&self, s: Cx, k: f64) -> Cx {
        let mut y = [Cx::ONE; 5];
        for i in 0..4 {
            y[i + 1] = y[i] * s.low(f64::from(self.mism[i]));
        }
        let d = Cx::ONE / (Cx::ONE + y[4] * k);
        let mut out = Cx::ZERO;
        for (y, &t) in y.iter().zip(&self.taps) {
            out = out + *y * d * f64::from(t);
        }
        out
    }
}
