//! **The turn of a loop**, worked out before it is played.
//!
//! A loop is read as if it were unrolled: on past its end is its beginning
//! again. The kernels look some way ahead of where they read, and the copies at
//! half the rate ([`super::levels`]) have looked further still, so near the end
//! of a loop neither the recording nor its copies are the sound that is wanted.
//! A [`Seam`] is that stretch of the unrolled sound, crossfade and all, with
//! copies of its own. A note reads the recording until it comes near, then the
//! seam, and once it is well past the turn it goes back by a loop's length, to
//! where the two are the same: so there is nothing to hear at the turn that is
//! not in the loop, at any pitch, in a loop of a minute or of one wave.
//!
//! A loop that goes there and back is a loop of twice the length whose second
//! half is backwards, and that half is all in the seam.

use super::kernel::{REACH, SPAN};
use super::levels::{halved, Levels};
use super::map::Looped;

/// Samples of output worked out at a time.
pub const STEP: usize = 16;

/// The most the read moves at one sample, in samples of the copy it reads:
/// two, or four where there are no more copies.
pub const FASTEST: f64 = 4.0;

/// How far from where a note reads the sound still matters, in the recording's
/// samples, `n` halvings down: the kernel's reach, and that of the filters that
/// made the copy.
pub fn margin(n: usize) -> i64 {
    ((REACH as i64 + 1) << n) + 48 * ((1 << n) - 1)
}

/// The most it moves in one [`STEP`].
fn stride(n: usize) -> i64 {
    ((STEP as f64 * FASTEST) as i64) << n
}

/// A loop, ready to be played round.
pub struct Seam {
    /// Up to here the recording itself is what is wanted.
    pub from: i64,
    /// Where it turns, and how far back it goes when it does.
    pub to: i64,
    pub long: i64,
    /// What the first sample of the copies is.
    begins: i64,
    levels: Vec<[Vec<f32>; 2]>,
    stereo: bool,
    both: bool,
}

impl Seam {
    /// The loop from `start` to `end` of a recording, with the last `cross`
    /// samples of it mixed with what is before its beginning.
    pub fn new(of: &Levels, looped: Looped, start: i64, end: i64, cross: i64) -> Self {
        let both = looped == Looped::Both && end - start > 2;
        let forth = end - start;
        let (from, to) = match both {
            // The two ends are not said twice.
            true => (end, end + forth - 2),
            false => (end - cross.clamp(0, forth.min(start)), end),
        };
        let long = to - start;
        let top = of.copies();
        let room = 2 * margin(top) + 2 * stride(top);
        let begins = ((from - room) >> top) << top;
        let ends = to + room;
        let channel = |c: usize| -> Vec<f32> {
            let x = of.at(0, c);
            let at = |i: i64| match i >= 0 {
                true => x.get(i as usize).copied().unwrap_or(0.0),
                false => 0.0,
            };
            (begins..ends)
                .map(|t| {
                    if t < from {
                        return at(t);
                    }
                    // Into the loop, however many times round it is.
                    let within = (t - start).rem_euclid(long);
                    match both {
                        true if within < forth => at(start + within),
                        true => at(end - 1 - (within + 1 - forth)),
                        false => {
                            let over = within - (from - start);
                            match over >= 0 && from < to {
                                true => {
                                    let w = (over as f32 + 0.5) / (to - from) as f32;
                                    let (a, b) = fades(w);
                                    a * at(start + within) + b * at(start + within - long)
                                }
                                false => at(start + within),
                            }
                        }
                    }
                })
                .collect()
        };
        let second = match of.stereo() {
            true => channel(1),
            false => Vec::new(),
        };
        let mut levels = vec![[channel(0), second]];
        for n in 0..top {
            let next = [halved(&levels[n][0]), halved(&levels[n][1])];
            levels.push(next);
        }
        Self {
            from,
            to,
            long,
            begins,
            levels,
            stereo: of.stereo(),
            both,
        }
    }

    /// Whether a note at `at`, reading `n` halvings down, has to read this.
    #[inline]
    pub fn is_near(&self, at: f64, n: usize) -> bool {
        at + (margin(n) + stride(n)) as f64 >= self.from as f64
    }

    /// Where it is once it has gone round, if it is time to.
    #[inline]
    pub fn round(&self, at: f64, n: usize) -> f64 {
        let past = at - (self.to + margin(n)) as f64;
        match past >= 0.0 {
            // Once is enough unless the loop is shorter than a step.
            true => at - self.long as f64 * ((past / self.long as f64).floor() + 1.0),
            false => at,
        }
    }

    /// Both channels `n` halvings down, and `at` as they count.
    #[inline]
    pub fn read(&self, at: f64, n: usize) -> ([&[f32]; 2], f64) {
        let [l, r] = &self.levels[n];
        let both: [&[f32]; 2] = match self.stereo {
            true => [l, r],
            false => [l, &[]],
        };
        (both, (at - self.begins as f64) / (1u64 << n) as f64)
    }

