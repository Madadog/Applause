//! **The chip synth, to be listened to**: a short phrase for each family of
//! chips, each kind of noise, and the tricks one at a time, as WAV files.
//!
//! Ignored, since no test can hear. Say where to put them:
//!
//! ```text
//! APPLAUSE_LISTEN=/tmp/chips cargo test -p applause-dsp --test retro_listen \
//!     -- --ignored
//! ```
//!
//! A part is written a sixteenth at a time: `C4` strikes, `-` holds, `.` is
//! silence, and `C4+E4` is both.

use applause_dsp_shared as _;

use std::fmt::Write as _;
use std::path::Path;

use applause_dsp::retro::chips::{Chip, NOISES};
use applause_dsp::retro::draw::{Drawing, Lane, Sequence};
use applause_dsp::retro::params::{param as p, wave as w};
use applause_dsp::retro::presets::Sound;
use applause_dsp::retro::ChipSynth;
use applause_plugin::{NoteEvent, Plugin};

const SR: usize = 48_000;

/// A sound by name, how loud, and what it plays.
type Part = (&'static str, f32, &'static str);

fn pitch(name: &str) -> u8 {
    let mut c = name.chars();
    let step = match c.next().unwrap() {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        other => panic!("no note {other}"),
    };
    let rest: String = c.collect();
    let (bend, octave) = match rest.strip_prefix('#') {
        Some(o) => (1, o),
        None => match rest.strip_prefix('b') {
            Some(o) => (-1, o),
            None => (0, rest.as_str()),
        },
    };
    (step + bend + 12 * (octave.parse::<i32>().unwrap() + 1)) as u8
}

/// When each key goes down (`true`) and comes up, in samples.
fn read(part: &str, step: usize) -> (Vec<(usize, bool, u8)>, usize) {
    let mut out = Vec::new();
    let mut held: Vec<u8> = Vec::new();
    let mut n = 0;
    for token in part.split_whitespace().filter(|t| *t != "|") {
        if token != "-" {
            out.extend(held.drain(..).map(|k| (n * step, false, k)));
            if token != "." {
                held = token.split('+').map(pitch).collect();
                out.extend(held.iter().map(|k| (n * step, true, *k)));
            }
        }
        n += 1;
    }
    out.extend(held.into_iter().map(|k| (n * step, false, k)));
    (out, n * step)
}

fn play(mut s: ChipSynth, events: &[(usize, bool, u8)], n: usize) -> [Vec<f32>; 2] {
    s.prepare(SR as f32, 256);
    let mut out = [vec![0.0; n], vec![0.0; n]];
    let [l, r] = &mut out;
    for (b, (l, r)) in l.chunks_mut(256).zip(r.chunks_mut(256)).enumerate() {
        let now = b * 256;
        let due: Vec<NoteEvent> = events
            .iter()
            .filter(|e| (now..now + 256).contains(&e.0))
            .map(|&(at, on, pitch)| {
                let frame = (at - now) as u32;
                match on {
                    true => NoteEvent::On {
                        frame,
                        pitch,
                        velocity: 1.0,
                        channel: 0,
                    },
                    false => NoteEvent::Off { frame, pitch, channel: 0 },
                }
            })
            .collect();
        s.process(l, r, &due);
    }
    out
}

fn made(sets: &[(u32, f32)], drawing: &Drawing) -> ChipSynth {
    let mut s = ChipSynth::new();
    s.load(sets, drawing);
    s
}

fn sound(name: &str) -> ChipSynth {
    let s = Sound::named(name).unwrap_or_else(|| panic!("no sound {name}"));
    made(&s.params(), &s.drawing())
}

fn mix(parts: &[Part], bpm: f64) -> [Vec<f32>; 2] {
    let step = (SR as f64 * 15.0 / bpm) as usize;
    let end = parts.iter().map(|(.., t)| read(t, step).1).max().unwrap() + SR;
    let mut all = [vec![0.0; end], vec![0.0; end]];
    for (name, gain, text) in parts {
        let heard = play(sound(name), &read(text, step).0, end);
        for (all, heard) in all.iter_mut().zip(&heard) {
            for (a, h) in all.iter_mut().zip(heard) {
                *a += h * gain;
            }
        }
    }
    all
}

