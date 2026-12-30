//! **A tour of the analog effects**: a short phrase dry, then through every
//! model in turn, to listen to.
//!
//! ```text
//! cargo run -p applause-dsp --example fx_tour -- /tmp/fx-tour.wav [eco|good|best]
//! ```
//!
//! The phrase is the synth's own patch playing two bars of chords and a line,
//! over a kick, a snare and a hat from the drum machine. Each model has its own
//! knobs at their defaults, but for a few turned to where the model shows what
//! it is (written beside it), and the rotary speaker is switched from slow to
//! fast halfway through. What is written is a WAV file at 48 kHz; when each
//! part starts, in seconds, is written beside it with `.txt` for its ending.

use applause_dsp::analog::fx::{Effect, MODELS};
use applause_dsp::analog::Quality;
use applause_dsp::drums::DrumMachine;
use applause_dsp::PolySynth;
use applause_plugin::{NoteEvent, Plugin};
use std::path::PathBuf;

const RATE: f32 = 48_000.0;
const BLOCK: usize = 256;
/// Half a second a beat.
const BEAT: usize = 24_000;

/// A note: when, in beats; which; how long, in beats; how hard.
type Note = (f32, u8, f32, f32);

fn chords_and_line() -> Vec<Note> {
    let mut notes = Vec::new();
    // Am7 and Dm9, a bar each.
    for (bar, chord) in [[57u8, 60, 64, 67], [50, 57, 60, 64]].iter().enumerate() {
        for (i, &p) in chord.iter().enumerate() {
            notes.push((bar as f32 * 4.0 + 0.02 * i as f32, p, 1.8, 0.55));
            notes.push((bar as f32 * 4.0 + 2.5 + 0.02 * i as f32, p, 1.2, 0.45));
        }
    }
    for (at, p) in [
        (1.0, 76u8),
        (1.5, 74),
        (2.0, 72),
        (3.0, 69),
        (5.0, 72),
        (5.5, 74),
        (6.0, 76),
        (7.0, 81),
    ] {
        notes.push((at, p, 0.45, 0.7));
    }
    notes
}

fn beat() -> Vec<Note> {
    let mut hits = Vec::new();
    for bar in 0..2 {
        let b = bar as f32 * 4.0;
        hits.extend([
            (b, 36, 0.0, 0.9),
            (b + 1.0, 38, 0.0, 0.8),
            (b + 2.5, 36, 0.0, 0.7),
            (b + 3.0, 38, 0.0, 0.85),
        ]);
        for e in 0..8 {
            hits.push((
                b + 0.5 * e as f32,
                42,
                0.0,
                if e % 2 == 0 { 0.5 } else { 0.3 },
            ));
        }
    }
    hits
}

/// What starts and stops within `at..at + n`.
fn events(notes: &[Note], at: usize, n: usize) -> Vec<NoteEvent> {
    let mut out = Vec::new();
    for &(when, pitch, long, velocity) in notes {
        let on = (when * BEAT as f32) as usize;
        let off = ((when + long) * BEAT as f32) as usize;
        if (at..at + n).contains(&on) {
            out.push(NoteEvent::On {
                frame: (on - at) as u32,
                pitch,
                velocity,
                channel: 0,
            });
        }
        if long > 0.0 && (at..at + n).contains(&off) {
            out.push(NoteEvent::Off {
                frame: (off - at) as u32,
                pitch,
                channel: 0,
            });
        }
    }
    out.sort_by_key(|e| match e {
        NoteEvent::On { frame, .. } | NoteEvent::Off { frame, .. } => *frame,
        _ => 0,
    });
    out
}

/// The phrase, dry: two bars and a little after.
fn phrase() -> (Vec<f32>, Vec<f32>) {
    let n = 8 * BEAT + BEAT / 2;
    let (mut synth, mut drums) = (PolySynth::new(), DrumMachine::new());
    synth.prepare(RATE, BLOCK);
    drums.prepare(RATE, BLOCK);
    let (line, hits) = (chords_and_line(), beat());
    let (mut l, mut r) = (vec![0.0f32; n], vec![0.0f32; n]);
    let (mut dl, mut dr) = (vec![0.0f32; BLOCK], vec![0.0f32; BLOCK]);
    for at in (0..n).step_by(BLOCK) {
        let m = BLOCK.min(n - at);
        synth.process(
            &mut l[at..at + m],
            &mut r[at..at + m],
            &events(&line, at, m),
        );
        dl[..m].fill(0.0);
        dr[..m].fill(0.0);
        drums.process(&mut dl[..m], &mut dr[..m], &events(&hits, at, m));
        for i in 0..m {
            l[at + i] = 0.6 * l[at + i] + 0.5 * dl[i];
            r[at + i] = 0.6 * r[at + i] + 0.5 * dr[i];
        }
    }
    let top = l.iter().chain(&r).fold(0.0f32, |m, v| m.max(v.abs()));
    let gain = 0.5 / top.max(1e-6);
    l.iter_mut().chain(r.iter_mut()).for_each(|v| *v *= gain);
    (l, r)
}

