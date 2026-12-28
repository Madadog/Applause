//! **A recording at half the rate, and half that, and so on**, for the notes
//! played more than an octave over where it was recorded: see
//! [`super::kernel`]. Worked out off the audio thread, and only as many as the
//! keys it is spread over can need.
//!
//! Each is the one before with its top half taken off by a filter ninety
//! dB deep, and every other sample left out. A sample stays where it was: the
//! one numbered `i` in the copy made `n` halvings down is at `i << n`.

use std::sync::{Arc, LazyLock};

use applause_plugin::Recording;

/// The most copies made: seven octaves up, and one that the kernels do.
pub const MOST: usize = 7;

/// One side of the filter, from its middle outwards: only the odd places, the
/// rest of a half-band filter being nought.
const SIDE: usize = 24;

fn taps() -> &'static [f32; SIDE] {
    static TAPS: LazyLock<[f32; SIDE]> = LazyLock::new(|| {
        let reach = (2 * SIDE) as f64;
        let each = |k: usize| {
            let x = (2 * k + 1) as f64;
            // Kaiser's window, over the ideal.
            let window = bessel(9.0 * (1.0 - (x / reach).powi(2)).sqrt()) / bessel(9.0);
            let turn = std::f64::consts::FRAC_PI_2 * x;
            0.5 * turn.sin() / turn * window
        };
        let mut all: [f64; SIDE] = std::array::from_fn(each);
        // What is steady stays exactly as loud.
        let sum: f64 = all.iter().sum();
        all.iter_mut().for_each(|t| *t *= 0.25 / sum);
        all.map(|t| t as f32)
    });
    &TAPS
}

/// The modified Bessel function of the first kind, order nought.
fn bessel(x: f64) -> f64 {
    let q = x * x / 4.0;
    let (mut sum, mut term) = (1.0, 1.0);
    for k in 1..40 {
        term *= q / (k * k) as f64;
        sum += term;
        if term < 1e-12 * sum {
            break;
        }
    }
    sum
}

/// `x` at half its rate. `x[0]` stays, and is at 0.
pub fn halved(x: &[f32]) -> Vec<f32> {
    let taps = taps();
    let long = x.len() as i64;
    let at = |i: i64| match i >= 0 && i < long {
        true => x[i as usize],
        false => 0.0,
    };
    let side = 2 * SIDE as i64;
    (0..x.len().div_ceil(2) as i64)
        .map(|i| {
            let i = 2 * i;
            let mut sum = 0.5 * at(i);
            match i >= side && i + side < long {
                true => {
                    let around = &x[(i - side) as usize..(i + side) as usize + 1];
                    let mid = side as usize;
                    for (k, t) in taps.iter().enumerate() {
                        let d = 2 * k + 1;
                        sum += t * (around[mid - d] + around[mid + d]);
                    }
                }
                false => {
                    for (k, t) in taps.iter().enumerate() {
                        let d = 2 * k as i64 + 1;
                        sum += t * (at(i - d) + at(i + d));
                    }
                }
            }
            sum
        })
        .collect()
}

/// Some samples with no file behind them: a sound made here, or one turned
/// round.
pub struct Owned {
    pub channels: Vec<Vec<f32>>,
    /// Samples a second; nought is the rate it is played at.
    pub rate: f32,
}

impl Recording for Owned {
    fn channels(&self) -> usize {
        self.channels.len()
    }

    fn frames(&self) -> usize {
        self.channels.first().map_or(0, Vec::len)
    }

    fn channel(&self, c: usize) -> &[f32] {
        self.channels.get(c).map_or(&[], Vec::as_slice)
    }

    fn rate(&self) -> f32 {
        self.rate
    }
}

/// A recording and its copies.
pub struct Levels {
    pub whole: Arc<dyn Recording>,
    /// Each at half the rate of the one before.
    halves: Vec<[Vec<f32>; 2]>,
    stereo: bool,
}

impl Levels {
    pub fn new(whole: Arc<dyn Recording>, copies: usize) -> Self {
        let mut levels = Self {
            stereo: whole.channels() > 1,
            whole,
            halves: Vec::new(),
        };
        levels.grow(copies);
        levels
    }

    /// The same with at least `copies`: what is there is not made again.
    pub fn with(&self, copies: usize) -> Self {
        let mut levels = Self {
            whole: self.whole.clone(),
            halves: self.halves.clone(),
            stereo: self.stereo,
        };
        levels.grow(copies);
        levels
    }

    fn grow(&mut self, copies: usize) {
        while self.halves.len() < copies.min(MOST) {
            let last = self.halves.len();
            let of = |c: usize| match c < 1 + usize::from(self.stereo) {
                true => halved(self.at(last, c)),
                false => Vec::new(),
            };
            let next = [of(0), of(1)];
            self.halves.push(next);
        }
    }

    pub fn copies(&self) -> usize {
        self.halves.len()
    }

    pub fn stereo(&self) -> bool {
        self.stereo
    }

    pub fn frames(&self) -> usize {
        self.whole.frames()
    }

    /// Channel `c` after `n` halvings.
    #[inline]
    pub fn at(&self, n: usize, c: usize) -> &[f32] {
        match n {
            0 => self.whole.channel(c),
            n => &self.halves[n - 1][c],
        }
    }

    /// Both channels after `n` halvings; the second is nothing if there is one.
    #[inline]
    pub fn both(&self, n: usize) -> [&[f32]; 2] {
        match self.stereo {
            true => [self.at(n, 0), self.at(n, 1)],
            false => [self.at(n, 0), &[]],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(n: usize, turns: f64) -> Vec<f32> {
        let each = |i: usize| (std::f64::consts::TAU * turns * i as f64).sin() as f32;
        (0..n).map(each).collect()
    }

    fn loud(x: &[f32]) -> f32 {
        let mid = &x[x.len() / 4..x.len() * 3 / 4];
        (2.0 * mid.iter().map(|x| x * x).sum::<f32>() / mid.len() as f32).sqrt()
    }

    #[test]
    fn halving_keeps_what_there_is_room_for_and_nothing_else() {
        let db = |x: f32| 20.0 * x.max(1e-9).log10();
        // Of the new rate, up to 0.86 of its half is as it was.
        for turns in [0.001, 0.1, 0.2, 0.215] {
            let gain = db(loud(&halved(&tone(8_000, turns))));
            assert!(gain.abs() < 0.05, "{turns}: {gain}");
        }
        // And what would fold back below that is gone.
        for turns in [0.285, 0.3, 0.4, 0.49] {
            let gain = db(loud(&halved(&tone(8_000, turns))));
            assert!(gain < -85.0, "{turns}: {gain}");
        }
        let steady = halved(&vec![0.5; 400]);
        assert!(steady[60..140].iter().all(|x| (x - 0.5).abs() < 1e-6));
    }

    #[test]
    fn a_sample_stays_where_it_was() {
        let x = tone(8_000, 0.01);
        let levels = Levels::new(
            Arc::new(Owned {
                channels: vec![x.clone()],
                rate: 0.0,
            }),
            3,
        );
        assert_eq!(levels.copies(), 3);
        for n in 1..=3 {
            let half = levels.at(n, 0);
            assert_eq!(half.len(), 8_000 >> n);
            for i in (400 >> n)..(7_000 >> n) {
                assert!((half[i] - x[i << n]).abs() < 1e-4, "{n} {i}");
            }
        }
        assert!(levels.both(2)[1].is_empty());
        assert_eq!(levels.with(9).copies(), MOST);
    }
}
