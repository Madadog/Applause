//! **One cycle, and what can be done to it**: its harmonics and back, drawing
//! on it, and the things a hand cannot do.
//!
//! All of these are for whoever edits a wave; none of them is quick enough, or
//! meant, for the audio thread. A wave here is a slice of any length with a
//! whole cycle in it, though those that know about harmonics want a power of
//! two.

use std::cell::RefCell;
use std::f32::consts::{PI, TAU};

use super::{HARMONICS, LONG};
use crate::fft::Fft;
use crate::parts::bank::Partials;

thread_local! {
    /// The transform of a wave's length, which takes longer to set up than to do.
    static FFT: RefCell<Fft> = RefCell::new(Fft::new(LONG));
}

fn transform(re: &mut [f32], im: &mut [f32]) {
    match re.len() {
        LONG => FFT.with_borrow_mut(|f| f.forward(re, im)),
        n => Fft::new(n).forward(re, im),
    }
}

/// The harmonics of a wave, from the first: how much of a cosine and how much
/// of a sine. What it is on average is left out, and so is what there is of one
/// that goes up and down with every sample.
pub fn harmonics(wave: &[f32]) -> Partials {
    let n = wave.len();
    let (mut re, mut im) = (wave.to_vec(), vec![0.0; n]);
    transform(&mut re, &mut im);
    let scale = 2.0 / n as f32;
    (1..n / 2)
        .map(|k| [re[k] * scale, -im[k] * scale])
        .collect()
}

/// The wave of [`LONG`] samples those make.
pub fn from_harmonics(partials: &[[f32; 2]]) -> Vec<f32> {
    let (mut re, mut im) = (vec![0.0; LONG], vec![0.0; LONG]);
    for (k, [c, s]) in partials.iter().take(HARMONICS).enumerate() {
        (re[k + 1], im[k + 1]) = (*c, *s);
    }
    transform(&mut re, &mut im);
    re
}

/// How strong a harmonic is and where in its turn it begins, half a turn being
/// 1: nought is a sine.
pub fn polar([c, s]: [f32; 2]) -> (f32, f32) {
    (c.hypot(s), c.atan2(s) / PI)
}

pub fn from_polar(level: f32, phase: f32) -> [f32; 2] {
    let (s, c) = (phase * PI).sin_cos();
    [level * s, level * c]
}

pub fn highest(wave: &[f32]) -> f32 {
    wave.iter().fold(0.0, |m, x| m.max(x.abs()))
}

/// As loud as it can be.
pub fn as_loud_as_can_be(wave: &mut [f32]) {
    let most = highest(wave);
    if most > 1e-6 {
        wave.iter_mut().for_each(|x| *x /= most);
    }
}

/// Softer, if it is higher than can be kept.
pub fn fit(wave: &mut [f32]) {
    if highest(wave) > 1.0 {
        as_loud_as_can_be(wave);
    }
}

/// Nought on average.
pub fn centre(wave: &mut [f32]) {
    let middle = wave.iter().sum::<f32>() / wave.len().max(1) as f32;
    wave.iter_mut().for_each(|x| *x -= middle);
}

/// Begun where its first harmonic crosses nought on the way up. Nobody hears
/// the difference in one frame, and it is what keeps two from putting one
/// another out where one fades into the other.
pub fn align(wave: &mut [f32]) {
    let mut partials = harmonics(wave);
    let Some((level, phase)) = partials.first().map(|p| polar(*p)) else {
        return;
    };
    if level < 1e-5 {
        return;
    }
    let mean = wave.iter().sum::<f32>() / wave.len() as f32;
    turn(&mut partials, -phase / 2.0);
    wave.copy_from_slice(&from_harmonics(&partials));
    wave.iter_mut().for_each(|x| *x += mean);
    fit(wave);
}

/// Begun `turns` of a cycle later in it.
pub fn turn(partials: &mut [[f32; 2]], turns: f32) {
    for (k, p) in partials.iter_mut().enumerate() {
        let (level, phase) = polar(*p);
        let by = (2.0 * turns * (k + 1) as f32).rem_euclid(2.0);
        *p = from_polar(level, phase + by);
    }
}

/// Rounder: each point is what the ones up to `reach` of a cycle either way are
/// together, the near ones counting most.
pub fn smooth(wave: &mut [f32], reach: f32) {
    let n = wave.len();
    let far = ((reach * n as f32) as usize).clamp(1, n / 2 - 1);
    let old = wave.to_vec();
    let weight = |d: usize| 1.0 + (PI * d as f32 / (far + 1) as f32).cos();
    let all = weight(0) + 2.0 * (1..=far).map(weight).sum::<f32>();
    for (k, x) in wave.iter_mut().enumerate() {
        let near = (1..=far).map(|d| weight(d) * (old[(k + d) % n] + old[(k + n - d) % n]));
        *x = (weight(0) * old[k] + near.sum::<f32>()) / all;
    }
}

