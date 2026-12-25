//! A session on a soundcard that is turned by hand, with a track to sing on and
//! one to play on, for the tests of what the looper does to the timeline.
#![allow(dead_code)]

use applause_engine::Config;
use applause_model::ids::{ProcessorId, TrackId};
use applause_model::looper::{Loop, LooperPrefs};
use applause_model::plugin::{PluginCommand, PluginRef, PluginSlot};
use applause_model::routing::RoutingCommand;
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::{Command, PrefsCommand, TransientCommand};
use applause_plugin::BuiltinId;
use applause_session::{LoopAsk, Player, Session};
use applause_time::MusicalTime;

pub const VOX: TrackId = TrackId(1);
pub const KEYS: TrackId = TrackId(2);
pub const BLOCK: usize = 256;
pub const BAR: usize = 96_000;

pub fn beats(n: f64) -> MusicalTime {
    MusicalTime::from_beats(n)
}

pub struct Rig {
    pub s: Session,
    player: Player,
    input: rtrb::Producer<f32>,
    pub at: usize,
}

impl Rig {
    pub fn new() -> Self {
        let cfg = Config {
            max_in_channels: 2,
            ..Config::default()
        };
        let mut s = Session::new(cfg);
        s.edit_all([
            Command::from(TrackCommand::Add {
                id: VOX,
                kind: TrackKind::Audio,
                name: "vox".into(),
            }),
            TrackCommand::Add {
                id: KEYS,
                kind: TrackKind::Midi,
                name: "keys".into(),
            }
            .into(),
            PluginCommand::Insert {
                track: KEYS,
                slot: PluginSlot::Instrument,
                id: ProcessorId(1),
                plugin: PluginRef::Builtin(BuiltinId::PolySynth),
            }
            .into(),
            RoutingCommand::SetPanLaw {
                law: applause_engine::PanLaw::ZeroDb,
            }
            .into(),
        ]);
        s.set_inputs(vec![0]);
        let looper = LooperPrefs {
            bars: 1,
            ..LooperPrefs::default()
        };
        s.prefer(PrefsCommand::SetLooper { looper });
        let (player, input) = s.open_device_by_hand(cfg);
        let mut rig = Self {
            s,
            player,
            input,
            at: 0,
        };
        rig.quiet(BAR);
        rig.at = 0;
        rig
    }

    pub fn run(&mut self, frames: usize, f: impl Fn(usize) -> f32) -> Vec<f32> {
        let mut heard = Vec::new();
        let mut left = frames;
        while left > 0 {
            let n = left.min(BLOCK);
            for j in 0..n {
                let s = f(self.at + j);
                let _ = self.input.push(s).and(self.input.push(s));
            }
            let mut out = vec![0.0; n * 2];
            self.player.play(&mut out, 2, 48_000.0);
            heard.extend(out.iter().step_by(2));
            self.at += n;
            left -= n;
            self.s.poll();
        }
        heard
    }

    pub fn quiet(&mut self, frames: usize) -> Vec<f32> {
        self.run(frames, |_| 0.0)
    }

    pub fn ask(&mut self, ask: LoopAsk) {
        self.s.looper(ask).expect("it can");
    }

    pub fn press(&mut self, track: TrackId, slot: usize) {
        self.ask(LoopAsk::Press { track, slot });
    }

    pub fn launch(&mut self, track: TrackId, slot: usize) {
        self.ask(LoopAsk::Launch { track, slot });
    }

    pub fn looped(&self, track: TrackId, slot: usize) -> Loop {
        let t = self.s.document().track(track).unwrap();
        t.loop_in(slot).expect("a loop").clone()
    }

    /// (A second stop stops the loops too.)
    pub fn rewind(&mut self) {
        if self.s.transient().playing {
            self.s.transport(TransientCommand::Stop);
        }
        self.s.transport(TransientCommand::Locate {
            at: MusicalTime::ZERO,
        });
    }

    pub fn play(&mut self) {
        self.s.transport(TransientCommand::Play);
    }

    /// The song from its top, with no loop going.
    pub fn played_back(&mut self, frames: usize) -> Vec<f32> {
        self.ask(LoopAsk::Stop(None));
        self.rewind();
        self.quiet(BAR * 2);
        assert!(!self.s.loops_running());
        self.play();
        let out = self.quiet(frames);
        self.rewind();
        out
    }

    pub fn clips(&self, track: TrackId) -> Vec<(f64, f64)> {
        let t = self.s.document().track(track).unwrap();
        let midi = t.clips.iter().map(|c| (c.start, c.len));
        let audio = t.audio_clips.iter().map(|c| (c.start, c.len));
        let all = midi.chain(audio);
        all.map(|(s, l)| (s.beats(), l.beats())).collect()
    }
}

/// A note on every beat, dying away: something a bar of which is whole.
pub fn hum(i: usize) -> f32 {
    let t = (i % 24_000) as f32 / 48_000.0;
    (t * 110.0 * std::f32::consts::TAU).sin() * 0.4 * (1.0 - t * 2.0).powi(2)
}

/// Where two recordings first differ by more than `by`.
pub fn apart(a: &[f32], b: &[f32], by: f32) -> Option<(usize, f32, f32)> {
    let mut all = a.iter().zip(b).enumerate();
    all.find(|(_, (a, b))| (*a - *b).abs() > by)
        .map(|(i, (a, b))| (i, *a, *b))
}

pub fn hits(out: &[f32]) -> Vec<usize> {
    (0..out.len()).filter(|&i| out[i].abs() > 0.1).collect()
}

/// A mono WAV of 16 bits at 48,000.
pub fn wav(path: &std::path::Path, audio: Vec<f32>) {
    let data: Vec<u8> = audio
        .iter()
        .flat_map(|s| ((s * 32_767.0) as i16).to_le_bytes())
        .collect();
    let long = data.len() as u32;
    let mut out = Vec::new();
    out.extend(b"RIFF");
    out.extend((36 + long).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend([1, 0, 1, 0]);
    out.extend(48_000u32.to_le_bytes());
    out.extend(96_000u32.to_le_bytes());
    out.extend([2, 0, 16, 0]);
    out.extend(b"data");
    out.extend(long.to_le_bytes());
    out.extend(data);
    std::fs::write(path, out).unwrap();
}
