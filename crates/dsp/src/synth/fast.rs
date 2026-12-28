//! **Sums done often enough to be worth doing roughly**: none is out by more
//! than anybody could hear, and each is a handful of multiplications, so that
//! the compiler can do four at once.

pub(crate) use super::wave::sin_pi;
use crate::parts::wide::whole;

/// Two to the `x`, to about three parts in a million (a two-hundredth of a
/// cent), for anything between −100 and 100.
#[inline]
pub(crate) fn exp2(x: f32) -> f32 {
    let x = x.clamp(-100.0, 100.0);
    let whole = whole(x + 1024.5) - 1024;
    let part = x - whole as f32;
    let y = 1.0
        + part
            * (std::f32::consts::LN_2
                + part
                    * (0.240_226_5 + part * (0.055_504_1 + part * (0.009_618 + part * 0.001_333))));
    y * f32::from_bits(((whole + 127) as u32) << 23)
}

/// The tangent of `x`, from 0 to just under a quarter of a turn (1.55).
#[inline]
pub(crate) fn tan(x: f32) -> f32 {
    let q = x * x;
    x * (945.0 + q * (-105.0 + q)) / (945.0 + q * (-420.0 + 15.0 * q))
}

/// A soft limit: `x` while it is small, never past 1, with no corner where it
/// gets there.
#[inline]
pub(crate) fn soft(x: f32) -> f32 {
    let x = if x > 3.0 { 3.0 } else { x };
    let x = if x < -3.0 { -3.0 } else { x };
    let q = x * x;
    x * (27.0 + q) / (27.0 + 9.0 * q)
}

/// A number from −1 to 1 out of any other: the same one every time.
pub(crate) fn chance(seed: u32) -> f32 {
    let mut x = seed.wrapping_mul(0x9e37_79b9) ^ 0x5bd1_e995;
    x = (x ^ (x >> 16)).wrapping_mul(0x85eb_ca6b);
    x = (x ^ (x >> 13)).wrapping_mul(0xc2b2_ae35);
    (x ^ (x >> 16)) as f32 / u32::MAX as f32 * 2.0 - 1.0
}

pub(super) use four::Four;

/// Four numbers, done alike. A loop over four would be the same, and mostly the
/// compiler sees it; where each step waits for the last, as in a filter, it
/// does not, so there it is said outright. Every x86-64 has these.
#[cfg(target_arch = "x86_64")]
mod four {
    use std::arch::x86_64::*;

    /// SAFETY, for every use of it: these are sums on values, with no pointers
    /// in them, and need only SSE, which is part of x86-64 itself.
    macro_rules! sse {
        ($e:expr) => {
            unsafe { $e }
        };
    }

    #[derive(Clone, Copy, Debug)]
    pub(in crate::synth) struct Four(__m128);

    impl Four {
        #[inline]
        pub(in crate::synth) fn all(x: f32) -> Self {
            Self(sse!(_mm_set1_ps(x)))
        }
        #[inline]
        pub(in crate::synth) fn of([a, b, c, d]: [f32; 4]) -> Self {
            Self(sse!(_mm_setr_ps(a, b, c, d)))
        }
        #[inline]
        pub(in crate::synth) fn each(self) -> [f32; 4] {
            let x = self.0;
            sse!({
                let high = _mm_movehl_ps(x, x);
                [
                    _mm_cvtss_f32(x),
                    _mm_cvtss_f32(_mm_shuffle_ps::<1>(x, x)),
                    _mm_cvtss_f32(high),
                    _mm_cvtss_f32(_mm_shuffle_ps::<1>(high, high)),
                ]
            })
        }
        /// No further than `most` either way.
        #[inline]
        pub(in crate::synth) fn within(self, most: f32) -> Self {
            Self(sse!({
                let x = _mm_min_ps(self.0, _mm_set1_ps(most));
                _mm_max_ps(x, _mm_set1_ps(-most))
            }))
        }
        /// No less than `least` and no more than `most`.
        #[inline]
        pub(in crate::synth) fn between(self, least: f32, most: f32) -> Self {
            Self(sse!({
                let x = _mm_min_ps(self.0, _mm_set1_ps(most));
                _mm_max_ps(x, _mm_set1_ps(least))
            }))
        }
    }

    macro_rules! both {
        ($($trait:ident $name:ident $op:ident),*) => {$(
            impl std::ops::$trait for Four {
                type Output = Self;
                #[inline]
                fn $name(self, o: Self) -> Self {
                    Self(sse!($op(self.0, o.0)))
                }
            }
        )*};
    }
    both!(Add add _mm_add_ps, Sub sub _mm_sub_ps, Mul mul _mm_mul_ps, Div div _mm_div_ps);
}

#[cfg(not(target_arch = "x86_64"))]
mod four {
    #[derive(Clone, Copy, Debug)]
    pub(in crate::synth) struct Four([f32; 4]);

    impl Four {
        #[inline]
        pub(in crate::synth) fn all(x: f32) -> Self {
            Self([x; 4])
        }
        #[inline]
        pub(in crate::synth) fn of(x: [f32; 4]) -> Self {
            Self(x)
        }
        #[inline]
        pub(in crate::synth) fn each(self) -> [f32; 4] {
            self.0
        }
        #[inline]
        pub(in crate::synth) fn within(self, most: f32) -> Self {
            Self(self.0.map(|x| x.min(most).max(-most)))
        }
        #[inline]
        pub(in crate::synth) fn between(self, least: f32, most: f32) -> Self {
            Self(self.0.map(|x| x.min(most).max(least)))
        }
    }

    macro_rules! both {
        ($($trait:ident $name:ident $op:tt),*) => {$(
            impl std::ops::$trait for Four {
                type Output = Self;
                #[inline]
                fn $name(self, o: Self) -> Self {
                    let (a, b) = (self.0, o.0);
                    Self([a[0] $op b[0], a[1] $op b[1], a[2] $op b[2], a[3] $op b[3]])
                }
            }
        )*};
    }
    both!(Add add +, Sub sub -, Mul mul *, Div div /);
}

impl Default for Four {
    fn default() -> Self {
        Self::all(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn they_are_near_enough() {
        for k in -800..800 {
            let x = k as f32 * 0.021;
            assert!(
                (exp2(x) / x.exp2() - 1.0).abs() < 4e-6,
                "2^{x}: {}",
                exp2(x)
            );
            let x = k as f32 / 800.0;
            let sine = (x * std::f32::consts::PI).sin();
            assert!((sin_pi(x) - sine).abs() < 2e-6, "sin {x}: {}", sin_pi(x));
        }
        for k in 1..154 {
            let x = k as f32 * 0.01;
            assert!((tan(x) / x.tan() - 1.0).abs() < 4e-3, "tan {x}: {}", tan(x));
        }
        assert_eq!(soft(3.0), 1.0);
        assert_eq!(soft(-50.0), -1.0);
        assert!((soft(0.1) - 0.1f32.tanh()).abs() < 1e-4);
    }
}
