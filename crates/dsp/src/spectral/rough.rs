//! **Sums done often enough to be worth doing roughly**: a sine, a power of two
//! and a logarithm, each a handful of multiplications with no branch the
//! compiler cannot turn into a select, so a loop of them goes four or eight at
//! a time. None is out by more than a few parts in ten million, which is far
//! under anything the frames are accurate to.

/// One and a half times two to the 23rd: added to a float under two to the
/// 22nd and taken away again, it leaves the nearest whole number, in two
/// instructions any x86-64 has, where `round` and `floor` are calls into the
/// C library that no loop can do four of at once.
const WHOLE: f32 = 12_582_912.0;

/// `x` to the nearest whole number, for `x` under four million either way.
#[inline]
pub fn round(x: f32) -> f32 {
    (x + WHOLE) - WHOLE
}

/// The whole number at or below `x`, under four million either way.
#[inline]
pub fn floor(x: f32) -> f32 {
    let r = round(x);
    if r > x {
        r - 1.0
    } else {
        r
    }
}

/// What is left of `x` over a whole number, from 0 to 1.
#[inline]
pub fn fract(x: f32) -> f32 {
    x - floor(x)
}

/// The sine of `x` turns, for `x` under four million turns either way.
#[inline]
pub fn sin_turns(x: f32) -> f32 {
    // Into a half turn either side of nothing, then folded into a quarter.
    let x = x - round(x);
    let half = 0.5f32.copysign(x);
    let x = if x.abs() > 0.25 { half - x } else { x };
    let z = x * std::f32::consts::TAU;
    let z2 = z * z;
    // Taylor to the eleventh power: the next term is 6e-8 at a quarter turn.
    let p = 1.0 / 39_916_800.0;
    let p = p * -z2 + 1.0 / 362_880.0;
    let p = p * z2 - 1.0 / 5040.0;
    let p = p * z2 + 1.0 / 120.0;
    let p = p * z2 - 1.0 / 6.0;
    let p = p * z2 + 1.0;
    z * p
}

/// The cosine of `x` turns.
#[inline]
pub fn cos_turns(x: f32) -> f32 {
    sin_turns(x + 0.25)
}

/// Two to the `x`, for `x` from −120 to 120; three parts in ten million.
#[inline]
pub fn exp2(x: f32) -> f32 {
    let x = x.clamp(-120.0, 120.0);
    let whole = floor(x);
    // 2^f for f in [0, 1) is √2 e^u with |u| under a third: Taylor to the
    // sixth power, whose next term is a ten-millionth.
    let u = (x - whole - 0.5) * std::f32::consts::LN_2;
    let p = 1.0 / 720.0f32;
    let p = p * u + 1.0 / 120.0;
    let p = p * u + 1.0 / 24.0;
    let p = p * u + 1.0 / 6.0;
    let p = p * u + 0.5;
    let p = p * u + 1.0;
    let p = p * u + 1.0;
    f32::from_bits(((whole as i32 + 127) << 23) as u32) * p * std::f32::consts::SQRT_2
}

/// The logarithm to base two of `x`, which must be over nothing.
#[inline]
pub fn log2(x: f32) -> f32 {
    let bits = x.to_bits();
    let e = ((bits >> 23) & 0xff) as i32 - 127;
    // The mantissa, as a number from 1 to 2, and then about 1 for the series.
    let m = f32::from_bits((bits & 0x007f_ffff) | 0x3f80_0000);
    let (m, e) = match m > std::f32::consts::SQRT_2 {
        true => (m * 0.5, e + 1),
        false => (m, e),
    };
    // ln(m) = 2 atanh(t), t = (m − 1)/(m + 1), |t| < 0.172.
    let t = (m - 1.0) / (m + 1.0);
    let t2 = t * t;
    let p = 2.0 / 9.0f32;
    let p = p * t2 + 2.0 / 7.0;
    let p = p * t2 + 2.0 / 5.0;
    let p = p * t2 + 2.0 / 3.0;
    let p = p * t2 + 2.0;
    e as f32 + t * p * std::f32::consts::LOG2_E
}

/// A number from 0 to 1 out of any other: the same one every time.
#[inline]
pub fn chance(seed: u32) -> f32 {
    let mut x = seed.wrapping_mul(0x9e37_79b9) ^ 0x85eb_ca6b;
    x ^= x >> 15;
    x = x.wrapping_mul(0x2c1b_3c6d);
    x ^= x >> 12;
    x = x.wrapping_mul(0x297a_2d39);
    x ^= x >> 15;
    (x >> 8) as f32 / (1u32 << 24) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rough_ones_are_close_to_the_real_ones() {
        let mut worst = [0.0f64; 4];
        for k in -40_000i32..40_000 {
            let x = k as f32 / 7919.0;
            let s = f64::from(sin_turns(x)) - (f64::from(x) * std::f64::consts::TAU).sin();
            let c = f64::from(cos_turns(x)) - (f64::from(x) * std::f64::consts::TAU).cos();
            let e = (f64::from(exp2(x)) / 2f64.powf(f64::from(x)) - 1.0).abs();
            let y = (k.unsigned_abs() as f32 + 0.5) / 97.0;
            let l = f64::from(log2(y)) - f64::from(y).log2();
            for (w, v) in worst.iter_mut().zip([s, c, e, l]) {
                *w = w.max(v.abs());
            }
        }
        // The cosine is a quarter turn on, which a float of five turns holds
        // to some 5e-7 of a turn.
        assert!(worst[0] < 1e-6 && worst[1] < 4e-6, "{worst:?}");
        assert!(worst[2] < 1e-6 && worst[3] < 1e-6, "{worst:?}");
        for x in [-3.5f32, -2.0, -0.25, 0.0, 0.49, 0.5, 1.0, 7.75, 1e5 + 0.5] {
            assert_eq!(floor(x), x.floor(), "{x}");
            assert_eq!(fract(x), x - x.floor(), "{x}");
        }
        let fair = (0..10_000).map(chance).sum::<f32>() / 10_000.0;
        assert!((fair - 0.5).abs() < 0.02, "{fair}");
    }
}
