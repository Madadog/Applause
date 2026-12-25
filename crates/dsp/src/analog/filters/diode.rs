//! **The diode ladder**: four capacitors joined by pairs of diodes, each
//! stage loading the one before it.
//!
//! A pair of diodes (or transistors wired as diodes) passes a current that is
//! the hyperbolic tangent of the voltage across it, so the current into the
//! `i`th capacitor is what the rung below passes less what the rung above
//! takes away:
//!
//! ```text
//! ẏᵢ = ω·wᵢ·(f(yᵢ₋₁ − yᵢ) − f(yᵢ − yᵢ₊₁)),   y₀ = x − k·HP(y₄),   nothing above y₄
//! ```
//!
//! (the structure of Zavalishin's diode ladder in *The Art of VA Filter
//! Design*, and of Stinchcombe's analyses of the diode ladders). Because the
//! stages load each other the poles do not sit together as the Moog's do:
//! the slope is about 12 dB an octave just past the cutoff, 18 dB an octave
//! further on and only 24 dB far above it, and the loop needs a gain of 17,
//! not 4, to sing. The weights `wᵢ` are the capacitors: here the top one is
//! half the others, which puts the whistle at √2 times the stages' own
//! frequency (that is what the model calls its cutoff).
//!
//! The feedback is taken through a coupling capacitor, a high pass at a fixed
//! frequency, so the lowest bass is not taken away by the resonance as it is
//! in the Moog, and the pitch of the whistle wanders from the cutoff at the
//! bottom of its range, as the machine's does: it was not made to be played
//! as an oscillator, and does not quite sing by itself.
//!
//! Solved like [`super::cascade`]: with each rung's curve a straight line the
//! four equations are a tridiagonal system that, eliminated from the top
//! down, leaves one unknown.

use super::curves::{moved, Bend, Past, CLOSE, NEWTON};
use super::cx::Cx;
use super::{BEST, ECO};

#[derive(Clone, Copy, Debug)]
pub struct Diode {
    /// The four rungs, bottom first.
    pub bend: [Bend; 4],
    /// The capacitors' weights, `1/Cᵢ` in units of the others.
    pub w: [f32; 4],
    /// The coupling high pass's integrator gain at the inner rate.
    pub gh: f32,
    /// Its frequency, for the response.
    pub high_hz: f32,
    s: [f32; 4],
    sh: f32,
    past: Past<4>,
}

impl Diode {
    pub fn new() -> Self {
        Self {
            bend: [Bend::LINE; 4],
            w: [1.0, 1.0, 1.0, 2.0],
            gh: 0.0,
            high_hz: 0.0,
            s: [0.0; 4],
            sh: 0.0,
            past: Past::new(),
        }
    }

    pub fn clear(&mut self) {
        self.s = [0.0; 4];
        self.sh = 0.0;
        self.past.clear();
    }

