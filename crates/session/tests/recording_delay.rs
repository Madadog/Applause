//! **Playing along with the song and being in time with it.** The sound that
//! comes in is an answer to what went out a moment before, so a recording is
//! put that moment earlier; here a wire from the output to the input plays
//! along perfectly, some way behind.

mod loop_rig;

use applause_session_shared as _;

use std::collections::VecDeque;

use applause_engine::Config;
use applause_model::clip::AudioClip;
use applause_model::ids::TrackId;
use applause_model::routing::RoutingCommand;
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::{Command, List, TransientCommand};
use applause_session::{Player, RawMidi, Session};
use applause_time::MusicalTime;

use loop_rig::{apart, hum};

const SONG: TrackId = TrackId(1);
const ALONG: TrackId = TrackId(2);
const KEYS: TrackId = TrackId(3);
const BLOCK: usize = 128;
const LATE: usize = 1_500;
/// Half a second, at the tempo a project begins with.
const BEAT: usize = 24_000;

struct Rig {
    s: Session,
    player: Player,
    input: rtrb::Producer<f32>,
    /// What has gone out and not come in again yet.
    wire: VecDeque<f32>,
}

fn cfg() -> Config {
    Config {
        max_in_channels: 1,
        ..Config::default()
    }
}

impl Rig {
    /// A song with two bars on its first track, and nothing armed.
    fn new() -> Self {
        let mut s = Session::new(cfg());
        let add = |id, kind| TrackCommand::Add {
            id,
            kind,
            name: String::new(),
        };
        s.edit_all([
            Command::from(add(SONG, TrackKind::Audio)),
            add(ALONG, TrackKind::Audio).into(),
            add(KEYS, TrackKind::Midi).into(),
            RoutingCommand::SetPanLaw {
                law: applause_engine::PanLaw::ZeroDb,
            }
            .into(),
        ]);
        s.set_inputs(vec![0]);
        let (player, input) = s.open_device_by_hand(cfg());
        let mut rig = Self {
            s,
            player,
            input,
            wire: VecDeque::new(),
        };
        rig.run(BEAT, |_| 0.0);
        rig.arm(SONG);
        rig.record(BEAT * 8, hum);
        rig.arm(ALONG);
        rig.wire = vec![0.0; LATE].into();
        rig
    }

    fn arm(&mut self, track: TrackId) {
        let set = |id| {
            let arm = id == track;
            Command::from(TrackCommand::SetArm { id, arm })
        };
        self.s.edit_all([SONG, ALONG, KEYS].map(set));
    }

    /// With `f` coming in, or what comes down the wire if there is one.
    fn run(&mut self, frames: usize, f: impl Fn(usize) -> f32) -> Vec<f32> {
        let mut heard = Vec::new();
        for from in (0..frames).step_by(BLOCK) {
            for j in 0..BLOCK {
                let s = self.wire.pop_front().unwrap_or_else(|| f(from + j));
                let _ = self.input.push(s);
            }
            let mut out = vec![0.0; BLOCK * 2];
            self.player.play(&mut out, 2, 48_000.0);
            let left = out.iter().step_by(2);
            if !self.wire.is_empty() {
                self.wire.extend(left.clone());
            }
            heard.extend(left);
            self.s.poll();
        }
        heard
    }

    /// Record from the top, and wait for what was recorded as the app does: for
    /// as long as it is said to be on its way.
    fn record(&mut self, frames: usize, f: impl Fn(usize) -> f32) {
        self.s.transport(TransientCommand::Locate {
            at: MusicalTime::ZERO,
        });
        self.s
            .transport(TransientCommand::SetRecording { recording: true });
        self.s.transport(TransientCommand::Play);
        self.run(frames, f);
        self.stop();
    }

