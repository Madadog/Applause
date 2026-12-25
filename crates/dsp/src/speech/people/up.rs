//! **To a soundcard that is twice as fast.** Nobody hears more of a voice for
//! working it out at 96,000 samples a second, and it costs twice as much. So
//! people work at the soundcard's rate as long as that is an ordinary one, and
//! at a half or a quarter of it when it is not, and this draws the samples in
//! between.

use std::f64::consts::PI;
use std::sync::OnceLock;

/// The samples on either side that one in the middle is drawn from.
const HALF: usize = 12;

fn taps() -> &'static [f32; HALF] {
    static TAPS: OnceLock<[f32; HALF]> = OnceLock::new();
    TAPS.get_or_init(|| {
        let of = |k: usize| {
            let t = k as f64 + 0.5;
            let w = 0.5 + 0.5 * (PI * t / HALF as f64).cos();
            (PI * t).sin() / (PI * t) * w.powf(0.7)
        };
        let all: f64 = (0..HALF).map(of).sum();
        std::array::from_fn(|k| (0.5 * of(k) / all) as f32)
    })
}

/// How many times slower than the soundcard people work.
pub fn times(rate: f32) -> usize {
    match rate {
        r if r > 100_000.0 => 4,
        r if r > 52_000.0 => 2,
        _ => 1,
    }
}

/// Twice as many samples.
pub struct Twice {
    was: [[f32; 2]; 2 * HALF],
    at: usize,
}

impl Default for Twice {
    fn default() -> Self {
        let _ = taps();
        Self {
            was: [[0.0; 2]; 2 * HALF],
            at: 0,
        }
    }
}

impl Twice {
    pub fn begin(&mut self) {
        self.was = [[0.0; 2]; 2 * HALF];
    }

    pub fn run(&mut self, from: &[[f32; 2]], to: &mut [[f32; 2]]) {
        let taps = taps();
        const ALL: usize = 2 * HALF;
        for (x, to) in from.iter().zip(to.as_chunks_mut::<2>().0) {
            self.was[self.at] = *x;
            self.at = (self.at + 1) % ALL;
            // The oldest is at `at`. The two in the middle are the ones between
            // which a new one is drawn.
            let old = |k: usize| self.was[(self.at + k) % ALL];
            to[0] = old(HALF - 1);
            let mut sum = [0.0; 2];
            for (k, t) in taps.iter().enumerate() {
                let (a, b) = (old(HALF - 1 - k), old(HALF + k));
                for s in 0..2 {
                    sum[s] += t * (a[s] + b[s]);
                }
            }
            to[1] = sum;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sine_is_the_same_sine_with_more_samples() {
        for hz in [300.0f32, 9000.0, 17_000.0] {
            let (from, to) = (48_000.0, 96_000.0);
            let x: Vec<[f32; 2]> = (0..2000)
                .map(|n| [(std::f32::consts::TAU * hz / from * n as f32).sin(); 2])
                .collect();
            let mut y = vec![[0.0; 2]; 4000];
            Twice::default().run(&x, &mut y);
            let late = (HALF as f32) / from;
            for (n, y) in y.iter().enumerate().skip(200) {
                let t = n as f32 / to - late;
                let want = (std::f64::consts::TAU * f64::from(hz) * f64::from(t)).sin() as f32;
                assert!((y[0] - want).abs() < 0.03, "{hz} {n}: {} {want}", y[0]);
            }
        }
    }
}
