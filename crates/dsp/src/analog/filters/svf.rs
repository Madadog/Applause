//! **State-variable**: two integrators in a loop, with low, band and high
//! pass all there at once.
//!
//! ```text
//! hp = x − 2·bp + 2k·F₃(bp) − lp,   bp' = ω·F₁(hp),   lp' = ω·F₂(bp)
//! ```
//!
//! The damping, `R = 1 − k`, is a fixed damping less a resonance fed back
//! through an amplifier (`F₃`) that runs out of room: an integrator that
//! only slews cannot stop a loop with less than no damping from growing, a
//! feedback that clips can (Zavalishin, *The Art of VA Filter Design*, on
//! saturating the state-variable's resonance).
//!
//! What bends is what each integrator is made of, and that is what tells
//! the three circuits on this pattern apart:
//!
//! - the SEM's integrators are OTAs (CA3080): `F` is a gentle `tanh`, and the
//!   damping never quite reaches zero, so it does not sing by itself;
//! - the Polivoks's are programmable op-amps (К140УД12) that run out of
//!   current: `F` is flat beyond its knee, the integrators slew, and the
//!   louder it rings the lower and more triangular it goes;
//! - the Wasp's are CMOS inverters (CD4069) used as amplifiers: `F` is off
//!   centre, so it buzzes with even harmonics as well as odd.
//!
//! Linearly all three are `lp = 1/D, bp = s/D, hp = s²/D` with
//! `D = s² + 2R·s + 1`, which sings at `R = 0`, exactly at its cutoff.

use super::curves::{moved, Bend, Past, CLOSE, NEWTON};
use super::cx::Cx;
use super::{BEST, ECO};

#[derive(Clone, Copy, Debug)]
pub struct Svf {
    /// `[first integrator, second, resonance]`. Eco bends the last two.
    pub bend: [Bend; 3],
    pub mism: [f32; 2],
    /// How much of `[lp, bp, hp]` is heard.
    pub taps: [f32; 3],
    s: [f32; 2],
    past: Past<3>,
}

impl Svf {
    pub fn new() -> Self {
        Self {
            bend: [Bend::LINE; 3],
            mism: [1.0; 2],
            taps: [1.0, 0.0, 0.0],
            s: [0.0; 2],
            past: Past::new(),
        }
    }

    pub fn clear(&mut self) {
        self.s = [0.0; 2];
        self.past.clear();
    }

    /// `[lp, bp, hp]`.
    #[inline(always)]
    fn solve(&self, x: f32, g: f32, k: f32, l: &[(f32, f32); 3]) -> [f32; 3] {
        let [(a1, c1), (a2, c2), (ar, cr)] = *l;
        let (g1, g2) = (g * self.mism[0], g * self.mism[1]);
        // The resonance's line folds into the damping and the input.
        let x = x + 2.0 * k * cr;
        let damp = 2.0 - 2.0 * k * ar + g2 * a2;
        let bp =
            (self.s[0] + g1 * c1 + g1 * a1 * (x - self.s[1] - g2 * c2)) / (1.0 + g1 * a1 * damp);
        let hp = x - self.s[1] - g2 * c2 - damp * bp;
        let lp = self.s[1] + g2 * (a2 * bp + c2);
        [lp, bp, hp]
    }

    /// `k` is how much of the damping the resonance takes away: `R = 1 − k`.
    #[inline(always)]
    pub fn tick<const Q: u8>(&mut self, x: f32, g: f32, k: f32) -> f32 {
        let mut l = [(1.0, 0.0); 3];
        if Q == ECO {
            // The second integrator, whose input is the loudest below the
            // cutoff (it carries the whole band pass), and what holds the
            // resonance, if anything does: driven, these are within a fraction
            // of a dB of all three in every harmonic.
            l[1] = (self.bend[1].ratio(self.past.guess(1)), 0.0);
            l[2] = (self.bend[2].ratio(self.past.guess(2)), 0.0);
        } else {
            for (j, l) in l.iter_mut().enumerate() {
                *l = (self.bend[j].ratio(self.past.guess(j)), 0.0);
            }
        }
        let mut y = self.solve(x, g, k, &l);
        if Q == BEST {
            for _ in 0..NEWTON {
                l[0] = self.bend[0].tangent(y[2]);
                l[1] = self.bend[1].tangent(y[1]);
                l[2] = self.bend[2].tangent(y[1]);
                let next = self.solve(x, g, k, &l);
                let step = moved(&y, &next);
                y = next;
                if step < CLOSE {
                    break;
                }
            }
        }
        let [lp, bp, hp] = y;
        self.past.push([hp, bp, bp]);
        self.s[0] = 2.0 * bp - self.s[0];
        self.s[1] = 2.0 * lp - self.s[1];
        self.taps[0] * lp + self.taps[1] * bp + self.taps[2] * hp
    }

    pub fn response(&self, s: Cx, k: f64) -> Cx {
        let (m1, m2) = (f64::from(self.mism[0]), f64::from(self.mism[1]));
        let d = s * s + s * (2.0 * (1.0 - k) * m1) + Cx::re(m1 * m2);
        let [lp, bp, hp] = [Cx::re(m1 * m2) / d, s * m1 / d, s * s / d];
        lp * f64::from(self.taps[0]) + bp * f64::from(self.taps[1]) + hp * f64::from(self.taps[2])
    }
}
