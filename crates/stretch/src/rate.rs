//! **A recording at another rate**, worked out before it is played.
//!
//! What lies between two samples is a sum over the sixty-four around it, each
//! times a point of a sinc under a Kaiser window. That is flat to nine tenths of
//! what the slower of the two rates has room for (20 kHz at 44.1 kHz), and what
//! should not be there is 95 dB under what is. A straight line between the two
//! nearest samples, for comparison, loses 3.4 dB at 15 kHz and leaves a false
//! tone there 14 dB under the true one.
//!
//! Read faster than one sample at a time, a sound has harmonics there is no room
//! for; so the sum is that much longer and lets through that much less.
//!
//! Before its first sample and after its last a recording is taken to stay
//! where it is, so that a loop cut out of a longer sound does not begin and end
//! with a jump that nobody played.

use std::f64::consts::PI;

/// Samples a sum is over, at or below the recording's own speed.
const TAPS: usize = 64;

/// How deep the window stops, against how soon.
const BETA: f64 = 9.5;

/// Places between two samples that are worked out, for a speed at which every
/// sample falls on a place of its own. Between two of them it is a straight
/// line, which is out by less than -110 dB.
const PLACES: usize = 512;

/// Sums are added up in as many columns as four registers have.
const WIDE: usize = 16;

/// `samples`, recorded at `from` a second, as they would have been at `to`.
pub fn to_rate(samples: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || from == 0 || to == 0 || samples.is_empty() {
        return samples.to_vec();
    }
    let up = f64::from(from) / f64::from(to);
    let long = (samples.len() as f64 / up).round().max(1.0) as usize;
    let shared = shared(from, to);
    let (step, places) = (u64::from(from / shared), u64::from(to / shared));
    if places > PLACES as u64 {
        return at_speed(samples, up, long);
    }
    // Every sample falls on one of a few places, exactly.
    let kernel = Kernel::new(places as usize, up);
    let each = |i: u64| {
        let at = i * step;
        kernel.sum(samples, (at / places) as i64, (at % places) as usize)
    };
    (0..long as u64).map(each).collect()
}

/// `long` samples, each `speed` samples of `samples` on from the one before.
pub(crate) fn at_speed(samples: &[f32], speed: f64, long: usize) -> Vec<f32> {
    let kernel = Kernel::new(PLACES, speed);
    let each = |i: usize| {
        let at = i as f64 * speed;
        let place = at.fract() * PLACES as f64;
        let (whole, near) = (at as i64, place as usize);
        let [a, b] = [near, near + 1].map(|p| kernel.sum(samples, whole, p));
        a + (b - a) * place.fract() as f32
    };
    (0..long).map(each).collect()
}

/// The greatest number that goes into both.
fn shared(mut a: u32, mut b: u32) -> u32 {
    while b > 0 {
        (a, b) = (b, a % b);
    }
    a
}

/// What each sample around a place counts for, at each of the places between
/// two samples.
struct Kernel {
    taps: usize,
    rows: Vec<f32>,
}

impl Kernel {
    /// For what is read `up` samples at a time.
    fn new(places: usize, up: f64) -> Self {
        let up = up.max(1.0);
        let half = TAPS as f64 / 2.0 * up;
        let taps = (2.0 * half / WIDE as f64).ceil() as usize * WIDE;
        let top = bessel(BETA);
        let mut rows = Vec::with_capacity((places + 1) * taps);
        let mut row = vec![0.0f64; taps];
        for place in 0..=places {
            let between = place as f64 / places as f64;
            for (k, r) in row.iter_mut().enumerate() {
                let x = k as f64 - (taps / 2 - 1) as f64 - between;
                let window = (1.0 - (x / half).powi(2)).max(0.0).sqrt();
                *r = match window > 0.0 {
                    true => sinc(x / up) * bessel(BETA * window) / top,
                    false => 0.0,
                };
            }
            // As loud at every place: what is steady stays steady.
            let sum: f64 = row.iter().sum();
            rows.extend(row.iter().map(|r| (r / sum) as f32));
        }
        Self { taps, rows }
    }

    /// What is `place` places on from sample `whole` of `x`.
    fn sum(&self, x: &[f32], whole: i64, place: usize) -> f32 {
        let row = &self.rows[place * self.taps..][..self.taps];
        let first = whole - (self.taps / 2 - 1) as i64;
        if first >= 0 && first as usize + self.taps <= x.len() {
            return times(row, &x[first as usize..][..self.taps]);
        }
        let last = x.len() as i64 - 1;
        let near = |k: usize| x[(first + k as i64).clamp(0, last) as usize];
        let near: Vec<f32> = (0..self.taps).map(near).collect();
        times(row, &near)
    }
}

fn times(row: &[f32], x: &[f32]) -> f32 {
    let mut sums = [0.0f32; WIDE];
    for (row, x) in row.chunks_exact(WIDE).zip(x.chunks_exact(WIDE)) {
        for k in 0..WIDE {
            sums[k] += row[k] * x[k];
        }
    }
    sums.iter().sum()
}

