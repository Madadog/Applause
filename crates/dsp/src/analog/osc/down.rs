//! **Back down** from the rate an oscillator runs at to the rate it is heard
//! at: halving once or twice through half-band low passes.
//!
//! Each half-band stage is a Kaiser-windowed sinc cut at a quarter of its
//! input's rate, so every other tap is zero and the taps either side of the
//! middle are the same: a 79-tap stage costs 21 multiplications an output.
//! The last stage (from twice the rate) passes to 0.208 of its input's rate
//! and stops from 0.292 at 100 dB: 20 and 28 kHz at 96. The first (from four
//! times) has twice as far to go and needs 35 taps. Both are linear in phase:
//! 19.5 samples of the heard rate late at 2x, 23.8 at 4x.
//!
//! All of it is made in [`Down::new`]; changing how many times it divides
//! allocates nothing.

use crate::parts::wide::{on_path, Eight, Path};
use crate::MAX_BLOCK;

/// One half-band stage and what it remembers.
#[derive(Clone, Debug)]
struct Half {
    /// The middle tap.
    centre: f32,
    /// The odd taps out from it, nearest first; the even ones are 0.
    side: Vec<f32>,
    /// The last inputs, then a block of new ones: the first of every two, which
    /// the middle tap falls on, and the second, which all the others do.
    first: Vec<f32>,
    second: Vec<f32>,
}

impl Half {
    fn new(taps: usize, most_in: usize) -> Self {
        debug_assert!(taps % 4 == 3);
        let c = (taps - 1) / 2;
        let atten = 100.0;
        let beta = 0.1102 * (atten - 8.7);
        let i0 = |x: f64| {
            let (mut s, mut t, mut k) = (1.0, 1.0, 1.0);
            while t > 1e-14 * s {
                t *= (x / (2.0 * k)) * (x / (2.0 * k));
                s += t;
                k += 1.0;
            }
            s
        };
        let mut side = Vec::new();
        let mut sum = 0.5;
        for i in (1..=c).step_by(2) {
            let x = i as f64;
            let sinc = (std::f64::consts::PI * x / 2.0).sin() / (std::f64::consts::PI * x / 2.0);
            let r = x / c as f64;
            let w = i0(beta * (1.0 - r * r).max(0.0).sqrt()) / i0(beta);
            let h = 0.5 * sinc * w;
            sum += 2.0 * h;
            side.push(h);
        }
        // Exactly 1 at DC.
        let side = side.iter().map(|h| (h / sum) as f32).collect();
        Self {
            centre: (0.5 / sum) as f32,
            side,
            first: vec![0.0; (taps - 1 + most_in) / 2],
            second: vec![0.0; (taps - 1 + most_in) / 2],
        }
    }

    fn taps(&self) -> usize {
        self.side.len() * 4 - 1
    }

    /// Halves `input` into `out`.
    fn run(&mut self, path: Path, input: &[f32], out: &mut [f32]) {
        let hold = 2 * self.side.len() - 1;
        let n = out.len();
        let (firsts, seconds) = (&mut self.first[hold..][..n], &mut self.second[hold..][..n]);
        for (two, (a, b)) in input
            .as_chunks::<2>()
            .0
            .iter()
            .zip(firsts.iter_mut().zip(seconds))
        {
            [*a, *b] = *two;
        }
        let (centre, side) = (self.centre, &self.side[..]);
        let (first, second) = (&self.first[..hold + n], &self.second[..hold + n]);
        on_path!(
            path,
            halve(centre: f32, side: &[f32], first: &[f32], second: &[f32], out: &mut [f32])
        );
        self.first.copy_within(n..n + hold, 0);
        self.second.copy_within(n..n + hold, 0);
    }

    fn clear(&mut self) {
        self.first.fill(0.0);
        self.second.fill(0.0);
    }
}

/// Every output's sum: the middle, then the taps either side from the nearest
/// out. They are taken sixteen at a time, each added up in that order all the
/// same, so it is what one after another would be, to the bit.
#[inline(always)]
fn halve<E: Eight>(centre: f32, side: &[f32], first: &[f32], second: &[f32], out: &mut [f32]) {
    let near = side.len();
    let eight = |x: &[f32], at: usize| E::of(x[at..].first_chunk().unwrap());
    let (blocks, rest) = out.as_chunks_mut::<16>();
    let mut m = near;
    for y in blocks {
        let mut a = E::all(centre) * eight(first, m);
        let mut b = E::all(centre) * eight(first, m + 8);
        for (i, h) in side.iter().enumerate() {
            let (h, before, after) = (E::all(*h), m - 1 - i, m + i);
            a = a + h * (eight(second, before) + eight(second, after));
            b = b + h * (eight(second, before + 8) + eight(second, after + 8));
        }
        let [to_a, to_b] = y.as_chunks_mut::<8>().0 else {
            unreachable!("two eights in sixteen")
        };
        a.put(to_a);
        b.put(to_b);
        m += 16;
    }
    for y in rest {
        let mut acc = centre * first[m];
        for (i, h) in side.iter().enumerate() {
            acc += h * (second[m - 1 - i] + second[m + i]);
        }
        *y = acc;
        m += 1;
    }
}

