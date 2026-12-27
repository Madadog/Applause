//! **What rings**: a tine, a reed or a string as the ways it can swing, each an
//! exact oscillator with a decay of its own, eight side by side.
//!
//! A mode is a point going round a circle that shrinks. A step is one turn by
//! its angle and one loss, worked out once in double precision, so its pitch
//! and its decay are what was asked for at any rate and are never recomputed
//! while it rings. A blow is something added to the point where it is: what was
//! sounding goes on, and a key struck again while its tine still swings is
//! louder or softer for where the swing had got to, as it is.
//!
//! The same sums are done four at a time or, where the processor has them,
//! eight at a time ([`wide`](crate::parts::wide)): the bits are the same either
//! way.

use std::f64::consts::TAU;

use crate::parts::wide::{self, on_path, Path};

/// The most modes one key has: a long string.
pub const MOST: usize = 128;

/// Eight modes.
#[derive(Clone, Copy, Debug, Default)]
#[repr(C, align(32))]
pub struct Eight {
    /// Where each is on its circle: the first is how far out it swings, in mm.
    pub re: [f32; 8],
    pub im: [f32; 8],
    /// A step: a turn and a loss.
    turn: [f32; 8],
    lift: [f32; 8],
    /// How much of it is at the pickup.
    pub ear: [f32; 8],
    /// How much of it is where it is struck.
    pub feel: [f32; 8],
    /// What a push of 1 for one step adds to it.
    pub blow: [f32; 8],
}

impl Eight {
    pub fn still(&mut self) {
        self.re = [0.0; 8];
        self.im = [0.0; 8];
    }

    /// Mode `k` at `hz`, down by 60 dB in `seconds`, stepped at `rate`.
    pub fn tune(&mut self, k: usize, hz: f64, seconds: f64, rate: f64) {
        let keep = (-6.907_755 / (seconds.max(1e-4) * rate)).exp();
        let (s, c) = (TAU * hz / rate).sin_cos();
        self.turn[k] = (keep * c) as f32;
        self.lift[k] = (keep * s) as f32;
    }

    /// Mode `k` not there.
    pub fn none(&mut self, k: usize) {
        for x in [
            &mut self.re,
            &mut self.im,
            &mut self.turn,
            &mut self.lift,
            &mut self.ear,
            &mut self.feel,
            &mut self.blow,
        ] {
            x[k] = 0.0;
        }
    }

    /// Whether none of them swings: the high ones are done long before the others.
    fn rests(&self) -> bool {
        self.re == [0.0; 8] && self.im == [0.0; 8]
    }

    /// How far out any of them still swings where it is heard.
    pub fn loud(&self) -> f32 {
        let mut most = 0.0f32;
        for k in 0..8 {
            most = most.max(self.ear[k].abs() * (self.re[k].abs() + self.im[k].abs()));
        }
        most
    }

    /// One step, pushed by `force`.
    #[inline(always)]
    pub fn step(&mut self, force: f32) {
        for k in 0..8 {
            let (re, im) = (self.re[k], self.im[k] + self.blow[k] * force);
            self.re[k] = self.turn[k] * re - self.lift[k] * im;
            self.im[k] = self.lift[k] * re + self.turn[k] * im;
        }
    }

    /// How far out it is where it is struck.
    #[inline(always)]
    pub fn touched(&self) -> f32 {
        sum(std::array::from_fn(|k| self.feel[k] * self.re[k]))
    }

    /// And at the pickup.
    #[inline(always)]
    pub fn heard(&self) -> f32 {
        sum(std::array::from_fn(|k| self.ear[k] * self.re[k]))
    }
}

/// Always in this order, so that it is the same to the last bit however many
/// are done at once.
#[inline(always)]
fn sum(x: [f32; 8]) -> f32 {
    let four = [x[0] + x[4], x[1] + x[5], x[2] + x[6], x[3] + x[7]];
    (four[0] + four[2]) + (four[1] + four[3])
}