fn sinc(x: f64) -> f64 {
    match x.abs() < 1e-9 {
        true => 1.0,
        // A whole number of samples away it is nothing, and not nearly nothing.
        false if x == x.round() => 0.0,
        false => (PI * x).sin() / (PI * x),
    }
}

/// The modified Bessel function of the first kind, order nought.
fn bessel(x: f64) -> f64 {
    let q = x * x / 4.0;
    let (mut sum, mut term) = (1.0, 1.0);
    for k in 1..60 {
        term *= q / (k * k) as f64;
        sum += term;
        if term < 1e-14 * sum {
            break;
        }
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f64, rate: f64, n: usize) -> Vec<f32> {
        let turn = std::f64::consts::TAU * hz / rate;
        (0..n).map(|i| (turn * i as f64).sin() as f32).collect()
    }

    /// How loud the middle of `x` is in dB, and what is left of it when a tone of
    /// `turn` a sample is taken out.
    fn split(x: &[f32], turn: f64) -> (f64, f64) {
        let mid = &x[x.len() / 4..x.len() * 3 / 4];
        // A window with nothing outside its middle that matters here.
        let window = |i: usize| {
            let w = std::f64::consts::TAU * i as f64 / mid.len() as f64;
            0.36358 - 0.48918 * w.cos() + 0.13660 * (2.0 * w).cos() - 0.01064 * (3.0 * w).cos()
        };
        let all: f64 = (0..mid.len()).map(window).sum();
        let part = |f: fn(f64) -> f64| {
            let each = mid.iter().enumerate();
            let sum = each.map(|(i, x)| window(i) * f64::from(*x) * f(turn * i as f64));
            2.0 * sum.sum::<f64>() / all
        };
        let (a, b) = (part(f64::sin), part(f64::cos));
        let left = |(i, x): (usize, &f32)| {
            let t = turn * i as f64;
            (f64::from(*x) - a * t.sin() - b * t.cos()).powi(2)
        };
        let left = mid.iter().enumerate().map(left).sum::<f64>() / mid.len() as f64;
        let db = |power: f64| 10.0 * power.max(1e-30).log10();
        (db(a * a + b * b), db(2.0 * left))
    }

    #[test]
    fn at_another_rate_a_tone_is_the_same_tone_and_nothing_else() {
        let rates = [
            (44_100, 48_000),
            (48_000, 44_100),
            (96_000, 44_100),
            (22_050, 48_000),
            (44_100, 192_000),
            // No rate anybody has, but nothing says that it may not be.
            (44_056, 47_999),
        ];
        for (from, to) in rates {
            let (was, is) = (f64::from(from), f64::from(to));
            for share in [0.01, 0.2, 0.5, 0.8, 0.9] {
                let hz = share * was.min(is) / 2.0;
                let out = to_rate(&tone(hz, was, from as usize / 2), from, to);
                assert_eq!(out.len(), (is * 0.5).round() as usize, "{from} to {to}");
                let (loud, false_) = split(&out, std::f64::consts::TAU * hz / is);
                assert!(loud.abs() < 0.01, "{from} to {to}, {hz}: {loud} dB");
                assert!(
                    false_ < -90.0,
                    "{from} to {to}, {hz}: {false_} dB beside it"
                );
            }
        }
    }

    #[test]
    fn what_the_new_rate_has_no_room_for_is_gone_and_not_folded_back() {
        for hz in [24_100.0, 30_000.0, 40_000.0] {
            let out = to_rate(&tone(hz, 96_000.0, 48_000), 96_000, 44_100);
            let mid = &out[out.len() / 4..out.len() * 3 / 4];
            let most = mid.iter().fold(0.0f32, |m, x| m.max(x.abs()));
            assert!(most < 6.3e-5, "{hz}: {most}");
        }
    }

    #[test]
    fn what_is_steady_is_steady_to_both_ends() {
        for (from, to) in [(44_100, 48_000), (48_000, 44_100), (48_000, 8_000)] {
            let out = to_rate(&[0.5; 300], from, to);
            assert!(out.iter().all(|x| (x - 0.5).abs() < 1e-6), "{from} {to}");
        }
        assert_eq!(to_rate(&[1.0; 4], 48_000, 48_000), [1.0; 4]);
        assert!(to_rate(&[], 44_100, 48_000).is_empty());
        assert_eq!(to_rate(&[0.25], 44_100, 48_000), [0.25]);
    }

    #[test]
    fn half_as_fast_goes_through_every_sample_there_was() {
        let x = tone(1_000.0, 48_000.0, 500);
        let slow = at_speed(&x, 0.5, 1_000);
        for (i, x) in x.iter().enumerate() {
            assert!((slow[2 * i] - x).abs() < 1e-6, "{i}");
        }
    }
}