    /// The ladder with each rung's curve the line `a·v + c`: the four
    /// capacitors, what each rung was given, and the bottom node.
    ///
    /// Eliminated from the top down as a continued fraction kept as
    /// numerator and denominator (`dᵢ = Nᵢ/Nᵢ₊₁`), so that nothing waits for a
    /// division until the four are made side by side at the end.
    #[inline(always)]
    fn solve(&self, x: f32, g: f32, k: f32, l: &[(f32, f32); 4]) -> ([f32; 4], [f32; 4], f32) {
        let gg = [g * self.w[0], g * self.w[1], g * self.w[2], g * self.w[3]];
        let [(a1, c1), (a2, c2), (a3, c3), (a4, c4)] = *l;
        let s = &self.s;
        let n4 = 1.0 + gg[3] * a4;
        let n3 = n4 * (1.0 + gg[2] * (a3 + a4)) - gg[2] * gg[3] * a4 * a4;
        let n2 = n3 * (1.0 + gg[1] * (a2 + a3)) - gg[1] * gg[2] * a3 * a3 * n4;
        let n1 = n2 * (1.0 + gg[0] * (a1 + a2)) - gg[0] * gg[1] * a2 * a2 * n3;
        let u4 = s[3] + gg[3] * c4;
        let u3 = (s[2] + gg[2] * (c3 - c4)) * n4 + gg[2] * a4 * u4;
        let u2 = (s[1] + gg[1] * (c2 - c3)) * n3 + gg[1] * a3 * u3;
        let u1 = (s[0] + gg[0] * (c1 - c2)) * n2 + gg[0] * a2 * u2;
        let (i4, i3, i2, i1) = (1.0 / n4, 1.0 / n3, 1.0 / n2, 1.0 / n1);
        // Each capacitor as `αᵢ + βᵢ·y₀`.
        let (al1, be1) = (u1 * i1, gg[0] * a1 * n2 * i1);
        let t2 = gg[1] * a2 * n3 * i2;
        let (al2, be2) = (u2 * i2 + t2 * al1, t2 * be1);
        let t3 = gg[2] * a3 * n4 * i3;
        let (al3, be3) = (u3 * i3 + t3 * al2, t3 * be2);
        let t4 = gg[3] * a4 * i4;
        let (al4, be4) = (u4 * i4 + t4 * al3, t4 * be3);
        // y₀ = x − k·(y₄ − sh)/(1 + gh).
        let h = 1.0 / (1.0 + self.gh);
        let y0 = (x - k * h * (al4 - self.sh)) / (1.0 + k * h * be4);
        let y1 = al1 + be1 * y0;
        let y2 = al2 + be2 * y0;
        let y3 = al3 + be3 * y0;
        let y4 = al4 + be4 * y0;
        ([y1, y2, y3, y4], [y0 - y1, y1 - y2, y2 - y3, y3 - y4], y0)
    }

    #[inline(always)]
    pub fn tick<const Q: u8>(&mut self, x: f32, g: f32, k: f32) -> f32 {
        let mut l = [(1.0, 0.0); 4];
        if Q == ECO {
            l[0] = (self.bend[0].ratio(self.past.guess(0)), 0.0);
        } else {
            for (j, l) in l.iter_mut().enumerate() {
                *l = (self.bend[j].ratio(self.past.guess(j)), 0.0);
            }
        }
        let (mut y, mut args, _) = self.solve(x, g, k, &l);
        if Q == BEST {
            for _ in 0..NEWTON {
                for (j, l) in l.iter_mut().enumerate() {
                    *l = self.bend[j].tangent(args[j]);
                }
                let (y2, a2, _) = self.solve(x, g, k, &l);
                let step = moved(&args, &a2);
                (y, args) = (y2, a2);
                if step < CLOSE {
                    break;
                }
            }
        }
        self.past.push(args);
        for i in 0..4 {
            self.s[i] = 2.0 * y[i] - self.s[i];
        }
        let low = (self.sh + self.gh * y[3]) / (1.0 + self.gh);
        self.sh = 2.0 * low - self.sh;
        y[3]
    }

    /// The linear circuit at `s` (in units of the stages' ω, which is
    /// `stage_hz`).
    pub fn response(&self, s: Cx, k: f64, stage_hz: f64) -> Cx {
        let w = self.w.map(f64::from);
        // Rung currents i = v (straight), node equations s·yᵢ/wᵢ = iᵢ − iᵢ₊₁.
        // Eliminate from the top as `solve` does.
        let d4 = s * (1.0 / w[3]) + Cx::ONE;
        let q4 = Cx::ONE / d4;
        let d3 = s * (1.0 / w[2]) + Cx::re(2.0) - q4;
        let q3 = Cx::ONE / d3;
        let d2 = s * (1.0 / w[1]) + Cx::re(2.0) - q3;
        let q2 = Cx::ONE / d2;
        let d1 = s * (1.0 / w[0]) + Cx::re(2.0) - q2;
        let q1 = Cx::ONE / d1;
        let b = q4 * q3 * q2 * q1;
        let hp = if self.high_hz > 0.0 {
            s.high(f64::from(self.high_hz) / stage_hz)
        } else {
            Cx::ONE
        };
        b / (Cx::ONE + b * hp * k)
    }
}
