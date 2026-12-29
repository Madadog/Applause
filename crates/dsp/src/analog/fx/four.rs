//! **Four side by side**: the two sides of a sound, or the lines of a chorus, each
//! through a filter of its own that is made alike.
//!
//! In a filter each sample waits for the last, so there is nothing to do eight of at
//! once along the sound. There is across it. A loop over four would be the same, but
//! where each step waits for the one before the compiler does not see it, so it is
//! said outright. Every x86-64 has these.

use super::parts::{Noise, QUIET};
use std::f32::consts::PI;

pub(super) use lanes::{Four, Noises};

#[cfg(target_arch = "x86_64")]
mod lanes {
    use super::{Noise, QUIET};
    use std::arch::x86_64::*;

    /// SAFETY, for every use of it: these are sums on values, with no pointers in
    /// them, and need only SSE2, which is part of x86-64 itself.
    macro_rules! sse {
        ($e:expr) => {
            unsafe { $e }
        };
    }

    #[derive(Clone, Copy, Debug)]
    pub(in crate::analog::fx) struct Four(__m128);

    impl Four {
        #[inline(always)]
        pub(in crate::analog::fx) fn all(x: f32) -> Self {
            Self(sse!(_mm_set1_ps(x)))
        }
        #[inline(always)]
        pub(in crate::analog::fx) fn of([a, b, c, d]: [f32; 4]) -> Self {
            Self(sse!(_mm_setr_ps(a, b, c, d)))
        }
        #[inline(always)]
        pub(in crate::analog::fx) fn each(self) -> [f32; 4] {
            // SAFETY: both are four `f32`s and nothing else.
            unsafe { std::mem::transmute(self.0) }
        }
        #[inline(always)]
        pub(in crate::analog::fx) fn abs(self) -> Self {
            Self(sse!(_mm_andnot_ps(_mm_set1_ps(-0.0), self.0)))
        }
        #[inline(always)]
        pub(in crate::analog::fx) fn sqrt(self) -> Self {
            Self(sse!(_mm_sqrt_ps(self.0)))
        }
        #[inline(always)]
        pub(in crate::analog::fx) fn least(self, o: f32) -> Self {
            Self(sse!(_mm_min_ps(self.0, _mm_set1_ps(o))))
        }
        #[inline(always)]
        pub(in crate::analog::fx) fn most(self, o: f32) -> Self {
            Self(sse!(_mm_max_ps(self.0, _mm_set1_ps(o))))
        }
        /// This, which is not under nothing, with the sign of `o`.
        #[inline(always)]
        pub(in crate::analog::fx) fn signed(self, o: Self) -> Self {
            Self(sse!(_mm_or_ps(self.0, _mm_and_ps(_mm_set1_ps(-0.0), o.0))))
        }
        /// This where `a < b`, and `no` where not.
        #[inline(always)]
        pub(in crate::analog::fx) fn or(self, no: Self, a: Self, b: Self) -> Self {
            Self(sse!({
                let yes = _mm_cmplt_ps(a.0, b.0);
                _mm_or_ps(_mm_and_ps(yes, self.0), _mm_andnot_ps(yes, no.0))
            }))
        }
        #[inline(always)]
        pub(in crate::analog::fx) fn any_less(self, o: Self) -> bool {
            sse!(_mm_movemask_ps(_mm_cmplt_ps(self.0, o.0))) != 0
        }
        /// As [`flush`](super::super::parts::flush).
        #[inline(always)]
        pub(in crate::analog::fx) fn flush(self) -> Self {
            Self(sse!({
                let quiet = _mm_cmplt_ps(self.abs().0, _mm_set1_ps(QUIET));
                _mm_andnot_ps(quiet, self.0)
            }))
        }
    }

    macro_rules! both {
        ($($trait:ident $name:ident $op:ident),*) => {$(
            impl std::ops::$trait for Four {
                type Output = Self;
                #[inline(always)]
                fn $name(self, o: Self) -> Self {
                    Self(sse!($op(self.0, o.0)))
                }
            }
        )*};
    }
    both!(Add add _mm_add_ps, Sub sub _mm_sub_ps, Mul mul _mm_mul_ps, Div div _mm_div_ps);

