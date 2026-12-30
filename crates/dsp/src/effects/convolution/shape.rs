//! **Working an impulse response over**, off the audio thread: read it at
//! another rate, let its bands die away faster or slower, open and close it,
//! turn it round, and put it at the level everything else is at.
//!
//! A response is held as what each side sends to each: two of them, or four in
//! the order [`Ir::new`](super::engine::Ir::new) takes them.

use std::f32::consts::{PI, TAU};

use super::super::common::ease;
use super::alike;
use super::fourier::{Fourier, Lanes, Pair};

/// The bands a decay is known in: an octave each, from 62.5 Hz to 16 kHz.
pub const BANDS: usize = 9;

/// The middle of each, in Hz.
pub const CENTRES: [f32; BANDS] = [
    62.5, 125.0, 250.0, 500.0, 1_000.0, 2_000.0, 4_000.0, 8_000.0, 16_000.0,
];

/// Seconds until each band is 60 dB down.
pub type Times = [f32; BANDS];

/// What a decay loses over that long: 60 dB, as a power of e.
const SIXTY: f32 = 6.907_755;

/// A value between those of the bands, over the pitch.
pub fn between(values: &[f32; BANDS], hz: f32) -> f32 {
    let at = alike::log2(hz.max(1.0) / CENTRES[0]).clamp(0.0, 8.0);
    let k = (at as usize).min(BANDS - 2);
    let t = at - k as f32;
    values[k] + (values[k + 1] - values[k]) * t
}

/// One response, however it came to be.
#[derive(Clone, Debug, Default)]
pub struct Sound {
    pub sides: Vec<Vec<f32>>,
    pub rate: f32,
}

impl Sound {
    pub fn frames(&self) -> usize {
        self.sides.iter().map(Vec::len).max().unwrap_or(0)
    }

    pub fn seconds(&self) -> f32 {
        self.frames() as f32 / self.rate.max(1.0)
    }

    pub fn bytes(&self) -> usize {
        self.sides.iter().map(|s| 4 * s.len()).sum()
    }

    /// `times` as long, at another rate: the same thing played slower.
    pub fn stretched(&self, times: f32, rate: f32) -> Sound {
        let ratio = f64::from(times) * f64::from(rate) / f64::from(self.rate);
        let sides = self.sides.iter().map(|s| stretch(s, ratio)).collect();
        Sound { sides, rate }
    }
}

/// `x` read so slowly that it is `ratio` times as long. What is past half of
/// either rate is taken out.
fn stretch(x: &[f32], ratio: f64) -> Vec<f32> {
    if (ratio - 1.0).abs() < 1e-9 || x.is_empty() {
        return x.to_vec();
    }
    /// How finely the kernel is known between two samples.
    const PHASES: usize = 256;
    let cut = ratio.min(1.0) * 0.97;
    let half = (20.0 / cut).ceil() as usize;
    let taps = (2 * half).next_multiple_of(8);
    let half = taps / 2;
    let row = |p: usize| {
        (0..taps).map(move |j| {
            let t = j as f64 - (half as f64 - 1.0) - p as f64 / PHASES as f64;
            let u = std::f64::consts::PI * t * cut;
            let sinc = if u.abs() < 1e-9 { 1.0 } else { u.sin() / u };
            let w = (t / half as f64).clamp(-1.0, 1.0) * std::f64::consts::PI;
            // Blackman: what gets round the corner is 74 dB down.
            let window = 0.42 + 0.5 * w.cos() + 0.08 * (2.0 * w).cos();
            (cut * sinc * window) as f32
        })
    };
    let table: Vec<f32> = (0..=PHASES).flat_map(row).collect();
    let mut long = vec![0.0f32; half];
    long.extend_from_slice(x);
    long.resize(x.len() + 2 * taps + 8, 0.0);
    let n = (x.len() as f64 * ratio).ceil() as usize;
    (0..n)
        .map(|i| {
            let at = i as f64 / ratio;
            let k = at as usize;
            let p = (at - k as f64) * PHASES as f64;
            let (row, t) = (p as usize, p.fract() as f32);
            let (a, b) = (
                &table[row * taps..][..taps],
                &table[(row + 1) * taps..][..taps],
            );
            let x = &long[(k + 1).min(long.len() - taps)..][..taps];
            let mut sum = [0.0f32; 8];
            for ((x, a), b) in x
                .chunks_exact(8)
                .zip(a.chunks_exact(8))
                .zip(b.chunks_exact(8))
            {
                for j in 0..8 {
                    sum[j] += x[j] * (a[j] + (b[j] - a[j]) * t);
                }
            }
            sum.iter().sum()
        })
        .collect()
}

