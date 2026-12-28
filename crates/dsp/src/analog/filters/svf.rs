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

use super::curves::{begin, charge, line, lines, rest_of, rest_tangent, tangent, turned, Bend};
use super::cx::Cx;
use super::num::{Num, Numbers, Turn};
use super::{is_none, BEST, ECO, STRAIGHT};
use crate::parts::circuit::{Charge, Line, Middle, Share, Tangent};

#[derive(Clone, Copy, Debug)]
pub struct Svf<T = f32> {
    /// `[first integrator, second, resonance]`. Eco bends the last two.
    pub bend: [Bend<T>; 3],
    pub mism: [T; 2],
    /// How much of `[lp, bp, hp]` is heard.
    pub taps: [T; 3],
    sound: Middle<T>,
    feeds: Tangent<T>,
    /// Band and low.
    held: Charge<2, T>,
    line: [Line<T>; 3],
}

impl Svf {
    pub fn new() -> Self {
        Self {
            bend: [Bend::LINE; 3],
            mism: [1.0; 2],
            taps: [1.0, 0.0, 0.0],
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

impl<T: Num> Svf<T> {
    /// See [`Circuit::remembered`](super::Circuit::remembered).
    #[inline(always)]
    pub fn remembered(&mut self, by: &mut impl Turn<T, T>) {
        self.held = charge(&self.held, by);
        self.sound = Middle(by.one(self.sound.0));
        rest_tangent(&mut self.feeds, by);
        rest_of(&mut self.line, by);
    }

    /// One sample, `g` and `k` being those half way through it. `k` is how much
    /// of the damping the resonance takes away: `R = 1 − k`.
    #[inline(always)]
    pub fn tick<const Q: u8>(&mut self, x: T, g: T, k: T) -> T {
        let (one, two) = (T::all(1.0), T::all(2.0));
        let mut shares = [(one, one); 3];
        let (mut g1, mut g2) = (g * self.mism[0], g * self.mism[1]);
        // The resonance, less what the part that holds it takes.
        let mut kept = k;
        if Q != STRAIGHT {
            let given = self.bend[2].goes_by(self.feeds);
            let coming = self.held.coming();
            shares = self.shares::<Q>(x, k, coming, given);
            if Q != ECO {
                self.feeds = self.bend[2].tangent(coming[0], shares[2]);
            }
            let [(p1, q1), (p2, q2), (pr, qr)] = lines(&mut self.line, &shares);
            (g1, g2) = (g1 * p1 / q1, g2 * p2 / q2);
            kept = k * pr / qr;
        }
        let mid = self.sound.of(x);
        let [bp, lp] = self.held.now;
        let damp = two - two * kept;
        let bp = (bp + g1 * (mid - lp)) / (one + g1 * (damp + g2));
        let [bp, lp] = self.held.settle([bp, lp + g2 * bp]);
        if Q == BEST {
            shares = self.shares::<Q>(x, k, [bp, lp], None);
            begin(&mut self.line, &shares);
        }
        // The high pass is no capacitor: it is what the two leave of the sound.
        let out = self.taps[0] * lp + self.taps[1] * bp;
        if is_none(self.taps[2]) {
            return out;
        }
        let held = self.bend[2].through(shares[2], bp);
        out + self.taps[2] * (x - damped(k, bp, held) - lp)
    }

    /// How much each part lets through with `bp` and `lp` in the capacitors. What
    /// the one that holds the resonance lets through is wanted by the first
    /// integrator's: `given`, or waited for.
    #[inline(always)]
    fn shares<const Q: u8>(
        &self,
        x: T,
        k: T,
        [bp, lp]: [T; 2],
        given: Option<Tangent<T>>,
    ) -> [Share<T>; 3] {
        let one = T::all(1.0);
        let mut shares = [(one, one); 3];
        shares[1] = self.bend[1].share(bp);
        shares[2] = self.bend[2].share(bp);
        // Eco lets the first integrator be: the second, whose input is the
        // loudest below the cutoff (it carries the whole band pass), and what
        // holds the resonance, if anything does, are within a fraction of a dB
        // of all three in every harmonic.
        if Q != ECO {
            let held = match given {
                Some(tangent) => tangent.of(bp),
                None => self.bend[2].through(shares[2], bp),
            };
            shares[0] = self.bend[0].share(x - damped(k, bp, held) - lp);
        }
        shares
    }
}

/// What the damping takes from the sound, where the part that holds the
/// resonance makes `held` of the band.
#[inline(always)]
fn damped<T: Num>(k: T, bp: T, held: T) -> T {
    T::all(2.0) * (bp - k * held)
}

impl<T: Num> Numbers<T> for Svf<T> {
    type With<U: Num> = Svf<U>;

    #[inline(always)]
    fn turned<U: Num>(&self, by: &mut impl Turn<T, U>) -> Svf<U> {
        Svf {
            bend: turned(&self.bend, by),
            mism: by.each(&self.mism),
            taps: by.each(&self.taps),
            sound: Middle(by.one(self.sound.0)),
            feeds: tangent(&self.feeds, by),
            held: charge(&self.held, by),
            line: line(&self.line, by),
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
