//! **The spectral synth, heard**: at its pitch, nothing folded back from over
//! the top, a glide that glides, the same sound at every quality, a drawing
//! and a morph that are heard, and its sounds about as loud as each other.

use applause_dsp_shared as _;

use applause_dsp::fft::Fft;
use applause_dsp::spectral::draw::{Drawing, FLOOR_DB};
use applause_dsp::spectral::params::param as p;
use applause_dsp::spectral::presets::PRESETS;
use applause_dsp::spectral::SpectralSynth;
use applause_plugin::{NoteEvent, Plugin};

const RATE: f32 = 48_000.0;
const BLOCK: usize = 256;

fn synth(sets: &[(u32, f32)]) -> SpectralSynth {
    let mut s = SpectralSynth::new();
    s.prepare(RATE, BLOCK);
    for &(id, v) in sets {
        s.set_param(id, v);
    }
    s
}

/// `seconds` of what it plays with `notes` struck at the start, let go at
/// `held`.
fn play(s: &mut SpectralSynth, notes: &[u8], held: f32, seconds: f32) -> (Vec<f32>, Vec<f32>) {
    let blocks = (seconds * RATE) as usize / BLOCK;
    let off_at = (held * RATE) as usize / BLOCK;
    let (mut l, mut r) = (Vec::new(), Vec::new());
    let (mut bl, mut br) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
    for b in 0..blocks {
        let events: Vec<NoteEvent> = match b {
            0 => notes
                .iter()
                .map(|&pitch| NoteEvent::On {
                    frame: 0,
                    pitch,
                    velocity: 0.8,
                    channel: 0,
                })
                .collect(),
            b if b == off_at => notes
                .iter()
                .map(|&pitch| NoteEvent::Off { frame: 0, pitch, channel: 0 })
                .collect(),
            _ => vec![],
        };
        s.process(&mut bl, &mut br, &events);
        l.extend_from_slice(&bl);
        r.extend_from_slice(&br);
    }
    (l, r)
}

/// The power in each bin of a Hann-windowed transform of `x` from `at`.
fn spectrum(x: &[f32], at: usize, size: usize) -> Vec<f32> {
    let mut re: Vec<f32> = (0..size)
        .map(|i| {
            let w = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / size as f32).cos();
            x[at + i] * w
        })
        .collect();
    let mut im = vec![0.0; size];
    Fft::new(size).forward(&mut re, &mut im);
    (0..size / 2)
        .map(|k| re[k] * re[k] + im[k] * im[k])
        .collect()
}

fn db(x: f32) -> f32 {
    10.0 * x.max(1e-20).log10()
}

fn hz(note: f32) -> f32 {
    440.0 * 2f32.powf((note - 69.0) / 12.0)
}

#[test]
fn a_note_is_at_its_pitch_and_nothing_is_folded_back_from_over_the_top() {
    for quality in [0.0, 1.0, 2.0] {
        // A sawtooth of every partial there can be, high up, where most of
        // them would be over the top.
        let mut s = synth(&[(p::QUALITY, quality), (p::PARTIALS, 512.0)]);
        let note = 100u8;
        let (l, _) = play(&mut s, &[note], 1.0, 0.6);
        let size = 16_384;
        let power = spectrum(&l, 8_000, size);
        let f0 = hz(f32::from(note));
        let per_bin = RATE / size as f32;
        let top = power.iter().cloned().fold(0.0, f32::max);
        let peak = (0..power.len())
            .max_by(|&a, &b| power[a].total_cmp(&power[b]))
            .unwrap();
        assert!(
            ((peak as f32 * per_bin) / f0 - 1.0).abs() < 0.01,
            "{quality}: {peak}"
        );
        // Everything that is not within a few bins of a harmonic.
        let mut worst = -200.0f32;
        for (k, &x) in power.iter().enumerate().skip(8) {
            let f = k as f32 * per_bin;
            let off = (f / f0 - (f / f0).round()).abs() * f0 / per_bin;
            if off > 6.0 {
                worst = worst.max(db(x / top));
            }
        }
        assert!(
            worst < -60.0,
            "quality {quality}: folded back at {worst:.1} dB"
        );
    }
}

#[test]
fn legato_glides_from_one_note_to_the_next_with_one_voice() {
    let mut s = synth(&[(p::PLAY, 2.0), (p::GLIDE, 0.2), (p::PARTIALS, 1.0)]);
    let (mut bl, mut br) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
    let mut l = Vec::new();
    for b in 0..200 {
        let events: Vec<NoteEvent> = match b {
            0 => vec![NoteEvent::On {
                frame: 0,
                pitch: 57,
                velocity: 0.8,
                channel: 0,
            }],
            40 => vec![NoteEvent::On {
                frame: 0,
                pitch: 69,
                velocity: 0.8,
                channel: 0,
            }],
            _ => vec![],
        };
        s.process(&mut bl, &mut br, &events);
        l.extend_from_slice(&bl);
        assert_eq!(s.sounding(), 1);
    }
    // The pitch by its zero crossings, a little after the second note and
    // long after it.
    let rising = |from: usize, len: usize| {
        let x = &l[from..from + len];
        let ups = x.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        ups as f32 * RATE / len as f32
    };
    let start = 40 * BLOCK;
    let early = rising(start + 2_400, 2_400);
    let late = rising(start + 19_200, 4_800);
    assert!(early > 230.0 && early < 400.0, "gliding: {early}");
    assert!((late / 440.0 - 1.0).abs() < 0.01, "there: {late}");
}