    /// Four [`Noise`]s.
    #[derive(Clone, Copy, Debug)]
    pub(in crate::analog::fx) struct Noises(__m128i);

    impl Noises {
        pub(in crate::analog::fx) fn new(each: [Noise; 4]) -> Self {
            let [a, b, c, d] = each.map(|n| n.0 as i32);
            Self(sse!(_mm_setr_epi32(a, b, c, d)))
        }
        #[inline(always)]
        pub(in crate::analog::fx) fn next(&mut self) -> Four {
            Four(sse!({
                let x = self.0;
                let x = _mm_xor_si128(x, _mm_slli_epi32::<13>(x));
                let x = _mm_xor_si128(x, _mm_srli_epi32::<17>(x));
                let x = _mm_xor_si128(x, _mm_slli_epi32::<5>(x));
                self.0 = x;
                _mm_mul_ps(_mm_cvtepi32_ps(x), _mm_set1_ps(1.0 / 2_147_483_648.0))
            }))
        }
    }
}

#[cfg(not(target_arch = "x86_64"))]
mod lanes {
    use super::super::parts::flush;
    use super::Noise;
    use std::array::from_fn;

    #[derive(Clone, Copy, Debug)]
    pub(in crate::analog::fx) struct Four([f32; 4]);

    impl Four {
        #[inline(always)]
        pub(in crate::analog::fx) fn all(x: f32) -> Self {
            Self([x; 4])
        }
        #[inline(always)]
        pub(in crate::analog::fx) fn of(x: [f32; 4]) -> Self {
            Self(x)
        }
        #[inline(always)]
        pub(in crate::analog::fx) fn each(self) -> [f32; 4] {
            self.0
        }
        #[inline(always)]
        pub(in crate::analog::fx) fn abs(self) -> Self {
            Self(self.0.map(f32::abs))
        }
        #[inline(always)]
        pub(in crate::analog::fx) fn sqrt(self) -> Self {
            Self(self.0.map(f32::sqrt))
        }
        #[inline(always)]
        pub(in crate::analog::fx) fn least(self, o: f32) -> Self {
            Self(self.0.map(|x| if x < o { x } else { o }))
        }
        #[inline(always)]
        pub(in crate::analog::fx) fn most(self, o: f32) -> Self {
            Self(self.0.map(|x| if x > o { x } else { o }))
        }
        #[inline(always)]
        pub(in crate::analog::fx) fn signed(self, o: Self) -> Self {
            Self(from_fn(|k| self.0[k].copysign(o.0[k])))
        }
        #[inline(always)]
        pub(in crate::analog::fx) fn or(self, no: Self, a: Self, b: Self) -> Self {
            Self(from_fn(|k| match a.0[k] < b.0[k] {
                true => self.0[k],
                false => no.0[k],
            }))
        }
        #[inline(always)]
        pub(in crate::analog::fx) fn any_less(self, o: Self) -> bool {
            (0..4).any(|k| self.0[k] < o.0[k])
        }
        #[inline(always)]
        pub(in crate::analog::fx) fn flush(self) -> Self {
            Self(self.0.map(flush))
        }
    }

    macro_rules! both {
        ($($trait:ident $name:ident $op:tt),*) => {$(
            impl std::ops::$trait for Four {
                type Output = Self;
                #[inline(always)]
                fn $name(self, o: Self) -> Self {
                    Self(from_fn(|k| self.0[k] $op o.0[k]))
                }
            }
        )*};
    }
    both!(Add add +, Sub sub -, Mul mul *, Div div /);

    #[derive(Clone, Copy, Debug)]
    pub(in crate::analog::fx) struct Noises([Noise; 4]);

    impl Noises {
        pub(in crate::analog::fx) fn new(each: [Noise; 4]) -> Self {
            Self(each)
        }
        #[inline(always)]
        pub(in crate::analog::fx) fn next(&mut self) -> Four {
            Four(from_fn(|k| self.0[k].next()))
        }
    }
}

impl Default for Four {
    fn default() -> Self {
        Self::all(0.0)
    }
}

impl Noises {
    /// As [`Noise::hiss`].
    #[inline(always)]
    pub(super) fn hiss(&mut self) -> Four {
        (self.next() + self.next()) * Four::all(0.707)
    }
}