/// How a window of sound is cut out for a transform, a quarter of a window
/// after the last.
struct Frames {
    fourier: Fourier,
    window: Vec<f32>,
    n: usize,
}

impl Frames {
    /// Some 20 ms at any rate.
    fn new(rate: f32) -> Self {
        let n = ((0.0215 * rate) as usize)
            .next_power_of_two()
            .clamp(256, 8_192);
        let window = (0..n)
            .map(|k| alike::sin(PI * k as f32 / n as f32))
            .collect();
        Self {
            fourier: Fourier::new(n),
            window,
            n,
        }
    }

    fn read(&self, lanes: Lanes, pair: [&[f32]; 2], from: isize, z: &mut Pair, spare: &mut Pair) {
        for (z, x) in z.iter_mut().zip(pair) {
            z.fill(0.0);
            let skip = (-from).max(0) as usize;
            let at = from.max(0) as usize;
            let x = x.get(at..).unwrap_or(&[]);
            for ((z, x), w) in z[skip..].iter_mut().zip(x).zip(&self.window[skip..]) {
                *z = x * w;
            }
        }
        self.fourier.forward(lanes, z, spare);
    }
}

/// Weigh every frequency of `sides` at every moment: `gains` is told the time,
/// in seconds, and sets one for each bin, which is `bin` Hz wide.
pub fn weigh(sides: &mut [Vec<f32>], rate: f32, mut gains: impl FnMut(f32, f32, &mut [f32])) {
    let (frames, lanes) = (Frames::new(rate), Lanes::here());
    let n = frames.n;
    let hop = n / 4;
    let long = sides.iter().map(Vec::len).max().unwrap_or(0);
    let mut all: Vec<Vec<f32>> = Vec::new();
    let mut from = hop as isize - n as isize;
    while from < long as isize {
        let mut g = vec![1.0; n / 2 + 1];
        gains(
            ((from + n as isize / 2) as f32 / rate).max(0.0),
            rate / n as f32,
            &mut g,
        );
        all.push(g);
        from += hop as isize;
    }
    let mut z: Pair = [vec![0.0; n], vec![0.0; n]];
    let mut spare = z.clone();
    let none = Vec::new();
    for pair in sides.chunks_mut(2) {
        let was = [&pair[0], pair.get(1).unwrap_or(&none)].map(Vec::clone);
        pair.iter_mut().for_each(|s| s.fill(0.0));
        for (k, g) in all.iter().enumerate() {
            let from = hop as isize * (k as isize + 1) - n as isize;
            frames.read(lanes, [&was[0], &was[1]], from, &mut z, &mut spare);
            for part in &mut z {
                let (up, down) = part.split_at_mut(n / 2 + 1);
                up.iter_mut().zip(g).for_each(|(z, g)| *z *= g);
                let mirrored = down.iter_mut().rev().zip(&g[1..]);
                mirrored.for_each(|(z, g)| *z *= g);
            }
            frames.fourier.back(lanes, &mut z, &mut spare);
            // Four windows, squared, come to two everywhere.
            let scale = 0.5 / n as f32;
            for (out, z) in pair.iter_mut().zip(&z) {
                let skip = (-from).max(0) as usize;
                let at = (from.max(0) as usize).min(out.len());
                for ((o, z), w) in out[at..]
                    .iter_mut()
                    .zip(&z[skip..])
                    .zip(&frames.window[skip..])
                {
                    *o += z * w * scale;
                }
            }
        }
    }
}

/// How each band of `was` is to die away in `then` instead.
pub fn decay(sides: &mut [Vec<f32>], rate: f32, was: &Times, then: &Times, knees: &Times) {
    let mut each: Vec<[f32; 3]> = Vec::new();
    weigh(sides, rate, |t, bin, gains| {
        if each.is_empty() {
            each.extend((0..gains.len()).map(|k| {
                let hz = k as f32 * bin;
                let (was, then) = (between(was, hz).max(0.01), between(then, hz).max(0.01));
                let knee = between(knees, hz);
                [SIXTY / was - SIXTY / then, SIXTY / then, knee]
            }));
        }
        for (g, [by, falls, knee]) in gains.iter_mut().zip(&each) {
            // From where a recording has nothing left but its own noise on,
            // that noise dies away as the sound would have.
            let loses = by * t.min(*knee) - falls * (t - knee).max(0.0);
            *g = alike::exp(loses.min(12.0));
        }
    });
}

