//! What the tests of the wavetable synthesiser share: how it is set and played,
//! and how what comes out is looked at.
#![allow(dead_code)]

use applause_dsp::wavetable::params::{self, envelope, filter, knob, osc, side, Module};
use applause_dsp::wavetable::WavetableSynth;
use applause_plugin::{NoteEvent, Plugin};

pub const RATE: f32 = 48_000.0;

pub fn synth(rate: f32, sets: &[(u32, f32)]) -> WavetableSynth {
    let mut p = WavetableSynth::new();
    for &(id, v) in sets {
        assert!(params::info(id).is_some(), "there is no knob {id}");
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

/// One oscillator alone at full level, whose envelope is all the way up and
/// stays there, begun at the beginning of its wave, and nothing said by how
/// hard a key is hit.
pub fn plain() -> Vec<(u32, f32)> {
    vec![
        (osc(0, knob::LEVEL), 1.0),
        (osc(0, knob::CHANCE), 0.0),
        (osc(1, knob::CHANCE), 0.0),
        (osc(2, knob::CHANCE), 0.0),
        (osc(0, knob::TABLE), 1.0),
        (params::VELOCITY, 0.0),
        (envelope(0) + 3, 1.0),
        (envelope(0) + 5, 1.0),
        (envelope(0) + 6, 0.05),
    ]
}

pub fn with(more: &[(u32, f32)]) -> Vec<(u32, f32)> {
    [&plain()[..], more].concat()
}

/// The first oscillator is of this sort.
pub fn module(m: Module) -> (u32, f32) {
    (osc(0, knob::MODULE), m as u8 as f32)
}

/// The first filter, of this kind.
pub fn filtered(kind: params::Kind, cutoff: f32, resonance: f32) -> [(u32, f32); 3] {
    [
        (filter(0, side::KIND), kind as u8 as f32),
        (filter(0, side::CUTOFF), cutoff),
        (filter(0, side::RESONANCE), resonance),
    ]
}

pub fn hz(pitch: u8) -> f64 {
    440.0 * 2f64.powf((f64::from(pitch) - 69.0) / 12.0)
}

/// Blackman–Harris: 92 dB down four bins away.
fn window(part: f64) -> f64 {
    let t = std::f64::consts::TAU * part;
    0.35875 - 0.48829 * t.cos() + 0.14128 * (2.0 * t).cos() - 0.01168 * (3.0 * t).cos()
}

/// The amplitude of what there is in `x` at `hz`.
pub fn at(x: &[f32], hz: f64, rate: f64) -> f64 {
    let n = x.len() as f64;
    let (mut re, mut im, mut all) = (0.0, 0.0, 0.0);
    for (k, x) in x.iter().enumerate() {
        let w = window(k as f64 / n);
        let turn = std::f64::consts::TAU * k as f64 * hz / rate;
        re += f64::from(*x) * w * turn.cos();
        im += f64::from(*x) * w * turn.sin();
        all += w;
    }
    2.0 * (re * re + im * im).sqrt() / all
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

/// The last 2¹⁵ of a second of a held note.
pub fn held(rate: f32, sets: &[(u32, f32)], pitch: u8) -> Vec<f32> {
    let [l, _] = play(&mut synth(rate, sets), 48_000, &[on(0, pitch)], &[512]);
    l[48_000 - 32_768..].to_vec()
}

/// The frequency near `to_be` where there is most, in cents from it.
pub fn cents_off(x: &[f32], to_be: f64, rate: f64) -> f64 {
    let step = 0.01 * rate / x.len() as f64;
    let best = (-60..=60)
        .map(|k| to_be + f64::from(k) * step)
        .map(|f| (at(x, f, rate), f))
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .unwrap();
    1_200.0 * (best.1 / to_be).log2()
}
