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

use super::curves::{
    begin, charge, line, lines, only, rest_of, rest_tangent, tangent, turned, Bend,
};
use super::cx::Cx;
use super::num::{Num, Numbers, Turn};
use super::{BEST, ECO};
use crate::parts::circuit::{Charge, Line, Middle, Share, Tangent};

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
    sound: Middle<T>,
    feeds: Tangent<T>,
    /// The two stages, and the low pass that makes the feedback a high pass,
    /// or is it.
    held: Charge<3, T>,
    line: [Line<T>; 3],
}

impl Key {
    pub fn new() -> Self {
        Self {
            high: false,
            into_stage: 1.0,
            into_feedback: 0.0,
            bend: [Bend::LINE; 3],
            mism: [1.0; 2],
            sound: Middle::silence(),
            feeds: Tangent::rest(),
            held: Charge::empty(),
            line: [Line::rest(); 3],
        }
    }

    pub fn clear(&mut self) {
        self.sound = Middle::silence();
        self.feeds = Tangent::rest();
        self.held = Charge::empty();
        self.line = [Line::rest(); 3];
    }
}

impl<T: Num> Key<T> {
    /// The capacitors half way through a sample, with each curve `j` letting the
    /// share `l[j]` through.
    ///
    /// The stages' shares come undivided so that their divisions join the
    /// stages' own; what does not depend on the first stage is divided out
    /// beside it rather than after it.
    #[inline(always)]
    fn solve(&self, x: T, g: T, k: T, l: &[Share<T>; 3]) -> [T; 3] {
        let one = T::all(1.0);
        let [(p1, q1), (p2, q2), (pd, qd)] = *l;
        let [s1, s2, s3] = self.held.now;
        let (g1, g2) = (g * self.mism[0], g * self.mism[1]);
        let h = one / (one + g);
        let back = pd / qd * k;
        let i1 = one / (q1 + g1 * p1);
        if !self.high {
            let into = self.into_stage * x;
            let beside = self.into_feedback * x;
            let y1 = (q1 * s1 + g1 * p1 * into) * i1;
            // y₂ = (s₂ + g₂a₂·w)/(1 + g₂a₂), w = y₁ + (fb − s₃)·h,
            // fb = back·y₂ + beside; times q₂.
            let i2 = one / (q2 + g2 * p2 * (one - back * h));
            let y2 = (q2 * s2 + g2 * p2 * ((beside - s3) * h + y1)) * i2;
            let fb = back * y2 + beside;
            [y1, y2, (s3 + g * fb) * h]
        } else {
            let low1 = (q1 * s1 + g1 * p1 * x) * i1;
            let high1 = x - low1;
            // low₂ = P + (1 − Q)·w, y = w − low₂; w = high₁ + (s₃ + g·fb)·h.
            let i2 = one / (q2 + g2 * p2);
            let rest = q2 * i2;
            let over = one / (one - rest * g * back * h);
            let y = (rest * (high1 + s3 * h) - rest * s2) * over;
            let low = (s3 + g * back * y) * h;
            [low1, high1 + low - y, low]
        }
    }

    /// See [`Circuit::remembered`](super::Circuit::remembered).
    #[inline(always)]
    pub fn remembered(&mut self, by: &mut impl Turn<T, T>) {
        self.held = charge(&self.held, by);
        self.sound = Middle(by.one(self.sound.0));
        rest_tangent(&mut self.feeds, by);
        rest_of(&mut self.line, by);
    }

    /// One sample, `g` and `k` being those half way through it.
    #[inline(always)]
    pub fn tick<const Q: u8>(&mut self, x: T, g: T, k: T) -> T {
        let given = self.bend[2].goes_by(self.feeds);
        let coming = self.held.coming();
        let shares = self.shares::<Q>(x, k, coming, given);
        if Q != ECO && !self.high {
            self.feeds = self.bend[2].tangent(k * coming[1], shares[2]);
        }
        let l = match Q {
            ECO => only(2, &mut self.line, &shares),
            _ => lines(&mut self.line, &shares),
        };
        let mid = self.sound.of(x);
        let held = self.held.settle(self.solve(mid, g, k, &l));
        if Q == BEST {
            let ends = self.shares::<Q>(x, k, held, None);
            begin(&mut self.line, &ends);
        }
        self.out(x, held)
    }

    /// What is heard with `held` in the capacitors.
    #[inline(always)]
    fn out(&self, x: T, [y1, y2, low]: [T; 3]) -> T {
        match self.high {
            true => x - y1 + low - y2,
            false => y2,
        }
    }

    /// How much each part lets through with `held` in the capacitors. What the
    /// feedback's lets through is wanted by the second stage's: `given`, or
    /// waited for.
    #[inline(always)]
    fn shares<const Q: u8>(
        &self,
        x: T,
        k: T,
        held: [T; 3],
        given: Option<Tangent<T>>,
    ) -> [Share<T>; 3] {
        let one = T::all(1.0);
        let mut shares = [(one, one); 3];
        let ([y1, y2, low], out) = (held, self.out(x, held));
        let back = k * out;
        shares[2] = self.bend[2].share(back);
        if Q != ECO {
            let into = self.into_stage * x;
            shares[0] = self.bend[0].share(into - y1);
            shares[1] = self.bend[1].share(match self.high {
                true => out,
                false => {
                    let fed = match given {
                        Some(tangent) => tangent.of(back),
                        None => self.bend[2].through(shares[2], back),
                    };
                    let fb = fed + self.into_feedback * x;
                    y1 + (fb - low) - y2
                }
            });
        }
        shares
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
            sound: Middle(by.one(self.sound.0)),
            feeds: tangent(&self.feeds, by),
            held: charge(&self.held, by),
            line: line(&self.line, by),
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
