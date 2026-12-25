//! **Filters that are only a curve**: how loud each partial is let through,
//! worked out at its own frequency, exactly, with nothing to ring or to go
//! unstable however fast it is swept.
//!
//! A filter here is its magnitude response and nothing else, which is all a
//! spectrum of partials needs. So the curves are the textbook ones, written
//! out: a two-pole low, high and band pass and a notch (and their squares and
//! fourth powers for steeper slopes), a feedback comb with its peaks on the
//! multiples of the cutoff, a phaser's notches (a chain of first-order
//! all-passes summed with the dry sound), five resonances of a vowel, and a
//! curve drawn by hand.
//!
//! # The vowels
//!
//! The first three formants are the averages for men of G. E. Peterson and
//! H. L. Barney ("Control methods used in a study of the vowels", JASA 24,
//! 1952): /ɑ/ *hod*, /ɛ/ *head*, /i/ *heed*, /ɔ/ *hawed* and /u/ *who'd*. The
//! fourth and fifth, and the bandwidths, are those D. H. Klatt gives a
//! cascade synthesiser by default ("Software for a cascade/parallel formant
//! synthesizer", JASA 67, 1980). How loud each peak is, is a guess that sounds
//! right. A position from 0 to 4 goes from one vowel to the next, the
//! frequencies moving in ratios, so a sweep sounds like a mouth.

use super::rough::{cos_turns, exp2, log2};

/// What a filter can be, in the order its parameter counts them.
pub const KINDS: [&str; 9] = [
    "Off",
    "Low pass",
    "High pass",
    "Band pass",
    "Notch",
    "Comb",
    "Phaser",
    "Vowel",
    "Drawn",
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Type {
    #[default]
    Off,
    Low,
    High,
    Band,
    Notch,
    Comb,
    Phaser,
    Vowel,
    Drawn,
}

impl Type {
    pub fn at(v: usize) -> Type {
        use Type::*;
        [Off, Low, High, Band, Notch, Comb, Phaser, Vowel, Drawn][v.min(8)]
    }
}

/// Points of a drawn curve, from 20 Hz to 20 kHz evenly in octaves.
pub const POINTS: usize = 64;
/// How far a drawn curve goes, in dB, down and up.
pub const DRAWN_DB: (f32, f32) = (-48.0, 12.0);

/// A filter as it stands at one moment: everything worked out but the
/// frequency.
#[derive(Clone, Copy, Debug)]
pub struct Filter {
    pub kind: Type,
    /// Hz, after following the key and whatever moves it.
    pub cutoff: f32,
    /// 0 to 1.
    pub resonance: f32,
    /// How many times the two-pole curve is applied: 1, 2 or 4.
    pub order: u32,
    /// 0 to 1: how much of its curve, in decibels, is heard.
    pub depth: f32,
    /// For a vowel: where, 0 to 4, and how far its formants are moved, as a
    /// ratio.
    pub vowel: f32,
    pub formant: f32,
}

impl Default for Filter {
    fn default() -> Self {
        Filter {
            kind: Type::Off,
            cutoff: 1000.0,
            resonance: 0.2,
            order: 1,
            depth: 1.0,
            vowel: 0.0,
            formant: 1.0,
        }
    }
}

/// A vowel's five resonances: frequency, bandwidth and height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Formants {
    pub f: [f32; 5],
    pub b: [f32; 5],
    pub g: [f32; 5],
}

/// /ɑ/, /ɛ/, /i/, /ɔ/, /u/: the first three as measured, the rest Klatt's.
const VOWELS: [([f32; 3], [f32; 3]); 5] = [
    ([730.0, 1090.0, 2440.0], [1.0, 0.5, 0.25]),
    ([530.0, 1840.0, 2480.0], [1.0, 0.4, 0.3]),
    ([270.0, 2290.0, 3010.0], [1.0, 0.25, 0.3]),
    ([570.0, 840.0, 2410.0], [1.0, 0.45, 0.12]),
    ([300.0, 870.0, 2240.0], [1.0, 0.2, 0.08]),
];
const UPPER: [f32; 2] = [3300.0, 3750.0];
const UPPER_GAIN: [f32; 2] = [0.1, 0.05];
const BANDWIDTHS: [f32; 5] = [80.0, 100.0, 160.0, 250.0, 300.0];

