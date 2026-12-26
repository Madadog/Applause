//! **A voice whose pitch is known**, for the tests of what is done to one: a
//! glottal pulse as its harmonics, each as loud and as late as the throat makes
//! it at that moment, with breath, consonants, vibrato and glides. Nothing in it
//! is above half the rate, and where its resonances are is written down.
#![allow(dead_code)]

use std::f64::consts::{PI, TAU};

/// The first four resonances of a mouth, in Hz.
pub type Mouth = [f64; 4];

pub const AH: Mouth = [730.0, 1_090.0, 2_440.0, 3_400.0];
pub const EE: Mouth = [270.0, 2_290.0, 3_010.0, 3_700.0];
pub const OO: Mouth = [300.0, 870.0, 2_240.0, 3_300.0];
pub const EH: Mouth = [530.0, 1_840.0, 2_480.0, 3_500.0];
pub const OH: Mouth = [570.0, 840.0, 2_410.0, 3_300.0];
/// How wide each is.
const WIDE: Mouth = [70.0, 90.0, 120.0, 180.0];

pub fn hz(note: f64) -> f64 {
    440.0 * 2f64.powf((note - 69.0) / 12.0)
}

pub fn note(hz: f64) -> f64 {
    69.0 + 12.0 * (hz / 440.0).log2()
}

/// What a mouth does to a frequency: how loud, and by how much late.
fn throat(mouth: &Mouth, f: f64) -> (f64, f64) {
    let (mut loud, mut turn) = (1.0, 0.0);
    for (at, wide) in mouth.iter().zip(WIDE) {
        let re = 1.0 - (f / at).powi(2);
        let im = f * wide / (at * at);
        loud /= re.hypot(im);
        turn -= im.atan2(re);
    }
    (loud, turn)
}

/// One thing sung.
pub enum Part<'a> {
    /// A vowel: from one mouth to another, for so many seconds, at the note
    /// (MIDI, with a fraction) that `at` says for each second into it.
    Vowel(Mouth, Mouth, f64, &'a dyn Fn(f64) -> f64),
    /// A hiss about `hz`, `wide`, for so long, so loud.
    Hiss(f64, f64, f64, f64),
    Rest(f64),
}

pub struct Sung {
    pub rate: f64,
    pub wave: Vec<f32>,
    /// The note at every sample, and none where there is not one.
    pub notes: Vec<Option<f64>>,
}

