//! A tour of the spectral synth: short phrases, one after another, written to
//! a WAV, with a list of where each begins.
//!
//! ```text
//! cargo run -p applause-dsp --example spectral_render -- tour.wav tour.txt
//! ```

use std::fmt::Write as _;

use applause_dsp::spectral::draw::Drawing;
use applause_dsp::spectral::params::param as p;
use applause_dsp::spectral::presets::PRESETS;
use applause_dsp::spectral::resynth;
use applause_dsp::spectral::SpectralSynth;
use applause_plugin::{NoteEvent, Plugin};

const SR: u32 = 48_000;
const BLOCK: usize = 256;
const GAP: f32 = 0.7;

/// Something that happens in a phrase, at a time in seconds.
enum Ev {
    /// A note: its key, how long, how hard.
    Note(f32, u8, f32, f32),
    Param(f32, u32, f32),
    Bend(f32, i16),
    Wheel(f32, u8),
}

struct Phrase {
    name: &'static str,
    sound: &'static str,
    sets: Vec<(u32, f32)>,
    events: Vec<Ev>,
    seconds: f32,
    /// A sound to take apart first.
    sound_apart: bool,
}

fn chord(at: f32, keys: &[u8], len: f32, vel: f32) -> Vec<Ev> {
    keys.iter().map(|&k| Ev::Note(at, k, len, vel)).collect()
}

/// Notes one after another: key and beats, at `beat` seconds a beat.
fn line(at: f32, beat: f32, notes: &[(u8, f32)], legato: bool, vel: f32) -> Vec<Ev> {
    let mut t = at;
    let mut out = Vec::new();
    for &(k, beats) in notes {
        let len = beat * beats * if legato { 1.05 } else { 0.85 };
        if k > 0 {
            out.push(Ev::Note(t, k, len, vel));
        }
        t += beat * beats;
    }
    out
}

