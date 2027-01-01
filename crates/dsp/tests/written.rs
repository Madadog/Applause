//! **Whether a melody is written down as it was sung**: by a voice that slides into its
//! notes, shakes and breathes, by a synthesiser, and by plucked strings.

use applause_dsp_shared as _;

use applause_dsp::drums::kits::KITS;
use applause_dsp::drums::{param, DrumMachine};
use applause_dsp::written::{drums, melody, Melody};
use applause_dsp::{synth_param, PolySynth};
use applause_plugin::{NoteEvent, Plugin};

const RATE: f32 = 48_000.0;
/// Key, from when, how long, in seconds.
type Tune = &'static [(u8, f64, f64)];

const STEPS: Tune = &[
    (60, 0.2, 0.4), (62, 0.6, 0.4), (64, 1.0, 0.4), (64, 1.5, 0.2), (67, 1.75, 0.7),
    (65, 2.5, 0.15), (64, 2.65, 0.15), (62, 2.8, 0.15), (60, 3.0, 0.9),
];
const LEAPS: Tune = &[
    (48, 0.0, 0.5), (60, 0.5, 0.5), (55, 1.0, 0.25), (55, 1.3, 0.25), (43, 1.6, 0.5), (67, 2.2, 0.6),
];

/// A voice: sixteen partials through two formants, sliding from note to note, shaking,
/// a third of a semitone sharp, with breath.
fn sung(tune: Tune, up: u8) -> Vec<f32> {
    let end = tune.iter().map(|n| n.1 + n.2).fold(0.0, f64::max) + 0.3;
    let (mut turn, mut at, mut level, mut seed) = (0.0f64, 0.0f64, 0.0f64, 9u32);
    (0..(end * f64::from(RATE)) as usize)
        .map(|k| {
            let t = k as f64 / f64::from(RATE);
            let on = tune.iter().find(|n| n.1 <= t && t < n.1 + n.2 - 0.03);
            if let Some(n) = on {
                let want = f64::from(n.0 + up) + 0.33;
                if at == 0.0 || level < 0.02 {
                    at = want - 1.5;
                }
                at += (want - at) * 0.001;
            }
            let want = if on.is_some() { 1.0 } else { 0.0 };
            level += (want - level) * 0.002;
            let shake = 0.35 * (std::f64::consts::TAU * 5.5 * t).sin();
            let hz = 440.0 * 2f64.powf((at + shake - 69.0) / 12.0);
            turn += hz / f64::from(RATE);
            let all: f64 = (1..=16)
                .map(|n| {
                    let f = f64::from(n) * hz;
                    let near = |c: f64, w: f64| 1.0 / (1.0 + ((f - c) / w).powi(2));
                    let loud = near(600.0, 150.0) + 0.5 * near(1_200.0, 200.0) + 0.1 / f64::from(n);
                    loud * (std::f64::consts::TAU * f64::from(n) * turn).sin()
                })
                .sum();
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = f64::from(seed >> 16) / 32_768.0 - 1.0;
            (0.2 * level * all + 0.004 * noise) as f32
        })
        .collect()
}

fn played(tune: Tune) -> Vec<f32> {
    let mut p = PolySynth::new();
    p.prepare(RATE, 256);
    // One note at a time: two together are no melody.
    p.set_param(synth_param::RELEASE, 0.02);
    let end = tune.iter().map(|n| n.1 + n.2).fold(0.0, f64::max) + 0.5;
    let mut out = Vec::new();
    for k in 0..(end * f64::from(RATE)) as usize / 256 {
        let here = |t: f64| (t * f64::from(RATE)) as usize / 256 == k;
        let mut events = Vec::new();
        for n in tune.iter().filter(|n| here(n.1 + n.2 - 0.02)) {
            events.push(NoteEvent::Off { frame: 0, pitch: n.0, channel: 0 });
        }
        for n in tune.iter().filter(|n| here(n.1)) {
            events.push(NoteEvent::On { frame: 0, pitch: n.0, velocity: 0.8, channel: 0 });
        }
        let (mut l, mut r) = ([0.0f32; 256], [0.0f32; 256]);
        p.process(&mut l, &mut r, &events);
        out.extend(l);
    }
    out
}

/// Each string rings on into the next a little.
fn plucked(tune: Tune) -> Vec<f32> {
    let end = tune.iter().map(|n| n.1 + n.2).fold(0.0, f64::max) + 0.5;
    let mut out = vec![0.0f32; (end * f64::from(RATE)) as usize];
    for (key, from, long) in tune {
        let hz = 440.0 * 2f64.powf((f64::from(*key) - 69.0) / 12.0);
        let first = (from * f64::from(RATE)) as usize;
        for (k, out) in out[first..].iter_mut().enumerate() {
            let t = k as f64 / f64::from(RATE);
            let gone = (1.0 - (t - long) / 0.03).clamp(0.0, 1.0);
            let all: f64 = (1..10)
                .map(|n| {
                    let n = f64::from(n);
                    (-t * 2.0 * n).exp() / n * (std::f64::consts::TAU * n * hz * t).sin()
                })
                .sum();
            *out += (0.3 * gone * all) as f32;
        }
    }
    out
}