/// From 1, 2 or 4 times the rate down to it.
#[derive(Clone, Debug)]
pub struct Down {
    path: Path,
    times: usize,
    /// From four times to twice.
    first: Half,
    /// From twice to once.
    last: Half,
    mid: Vec<f32>,
}

impl Down {
    /// Ready for any of 1, 2 and 4, for blocks of up to [`MAX_BLOCK`] heard
    /// samples.
    pub fn new(times: usize) -> Self {
        let mut d = Self {
            path: Path::best(),
            times: 1,
            first: Half::new(35, MAX_BLOCK * 4),
            last: Half::new(79, MAX_BLOCK * 2),
            mid: vec![0.0; MAX_BLOCK * 2],
        };
        d.set_times(times);
        d
    }

    /// How many times the rate it is given is of the one it gives. Clears what
    /// it remembers.
    pub fn set_times(&mut self, times: usize) {
        self.times = match times {
            0 | 1 => 1,
            2 | 3 => 2,
            _ => 4,
        };
        self.first.clear();
        self.last.clear();
    }

    pub fn times(&self) -> usize {
        self.times
    }

    /// How late it makes what goes through it, in samples of the rate it
    /// gives.
    pub fn delay(&self) -> f32 {
        let last = (self.last.taps() - 1) as f32 / 4.0;
        match self.times {
            1 => 0.0,
            2 => last,
            _ => last + (self.first.taps() - 1) as f32 / 8.0,
        }
    }

    /// `input` is `times` as long as `out`, and `out` at most [`MAX_BLOCK`].
    pub fn run(&mut self, input: &[f32], out: &mut [f32]) {
        let n = out.len();
        debug_assert_eq!(input.len(), n * self.times);
        match self.times {
            1 => out.copy_from_slice(&input[..n]),
            2 => self.last.run(self.path, &input[..2 * n], out),
            _ => {
                let mid = &mut self.mid[..2 * n];
                self.first.run(self.path, &input[..4 * n], mid);
                self.last.run(self.path, mid, out);
            }
        }
    }

    pub fn clear(&mut self) {
        self.first.clear();
        self.last.clear();
    }
}

/// One half-band stage taken a pair of samples at a time, for a part of an
/// oscillator that runs at twice the rate the rest of it does: a Kaiser
/// low pass cut at a quarter of its input's rate, of up to 79 taps.
/// Allocates nothing.
#[derive(Clone, Copy, Debug)]
pub struct Halve {
    ring: [f32; 128],
    now: usize,
    /// Taps either side of the middle, and how many of `side` are used.
    half: usize,
    count: usize,
    /// The middle tap, and every other one out from it (the rest are 0).
    centre: f32,
    side: [f32; 20],
}

impl Halve {
    /// `taps` long (4k + 3, at most 79), with the Kaiser window's `beta`.
    pub fn new(taps: usize, beta: f64) -> Self {
        assert!(taps % 4 == 3 && taps <= 79);
        let half = (taps - 1) / 2;
        let i0 = |x: f64| {
            let (mut s, mut t, mut k) = (1.0, 1.0, 1.0);
            while t > 1e-14 * s {
                t *= (x / (2.0 * k)) * (x / (2.0 * k));
                s += t;
                k += 1.0;
            }
            s
        };
        let count = half.div_ceil(2);
        let mut side = [0.0f64; 20];
        let mut sum = 0.5;
        for (j, h) in side[..count].iter_mut().enumerate() {
            let x = (2 * j + 1) as f64;
            let sinc = (std::f64::consts::PI * x / 2.0).sin() / (std::f64::consts::PI * x / 2.0);
            let r = x / half as f64;
            *h = 0.5 * sinc * i0(beta * (1.0 - r * r).max(0.0).sqrt()) / i0(beta);
            sum += 2.0 * *h;
        }
        Self {
            ring: [0.0; 128],
            now: 0,
            half,
            count,
            centre: (0.5 / sum) as f32,
            side: side.map(|h| (h / sum) as f32),
        }
    }

