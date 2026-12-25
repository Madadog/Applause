//! Listening to the analog effects with instruments: a slot by model name,
//! knobs by name, and what came out measured.

#![allow(dead_code)]

use applause_dsp::analog::fx::{Effect, MODELS};
use applause_dsp::analog::Quality;
use std::f64::consts::TAU;

pub const RATE: f32 = 48_000.0;

/// A slot of the model called `name`, prepared, with `knobs` set by name.
pub fn fx(name: &str, q: Quality, rate: f32, knobs: &[(&str, f32)]) -> Effect {
    let model = MODELS
        .iter()
        .position(|m| m.name == name)
        .unwrap_or_else(|| panic!("no model {name}"));
    let mut e = Effect::new();
    e.prepare(rate, q);
    e.set_model(model);
    set(&mut e, knobs);
    e
}

pub fn set(e: &mut Effect, knobs: &[(&str, f32)]) {
    let m = &MODELS[e.model()];
    for (name, v) in knobs {
        let i = m
            .knobs
            .iter()
            .position(|k| k.name == *name)
            .unwrap_or_else(|| panic!("{} has no knob {name}", m.name));
        e.set_knob(i, *v);
    }
}

/// Play the same through both sides, in blocks of 256: what came out.
pub fn play(e: &mut Effect, x: &[f32]) -> (Vec<f32>, Vec<f32>) {
    let (mut l, mut r) = (x.to_vec(), x.to_vec());
    for (l, r) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
        e.process(l, r);
    }
    (l, r)
}

pub fn tone(hz: f32, level: f32, n: usize, rate: f32) -> Vec<f32> {
    (0..n)
        .map(|k| level * (TAU * f64::from(hz) * k as f64 / f64::from(rate)).sin() as f32)
        .collect()
}

pub fn silence(n: usize) -> Vec<f32> {
    vec![0.0; n]
}

pub fn noise(n: usize, level: f32, seed: u32) -> Vec<f32> {
    let mut s = seed | 1;
    (0..n)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            level * ((s as i32) as f32 / 2_147_483_648.0)
        })
        .collect()
}

pub fn db(x: f64) -> f64 {
    20.0 * x.max(1e-30).log10()
}

pub fn rms(x: &[f32]) -> f64 {
    (x.iter().map(|v| f64::from(*v) * f64::from(*v)).sum::<f64>() / x.len().max(1) as f64).sqrt()
}

pub fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0, |a, v| a.max(v.abs()))
}

/// The amplitude of what is at `hz` in `x`, through a Blackman-Harris window
/// (its side lobes are 92 dB down): a sine of amplitude 1 reads 1.
pub fn at(x: &[f32], hz: f64, rate: f32) -> f64 {
    let n = x.len();
    let w = TAU * hz / f64::from(rate);
    let (mut re, mut im, mut sum) = (0.0, 0.0, 0.0);
    let (mut c, mut s) = (1.0f64, 0.0f64);
    let (cw, sw) = (w.cos(), w.sin());
    for (k, v) in x.iter().enumerate() {
        let p = TAU * k as f64 / (n - 1) as f64;
        let win =
            0.35875 - 0.48829 * p.cos() + 0.14128 * (2.0 * p).cos() - 0.01168 * (3.0 * p).cos();
        re += f64::from(*v) * win * c;
        im -= f64::from(*v) * win * s;
        sum += win;
        (c, s) = (c * cw - s * sw, c * sw + s * cw);
        if k % 1024 == 1023 {
            let m = (c * c + s * s).sqrt();
            (c, s) = (c / m, s / m);
        }
    }
    2.0 * (re * re + im * im).sqrt() / sum
}

/// What a bend folded back under `under` Hz, as the loudest and as all of
/// it, in dB against the tone `f0` it was given: every harmonic up to the
/// fortieth that went past half the rate, where it came down.
pub fn folded(x: &[f32], f0: f64, rate: f32, under: f64) -> (f64, f64) {
    let fs = f64::from(rate);
    let one = at(x, f0, rate);
    let (mut worst, mut all) = (0.0f64, 0.0f64);
    for k in 2..=40 {
        let f = k as f64 * f0;
        if f < fs / 2.0 {
            continue;
        }
        let mut g = f % fs;
        if g > fs / 2.0 {
            g = fs - g;
        }
        // Not where a harmonic that did not fold is, nor near nothing.
        let near_harmonic = (1..40).any(|j| (j as f64 * f0 - g).abs() < 30.0);
        if g > under || g < 30.0 || near_harmonic {
            continue;
        }
        let a = at(x, g, rate);
        worst = worst.max(a);
        all += a * a;
    }
    (db(worst / one), db(all.sqrt() / one))
}

/// Where the biggest peak is, in samples.
pub fn loudest(x: &[f32]) -> usize {
    x.iter()
        .enumerate()
        .fold(
            (0, 0.0f32),
            |(i, a), (j, v)| if v.abs() > a { (j, v.abs()) } else { (i, a) },
        )
        .0
}

/// The pitch of a tone over time, from where it crosses zero going up: (time
/// in seconds, Hz), one for each turn.
pub fn pitch(x: &[f32], rate: f32) -> Vec<(f64, f64)> {
    let mut ups = Vec::new();
    for k in 1..x.len() {
        let (a, b) = (x[k - 1], x[k]);
        if a < 0.0 && b >= 0.0 {
            ups.push((k - 1) as f64 + f64::from(a / (a - b)));
        }
    }
    ups.windows(2)
        .map(|w| (w[1] / f64::from(rate), f64::from(rate) / (w[1] - w[0])))
        .collect()
}

/// The time to fall 60 dB, from the energy left after each moment
/// (Schroeder's integration), fitted from −5 to −25 dB.
pub fn decay(x: &[f32], rate: f32) -> f64 {
    let mut left: Vec<f64> = x.iter().map(|v| f64::from(*v) * f64::from(*v)).collect();
    for k in (0..left.len() - 1).rev() {
        left[k] += left[k + 1];
    }
    let top = left[0];
    let find = |down: f64| {
        left.iter()
            .position(|e| 10.0 * (e / top).log10() < down)
            .unwrap_or(left.len()) as f64
            / f64::from(rate)
    };
    3.0 * (find(-25.0) - find(-5.0))
}

/// Mean of what was in a band, by its amplitude at a few frequencies.
pub fn band(x: &[f32], lo: f64, hi: f64, rate: f32) -> f64 {
    let n = 8;
    let mut sum = 0.0;
    for i in 0..n {
        let f = lo * (hi / lo).powf((i as f64 + 0.5) / n as f64);
        sum += at(x, f, rate);
    }
    sum / n as f64
}

pub const QUALITIES: [Quality; 3] = [Quality::Eco, Quality::Good, Quality::Best];
