//! Listening with instruments: what an effect does to an impulse, a tone and a
//! level, for tests that cannot hear.

#![allow(dead_code)]

pub mod clock;

use applause_plugin::Plugin;

pub const RATE: f32 = 48_000.0;

/// `make`d, prepared and set before anything is played.
pub fn ready(id: applause_plugin::BuiltinId, settings: &[(u32, f32)]) -> Box<dyn Plugin> {
    let mut p = applause_dsp::make(id);
    p.prepare(RATE, 512);
    for &(id, v) in settings {
        p.set_param(id, v);
    }
    p
}

/// Play `l` and `r` through in blocks of 256.
pub fn play(p: &mut dyn Plugin, l: &mut [f32], r: &mut [f32]) {
    for (l, r) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
        p.process(l, r, &[]);
    }
}

pub fn tone(hz: f32, level: f32, n: usize) -> Vec<f32> {
    (0..n)
        .map(|k| {
            level
                * ((k as f64 * f64::from(hz) / f64::from(RATE)).fract() * std::f64::consts::TAU)
                    .sin() as f32
        })
        .collect()
}

pub fn noise(n: usize, level: f32) -> Vec<f32> {
    let mut seed = 0x9e37_79b9u32;
    (0..n)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            level * (seed as f32 / u32::MAX as f32 * 2.0 - 1.0)
        })
        .collect()
}

pub fn db(x: f32) -> f32 {
    20.0 * x.abs().max(1e-12).log10()
}

pub fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|x| f64::from(x * x)).sum::<f64>() / x.len().max(1) as f64).sqrt() as f32
}

pub fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0, |m, x| m.max(x.abs()))
}

/// How much of `x` is at `hz`: the amplitude of the sine there.
pub fn at(x: &[f32], hz: f32) -> f32 {
    let n = x.len() as f64;
    let w = std::f64::consts::TAU * f64::from(hz) / f64::from(RATE);
    let (mut re, mut im) = (0.0, 0.0);
    for (k, &x) in x.iter().enumerate() {
        // Hann, so that a neighbour does not leak in.
        let hann = 1.0 - (std::f64::consts::TAU * k as f64 / n).cos();
        re += f64::from(x) * hann * (w * k as f64).cos();
        im += f64::from(x) * hann * (w * k as f64).sin();
    }
    (2.0 * (re * re + im * im).sqrt() / n) as f32
}

/// The gain at each of `hz`, in dB, read off an impulse.
pub fn response(p: &mut dyn Plugin, hz: &[f32]) -> Vec<f32> {
    let n = 1 << 16;
    let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
    (l[0], r[0]) = (1.0, 1.0);
    play(p, &mut l, &mut r);
    hz.iter()
        .map(|hz| {
            let w = std::f64::consts::TAU * f64::from(*hz) / f64::from(RATE);
            let (mut re, mut im) = (0.0, 0.0);
            for (k, &x) in l.iter().enumerate() {
                re += f64::from(x) * (w * k as f64).cos();
                im += f64::from(x) * (w * k as f64).sin();
            }
            (10.0 * (re * re + im * im).max(1e-20).log10()) as f32
        })
        .collect()
}

/// The sharpest corner in `x`: what a click is on a smooth tone, where a step
/// would be lost in the slope.
pub fn bend(x: &[f32]) -> f32 {
    let corner = |w: &[f32]| (w[2] - 2.0 * w[1] + w[0]).abs();
    x.windows(3).fold(0.0, |m, w| m.max(corner(w)))
}

/// Nanoseconds a stereo sample, the best of a few runs over `x`, in the time
/// this thread was given ([`clock`]).
pub fn cost(p: &mut dyn Plugin, x: &[f32]) -> f64 {
    paced(p, x).0
}

/// The same, and how slow the machine was while it was measured: what a limit
/// in nanoseconds is to be multiplied by.
pub fn paced(p: &mut dyn Plugin, x: &[f32]) -> (f64, f64) {
    clock::least(8, || {
        let (mut l, mut r) = (x.to_vec(), x.to_vec());
        let began = clock::now();
        play(p, &mut l, &mut r);
        let took = began.elapsed().as_nanos() as f64 / x.len() as f64;
        std::hint::black_box((l, r));
        took
    })
}
