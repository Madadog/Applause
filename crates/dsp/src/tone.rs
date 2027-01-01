//! **The tone of a piece of music, and an equalizer that brings one nearer another.**
//!
//! A tone is how loud each third of an octave is beside the rest, on average over what is
//! loud in it ([`Ear`]): a mix with too much bass has too much of it in the chorus, and
//! what the quiet beginning is like says nothing of that.
//!
//! What lies between two of them is not copied. Songs differ in their keys and in what
//! plays, which is narrow, and in their balance, which is broad; so the difference is
//! spread over an octave or so, and held to what a person would turn a knob by. What comes
//! of it is the eight bands of an ordinary equalizer ([`fit`]), to be looked at and
//! changed.

use applause_plugin::Plugin as _;

use crate::effects::eq::{self, Band, Field, Kind, Response};
use crate::fft::Real;

/// How many thirds of an octave there are, and where the first is, in Hz.
pub const THIRDS: usize = 28;
const FIRST: f32 = 31.5;

/// How much is taken apart at once.
const SIZE: usize = 8_192;
/// How far under the loudest moment one still counts, in dB.
const LOUD: f32 = 20.0;

/// The most it is brought up or down by anywhere, in dB, before it is said how far of the
/// way to go.
const MOST: f32 = 12.0;

/// Where the bands stand, and how wide. The ends are shelves, so that what is outside them
/// goes along.
const STAND: [(Kind, f32, f32); eq::BANDS] = [
    (Kind::LowShelf, 60.0, 0.7),
    (Kind::Bell, 125.0, 0.9),
    (Kind::Bell, 280.0, 0.9),
    (Kind::Bell, 620.0, 0.9),
    (Kind::Bell, 1_400.0, 0.9),
    (Kind::Bell, 3_000.0, 0.9),
    (Kind::Bell, 6_200.0, 0.9),
    (Kind::HighShelf, 11_000.0, 0.7),
];

/// How loud each third of an octave is, in dB, and none of them by itself: only beside each
/// other do they say anything.
pub type Tone = [f32; THIRDS];

/// The middle of a third, in Hz.
pub fn middle(third: usize) -> f32 {
    FIRST * 2f32.powf(third as f32 / 3.0)
}

/// Listens to a piece of music, a stretch at a time.
pub struct Ear {
    rate: f32,
    fft: Real,
    window: Vec<f32>,
    /// How loud each moment was, and every third in it.
    moments: Vec<(f32, [f32; THIRDS])>,
}

impl Ear {
    pub fn new(rate: f32) -> Self {
        let hann = |k: usize| 0.5 - 0.5 * (std::f32::consts::TAU * k as f32 / SIZE as f32).cos();
        Self { rate, fft: Real::new(SIZE), window: (0..SIZE).map(hann).collect(), moments: Vec::new() }
    }

    /// One stretch of it.
    pub fn hear(&mut self, l: &[f32], r: &[f32]) {
        let bins = SIZE / 2 + 1;
        let (mut re, mut im, mut sound) = (vec![0.0; bins], vec![0.0; bins], vec![0.0; SIZE]);
        let hz = self.rate / SIZE as f32;
        let half = 2f32.powf(1.0 / 6.0);
        for (l, r) in l.chunks_exact(SIZE).zip(r.chunks_exact(SIZE)) {
            let mut each = [0.0f32; THIRDS];
            for side in [l, r] {
                let x = side.iter().zip(&self.window);
                sound.iter_mut().zip(x).for_each(|(s, (x, w))| *s = x * w);
                self.fft.forward(&sound, &mut re, &mut im);
                for (k, sum) in each.iter_mut().enumerate() {
                    let (from, to) = (middle(k) / half / hz, middle(k) * half / hz);
                    // A low one is only a few bins wide, and begins and ends within them.
                    for bin in from.floor() as usize..=(to.ceil() as usize).min(bins - 1) {
                        let (a, b) = ((bin as f32 - 0.5).max(from), (bin as f32 + 0.5).min(to));
                        *sum += (b - a).max(0.0) * (re[bin] * re[bin] + im[bin] * im[bin]);
                    }
                }
            }
            self.moments.push((each.iter().sum(), each));
        }
    }

