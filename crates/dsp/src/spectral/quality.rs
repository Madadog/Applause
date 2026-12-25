//! **How much work a voice is given**: three settings of the same engine, and
//! what each costs.
//!
//! | | hop | transform | kernel | reading between samples | partials | at most |
//! |---|---|---|---|---|---|---|
//! | Eco | 5.3 ms | 1024 | 6 bins, 3-term window (-67 dB) | 4 points | 128 | 512 |
//! | Good | 2.7 ms | 512 | 8 bins, 4-term window (-92 dB) | 12 points | 256 | 1024 |
//! | Best | 1.3 ms | 256 | 8 bins, 4-term window (-92 dB) | 24 points | 512 | 2048 |
//!
//! (at 48 kHz; twice the samples at 96.) The hop is how often the spectrum is
//! looked at again: amplitudes between two looks are straight lines, so a
//! shorter one follows a quick envelope more closely. The transform is four
//! hops long, which is what keeps the window large where a frame is read (see
//! [`super::kernel`]). Its cost per sample hardly changes with its size; what
//! the shorter hop costs is building twice as many frames.
//!
//! The last two columns are how many partials one note may have, and how many
//! components when every partial has copies of itself (unison).

/// One of the three. Stored as its number: 0, 1, 2.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Quality {
    Eco,
    #[default]
    Good,
    Best,
}

impl Quality {
    pub const ALL: [Quality; 3] = [Quality::Eco, Quality::Good, Quality::Best];
    pub const NAMES: [&'static str; 3] = ["Eco", "Good", "Best"];

    pub fn at(v: f32) -> Quality {
        Self::ALL[(v.max(0.0).round() as usize).min(2)]
    }

    pub fn name(self) -> &'static str {
        Self::NAMES[self as usize]
    }
}

/// The numbers of one quality at one sample rate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Setup {
    pub quality: Quality,
    /// Samples between frames.
    pub hop: usize,
    /// Points in the transform: four hops.
    pub size: usize,
    /// Bins either side of a partial that its kernel reaches.
    pub reach: usize,
    /// Points the reading between samples looks at.
    pub taps: usize,
    /// Partials one note may have.
    pub partials: usize,
    /// Components (partials times their copies) one note may have.
    pub components: usize,
    /// A component lower than this many bins is played by the bank of
    /// oscillators instead.
    pub crossover: f32,
    /// A note of no more than this many components is played by the bank
    /// alone, with no transform at all.
    pub few: usize,
    /// The window's cosine terms.
    pub window: &'static [f64],
}

/// Blackman-Harris, three terms (−67 dB) and four (−92 dB): F. J. Harris, "On
/// the use of windows for harmonic analysis with the discrete Fourier
/// transform", Proc. IEEE 66 (1978), table 1.
const THREE: [f64; 3] = [0.42323, 0.49755, 0.07922];
const FOUR: [f64; 4] = [0.35875, 0.48829, 0.14128, 0.01168];

impl Setup {
    /// For `quality` at `rate` samples a second: the times stay the same, so
    /// the samples double with the rate.
    pub fn of(quality: Quality, rate: f32) -> Setup {
        let times = scale(rate);
        let (hop, reach, taps, partials, components, crossover, few, window): (
            usize,
            usize,
            usize,
            usize,
            usize,
            f32,
            usize,
            &'static [f64],
        ) = match quality {
            Quality::Eco => (256, 3, 4, 128, 512, 0.0, 6, &THREE),
            Quality::Good => (128, 4, 12, 256, 1024, 1.0, 10, &FOUR),
            Quality::Best => (64, 4, 24, 512, 2048, 2.0, 16, &FOUR),
        };
        let hop = hop * times;
        Setup {
            quality,
            hop,
            size: 4 * hop,
            reach,
            taps,
            partials,
            components,
            crossover,
            few,
            window,
        }
    }
}

/// How many times 48 kHz `rate` is, as a power of two: 1 at 44.1 and 48 kHz.
pub fn scale(rate: f32) -> usize {
    let times = (rate / 48_000.0).max(1.0);
    1 << (times.log2().round() as u32).min(3)
}

/// The most components any quality has.
pub const MOST: usize = 2048;
/// The most partials.
pub const PARTIALS: usize = 512;