/// Only so many heights, as in a chip with so many `bits`.
pub fn fewer_bits(wave: &mut [f32], bits: u32) {
    let steps = (1u32 << bits.clamp(1, 15)) as f32 - 1.0;
    for x in wave {
        *x = (((*x + 1.0) * 0.5 * steps).round() / steps) * 2.0 - 1.0;
    }
}

/// Only so many places in a cycle, each held until the next.
pub fn fewer_steps(wave: &mut [f32], steps: usize) {
    let n = wave.len();
    let long = (n / steps.clamp(1, n)).max(1);
    for piece in wave.chunks_mut(long) {
        let first = piece[0];
        piece.fill(first);
    }
}

/// A straight line from one place to another, both 0 to 1 along and −1 to 1 up.
/// It goes the short way, and never round the end.
pub fn line(wave: &mut [f32], from: (f32, f32), to: (f32, f32)) {
    let n = wave.len() as f32;
    let (a, b) = if from.0 <= to.0 {
        (from, to)
    } else {
        (to, from)
    };
    let first = (a.0 * n).floor().clamp(0.0, n - 1.0) as usize;
    let last = (b.0 * n).floor().clamp(0.0, n - 1.0) as usize;
    let long = (b.0 - a.0).max(1.0 / n);
    for (k, x) in wave[first..=last].iter_mut().enumerate() {
        let part = (((first + k) as f32 / n - a.0) / long).clamp(0.0, 1.0);
        *x = (a.1 + (b.1 - a.1) * part).clamp(-1.0, 1.0);
    }
}

/// The waves there are to begin with.
pub const PLAIN: [&str; 6] = ["Sine", "Triangle", "Saw", "Square", "Pulse", "Noise"];

/// One of [`PLAIN`].
pub fn plain(which: usize) -> Vec<f32> {
    let mut chance = 0x9e37_79b9u32;
    let mut one = |k: usize| {
        let x = k as f32 / LONG as f32;
        match which {
            0 => (TAU * x).sin(),
            1 => 1.0 - 4.0 * ((x + 0.25).fract() - 0.5).abs(),
            2 => 1.0 - 2.0 * x,
            3 => 1.0 - 2.0 * f32::from(u8::from(x >= 0.5)),
            4 => 1.0 - 2.0 * f32::from(u8::from(x >= 0.2)),
            _ => {
                chance ^= chance << 13;
                chance ^= chance >> 17;
                chance ^= chance << 5;
                chance as f32 / u32::MAX as f32 * 2.0 - 1.0
            }
        }
    };
    (0..LONG).map(&mut one).collect()
}

/// Any number of samples with one cycle in them, as [`LONG`]: what is between
/// them is worked out from the sixteen on either side, or from more where
/// there are more than are wanted, so that nothing folds back.
pub fn stretched(cycle: &[f32]) -> Vec<f32> {
    let n = cycle.len();
    if n == LONG {
        return cycle.to_vec();
    }
    if n < 2 {
        return vec![cycle.first().copied().unwrap_or(0.0); LONG];
    }
    let step = n as f64 / LONG as f64;
    let at = |k: isize| cycle[k.rem_euclid(n as isize) as usize];
    (0..LONG)
        .map(|k| between(at, k as f64 * step, step))
        .collect()
}

/// What samples are at `x`, of which there are `step` to each that is wanted.
pub fn between(at: impl Fn(isize) -> f32, x: f64, step: f64) -> f32 {
    use std::f64::consts::PI;
    // How much of what there is there is room for.
    let room = (1.0 / step).min(1.0);
    let reach = (16.0 / room).min(512.0);
    let first = (x - reach).ceil() as isize;
    let last = (x + reach).floor() as isize;
    let (mut sum, mut all) = (0.0, 0.0);
    for k in first..=last {
        let d = k as f64 - x;
        let turn = PI * d * room;
        let sinc = if turn.abs() < 1e-9 {
            1.0
        } else {
            turn.sin() / turn
        };
        let hann = 0.5 + 0.5 * (PI * d / (reach + 1.0)).cos();
        let weight = sinc * hann;
        sum += weight * f64::from(at(k));
        all += weight;
    }
    (sum / all) as f32
}