    /// What it was like. `None` if nothing was heard.
    pub fn tone(&self) -> Option<Tone> {
        let most = self.moments.iter().fold(0.0f32, |m, x| m.max(x.0));
        let least = most * 10f32.powf(-LOUD / 10.0);
        let loud = || self.moments.iter().filter(|x| x.0 >= least && x.0 > 1e-6);
        let many = loud().count();
        (many > 0).then(|| {
            std::array::from_fn(|k| {
                let sum: f32 = loud().map(|(_, each)| each[k]).sum();
                10.0 * (sum / many as f32 + most * 1e-9).log10()
            })
        })
    }
}

/// What is to be added to `from` in each third for it to be like `to`, broadly and no more
/// than is sensible, with neither louder.
pub fn between(from: &Tone, to: &Tone) -> Tone {
    let off: Tone = std::array::from_fn(|k| to[k] - from[k]);
    let spread = |k: usize| {
        let near = (0..THIRDS).map(|j| {
            let far = (j as f32 - k as f32) / 2.0;
            ((-0.5 * far * far).exp(), off[j])
        });
        let (weight, sum) = near.fold((0.0, 0.0), |(w, s), (by, x)| (w + by, s + by * x));
        sum / weight
    };
    let broad: Tone = std::array::from_fn(spread);
    let mean = mean(&broad);
    broad.map(|x| (x - mean).clamp(-MOST, MOST))
}

/// The middle of it where most of what is heard is, from 100 Hz to 6 kHz.
fn mean(of: &Tone) -> f32 {
    let (sum, many) = (0..THIRDS)
        .filter(|k| (100.0..6_000.0).contains(&middle(*k)))
        .fold((0.0, 0.0), |(s, n), k| (s + of[k], n + 1.0));
    sum / many
}

/// The eight bands that come nearest to this, at a rate. A tenth of a dB is as fine as
/// they are set.
pub fn fit(want: &Tone, rate: f32) -> [Band; eq::BANDS] {
    let mut bands = eq::Settings::default().bands;
    for (band, (kind, freq, q)) in bands.iter_mut().zip(STAND) {
        (band.on, band.kind, band.freq, band.q, band.gain) = (true, kind, freq, q, 0.0);
    }
    // What a dB of each does everywhere is nearly the same whatever it stands at, so a few
    // turns of least squares on what is left get there.
    for _ in 0..4 {
        let is = of(&bands, rate);
        let left: Tone = std::array::from_fn(|k| want[k] - is[k]);
        let does: Vec<Tone> = bands
            .iter()
            .map(|band| {
                let (more, now) = (Response::of(band, 1.0, rate), Response::of(band, 0.0, rate));
                std::array::from_fn(|k| more.at(middle(k)) - now.at(middle(k)))
            })
            .collect();
        let by = solve(&does, &left);
        for (band, by) in bands.iter_mut().zip(by) {
            band.gain = (band.gain + by).clamp(-MOST, MOST);
        }
    }
    for band in &mut bands {
        band.gain = (band.gain * 10.0).round() / 10.0;
    }
    bands
}

/// What these bands do in the middle of each third, in dB.
pub fn of(bands: &[Band; eq::BANDS], rate: f32) -> Tone {
    let each: Vec<Response> =
        bands.iter().filter(|b| b.on).map(|b| Response::of(b, 0.0, rate)).collect();
    std::array::from_fn(|k| each.iter().map(|r| r.at(middle(k))).sum())
}

/// Whether these are bands that [`fit`] made, wherever their gains stand.
pub fn is_fitted(bands: &[Band; eq::BANDS]) -> bool {
    bands.iter().zip(STAND).all(|(b, (kind, freq, q))| {
        b.on && b.kind == kind && (b.freq / freq - 1.0).abs() < 1e-3 && (b.q / q - 1.0).abs() < 1e-3
    })
}

/// How an equalizer stands, from those of its parameters that were ever set.
pub fn stands(set: impl Fn(u32) -> Option<f32>) -> eq::Settings {
    let starts = eq::Equalizer::new().params();
    eq::Settings::read(|id| {
        let start = || starts.iter().find(|p| p.id == id).map_or(0.0, |p| p.value);
        set(id).unwrap_or_else(start)
    })
}

/// What an equalizer's parameters are for these bands.
pub fn params(bands: &[Band; eq::BANDS]) -> Vec<(u32, f32)> {
    let each = bands.iter().enumerate().flat_map(|(n, b)| {
        [
            (eq::param(n, Field::On), 1.0),
            (eq::param(n, Field::Kind), b.kind as u8 as f32),
            (eq::param(n, Field::Freq), b.freq),
            (eq::param(n, Field::Gain), b.gain),
            (eq::param(n, Field::Q), b.q),
        ]
    });
    each.collect()
}

