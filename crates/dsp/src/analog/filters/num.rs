//! **What a circuit is worked out in**: a number, or eight of them side by
//! side.
//!
//! A circuit waits for its own last sample, so one voice's filter keeps a
//! processor from doing much at a time. Eight voices' do not wait for each
//! other. Everything a circuit does to a sample is therefore written once, for
//! any [`Num`], which every [`Eight`](crate::parts::wide::Eight) is: an `f32`
//! for one voice by itself, and one of the others for up to eight. Both make
//! the same sums in the same order, so a voice sounds the same to the bit
//! whoever plays beside it.
//!
//! Where a circuit does one thing or another depending on a number, eight do
//! both and each keeps its own ([`Eight::or`]).

use crate::parts::wide::{Eight, EightWhole};

/// How many go side by side.
pub const ABREAST: usize = 8;

pub trait Num: Eight {
    /// Whether this is several numbers, each of which may want something else.
    const SEVERAL: bool;
    /// What a source of hiss remembers.
    type Seed: Copy + std::fmt::Debug;

    /// What `f` makes of each.
    fn each_by(self, f: impl Fn(f32) -> f32) -> Self;
    /// The next of a cheap source of hiss: 32-bit xorshift, uniform in ±1.
    fn hiss(seed: &mut Self::Seed) -> Self;
}

impl<E: Eight> Num for E {
    const SEVERAL: bool = E::MANY > 1;
    type Seed = E::Whole;

    #[inline(always)]
    fn each_by(self, f: impl Fn(f32) -> f32) -> Self {
        let mut all = self.each();
        for x in &mut all[..E::MANY] {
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
        x.real() * E::all(1.0 / 2_147_483_648.0)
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
    use std::num::Wrapping;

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
        let start: [u32; 8] = std::array::from_fn(|k| 77 * k as u32 + 1);
        let mut one = [[0.0; 8]; 50];
        let mut seeds = start.map(Wrapping);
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
