//! **Whole numbers without a call**: rounding, for numbers as small as phases
//! and places are, that a loop can do several of at once.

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn they_are_the_real_ones() {
        let odd = [-0.25f32, -1e-9, 0.0, 1e-9, 0.49, 0.5, 1e5 + 0.5, -4e6, 4e6];
        let many = (-40_000..40_000).map(|k| k as f32 / 256.0 + k as f32 * 1e-5);
        for x in odd.into_iter().chain(many) {
            assert_eq!(floor(x), x.floor(), "{x}");
            assert_eq!(fract(x), x - x.floor(), "{x}");
        }
    }
}
