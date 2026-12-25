//! **Where a spectrum comes from**: a formula, a table scanned by a position,
//! partials drawn by hand, or a sound taken apart ([`super::resynth`]).
//!
//! Each gives, for the first so many partials, how loud each is and at what
//! multiple of the pitch. The formulas are the textbook series:
//!
//! | | |
//! |---|---|
//! | Sine, Saw, Square, Triangle | 1, 1/k, odd 1/k, odd 1/k² |
//! | Pulse | \|sin(πkw)\|/k, the width from the shape |
//! | Bright | 1/k^α, α from 2 down to 0.3 |
//! | Comb | a saw with notches every 1/d harmonics |
//! | Stiff | a stiff string: k·√(1 + Bk²) (H. Fletcher, JASA 36, 1964) |
//! | Bell | a church bell's hum, prime, tierce, quint and nominal and what is over them (T. D. Rossing, *The Science of Sound*, ch. 13); the shape takes the tierce from minor to major |
//! | Bar | a free bar's modes, 1, 2.756, 5.404, 8.933… ((2n+1)²/9 above), made stiffer by the shape |
//! | Drum | a circular membrane's modes, the zeros of the Bessel functions over the first |
//! | Undertones | 1, 1/2, 1/3…: the series turned upside down, below the note |
//! | Drawbars | a tonewheel organ's nine footages, set to one of eight registrations or between two |
//!
//! The tables are sixteen spectra each, made once from formulas like these
//! and read between two by the position.

use std::sync::LazyLock;

use super::filters::Formants;
use super::quality::PARTIALS;
use super::rough::chance;

pub const KINDS: [&str; 4] = ["Formula", "Table", "Drawn", "Sound"];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Formula,
    Table,
    Drawn,
    Sound,
}

impl Kind {
    pub fn at(v: usize) -> Kind {
        [Kind::Formula, Kind::Table, Kind::Drawn, Kind::Sound][v.min(3)]
    }
}

pub const FORMULAS: [&str; 13] = [
    "Sine",
    "Saw",
    "Square",
    "Triangle",
    "Pulse",
    "Bright",
    "Comb",
    "Stiff",
    "Bell",
    "Bar",
    "Drum",
    "Undertones",
    "Drawbars",
];

/// What a formula's shape does, for the face to say.
pub const SHAPES: [&str; 13] = [
    "-",
    "-",
    "-",
    "-",
    "width",
    "brightness",
    "notches",
    "stiffness",
    "third",
    "stiffness",
    "damping",
    "how many",
    "registration",
];

pub const TABLES: [&str; 8] = [
    "Brighter",
    "Pulse width",
    "Vowels",
    "Sweep",
    "Build",
    "Odd to even",
    "Organ",
    "Digital",
];

/// Spectra in a table.
pub const FRAMES: usize = 16;

/// The first `amp.len()` partials of formula `which` at `shape` (0 to 1): how
/// loud, into `amp`, and at what multiple of the pitch, into `ratio`. Whether
/// the multiples are 1, 2, 3…, in which case `ratio` is left alone.
pub fn formula(which: usize, shape: f32, amp: &mut [f32], ratio: &mut [f32]) -> bool {
    let n = amp.len();
    let shape = shape.clamp(0.0, 1.0);
    let k = |i: usize| (i + 1) as f32;
    match which {
        0 => {
            amp.fill(0.0);
            amp[0] = 1.0;
        }
        1 => amp
            .iter_mut()
            .enumerate()
            .for_each(|(i, a)| *a = 1.0 / k(i)),
        2 => amp.iter_mut().enumerate().for_each(|(i, a)| {
            *a = if i % 2 == 0 { 1.0 / k(i) } else { 0.0 };
        }),
        3 => amp.iter_mut().enumerate().for_each(|(i, a)| {
            *a = if i % 2 == 0 { 1.0 / (k(i) * k(i)) } else { 0.0 };
        }),
        4 => {
            let w = 0.5 - 0.48 * shape;
            let top = (std::f32::consts::PI * w).sin();
            for (i, a) in amp.iter_mut().enumerate() {
                *a = (std::f32::consts::PI * k(i) * w).sin().abs() / (k(i) * top);
            }
        }
        5 => {
            let alpha = 2.0 - 1.7 * shape;
            for (i, a) in amp.iter_mut().enumerate() {
                *a = k(i).powf(-alpha);
            }
        }
        6 => {
            let d = 0.03 + 0.47 * shape;
            for (i, a) in amp.iter_mut().enumerate() {
                *a = (0.5 + 0.5 * (std::f32::consts::TAU * k(i) * d).cos()) / k(i);
            }
        }
        7 => {
            let b = 1e-5 * 10f32.powf(3.5 * shape);
            for i in 0..n {
                amp[i] = 1.0 / k(i);
                ratio[i] = k(i) * (1.0 + b * k(i) * k(i)).sqrt();
            }
            return false;
        }
        8 => {
            bell(shape, amp, ratio);
            return false;
        }
        9 => {
            for i in 0..n {
                let free = match i {
                    0..=5 => BAR[i],
                    _ => ((2 * i + 3) as f32 / 3.0).powi(2),
                };
                ratio[i] = free.powf(1.0 + 0.25 * shape);
                amp[i] = k(i).powf(-1.2);
            }
            return false;
        }
        10 => {
            for i in 0..n {
                ratio[i] = match MEMBRANE.get(i) {
                    Some(r) => *r,
                    None => MEMBRANE[MEMBRANE.len() - 1] + 0.16 * (i + 1 - MEMBRANE.len()) as f32,
                };
                amp[i] = (-(i as f32) * 0.05 * (0.4 + 3.0 * shape)).exp() / k(i).sqrt();
            }
            return false;
        }
        11 => {
            let most = (2.0 + 14.0 * shape).round() as usize;
            for i in 0..n {
                ratio[i] = 1.0 / k(i);
                amp[i] = if i < most { k(i).powf(-0.7) } else { 0.0 };
            }
            return false;
        }
        _ => {
            drawbars(shape, amp, ratio);
            return false;
        }
    }
    true
}

