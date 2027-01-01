//! **What the limiter, the multiband compressor and the transient shaper come
//! with**: every preset on a bar of music and on a chord, as loud as it went in
//! or near it, and nothing over full scale.

use applause_dsp_shared as _;

pub mod measure;

use applause_dsp::shelf::{presets, Preset};
use applause_dsp::LoudnessMeter;
use applause_plugin::BuiltinId;
use measure::*;

const TAU: f32 = std::f32::consts::TAU;

/// A bar of music at −16 LUFS or so: a kit, a bass and a chord, not quite the
/// same on both sides.
pub fn music(n: usize) -> [Vec<f32>; 2] {
    let hiss = noise(n, 1.0);
    let saw = |hz: f32, t: f32| {
        (1..12)
            .take_while(|k| *k as f32 * hz < 12_000.0)
            .map(|k| (TAU * hz * k as f32 * t).sin() / k as f32)
            .sum::<f32>()
    };
    let one = |k: usize, side: f32| {
        let t = k as f32 / RATE;
        let since = |every: f32, from: f32| (t - from).rem_euclid(every);
        let kick = since(0.5, 0.0);
        let turns = 48.0 * kick + 5.0 * (1.0 - (-kick * 40.0).exp());
        let kick = 0.42 * (TAU * turns).sin() * (-kick * 8.0).exp();
        let snare = since(1.0, 0.5);
        let snare = (0.2 * hiss[k] + 0.12 * (TAU * 190.0 * snare).sin()) * (-snare * 16.0).exp();
        let hat = 0.06 * hiss[(k + 999) % hiss.len()] * (-since(0.125, 0.0) * 50.0).exp();
        let bass = 0.13 * saw(55.0, t) * (-since(0.25, 0.0) * 4.0).exp();
        let chord: f32 = [220.0, 261.6, 329.6, 440.0]
            .iter()
            .map(|hz| saw(hz * (1.0 + side * 0.001), t))
            .sum();
        kick + snare * f32::from(t >= 0.5) + hat + bass + 0.028 * chord
    };
    [-1.0, 1.0].map(|side| (0..n).map(|k| one(k, side)).collect())
}

/// Loudness in LUFS, and the loudest sample.
fn loud(x: &[Vec<f32>; 2]) -> (f32, f32) {
    let mut meter = LoudnessMeter::default();
    meter.prepare(RATE);
    for (l, r) in x[0].iter().zip(&x[1]) {
        meter.push(*l, *r);
    }
    (meter.lufs_integrated(), db(peak(&x[0]).max(peak(&x[1]))))
}

fn through(id: BuiltinId, preset: &Preset, x: &[Vec<f32>; 2]) -> [Vec<f32>; 2] {
    let mut p = ready(id, &preset.sets);
    let [mut l, mut r] = x.clone();
    play(&mut *p, &mut l, &mut r);
    [l, r]
}

/// Every one of `id`'s: no quieter than `quieter` or louder than `louder` than
/// what went in, but for those that are for listening to what is taken.
fn all_of(id: BuiltinId, quieter: f32, louder: f32, but: &[&str]) {
    let x = music(8 * 48_000);
    let (was, top) = loud(&x);
    println!("{id:?}: in at {was:.1} LUFS, {top:.1} dB");
    // As loud as a chord is played, all at once.
    let n = 48_000;
    let chord: Vec<f32> = (0..n)
        .map(|k| {
            let t = k as f32 / RATE;
            let all: f32 = [110.0, 220.0, 277.2, 329.6, 440.0]
                .iter()
                .map(|hz| (TAU * hz * t).sin())
                .sum();
            0.14 * all * (1.0 - (-t * 200.0).exp())
        })
        .collect();
    let chord = [chord.clone(), chord];
    let list = presets(id);
    // One knob that matters, or two, has fewer uses than a compressor.
    let least = if id == BuiltinId::DeEsser { 6 } else { 12 };
    assert!(list.len() >= least, "{id:?} comes with {}", list.len());
    let mut wrong = Vec::new();
    for (k, preset) in list.iter().enumerate() {
        assert!(
            !list[..k].iter().any(|p| p.name == preset.name),
            "{} twice",
            preset.name
        );
        let (is, top) = loud(&through(id, preset, &x));
        let (_, on_chord) = loud(&through(id, preset, &chord));
        println!(
            "  {:<12} {:<24} {:+5.1} LU, peaks {top:5.1} dB, a chord {on_chord:5.1} dB",
            preset.family,
            preset.name,
            is - was
        );
        if top > 0.0 || on_chord > 0.0 {
            wrong.push(format!("{} clips", preset.name));
        }
        if !but.contains(&preset.name) && !(is - was > quieter && is - was < louder) {
            wrong.push(format!("{} is {:+.1} LU", preset.name, is - was));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn the_limiters_are_as_loud_as_they_say() {
    // Two of them are for comparing: one is as loud as it was, less the peaks,
    // and one is only what is taken.
    let compare = ["Louder, at the level it was", "Hear what is taken"];
    all_of(BuiltinId::Limiter, -1.5, 6.5, &compare);
}

#[test]
fn the_multiband_compressors_are_as_loud_as_what_went_in() {
    all_of(BuiltinId::Multiband, -2.0, 2.0, &[]);
}

#[test]
fn the_de_essers_only_take_away() {
    all_of(BuiltinId::DeEsser, -3.0, 0.05, &[]);
}

#[test]
fn the_transient_shapers_are_as_loud_as_what_went_in() {
    all_of(BuiltinId::Transient, -3.0, 3.0, &[]);
}
