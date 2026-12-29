//! **Exponentials, logarithms, sines and tangents that a loop can do several of
//! at once.** Those of the C library are calls, one at a time, and where every
//! sample needs one they were a third of what an effect cost. These are plain
//! sums without a branch, which a compiler lays side by side: those of an `f64`
//! right to within 2 parts in 10¹⁴, those of an `f32` to 5 in 10 million (the
//! tangent of nearly a quarter of a turn to 2 in a million).

use std::f64::consts::{LN_2, LOG2_E};

/// Added to an `f64` and taken away again it leaves the nearest whole number.
const WHOLE: f64 = 6_755_399_441_055_744.0;

/// `e` to the `x`, for `x` within 700 either way.
#[inline(always)]
pub(super) fn exp(x: f64) -> f64 {
    let up = x * LOG2_E + WHOLE;
    let n = up - WHOLE;
    // ln 2 in two parts, for what is left to be exact.
    let r = (x - n * 0.693_147_180_369_123_8) - n * 1.908_214_929_270_587_7e-10;
    // The first of the series, which this near nothing (0.35) are enough.
    let mut y = 1.0 / 6_227_020_800.0;
    for of in [
        1.0 / 479_001_600.0,
        1.0 / 39_916_800.0,
        1.0 / 3_628_800.0,
        1.0 / 362_880.0,
        1.0 / 40_320.0,
        1.0 / 5_040.0,
        1.0 / 720.0,
        1.0 / 120.0,
        1.0 / 24.0,
        1.0 / 6.0,
        0.5,
        1.0,
        1.0,
    ] {
        y = y * r + of;
    }
    // The low bits of `up` are `n`: into the place of the exponent.
    y * f64::from_bits(up.to_bits().wrapping_add(1023) << 52)
}

/// The natural logarithm of `x`, for any that is over nothing and not a
/// denormal.
#[inline(always)]
pub(super) fn ln(x: f64) -> f64 {
    // Into 0.7 to 1.4 times a power of two.
    const HALF_ROOT: u64 = 0x3fe6_a09e_667f_3bcd;
    let up = x.to_bits().wrapping_sub(HALF_ROOT);
    // The exponent as a number, by way of the bits of a large one, and with 1024
    // to it so that it is never under nothing.
    let n = f64::from_bits((up.wrapping_add(1024 << 52) >> 52) | 0x4330_0000_0000_0000)
        - (4_503_599_627_370_496.0 + 1024.0);
    let m = f64::from_bits((up & 0x000f_ffff_ffff_ffff).wrapping_add(HALF_ROOT));
    let s = (m - 1.0) / (m + 1.0);
    let s2 = s * s;
    let mut y = 1.0 / 21.0;
    for of in [
        1.0 / 19.0,
        1.0 / 17.0,
        1.0 / 15.0,
        1.0 / 13.0,
        1.0 / 11.0,
        1.0 / 9.0,
        1.0 / 7.0,
        1.0 / 5.0,
        1.0 / 3.0,
        1.0,
    ] {
        y = y * s2 + of;
    }
    n * LN_2 + 2.0 * s * y
}

/// The sine of `x`, for `x` within a quarter of a turn either way.
#[inline(always)]
fn near_sin(x: f32) -> f32 {
    let x2 = x * x;
    let mut y = 1.605_904_4e-10;
    for of in [
        -2.505_210_8e-8,
        2.755_732e-6,
        -1.984_127e-4,
        8.333_333_5e-3,
        -0.166_666_67,
    ] {
        y = y * x2 + of;
    }
    x + x * x2 * y
}

/// The cosine of `turns` whole turns, under four million either way.
#[inline(always)]
pub(super) fn cos_turns(turns: f32) -> f32 {
    let part = turns - crate::parts::whole::round(turns);
    let s = near_sin(std::f32::consts::PI * part);
    1.0 - 2.0 * s * s
}

/// The tangent of `x`, from nothing up to just under a quarter of a turn.
#[inline(always)]
pub(super) fn tan(x: f32) -> f32 {
    // From that of the half, which is never near where it runs away.
    let h = 0.5 * x;
    let s = near_sin(h);
    let c = (1.0 - s * s).sqrt();
    2.0 * s * c / (1.0 - 2.0 * s * s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn they_are_the_real_ones() {
        for k in -200_000..200_000 {
            let x = f64::from(k) * 0.003_1;
            let off = (exp(x) / x.exp() - 1.0).abs();
            assert!(off < 2e-14, "exp {x}: {off:e}");
            let of = x.exp();
            let off = (ln(of) - of.ln()).abs();
            assert!(off < 1e-15 * (10.0 + x.abs()), "ln {of}: {off:e}");
            let near = 1.0 + f64::from(k) * 1e-6;
            assert!((ln(near) - near.ln()).abs() < 1e-15, "ln {near}");
            let turns = k as f32 * 2.3e-5;
            let want = (std::f64::consts::TAU * f64::from(turns)).cos();
            assert!((f64::from(cos_turns(turns)) - want).abs() < 5e-7, "{turns}");
        }
        for k in 0..150_000 {
            let x = k as f32 * 1e-5;
            let want = f64::from(x).tan();
            let off = (f64::from(tan(x)) - want).abs();
            assert!(off <= 2e-6 * want, "tan {x}: {off:e} of {want}");
        }
    }
}