/// The most steps at once.
pub const STEPS: usize = 64;

#[repr(C, align(32))]
struct Sums([[f32; 8]; STEPS]);

/// Three eights side by side, as long as there are three: each step waits for
/// the one before it, and there is time for two more in between.
#[inline(always)]
fn ring<E: wide::Eight>(bank: &mut [Eight], y: &mut [f32]) {
    let mut all = Sums([[0.0; 8]; STEPS]);
    let all = &mut all.0[..y.len()];
    let mut left = bank.iter_mut().filter(|e| !e.rests()).fuse();
    loop {
        match [left.next(), left.next(), left.next()] {
            [Some(a), Some(b), Some(c)] => turn::<E, 3>([a, b, c], all),
            [Some(a), Some(b), None] => turn::<E, 2>([a, b], all),
            [Some(a), ..] => turn::<E, 1>([a], all),
            _ => break,
        }
    }
    for (y, all) in y.iter_mut().zip(all) {
        *y = sum(*all);
    }
}

#[inline(always)]
fn turn<E: wide::Eight, const N: usize>(bank: [&mut Eight; N], all: &mut [[f32; 8]]) {
    let of = |x: &[f32; 8]| E::of(x);
    let mut at = bank.each_ref().map(|e| [of(&e.re), of(&e.im)]);
    let by = bank
        .each_ref()
        .map(|e| [of(&e.turn), of(&e.lift), of(&e.ear)]);
    for all in all {
        let mut sum = of(all);
        for ([re, im], [turn, lift, ear]) in at.iter_mut().zip(by) {
            let (a, b) = (*re, *im);
            *re = turn * a - lift * b;
            *im = lift * a + turn * b;
            sum = sum + ear * *re;
        }
        sum.put(all);
    }
    for (e, [re, im]) in bank.into_iter().zip(at) {
        re.put(&mut e.re);
        im.put(&mut e.im);
    }
}

/// `y.len()` steps with nothing pushing, at most [`STEPS`], and how far out it
/// was at the pickup after each.
pub fn free(path: Path, bank: &mut [Eight], y: &mut [f32]) {
    debug_assert!(y.len() <= STEPS);
    on_path!(path, ring(bank: &mut [Eight], y: &mut [f32]));
}

/// As many steps as there are of `forces`, each of `bank` pushed by them; and how
/// far out it was at the pickup after each, one eight after another, is added to
/// `y`. What pushes does not ask how any of these move, so they need not be done
/// a step at a time.
pub fn pushed(path: Path, bank: &mut [Eight], forces: &[f32], y: &mut [f32]) {
    on_path!(
        path,
        push(bank: &mut [Eight], forces: &[f32], y: &mut [f32])
    );
}

#[inline(always)]
fn push<E: wide::Eight>(bank: &mut [Eight], forces: &[f32], y: &mut [f32]) {
    let (threes, rest) = bank.as_chunks_mut();
    for some in threes {
        shove::<E, 3>(some, forces, y);
    }
    for some in rest.as_chunks_mut().0 {
        shove::<E, 1>(some, forces, y);
    }
}