#[test]
fn every_quality_is_the_same_sound() {
    let levels = |quality: f32| {
        let mut s = synth(&[(p::QUALITY, quality), (p::PARTIALS, 24.0)]);
        let (l, _) = play(&mut s, &[45], 1.0, 0.5);
        let size = 8_192;
        let power = spectrum(&l, 9_000, size);
        let per_bin = RATE / size as f32;
        (1..=12)
            .map(|k| {
                let at = (k as f32 * 110.0 / per_bin).round() as usize;
                db(power[at - 3..=at + 3].iter().sum())
            })
            .collect::<Vec<f32>>()
    };
    let good = levels(1.0);
    for quality in [0.0, 2.0] {
        for (k, (a, b)) in levels(quality).iter().zip(&good).enumerate() {
            assert!(
                (a - b).abs() < 0.5,
                "quality {quality}, partial {}: {a} {b}",
                k + 1
            );
        }
    }
}

#[test]
fn a_drawing_handed_over_is_what_is_heard() {
    let mut s = synth(&[(p::layer(0, p::KIND), 2.0), (p::PARTIALS, 16.0)]);
    let mut d = Drawing::default();
    // Only the third partial.
    d.spectra[0] = vec![FLOOR_DB - 1.0, FLOOR_DB - 1.0, 0.0];
    s.takes_state().unwrap().put_state(Some(&d.to_bytes()));
    let (l, _) = play(&mut s, &[45], 1.0, 0.5);
    let size = 8_192;
    let power = spectrum(&l, 9_000, size);
    let per_bin = RATE / size as f32;
    let at = |f: f32| db(power[(f / per_bin).round() as usize]);
    assert!(at(330.0) > at(110.0) + 60.0, "{} {}", at(330.0), at(110.0));
    assert!(at(330.0) > at(220.0) + 60.0);
}

#[test]
fn the_morph_goes_from_one_layer_to_the_other() {
    let third = |across: f32| {
        // A sine to a square.
        let mut s = synth(&[
            (p::LAYERS, 1.0),
            (p::layer(0, p::FORMULA), 0.0),
            (p::layer(1, p::FORMULA), 2.0),
            (p::MORPH_X, across),
            (p::PARTIALS, 8.0),
            // Not brighter for being struck harder.
            (p::MATRIX + 3 + 2, 0.0),
        ]);
        let (l, _) = play(&mut s, &[45], 1.0, 0.5);
        let power = spectrum(&l, 9_000, 8_192);
        let per_bin = RATE / 8_192.0;
        let at = |f: f32| db(power[(f / per_bin).round() as usize]);
        at(330.0) - at(110.0)
    };
    assert!(third(0.0) < -60.0, "a sine: {}", third(0.0));
    // A square's third is a third of its first: −9.5 dB.
    assert!((third(1.0) + 9.54).abs() < 0.5, "a square: {}", third(1.0));
    let half = third(0.5);
    assert!(half > -25.0 && half < -12.0, "half way: {half}");
}

/// The loudest 400 ms of a note, in dB.
fn loudness(sets: &[(u32, f32)], note: u8) -> f32 {
    let mut s = synth(sets);
    let (l, r) = play(&mut s, &[note], 1.5, 1.6);
    let window = (0.4 * RATE) as usize;
    let mut best = 0.0f32;
    let mut at = 0;
    while at + window <= l.len() {
        let e: f32 = l[at..at + window]
            .iter()
            .zip(&r[at..at + window])
            .map(|(a, b)| 0.5 * (a * a + b * b))
            .sum();
        best = best.max(e / window as f32);
        at += window / 4;
    }
    db(best)
}

/// It used to be fifty dB louder.
#[test]
fn a_tone_tilted_all_the_way_up_is_brighter_and_not_much_louder() {
    let level = |tilt| loudness(&[(p::TILT, tilt)], 48);
    let (flat, up, down) = (level(0.0), level(12.0), level(-12.0));
    assert!((flat..flat + 6.5).contains(&up), "{flat:.1} dB, {up:.1} dB");
    assert!(down <= flat, "{flat:.1} dB, {down:.1} dB");
}

#[test]
fn presets_are_about_as_loud_as_each_other() {
    let mut table = String::new();
    let mut all = Vec::new();
    for preset in PRESETS.iter() {
        let level = 0.5 * (loudness(&preset.sets, 60) + loudness(&preset.sets, 48));
        table += &format!("{:24} {level:6.1} dB\n", preset.name);
        all.push((preset.name, level));
    }
    println!("{table}");
    for (name, level) in all {
        assert!(
            (level + 20.0).abs() < 3.5,
            "{name} is at {level:.1} dB\n{table}"
        );
    }
}
