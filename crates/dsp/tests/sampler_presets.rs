//! **The sounds the sampler comes with**: about as loud as each other, none of
//! them over the top on a full chord, and each of them something of its own.
//!
//! `SAMPLER_TOUR=/some/folder cargo test -p applause-dsp --test sampler_presets
//! tour -- --nocapture` writes them down one after another as a WAV.

use applause_dsp_shared as _;

use applause_dsp::sampler::presets;
use applause_dsp::sampler::synth::Sampler;
use applause_dsp::shelf::Preset;
use applause_plugin::{NoteEvent, Plugin};

const RATE: usize = 48_000;

fn drums(preset: &Preset) -> bool {
    ["Kit", "Beat"].iter().any(|d| preset.name.contains(d))
}

/// What is played to hear one: a note, or a beat; and how long each is held.
fn notes(preset: &Preset, chord: bool) -> Vec<(usize, u8, f32)> {
    let eighth = RATE * 3 / 10;
    if preset.name.contains("Beat") {
        return (0..8).map(|k| (k * eighth, 36 + k as u8, 0.8)).collect();
    }
    if preset.name.contains("Kit") {
        let hits: [&[u8]; 8] = [
            &[36, 42],
            &[42],
            &[38, 42],
            &[46],
            &[36],
            &[36, 42],
            &[38, 42],
            &[49],
        ];
        let at = |(k, keys): (usize, &&[u8])| {
            let keys = keys.to_vec();
            keys.into_iter().map(move |n| (k * eighth, n, 0.8))
        };
        return hits.iter().enumerate().flat_map(at).collect();
    }
    let keys: &[u8] = match (preset.family == "Bass", chord) {
        (true, _) => &[36],
        (_, false) => &[55],
        (_, true) => &[48, 55, 60, 64],
    };
    keys.iter()
        .map(|n| (0, *n, if chord { 1.0 } else { 0.8 }))
        .collect()
}

/// Play them, each held for `held`, and on for `long` samples.
fn play(preset: &Preset, notes: &[(usize, u8, f32)], held: usize, long: usize) -> [Vec<f32>; 2] {
    let mut s = Sampler::new();
    s.prepare(RATE as f32, 256);
    for &(id, v) in &preset.sets {
        s.set_param(id, v);
    }
    let (mut l, mut r) = (vec![0.0; long], vec![0.0; long]);
    let mut at = 0;
    for (l, r) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
        let here = |t: usize| (at..at + l.len()).contains(&t).then(|| (t - at) as u32);
        let mut events = Vec::new();
        for &(from, pitch, velocity) in notes {
            if let Some(frame) = here(from) {
                events.push(NoteEvent::On {
                    frame,
                    pitch,
                    velocity,
                    channel: 0,
                });
            }
            if let Some(frame) = here(from + held) {
                events.push(NoteEvent::Off { frame, pitch, channel: 0 });
            }
        }
        events.sort_by_key(NoteEvent::frame);
        at += l.len();
        s.process(l, r, &events);
    }
    [l, r]
}

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-9).log10()
}

/// The loudest 400 ms.
fn loudness([l, r]: &[Vec<f32>; 2]) -> f32 {
    let window = RATE * 2 / 5;
    let power: Vec<f32> = l
        .iter()
        .zip(r)
        .map(|(l, r)| 0.5 * (l * l + r * r))
        .collect();
    let each = power.windows(window).step_by(window / 4);
    db(each
        .map(|w| w.iter().sum::<f32>() / window as f32)
        .fold(0.0, f32::max)
        .sqrt())
}

fn peak(both: &[Vec<f32>; 2]) -> f32 {
    both.iter().flatten().fold(0.0, |m, x| m.max(x.abs()))
}

#[test]
fn they_are_about_as_loud_as_each_other_and_none_goes_over() {
    let mut table = String::new();
    let mut wrong = Vec::new();
    for preset in presets::all() {
        let once = loudness(&play(preset, &notes(preset, false), RATE, RATE * 5 / 2));
        let chord = peak(&play(preset, &notes(preset, true), RATE * 2, RATE * 5 / 2));
        table += &format!(
            "{:24} {once:6.1} dB   peak of a chord {:6.1} dB\n",
            preset.name,
            db(chord)
        );
        // One that is struck and gone is as loud as its strokes let it be.
        let soft = once < -25.0 && db(chord) < -4.0;
        if soft || once > -18.0 || chord > 0.95 {
            wrong.push(preset.name);
        }
    }
    println!("{table}");
    assert!(wrong.is_empty(), "{wrong:?}\n{table}");
}

#[test]
fn tour() {
    let Some(folder) = std::env::var_os("SAMPLER_TOUR") else {
        return;
    };
    let (mut l, mut r) = (Vec::new(), Vec::new());
    for preset in presets::all() {
        println!("{:5.1} s  {}", l.len() as f32 / RATE as f32, preset.name);
        let tune: Vec<(usize, u8, f32)> = match (drums(preset), preset.family) {
            (true, _) => notes(preset, false),
            (_, "Bass") => (0..6)
                .map(|k| {
                    (
                        k * RATE / 4,
                        [36, 36, 43, 36, 46, 48][k],
                        0.6 + 0.07 * k as f32,
                    )
                })
                .collect(),
            _ => (0..5)
                .map(|k| (k * RATE / 5, [48, 60, 64, 67, 72][k], 0.5 + 0.1 * k as f32))
                .collect(),
        };
        let held = if preset.family == "Bass" {
            RATE / 3
        } else {
            RATE * 2
        };
        let [a, b] = play(preset, &tune, held, RATE * 4);
        l.extend(a);
        r.extend(b);
    }
    let path = std::path::Path::new(&folder).join("sampler-tour.wav");
    applause_dsp_shared::applause_audio_file::write_f32(&path, &[&l, &r], RATE as u32).unwrap();
}
