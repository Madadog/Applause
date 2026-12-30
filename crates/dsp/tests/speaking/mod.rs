//! What the tests of the speech synth share: a song to sing, and ears.
#![allow(dead_code)]

use std::f64::consts::TAU;

use applause_dsp::speech::script::{Phrase, Script};
use applause_dsp::speech::SpeechSynth;
use applause_plugin::{mark_events, Foretold, NoteEvent, Plugin, SongLoop, SongPosition};

/// One note: when it begins and how long it is, in seconds, its pitch, and what
/// is written on it.
pub struct Sung(pub f64, pub f64, pub u8, pub &'static str);

/// How a song is played.
pub struct Stage {
    pub rate: f64,
    /// Samples in a block, one after another.
    pub blocks: Vec<usize>,
    /// Whether the synth is told of the song beforehand, as a session does.
    pub told: bool,
    /// Seconds.
    pub long: f64,
    pub from: f64,
    pub looping: Option<(f64, f64)>,
}

impl Default for Stage {
    fn default() -> Self {
        Self {
            rate: 48_000.0,
            blocks: vec![256],
            told: true,
            long: 3.0,
            from: 0.0,
            looping: None,
        }
    }
}

impl Stage {
    pub fn play(&self, params: &[(u32, f32)], notes: &[Sung]) -> Vec<f32> {
        let mut s = SpeechSynth::new();
        s.prepare(self.rate as f32, 512);
        s.load(params, &Script::default());
        self.play_on(&mut s, notes)
    }

    /// Left and right together.
    pub fn play_on(&self, s: &mut SpeechSynth, notes: &[Sung]) -> Vec<f32> {
        let at = |t: f64| (t * self.rate).round() as i64;
        if self.told {
            let told: Vec<Foretold> = (notes.iter())
                .map(|n| Foretold {
                    at: at(n.0) as u64,
                    pitch: n.2,
                    samples: at(n.1) as u32,
                    mark: n.3.into(),
                    slurred: false,
                })
                .collect();
            s.takes_state().expect("a desk").foretell(&told);
        }
        let looping = self.looping.map(|(a, b)| (at(a), at(b)));
        let mut here = at(self.from);
        let mut out = Vec::new();
        let mut blocks = self.blocks.iter().cycle();
        while out.len() < at(self.long) as usize {
            let n = *blocks.next().expect("a block");
            let mut song = vec![self.place(0, here, looping)];
            let mut events = Vec::new();
            for i in 0..n {
                if looping.is_some_and(|l| here == l.1) {
                    here = looping.expect("one").0;
                    song.push(self.place(i, here, looping));
                }
                let frame = i as u32;
                for n in notes.iter().filter(|n| at(n.0) + at(n.1) == here) {
                    events.push(NoteEvent::Off { frame, pitch: n.2, channel: 0 });
                }
                for n in notes.iter().filter(|n| at(n.0) == here) {
                    events.extend(mark_events(n.2, n.3).map(|e| e.on_frame(frame)));
                    events.push(NoteEvent::Length {
                        frame,
                        pitch: n.2,
                        samples: at(n.1) as u32,
                    });
                    events.push(NoteEvent::On {
                        frame,
                        pitch: n.2,
                        velocity: 0.8,
                        channel: 0,
                    });
                }
                here += 1;
            }
            s.set_song(&song);
            let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
            s.process(&mut l, &mut r, &events);
            out.extend(l.iter().zip(&r).map(|(l, r)| 0.5 * (l + r)));
        }
        out
    }

    fn place(&self, frame: usize, sample: i64, looping: Option<(i64, i64)>) -> SongPosition {
        SongPosition {
            frame: frame as u32,
            playing: true,
            recording: false,
            sample,
            beat: sample as f64 / self.rate * 2.0,
            tempo: 120.0,
            meter: (4, 4),
            bar: 0,
            bar_start: 0.0,
            looping: looping.map(|(start, end)| SongLoop {
                start: start as u64,
                end: end as u64,
                start_beat: start as f64 / self.rate * 2.0,
                end_beat: end as f64 / self.rate * 2.0,
            }),
        }
    }
}

/// `text` said once, at `rate`.
pub fn said(rate: f64, params: &[(u32, f32)], text: &str) -> Vec<f32> {
    let mut s = SpeechSynth::new();
    s.prepare(rate as f32, 512);
    let mut script = Script::default();
    script.phrases = vec![Phrase {
        key: 60,
        text: text.into(),
    }];
    s.load(params, &script);
    let mut out = Vec::new();
    let mut events = vec![NoteEvent::On {
        frame: 0,
        pitch: 60,
        velocity: 0.8,
        channel: 0,
    }];
    let mut quiet = 0;
    while quiet < (0.8 * rate) as usize / 512 && out.len() < 60 * rate as usize {
        let (mut l, mut r) = ([0.0; 512], [0.0; 512]);
        s.process(&mut l, &mut r, &events);
        events.clear();
        quiet = match l.iter().all(|l| *l == 0.0) {
            true => quiet + 1,
            false => 0,
        };
        out.extend_from_slice(&l);
    }
    out
}

pub fn loud(y: &[f32]) -> f32 {
    (y.iter().map(|y| y * y).sum::<f32>() / y.len().max(1) as f32).sqrt()
}

pub fn most(y: &[f32]) -> f32 {
    y.iter().fold(0.0, |m, y| m.max(y.abs()))
}

/// How much of a sine of `hz` there is in it.
pub fn part(y: &[f32], hz: f64, rate: f64) -> f64 {
    let (mut a, mut b, mut w) = (0.0, 0.0, 0.0);
    for (n, v) in y.iter().enumerate() {
        let win = 0.5 - 0.5 * (TAU * n as f64 / y.len() as f64).cos();
        let (s, c) = (TAU * hz * n as f64 / rate).sin_cos();
        a += f64::from(*v) * s * win;
        b += f64::from(*v) * c * win;
        w += win;
    }
    2.0 * a.hypot(b) / w
}

/// Only what is under about `hz`.
pub fn bass(y: &[f32], hz: f64, rate: f64) -> Vec<f32> {
    let g = 1.0 - (-TAU * hz / rate).exp() as f32;
    let mut s = [0.0f32; 4];
    let mut of = |x: f32| {
        let mut x = x;
        for s in &mut s {
            *s += (x - *s) * g;
            x = *s;
        }
        x
    };
    y.iter().map(|y| of(*y)).collect()
}

/// The pitch of it in hertz, if it is somewhere near `hz`: from how well it fits
/// itself eight cycles later.
pub fn pitch(y: &[f32], hz: f64, rate: f64) -> f64 {
    let many = 8.0;
    let fits = |lag: usize| -> f64 {
        let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
        for (a, b) in y.iter().zip(&y[lag..]) {
            let (a, b) = (f64::from(*a), f64::from(*b));
            ab += a * b;
            aa += a * a;
            bb += b * b;
        }
        ab / (aa * bb).sqrt().max(1e-12)
    };
    let (from, to) = (many / hz / 1.04 * rate, many / hz * 1.04 * rate);
    let all: Vec<f64> = (from as usize..=to as usize).map(fits).collect();
    let k = (1..all.len() - 1)
        .max_by(|a, b| all[*a].total_cmp(&all[*b]))
        .expect("long enough");
    let (a, b, c) = (all[k - 1], all[k], all[k + 1]);
    let off = 0.5 * (a - c) / (a - 2.0 * b + c);
    many * rate / (from.floor() + k as f64 + off)
}

pub fn cents(a: f64, b: f64) -> f64 {
    1200.0 * (a / b).log2()
}

/// When it is first louder than `share` of the loudest it gets, in seconds.
pub fn begins(y: &[f32], share: f32, rate: f64) -> f64 {
    let top = most(y) * share;
    y.iter().position(|y| y.abs() > top).unwrap_or(y.len()) as f64 / rate
}

/// When a voice at `hz` is there, in seconds: when its own tone is half as loud
/// as it gets, whatever hiss and puffs there were before.
pub fn voice_begins(y: &[f32], hz: f64, rate: f64) -> f64 {
    let (wide, step) = ((2.0 / hz * rate) as usize, (0.0005 * rate) as usize);
    let tone: Vec<f64> = (y.windows(wide).step_by(step))
        .map(|y| part(y, hz, rate))
        .collect();
    let top = tone.iter().copied().fold(0.0, f64::max);
    let k = tone.iter().position(|t| *t > 0.5 * top);
    (k.unwrap_or(tone.len()) * step + wide / 2) as f64 / rate
}
