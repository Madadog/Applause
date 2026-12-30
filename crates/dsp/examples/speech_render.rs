//! Write what the speech synthesiser says to files, so that it can be listened
//! to and given to a recogniser.
//!
//! ```text
//! cargo run --release -p applause-dsp --example speech_render -- list.txt
//! ```
//!
//! Each line of the list is a file name, the parameters that are not as usual
//! (`1=4,256=8000`, or the name of a preset before them), and what to say, with tabs between. If that begins with
//! `sing:` it is a song: a tempo, then notes as `pitch*beats:mark`, several
//! pitches with `+` between, `0` for a rest.

use std::io::Write;

use applause_dsp::speech::presets::Sound;
use applause_dsp::speech::script::{Phrase, Script};
use applause_dsp::speech::SpeechSynth;
use applause_plugin::{Foretold, NoteEvent, Plugin, SongPosition};

const SR: u32 = 44_100;

fn main() {
    let list = std::env::args().nth(1).expect("a list of what to say");
    for line in std::fs::read_to_string(list).expect("the list").lines() {
        let mut parts = line.splitn(3, '\t');
        let (Some(file), Some(params), Some(text)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let mut sets = Vec::new();
        for p in params.split(',') {
            match p.split_once('=') {
                Some((id, v)) => {
                    sets.push((id.parse().expect("an id"), v.parse().expect("a number")))
                }
                None => sets.extend(Sound::named(p).map(Sound::params).unwrap_or_default()),
            }
        }
        let params = sets;
        let y = match text.strip_prefix("sing:") {
            Some(song) => sing(&params, song),
            None => say(&params, text),
        };
        write(file, &y);
    }
}

fn say(params: &[(u32, f32)], text: &str) -> Vec<[f32; 2]> {
    let mut script = Script::default();
    script.phrases = vec![Phrase {
        key: 60,
        text: text.into(),
    }];
    let mut s = SpeechSynth::new();
    s.prepare(SR as f32, 512);
    s.load(params, &script);
    let mut out = Vec::new();
    let on = [NoteEvent::On {
        frame: 0,
        pitch: 60,
        velocity: 0.8,
        channel: 0,
    }];
    let mut quiet = 0;
    while quiet < 80 && out.len() < SR as usize * 60 {
        let (mut l, mut r) = ([0.0; 512], [0.0; 512]);
        s.process(&mut l, &mut r, if out.is_empty() { &on } else { &[] });
        quiet = if l.iter().all(|l| l.abs() < 1e-5) {
            quiet + 1
        } else {
            0
        };
        out.extend(l.iter().zip(&r).map(|(l, r)| [*l, *r]));
    }
    out
}

fn sing(params: &[(u32, f32)], song: &str) -> Vec<[f32; 2]> {
    let mut words = song.split_whitespace();
    let tempo: f64 = words.next().and_then(|t| t.parse().ok()).expect("a tempo");
    let beat = 60.0 / tempo * f64::from(SR);
    let mut at = beat;
    let mut told = Vec::new();
    for w in words {
        let (note, mark) = w.split_once(':').unwrap_or((w, ""));
        let (pitches, beats) = note.split_once('*').unwrap_or((note, "1"));
        let long = beats.parse::<f64>().expect("beats") * beat;
        for p in pitches.split('+') {
            let pitch: u8 = p.parse().expect("a pitch");
            if pitch > 0 {
                told.push(Foretold {
                    at: at as u64,
                    pitch,
                    samples: (long * 0.97) as u32,
                    mark: mark.replace('_', " "),
                    slurred: false,
                });
            }
        }
        at += long;
    }
    let mut events = Vec::new();
    for n in &told {
        events.push((n.at, true, n.pitch));
        events.push((n.at + u64::from(n.samples), false, n.pitch));
    }
    events.sort();
    let mut s = SpeechSynth::new();
    s.prepare(SR as f32, 512);
    s.load(params, &Script::default());
    s.takes_state().expect("a desk").foretell(&told);
    let mut out = Vec::new();
    while (out.len() as f64) < at + f64::from(SR) {
        let now = out.len() as u64;
        s.set_song(&[SongPosition {
            frame: 0,
            playing: true,
            recording: false,
            sample: now as i64,
            beat: now as f64 / beat,
            tempo,
            meter: (4, 4),
            bar: 0,
            bar_start: 0.0,
            looping: None,
        }]);
        let here: Vec<NoteEvent> = events
            .iter()
            .filter(|e| (now..now + 512).contains(&e.0))
            .map(|&(at, on, pitch)| {
                let frame = (at - now) as u32;
                match on {
                    true => NoteEvent::On {
                        frame,
                        pitch,
                        velocity: 0.8,
                        channel: 0,
                    },
                    false => NoteEvent::Off { frame, pitch, channel: 0 },
                }
            })
            .collect();
        let (mut l, mut r) = ([0.0; 512], [0.0; 512]);
        s.process(&mut l, &mut r, &here);
        out.extend(l.iter().zip(&r).map(|(l, r)| [*l, *r]));
    }
    out
}

fn write(file: &str, y: &[[f32; 2]]) {
    let most = y.iter().flatten().fold(0.0f32, |m, y| m.max(y.abs()));
    let many = y.len() as u32 * 4;
    let mut out = Vec::with_capacity(many as usize + 44);
    out.extend(b"RIFF");
    out.extend((many + 36).to_le_bytes());
    out.extend(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
    out.extend(SR.to_le_bytes());
    out.extend((SR * 4).to_le_bytes());
    out.extend(b"\x04\0\x10\0data");
    out.extend(many.to_le_bytes());
    for y in y.iter().flatten() {
        out.extend(((y.clamp(-1.0, 1.0) * 32_767.0) as i16).to_le_bytes());
    }
    std::fs::File::create(file)
        .and_then(|mut f| f.write_all(&out))
        .expect("somewhere to write");
    println!(
        "{file}: {:.2} s, at most {most:.3}",
        y.len() as f32 / SR as f32
    );
}