#[inline(always)]
fn shove<E: wide::Eight, const N: usize>(bank: &mut [Eight; N], forces: &[f32], y: &mut [f32]) {
    let of = |x: &[f32; 8]| E::of(x);
    let mut at = bank.each_ref().map(|e| [of(&e.re), of(&e.im)]);
    let by = bank
        .each_ref()
        .map(|e| [of(&e.turn), of(&e.lift), of(&e.ear), of(&e.blow)]);
    let nothing = E::all(0.0);
    for (forces, y) in forces.chunks(8).zip(y.chunks_mut(8)) {
        // What each hears at each of eight steps, and then those turned on their
        // side: eight sums are had in the time of one.
        let mut heard = [[nothing; 8]; N];
        for (j, force) in forces.iter().enumerate() {
            let sides = at.iter_mut().zip(by).zip(&mut heard);
            for (([re, im], [turn, lift, ear, blow]), heard) in sides {
                let (a, b) = (*re, *im + blow * E::all(*force));
                *re = turn * a - lift * b;
                *im = lift * a + turn * b;
                heard[j] = ear * *re;
            }
        }
        for heard in heard {
            // In the order of [`sum`].
            let [a, b, c, d, e, f, g, h] = E::turned(heard);
            let sum = ((a + e) + (c + g)) + ((b + f) + (d + h));
            for (y, sum) in y.iter_mut().zip(sum.each()) {
                *y += sum;
            }
        }
    }
    for (e, [re, im]) in bank.iter_mut().zip(at) {
        re.put(&mut e.re);
        im.put(&mut e.im);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pushed_together_they_go_as_they_would_one_step_at_a_time() {
        for path in Path::all() {
            for many in 1..=5 {
                let (mut a, mut b) = (bank(), bank());
                for n in [64, 1, 7, 33] {
                    let forces: Vec<f32> = (0..n).map(|k| (k as f32 * 0.3).sin()).collect();
                    let (mut x, mut y) = (vec![0.1; n], vec![0.1; n]);
                    for (x, force) in x.iter_mut().zip(&forces) {
                        for e in &mut a[..many] {
                            e.step(*force);
                            *x += e.heard();
                        }
                    }
                    pushed(path, &mut b[..many], &forces, &mut y);
                    assert_eq!(x, y, "{path:?}, {many}");
                }
            }
        }
    }

    fn bank() -> Vec<Eight> {
        let mut all = vec![Eight::default(); 5];
        for n in 0..40 {
            let e = &mut all[n / 8];
            let k = n % 8;
            e.tune(k, 110.0 * (n + 1) as f64, 3.0 / (n + 1) as f64, 96_000.0);
            (e.ear[k], e.blow[k], e.feel[k]) = (1.0 / (n + 1) as f32, 0.01, 0.5);
        }
        all.iter_mut().for_each(|e| e.step(1.0));
        all
    }

    #[test]
    fn every_path_gives_the_same_bits() {
        for path in Path::all() {
            let (mut a, mut b) = (bank(), bank());
            for n in [64, 1, 7, 33, 64, 64] {
                let (mut x, mut y) = (vec![0.0; n], vec![0.0; n]);
                free(Path::Plain, &mut a, &mut x);
                free(path, &mut b, &mut y);
                assert_eq!(x, y, "{path:?}");
            }
        }
    }

    #[test]
    fn a_mode_keeps_its_pitch_and_dies_as_fast_as_it_is_told() {
        let rate = 192_000.0;
        let mut e = [Eight::default()];
        e[0].tune(0, 55.0, 2.0, rate);
        e[0].ear[0] = 1.0;
        e[0].re[0] = 1.0;
        let mut y = vec![0.0; STEPS];
        let mut out = Vec::new();
        while out.len() < 384_000 {
            free(Path::best(), &mut e, &mut y);
            out.extend_from_slice(&y);
        }
        let end = (e[0].re[0].powi(2) + e[0].im[0].powi(2)).sqrt();
        assert!((20.0 * end.log10() + 60.0).abs() < 0.2, "{end}");
        // Where it crosses nothing on its way up, first and last.
        let ups: Vec<f64> = (1..out.len())
            .filter(|&n| out[n - 1] < 0.0 && out[n] >= 0.0)
            .map(|n| n as f64 - f64::from(out[n] / (out[n] - out[n - 1])))
            .collect();
        let turns = (ups.len() - 1) as f64;
        let hz = turns * rate / (ups[ups.len() - 1] - ups[0]);
        let cents = 1200.0 * (hz / 55.0).log2();
        assert!(cents.abs() < 0.1, "{cents}");
    }
}