    fn stop(&mut self) {
        self.s.transport(TransientCommand::Stop);
        self.s
            .transport(TransientCommand::SetRecording { recording: false });
        for _ in 0..2_000 {
            self.run(BLOCK, |_| 0.0);
            if !self.s.take_due() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        panic!("the take never came");
    }

    fn hush(&mut self, which: impl Fn(TrackId) -> bool) {
        let set = |id| {
            let mute = which(id);
            Command::from(TrackCommand::SetMute { id, mute })
        };
        self.s.edit_all([SONG, ALONG, KEYS].map(set));
    }

    /// One track by itself, from the top.
    fn alone(&mut self, track: TrackId, frames: usize) -> Vec<f32> {
        self.hush(|id| id != track);
        let wire = std::mem::take(&mut self.wire);
        self.run(BEAT * 2, |_| 0.0);
        self.s.transport(TransientCommand::Locate {
            at: MusicalTime::ZERO,
        });
        self.s.transport(TransientCommand::Play);
        let out = self.run(frames, |_| 0.0);
        self.s.transport(TransientCommand::Stop);
        self.run(BEAT, |_| 0.0);
        self.wire = wire;
        self.hush(|_| false);
        self.run(BEAT, |_| 0.0);
        out
    }

    fn along(&self) -> &List<AudioClip> {
        &self.s.document().track(ALONG).unwrap().audio_clips
    }

    /// The part that was played along is the song over again.
    fn check(&mut self) {
        let (song, along) = (self.alone(SONG, BEAT * 6), self.alone(ALONG, BEAT * 6));
        assert!(song.iter().any(|s| s.abs() > 0.3), "it is a song");
        // The engine fades in where it starts.
        let from = 512;
        assert_eq!(apart(&song[from..], &along[from..], 0.002), None);
    }

    /// Press middle C for a quarter of a beat, and say where it was put.
    fn press(&mut self) -> f64 {
        self.s
            .transport(TransientCommand::SetRecording { recording: true });
        self.s.transport(TransientCommand::Play);
        self.run(BEAT, |_| 0.0);
        let key = |on| RawMidi {
            frame: 0,
            data: [if on { 0x90 } else { 0x80 }, 60, 100],
            len: 3,
        };
        self.s.write_midi(key(true));
        self.run(BEAT / 4, |_| 0.0);
        self.s.write_midi(key(false));
        self.run(BEAT, |_| 0.0);
        self.stop();
        let keys = self.s.document().track(KEYS).unwrap();
        let clip = keys.clips.last().expect("a clip");
        let at = clip.start + clip.notes[0].start;
        at.beats() * BEAT as f64
    }
}

#[test]
fn a_part_played_along_with_the_song_is_put_where_it_was_heard() {
    let mut rig = Rig::new();
    rig.s.set_recording_delay(Some(LATE as u32));
    rig.run(BLOCK, |_| 0.0);
    rig.record(BEAT * 8, |_| 0.0);
    let clips: Vec<_> = rig.along().iter().map(|c| (c.start, c.len)).collect();
    assert_eq!(clips.len(), 1);
    assert_eq!(clips[0].0, MusicalTime::ZERO);
    let long = clips[0].1.beats();
    assert!((long - 8.0).abs() < 0.01, "and is all there: {long}");
    rig.check();
}

/// Stopped, another track armed and off again, quicker than the last take is
/// put together: what is recorded then is all there too.
#[test]
fn recording_again_before_the_last_take_is_in_misses_nothing() {
    let mut rig = Rig::new();
    let record = |recording| TransientCommand::SetRecording { recording };
    let top = TransientCommand::Locate {
        at: MusicalTime::ZERO,
    };
    rig.arm(SONG);
    rig.s.set_recording_delay(Some(LATE as u32));
    rig.run(BEAT, |_| 0.0);
    rig.s.transport(top);
    rig.s.transport(record(true));
    rig.s.transport(TransientCommand::Play);
    rig.run(BEAT, hum);
    rig.s.transport(TransientCommand::Stop);
    rig.s.transport(record(false));
    rig.run(BLOCK, |_| 0.0);
    assert!(rig.s.take_due(), "it is still coming in");
    rig.arm(ALONG);
    rig.record(BEAT * 2, hum);
    let clips: Vec<_> = rig.along().iter().map(|c| (c.start, c.len)).collect();
    assert_eq!(clips.len(), 1);
    assert_eq!(clips[0].0, MusicalTime::ZERO, "from the beginning");
    assert!((clips[0].1.beats() - 2.0).abs() < 0.01);
}

/// A longer delay looks further back, where the end of the last take is.
#[test]
fn another_delay_does_not_record_the_end_of_the_last_take_again() {
    let mut rig = Rig::new();
    rig.arm(SONG);
    rig.record(BEAT * 2, hum);
    let song = |rig: &Rig| {
        let t = rig.s.document().track(SONG).unwrap();
        t.audio_clips.len() + t.takes.len()
    };
    let had = song(&rig);
    rig.s.set_recording_delay(Some(LATE as u32));
    rig.run(BEAT, |_| 0.0);
    rig.stop();
    assert_eq!(song(&rig), had);
}

#[test]
fn and_before_any_of_this_it_was_late() {
    // What the test above would say if nothing were done.
    let mut rig = Rig::new();
    rig.record(BEAT * 8, |_| 0.0);
    let (song, along) = (rig.alone(SONG, BEAT * 4), rig.alone(ALONG, BEAT * 4));
    assert!(apart(&song[512..], &along[512..], 0.1).is_some());
    let moved = &along[LATE..];
    assert_eq!(apart(&song[2_000..], &moved[2_000..], 0.002), None);
}

#[test]
fn another_device_is_told_the_same() {
    let mut rig = Rig::new();
    rig.s.set_recording_delay(Some(LATE as u32));
    rig.run(BLOCK, |_| 0.0);
    // A new engine, which has never been told.
    let wider = Config {
        max_in_channels: 2,
        ..cfg()
    };
    drop(rig.s.open_device_by_hand(wider));
    (rig.player, rig.input) = rig.s.open_device_by_hand(cfg());
    rig.run(BEAT, |_| 0.0);
    rig.record(BEAT * 8, |_| 0.0);
    rig.check();
}

#[test]
fn notes_stay_where_they_were_heard_unless_asked() {
    let mut rig = Rig::new();
    rig.s.set_recording_delay(Some(LATE as u32));
    rig.arm(KEYS);
    rig.run(BEAT, |_| 0.0);
    let heard = rig.press();
    assert!((heard - BEAT as f64).abs() <= BLOCK as f64, "{heard}");

    let mut rig = Rig::new();
    rig.s.set_recording_delay(Some(LATE as u32));
    rig.s.set_notes_as_pressed(true);
    rig.arm(KEYS);
    rig.run(BEAT, |_| 0.0);
    let pressed = rig.press();
    // Two thirds of the way there and back are the way there.
    let earlier = heard - pressed;
    assert!((earlier - 1_000.0).abs() < 30.0, "{earlier}");
}

#[test]
fn how_late_it_is_can_be_measured() {
    let mut rig = Rig::new();
    assert!(!rig.s.measuring_delay());
    rig.s.measure_delay().expect("there is an input");
    // The song goes on, unheard.
    rig.s.transport(TransientCommand::Play);
    let mut found = None;
    for _ in 0..400 {
        rig.run(BLOCK, |_| 0.0);
        found = found.or(rig.s.delay_measured());
    }
    assert_eq!(found, Some(Ok(LATE as u32)));
    assert!(!rig.s.measuring_delay());

    // With nothing plugged in.
    rig.wire.clear();
    rig.s.measure_delay().unwrap();
    for _ in 0..400 {
        rig.run(BLOCK, |_| 0.0);
        if let Some(found) = rig.s.delay_measured() {
            let why = found.unwrap_err();
            assert!(why.contains("nothing came back"), "{why}");
            return;
        }
    }
    panic!("it has to end");
}

#[test]
fn there_is_nothing_to_measure_without_a_device_or_an_input() {
    let mut s = Session::new(cfg());
    assert!(s.measure_delay().is_err());
    assert_eq!(s.recording_delay(), 0);
    let deaf = Config {
        max_in_channels: 0,
        ..cfg()
    };
    let _device = s.open_device_by_hand(deaf);
    assert!(s.measure_delay().is_err());
}

#[test]
fn recording_switched_off_while_it_plays_keeps_what_was_played_until_then() {
    let mut rig = Rig::new();
    rig.s.set_recording_delay(Some(LATE as u32));
    rig.run(BEAT, |_| 0.0);
    let record = |recording| TransientCommand::SetRecording { recording };
    rig.s.transport(TransientCommand::Locate {
        at: MusicalTime::ZERO,
    });
    rig.s.transport(TransientCommand::Play);
    rig.run(BEAT, |_| 0.0);
    rig.s.transport(record(true));
    rig.run(BEAT * 2, |_| 0.0);
    rig.s.transport(record(false));
    rig.run(BEAT, |_| 0.0);
    rig.stop();
    let clip = &rig.along()[0];
    let at = [clip.start, clip.start + clip.len].map(|t| t.beats());
    // In whole blocks, of which a beat is not.
    let beat = (BEAT.div_ceil(BLOCK) * BLOCK) as f64 / BEAT as f64;
    assert!((at[0] - beat).abs() < 0.002, "from where it was pressed");
    assert!((at[1] - at[0] - 2.0).abs() < 0.002, "to where it was again");
    assert_eq!(rig.along().len(), 1);
    assert!(rig.s.record_plan().takes.is_empty(), "and that was all");
}

#[test]
fn a_track_armed_after_record_was_pressed_is_recorded() {
    let mut rig = Rig::new();
    rig.arm(KEYS);
    rig.s
        .transport(TransientCommand::SetRecording { recording: true });
    rig.arm(ALONG);
    rig.run(BEAT, |_| 0.0);
    rig.s.transport(TransientCommand::Play);
    rig.run(BEAT, |_| 0.0);
    rig.stop();
    assert_eq!(rig.along().len(), 1);
}
