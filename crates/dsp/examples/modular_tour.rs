//! **A tour of the semi-modular**, to be listened to: short phrases, each on
//! one of the sounds it comes with, one after another. Writes a WAV and a list
//! of when each begins.
//!
//! The phrases are as loud as the sounds are, with one gain for the whole
//! tour, so that it is heard whether the sounds are balanced.
//!
//! ```text
//! cargo run -p applause-dsp --example modular_tour -- /tmp/tour.wav [Eco|Good|Best]
//! lame -V2 /tmp/tour.wav /tmp/tour.mp3
//! ```

use std::fmt::Write as _;
use std::path::Path;

use applause_dsp::modular::{params as p, presets, Modular};
use applause_plugin::{NoteEvent, Plugin};

const RATE: f32 = 48_000.0;
const BLOCK: usize = 256;

/// A note: on which beat, for how many, which key, how hard.
type Note = (f32, f32, u8, f32);

/// One phrase: the sounds that play it, each with its notes, at a tempo, for
/// so many beats.
struct Phrase {
    what: &'static str,
    tempo: f32,
    beats: f32,
    parts: Vec<(&'static str, Vec<Note>)>,
}

/// Notes one after another, each `step` beats long and held for `hold` of
/// that; a 0 is a rest.
fn line(start: f32, step: f32, hold: f32, keys: &[u8], velocity: f32) -> Vec<Note> {
    let at = |k: usize| start + k as f32 * step;
    let keys = keys.iter().enumerate().filter(|(_, k)| **k != 0);
    keys.map(|(k, &key)| (at(k), step * hold, key, velocity))
        .collect()
}

/// Chords, each `len` beats, held for `hold` of that.
fn chords(start: f32, len: f32, hold: f32, all: &[&[u8]]) -> Vec<Note> {
    let mut out = Vec::new();
    for (k, chord) in all.iter().enumerate() {
        for &key in *chord {
            out.push((start + k as f32 * len, len * hold, key, 0.75));
        }
    }
    out
}

fn phrases() -> Vec<Phrase> {
    // Mostly in C minor, so that one follows another.
    let bass = [
        36, 36, 48, 36, 39, 36, 43, 34, 36, 36, 48, 36, 41, 39, 34, 31,
    ];
    let acid = [
        36, 36, 48, 36, 51, 36, 39, 48, 36, 46, 36, 48, 43, 36, 39, 41,
    ];
    let mut acid_notes = line(0.0, 0.25, 0.55, &acid, 0.7);
    // Slides: a note held into the next.
    for k in [3, 7, 12] {
        acid_notes[k].1 = 0.3;
    }
    // Accents.
    for k in [0, 4, 10] {
        acid_notes[k].3 = 1.0;
    }
    let mut twice = acid_notes.clone();
    twice.extend(acid_notes.iter().map(|n| (n.0 + 4.0, n.1, n.2, n.3)));
    let mut lead = line(0.0, 0.5, 1.05, &[60, 63, 67, 70, 68, 67, 63, 65], 0.8);
    lead.push((4.0, 2.0, 67, 0.8));
    lead.push((6.0, 1.5, 72, 0.8));
    let pads: &[&[u8]] = &[
        &[48, 55, 60, 63],
        &[44, 51, 56, 60],
        &[39, 51, 55, 58],
        &[46, 50, 53, 58],
    ];
    let stabs: Vec<Note> = [0.0, 0.75, 1.5, 3.0, 3.5]
        .iter()
        .flat_map(|&at| [55u8, 60, 63, 67].map(|k| (at, 0.35, k, 0.85)))
        .chain([67u8, 72, 75, 79].map(|k| (4.0, 1.5, k, 0.85)))
        .collect();
    let keys: Vec<Note> = [0.0, 1.0, 1.5, 2.5, 3.0]
        .iter()
        .enumerate()
        .flat_map(|(n, &at)| {
            let chord: &[u8] = if n < 3 { &[60, 63, 67] } else { &[58, 62, 65] };
            chord
                .iter()
                .map(move |&k| (at, 0.4, k, 0.7))
                .collect::<Vec<_>>()
        })
        .collect();
    let arp = [
        60, 63, 67, 72, 67, 63, 60, 63, 56, 60, 63, 68, 63, 60, 56, 60,
    ];
    let bells = line(0.0, 0.5, 0.9, &[72, 0, 75, 79, 77, 0, 75, 72, 70, 72], 0.8);
    let kick = line(0.0, 1.0, 0.5, &[36; 8], 0.9);
    let snare = line(1.0, 2.0, 0.3, &[50; 4], 0.8);
    let hats = line(0.0, 0.5, 0.2, &[72; 16], 0.6);
    let toms = line(6.5, 0.5, 0.4, &[48, 45, 41], 0.8);
    let bong = line(0.0, 0.75, 0.3, &[60, 67, 63, 72, 70, 67, 58, 63], 0.8);
    let metal = line(0.0, 1.5, 0.3, &[55, 0, 62, 0, 60], 0.8);
    vec![
        Phrase {
            what: "Round Bass: a line in eighths",
            tempo: 112.0,
            beats: 8.5,
            parts: vec![("Round Bass", line(0.0, 0.5, 0.9, &bass, 0.8))],
        },
        Phrase {
            what: "Acid Squelch: sixteenths through the diode ladder, three slides, three accents",
            tempo: 126.0,
            beats: 8.5,
            parts: vec![("Acid Squelch", twice)],
        },
        Phrase {
            what: "Fat Lead: legato, so each note glides into the next",
            tempo: 100.0,
            beats: 8.5,
            parts: vec![("Fat Lead", lead.clone())],
        },
        Phrase {
            what: "Sync Sweep: the same tune, the synced oscillator swept by its envelope",
            tempo: 100.0,
            beats: 8.5,
            parts: vec![("Sync Sweep", lead)],
        },
        Phrase {
            what: "Warm Pad: four chords, two drifting saws each",
            tempo: 80.0,
            beats: 10.0,
            parts: vec![("Warm Pad", chords(0.0, 2.0, 0.95, pads))],
        },
        Phrase {
            what: "PWM Strings: the same chords on a DCO, its pulse width swept",
            tempo: 80.0,
            beats: 10.0,
            parts: vec![("PWM Strings", chords(0.0, 2.0, 0.95, pads))],
        },
        Phrase {
            what: "Analog Brass: stabs, and a held chord to finish",
            tempo: 110.0,
            beats: 6.5,
            parts: vec![("Analog Brass", stabs)],
        },
        Phrase {
            what: "Poly Keys: a chord rhythm",
            tempo: 104.0,
            beats: 4.5,
            parts: vec![("Poly Keys", keys)],
        },
        Phrase {
            what: "Pluck: an arpeggio in sixteenths",
            tempo: 116.0,
            beats: 4.5,
            parts: vec![("Pluck", line(0.0, 0.25, 0.8, &arp, 0.8))],
        },
        Phrase {
            what: "Bell Piano: two sines, one bending the other while the envelope lasts",
            tempo: 96.0,
            beats: 6.5,
            parts: vec![("Bell Piano", bells)],
        },
        Phrase {
            what: "Analog Kick, Noise Snare, Metal Hat and Tom: two bars of a beat",
            tempo: 120.0,
            beats: 8.5,
            parts: vec![
                ("Analog Kick", kick),
                ("Noise Snare", snare),
                ("Metal Hat", hats),
                ("Tom", toms),
            ],
        },
        Phrase {
            what: "Complex Bong: the complex oscillator through the low-pass gate",
            tempo: 108.0,
            beats: 7.0,
            parts: vec![("Complex Bong", bong)],
        },
        Phrase {
            what: "Struck Metal: an inharmonic ratio, plucked",
            tempo: 90.0,
            beats: 8.0,
            parts: vec![("Struck Metal", metal)],
        },
        Phrase {
            what: "Random Steps: one key held, the sample and hold choosing the notes",
            tempo: 120.0,
            beats: 8.0,
            parts: vec![("Random Steps", vec![(0.0, 7.5, 48, 0.8)])],
        },
        Phrase {
            what: "Fifths Drone and Wind: held, while their LFOs move them",
            tempo: 60.0,
            beats: 8.0,
            parts: vec![
                ("Fifths Drone", vec![(0.0, 6.5, 36, 0.7)]),
                ("Wind", vec![(0.0, 6.5, 60, 0.7)]),
            ],
        },
    ]
}

/// One sound playing `notes`, for `len` samples.
fn render(sound: &str, notes: &[Note], tempo: f32, len: usize, quality: f32) -> [Vec<f32>; 2] {
    let preset = presets::named(sound).unwrap_or_else(|| panic!("no sound called {sound}"));
    let mut m = Modular::new();
    m.load(&preset.sets);
    m.set_param(p::QUALITY, quality);
    m.prepare(RATE, BLOCK);
    let frame = |beat: f32| (beat * 60.0 / tempo * RATE) as usize;
    // When, whether it is an on, which key, how hard.
    let mut events: Vec<(usize, bool, u8, f32)> = Vec::new();
    for &(at, hold, pitch, velocity) in notes {
        events.push((frame(at), true, pitch, velocity));
        events.push((frame(at + hold), false, pitch, 0.0));
    }
    // Offs before ons at the same moment.
    events.sort_by_key(|e| (e.0, e.1));
    let (mut l, mut r) = (vec![0.0f32; len], vec![0.0f32; len]);
    for at in (0..len).step_by(BLOCK) {
        let end = (at + BLOCK).min(len);
        let here: Vec<NoteEvent> = events
            .iter()
            .filter(|e| (at..end).contains(&e.0))
            .map(|&(f, on, pitch, velocity)| {
                let frame = (f - at) as u32;
                match on {
                    true => NoteEvent::On {
                        frame,
                        pitch,
                        velocity,
                        channel: 0,
                    },
                    false => NoteEvent::Off { frame, pitch, channel: 0 },
                }
            })
            .collect();
        m.process(&mut l[at..end], &mut r[at..end], &here);
    }
    [l, r]
}

fn main() {
    let mut args = std::env::args().skip(1);
    let out = args.next().unwrap_or_else(|| "modular-tour.wav".into());
    let (quality, name) = match args.next().as_deref() {
        Some("Eco") => (0.0, "Eco"),
        Some("Best") => (2.0, "Best"),
        _ => (1.0, "Good"),
    };
    let gap = (RATE * 0.5) as usize;
    let mut all = [Vec::new(), Vec::new()];
    let mut list = String::new();
    for phrase in phrases() {
        // Room for the last release to ring out.
        let len = ((phrase.beats * 60.0 / phrase.tempo + 1.0) * RATE) as usize;
        let mut sum = [vec![0.0f32; len], vec![0.0f32; len]];
        for (sound, notes) in &phrase.parts {
            let made = render(sound, notes, phrase.tempo, len, quality);
            for (to, from) in sum.iter_mut().zip(&made) {
                to.iter_mut().zip(from).for_each(|(x, y)| *x += y);
            }
        }
        let s = all[0].len() as f32 / RATE;
        let _ = writeln!(
            list,
            "{}:{:04.1}  {}",
            (s / 60.0) as u32,
            s % 60.0,
            phrase.what
        );
        for (to, from) in all.iter_mut().zip(sum) {
            to.extend(from);
            to.extend(std::iter::repeat_n(0.0, gap));
        }
    }
    let peak = all.iter().flatten().fold(0.0f32, |a, v| a.max(v.abs()));
    let gain = 0.9 / peak.max(1e-6);
    all.iter_mut().flatten().for_each(|v| *v *= gain);
    applause_audio_file::write_stereo(Path::new(&out), &all[0], &all[1], RATE as u32)
        .expect("the WAV is written");
    let txt = Path::new(&out).with_extension("txt");
    let head = format!(
        "The semi-modular's sounds at {name} quality, 48 kHz, one short original phrase \
         each. One gain for the whole tour ({:+.1} dB), so the sounds are as loud as each \
         other as they come.\n\n",
        20.0 * gain.log10()
    );
    std::fs::write(&txt, head + &list).expect("the list is written");
    println!("{out} and {}", txt.display());
}
