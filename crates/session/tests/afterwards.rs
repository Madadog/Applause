//! **Keeping what was played before Record was pressed.** A wire from the
//! output to the input plays along with the song perfectly, some way behind,
//! and nothing is recording; asked afterwards, what it played is on the
//! timeline where a take of it would have been, to the sample.

mod loop_rig;

use applause_session_shared as _;

use std::collections::VecDeque;

use applause_engine::Config;
use applause_model::clip::ClipCommand;
use applause_model::ids::{ClipId, ProcessorId, TrackId};
use applause_model::plugin::{PluginCommand, PluginRef, PluginSlot};
use applause_model::routing::RoutingCommand;
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::{Command, Passes, PrefsCommand, TransientCommand};
use applause_plugin::BuiltinId;
use applause_session::{Player, RawMidi, Session};
use applause_time::MusicalTime;

use loop_rig::{apart, hum};

const SONG: TrackId = TrackId(1);
const ALONG: TrackId = TrackId(2);
const KEYS: TrackId = TrackId(3);
const LATE: usize = 1_500;
const BEAT: usize = 24_000;

struct Rig {
    s: Session,
    player: Player,
    input: rtrb::Producer<f32>,
    wire: VecDeque<f32>,
    block: usize,
}

fn cfg() -> Config {
    Config {
        max_in_channels: 1,
        ..Config::default()
    }
}

impl Rig {
    /// A song with eight beats on its first track, a memory, and the second
    /// track armed with the wire for an input.
    fn new(block: usize) -> Self {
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
        s.set_memory_seconds(30.0);
        let (player, input) = s.open_device_by_hand(cfg());
        let mut rig = Self {
            s,
            player,
            input,
            wire: VecDeque::new(),
            block,
        };
        rig.run(BEAT, |_| 0.0);
        rig.arm(SONG);
        rig.top();
        rig.s
            .transport(TransientCommand::SetRecording { recording: true });
        rig.s.transport(TransientCommand::Play);
        rig.run(BEAT * 8, hum);
        rig.stop();
        rig.s
            .transport(TransientCommand::SetRecording { recording: false });
        rig.settle();
        rig.arm(ALONG);
        rig
    }

    fn top(&mut self) {
        self.s.transport(TransientCommand::Locate {
            at: MusicalTime::ZERO,
        });
    }

    fn arm(&mut self, track: TrackId) {
        let set = |id| {
            let arm = id == track;
            Command::from(TrackCommand::SetArm { id, arm })
        };
        self.s.edit_all([SONG, ALONG, KEYS].map(set));
    }

    fn run(&mut self, frames: usize, f: impl Fn(usize) -> f32) -> Vec<f32> {
        let mut heard = Vec::new();
        let mut from = 0;
        while from < frames {
            let n = self.block.min(frames - from);
            for j in 0..n {
                let s = self.wire.pop_front().unwrap_or_else(|| f(from + j));
                let _ = self.input.push(s);
            }
            let mut out = vec![0.0; n * 2];
            self.player.play(&mut out, 2, 48_000.0);
            let left = out.iter().step_by(2);
            if !self.wire.is_empty() {
                self.wire.extend(left.clone());
            }
            heard.extend(left);
            self.s.poll();
            from += n;
        }
        heard
    }

    fn stop(&mut self) {
        self.s.transport(TransientCommand::Stop);
    }