/// A free bar's first six modes, as multiples of its lowest.
const BAR: [f32; 6] = [1.0, 2.756, 5.404, 8.933, 13.345, 18.638];

/// A circular membrane's modes: the zeros of the Bessel functions, over the
/// first.
const MEMBRANE: [f32; 30] = [
    1.0, 1.594, 2.136, 2.296, 2.653, 2.918, 3.156, 3.501, 3.600, 3.652, 4.060, 4.154, 4.231, 4.601,
    4.832, 4.903, 5.131, 5.412, 5.552, 5.650, 5.976, 6.017, 6.161, 6.209, 6.528, 6.715, 6.802,
    6.867, 7.110, 7.138,
];

/// A minor-third church bell's partials, the nominal being the loudest, as
/// multiples of the prime: hum, prime, tierce, quint, nominal and on.
const BELL: [(f32, f32); 16] = [
    (0.5, 0.5),
    (1.0, 0.45),
    (1.2, 0.6),
    (1.5, 0.25),
    (2.0, 1.0),
    (2.5, 0.35),
    (2.67, 0.25),
    (3.0, 0.3),
    (4.0, 0.3),
    (5.33, 0.2),
    (6.0, 0.15),
    (6.67, 0.12),
    (8.0, 0.1),
    (9.33, 0.08),
    (10.67, 0.06),
    (12.0, 0.05),
];

fn bell(shape: f32, amp: &mut [f32], ratio: &mut [f32]) {
    for i in 0..amp.len() {
        let (r, a) = match BELL.get(i) {
            Some(&(r, a)) => (r, a),
            None => {
                let x = (i + 1) as f32 / 16.0;
                (12.0 * x.powf(1.3), 0.05 / x)
            }
        };
        // The tierce, from a minor third to a major one.
        ratio[i] = if i == 2 { r + 0.06 * shape } else { r };
        amp[i] = a;
    }
}

/// The nine footages, as multiples of 8': 16', 5⅓', 8', 4', 2⅔', 2', 1⅗', 1⅓',
/// 1'.
const FOOTAGES: [f32; 9] = [0.5, 1.5, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 8.0];

/// Eight registrations, from bass to bright.
const REGISTRATIONS: [[u8; 9]; 8] = [
    [8, 8, 8, 0, 0, 0, 0, 0, 0],
    [8, 3, 8, 0, 0, 0, 0, 0, 0],
    [0, 0, 8, 8, 0, 0, 0, 0, 0],
    [0, 0, 8, 0, 8, 0, 8, 0, 0],
    [0, 0, 6, 8, 7, 6, 5, 4, 0],
    [8, 6, 8, 0, 0, 0, 0, 0, 8],
    [8, 0, 0, 0, 0, 0, 8, 8, 8],
    [8, 8, 8, 8, 8, 8, 8, 8, 8],
];

fn drawbars(shape: f32, amp: &mut [f32], ratio: &mut [f32]) {
    let x = shape * (REGISTRATIONS.len() - 1) as f32;
    let i = (x as usize).min(REGISTRATIONS.len() - 2);
    let t = x - i as f32;
    // Each step of a drawbar is 3 dB.
    let level = |v: u8| match v {
        0 => 0.0,
        _ => 10f32.powf(-3.0 * f32::from(8 - v) / 20.0),
    };
    amp.fill(0.0);
    for (k, &r) in FOOTAGES.iter().enumerate().take(amp.len()) {
        ratio[k] = r;
        amp[k] =
            0.5 * (level(REGISTRATIONS[i][k]) * (1.0 - t) + level(REGISTRATIONS[i + 1][k]) * t);
    }
}