fn same(name: &str, tune: Tune, up: u8, heard: &Melody) {
    let keys: Vec<u8> = tune.iter().map(|n| n.0 + up).collect();
    let got: Vec<u8> = heard.notes.iter().map(|n| n.key).collect();
    println!("{name}: {:?}", heard);
    assert_eq!(got, keys, "{name}");
    for (n, h) in tune.iter().zip(&heard.notes) {
        assert!((n.1 - h.from).abs() < 0.09, "{name}: {h:?} begins at {}", n.1);
        assert!((n.1 + n.2 - h.to).abs() < 0.2, "{name}: {h:?} ends at {}", n.1 + n.2);
    }
}

#[test]
fn a_melody_is_written_down() {
    for (name, tune) in [("steps", STEPS), ("leaps", LEAPS)] {
        for up in [0, 7, 12] {
            let x = sung(tune, up);
            let heard = melody(&x, &x, RATE);
            same(&format!("sung {name} +{up}"), tune, up, &heard);
            assert!((heard.sharp - 0.33).abs() < 0.12, "{}", heard.sharp);
        }
        for (how, x) in [("synth", played(tune)), ("plucked", plucked(tune))] {
            let heard = melody(&x, &x, RATE);
            same(&format!("{how} {name}"), tune, 0, &heard);
            assert!(heard.sharp.abs() < 0.1, "{}", heard.sharp);
        }
    }
}

#[test]
fn what_has_no_pitch_has_no_melody() {
    let mut seed = 5u32;
    let noise: Vec<f32> = (0..96_000)
        .map(|_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            0.3 * ((seed >> 16) as f32 / 32_768.0 - 1.0)
        })
        .collect();
    for x in [noise, vec![0.0; 96_000], vec![0.1; 30], Vec::new()] {
        assert_eq!(melody(&x, &x, RATE).notes, Vec::new());
    }
}

/// Which drum, when in quarters of a second and a bit, and how hard.
type Bar = &'static [(u8, f64, f32)];

const BARS: [Bar; 3] = [
    &[
        (36, 0.0, 0.9), (42, 0.0, 0.6), (42, 0.5, 0.4), (38, 1.0, 0.9), (42, 1.5, 0.4), (36, 2.0, 0.8),
        (42, 2.0, 0.6), (36, 2.5, 0.7), (42, 2.5, 0.4), (38, 3.0, 0.9), (42, 3.5, 0.4),
    ],
    &[
        (36, 0.0, 0.9), (46, 0.5, 0.6), (36, 1.0, 0.9), (42, 1.25, 0.6), (46, 1.5, 0.6), (36, 2.0, 0.9),
        (42, 2.5, 0.6), (36, 3.0, 0.9), (38, 3.5, 0.6),
    ],
    &[
        (36, 0.0, 0.9), (42, 0.25, 0.3), (42, 0.5, 0.5), (36, 0.75, 0.6), (38, 1.0, 0.9), (42, 1.5, 0.5),
        (38, 1.75, 0.3), (36, 2.25, 0.5), (36, 2.5, 0.8), (42, 2.75, 0.3), (38, 3.0, 0.9), (42, 3.5, 0.5),
        (36, 3.75, 0.5),
    ],
];

fn drummed(kit: u32, bar: Bar, bpm: f64) -> (Vec<f32>, Vec<(f64, u8)>) {
    let mut p = DrumMachine::new();
    p.prepare(RATE, 256);
    p.set_param(param::KIT, kit as f32);
    let each = 60.0 / bpm;
    let hits: Vec<(f64, u8, f32)> = (0..2)
        .flat_map(|n| bar.iter().map(move |h| ((4.0 * f64::from(n) + h.1) * each, h.0, h.2)))
        .collect();
    let mut out = Vec::new();
    for k in 0..(8.0 * each * f64::from(RATE)) as usize / 256 {
        let here = hits.iter().filter(|h| (h.0 * f64::from(RATE)) as usize / 256 == k);
        let events: Vec<_> = here
            .map(|h| NoteEvent::On { frame: 0, pitch: h.1, velocity: h.2, channel: 0 })
            .collect();
        let (mut l, mut r) = ([0.0f32; 256], [0.0f32; 256]);
        p.process(&mut l, &mut r, &events);
        out.extend(l);
    }
    (out, hits.iter().map(|h| (h.0, h.1)).collect())
}

#[test]
fn a_drum_loop_is_written_down() {
    // Brushes are stirred, percussion has none of the four, and there the bass drum is so
    // distorted that it is everything at once.
    let not = ["Jazz Brushes", "Brushes", "Percussion", "Industrial", "Hardcore"];
    let kits = KITS.iter().filter(|k| !not.contains(&k.name));
    let (mut right, mut missed, mut more) = (0, 0, 0);
    for kit in kits {
        for (n, bar) in BARS.iter().enumerate() {
            let (x, hits) = drummed(kit.id, bar, 104.0);
            let mut heard: Vec<(f64, u8)> =
                drums(&x, &x, RATE).iter().map(|h| (h.at, h.drum.key())).collect();
            let mut gone = Vec::new();
            for (at, key) in hits {
                match heard.iter().position(|h| h.1 == key && (h.0 - at).abs() < 0.02) {
                    Some(k) => {
                        heard.remove(k);
                        right += 1;
                    }
                    None => gone.push((at, key)),
                }
            }
            missed += gone.len();
            more += heard.len();
            if !(gone.is_empty() && heard.is_empty()) {
                println!("{} {n}: missed {gone:.2?}, heard {heard:.2?}", kit.name);
            }
        }
    }
    println!("{right} right, {missed} missed, {more} that were not there");
    assert!(missed + more < right / 6);
}
