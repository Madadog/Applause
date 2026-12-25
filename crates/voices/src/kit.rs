//! What the tests share: a throat to make stand-in recordings with, and ways to
//! look at what came out.

pub(crate) mod onnx;
pub(crate) mod statistics;

use std::f32::consts::{PI, TAU};

use applause_speech::{Coming, Line, Phone, Phoneme, Stress};

use crate::sound::{pitch, HOP};

/// The resonances of the five Japanese vowels.
pub(crate) const VOWELS: [[f32; 3]; 5] = [
    [800.0, 1250.0, 2600.0],
    [300.0, 2300.0, 3000.0],
    [340.0, 1150.0, 2300.0],
    [480.0, 1950.0, 2600.0],
    [480.0, 820.0, 2500.0],
];

#[derive(Clone, Copy)]
pub(crate) enum Part {
    Vowel(usize),
    Hum,
    Hiss,
    Shut,
    Burst,
}

/// Parts one after another, each so many seconds, sung at `hz`.
pub(crate) fn sing(rate: f32, hz: f32, parts: &[(Part, f32)]) -> Vec<f32> {
    let mut out = Vec::new();
    let mut states = [[0.0f32; 2]; 3];
    let (mut phase, mut seed, mut last) = (0.0f32, 1u32, 0.0f32);
    let mut now = [500.0f32, 1500.0, 2500.0];
    for &(part, seconds) in parts {
        for _ in 0..(rate * seconds) as usize {
            phase += hz / rate;
            let mut x = 0.0;
            if phase >= 1.0 {
                phase -= 1.0;
                x = 1.0;
            }
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = (seed >> 16) as f32 / 65_536.0 - 0.5;
            let (wanted, voice, hiss) = match part {
                Part::Vowel(v) => (VOWELS[v], 1.0, 0.0),
                Part::Hum => ([250.0, 1100.0, 2200.0], 0.35, 0.0),
                Part::Hiss => (now, 0.0, 0.15),
                Part::Shut => (now, 0.0, 0.0),
                Part::Burst => (now, 0.0, 0.5),
            };
            for (n, w) in now.iter_mut().zip(wanted) {
                *n += (w - *n) * 40.0 / rate * 4.0;
            }
            let mut y = 0.0;
            for (s, (f, b)) in states
                .iter_mut()
                .zip(now.into_iter().zip([80.0, 100.0, 140.0]))
            {
                let r = (-PI * b / rate).exp();
                let c = 2.0 * r * (TAU * f / rate).cos();
                let v = x * voice + c * s[0] - r * r * s[1];
                *s = [v, s[0]];
                y += v * 0.08;
            }
            let high = noise - last;
            last = noise;
            out.push(y + high * hiss);
        }
    }
    out
}

/// A line of `(sound, seconds)`.
pub(crate) fn line(sounds: &[(Phoneme, f32)]) -> Line {
    let mut phones: Vec<Phone> = Vec::new();
    for &(what, long) in sounds {
        phones.push(Phone {
            long,
            ..Phone::new(what).stressed(if what.is_vowel() {
                Stress::First
            } else {
                Stress::None
            })
        });
    }
    if let Some(p) = phones.first_mut() {
        p.begins = Phone::WORD | Phone::SYLLABLE;
    }
    Line {
        phones,
        ..Line::default()
    }
}

/// Notes sung one after another without a breath.
pub(crate) fn sung(notes: &[(&[(Phoneme, f32)], f32)]) -> Vec<Coming> {
    let mut out: Vec<Coming> = notes
        .iter()
        .map(|(sounds, hz)| Coming {
            line: line(sounds),
            hz: *hz,
            gap: 0.0,
            free: false,
        })
        .collect();
    out[0].gap = 0.05;
    out
}

pub(crate) fn rms(s: &[f32]) -> f32 {
    (s.iter().map(|s| s * s).sum::<f32>() / s.len().max(1) as f32).sqrt()
}

/// The middle one of the pitches found in a stretch of it.
pub(crate) fn pitch_of(s: &[f32], rate: f32) -> f32 {
    let mut found: Vec<f32> = pitch(s, rate).into_iter().filter(|&h| h > 0.0).collect();
    found.sort_by(f32::total_cmp);
    found.get(found.len() / 2).copied().unwrap_or(0.0)
}

/// Which of the five vowels a stretch is most like.
pub(crate) fn vowel_of(s: &[f32], rate: f32) -> usize {
    let spectrum = bands(s, rate);
    let off = |v: usize| {
        let model = bands(
            &sing(rate, 180.0, &[(Part::Vowel(v), 0.25)])[(rate * 0.1) as usize..],
            rate,
        );
        spectrum
            .iter()
            .zip(&model)
            .map(|(a, b)| (a - b).powi(2))
            .sum::<f32>()
    };
    (0..5).min_by(|&a, &b| off(a).total_cmp(&off(b))).unwrap()
}

/// How much there is in each of some bands, in decibels against the whole.
/// Looked at through a window shorter than two cycles, so that it is the throat
/// that is seen and not the note.
fn bands(s: &[f32], rate: f32) -> Vec<f32> {
    let n = (rate * 0.008) as usize;
    let mut out: Vec<f32> = (0..18)
        .map(|i| {
            let w = TAU * 200.0 * 1.17f32.powi(i) / rate;
            let power: f32 = s
                .chunks_exact(n)
                .step_by(3)
                .map(|piece| {
                    let (mut re, mut im) = (0.0, 0.0);
                    for (k, x) in piece.iter().enumerate() {
                        let hann = 0.5 - 0.5 * (TAU * k as f32 / n as f32).cos();
                        let (sin, cos) = (w * k as f32).sin_cos();
                        re += x * hann * cos;
                        im += x * hann * sin;
                    }
                    re * re + im * im
                })
                .sum();
            10.0 * (power + 1e-9).log10()
        })
        .collect();
    let mean = out.iter().sum::<f32>() / out.len() as f32;
    out.iter_mut().for_each(|b| *b -= mean);
    out
}

/// The sharpest corner in the wave against what is usual in it: a click.
pub(crate) fn worst_corner(s: &[f32]) -> (f32, usize) {
    let corner = |i: usize| (s[i + 1] - 2.0 * s[i] + s[i - 1]).abs();
    let mut all: Vec<f32> = (1..s.len() - 1).map(corner).collect();
    let worst = (1..s.len() - 1)
        .max_by(|&a, &b| corner(a).total_cmp(&corner(b)))
        .unwrap();
    all.sort_by(f32::total_cmp);
    (corner(worst) / all[all.len() * 999 / 1000].max(1e-9), worst)
}

/// When the voice comes in again after `from`, in samples, looking for the
/// level of a vowel.
pub(crate) fn loud_from(s: &[f32], rate: f32, from: usize) -> usize {
    let n = (rate * HOP) as usize;
    let top = s.chunks(n).map(rms).fold(0.0, f32::max);
    let mut at = from;
    while at + n < s.len() && rms(&s[at..at + n]) < 0.35 * top {
        at += n / 4;
    }
    at
}
