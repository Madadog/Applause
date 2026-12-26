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
//! eight at a time (AVX2, without the instructions that multiply and add in
//! one, which round differently): the bits are the same either way.

use std::f64::consts::TAU;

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

#[inline(always)]
fn ring(bank: &mut [Eight], y: &mut [f32]) {
    let mut all = [[0.0f32; 8]; STEPS];
    let all = &mut all[..y.len()];
    for e in bank {
        let (mut re, mut im) = (e.re, e.im);
        let (turn, lift, ear) = (e.turn, e.lift, e.ear);
        for all in all.iter_mut() {
            let (a, b) = (re, im);
            for k in 0..8 {
                re[k] = turn[k] * a[k] - lift[k] * b[k];
                im[k] = lift[k] * a[k] + turn[k] * b[k];
                all[k] += ear[k] * re[k];
            }
        }
        (e.re, e.im) = (re, im);
    }
    for (y, all) in y.iter_mut().zip(all) {
        *y = sum(*all);
    }
}

/// The same sums as [`ring`], in the same order, eight at once and two eights
/// side by side: each step waits for the one before it, and there is time for a
/// second in between.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn ring_by_eight(bank: &mut [Eight], y: &mut [f32]) {
    use std::arch::x86_64::{
        __m256, _mm256_add_ps, _mm256_load_ps, _mm256_mul_ps, _mm256_store_ps, _mm256_sub_ps,
    };
    #[repr(C, align(32))]
    struct Sums([[f32; 8]; STEPS]);
    let mut all = Sums([[0.0; 8]; STEPS]);
    let all = &mut all.0[..y.len()];
    let load = |x: &[f32; 8]| -> __m256 { _mm256_load_ps(x.as_ptr()) };
    let on = |x: &mut [__m256; 2], turn, lift| {
        let [re, im] = *x;
        *x = [
            _mm256_sub_ps(_mm256_mul_ps(turn, re), _mm256_mul_ps(lift, im)),
            _mm256_add_ps(_mm256_mul_ps(lift, re), _mm256_mul_ps(turn, im)),
        ];
    };
    let mut left = bank;
    while !left.is_empty() {
        let two = left.len().min(2);
        let (now, rest) = left.split_at_mut(two);
        left = rest;
        if let [a, b] = now {
            let (mut p, mut q) = ([load(&a.re), load(&a.im)], [load(&b.re), load(&b.im)]);
            let (at, al, ae) = (load(&a.turn), load(&a.lift), load(&a.ear));
            let (bt, bl, be) = (load(&b.turn), load(&b.lift), load(&b.ear));
            for all in all.iter_mut() {
                on(&mut p, at, al);
                on(&mut q, bt, bl);
                let sum = _mm256_add_ps(load(all), _mm256_mul_ps(ae, p[0]));
                let sum = _mm256_add_ps(sum, _mm256_mul_ps(be, q[0]));
                _mm256_store_ps(all.as_mut_ptr(), sum);
            }
            for (e, x) in [(a, p), (b, q)] {
                _mm256_store_ps(e.re.as_mut_ptr(), x[0]);
                _mm256_store_ps(e.im.as_mut_ptr(), x[1]);
            }
        } else if let [e] = now {
            let mut p = [load(&e.re), load(&e.im)];
            let (turn, lift, ear) = (load(&e.turn), load(&e.lift), load(&e.ear));
            for all in all.iter_mut() {
                on(&mut p, turn, lift);
                let sum = _mm256_add_ps(load(all), _mm256_mul_ps(ear, p[0]));
                _mm256_store_ps(all.as_mut_ptr(), sum);
            }
            _mm256_store_ps(e.re.as_mut_ptr(), p[0]);
            _mm256_store_ps(e.im.as_mut_ptr(), p[1]);
        }
    }
    for (y, all) in y.iter_mut().zip(all) {
        *y = sum(*all);
    }
}

/// Whether eight can be done at once here.
pub fn wide() -> bool {
    #[cfg(target_arch = "x86_64")]
    return std::arch::is_x86_feature_detected!("avx2");
    #[cfg(not(target_arch = "x86_64"))]
    false
}

/// `y.len()` steps with nothing pushing, at most [`STEPS`], and how far out it
/// was at the pickup after each. `wide` is what [`wide`] said.
pub fn free(bank: &mut [Eight], y: &mut [f32], wide: bool) {
    debug_assert!(y.len() <= STEPS);
    #[cfg(target_arch = "x86_64")]
    if wide {
        // SAFETY: only where the processor said it has them.
        return unsafe { ring_by_eight(bank, y) };
    }
    let _ = wide;
    ring(bank, y);
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn four_at_a_time_and_eight_are_the_same_to_the_bit() {
        if !wide() {
            return;
        }
        let (mut a, mut b) = (bank(), bank());
        for n in [64, 1, 7, 33, 64, 64] {
            let (mut x, mut y) = (vec![0.0; n], vec![0.0; n]);
            free(&mut a, &mut x, false);
            free(&mut b, &mut y, true);
            assert_eq!(x, y);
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
            free(&mut e, &mut y, wide());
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