impl Four {
    /// As [`rail`](super::parts::rail).
    #[inline(always)]
    pub(super) fn rail(self) -> Self {
        let (a, one) = (self.abs(), Four::all(1.0));
        let bent = (Four::all(2.0) - one / a).signed(self);
        bent.or(self, one, a)
    }

    /// As [`cubic_soft`](super::parts::cubic_soft).
    #[inline(always)]
    pub(super) fn cubic_soft(self) -> Self {
        let x = self.least(1.5).most(-1.5);
        x * (Four::all(1.0) - Four::all(4.0 / 27.0) * x * x)
    }
}

/// One pole for each, lows through.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Lows {
    pub(super) y: Four,
}

impl Lows {
    #[inline(always)]
    pub(super) fn run(&mut self, x: Four, by: Four) -> Four {
        self.y = (self.y + by * (x - self.y)).flush();
        self.y
    }

    /// The rest: highs, and nothing steady.
    #[inline(always)]
    pub(super) fn rest(&mut self, x: Four, by: Four) -> Four {
        x - self.run(x, by)
    }
}

/// Four of [`Svf`](super::parts::Svf), all set alike.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Svfs {
    s1: Four,
    s2: Four,
    g: f32,
    k: f32,
    a: f32,
}

impl Svfs {
    pub(super) fn set(&mut self, hz: f32, q: f32, rate: f32) {
        self.g = (PI * hz.clamp(1.0, 0.49 * rate) / rate).tan();
        self.k = 1.0 / q.max(0.05);
        self.a = 1.0 / (1.0 + self.g * (self.g + self.k));
    }

    /// Low, band and high.
    #[inline(always)]
    pub(super) fn run(&mut self, x: Four) -> (Four, Four, Four) {
        let of = Four::all;
        // The same sums as one after another, but so that the next sample waits for
        // five of them and not for nine.
        let into = of(self.a * self.g) * (x - self.s2);
        let v1 = of(self.a) * self.s1 + into;
        let v2 = self.s2 + of(self.g) * v1;
        self.s1 = (of(2.0 * self.a - 1.0) * self.s1 + (into + into)).flush();
        self.s2 = (self.s2 + of(2.0 * self.g) * v1).flush();
        (v2, v1, x - of(self.k) * v1 - v2)
    }

    #[inline(always)]
    pub(super) fn low(&mut self, x: Four) -> Four {
        self.run(x).0
    }

    #[inline(always)]
    pub(super) fn shelf_low(&mut self, x: Four, gain: f32) -> Four {
        x + Four::all(gain - 1.0) * self.run(x).0
    }

    #[inline(always)]
    pub(super) fn shelf_high(&mut self, x: Four, gain: f32) -> Four {
        x + Four::all(gain - 1.0) * self.run(x).2
    }
}

#[cfg(test)]
mod tests {
    use super::super::parts::{cubic_soft, flush, rail, Svf};
    use super::*;

    #[test]
    fn each_of_the_four_is_as_one_is() {
        let mut one = [3, 7, 11, 90].map(Noise::new);
        let mut four = Noises::new(one);
        let (mut svf, mut svfs) = ([Svf::default(); 4], Svfs::default());
        svf.iter_mut().for_each(|f| f.set(2_000.0, 0.7, 48_000.0));
        svfs.set(2_000.0, 0.7, 48_000.0);
        for _ in 0..2_000 {
            let x = four.next();
            assert_eq!(x.each(), std::array::from_fn(|k| one[k].next()));
            let x = x * Four::all(3.0);
            assert_eq!(x.rail().each(), x.each().map(rail));
            assert_eq!(x.cubic_soft().each(), x.each().map(cubic_soft));
            let small = x * Four::all(QUIET);
            assert_eq!(small.flush().each(), small.each().map(flush));
            let (low, band, high) = svfs.run(x);
            for (k, (x, f)) in x.each().into_iter().zip(&mut svf).enumerate() {
                let want = f.run(x);
                let is = (low.each()[k], band.each()[k], high.each()[k]);
                assert_eq!(is, want);
            }
        }
    }
}