/// Knobs turned from their defaults to show a model, by name.
fn shown(model: &str) -> &'static [(&'static str, f32)] {
    match model {
        "Juno Chorus" => &[("Mode", 2.0)],
        "BBD Flanger" => &[("Feedback", 70.0), ("Mix", 50.0)],
        "Tape Echo" => &[("Heads", 4.0), ("Intensity", 55.0)],
        "Spring Reverb" => &[("Mix", 40.0), ("Dwell", 60.0)],
        "Plate Reverb" => &[("Mix", 35.0)],
        "Ring Modulator" => &[("Frequency", 330.0), ("Mix", 70.0)],
        "Frequency Shifter" => &[
            ("Shift", 40.0),
            ("Out", 0.0),
            ("Feedback", 50.0),
            ("Mix", 60.0),
        ],
        "Drive" => &[("Drive", 20.0), ("Level", -12.0)],
        _ => &[],
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let out = PathBuf::from(args.next().unwrap_or_else(|| "fx-tour.wav".into()));
    let quality = match args.next().as_deref() {
        Some("eco") => Quality::Eco,
        Some("best") => Quality::Best,
        _ => Quality::Good,
    };
    let (dry_l, dry_r) = phrase();
    let tail = 3 * BEAT;
    let gap = BEAT / 2;
    let (mut l, mut r) = (Vec::new(), Vec::new());
    let mut times = String::new();
    let mut add =
        |name: &str, (pl, pr): (Vec<f32>, Vec<f32>), l: &mut Vec<f32>, r: &mut Vec<f32>| {
            times += &format!("{:6.2}  {name}\n", l.len() as f32 / RATE);
            l.extend(pl);
            r.extend(pr);
            l.extend(std::iter::repeat_n(0.0, gap));
            r.extend(std::iter::repeat_n(0.0, gap));
        };
    add("dry", (dry_l.clone(), dry_r.clone()), &mut l, &mut r);
    let mut e = Effect::new();
    e.prepare(RATE, quality);
    for (m, model) in MODELS.iter().enumerate().skip(1) {
        e.set_model(m);
        for &(name, v) in shown(model.name) {
            let i = model
                .knobs
                .iter()
                .position(|k| k.name == name)
                .expect("a knob of that name");
            e.set_knob(i, v);
        }
        let n = dry_l.len() + tail;
        let (mut pl, mut pr) = (dry_l.clone(), dry_r.clone());
        pl.resize(n, 0.0);
        pr.resize(n, 0.0);
        for at in (0..n).step_by(BLOCK) {
            if model.name == "Rotary Speaker" && (4 * BEAT..4 * BEAT + BLOCK).contains(&at) {
                e.set_knob(0, 2.0);
            }
            let m = BLOCK.min(n - at);
            e.process(&mut pl[at..at + m], &mut pr[at..at + m]);
        }
        let said: Vec<String> = shown(model.name)
            .iter()
            .map(|&(k, v)| {
                let knob = model.knobs.iter().find(|n| n.name == k).expect("a knob");
                match knob.steps.get(v as usize) {
                    Some(step) if !knob.steps.is_empty() => format!("{k} {step}"),
                    _ if knob.unit == "%" => format!("{k} {v}%"),
                    _ => format!("{k} {v} {}", knob.unit),
                }
            })
            .collect();
        let name = if said.is_empty() {
            model.name.to_string()
        } else {
            format!("{} ({})", model.name, said.join(", "))
        };
        let name = if model.name == "Rotary Speaker" {
            format!("{name} (slow, then fast at the second bar)")
        } else {
            name
        };
        add(&name, (pl, pr), &mut l, &mut r);
    }
    let top = l.iter().chain(&r).fold(0.0f32, |m, v| m.max(v.abs()));
    if top > 0.98 {
        l.iter_mut()
            .chain(r.iter_mut())
            .for_each(|v| *v *= 0.98 / top);
    }
    applause_audio_file::write_stereo(&out, &l, &r, RATE as u32).expect("the tour written");
    std::fs::write(out.with_extension("txt"), times).expect("the times written");
    println!(
        "{} s at {quality:?}, to {}",
        l.len() as f32 / RATE,
        out.display()
    );
}