/// Sixteen bits, and no louder than a decibel below full.
fn write(dir: &Path, name: &str, sound: [Vec<f32>; 2]) {
    let peak = sound.iter().flatten().fold(0.0f32, |m, y| m.max(y.abs()));
    assert!(peak > 0.01, "{name} is silent");
    let gain = (0.89 / peak).min(1.6) * 32_767.0;
    let data: Vec<u8> = sound[0]
        .iter()
        .zip(&sound[1])
        .flat_map(|(l, r)| [l, r])
        .flat_map(|y| ((y * gain) as i16).to_le_bytes())
        .collect();
    let mut wav = Vec::with_capacity(data.len() + 44);
    wav.extend(b"RIFF");
    wav.extend((data.len() as u32 + 36).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend([1, 0, 2, 0]);
    wav.extend((SR as u32).to_le_bytes());
    wav.extend((SR as u32 * 4).to_le_bytes());
    wav.extend([4, 0, 16, 0]);
    wav.extend(b"data");
    wav.extend((data.len() as u32).to_le_bytes());
    wav.extend(data);
    std::fs::write(dir.join(name), wav).unwrap();
}

/// Every phrase: its file, what it is, its tempo and its parts.
const PHRASES: &[(&str, &str, f64, &[Part])] = &[
    (
        "01-nes",
        "2A03: pulse lead that echoes itself on its own channel, minor and major chords as arpeggios on the second pulse, stepped triangle bass, drums from triangle drops and noise",
        150.0,
        &[
            ("NES echo lead", 0.8, "A4 - - C5 - - E5 - D5 - C5 - B4 - G4 - | A4 - - E4 - - A4 - C5 - B4 - A4 - . . | F4 - - A4 - - C5 - F5 - E5 - D5 - C5 - | B4 - - D5 - - G5 - E5 - - - - - . ."),
            ("NES minor chord", 0.35, "A4 - - - - - - - - - - - - - - - | A4 - - - - - - - - - - - - - - - | . . . . . . . . . . . . . . . . | . . . . . . . . E4 - - - - - - -"),
            ("NES major chord", 0.35, ". . . . . . . . . . . . . . . . | . . . . . . . . . . . . . . . . | F4 - - - - - - - - - - - - - - - | G4 - - - - - - - . . . . . . . ."),
            ("NES triangle bass", 0.9, "A2 - A3 . A2 - A3 . A2 - A3 . G2 - G3 . | A2 - A3 . A2 - A3 . A2 - A3 . E2 - E3 . | F2 - F3 . F2 - F3 . F2 - F3 . F2 - F3 . | G2 - G3 . G2 - G3 . E2 - E3 . E2 - . ."),
            ("NES triangle kick", 0.8, "C3 - . . . . . . C3 - C3 - . . . . | C3 - . . . . . . C3 - C3 - . . . . | C3 - . . . . . . C3 - C3 - . . . . | C3 - . . . . . . C3 - C3 - . . . ."),
            ("NES snare", 0.8, ". . . . G4 - - - . . . . G4 - - - | . . . . G4 - - - . . . . G4 - - - | . . . . G4 - - - . . . . G4 - - - | . . . . G4 - - - . . G4 - G4 - G4 -"),
            ("NES hi-hat", 0.7, "C5 . C5 . C5 . C5 C5 C5 . C5 . C5 . C5 C5 | C5 . C5 . C5 . C5 C5 C5 . C5 . C5 . C5 C5 | C5 . C5 . C5 . C5 C5 C5 . C5 . C5 . C5 C5 | C5 . C5 . C5 . C5 C5 C5 . C5 . C5 . C5 C5"),
        ],
    ),
    (
        "02-famicom-cartridges",
        "VRC6 saw bass and saw-and-pulse lead, an N163 organ, Disk System bell and flute",
        116.0,
        &[
            ("VRC6 saw and pulse", 0.7, "D5 - - - F5 - E5 - D5 - - - A4 - - - | Bb4 - - - D5 - C5 - A4 - - - - - - - | G4 - - - Bb4 - A4 - G4 - - - F4 - - - | E4 - - - G4 - Bb4 - A4 - - - - - - -"),
            ("VRC6 saw bass", 0.8, "D2 - . D2 D3 - D2 - D2 - . D2 C3 - C2 - | Bb1 - . Bb1 Bb2 - Bb1 - F2 - . F2 F3 - F2 - | G1 - . G1 G2 - G1 - Bb1 - . Bb1 Bb2 - Bb1 - | C2 - . C2 C3 - C2 - A1 - . A1 A2 - A1 -"),
            ("N163 organ", 0.5, "D4+F4+A4 - - - - - . . D4+F4+A4 - - - - - . . | D4+F4+Bb4 - - - - - . . C4+F4+A4 - - - - - . . | Bb3+D4+G4 - - - - - . . Bb3+D4+F4 - - - - - . . | Bb3+C4+E4 - - - - - . . A3+C#4+E4 - - - - - . ."),
            ("Disk System bell", 0.4, "D6 - - - - - - - . . . . A5 - - - | F6 - - - - - - - . . . . . . . . | G5 - - - - - - - . . . . D6 - - - | E6 - - - - - - - C#6 - - - - - - -"),
        ],
    ),
    (
        "03-game-boy",
        "Two pulses, the 4-bit wave channel as a bass, and the noise channel; hard left, both and right",
        132.0,
        &[
            ("Game Boy lead", 0.7, "E5 - - G5 - - B5 - A5 - G5 - F#5 - D5 - | E5 - - - - - . . B4 - D5 - E5 - . . | C5 - - E5 - - G5 - F#5 - E5 - D5 - B4 - | E5 - - - - - - - - - - - . . . ."),
            ("Game Boy wide chord", 0.5, ". . G4 - . . G4 - . . G4 - . . G4 - | . . G4 - . . G4 - . . D4 - . . D4 - | . . C4 - . . C4 - . . D4 - . . D4 - | . . G4 - . . G4 - . . G4 - G4 - - -"),
            ("Game Boy wave bass", 0.9, "E2 - . E2 - . E2 - E3 - . E2 - . E2 - | G2 - . G2 - . G2 - D2 - . D2 - . D2 - | C2 - . C2 - . C2 - D2 - . D2 - . D2 - | E2 - . E2 - . E2 - E3 - . E2 - - - -"),
            ("Game Boy snare", 0.6, ". . . . C4 . . . . . . . C4 . . . | . . . . C4 . . . . . . . C4 . . . | . . . . C4 . . . . . . . C4 . . . | . . . . C4 . . . C4 . C4 . C4 C4 C4 ."),
            ("Game Boy 7-bit noise", 0.35, "C6 . . . . . C6 . . . C6 . . . . . | C6 . . . . . C6 . . . C6 . . . . . | C6 . . . . . C6 . . . C6 . . . . . | C6 . . . . . C6 . . . . . . . . ."),
        ],
    ),
    (
        "04-sid",
        "Sliding pulse lead with its width swept, four-note arpeggio, filtered bass with the saw and the pulse together, drums that change wave every tick",
        125.0,
        &[
            ("SID pulse lead", 0.8, "G4 - - - Bb4 - - - D5 - C5 - Bb4 - C5 - | D5 - - - - - F5 - D5 - - - C5 - Bb4 - | Eb5 - - - D5 - - - C5 - Bb4 - A4 - Bb4 - | G4 - - - - - - - F#4 - - - - - . ."),
            ("SID arpeggio", 0.45, "G4 - - - - - - - - - - - - - - - | G4 - - - - - - - - - - - - - - - | C4 - - - - - - - - - - - - - - - | G4 - - - - - - - D4 - - - - - - -"),
            ("SID filter bass", 0.9, "G2 . G2 G3 . G2 F2 G2 G2 . G2 G3 . G2 Bb2 D3 | G2 . G2 G3 . G2 F2 G2 G2 . G2 G3 . G2 Bb2 D3 | C3 . C3 C4 . C3 Bb2 C3 C3 . C3 C4 . C3 Eb3 G3 | G2 . G2 G3 . G2 F2 G2 D2 . D2 D3 . D2 F#2 A2"),
            ("SID kick", 0.8, "C4 - - - . . . . C4 - - - . . . . | C4 - - - . . . . C4 - - - . . . . | C4 - - - . . . . C4 - - - . . . . | C4 - - - . . . . C4 - - - . . . ."),
            ("SID snare", 0.8, ". . . . C4 - - - . . . . C4 - - - | . . . . C4 - - - . . . . C4 - - - | . . . . C4 - - - . . . . C4 - - - | . . . . C4 - - - . . . . C4 - C4 -"),
        ],
    ),
    (
        "05-sid-sync-and-ring",
        "Hard sync swept by an LFO, a ring-modulated bell, pulse and triangle joined as a bass, a detuned pad",
        96.0,
        &[
            ("SID hard sync", 0.7, "C3 - - - - - - - Eb3 - - - - - - - | F3 - - - - - - - G3 - - - Bb3 - - -"),
            ("SID ring bell", 0.6, ". . . . G4 - - - . . . . C5 - - - | . . . . F4 - - - . . . . D5 - - -"),
            ("SID joined waves bass", 0.8, "C2 - - C2 - - C3 - C2 - - C2 - - Bb1 - | F2 - - F2 - - F3 - G2 - - G2 - - Bb2 -"),
            ("SID pulse pad", 0.4, "C4+Eb4+G4 - - - - - - - - - - - - - - - | C4+F4+Ab4 - - - - - - - B3+D4+G4 - - - - - - -"),
        ],
    ),
    (
        "06-ay-and-ym",
        "The envelope let through by a square (buzz), three-decibel steps, arpeggios panned apart, drums from tone and noise",
        128.0,
        &[
            ("AY lead", 0.6, "E5 - C5 - A4 - C5 - E5 - - - D5 - C5 - | B4 - - - G4 - - - B4 - - - D5 - - - | C5 - A4 - F4 - A4 - C5 - - - B4 - A4 - | G#4 - - - B4 - - - E5 - - - - - - -"),
            ("AY chord", 0.45, "A4 - - . A4 - . A4 - . A4 - A4 - - . | E4 - - . E4 - . E4 - . E4 - E4 - - . | F4 - - . F4 - . F4 - . F4 - F4 - - . | E4 - - . E4 - . E4 - . E4 - E4 - - ."),
            ("AY buzz bass", 0.8, "A2 - A2 . A2 A2 . A2 A2 - A2 . A2 A2 . G2 | E2 - E2 . E2 E2 . E2 E2 - E2 . E2 E2 . E2 | F2 - F2 . F2 F2 . F2 F2 - F2 . F2 F2 . F2 | E2 - E2 . E2 E2 . E2 E2 - E2 . G#2 - B2 -"),
            ("AY noise drum", 0.6, ". . . . A4 - - - . . . . A4 - - - | . . . . A4 - - - . . . . A4 - - - | . . . . A4 - - - . . . . A4 - - - | . . . . A4 - - - . . A4 - A4 - A4 -"),
            ("ST buzz lead", 0.5, ". . . . . . . . . . . . . . . . | E4 - - - - - - - G4 - - - - - - - | . . . . . . . . . . . . . . . . | B4 - - - - - - - G#4 - - - - - - -"),
        ],
    ),
    (
        "07-sn76489",
        "Two squares a little apart, the periodic noise as a bass, white noise as a cymbal",
        140.0,
        &[
            ("Master System lead", 0.7, "C5 - E5 - G5 - E5 - F5 - - - D5 - - - | E5 - C5 - A4 - C5 - D5 - - - - - . . | C5 - E5 - G5 - C6 - B5 - - - G5 - - - | A5 - G5 - F5 - D5 - C5 - - - - - . ."),
            ("SN periodic bass", 0.8, "C2 - . C2 C3 - . . D2 - . D2 D3 - . . | A1 - . A1 A2 - . . G1 - . G1 G2 - . . | C2 - . C2 C3 - . . G1 - . G1 G2 - . . | F1 - . F1 G1 - G2 - C2 - - - - - . ."),
            ("SN cymbal", 0.4, "C5 . . . C5 . . . C5 . . . C5 . . . | C5 . . . C5 . . . C5 . . . C5 . C5 . | C5 . . . C5 . . . C5 . . . C5 . . . | C5 . C5 . C5 . C5 . C5 - - - - - - -"),
        ],
    ),
    (
        "08-pc-engine",
        "Thirty-two steps of five bits: a drawn lead, strings on two channels, a bass that steps through its waves",
        112.0,
        &[
            ("PC Engine lead", 0.7, "F5 - - - A5 - - - G5 - F5 - E5 - C5 - | D5 - - - F5 - - - E5 - - - - - . . | Bb4 - - - D5 - - - F5 - E5 - D5 - Bb4 - | C5 - - - E5 - - - F5 - - - - - . ."),
            ("PC Engine strings", 0.4, "F4+A4+C5 - - - - - - - E4+G4+C5 - - - - - - - | D4+F4+A4 - - - - - - - E4+G4+C5 - - - - - - - | D4+F4+Bb4 - - - - - - - D4+G4+Bb4 - - - - - - - | C4+E4+Bb4 - - - - - - - C4+F4+A4 - - - - - - -"),
            ("PC Engine slap bass", 0.9, "F2 . F3 F2 . F2 F3 . C2 . C3 C2 . C2 C3 . | D2 . D3 D2 . D2 D3 . C2 . C3 C2 . C2 E2 . | Bb1 . Bb2 Bb1 . Bb1 Bb2 . G1 . G2 G1 . G1 G2 . | C2 . C3 C2 . C2 C3 . F2 . F3 F2 F2 . . ."),
        ],
    ),
    (
        "09-scc-and-namco",
        "Thirty-two steps of eight bits with an echo, over a bass; then the arcade's four bits",
        136.0,
        &[
            ("SCC lead", 0.8, "D5 - . D5 F5 - A5 - G5 - F5 - E5 - C5 - | D5 - - - - - . . . . . . . . . . | . . . . . . . . . . . . . . . . | . . . . . . . . . . . . . . . ."),
            ("SCC bass", 0.9, "D2 - D2 D3 . D2 C3 D3 C2 - C2 C3 . C2 Bb1 C2 | D2 - D2 D3 . D2 C3 D3 D2 - - - . . . . | . . . . . . . . . . . . . . . . | . . . . . . . . . . . . . . . ."),
            ("Namco arcade lead", 0.8, ". . . . . . . . . . . . . . . . | . . . . . . . . . . . . . . . . | C5 E5 G5 C6 G5 E5 C5 E5 D5 F5 A5 D6 A5 F5 D5 F5 | G5 B5 D6 G6 D6 B5 G5 B5 C6 - - - - - - -"),
            ("Namco siren", 0.4, ". . . . . . . . . . . . . . . . | . . . . . . . . . . . . . . . . | . . . . . . . . . . . . . . . . | C4 - - - - - - - - - - - - - - -"),
        ],
    ),
    (
        "10-paula",
        "Eight-bit loops on four channels, left right right left: a pad, a wave that a tracker would have filtered by hand, a lead",
        125.0,
        &[
            ("Paula pad", 0.7, "A3+C4+E4 - - - - - - - - - - - - - - - | F3+A3+C4 - - - - - - - G3+B3+D4 - - - - - - -"),
            ("Paula wave sequence", 0.7, "A2 - A2 A2 - A2 A2 - A2 - A2 A2 - A2 G2 - | F2 - F2 F2 - F2 F2 - G2 - G2 G2 - G2 B2 -"),
            ("Paula chip lead", 0.5, "E5 - - D5 - - C5 - - - B4 - C5 - D5 - | C5 - - A4 - - F4 - G4 - - - B4 - D5 -"),
        ],
    ),
    (
        "11-atari",
        "POKEY: squares out of tune as they were, a bass from the 4-bit register, an explosion; then the 2600: five bits of pitch and nothing more",
        110.0,
        &[
            ("POKEY lead", 0.7, "C5 - Eb5 - F5 - G5 - Bb5 - G5 - F5 - Eb5 - | C5 - - - - - - - . . . . . . . . | . . . . . . . . . . . . . . . . | . . . . . . . . . . . . . . . ."),
            ("POKEY buzz bass", 0.7, "C3 - C3 C3 - C3 C3 - Bb2 - Bb2 Bb2 - Bb2 Bb2 - | C3 - - - - - - - . . . . . . . . | . . . . . . . . . . . . . . . . | . . . . . . . . . . . . . . . ."),
            ("POKEY explosion", 0.6, ". . . . . . . . . . . . . . . . | . . . . . . . . C4 - - - - - - - | . . . . . . . . . . . . . . . . | . . . . . . . . . . . . . . . ."),
            ("TIA square", 0.6, ". . . . . . . . . . . . . . . . | . . . . . . . . . . . . . . . . | C6 - E6 - G6 - E6 - C6 - A5 - G5 - - - | C6 - E6 - G6 - C7 - - - - - . . . ."),
            ("TIA buzz", 0.6, ". . . . . . . . . . . . . . . . | . . . . . . . . . . . . . . . . | C4 . C4 . C4 . C4 . A3 . A3 . G3 . G3 . | C4 . C4 . C4 . C4 . C3 - - - . . . ."),
        ],
    ),
    (
        "12-beeper",
        "One wire: a pulse that thins to nothing, and three notes a tick each pretending to be a chord",
        120.0,
        &[
            ("Beeper lead", 0.8, "G4 . G4 . B4 - D5 - C5 . A4 . F#4 - D4 - | . . . . . . . . . . . . . . . ."),
            ("Beeper chords", 0.8, ". . . . . . . . . . . . . . . . | G4+B4+D5 - - - - - - - G4+C5+E5 - - - - - . ."),
        ],
    ),
    (
        "13-no-chip",
        "The same instrument with nothing to hold it to: wide saws and a drawn wave, in tune and smooth",
        118.0,
        &[
            ("Wide saws", 0.5, "E4+G4+B4 - - - - - - - D4+F#4+B4 - - - - - - - | C4+E4+G4 - - - - - - - D4+F#4+A4 - - - - - - -"),
            ("Drawn wave, in tune", 0.8, "E5 - G5 - B5 - - - A5 - F#5 - D5 - - - | E5 - - - G5 - - - F#5 - - - - - - -"),
        ],
    ),
];

/// One sequence on one lane.
fn lane(lane: Lane, s: Sequence) -> Drawing {
    let mut d = Drawing::default();
    *d.lane_mut(lane) = s;
    d
}

type Trick = (
    &'static str,
    &'static str,
    Vec<(u32, f32)>,
    Drawing,
    &'static str,
);

/// The tricks, one after another, on a plain 2A03 pulse.
fn tricks() -> Vec<Trick> {
    let none = Drawing::default;
    let vibrato = |wait: f32| {
        vec![
            (p::LFO_1 + p::DEPTH, 30.0),
            (p::LFO_1 + p::WAIT, wait),
            (p::LFO_1 + p::RATE, 6.0),
        ]
    };
    let one = [(p::PLAY, 1.0), (p::LEGATO, 1.0)];
    let chord = || lane(Lane::Arpeggio, Sequence::of(&[0, 4, 7]).repeat(0));
    let fade = [(p::DECAY, 0.4), (p::SUSTAIN, 0.0)];
    let line = "C4 - G4 - C5 - G4 - Eb5 - D5 - C5 - - -";
    let held = "C5 - - - - - - - F4 - - - - - - -";
    vec![
        ("plain", "with nothing done to it", vec![], none(), line),
        (
            "arpeggio-table",
            "a chord as a table, a note a tick at 60 Hz",
            vec![],
            chord(),
            held,
        ),
        (
            "arpeggio-50hz",
            "the same at 50 Hz, where PAL music got its sound",
            vec![(p::TICK, 0.0)],
            chord(),
            held,
        ),
        (
            "arpeggio-slow",
            "the same, four ticks a note",
            vec![],
            lane(Lane::Arpeggio, Sequence::of(&[0, 4, 7]).repeat(0).speed(4)),
            held,
        ),
        (
            "arpeggio-held",
            "the keys that are held, up and down over two octaves",
            vec![
                (p::PLAY, 2.0),
                (p::ARP_TICKS, 3.0),
                (p::ARP_ORDER, 2.0),
                (p::ARP_OCTAVES, 2.0),
            ],
            none(),
            "C4+E4+G4 - - - - - - - C4+F4+A4 - - - - - - -",
        ),
        (
            "duty-sequence",
            "from thin to square, two ticks each",
            fade.to_vec(),
            lane(Lane::Wave, Sequence::of(&[0, 1, 3, 7]).speed(2)),
            line,
        ),
        (
            "vibrato-delayed",
            "a vibrato that waits a third of a second",
            vibrato(0.33),
            none(),
            held,
        ),
        (
            "glide",
            "from note to note without striking again",
            [&one[..], &[(p::GLIDE, 0.12)]].concat(),
            none(),
            line,
        ),
        (
            "slide-up",
            "every note arrives from a fifth below",
            vec![(p::DROP, -7.0), (p::DROP_TIME, 0.08)],
            none(),
            line,
        ),
        (
            "retrigger",
            "struck again every four ticks, quieter each time",
            [&fade[..], &[(p::RETRIGGER, 4.0), (p::RETRIGGER_FADE, 18.0)]].concat(),
            none(),
            held,
        ),
        (
            "note-cut",
            "every note cut after five ticks",
            vec![(p::CUT, 5.0)],
            none(),
            line,
        ),
        (
            "echo",
            "one channel echoing itself",
            [
                &fade[..],
                &[
                    (p::PLAY, 1.0),
                    (p::ECHO, 9.0),
                    (p::ECHO_LEVEL, 50.0),
                    (p::ECHOES, 3.0),
                ],
            ]
            .concat(),
            none(),
            "C4 . . G4 . . . . Eb5 . . . . . . .",
        ),
        (
            "sweep-down",
            "the 2A03's own sweep, an eighth at a time",
            vec![(p::SWEEP, -3.0), (p::SWEEP_RATE, 60.0)],
            none(),
            "C6 - - - C6 - - - C6 - - - C6 - - -",
        ),
        (
            "pulse-width-sweep",
            "a pulse's width moved smoothly by an LFO",
            vec![
                (p::OSC_A + p::DUTY_STEPS, 0.0),
                (p::MOTION, 1.0),
                (p::LFO_2 + p::DEPTH, 85.0),
                (p::LFO_2 + p::RATE, 0.7),
            ],
            none(),
            "C3 - - - - - - - Eb3 - - - - - - -",
        ),
        (
            "chip-tuning",
            "high notes as the 2A03's register has them, and then in tune",
            vec![],
            none(),
            "C6 - E6 - G6 - C7 - E7 - G7 - C8 - - -",
        ),
        (
            "perfect-tuning",
            "the same notes in tune",
            vec![(p::STRICT, 0.0)],
            none(),
            "C6 - E6 - G6 - C7 - E7 - G7 - C8 - - -",
        ),
    ]
}

#[test]
#[ignore = "writes files to listen to; see the top of the file"]
fn write_them() {
    let dir = std::env::var("APPLAUSE_LISTEN").expect("APPLAUSE_LISTEN says where");
    let dir = Path::new(&dir);
    std::fs::create_dir_all(dir).unwrap();
    let mut index = String::from("PHRASES, one for each family\n\n");
    for (file, what, bpm, parts) in PHRASES {
        write(dir, &format!("{file}.wav"), mix(parts, *bpm));
        writeln!(index, "{file}.wav\n    {what}").unwrap();
    }

    index.push_str(
        "\nNOISES, each at six speeds, low to high, then in tune where its loop is short\n\n",
    );
    let chip = Chip::named("No chip").unwrap().sets;
    for (n, &(name, bits, taps, heard, gate)) in NOISES.iter().enumerate() {
        let sets = |follow: f32| {
            let mut s = chip.to_vec();
            s.extend([
                (p::OSC_A + p::WAVE, f32::from(w::OFF)),
                (p::NOISE, heard as f32),
                (p::NOISE_BITS, bits as f32),
                (p::NOISE_TAPS, taps as f32),
                (p::NOISE_GATE, gate as f32),
                (p::NOISE_FOLLOW, follow),
            ]);
            made(&s, &Drawing::default())
        };
        let step = SR / 8;
        let speeds = "C3 - - . C4 - - . C5 - - . C6 - - . C7 - - . C8 - - . . .";
        let (events, len) = read(speeds, step);
        let mut all = play(sets(1.0), &events, len);
        let short = [
            "93",
            "Boy 7-bit",
            "periodic",
            "4-bit",
            "5-bit",
            "31",
            "5 into 4",
            "square",
        ];
        if short.iter().any(|s| name.contains(s)) {
            let tune = "C3 - E3 - G3 - C4 - G3 - E3 - C3 - - - . .";
            let (events, len) = read(tune, step);
            let tuned = play(sets(2.0), &events, len);
            for (all, tuned) in all.iter_mut().zip(tuned) {
                all.extend(tuned);
            }
        }
        let file = name.to_lowercase();
        let file: String = file
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        let file = file
            .split('-')
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>();
        let file = format!("noise-{:02}-{}.wav", n + 1, file.join("-"));
        write(dir, &file, all);
        writeln!(index, "{file}\n    {name}: {bits} bits").unwrap();
    }

    index.push_str("\nTRICKS, one at a time on a plain pulse\n\n");
    for (n, (name, what, sets, drawing, line)) in tricks().into_iter().enumerate() {
        let mut all = Chip::named("2A03").unwrap().sets.to_vec();
        all.push((p::OSC_A + p::DUTY, 25.0));
        all.extend(sets);
        let (events, len) = read(line, SR * 15 / 120);
        let heard = play(made(&all, &drawing), &events, len + SR / 2);
        let file = format!("trick-{:02}-{name}.wav", n + 1);
        write(dir, &file, heard);
        writeln!(index, "{file}\n    {what}").unwrap();
    }
    std::fs::write(dir.join("index.txt"), index).unwrap();
}