    fn settle(&mut self) {
        for _ in 0..2_000 {
            self.run(256, |_| 0.0);
            if !self.s.take_due() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        panic!("the take never came");
    }

    /// Play the song from the top with the wire in, recording nothing.
    fn play_along(&mut self, frames: usize) {
        self.wire = vec![0.0; LATE].into();
        self.top();
        self.s.transport(TransientCommand::Play);
        self.run(frames, |_| 0.0);
        self.stop();
        // What was played last is still on its way down the wire.
        self.run(LATE * 2, |_| 0.0);
        self.wire.clear();
    }

    fn alone(&mut self, track: TrackId, frames: usize) -> Vec<f32> {
        let set = |id| {
            let mute = id != track;
            Command::from(TrackCommand::SetMute { id, mute })
        };
        self.s.edit_all([SONG, ALONG, KEYS].map(set));
        self.arm(KEYS);
        self.run(BEAT * 2, |_| 0.0);
        self.top();
        self.s.transport(TransientCommand::Play);
        let out = self.run(frames, |_| 0.0);
        self.stop();
        self.run(BEAT, |_| 0.0);
        out
    }

    fn clips(&self, track: TrackId) -> Vec<(f64, f64)> {
        let t = self.s.document().track(track).unwrap();
        let all = t.audio_clips.iter().map(|c| (c.start, c.len));
        all.map(|(s, l)| (s.beats(), l.beats())).collect()
    }
}

#[test]
fn what_was_played_along_unrecorded_lands_where_a_take_would_have() {
    for block in [128usize, 64, 333, 1024] {
        let mut rig = Rig::new(block);
        rig.s.set_recording_delay(Some(LATE as u32));
        rig.run(256, |_| 0.0);
        rig.play_along(BEAT * 6);
        assert!(rig.clips(ALONG).is_empty(), "nothing was recording");

        let (made, _) = rig.s.capture_played(None).expect("it was played");
        assert!(made.along);
        assert_eq!(made.tracks, [ALONG]);
        assert_eq!(made.at, MusicalTime::ZERO);
        let clips = rig.clips(ALONG);
        assert_eq!(clips.len(), 1, "block {block}");
        assert_eq!(clips[0].0, 0.0);
        assert!((clips[0].1 - 6.0).abs() < 0.05, "{}", clips[0].1);

        let (song, along) = (rig.alone(SONG, BEAT * 5), rig.alone(ALONG, BEAT * 5));
        assert!(song.iter().any(|s| s.abs() > 0.3), "it is a song");
        // The engine fades in where it starts.
        assert_eq!(apart(&song[512..], &along[512..], 0.002), None, "block {block}");
    }
}

#[test]
fn it_is_not_put_there_twice() {
    let mut rig = Rig::new(128);
    rig.play_along(BEAT * 2);
    rig.s.capture_played(None).expect("it was played");
    let again = rig.s.capture_played(None);
    assert!(again.is_err(), "{again:?}");
    assert_eq!(rig.clips(ALONG).len(), 1);
    // And one undo takes it away again.
    rig.s.undo();
    assert!(rig.clips(ALONG).is_empty());
}

#[test]
fn what_was_recorded_is_not_captured_as_well() {
    let mut rig = Rig::new(128);
    rig.top();
    rig.s
        .transport(TransientCommand::SetRecording { recording: true });
    rig.s.transport(TransientCommand::Play);
    rig.run(BEAT * 2, hum);
    rig.stop();
    rig.s
        .transport(TransientCommand::SetRecording { recording: false });
    rig.settle();
    assert_eq!(rig.clips(ALONG).len(), 1);
    assert!(rig.s.capture_played(None).is_err());
    assert_eq!(rig.clips(ALONG).len(), 1);
}

/// With the song standing still there is nowhere it belongs, so it goes where
/// the playhead is, from a little before the first sound.
#[test]
fn what_was_played_to_nothing_goes_where_the_playhead_is_from_its_first_sound() {
    let mut rig = Rig::new(128);
    // The memory holds the song's own recording too; this is after it.
    rig.s.transport(TransientCommand::Locate {
        at: MusicalTime::from_beats(16.0),
    });
    rig.run(BEAT * 2, |_| 0.0);
    rig.run(BEAT * 2, |_| 0.5);
    rig.run(BEAT, |_| 0.0);
    let (made, _) = rig.s.capture_played(Some(4.0)).expect("it was played");
    assert!(!made.along);
    assert_eq!(made.at, MusicalTime::from_beats(16.0));
    let clips = rig.clips(ALONG);
    assert_eq!(clips.len(), 1);
    assert_eq!(clips[0].0, 16.0);
    // A tenth of a second of lead, two beats of sound, one of quiet after.
    let want = 0.2 + 2.0 + 1.0;
    assert!((clips[0].1 - want).abs() < 0.02, "{}", clips[0].1);
    let out = rig.alone(ALONG, BEAT * 20);
    let first = out.iter().position(|x| x.abs() > 0.25).unwrap();
    let at = BEAT * 16 + 4_800;
    assert!(first.abs_diff(at) < 600, "{first} for {at}");
}

#[test]
fn notes_played_along_unrecorded_are_kept_too() {
    let mut rig = Rig::new(128);
    rig.arm(KEYS);
    let key = |on| RawMidi {
        frame: 0,
        data: [if on { 0x90 } else { 0x80 }, 64, 100],
        len: 3,
    };
    rig.top();
    rig.s.transport(TransientCommand::Play);
    rig.run(BEAT, |_| 0.0);
    rig.s.write_midi(key(true));
    rig.run(BEAT / 2, |_| 0.0);
    rig.s.write_midi(key(false));
    rig.run(BEAT, |_| 0.0);
    rig.stop();
    rig.run(256, |_| 0.0);
    let (made, _) = rig.s.capture_played(None).expect("it was played");
    assert_eq!(made.notes, Some((KEYS, 1)));
    assert!(made.tracks.is_empty(), "no audio track was armed");
    let keys = rig.s.document().track(KEYS).unwrap();
    let clip = keys.clips.last().expect("a clip");
    let note = &clip.notes[0];
    let at = (clip.start + note.start).beats();
    assert!((at - 1.0).abs() < 0.02, "{at}");
    assert!((note.len.beats() - 0.5).abs() < 0.02);
    assert_eq!(note.pitch, 64);
}

/// What was played over a clip and is kept afterwards becomes what recording it
/// would have: with layers, more of the clip.
#[test]
fn notes_kept_afterwards_go_into_the_clip_as_a_layer_would() {
    let mut rig = Rig::new(256);
    rig.arm(KEYS);
    rig.s.prefer(PrefsCommand::SetPasses { passes: Passes::Layers });
    let (track, clip) = (KEYS, ClipId(900));
    let len = MusicalTime::BEAT * 4;
    rig.s.edit(ClipCommand::AddMidi { track, clip, start: MusicalTime::ZERO, len });
    rig.top();
    rig.s.transport(TransientCommand::Play);
    rig.run(BEAT, |_| 0.0);
    rig.s.write_midi(RawMidi { frame: 0, data: [0x90, 60, 100], len: 3 });
    rig.run(BEAT, |_| 0.0);
    rig.s.write_midi(RawMidi { frame: 0, data: [0x80, 60, 0], len: 3 });
    rig.run(BEAT / 2, |_| 0.0);
    rig.stop();
    rig.s.capture_played(None).unwrap();
    let clips = &rig.s.document().track(KEYS).unwrap().clips;
    assert_eq!(clips.len(), 1);
    assert_eq!((clips[0].id, clips[0].notes.len()), (clip, 1));
}

#[test]
fn with_nothing_remembered_or_nothing_played_it_says_so() {
    let mut s = Session::new(cfg());
    assert!(s.capture_played(None).unwrap_err().contains("remembered"));
    let mut rig = Rig::new(128);
    rig.s.capture_played(None).ok();
    rig.run(BEAT, |_| 0.0);
    let why = rig.s.capture_played(None).unwrap_err();
    assert!(why.contains("Nothing"), "{why}");
    // A memory is as long as was asked, or as long as there is room for.
    assert_eq!(rig.s.memory_seconds(), (30.0, 30.0));
    rig.s.set_memory_seconds(1.0e9);
    let (wanted, got) = rig.s.memory_seconds();
    assert!(got < wanted && got > 100.0, "{got}");
    rig.s.set_memory_seconds(0.0);
    assert_eq!(rig.s.memory_seconds(), (0.0, 0.0));
    let mut out = Vec::new();
    rig.s.latest_input(0, 512, &mut out);
    assert!(out.is_empty());
}

/// The last of what came in on a channel, for a tuner.
#[test]
fn the_latest_of_an_input_can_be_looked_at() {
    let mut rig = Rig::new(128);
    rig.run(4_096, |i| (i % 100) as f32 / 100.0);
    let mut out = Vec::new();
    rig.s.latest_input(0, 1_000, &mut out);
    assert_eq!(out.len(), 1_000);
    assert!(out.windows(2).all(|w| w[1] > w[0] || w[1] == 0.0));
    out.clear();
    rig.s.latest_input(7, 1_000, &mut out);
    assert!(out.is_empty(), "a channel the device has not got");
}

/// A punch: Record on from the top, and only the two beats asked for are
/// recorded, where they were played, to the sample.
#[test]
fn a_punch_records_only_between_its_two_places_and_in_time() {
    for block in [128usize, 100, 512] {
        let mut rig = Rig::new(block);
        rig.s.set_recording_delay(Some(LATE as u32));
        let (from, until) = (MusicalTime::from_beats(2.0), MusicalTime::from_beats(4.0));
        rig.s.set_punch(Some((from, until)));
        rig.run(256, |_| 0.0);
        rig.wire = vec![0.0; LATE].into();
        rig.top();
        rig.s
            .transport(TransientCommand::SetRecording { recording: true });
        rig.s.transport(TransientCommand::Play);
        rig.run(BEAT * 6, |_| 0.0);
        rig.stop();
        rig.s
            .transport(TransientCommand::SetRecording { recording: false });
        rig.wire.clear();
        rig.settle();
        assert_eq!(rig.clips(ALONG), [(2.0, 2.0)], "block {block}");

        let (song, along) = (rig.alone(SONG, BEAT * 6), rig.alone(ALONG, BEAT * 6));
        // Nothing before it and nothing after.
        assert!(along[..BEAT * 2 - 64].iter().all(|x| x.abs() < 1e-4));
        assert!(along[BEAT * 4 + 64..].iter().all(|x| x.abs() < 1e-4));
        // And between, the song over again. A clip fades in and out at its
        // edges, so not the first and last few samples of it.
        let inside = BEAT * 2 + 256..BEAT * 4 - 256;
        assert_eq!(
            apart(&song[inside.clone()], &along[inside], 0.002),
            None,
            "block {block}"
        );
        // Backwards or empty is no punch at all.
        rig.s.set_punch(Some((until, from)));
        assert_eq!(rig.s.record_plan().punch, None);
    }
}
