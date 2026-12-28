//! **Joins**: where one stretch of a wave ends and the next begins.
//!
//! A wave that is bent is made of stretches, each of them smooth, that meet at
//! places known beforehand. Inside a stretch there is nothing that could fold
//! back: a sine that is gone round faster is a sine. What folds back is the
//! joins, where the wave jumps, or has a corner, or bends more sharply on one
//! side than on the other. A perfect filter would spread each of them over a few
//! samples, and what it would add to the bare wave there does not depend on the
//! wave, only on how far away the join is and on how much changes at it. So the
//! wave is worked out bare, and that is added: nothing further than two samples
//! from a join, and a polynomial nearer to it.
//!
//! All of these take the distance `d` in samples and give what is to be added
//! *before* a join. What is to be added after it is the same for a corner, and
//! the other way up for a jump and for a change of how sharply the wave bends.
//!
//! The polynomials are the best there are of their length, by least squares on
//! their spectra: of what folds back to under 15 kHz at 48 kHz as little as can
//! be, while what is there under 15 kHz stays as loud as it was, within a decibel.
//! Only a jump, which has the most to fold back, loses more than that at the top:
//! 3 dB at 10 kHz and 6 dB at 15 kHz at the song's own rate, and a quarter of it
//! at twice that. All of them are better at a higher rate.

use crate::parts::wide::Eight;

/// How near a join has to be for anything to be done, in samples.
pub const REACH: f32 = 2.0;

/// `x` before a join, and the other way up after it: `from` is how far after.
#[inline(always)]
pub fn side<E: Eight>(x: E, from: E) -> E {
    x.or(E::all(0.0) - x, from, E::all(0.0))
}

/// How much is left of the way to where nothing is done any more.
#[inline(always)]
fn far<E: Eight>(d: E) -> E {
    (E::all(REACH) - d).most(E::all(0.0))
}

/// The polynomial from the third power of `u` to the seventh.
#[inline(always)]
fn from_the_third<E: Eight>(u: E, c: [E; 5]) -> E {
    let [a, b, c, d, e] = c;
    let u2 = u * u;
    u2 * u * ((a + u * b) + u2 * ((c + u * d) + u2 * e))
}

/// What is left of a jump of 1: a four-point filter of the fifth degree, added
/// up, as in [`crate::synth::osc`]. It leaves nothing to fold back, and takes a
/// little off the top instead.
#[inline(always)]
pub fn jump<E: Eight>(d: E) -> E {
    let c = [
        E::all(0.044_032_04),
        E::all(-0.065_390_34),
        E::all(0.121_818_31),
        E::all(-0.059_993_97),
        E::all(0.008_870_45),
    ];
    from_the_third(far(d), c)
}

/// And of a corner, where a wave gets steeper by 1 a sample.
#[inline(always)]
pub fn corner<E: Eight>(d: E) -> E {
    let c = [
        E::all(-0.032_474_99),
        E::all(-0.032_731_03),
        E::all(0.029_456_84),
        E::all(0.006_161_09),
        E::all(-0.003_588_62),
    ];
    from_the_third(far(d), c)
}

/// Where a cosine at its top that goes round with one speed goes on with
/// another: `sum` is the squares of both speeds, in radians a sample, added up.
/// What comes out is to be taken times the square of the first less that of the
/// second.
///
/// At its top a cosine is level, so there is neither a jump nor a corner, only
/// a change in how sharply it bends (the first polynomial) and in how sharply
/// that bends (the second). That is enough for up to two thirds of a half turn
/// in a sample.
#[inline(always)]
pub fn tops<E: Eight>(d: E, sum: E) -> E {
    const ONE: [f32; 5] = [
        -0.000_330_030_6,
        0.016_147_112,
        -0.037_667_9,
        0.022_194_732,
        -0.003_680_449_5,
    ];
    const TWO: [f32; 4] = [
        0.003_777_354_5,
        0.002_004_922_9,
        -0.003_983_731_7,
        0.001_017_428_1,
    ];
    let c = [
        E::all(ONE[0]) - sum * E::all(TWO[0]),
        E::all(ONE[1]) - sum * E::all(TWO[1]),
        E::all(ONE[2]) - sum * E::all(TWO[2]),
        E::all(ONE[3]) - sum * E::all(TWO[3]),
        E::all(ONE[4]),
    ];
    from_the_third(far(d), c)
}

/// Where a wave bends more sharply on one side than on the other, by 1 a sample
/// a sample.
#[inline(always)]
pub fn turned<E: Eight>(d: E) -> E {
    tops(d, E::all(0.0))
}

/// Where a sine begins from nothing, `w` radians a sample fast: what is to be
/// added is this times `w`.
#[inline(always)]
pub fn begins<E: Eight>(d: E, w: E) -> E {
    const ONE: [f32; 4] = [0.032_942_55, -0.140_608_64, 0.105_096_45, -0.019_853_17];
    const THREE: [f32; 3] = [0.024_023_14, -0.028_093_855, 0.007_607_833];
    let q = w * w;
    let c = [
        E::all(ONE[0]) - q * E::all(THREE[0]),
        E::all(ONE[1]) - q * E::all(THREE[1]),
        E::all(ONE[2]) - q * E::all(THREE[2]),
        E::all(ONE[3]),
        E::all(0.0),
    ];
    from_the_third(far(d), c)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parts::wide::Loops;

    fn one(f: impl Fn(Loops) -> Loops, x: f32) -> f64 {
        f64::from(f(Loops::all(x)).each()[0])
    }

    /// Mended, a wave has the same height, the same slope and the same bend on
    /// both sides of a join: each side is given half of what changes.
    #[test]
    fn both_sides_of_a_join_meet() {
        assert!((one(jump, 0.0) - 0.5).abs() < 1e-3);
        let h = 0.02;
        let steep = (one(corner, h) - one(corner, 0.0)) / f64::from(h);
        assert!((steep + 0.5).abs() < 0.03, "{steep}");
        assert!(one(turned, 0.0).abs() < 2e-3);
        let bends =
            (one(turned, 2.0 * h) - 2.0 * one(turned, h) + one(turned, 0.0)) / f64::from(h * h);
        assert!((bends - 0.5).abs() < 0.15, "{bends}");
    }

    /// Nor is there a step where they begin, and nothing at all past that.
    #[test]
    fn nothing_is_done_further_than_that() {
        for f in [
            jump::<Loops>,
            corner,
            turned,
            |d| tops(d, Loops::all(4.0)),
            |d| begins(d, Loops::all(1.0)),
        ] {
            assert!(one(f, 1.99).abs() < 1e-6);
            assert_eq!(one(f, 2.0), 0.0);
            assert_eq!(one(f, 1e9), 0.0);
        }
    }
}