/// The names of the five vowels, in order.
pub const VOWEL_NAMES: [&str; 5] = ["A", "E", "I", "O", "U"];

impl Formants {
    /// At `place` from 0 (/ɑ/) to 4 (/u/), moved by `shift` (a ratio), with
    /// bandwidths narrowed by `resonance` (0 to 1).
    pub fn at(place: f32, shift: f32, resonance: f32) -> Formants {
        let place = place.clamp(0.0, 4.0);
        let i = (place as usize).min(3);
        let t = place - i as f32;
        let narrow = 1.0 - 0.7 * resonance;
        let mut out = Formants {
            f: [0.0; 5],
            b: [0.0; 5],
            g: [0.0; 5],
        };
        for k in 0..5 {
            let (a, b, ga, gb) = match k {
                0..=2 => (
                    VOWELS[i].0[k],
                    VOWELS[i + 1].0[k],
                    VOWELS[i].1[k],
                    VOWELS[i + 1].1[k],
                ),
                _ => (
                    UPPER[k - 3],
                    UPPER[k - 3],
                    UPPER_GAIN[k - 3],
                    UPPER_GAIN[k - 3],
                ),
            };
            out.f[k] = a * (b / a).powf(t) * shift;
            out.b[k] = BANDWIDTHS[k] * narrow * shift.sqrt();
            out.g[k] = ga + (gb - ga) * t;
        }
        out
    }

    /// How loud a partial at `hz` comes through.
    #[inline]
    pub fn gain(&self, hz: f32) -> f32 {
        let mut sum = 0.003;
        for k in 0..5 {
            // A two-pole band pass of this centre and bandwidth: 1 at the top.
            let x = hz / self.f[k];
            let q = self.f[k] / self.b[k];
            let d = (1.0 - x * x) * q;
            sum += self.g[k] * x / (d * d + x * x).sqrt();
        }
        sum
    }
}

/// Everything about a filter that is worked out once a frame.
pub struct Ready {
    filter: Filter,
    formants: Formants,
    /// `1 / cutoff`.
    per: f32,
    q2: f32,
    comb: f32,
    stages: f32,
}

impl Ready {
    pub fn new(filter: Filter) -> Ready {
        let q = 0.5 + 14.0 * filter.resonance * filter.resonance;
        Ready {
            filter,
            formants: Formants::at(filter.vowel, filter.formant, filter.resonance),
            per: 1.0 / filter.cutoff.max(1.0),
            q2: 1.0 / (q * q),
            comb: 0.3 + 0.68 * filter.resonance,
            // Two, four or eight notches.
            stages: 4.0 * filter.order as f32,
        }
    }

    pub fn is_off(&self) -> bool {
        self.filter.kind == Type::Off || self.filter.depth <= 0.0
    }

    /// How loud a partial at `hz` comes through, 0 to about 1 (more at a
    /// resonance), with `drawn` the hand-drawn curve.
    #[inline]
    pub fn gain(&self, hz: f32, drawn: &[f32; POINTS]) -> f32 {
        let f = &self.filter;
        let x = hz * self.per;
        let two = |num: f32| {
            let d = 1.0 - x * x;
            num / (d * d + x * x * self.q2)
        };
        let power = |p: f32| match f.order {
            1 => p,
            2 => p * p,
            _ => p * p * p * p,
        };
        let g = match f.kind {
            Type::Off => 1.0,
            Type::Low => power(two(1.0)).sqrt(),
            Type::High => power(two(x * x * x * x)).sqrt(),
            Type::Band => power(two(x * x * self.q2)).sqrt(),
            Type::Notch => {
                let d = 1.0 - x * x;
                power(two(d * d)).sqrt()
            }
            Type::Comb => {
                let g = self.comb;
                (1.0 - g) / (1.0 - 2.0 * g * cos_turns(x) + g * g).sqrt()
            }
            Type::Phaser => {
                // Each all-pass turns the phase by 2·atan(x); with the dry
                // sound the sum is |cos| of half the total.
                let turn = self.stages * atan(x) / std::f32::consts::TAU;
                let c = cos_turns(turn).abs();
                c.powf(1.0 + 3.0 * f.resonance)
            }
            Type::Vowel => self.formants.gain(hz),
            Type::Drawn => drawn_gain(drawn, hz / f.formant),
        };
        match f.depth >= 1.0 {
            true => g,
            false => exp2(f.depth * log2(g.max(1e-9))),
        }
    }
}

