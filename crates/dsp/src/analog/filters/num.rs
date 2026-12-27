//! **What a circuit is worked out in**: a number, or eight of them side by
//! side.
//!
//! A circuit waits for its own last sample, so one voice's filter keeps a
//! processor from doing much at a time. Eight voices' do not wait for each
//! other. Everything a circuit does to a sample is therefore written once, for
//! any [`Num`]: an `f32` for one voice by itself, and an
//! [`Eight`](crate::parts::wide::Eight) for up to eight. Both make the same
//! sums in the same order, so a voice sounds the same to the bit whoever plays
//! beside it.
//!
//! Where a circuit does one thing or another depending on a number, eight do
//! both and each keeps its own ([`Num::or`]).

use std::ops::{Add, Div, Mul, Sub};

use crate::parts::wide::{Eight, EightWhole};

/// How many go side by side.
pub const ABREAST: usize = 8;

pub trait Num:
    Copy + Add<Output = Self> + Sub<Output = Self> + Mul<Output = Self> + Div<Output = Self>
{
    /// Whether this is several numbers, each of which may want something else.
    const SEVERAL: bool;
    /// What a source of hiss remembers.
    type Seed: Copy + std::fmt::Debug;

    fn all(x: f32) -> Self;
    fn abs(self) -> Self;
    fn sqrt(self) -> Self;
    fn least(self, o: Self) -> Self;
    fn most(self, o: Self) -> Self;
    /// This, with the sign of `o`.
    fn signed(self, o: Self) -> Self;
    /// This where `a < b`, and `o` where not.
    fn or(self, o: Self, a: Self, b: Self) -> Self;
    /// Whether any of them is less than the one it is held against.
    fn any_less(self, o: Self) -> bool;
    /// What `f` makes of each.
    fn each_by(self, f: impl Fn(f32) -> f32) -> Self;
    /// The next of a cheap source of hiss: 32-bit xorshift, uniform in ±1.
    fn hiss(seed: &mut Self::Seed) -> Self;
}

impl Num for f32 {
    const SEVERAL: bool = false;
    type Seed = u32;

    #[inline(always)]
    fn all(x: f32) -> Self {
        x
    }
    #[inline(always)]
    fn abs(self) -> Self {
        f32::abs(self)
    }
    #[inline(always)]
    fn sqrt(self) -> Self {
        f32::sqrt(self)
    }
    #[inline(always)]
    fn least(self, o: Self) -> Self {
        self.min(o)
    }
    #[inline(always)]
    fn most(self, o: Self) -> Self {
        self.max(o)
    }
    #[inline(always)]
    fn signed(self, o: Self) -> Self {
        f32::abs(self).copysign(o)
    }
    #[inline(always)]
    fn or(self, o: Self, a: Self, b: Self) -> Self {
        if a < b {
            self
        } else {
            o
        }
    }
    #[inline(always)]
    fn any_less(self, o: Self) -> bool {
        self < o
    }
    #[inline(always)]
    fn each_by(self, f: impl Fn(f32) -> f32) -> Self {
        f(self)
    }
    #[inline(always)]
    fn hiss(seed: &mut u32) -> Self {
        let mut x = *seed;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        *seed = x;
        (x as i32) as f32 * (1.0 / 2_147_483_648.0)
    }
}

impl<E: Eight> Num for E {
    const SEVERAL: bool = true;
    type Seed = E::Whole;

