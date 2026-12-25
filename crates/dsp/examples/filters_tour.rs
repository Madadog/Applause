//! **A tour of the analog filters**, to be listened to: each model in turn,
//! a saw swept through it with the resonance rising, then driven; the
//! low-pass gate also plucked. Writes a WAV and a list of when each begins.
//!
//! Each part is brought to the same peak, so that a quiet model can be heard
//! beside a loud one; the list says by how much, and within a part the level
//! is as the circuit makes it (the bass thinning as the resonance rises).
//!
//! ```text
//! cargo run -p applause-dsp --example filters_tour -- /tmp/tour.wav [Eco|Good|Best]
//! lame -V2 /tmp/tour.wav /tmp/tour.mp3
//! ```

use std::fmt::Write as _;
use std::path::Path;

use applause_dsp::analog::filters::{Filter, MODELS};
use applause_dsp::analog::Quality;

const RATE: f32 = 48_000.0;
const BLOCK: usize = 256;

/// A saw with its corners rounded by PolyBLEP, so that what is heard folding
/// back is the filter's.
fn saw(hz: f32, n: usize) -> Vec<f32> {
    let dt = hz / RATE;
    let mut phase = 0.0f32;
    (0..n)
        .map(|_| {
            let mut v = 2.0 * phase - 1.0;
            if phase < dt {
                let t = phase / dt;
                v -= t + t - t * t - 1.0;
            } else if phase > 1.0 - dt {
                let t = (phase - 1.0) / dt;
                v -= t * t + t + t + 1.0;
            }
            phase = (phase + dt).fract();
            0.5 * v
        })
        .collect()
}

/// `x` through `f`, with a cutoff and resonance for every sample.
fn play(f: &mut Filter, x: &[f32], cut: &[f32], res: &[f32], drive: f32) -> Vec<f32> {
    let mut out = x.to_vec();
    for ((io, c), r) in out
        .chunks_mut(BLOCK)
        .zip(cut.chunks(BLOCK))
        .zip(res.chunks(BLOCK))
    {
        f.process(io, c, r, drive);
    }
    out
}

/// Up from 80 Hz to 8 kHz and back, once.
fn sweep(n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| {
            let t = i as f32 / n as f32;
            let up = 1.0 - (2.0 * t - 1.0).abs();
            80.0 * 100f32.powf(up)
        })
        .collect()
}

fn main() {
    let mut args = std::env::args().skip(1);
    let out = args.next().unwrap_or_else(|| "filters-tour.wav".into());
    let quality = match args.next().as_deref() {
        Some("Eco") => Quality::Eco,
        Some("Best") => Quality::Best,
        _ => Quality::Good,
    };
    let gap = vec![0.0f32; (RATE * 0.4) as usize];
    let mut all = Vec::new();
    let mut list = String::new();
    let part = |all: &mut Vec<f32>, list: &mut String, y: Vec<f32>, what: &str| {
        let peak = y.iter().fold(0.0f32, |a, v| a.max(v.abs())).max(1e-6);
        let gain = 0.9 / peak;
        let s = all.len() as f32 / RATE;
        let _ = writeln!(
            list,
            "{}:{:04.1}  {what} ({:+.1} dB to be heard)",
            (s / 60.0) as u32,
            s % 60.0,
            20.0 * gain.log10()
        );
        all.extend(y.iter().map(|v| v * gain));
    };
    for (m, model) in MODELS.iter().enumerate() {
        let mut f = Filter::new();
        f.set_model(m);
        f.prepare(RATE, quality);
        f.set_spread(m as u32 + 1, 0.3);
        // Resonance rising through a sweep.
        let n = (RATE * 4.0) as usize;
        let res: Vec<f32> = (0..n).map(|i| i as f32 / n as f32).collect();
        let y = play(&mut f, &saw(110.0, n), &sweep(n), &res, 1.0);
        part(
            &mut all,
            &mut list,
            y,
            &format!("{}: swept, resonance rising", model.name),
        );
        // Then driven, at a resonance just short of singing.
        let n = (RATE * 3.0) as usize;
        let y = play(&mut f, &saw(55.0, n), &sweep(n), &vec![0.7; n], 6.0);
        part(
            &mut all,
            &mut list,
            y,
            &format!("{}: driven six times over", model.name),
        );
        if m == MODELS.len() - 1 {
            // Plucked: a short flash of the lamp on every beat.
            let n = (RATE * 3.0) as usize;
            let beat = (RATE * 0.375) as usize;
            let cut: Vec<f32> = (0..n)
                .map(|i| if i % beat < 240 { 20_000.0 } else { 5.0 })
                .collect();
            let y = play(&mut f, &saw(220.0, n), &cut, &vec![0.3; n], 1.0);
            part(&mut all, &mut list, y, &format!("{}: plucked", model.name));
        }
        all.extend_from_slice(&gap);
    }
    applause_audio_file::write(Path::new(&out), &all, RATE as u32).expect("the WAV is written");
    let txt = Path::new(&out).with_extension("txt");
    let head = format!(
        "Every filter at {quality:?} quality, 48 kHz, one after another: a saw at 110 Hz \
         swept from 80 Hz to 8 kHz and back with the resonance rising from 0 to full, then \
         a saw at 55 Hz swept again, driven six times over at resonance 0.7.\n\n"
    );
    std::fs::write(&txt, head + &list).expect("the list is written");
    println!("{out} and {}", txt.display());
}