/// How many bands the picture has, a third of an octave each.
pub const ROWS: usize = 30;

/// The middle of each, in Hz.
pub fn row_hz(row: f32) -> f32 {
    25.0 * alike::powf(2.0, row / 3.0)
}

/// **What a response does over time**, for the window to draw and for whoever
/// has to know how loud it is.
#[derive(Clone, Debug, Default)]
pub struct Picture {
    /// Seconds from one column to the next.
    pub step: f32,
    /// For each column, how much of the power of white noise it lets by in each
    /// band: all columns together are how loud it is there.
    pub columns: Vec<[f32; ROWS]>,
}

impl Picture {
    /// Of what comes out on either side with as much going in on both, in at
    /// most `most` columns.
    pub fn of(sides: &[Vec<f32>], rate: f32, most: usize) -> Self {
        let (frames, lanes) = (Frames::new(rate), Lanes::here());
        let n = frames.n;
        let hop = n / 2;
        let long = sides.iter().map(Vec::len).max().unwrap_or(0);
        let count = long.div_ceil(hop) + 1;
        let per = count.div_ceil(most.max(1));
        let mut columns = vec![[0.0f32; ROWS]; count.div_ceil(per)];
        let bin = rate / n as f32;
        // Which bins are a band's, and what part of them.
        let edges: Vec<(f32, f32)> = (0..ROWS)
            .map(|r| {
                let (a, b) = (row_hz(r as f32 - 0.5) / bin, row_hz(r as f32 + 0.5) / bin);
                (a, b.max(a + 1.0))
            })
            .collect();
        let mut z: Pair = [vec![0.0; n], vec![0.0; n]];
        let mut spare = z.clone();
        let mut sums = vec![0.0f32; n / 2 + 2];
        // Two halves of a window, squared, come to one; and both sides of the
        // output are looked at.
        let scale = 0.5 * if sides.len() == 1 { 2.0 } else { 1.0 };
        for pair in sides.chunks(2) {
            let second = pair.get(1).map_or(&[][..], |s| &s[..]);
            for k in 0..count {
                let from = hop as isize * (k as isize - 1);
                frames.read(lanes, [&pair[0], second], from, &mut z, &mut spare);
                let mut sum = 0.0f32;
                for b in 0..=n / 2 {
                    let m = (n - b) % n;
                    let p = |k: usize| z[0][k] * z[0][k] + z[1][k] * z[1][k];
                    sums[b] = sum;
                    sum += 0.5 * (p(b) + p(m));
                }
                sums[n / 2 + 1] = sum;
                let upto = |x: f32| {
                    let x = (x + 0.5).clamp(0.0, n as f32 / 2.0);
                    let k = x as usize;
                    sums[k] + (sums[k + 1] - sums[k]) * x.fract()
                };
                for (out, (a, b)) in columns[k / per].iter_mut().zip(&edges) {
                    *out += scale * (upto(*b) - upto(*a)) / (b - a);
                }
            }
        }
        Self {
            step: (per * hop) as f32 / rate,
            columns,
        }
    }

    /// How loud it makes a sound with as much in every octave, as heard: 1 for
    /// a response that does nothing.
    pub fn loudness(&self) -> f32 {
        let (mut sum, mut all) = (0.0, 0.0);
        for r in 0..ROWS {
            let hz = row_hz(r as f32);
            // The weighting loudness is measured with, near enough: nothing
            // under 40 Hz, and 4 dB more over 2 kHz.
            let low = 1.0 / (1.0 + (45.0 / hz).powi(4));
            let high = 1.0 + 1.5 / (1.0 + (1_700.0 / hz).powi(4));
            let top = if hz < 17_000.0 { 1.0 } else { 0.0 };
            let weight = low * high * top;
            all += weight;
            sum += weight * self.columns.iter().map(|c| c[r]).sum::<f32>();
        }
        sum / all
    }

    /// The power of each column over all the bands.
    pub fn power(&self) -> Vec<f32> {
        let bands = |c: &[f32; ROWS]| c.iter().sum::<f32>() / ROWS as f32;
        self.columns.iter().map(bands).collect()
    }

