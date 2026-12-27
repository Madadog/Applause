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

use super::curves::{moved, turned, Bend, Past, CLOSE, NEWTON};
use super::cx::Cx;
use super::num::{Going, Num, Numbers, Turn};
use super::{BEST, ECO};

#[derive(Clone, Copy, Debug)]
pub struct Svf<T = f32> {
    /// `[first integrator, second, resonance]`. Eco bends the last two.
    pub bend: [Bend<T>; 3],
    pub mism: [T; 2],
    /// How much of `[lp, bp, hp]` is heard.
    pub taps: [T; 3],
    s: [T; 2],
    past: Past<3, T>,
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
}

impl<T: Num> Svf<T> {
    /// `[lp, bp, hp]`.
    #[inline(always)]
    fn solve(&self, x: T, g: T, k: T, l: &[(T, T); 3]) -> [T; 3] {
        let (one, two) = (T::all(1.0), T::all(2.0));
        let [(a1, c1), (a2, c2), (ar, cr)] = *l;
        let (g1, g2) = (g * self.mism[0], g * self.mism[1]);
        // The resonance's line folds into the damping and the input.
        let x = x + two * k * cr;
        let damp = two - two * k * ar + g2 * a2;
        let bp =
            (self.s[0] + g1 * c1 + g1 * a1 * (x - self.s[1] - g2 * c2)) / (one + g1 * a1 * damp);
        let hp = x - self.s[1] - g2 * c2 - damp * bp;
        let lp = self.s[1] + g2 * (a2 * bp + c2);
        [lp, bp, hp]
    }

    /// `k` is how much of the damping the resonance takes away: `R = 1 − k`.
    #[inline(always)]
    pub fn tick<const Q: u8>(&mut self, x: T, g: T, k: T) -> T {
        let (one, two, none) = (T::all(1.0), T::all(2.0), T::all(0.0));
        let mut l = [(one, none); 3];
        if Q == ECO {
            // The second integrator, whose input is the loudest below the
            // cutoff (it carries the whole band pass), and what holds the
            // resonance, if anything does: driven, these are within a fraction
            // of a dB of all three in every harmonic.
            l[1] = (self.bend[1].ratio(self.past.guess(1)), none);
            l[2] = (self.bend[2].ratio(self.past.guess(2)), none);
        } else {
            for (j, l) in l.iter_mut().enumerate() {
                *l = (self.bend[j].ratio(self.past.guess(j)), none);
            }
        }
        let mut y = self.solve(x, g, k, &l);
        if Q == BEST {
            let mut going = Going::all();
            for _ in 0..NEWTON {
                l[0] = self.bend[0].tangent(y[2]);
                l[1] = self.bend[1].tangent(y[1]);
                l[2] = self.bend[2].tangent(y[1]);
                let next = self.solve(x, g, k, &l);
                let step = moved(&y, &next);
                y = going.take(next, y);
                if !going.on(step, T::all(CLOSE)) {
                    break;
                }
            }
        }
        let [lp, bp, hp] = y;
        self.past.push([hp, bp, bp]);
        self.s[0] = two * bp - self.s[0];
        self.s[1] = two * lp - self.s[1];
        self.taps[0] * lp + self.taps[1] * bp + self.taps[2] * hp
    }
}

impl<T: Num> Numbers<T> for Svf<T> {
    type With<U: Num> = Svf<U>;

    #[inline(always)]
    fn turned<U: Num>(&self, by: &mut impl Turn<T, U>) -> Svf<U> {
        Svf {
            bend: turned(&self.bend, by),
            mism: by.each(&self.mism),
            taps: by.each(&self.taps),
            s: by.each(&self.s),
            past: self.past.turned(by),
        }
    }
}

impl Svf {
    pub fn response(&self, s: Cx, k: f64) -> Cx {
        let (m1, m2) = (f64::from(self.mism[0]), f64::from(self.mism[1]));
        let d = s * s + s * (2.0 * (1.0 - k) * m1) + Cx::re(m1 * m2);
        let [lp, bp, hp] = [Cx::re(m1 * m2) / d, s * m1 / d, s * s / d];
        lp * f64::from(self.taps[0]) + bp * f64::from(self.taps[1]) + hp * f64::from(self.taps[2])
    }
}