/// Every table: sixteen spectra of all the partials there can be.
static TABLE_DATA: LazyLock<Vec<Vec<f32>>> = LazyLock::new(|| {
    (0..TABLES.len())
        .map(|t| {
            let mut all = vec![0.0f32; FRAMES * PARTIALS];
            for f in 0..FRAMES {
                let x = f as f32 / (FRAMES - 1) as f32;
                let frame = &mut all[f * PARTIALS..(f + 1) * PARTIALS];
                make_frame(t, x, f, frame);
                // All of them as loud as a sawtooth of 64 partials.
                let energy: f32 = frame.iter().map(|a| a * a).sum();
                let want: f32 = (1..=64).map(|k| 1.0 / (k * k) as f32).sum();
                if energy > 0.0 {
                    let g = (want / energy).sqrt();
                    frame.iter_mut().for_each(|a| *a *= g);
                }
            }
            all
        })
        .collect()
});

fn make_frame(table: usize, x: f32, f: usize, out: &mut [f32]) {
    for (i, a) in out.iter_mut().enumerate() {
        let k = (i + 1) as f32;
        *a = match table {
            0 => {
                let c = (7.0 * x).exp2();
                1.0 / k / (1.0 + (k / c).powi(4)).sqrt()
            }
            1 => {
                let w = 0.5 - 0.47 * x;
                (std::f32::consts::PI * k * w).sin().abs() / k
            }
            2 => {
                let vowel = Formants::at(4.0 * x, 1.0, 0.3);
                vowel.gain(k * 130.0) / k
            }
            3 => {
                let c = (6.0 * x).exp2();
                let d = (k / c).log2() / 0.25;
                k.powf(-0.7) * (0.08 + (-0.5 * d * d).exp())
            }
            4 => {
                let most = 1.0 + 31.0 * x;
                k.powf(-0.5) * (most + 1.0 - k).clamp(0.0, 1.0)
            }
            5 => match i {
                0 => 1.0,
                _ if i % 2 == 0 => (1.0 - x) / k,
                _ => x / k,
            },
            6 => 0.0,
            _ => k.powf(-0.6) * (0.15 + chance((i as u32).wrapping_mul(31) ^ (f as u32 * 977))),
        };
    }
    if table == 6 {
        // The organ's footages folded onto the harmonics of the 16'.
        let mut amp = [0.0f32; 9];
        let mut ratio = [0.0f32; 9];
        drawbars(x, &mut amp, &mut ratio);
        for (a, r) in amp.iter().zip(ratio) {
            let h = (r * 2.0).round() as usize;
            out[h - 1] += a;
        }
    }
}

/// The first `amp.len()` partials of table `which` at `position` (0 to 1).
/// The tables are harmonic.
pub fn table(which: usize, position: f32, amp: &mut [f32]) {
    let data = &TABLE_DATA[which.min(TABLES.len() - 1)];
    let x = position.clamp(0.0, 1.0) * (FRAMES - 1) as f32;
    let f = (x as usize).min(FRAMES - 2);
    let t = x - f as f32;
    let a = &data[f * PARTIALS..][..amp.len()];
    let b = &data[(f + 1) * PARTIALS..][..amp.len()];
    for k in 0..amp.len() {
        amp[k] = a[k] + (b[k] - a[k]) * t;
    }
}

/// Make the tables now, off the audio thread, rather than on the first note
/// that reads one.
pub fn ready() {
    LazyLock::force(&TABLE_DATA);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_source_is_something() {
        let mut amp = vec![0.0; 64];
        let mut ratio: Vec<f32> = (1..=64).map(|k| k as f32).collect();
        for (f, name) in FORMULAS.iter().enumerate() {
            for shape in [0.0, 0.5, 1.0] {
                formula(f, shape, &mut amp, &mut ratio);
                assert!(amp.iter().all(|a| a.is_finite() && *a >= 0.0), "{name}");
                assert!(amp.iter().any(|a| *a > 0.01), "{name}");
                assert!(ratio.iter().all(|r| *r > 0.0));
            }
        }
        for (t, name) in TABLES.iter().enumerate() {
            for pos in [0.0, 0.33, 1.0] {
                table(t, pos, &mut amp);
                let e: f32 = amp.iter().map(|a| a * a).sum();
                assert!(e > 0.3 && e < 2.0, "{name}: {e}");
            }
        }
        // A square has no even partials; a bell's nominal is its loudest.
        formula(2, 0.0, &mut amp, &mut ratio);
        assert_eq!(amp[1], 0.0);
        formula(8, 0.0, &mut amp, &mut ratio);
        assert_eq!(ratio[4], 2.0);
    }
}