/// Sing it, with so much breath in the vowels (0.01 is some).
pub fn sing(rate: f64, breath: f64, parts: &[Part]) -> Sung {
    let mut out = Sung {
        rate,
        wave: Vec::new(),
        notes: Vec::new(),
    };
    let mut seed = 0x1234_5678u32;
    let mut white = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        f64::from(seed) / f64::from(u32::MAX) * 2.0 - 1.0
    };
    const STEP: usize = 32;
    // The turn of the first harmonic, which goes on from vowel to vowel.
    let mut turn = 0.0f64;
    let mut hiss = [0.0f64; 4];
    for part in parts {
        let secs = match part {
            Part::Vowel(_, _, s, _) | Part::Rest(s) | Part::Hiss(_, _, s, _) => *s,
        };
        let n = (secs * rate) as usize;
        let edge = |k: usize, over: f64| {
            let t = (k.min(n - 1 - k)) as f64 / (over * rate);
            0.5 - 0.5 * (PI * t.min(1.0)).cos()
        };
        match part {
            Part::Rest(_) => {
                out.wave.extend(std::iter::repeat_n(0.0, n));
                out.notes.extend(std::iter::repeat_n(None, n));
            }
            Part::Hiss(at, wide, _, loud) => {
                let r = (-PI * wide / rate).exp();
                let c = 2.0 * r * (TAU * at / rate).cos();
                for k in 0..n {
                    let y = white() * (1.0 - r) * 2.0 + c * hiss[0] - r * r * hiss[1];
                    (hiss[1], hiss[0]) = (hiss[0], y);
                    out.wave.push((y * loud * edge(k, 0.008)) as f32);
                    out.notes.push(None);
                }
            }
            Part::Vowel(from, to, _, at) => {
                let mut done = 0;
                let mut was: Vec<(f64, f64)> = Vec::new();
                while done < n {
                    let len = STEP.min(n - done);
                    let x = done as f64 / n as f64;
                    let blend = 0.5 - 0.5 * (PI * x).cos();
                    let mouth: Mouth =
                        std::array::from_fn(|i| from[i] + (to[i] - from[i]) * blend);
                    let f = hz(at(done as f64 / rate));
                    let top = ((0.46 * rate / f) as usize).min(400);
                    let now: Vec<(f64, f64)> = (1..=top)
                        .map(|h| {
                            let (loud, late) = throat(&mouth, h as f64 * f);
                            // The highest ones fade as they go over the top.
                            let left = (0.46 * rate - h as f64 * f) / (0.03 * rate);
                            (0.06 * loud * left.min(1.0) / h as f64, late)
                        })
                        .collect();
                    if was.is_empty() {
                        was.clone_from(&now);
                    }
                    for k in 0..len {
                        let t = (done + k) as f64 / rate;
                        let note = at(t);
                        turn += hz(note) / rate;
                        let u = k as f64 / len as f64;
                        let mut y = 0.0;
                        for (h, (to, from)) in now.iter().zip(&was).enumerate() {
                            // The short way round.
                            let by = (to.1 - from.1 + PI).rem_euclid(TAU) - PI;
                            let late = from.1 + by * u;
                            let loud = from.0 + (to.0 - from.0) * u;
                            y += loud * (TAU * ((h + 1) as f64 * turn).fract() + late).cos();
                        }
                        // Breath, louder as the folds open.
                        let open = 0.6 + 0.4 * (TAU * turn).cos();
                        let r = 0.6;
                        hiss[2] = white() + r * hiss[2];
                        hiss[3] = hiss[2] - 0.9 * hiss[3];
                        y += breath * open * hiss[3];
                        let e = edge(done + k, 0.025);
                        out.wave.push((y * e) as f32);
                        // Too quiet to be asked about right at the ends.
                        out.notes.push((e > 0.2).then_some(note));
                    }
                    was = now;
                    done += len;
                }
            }
        }
    }
    out
}

/// Hold one vowel at one note.
pub fn held(rate: f64, mouth: Mouth, note: f64, secs: f64) -> Vec<f32> {
    sing(rate, 0.0, &[Part::Vowel(mouth, mouth, secs, &|_| note)]).wave
}

/// Where a finished sound is put for somebody to hear, if they asked for it.
pub fn keep(name: &str, rate: f64, sides: &[&[f32]]) {
    let Ok(folder) = std::env::var("APPLAUSE_LISTEN") else {
        return;
    };
    let n = sides[0].len();
    let mut bytes = Vec::with_capacity(44 + n * sides.len() * 4);
    let block = (sides.len() * 4) as u16;
    let data = (n * sides.len() * 4) as u32;
    bytes.extend(b"RIFF");
    bytes.extend((36 + data).to_le_bytes());
    bytes.extend(b"WAVEfmt ");
    bytes.extend(16u32.to_le_bytes());
    bytes.extend(3u16.to_le_bytes());
    bytes.extend((sides.len() as u16).to_le_bytes());
    bytes.extend((rate as u32).to_le_bytes());
    bytes.extend((rate as u32 * u32::from(block)).to_le_bytes());
    bytes.extend(block.to_le_bytes());
    bytes.extend(32u16.to_le_bytes());
    bytes.extend(b"data");
    bytes.extend(data.to_le_bytes());
    for k in 0..n {
        for side in sides {
            bytes.extend(side[k].to_le_bytes());
        }
    }
    let path = std::path::Path::new(&folder).join(format!("{name}.wav"));
    std::fs::write(path, bytes).expect("somewhere to put it");
}