    /// How long each octave takes to be 60 dB down, going by its first 25 or so
    /// after the first 5, and when all that is left of it is noise.
    pub fn times(&self) -> (Times, Times) {
        let mut times = [0.3; BANDS];
        let mut knees = [f32::MAX; BANDS];
        for b in 0..BANDS {
            let middle = (3.0 * alike::log2(CENTRES[b] / 25.0)).round() as usize;
            let rows = middle.saturating_sub(1)..(middle + 2).min(ROWS);
            let at = |c: &[f32; ROWS]| c[rows.clone()].iter().sum::<f32>();
            let power: Vec<f32> = self.columns.iter().map(at).collect();
            let n = power.len();
            // The last tenth is all noise, if there is any.
            let tail = &power[n - (n / 10).max(1)..];
            let floor = tail.iter().sum::<f32>() / tail.len() as f32;
            let most = power.iter().copied().fold(0.0, f32::max);
            if most <= 0.0 {
                continue;
            }
            let noisy = n >= 40 && floor > most * 1e-9;
            let floor = if noisy { floor } else { 0.0 };
            let knee = power.iter().rposition(|p| *p > 4.0 * floor).unwrap_or(0);
            if noisy {
                knees[b] = knee as f32 * self.step;
            }
            let mut left = 0.0f64;
            let mut sums = vec![0.0f64; n + 1];
            for k in (0..=knee).rev() {
                left += f64::from((power[k] - floor).max(0.0));
                sums[k] = left;
            }
            let db = |k: usize| 10.0 * (sums[k] / left.max(1e-30)).max(1e-30).log10();
            let when = |down: f64| (0..n).find(|k| db(*k) < down).unwrap_or(n);
            let lowest = db(knee.saturating_sub(1)).max(-30.0);
            let (from, to) = (when(-5.0), when(lowest.max(-30.0)));
            // A straight line through what is between them.
            let (mut sx, mut sy, mut sxx, mut sxy, mut m) = (0.0, 0.0, 0.0, 0.0, 0.0);
            for k in from..to {
                let (x, y) = (k as f64 * f64::from(self.step), db(k));
                (sx, sy) = (sx + x, sy + y);
                (sxx, sxy) = (sxx + x * x, sxy + x * y);
                m += 1.0;
            }
            let slope = (m * sxy - sx * sy) / (m * sxx - sx * sx);
            times[b] = match m >= 2.0 && slope < -0.1 {
                true => (-60.0 / slope) as f32,
                false => (when(-20.0) as f32 * self.step * 3.0).max(self.step),
            }
            .clamp(0.02, 60.0);
        }
        (times, knees)
    }
}

/// Where the sound of a recording begins: the first sample that is a hundredth
/// of its loudest or more, less a moment for what leads up to it.
pub fn begins(sides: &[Vec<f32>], rate: f32) -> usize {
    let peak = |s: &Vec<f32>| s.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    let most = sides.iter().map(peak).fold(0.0, f32::max);
    let first = |s: &Vec<f32>| s.iter().position(|x| x.abs() > most * 0.01);
    let at = sides.iter().filter_map(first).min().unwrap_or(0);
    at.saturating_sub((0.0002 * rate) as usize)
}

/// Fade the last `n` samples out.
pub fn close(side: &mut [f32], n: usize) {
    let n = n.min(side.len());
    let from = side.len() - n;
    for (k, x) in side[from..].iter_mut().enumerate() {
        *x *= ease(1.0 - (k as f32 + 1.0) / n as f32);
    }
}

/// Noise that is the same every time.
#[derive(Clone, Copy)]
pub struct Dice(u32);

impl Dice {
    pub fn new(seed: u32) -> Self {
        Self(seed.wrapping_mul(2_654_435_761) | 1)
    }

    /// From 0 to 1.
    pub fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / (1u32 << 24) as f32
    }

    /// From -1 to 1.
    pub fn either(&mut self) -> f32 {
        2.0 * self.next() - 1.0
    }

    /// As noise is: near nothing mostly, and 1 on average, squared.
    pub fn noise(&mut self) -> f32 {
        // Of three together, each a third squared.
        self.either() + self.either() + self.either()
    }

    /// An angle.
    pub fn turn(&mut self) -> f32 {
        TAU * self.next()
    }
}