    #[inline(always)]
    fn all(x: f32) -> Self {
        <E as Eight>::all(x)
    }
    #[inline(always)]
    fn abs(self) -> Self {
        Eight::abs(self)
    }
    #[inline(always)]
    fn sqrt(self) -> Self {
        Eight::sqrt(self)
    }
    #[inline(always)]
    fn least(self, o: Self) -> Self {
        Eight::least(self, o)
    }
    #[inline(always)]
    fn most(self, o: Self) -> Self {
        Eight::most(self, o)
    }
    #[inline(always)]
    fn signed(self, o: Self) -> Self {
        Eight::signed(self, o)
    }
    #[inline(always)]
    fn or(self, o: Self, a: Self, b: Self) -> Self {
        Eight::or(self, o, a, b)
    }
    #[inline(always)]
    fn any_less(self, o: Self) -> bool {
        Eight::any_less(self, o)
    }
    #[inline(always)]
    fn each_by(self, f: impl Fn(f32) -> f32) -> Self {
        let mut all = self.each();
        for x in &mut all {
            *x = f(*x);
        }
        E::of(&all)
    }
    #[inline(always)]
    fn hiss(seed: &mut E::Whole) -> Self {
        let mut x = *seed;
        x = x.differ(x.up(13));
        x = x.differ(x.down(17));
        x = x.differ(x.up(5));
        *seed = x;
        x.real() * <E as Eight>::all(1.0 / 2_147_483_648.0)
    }
}

/// Which of several are still on their way to the answer, where it is come
/// upon in steps: one that has got there is left as it is while others go on.
#[derive(Clone, Copy)]
pub struct Going<T>(T);

impl<T: Num> Going<T> {
    #[inline(always)]
    pub fn all() -> Self {
        Self(T::all(1.0))
    }

    /// `new` for those that are still going, and `old` for the rest.
    #[inline(always)]
    pub fn take<const N: usize>(&self, new: [T; N], old: [T; N]) -> [T; N] {
        let mut out = new;
        if T::SEVERAL {
            for (to, old) in out.iter_mut().zip(old) {
                *to = to.or(old, T::all(0.5), self.0);
            }
        }
        out
    }

    /// Stop those whose last step was under `close`, and say whether there are
    /// any left.
    #[inline(always)]
    pub fn on(&mut self, step: T, close: T) -> bool {
        self.0 = T::all(0.0).or(self.0, step, close);
        T::all(0.5).any_less(self.0)
    }
}

/// A thing made of numbers: with each of them turned into something else, in
/// an order that is always the same. This is how eight voices' circuits are
/// laid side by side and taken apart again.
pub trait Numbers<T: Num> {
    type With<U: Num>;

    fn turned<U: Num>(&self, by: &mut impl Turn<T, U>) -> Self::With<U>;
}

/// What a number is turned into. A trait and not a closure, because what is in
/// a closure (or goes through `map`) is compiled by itself, without what the
/// loop round it may use, and eight numbers then cost a call for every sum.
pub trait Turn<T, U> {
    fn one(&mut self, x: T) -> U;

    #[inline(always)]
    fn each<const N: usize>(&mut self, x: &[T; N]) -> [U; N]
    where
        T: Copy,
        U: Copy,
    {
        let mut out = [self.one(x[0]); N];
        for k in 1..N {
            out[k] = self.one(x[k]);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parts::wide::{on_path, Path};

    #[inline(always)]
    fn hisses<E: Eight>(seeds: &[u32; 8], out: &mut [[f32; 8]; 50]) {
        let mut seed = <E::Whole as EightWhole>::of(seeds);
        for out in out {
            <E as Num>::hiss(&mut seed).put(out);
        }
    }

    #[test]
    fn eight_hisses_are_those_of_eight() {
        let mut seeds: [u32; 8] = std::array::from_fn(|k| 77 * k as u32 + 1);
        let mut one = [[0.0; 8]; 50];
        let start = seeds;
        for out in &mut one {
            *out = std::array::from_fn(|k| f32::hiss(&mut seeds[k]));
        }
        for path in Path::all() {
            let mut out = [[0.0; 8]; 50];
            let (seeds, to) = (&start, &mut out);
            on_path!(path, hisses(seeds: &[u32; 8], to: &mut [[f32; 8]; 50]));
            assert_eq!(out, one, "{path:?}");
        }
    }
}