    /// Two samples at twice the rate in, one out.
    #[inline]
    pub fn run(&mut self, a: f32, b: f32) -> f32 {
        self.ring[self.now & 127] = a;
        self.ring[(self.now + 1) & 127] = b;
        self.now = self.now.wrapping_add(2);
        let mid = self.now.wrapping_sub(1 + self.half);
        let at = |i: usize| self.ring[i & 127];
        let mut y = self.centre * at(mid);
        for (j, h) in self.side[..self.count].iter().enumerate() {
            let d = 2 * j + 1;
            y += h * (at(mid.wrapping_sub(d)) + at(mid.wrapping_add(d)));
        }
        y
    }

    /// Silence, at once.
    pub fn clear(&mut self) {
        self.ring = [0.0; 128];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sine's level through `h`, at `hz` of `rate` (the rate it is given).
    fn through(mut h: Halve, hz: f64, rate: f64) -> f32 {
        let mut peak = 0.0f32;
        for n in 0..4000 {
            let s = |i: usize| (std::f64::consts::TAU * hz * i as f64 / rate).sin() as f32;
            let y = h.run(s(2 * n), s(2 * n + 1));
            if n > 100 {
                peak = peak.max(y.abs());
            }
        }
        20.0 * peak.log10()
    }

    #[test]
    fn halving_passes_the_audible_and_stops_what_would_fold_back() {
        // The folder's, from 192 kHz: what would fold back below 28 kHz.
        let short = Halve::new(19, 7.0);
        for hz in [1_000.0, 20_000.0] {
            assert!(through(short, hz, 192_000.0).abs() < 0.01);
        }
        for hz in [76_000.0, 80_000.0, 95_000.0] {
            let db = through(short, hz, 192_000.0);
            assert!(db < -70.0, "{hz}: {db}");
        }
        // The complex oscillator's at Eco, from 96 kHz: anything that would
        // fold back below 20 kHz.
        let long = Halve::new(59, 0.1102 * (80.0 - 8.7));
        for hz in [1_000.0, 20_000.0] {
            assert!(through(long, hz, 96_000.0).abs() < 0.01);
        }
        // 68 dB at 28 kHz itself, which folds back to 20.
        for (hz, most) in [(28_000.0, -65.0), (30_000.0, -80.0), (47_000.0, -80.0)] {
            let db = through(long, hz, 96_000.0);
            assert!(db < most, "{hz}: {db}");
        }
    }

    fn gain(times: usize, hz: f64, rate: f64) -> f32 {
        let mut d = Down::new(times);
        let n = 256;
        let inner = rate * times as f64;
        let mut peak = 0.0f32;
        let mut t = 0usize;
        for _ in 0..40 {
            let x: Vec<f32> = (0..n * times)
                .map(|i| {
                    (std::f64::consts::TAU * (hz * (t + i) as f64 / inner).fract()).sin() as f32
                })
                .collect();
            t += n * times;
            let mut y = vec![0.0; n];
            d.run(&x, &mut y);
            peak = y.iter().fold(0.0f32, |p, v| p.max(v.abs()));
        }
        peak
    }

    #[test]
    fn however_many_at_once_it_is_the_same_to_the_bit() {
        for path in Path::all() {
            for taps in [35, 79] {
                let mut one = Half::new(taps, 1024);
                let mut many = one.clone();
                let mut seed = 1u32;
                for n in [512, 16, 17, 1, 64, 100, 31, 512, 7] {
                    let x: Vec<f32> = (0..2 * n)
                        .map(|_| {
                            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                            (seed >> 8) as f32 / (1u32 << 23) as f32 - 1.0
                        })
                        .collect();
                    let (mut a, mut b) = (vec![0.0f32; n], vec![0.0f32; n]);
                    for (x, y) in x.chunks(2).zip(&mut a) {
                        one.run(Path::Plain, x, std::slice::from_mut(y));
                    }
                    many.run(path, &x, &mut b);
                    assert_eq!(a, b, "{path:?}, {taps} taps, {n} at once");
                }
            }
        }
    }

    #[test]
    fn what_is_heard_passes_and_what_would_fold_back_does_not() {
        for times in [2, 4] {
            assert!((gain(times, 1000.0, 48_000.0) - 1.0).abs() < 0.01);
            assert!((gain(times, 19_000.0, 48_000.0) - 1.0).abs() < 0.02);
            // 30 kHz at 96 would come back at 18.
            assert!(gain(times, 30_000.0, 48_000.0) < 1e-4, "{times}");
            assert!(gain(times, 70_000.0 * times as f64 / 4.0 + 1.0, 48_000.0) < 1e-4);
        }
    }
}
