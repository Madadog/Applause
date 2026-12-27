//! **Sallen-Key**: two poles, with the output fed back to the point between
//! them through a capacitor, and an amplifier in that feedback that runs out
//! of room.
//!
//! The low pass is two one-pole stages with `k·D(y)` fed back, high passed,
//! into the second (the structure of the Korg 35 as Zavalishin and Pirkle draw
//! it):
//!
//! ```text
//! y = L·(L·x + HP(k·D(y)))   ⇒   H = 1 / (s² + (2 − k)·s + 1)
//! ```
//!
//! so it sings at `k = 2`, exactly at its cutoff, and, since the feedback
//! passes no bass, its pass band does not fall as the resonance rises. The
//! high pass is the same with low and high swapped. A signal put into the
//! feedback instead of the first stage comes out band passed, `s / (…)`: the
//! Steiner-Parker takes its inputs that way.
//!
//! Three curves: each stage's (its transistors), and `D` in the feedback,
//! which is where the MS-20 screams: the diodes there clip the resonance,
//! not the signal.

use super::curves::{moved, turned, Bend, Past, CLOSE, NEWTON};
use super::cx::Cx;
use super::num::{Going, Num, Numbers, Turn};
use super::{BEST, ECO};

#[derive(Clone, Copy, Debug)]
pub struct Key<T = f32> {
    /// High pass rather than low pass.
    pub high: bool,
    /// How much of the input goes into the first stage, and how much into the
    /// feedback (low pass only).
    pub into_stage: T,
    pub into_feedback: T,
    /// `[stage 1, stage 2, feedback]`.
    pub bend: [Bend<T>; 3],
    pub mism: [T; 2],
    s: [T; 3],
    past: Past<3, T>,
}

impl Key {
    pub fn new() -> Self {
        Self {
            high: false,
            into_stage: 1.0,
            into_feedback: 0.0,
            bend: [Bend::LINE; 3],
            mism: [1.0; 2],
            s: [0.0; 3],
            past: Past::new(),
        }
    }

    pub fn clear(&mut self) {
        self.s = [0.0; 3];
        self.past.clear();
    }
}

impl<T: Num> Key<T> {
    /// The output, what each curve was given, and the feedback after its
    /// curve, with each curve `j` the line `(p/q)·v + c` from `l[j]`.
    ///
    /// A secant comes as a fraction so that its division joins the stage's
    /// own; what does not depend on the first stage is divided out beside
    /// it rather than after it.
    #[inline(always)]
    fn solve(&self, x: T, g: T, k: T, l: &[(T, T, T); 3]) -> ([T; 1], [T; 3], [T; 3]) {
        let one = T::all(1.0);
        let [(p1, q1, c1), (p2, q2, c2), (pd, qd, cd)] = *l;
        let (g1, g2) = (g * self.mism[0], g * self.mism[1]);
        let h = one / (one + g);
        let ad = pd / qd;
        let i1 = one / (q1 + g1 * p1);
        if !self.high {
            let xa = self.into_stage * x;
            let xc = self.into_feedback * x;
            let y1 = (q1 * (self.s[0] + g1 * c1) + g1 * p1 * xa) * i1;
            // y₂ = (s₂ + g₂c₂ + g₂a₂·w)/(1 + g₂a₂), w = y₁ + (fb − s₃)·h,
            // fb = ad·k·y₂ + cd + xc; times q₂.
            let i2 = one / (q2 + g2 * p2 * (one - ad * k * h));
            let from = q2 * (self.s[1] + g2 * c2) + g2 * p2 * (cd + xc - self.s[2]) * h;
            let y2 = (from + g2 * p2 * y1) * i2;
            let fb = ad * k * y2 + cd + xc;
            let w = y1 + (fb - self.s[2]) * h;
            ([y2], [xa - y1, w - y2, k * y2], [y1, y2, fb])
        } else {
            let lp1 = (q1 * (self.s[0] + g1 * c1) + g1 * p1 * x) * i1;
            let hp1 = x - lp1;
            // lp₂ = P + Q·w, y = w − lp₂; w = hp₁ + (s₃ + g·fb)·h.
            let i2 = one / (q2 + g2 * p2);
            let rest = q2 * i2;
            let p = q2 * (self.s[1] + g2 * c2) * i2;
            let over = one / (one - rest * g * ad * k * h);
            let y = (rest * (hp1 + (self.s[2] + g * cd) * h) - p) * over;
            let fb = ad * k * y + cd;
            let w = hp1 + (self.s[2] + g * fb) * h;
            let lp2 = w - y;
            ([y], [x - lp1, w - lp2, k * y], [lp1, lp2, fb])
        }
    }

    #[inline(always)]
    pub fn tick<const Q: u8>(&mut self, x: T, g: T, k: T) -> T {
        let (one, two, none) = (T::all(1.0), T::all(2.0), T::all(0.0));
        let mut l = [(one, one, none); 3];
        if Q == ECO {
            let (p, q) = self.bend[2].secant(self.past.guess(2));
            l[2] = (p, q, none);
        } else {
            for (j, l) in l.iter_mut().enumerate() {
                let (p, q) = self.bend[j].secant(self.past.guess(j));
                *l = (p, q, none);
            }
        }
        let (mut y, mut args, mut v) = self.solve(x, g, k, &l);
        if Q == BEST {
            let mut going = Going::all();
            for _ in 0..NEWTON {
                for (j, l) in l.iter_mut().enumerate() {
                    let (slope, offset) = self.bend[j].tangent(args[j]);
                    *l = (slope, one, offset);
                }
                let (y2, a2, v2) = self.solve(x, g, k, &l);
                let step = moved(&args, &a2);
                (y, v) = (going.take(y2, y), going.take(v2, v));
                args = going.take(a2, args);
                if !going.on(step, T::all(CLOSE)) {
                    break;
                }
            }
        }
        self.past.push(args);
        // The two stages' own low passes, whichever way round they are heard.
        let [a, b, fb] = v;
        self.s[0] = two * a - self.s[0];
        self.s[1] = two * b - self.s[1];
        // The feedback's own one-pole, low pass of `fb` at the cutoff.
        let low = (self.s[2] + g * fb) * (one / (one + g));
        self.s[2] = two * low - self.s[2];
        y[0]
    }
}

impl<T: Num> Numbers<T> for Key<T> {
    type With<U: Num> = Key<U>;

    #[inline(always)]
    fn turned<U: Num>(&self, by: &mut impl Turn<T, U>) -> Key<U> {
        Key {
            high: self.high,
            into_stage: by.one(self.into_stage),
            into_feedback: by.one(self.into_feedback),
            bend: turned(&self.bend, by),
            mism: by.each(&self.mism),
            s: by.each(&self.s),
            past: self.past.turned(by),
        }
    }
}

impl Key {
    /// The linear circuit at `s` (in units of the cutoff's ω).
    pub fn response(&self, s: Cx, k: f64) -> Cx {
        let l1 = s.low(f64::from(self.mism[0]));
        let l2 = s.low(f64::from(self.mism[1]));
        if !self.high {
            let hp = s.high(1.0);
            (l1 * l2 * f64::from(self.into_stage) + l2 * hp * f64::from(self.into_feedback))
                / (Cx::ONE - l2 * hp * k)
        } else {
            let h1 = Cx::ONE - l1;
            let h2 = Cx::ONE - l2;
            h1 * h2 / (Cx::ONE - h2 * s.low(1.0) * k)
        }
    }
}
