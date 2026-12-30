//! **What the pitch corrector and the vocoder come with**: every one of them
//! says something, about as loud as what went in, and none of them clips.

use applause_dsp_shared as _;

mod singing;

use applause_dsp::shelf::{presets, Preset};
use applause_plugin::{BuiltinId, NoteEvent, Plugin};
use singing::*;

const RATE: f64 = 48_000.0;

fn line() -> Vec<f32> {
    let at = |note: f64| {
        move |t: f64| note + 0.25 * (std::f64::consts::TAU * 5.4 * t).sin() * (t * 4.0).min(1.0)
    };
    let (a, b, c) = (at(57.2), at(60.3), at(63.8));
    let parts = [
        Part::Vowel(AH, EH, 0.6, &a),
        Part::Hiss(5_500.0, 3_000.0, 0.07, 0.25),
        Part::Vowel(EE, AH, 0.6, &b),
        Part::Rest(0.05),
        Part::Hiss(2_500.0, 1_800.0, 0.04, 0.3),
        Part::Vowel(OH, OO, 0.7, &c),
    ];
    let mut x = sing(RATE, 0.01, &parts).wave;
    let peak = x.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    x.iter_mut().for_each(|x| *x *= 0.5 / peak);
    x
}

fn chord() -> Vec<NoteEvent> {
    let on = |pitch| NoteEvent::On {
        frame: 0,
        pitch,
        velocity: 0.8,
        channel: 0,
    };
    [45, 52, 57, 60].map(on).to_vec()
}

/// Loudness as an ear weighs it, near enough: less of the bottom, more of the
/// top.
fn loud(sides: [&[f32]; 2]) -> f64 {
    let (mut sum, mut many) = (0.0f64, 0usize);
    for x in sides {
        let (mut low, mut was) = (0.0f64, 0.0f64);
        for x in x {
            let x = f64::from(*x);
            low += (x - low) * 0.012;
            let y = x - low;
            let lifted = y + 0.6 * (y - was);
            was = y;
            sum += lifted * lifted;
            many += 1;
        }
    }
    10.0 * (sum / many as f64 + 1e-20).log10()
}

fn through(id: BuiltinId, preset: &Preset, x: &[f32], key: Option<&[f32]>) -> [Vec<f32>; 2] {
    let mut v: Box<dyn Plugin> = applause_dsp::make(id);
    v.prepare(RATE as f32, 256);
    for (id, to) in &preset.sets {
        v.set_param(*id, *to);
    }
    let late = v.latency() as usize;
    let mut l = x.to_vec();
    l.resize(x.len() + late, 0.0);
    let mut r = l.clone();
    let mut notes = chord();
    for (k, (l, r)) in l.chunks_mut(256).zip(r.chunks_mut(256)).enumerate() {
        if let Some(key) = key {
            let from = (k * 256).min(key.len());
            let mut block = key[from..(from + l.len()).min(key.len())].to_vec();
            block.resize(l.len(), 0.0);
            v.set_sidechain(&block);
        }
        v.process(l, r, &std::mem::take(&mut notes));
    }
    [l.split_off(late), r.split_off(late)]
}

#[test]
fn every_way_of_tuning_is_as_loud_as_the_voice_and_does_not_clip() {
    let x = line();
    let was = loud([&x, &x]);
    let mut wrong = Vec::new();
    for preset in presets(BuiltinId::VocalTune) {
        let [l, r] = through(BuiltinId::VocalTune, preset, &x, None);
        let by = loud([&l, &r]) - was;
        let peak = l.iter().chain(&r).fold(0.0f32, |m, x| m.max(x.abs()));
        println!(
            "{:14} {:28} {by:+5.1} dB, peak {peak:.2}",
            preset.family, preset.name
        );
        if by.abs() > 1.5 || peak > 0.95 {
            wrong.push((preset.name, by, peak));
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

/// Saws on a chord, −18 dB of them.
fn synth(n: usize) -> Vec<f32> {
    let notes = [45.0, 52.0, 57.05, 61.0];
    let mut x: Vec<f32> = (0..n)
        .map(|k| {
            let saw = |note: &f64| {
                let turn = std::f64::consts::TAU * (hz(*note) * k as f64 / RATE).fract();
                (1..=60)
                    .map(|h| (f64::from(h) * turn).sin() / f64::from(h))
                    .sum::<f64>()
            };
            notes.iter().map(saw).sum::<f64>() as f32
        })
        .collect();
    let power = x.iter().map(|x| x * x).sum::<f32>() / n as f32;
    x.iter_mut().for_each(|x| *x *= 0.125 / power.sqrt());
    x
}

#[test]
fn every_way_of_speaking_is_as_loud_as_the_synth_and_does_not_clip() {
    let voice = line();
    let plays = synth(voice.len());
    let was = loud([&plays, &plays]);
    let mut wrong = Vec::new();
    for preset in presets(BuiltinId::Vocoder) {
        let layout = preset.sets.iter().find(|s| s.0 == 0).map_or(0.0, |s| s.1);
        let [l, r] = match layout as u32 {
            0 => through(BuiltinId::Vocoder, preset, &plays, Some(&voice)),
            1 => through(BuiltinId::Vocoder, preset, &voice, Some(&plays)),
            _ => through(BuiltinId::Vocoder, preset, &voice, None),
        };
        let by = loud([&l, &r]) - was;
        let peak = l.iter().chain(&r).fold(0.0f32, |m, x| m.max(x.abs()));
        println!(
            "{:22} {:24} {by:+5.1} dB, peak {peak:.2}",
            preset.family, preset.name
        );
        if by.abs() > 1.5 || peak > 0.95 {
            wrong.push((preset.name, by, peak));
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

#[test]
fn every_preset_names_only_what_there_is_and_is_different() {
    for id in [BuiltinId::VocalTune, BuiltinId::Vocoder] {
        let infos = applause_dsp::make(id).params();
        let all = presets(id);
        for (k, preset) in all.iter().enumerate() {
            for (n, (param, value)) in preset.sets.iter().enumerate() {
                let info = infos.iter().find(|i| i.id == *param);
                let info = info.unwrap_or_else(|| panic!("{}: no {param}", preset.name));
                assert!(
                    (info.min..=info.max).contains(value),
                    "{}: {}",
                    preset.name,
                    info.name
                );
                assert!(
                    !preset.sets[..n].iter().any(|s| s.0 == *param),
                    "{}: twice",
                    preset.name
                );
            }
            assert!(!all[..k]
                .iter()
                .any(|p| p.name == preset.name || p.sets == preset.sets));
        }
    }
}