fn phrases() -> Vec<Phrase> {
    let ph = |name, sound, events: Vec<Ev>, seconds| Phrase {
        name,
        sound,
        sets: vec![],
        events,
        seconds,
        sound_apart: false,
    };
    let mut all = vec![];
    // 1. A pad: four chords.
    let mut e = vec![];
    for (n, keys) in [
        [48, 55, 64, 67],
        [45, 52, 60, 64],
        [41, 48, 57, 60],
        [43, 50, 59, 62],
    ]
    .iter()
    .enumerate()
    {
        e.extend(chord(n as f32 * 1.8, keys, 1.75, 0.7));
    }
    all.push(ph("A warm pad, four chords", "Warm Pad", e, 9.0));
    // 2. Bells.
    let mut e = vec![];
    for (n, k) in [60u8, 55, 64, 48, 67].iter().enumerate() {
        e.push(Ev::Note(n as f32 * 0.9, *k, 0.5, 0.9));
    }
    all.push(ph("Church bells", "Church Bell", e, 7.5));
    // 3. An organ.
    let mut e = chord(0.0, &[48, 55, 60, 64], 1.4, 0.8);
    e.extend(chord(1.5, &[50, 57, 62, 65], 1.4, 0.8));
    e.extend(line(
        3.0,
        0.22,
        &[
            (72, 1.0),
            (74, 1.0),
            (76, 1.0),
            (79, 2.0),
            (76, 1.0),
            (72, 3.0),
        ],
        false,
        0.8,
    ));
    e.extend(chord(3.0, &[48, 55, 64], 2.0, 0.7));
    all.push(ph("A tonewheel organ", "Drawbar Organ", e, 6.0));
    // 4. A choir.
    let mut e = chord(0.0, &[50, 57, 62, 65, 69], 3.4, 0.7);
    e.extend(chord(3.5, &[48, 55, 60, 64, 67], 3.0, 0.7));
    all.push(ph("A choir singing ah", "Ah Choir", e, 7.5));
    // 5. Vowels moving.
    let e = chord(0.0, &[45, 52, 57, 60, 64], 6.0, 0.7);
    all.push(ph("Vowels, moved by an LFO", "Vowel Morph", e, 7.0));
    // 6. A talking lead, legato.
    let mut e = line(
        0.0,
        0.32,
        &[
            (62, 2.0),
            (65, 1.0),
            (67, 1.0),
            (69, 3.0),
            (67, 1.0),
            (65, 2.0),
            (62, 4.0),
        ],
        true,
        0.85,
    );
    e.push(Ev::Wheel(2.5, 90));
    e.push(Ev::Wheel(4.5, 0));
    all.push(ph(
        "A lead that talks, legato, and the wheel",
        "Talking Lead",
        e,
        5.8,
    ));
    // 7. Glass.
    let e = line(
        0.0,
        0.45,
        &[
            (72, 1.0),
            (76, 1.0),
            (79, 1.0),
            (84, 3.0),
            (77, 1.0),
            (81, 3.0),
        ],
        false,
        0.7,
    );
    all.push(ph("A glass harmonica", "Glass Harmonica", e, 6.0));
    // 8. Four spectra, morphed.
    let e = chord(0.0, &[41, 53, 60, 65, 69], 8.0, 0.75);
    all.push(ph(
        "Four spectra, morphed by two slow LFOs",
        "Slow Morph",
        e,
        9.5,
    ));
    // 9. A bass line.
    let bass = [
        (36, 1.0),
        (36, 1.0),
        (48, 1.0),
        (36, 1.0),
        (39, 1.0),
        (41, 1.0),
        (43, 2.0),
        (36, 1.0),
        (36, 1.0),
        (46, 1.0),
        (36, 1.0),
        (43, 2.0),
        (41, 1.0),
        (39, 1.0),
    ];
    let e = line(0.0, 0.2, &bass, false, 0.9);
    all.push(ph(
        "A bass line, the filter opened by an envelope",
        "Saw Bass",
        e,
        4.0,
    ));
    // 10. A lead with a bend.
    let mut e = line(
        0.0,
        0.3,
        &[
            (69, 1.0),
            (72, 1.0),
            (74, 3.0),
            (76, 1.0),
            (74, 1.0),
            (72, 4.0),
        ],
        true,
        0.85,
    );
    for k in 0..12 {
        e.push(Ev::Bend(1.0 + k as f32 * 0.02, (k * 680) as i16));
    }
    e.push(Ev::Bend(1.6, 0));
    all.push(ph("A lead, bent and with vibrato", "Bright Lead", e, 4.4));
    // 11. Plucks.
    let arp: Vec<(u8, f32)> = [
        60, 64, 67, 72, 76, 72, 67, 64, 57, 60, 64, 69, 72, 69, 64, 60,
    ]
    .iter()
    .map(|&k| (k, 1.0))
    .collect();
    let e = line(0.0, 0.15, &arp, false, 0.8);
    all.push(ph(
        "Plucks: higher partials die sooner",
        "Spectral Pluck",
        e,
        3.6,
    ));
    // 12. A kalimba.
    let e = line(
        0.0,
        0.25,
        &[
            (72, 1.0),
            (76, 1.0),
            (79, 1.0),
            (74, 1.0),
            (77, 2.0),
            (72, 2.0),
        ],
        false,
        0.8,
    );
    all.push(ph("A kalimba: a bar's partials", "Kalimba", e, 3.5));
    // 13. A sound taken apart, played up and down.
    let e = line(
        0.0,
        0.5,
        &[(48, 1.0), (55, 1.0), (60, 1.0), (67, 1.0), (72, 2.0)],
        false,
        0.8,
    );
    all.push(Phrase {
        name: "A sound taken apart, played over two octaves",
        sound: "",
        sets: vec![
            (p::layer(0, p::KIND), 3.0),
            (p::layer(0, p::SHAPE), 1.0),
            (p::PARTIALS, 128.0),
            (p::ATTACK, 0.01),
            (p::RELEASE, 0.3),
            (p::VOLUME, 0.0),
        ],
        events: e,
        seconds: 3.8,
        sound_apart: true,
    });
    // 14. Blur and freeze.
    let mut e = chord(0.0, &[48, 55, 62], 6.0, 0.8);
    e.push(Ev::Param(3.0, p::FREEZE, 1.0));
    all.push(ph("A sweep blurred, then frozen", "Blurred Sweep", e, 7.0));
    // 15. Wind.
    let e = chord(0.0, &[60], 4.0, 0.8);
    all.push(ph("Wind: noise in a band, no partials", "Wind", e, 6.0));
    all
}

/// Something to take apart: a sung vowel's harmonics, with a little
/// vibrato, dying away.
fn something_sung() -> Vec<f32> {
    let n = SR as usize;
    let f0 = 220.0;
    let peaks = [(700.0, 1.0), (1_200.0, 0.5), (2_600.0, 0.25)];
    (0..n)
        .map(|i| {
            let t = i as f32 / SR as f32;
            let vib = 1.0 + 0.004 * (std::f32::consts::TAU * 5.0 * t).sin();
            let mut x = 0.0;
            for k in 1..40 {
                let f = f0 * k as f32;
                let a: f32 = peaks
                    .iter()
                    .map(|(c, g)| g / (1.0 + ((f - c) / 120.0).powi(2)))
                    .sum::<f32>()
                    + 0.02;
                x += a / (k as f32).sqrt() * (std::f32::consts::TAU * f * vib * t + k as f32).sin();
            }
            0.1 * x * (1.0 - t).max(0.0)
        })
        .collect()
}

