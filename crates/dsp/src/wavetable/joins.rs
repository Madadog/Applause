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
//! be, while what is there under 15 kHz stays within a decibel. They are only
//! better at a higher rate.

use crate::parts::wide::Eight;

/// How near a join has to be for anything to be done, in samples.
pub const REACH: f32 = 2.0;

/// How much is left of the way to where nothing is done any more.
#[inline(always)]
fn far<E: Eight>(d: E) -> E {
    (E::all(REACH) - d).most(E::all(0.0))
}

/// What is left of a jump of 1, and of a corner where a wave gets steeper by 1 a
/// sample. The first is a four-point filter of the fifth degree, added up, as
/// in [`crate::synth::osc`], and the second is that added up again.
#[inline(always)]
pub fn jump_and_corner<E: Eight>(d: E) -> (E, E) {
    const C: [f32; 5] = [
        0.044_032_04,
        -0.065_390_34,
        0.121_818_31,
        -0.059_993_97,
        0.008_870_45,
    ];
    let u = far(d);
    let c = |k: usize, by: f32| E::all(C[k] / by);
    let step = c(0, 1.0) + u * (c(1, 1.0) + u * (c(2, 1.0) + u * (c(3, 1.0) + u * c(4, 1.0))));
    let corner = c(0, 4.0) + u * (c(1, 5.0) + u * (c(2, 6.0) + u * (c(3, 7.0) + u * c(4, 8.0))));
    let cube = u * u * u;
    (cube * step, cube * u * corner)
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
    let u = far(d);
    let c = |k: usize| E::all(ONE[k]) - sum * E::all(TWO[k]);
    let u2 = u * u;
    let low = c(0) + u * c(1);
    let high = (c(2) + u * c(3)) + u2 * E::all(ONE[4]);
    u2 * u * (low + u2 * high)
}

/// Where a sine begins from nothing, `w` radians a sample fast: what is to be
/// added is this times `w`.
#[inline(always)]
pub fn begins<E: Eight>(d: E, w: E) -> E {
    const ONE: [f32; 4] = [0.032_942_55, -0.140_608_64, 0.105_096_45, -0.019_853_17];
    const THREE: [f32; 3] = [0.024_023_14, -0.028_093_855, 0.007_607_833];
    let u = far(d);
    let q = w * w;
    let c = |k: usize| E::all(ONE[k]) - q * E::all(THREE[k]);
    let u2 = u * u;
    u2 * u * ((c(0) + u * c(1)) + u2 * (c(2) + u * E::all(ONE[3])))
}
