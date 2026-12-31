//! The FM synthesiser played by a list of what happens when, and what is read off
//! what comes out: how much there is of a tone, and what has no business there.

#![allow(dead_code)]

use applause_dsp::fm::params::{cell, env, knob, op, OPS};
use applause_dsp::fm::{board, FmSynth};
use applause_plugin::{NoteEvent, Plugin};

use super::measure::peak;

pub const RATE: f32 = 48_000.0;

pub fn synth(rate: f32, sets: &[(u32, f32)]) -> FmSynth {
    let mut p = FmSynth::new();
    for &(id, v) in sets {
        p.set_param(id, v);
    }
    p.prepare(rate, 512);
    p
}

pub fn on(frame: u32, pitch: u8) -> NoteEvent {
    NoteEvent::On {
        frame,
        pitch,
        velocity: 1.0,
        channel: 0,
    }
}

pub fn off(frame: u32, pitch: u8) -> NoteEvent {
    NoteEvent::Off { frame, pitch, channel: 0 }
}

pub fn cc(frame: u32, controller: u8, value: u8) -> NoteEvent {
    NoteEvent::Cc {
        frame,
        controller,
        value,
        channel: 0,
    }
}

/// `n` samples of `events`, counted from the beginning, in blocks of `sizes`.
pub fn play(p: &mut dyn Plugin, n: usize, events: &[NoteEvent], sizes: &[usize]) -> [Vec<f32>; 2] {
    let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
    let (mut from, mut next) = (0, 0);
    for size in sizes.iter().cycle() {
        let to = (from + size).min(n);
        let mut here = Vec::new();
        while let Some(e) = events.get(next).filter(|e| (e.frame() as usize) < to) {
            here.push(e.on_frame(e.frame() - from as u32));
            next += 1;
        }
        p.process(&mut l[from..to], &mut r[from..to], &here);
        from = to;
        if from == n {
            break;
        }
    }
    [l, r]
}

/// The first operator alone: a steady sine at full level, and nothing said by
/// how hard a key is hit.
pub fn plain() -> Vec<(u32, f32)> {
    let mut sets = vec![(cell(0, 1), 0.0), (op(0, knob::OUTPUT), 1.0)];
    for n in 0..OPS {
        sets.extend(steady_op(n));
    }
    sets
}

/// Operator `n` with an envelope that is all the way up and stays there.
pub fn steady_op(n: usize) -> [(u32, f32); 4] {
    let envelope = op(n, knob::ENVELOPE);
    [
        (op(n, knob::VELOCITY), 0.0),
        (envelope + env::MIDDLE, 1.0),
        (envelope + env::SUSTAIN, 1.0),
        (envelope + env::RELEASE, 0.05),
    ]
}

pub fn with(more: &[(u32, f32)]) -> Vec<(u32, f32)> {
    [&plain()[..], more].concat()
}

pub fn hz(pitch: u8) -> f64 {
    440.0 * 2f64.powf((f64::from(pitch) - 69.0) / 12.0)
}

/// The amplitude of what there is in `x` at `hz`, under a window that lets
/// nothing in from ten bins away.
pub fn at(x: &[f32], hz: f64, rate: f64) -> f64 {
    let n = x.len() as f64;
    let (mut re, mut im, mut all) = (0.0, 0.0, 0.0);
    for (k, x) in x.iter().enumerate() {
        let t = std::f64::consts::TAU * k as f64;
        let w = window(k as f64 / n);
        let turn = t * hz / rate;
        re += f64::from(*x) * w * turn.cos();
        im += f64::from(*x) * w * turn.sin();
        all += w;
    }
    2.0 * (re * re + im * im).sqrt() / all
}

/// Blackman–Harris: 92 dB down four bins away.
pub fn window(part: f64) -> f64 {
    let t = std::f64::consts::TAU * part;
    0.35875 - 0.48829 * t.cos() + 0.14128 * (2.0 * t).cos() - 0.01168 * (3.0 * t).cos()
}

/// The power in each bin of `x`.
pub fn spectrum(x: &[f32]) -> Vec<f64> {
    let n = x.len();
    let mut fft = applause_dsp::fft::Fft::new(n);
    let windowed = x.iter().enumerate();
    let windowed = windowed.map(|(k, x)| (f64::from(*x) * window(k as f64 / n as f64)) as f32);
    let mut re: Vec<f32> = windowed.collect();
    let mut im = vec![0.0; n];
    fft.forward(&mut re, &mut im);
    let power = |k: usize| f64::from(re[k]).powi(2) + f64::from(im[k]).powi(2);
    (0..n / 2).map(power).collect()
}

/// All that is under `top` and not at a multiple of `hz`, in dB under
/// everything there is.
pub fn strangers(x: &[f32], hz: f64, rate: f64, top: f64) -> f64 {
    let power = spectrum(x);
    let bin = rate / x.len() as f64;
    let all: f64 = power.iter().sum();
    let off = power.iter().enumerate().take((top / bin) as usize).skip(8);
    let off = off.filter(|(k, _)| {
        let at = *k as f64 * bin;
        let nearest = (at / hz).round().max(1.0) * hz;
        (at - nearest).abs() > 6.0 * bin
    });
    10.0 * (off.map(|(_, p)| p).sum::<f64>() / all).max(1e-30).log10()
}

/// The last 2¹⁵ of enough samples of a held note.
pub fn held(rate: f32, sets: &[(u32, f32)], pitch: u8) -> Vec<f32> {
    let [l, _] = play(&mut synth(rate, sets), 48_000, &[on(0, pitch)], &[512]);
    l[48_000 - 32_768..].to_vec()
}

/// The Bessel functions of the first kind, by the sum they are.
pub fn bessel(n: i32, x: f64) -> f64 {
    let steps = 20_000;
    let sum: f64 = (0..steps)
        .map(|k| {
            let t = std::f64::consts::PI * (f64::from(k) + 0.5) / f64::from(steps);
            (f64::from(n) * t - x * t.sin()).cos()
        })
        .sum();
    sum / f64::from(steps)
}

pub fn slot(n: u32, from: usize, to: usize, amount: f32) -> [(u32, f32); 3] {
    let b = board();
    [
        (b.source(n), from as f32),
        (b.dest(n), to as f32),
        (b.amount(n), amount),
    ]
}

/// What a click is made of: the sharpest four samples in a row.
pub fn crackle(x: &[f32]) -> f32 {
    let sharp: Vec<f32> = x
        .windows(5)
        .map(|w| w[0] - 4.0 * w[1] + 6.0 * w[2] - 4.0 * w[3] + w[4])
        .collect();
    peak(&sharp)
}