/// An event at a frame, or a parameter set there.
type Timed = (usize, NoteEvent, Option<(u32, f32)>);

fn render(phrase: &Phrase) -> (Vec<f32>, Vec<f32>) {
    let mut s = SpectralSynth::new();
    s.prepare(SR as f32, BLOCK);
    if let Some(preset) = PRESETS.iter().find(|p| p.name == phrase.sound) {
        for &(id, v) in &preset.sets {
            s.set_param(id, v);
        }
    }
    for &(id, v) in &phrase.sets {
        s.set_param(id, v);
    }
    if phrase.sound_apart {
        let sound = resynth::analyse(&something_sung(), SR as f32).expect("a pitch");
        let d = Drawing {
            sound: Some(sound),
            ..Drawing::default()
        };
        s.takes_state().unwrap().put_state(Some(&d.to_bytes()));
    }
    // Every event as a frame, in order.
    let at = |t: f32| (t * SR as f32) as usize;
    let mut timed: Vec<Timed> = Vec::new();
    for e in &phrase.events {
        match *e {
            Ev::Note(t, k, len, vel) => {
                let on = NoteEvent::On {
                    frame: 0,
                    pitch: k,
                    velocity: vel,
                    channel: 0,
                };
                timed.push((at(t), on, None));
                timed.push((at(t + len), NoteEvent::Off { frame: 0, pitch: k, channel: 0 }, None));
            }
            Ev::Param(t, id, v) => {
                let none = NoteEvent::Cc {
                    frame: 0,
                    controller: 3,
                    value: 0,
                    channel: 0,
                };
                timed.push((at(t), none, Some((id, v))));
            }
            Ev::Bend(t, value) => {
                timed.push((at(t), NoteEvent::PitchBend { frame: 0, value, channel: 0 }, None))
            }
            Ev::Wheel(t, value) => {
                let cc = NoteEvent::Cc {
                    frame: 0,
                    controller: 1,
                    value,
                    channel: 0,
                };
                timed.push((at(t), cc, None))
            }
        }
    }
    timed.sort_by_key(|(f, e, _)| (*f, matches!(e, NoteEvent::On { .. })));
    let total = at(phrase.seconds);
    let (mut l, mut r) = (Vec::with_capacity(total), Vec::with_capacity(total));
    let (mut bl, mut br) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
    let mut next = 0;
    let mut start = 0;
    while start < total {
        let mut events = Vec::new();
        while next < timed.len() && timed[next].0 < start + BLOCK {
            let (f, e, param) = &timed[next];
            if let Some((id, v)) = param {
                s.set_param(*id, *v);
            } else {
                events.push(e.on_frame((*f - start) as u32));
            }
            next += 1;
        }
        s.process(&mut bl, &mut br, &events);
        l.extend_from_slice(&bl);
        r.extend_from_slice(&br);
        start += BLOCK;
    }
    (l, r)
}

fn main() {
    let mut args = std::env::args().skip(1);
    let wav = args.next().unwrap_or_else(|| "spectral-tour.wav".into());
    let list = args.next().unwrap_or_else(|| "spectral-tour.txt".into());
    let (mut l, mut r) = (Vec::new(), Vec::new());
    let mut times = String::new();
    for (n, phrase) in phrases().iter().enumerate() {
        let at = l.len() as f32 / SR as f32;
        let sound = match phrase.sound {
            "" => "own settings".to_string(),
            s => format!("preset {s}"),
        };
        let _ = writeln!(
            times,
            "{:2}  {}:{:04.1}  {} ({sound})",
            n + 1,
            (at / 60.0) as u32,
            at % 60.0,
            phrase.name
        );
        let (pl, pr) = render(phrase);
        l.extend(pl);
        r.extend(pr);
        let gap = (GAP * SR as f32) as usize;
        l.extend(std::iter::repeat_n(0.0, gap));
        r.extend(std::iter::repeat_n(0.0, gap));
    }
    let peak = l.iter().chain(&r).fold(0.0f32, |m, x| m.max(x.abs()));
    println!(
        "peak {:.1} dB, {:.1} s",
        20.0 * peak.log10(),
        l.len() as f32 / SR as f32
    );
    // All of it down together, if anything would clip, so that what is
    // louder than what stays so.
    let most = 0.89;
    if peak > most {
        let g = most / peak;
        l.iter_mut().chain(r.iter_mut()).for_each(|x| *x *= g);
    }
    applause_audio_file::write_stereo(std::path::Path::new(&wav), &l, &r, SR).expect("the wav");
    std::fs::write(&list, times).expect("the list");
}