/// How much of each of `does` comes nearest to `want`, each held back a little so that two
/// neighbours do not pull against each other.
fn solve(does: &[Tone], want: &Tone) -> Vec<f32> {
    let n = does.len();
    let dot = |a: &Tone, b: &Tone| a.iter().zip(b).map(|(a, b)| f64::from(a * b)).sum::<f64>();
    let mut m: Vec<Vec<f64>> = does
        .iter()
        .enumerate()
        .map(|(i, a)| {
            let mut row: Vec<f64> = does.iter().map(|b| dot(a, b)).collect();
            row[i] += 0.15;
            row.push(dot(a, want));
            row
        })
        .collect();
    for i in 0..n {
        let pivot = m[i].clone();
        for (j, row) in m.iter_mut().enumerate() {
            if j != i {
                let by = row[i] / pivot[i];
                row.iter_mut().zip(&pivot).for_each(|(x, p)| *x -= by * p);
            }
        }
    }
    m.iter().enumerate().map(|(i, row)| (row[n] / row[i]) as f32).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f32 = 48_000.0;

    /// Noise that falls by this much an octave, in dB.
    fn falling(by: f32, n: usize) -> Vec<f32> {
        let mut seed = 7u32;
        let mut out = vec![0.0f32; n];
        // Tones close together, each as loud as it is to be there.
        for k in 0..300 {
            let hz = 28.0 * 2f32.powf(k as f32 * 9.4 / 300.0);
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let at = (seed >> 8) as f32 / (1 << 24) as f32 * std::f32::consts::TAU;
            let loud = 0.01 * 10f32.powf(-by * (hz / 1_000.0).log2() / 20.0);
            let turn = std::f32::consts::TAU * hz / RATE;
            out.iter_mut().enumerate().for_each(|(i, x)| *x += loud * (turn * i as f32 + at).sin());
        }
        out
    }

    fn tone(x: &[f32]) -> Tone {
        let mut ear = Ear::new(RATE);
        ear.hear(x, x);
        ear.tone().unwrap()
    }

    #[test]
    fn a_tone_is_what_falls_as_it_does_whatever_its_level() {
        let even = tone(&falling(0.0, 100_000));
        let dark = tone(&falling(3.0, 100_000).iter().map(|x| x * 0.1).collect::<Vec<_>>());
        let off = between(&even, &dark);
        // A dB for every third, down.
        for k in 5..23 {
            let by = off[k + 1] - off[k];
            assert!((by + 1.0).abs() < 0.35, "{k}: {by}");
        }
        assert!(Ear::new(RATE).tone().is_none());
    }

    #[test]
    fn what_is_soft_says_nothing_of_what_is_loud() {
        let loud = falling(0.0, 100_000);
        let mut both: Vec<f32> = falling(6.0, 100_000).iter().map(|x| x * 0.005).collect();
        both.extend(&loud);
        let off = between(&tone(&loud), &tone(&both));
        // The one moment that has some of both in it is all there is.
        assert!(off.iter().all(|x| x.abs() < 0.7), "{off:?}");
    }

    #[test]
    fn eight_bands_come_near_what_is_broad() {
        let lean: Tone = std::array::from_fn(|k| (k as f32 - 14.0) * 0.4);
        let scooped: Tone = std::array::from_fn(|k| -6.0 * (-((k as f32 - 12.0) / 5.0).powi(2)).exp());
        for want in [lean, scooped, [0.0; THIRDS]] {
            let bands = fit(&want, RATE);
            let is = of(&bands, RATE);
            let worst = (0..THIRDS - 1).map(|k| (is[k] - want[k]).abs()).fold(0.0, f32::max);
            assert!(worst < 0.8, "{worst}: {want:?} {is:?}");
            assert!(is_fitted(&bands));
        }
        assert!(!is_fitted(&eq::Settings::default().bands));
    }

    #[test]
    fn a_difference_is_broad_and_within_reason() {
        let flat = [0.0; THIRDS];
        let mut peak = flat;
        peak[14] = 30.0;
        let off = between(&flat, &peak);
        assert!(off[14] < 7.0 && off.iter().all(|x| x.abs() <= MOST));
        let mut steep = flat;
        steep[..8].fill(-60.0);
        assert!(between(&flat, &steep).iter().all(|x| x.abs() <= MOST));
    }
}