/// The arctangent of `x`, for `x` from 0 up, to about a ten-thousandth.
#[inline]
fn atan(x: f32) -> f32 {
    let (y, flip) = match x > 1.0 {
        true => (1.0 / x, true),
        false => (x, false),
    };
    let y2 = y * y;
    let a = y
        * (0.999_866
            + y2 * (-0.330_299_5 + y2 * (0.180_141 + y2 * (-0.085_133 + y2 * 0.020_835_1))));
    match flip {
        true => std::f32::consts::FRAC_PI_2 - a,
        false => a,
    }
}

/// The hand-drawn curve at `hz`, as an amplitude.
#[inline]
pub fn drawn_gain(drawn: &[f32; POINTS], hz: f32) -> f32 {
    let x = (log2(hz.max(1.0) / 20.0) / (1000f32).log2() * (POINTS - 1) as f32)
        .clamp(0.0, (POINTS - 1) as f32);
    let i = (x as usize).min(POINTS - 2);
    let t = x - i as f32;
    let db = drawn[i] + (drawn[i + 1] - drawn[i]) * t;
    exp2(db * (std::f32::consts::LOG2_10 / 20.0))
}

/// The frequency of point `k` of a drawn curve.
pub fn drawn_hz(k: usize) -> f32 {
    20.0 * 1000f32.powf(k as f32 / (POINTS - 1) as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(kind: Type, cutoff: f32, resonance: f32, order: u32) -> Ready {
        Ready::new(Filter {
            kind,
            cutoff,
            resonance,
            order,
            ..Filter::default()
        })
    }

    #[test]
    fn the_curves_are_the_textbook_ones() {
        let flat = [0.0; POINTS];
        let db = |r: &Ready, hz: f32| 20.0 * r.gain(hz, &flat).log10();
        // A low pass passes the lows and is 12, 24, 48 dB down an octave over.
        for (order, down) in [(1, 12.0), (2, 24.0), (4, 48.0)] {
            let r = at(Type::Low, 1000.0, 0.0, order);
            assert!(db(&r, 50.0).abs() < 0.1);
            let fall = db(&r, 4000.0) - db(&r, 8000.0);
            assert!((fall - down).abs() < 1.5, "{order}: {fall}");
        }
        // Resonance makes a peak at the cutoff.
        let r = at(Type::Low, 1000.0, 0.8, 1);
        assert!(db(&r, 1000.0) > 12.0);
        let r = at(Type::High, 1000.0, 0.0, 1);
        assert!(db(&r, 20_000.0).abs() < 0.1 && db(&r, 250.0) < -20.0);
        let r = at(Type::Notch, 1000.0, 0.0, 1);
        assert!(db(&r, 1000.0) < -60.0 && db(&r, 100.0).abs() < 0.5);
        // A comb's peaks are on the multiples of its cutoff.
        let r = at(Type::Comb, 200.0, 0.5, 1);
        assert!(db(&r, 600.0).abs() < 0.01 && db(&r, 700.0) < -10.0);
        assert!((atan(0.5) - 0.5f32.atan()).abs() < 1e-4);
        assert!((atan(7.0) - 7f32.atan()).abs() < 1e-4);
    }

    #[test]
    fn a_vowel_peaks_where_its_formants_are() {
        let a = Formants::at(0.0, 1.0, 0.0);
        assert!(a.gain(730.0) > 3.0 * a.gain(1500.0));
        let i = Formants::at(2.0, 1.0, 0.0);
        assert!(i.gain(2290.0) > 2.0 * i.gain(1200.0));
        // Moved up a fifth, the peak is a fifth up.
        let up = Formants::at(0.0, 1.5, 0.0);
        assert!((up.f[0] - 1095.0).abs() < 1.0);
        let mut drawn = [0.0; POINTS];
        drawn[POINTS - 1] = -48.0;
        assert!((drawn_gain(&drawn, 20.0) - 1.0).abs() < 1e-3);
        assert!(drawn_gain(&drawn, 20_000.0) < 0.01);
    }
}