    /// `at` as it is in the loop: back from past its end, and on from before its
    /// beginning if that has been `gone` past.
    pub fn unrolled(&self, at: f64, gone: bool) -> f64 {
        let (start, long) = ((self.to - self.long) as f64, self.long as f64);
        match at >= self.to as f64 || (gone && at < start) {
            true => start + (at - start).rem_euclid(long),
            false => at,
        }
    }

    /// Where the one sample `at` is: in the recording, whose sides are given, or here.
    pub fn sample<'s>(&'s self, at: i64, gone: bool, of: [&'s [f32]; 2]) -> ([&'s [f32]; 2], i64) {
        let at = self.unrolled(at as f64, gone) as i64;
        match at >= self.from {
            true => {
                let [l, r] = &self.levels[0];
                ([l, if self.stereo { r } else { &[] }], at - self.begins)
            }
            false => (of, at),
        }
    }

    /// Where `at` is in the recording: for a picture of it.
    pub fn place(&self, at: f64) -> f64 {
        let start = (self.to - self.long) as f64;
        if at < self.from as f64 {
            return at;
        }
        let within = (at - start).rem_euclid(self.long as f64);
        let last = self.from as f64 - start - 1.0;
        match self.both && within > last {
            true => start + 2.0 * last - within,
            false => start + within,
        }
    }
}

/// What is going out and what is coming in, `w` of the way through a fade: as
/// loud together as one of them, for two that have nothing to do with each
/// other; for two that are alike, which a good loop's are, the middle is a
/// little up.
fn fades(w: f32) -> (f32, f32) {
    // Between the straight line, which is right for two alike, and the
    // quarter-circle, which is right for two that are not.
    let turn = w * std::f32::consts::FRAC_PI_2;
    let round = (turn.cos(), turn.sin());
    let line = (1.0 - w, w);
    (0.5 * (round.0 + line.0), 0.5 * (round.1 + line.1))
}

const _: () = assert!(STEP <= SPAN);

#[cfg(test)]
mod tests {
    use super::super::levels::Owned;
    use super::*;
    use std::sync::Arc;

    fn of(x: Vec<f32>, copies: usize) -> Levels {
        let owned = Owned {
            channels: vec![x],
            rate: 0.0,
        };
        Levels::new(Arc::new(owned), copies)
    }

    #[test]
    fn past_the_turn_is_the_beginning_again() {
        let x: Vec<f32> = (0..1_000).map(|i| i as f32).collect();
        let levels = of(x, 1);
        let seam = Seam::new(&levels, Looped::Forward, 100, 160, 0);
        assert_eq!((seam.from, seam.to, seam.long), (160, 160, 60));
        let (l, at) = seam.read(159.0, 0);
        assert_eq!(l[0][at as usize..][..3], [159.0, 100.0, 101.0]);
        assert_eq!(l[0][at as usize + 61], 100.0);
        assert_eq!(seam.place(165.0), 105.0);
        // Not before everything the kernel sees is the same in both places.
        assert_eq!(seam.round(170.0, 0), 170.0);
        let past = 160.0 + margin(0) as f64 + 1.0;
        assert_eq!(seam.round(past, 0), past - 60.0);
        assert_eq!(seam.round(past + 180.0, 0), past - 60.0);
    }

    #[test]
    fn there_and_back_says_neither_end_twice() {
        let x: Vec<f32> = (0..1_000).map(|i| i as f32).collect();
        let levels = of(x, 0);
        let seam = Seam::new(&levels, Looped::Both, 100, 105, 0);
        assert_eq!(seam.long, 8);
        let (l, at) = seam.read(103.0, 0);
        let is = &l[0][at as usize..][..11];
        assert_eq!(
            is,
            [103.0, 104.0, 103.0, 102.0, 101.0, 100.0, 101.0, 102.0, 103.0, 104.0, 103.0]
        );
        assert_eq!(seam.place(106.0), 102.0);
        assert_eq!(seam.place(109.0), 101.0);
    }

    #[test]
    fn a_crossfade_ends_on_what_comes_before_the_beginning() {
        // Two sounds that do not fit, and a fade from one to the other.
        let x: Vec<f32> = (0..1_000)
            .map(|i| if i < 500 { 0.0 } else { 1.0 })
            .collect();
        let seam = Seam::new(&of(x, 0), Looped::Forward, 400, 900, 200);
        let (l, at) = seam.read(690.0, 0);
        let fade = &l[0][at as usize..][..220];
        assert!((fade[0] - 1.0).abs() < 1e-6);
        assert!(fade.windows(2).all(|w| w[1] <= w[0] + 1e-6));
        assert!(fade[209] < 0.02 && fade[212] == 0.0);
    }
}
