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
//! With every curve replaced by a straight line `a·v + c`, each stage's output
//! is a straight function of the one before, so the whole loop collapses to
//! one unknown (Zavalishin's zero-delay feedback). The three qualities differ
//! only in which lines:
//!
//! - Eco: one curve (the model's `main`) by its secant through zero where it
//!   was a sample ago; the rest straight.
//! - Good: every curve by that secant (the cheap method usually credited to
//!   Teemu Voipio).
//! - Best: that, then two steps of Newton's method on the whole loop with each
//!   curve's tangent.

use super::curves::{moved, turned, Bend, Past, CLOSE, NEWTON};
use super::cx::Cx;
use super::num::{Going, Num, Numbers, Turn};
use super::{BEST, ECO};

/// Which curve Eco keeps.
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
    s: [T; 4],
    past: Past<6, T>,
}

impl Cascade {
    pub fn new(ladder: bool) -> Self {
        Self {
            ladder,
            bend: [Bend::LINE; 6],
            mism: [1.0; 4],
            taps: [0.0, 0.0, 0.0, 0.0, 1.0],
            main: INPUT,
            s: [0.0; 4],
            past: Past::new(),
        }
    }

    pub fn clear(&mut self) {
        self.s = [0.0; 4];
        self.past.clear();
    }
}

impl<T: Num> Cascade<T> {
    /// The loop with each curve `j` replaced by the line `(p/q)·v + c`, from
    /// `l[j] = (p, q, c)`: the five points, and what each curve was given.
    ///
    /// A secant comes as a fraction so that its division joins the one each
    /// stage makes anyway. Each stage's output is `eᵢ + mᵢ·(what drives it)`,
    /// the first driven by `d`, what comes out of the input's curve; the last
    /// is gathered as a tree, `(e₃ + m₃e₂) + m₃m₂·(e₁ + m₁e₀)`, rather than
    /// stage by stage, since the next sample waits for it.
    #[inline(always)]
    fn solve(&self, x: T, g: T, k: T, l: &[(T, T, T); 6]) -> ([T; 5], [T; 6]) {
        let (pi, qi, ci) = l[INPUT];
        let (pf, qf, cf) = l[FEEDBACK];
        let af = pf / qf;
        // What drives each stage, as `e + m·d`, and the stage's own output as
        // `ey + my·(what drives it)`.
        let mut e = [T::all(0.0); 4];
        let mut m = [T::all(0.0); 4];
        let mut ey = [T::all(0.0); 4];
        let mut my = [T::all(0.0); 4];
        for i in 0..4 {
            let gi = g * self.mism[i];
            let (p, q, c) = l[FIRST_STAGE + i];
            let inv = T::all(1.0) / (q + gi * p);
            let (pp, qq) = (p * inv, q * inv);
            if self.ladder {
                // ẏᵢ = ω·(zᵢ₋₁ − zᵢ) with zᵢ = f(yᵢ) the current the pair
                // passes: yᵢ = qq·wᵢ, zᵢ = pp·wᵢ + c, wᵢ = sᵢ − gᵢc + gᵢzᵢ₋₁.
                let w = self.s[i] - gi * c;
                ey[i] = qq * w;
                my[i] = qq * gi;
                e[i] = pp * w + c;
                m[i] = pp * gi;
            } else {
                // ẏᵢ = ω·f(yᵢ₋₁ − yᵢ): yᵢ = qq·(sᵢ + gᵢc) + gᵢ·pp·yᵢ₋₁.
                ey[i] = qq * (self.s[i] + gi * c);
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
        // d = ai·(x − k·(af·y₃ + cf)) + ci, y₃ = e3 + m3·d, with ai = pi/qi
        // and af = pf/qf, multiplied through by qi·qf.
        let d =
            (pi * (qf * (x - k * cf) - k * pf * e3) + ci * qi * qf) / (qi * qf + k * pi * pf * m3);
        let y = [
            d,
            ey[0] + my[0] * d,
            ey[1] + my[1] * (e[0] + m[0] * d),
            ey[2] + my[2] * (e1s + m1s * d),
            e3 + m3 * d,
        ];
        let v0 = x - k * (af * y[4] + cf);
        let args = if self.ladder {
            [v0, y[4], y[1], y[2], y[3], y[4]]
        } else {
            [v0, y[4], y[0] - y[1], y[1] - y[2], y[2] - y[3], y[3] - y[4]]
        };
        (y, args)
    }

    /// One sample at the rate `g` was worked out for.
    #[inline(always)]
    pub fn tick<const Q: u8>(&mut self, x: T, g: T, k: T) -> T {
        let (one, none) = (T::all(1.0), T::all(0.0));
        let mut l = [(one, one, none); 6];
        if Q == ECO {
            let (p, q) = self.bend[self.main].secant(self.past.guess(self.main));
            l[self.main] = (p, q, none);
        } else {
            for (j, l) in l.iter_mut().enumerate() {
                let (p, q) = self.bend[j].secant(self.past.guess(j));
                *l = (p, q, none);
            }
        }
        let (mut y, mut args) = self.solve(x, g, k, &l);
        if Q == BEST {
            let mut going = Going::all();
            for _ in 0..NEWTON {
                for (j, l) in l.iter_mut().enumerate() {
                    let (slope, offset) = self.bend[j].tangent(args[j]);
                    *l = (slope, one, offset);
                }
                let (y2, a2) = self.solve(x, g, k, &l);
                let step = moved(&args, &a2);
                (y, args) = (going.take(y2, y), going.take(a2, args));
                if !going.on(step, T::all(CLOSE)) {
                    break;
                }
            }
        }
        self.past.push(args);
        for i in 0..4 {
            self.s[i] = T::all(2.0) * y[i + 1] - self.s[i];
        }
        let t = &self.taps;
        t[0] * y[0] + t[1] * y[1] + t[2] * y[2] + t[3] * y[3] + t[4] * y[4]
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
            s: by.each(&self.s),
            past: self.past.turned(by),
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
