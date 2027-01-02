//! **A recording can be seen while it is made**, and what is seen is what there
//! is when it ends.

use applause_session_shared as _;

/// The time this thread was given, which a busy machine does not stretch.
#[path = "../../dsp/tests/measure/clock.rs"]
mod clock;

use std::time::Duration;

use applause_engine::Config;
use applause_model::ids::TrackId;
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::TransientCommand;
use applause_session::{Part, Player, RawMidi, Session};
use applause_time::MusicalTime;

const VOICE: TrackId = TrackId(1);
const KEYS: TrackId = TrackId(2);
const BLOCK: usize = 128;
const BEAT: usize = 24_000;

struct Rig {
    s: Session,
    player: Player,
    input: rtrb::Producer<f32>,
}

impl Rig {
    /// Two tracks, both armed, and the song rolling.
    fn rolling() -> Self {
        let cfg = Config {
            max_in_channels: 1,
            ..Config::default()
        };
        let mut s = Session::new(cfg);
        for (id, kind) in [(VOICE, TrackKind::Audio), (KEYS, TrackKind::Midi)] {
            let name = String::new();
            s.edit(TrackCommand::Add { id, kind, name });
            s.edit(TrackCommand::SetArm { id, arm: true });
        }
        s.set_inputs(vec![0]);
        let (player, input) = s.open_device_by_hand(cfg);
        let mut rig = Self { s, player, input };
        rig.run(BEAT, 0.0);
        assert!(rig.s.growing().is_empty());
        rig.s
            .transport(TransientCommand::SetRecording { recording: true });
        rig.s.transport(TransientCommand::Play);
        rig
    }

    fn run(&mut self, frames: usize, level: f32) {
        for _ in 0..frames.div_ceil(BLOCK) {
            for _ in 0..BLOCK {
                let _ = self.input.push(level);
            }
            self.player.play(&mut [0.0; BLOCK * 2], 2, 48_000.0);
            self.s.poll();
        }
    }

    /// The same with nobody playing, until `ready`: what the capture thread
    /// has not got round to yet.
    fn wait(&mut self, ready: impl Fn(&Session) -> bool) {
        for _ in 0..2_000 {
            self.s.poll();
            if ready(&self.s) {
                return;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("it never came: {:?}", self.s.growing());
    }

    /// The same while no window is drawn: the song plays on, and the session is
    /// not asked for anything.
    fn unseen(&mut self, frames: usize) {
        for _ in 0..frames.div_ceil(BLOCK) {
            for _ in 0..BLOCK {
                let _ = self.input.push(0.25);
            }
            self.player.play(&mut [0.0; BLOCK * 2], 2, 48_000.0);
        }
        std::thread::sleep(Duration::from_millis(100));
    }

    fn key(&mut self, status: u8, pitch: u8) {
        self.s.write_midi(RawMidi {
            frame: 0,
            data: [status, pitch, 100],
            len: 3,
        });
    }
}

fn len_of(s: &Session, track: TrackId) -> i64 {
    let g = s.growing().iter().find(|g| g.track == track);
    g.map_or(-1, |g| g.len().0)
}

#[test]
fn each_armed_track_grows_a_clip_until_the_real_one_is_there() {
    let mut rig = Rig::rolling();
    rig.run(BEAT, 0.25);
    // A little over a beat, from the top of the song. What came in a moment ago
    // is on its way yet, on one track and the other.
    let beat = MusicalTime::BEAT.0;
    rig.wait(|s| len_of(s, VOICE) > beat * 9 / 10 && len_of(s, KEYS) > beat * 9 / 10);
    assert_eq!(rig.s.growing().len(), 2);
    assert!(rig
        .s
        .growing()
        .iter()
        .all(|g| g.start() == MusicalTime::ZERO && g.len().0 < beat * 11 / 10));
    assert!(
        rig.s.document().tracks[0].audio_clips.is_empty(),
        "nothing is in the song before it is finished"
    );

    let heard = |s: &Session| {
        let g = s.growing().iter().find(|g| g.track == VOICE)?;
        let Part::Audio(_, peaks) = &g.part else {
            panic!("a voice, as notes")
        };
        Some(peaks.span(BEAT as u64 / 2, BEAT as u64 / 2 + 1_000))
    };
    assert_eq!(
        heard(&rig.s),
        Some((0.25, 0.25)),
        "and it is the sound of it"
    );

    // Ended: what it looked like stands there until the clip does.
    rig.s.transport(TransientCommand::Stop);
    for _ in 0..2_000 {
        rig.run(BLOCK, 0.0);
        let there = !rig.s.document().tracks[0].audio_clips.is_empty();
        let seen = rig.s.growing().iter().any(|g| g.track == VOICE);
        assert_ne!(there, seen, "both or neither");
        if there {
            let clip = &rig.s.document().tracks[0].audio_clips[0];
            assert!(clip.len.0 >= beat, "{:?}", clip.len);
            assert!(rig.s.growing().is_empty());
            return;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("the take never came");
}

#[test]
fn a_held_key_is_a_note_that_gets_longer() {
    let mut rig = Rig::rolling();
    rig.run(BEAT / 2, 0.0);
    rig.key(0x90, 60);
    rig.run(BEAT / 4, 0.0);
    let notes = |s: &Session| {
        let g = s.growing().iter().find(|g| g.track == KEYS).unwrap();
        let Part::Midi(clip) = &g.part else {
            panic!("keys, as sound")
        };
        clip.notes.clone()
    };
    let first = notes(&rig.s);
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].pitch, 60);
    let half = MusicalTime::BEAT.0 / 2;
    assert!((first[0].start.0 - half).abs() < half / 20, "{first:?}");

    rig.run(BEAT / 4, 0.0);
    let later = notes(&rig.s);
    assert!(later[0].len > first[0].len, "{later:?}");

    rig.key(0x80, 60);
    rig.run(BEAT / 4, 0.0);
    let off = notes(&rig.s);
    rig.run(BEAT / 4, 0.0);
    assert_eq!(notes(&rig.s), off, "let go, it is as long as it is");
    assert!(len_of(&rig.s, KEYS) > (off[0].start + off[0].len).0);
}

#[test]
fn following_a_long_recording_costs_no_more_than_a_short_one() {
    let mut rig = Rig::rolling();
    rig.run(BEAT, 0.1);
    let cost = |rig: &mut Rig| {
        let times = (0..50).map(|_| {
            let from = clock::now();
            rig.s.poll();
            from.elapsed()
        });
        times.min().unwrap()
    };
    let short = cost(&mut rig);
    rig.run(BEAT * 2 * 240, 0.1);
    let long = cost(&mut rig);
    println!("a poll while recording: {short:?} at half a second, {long:?} at four minutes");
    assert!(long < Duration::from_micros(500), "{long:?}");
}

/// The program ends in the middle of a recording: what was sung until then is
/// in the copy it wrote as it went.
#[test]
fn a_recording_cut_short_is_recovered() {
    let dir = tempfile::tempdir().unwrap();
    let copy = dir.path().join("copy");
    let mut rig = Rig::rolling();
    rig.s.autosave(&copy).unwrap();
    for _ in 0..3 {
        rig.run(BEAT, 0.25);
        // As a window does that is drawing: everything is to be written by now,
        // but for the last moment of it.
        assert!(rig.s.record_aside(&copy));
        std::thread::sleep(Duration::from_millis(50));
    }
    // An autosave while it goes on leaves it there.
    rig.s.autosave(&copy).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    let crashed = dir.path().join("crashed");
    std::fs::create_dir_all(crashed.join("recording")).unwrap();
    for from in [copy.clone(), copy.join("recording")] {
        for file in std::fs::read_dir(&from).unwrap().flatten() {
            if file.path().is_file() {
                let to = crashed.join(file.path().strip_prefix(&copy).unwrap());
                std::fs::copy(file.path(), to).unwrap();
            }
        }
    }

    for rate in [48_000.0, 44_100.0] {
        let mut s = Session::new(Config {
            sample_rate: rate,
            ..Config::default()
        });
        s.recover(&crashed).unwrap();
        assert!(s.is_dirty());
        let clips = &s.document().tracks[0].audio_clips;
        assert_eq!(clips.len(), 1);
        let beats = clips[0].len.0 as f64 / MusicalTime::BEAT.0 as f64;
        assert!(
            clips[0].start == MusicalTime::ZERO && (2.6..3.1).contains(&beats),
            "{beats}"
        );
        let (sound, _) = s.bounce(MusicalTime::ZERO, MusicalTime(MusicalTime::BEAT.0 * 2));
        let at = (rate * 0.5) as usize;
        assert!(sound[at].abs() > 0.1, "{}", sound[at]);
    }

    // Finished and in the document, it is not kept twice.
    rig.s.transport(TransientCommand::Stop);
    rig.run(BEAT, 0.0);
    rig.wait(|s| !s.document().tracks[0].audio_clips.is_empty());
    assert!(!rig.s.record_aside(&copy));
    rig.s.autosave(&copy).unwrap();
    let mut s = Session::new(Config::default());
    s.recover(&copy).unwrap();
    assert_eq!(s.document().tracks[0].audio_clips.len(), 1);
}

/// It ends while an autosave is on its way to the disk that has nothing of it
/// yet: the copy is all there is until the next one.
#[test]
fn a_recording_that_ends_during_an_autosave_keeps_its_copy() {
    let dir = tempfile::tempdir().unwrap();
    let copy = dir.path().join("copy");
    let mut rig = Rig::rolling();
    rig.s.autosave(&copy).unwrap();
    rig.run(BEAT, 0.25);
    assert!(rig.s.record_aside(&copy));
    std::thread::sleep(Duration::from_millis(50));

    assert!(rig.s.begin_autosave(&copy));
    rig.s.transport(TransientCommand::Stop);
    rig.run(BEAT, 0.0);
    rig.wait(|s| !s.document().tracks[0].audio_clips.is_empty() && !s.writes_pending());
    rig.s.take_autosaved().unwrap().unwrap();
    let mut s = Session::new(Config::default());
    s.recover(&copy).unwrap();
    assert_eq!(s.document().tracks[0].audio_clips.len(), 1);

    // The next one has it, and it is there once.
    rig.s.autosave(&copy).unwrap();
    let mut s = Session::new(Config::default());
    s.recover(&copy).unwrap();
    assert_eq!(s.document().tracks[0].audio_clips.len(), 1);
}

/// Pitch, and where it begins and how long it is in beats, of each note in the
/// clips the keys have, and the takes that are not heard.
fn played(s: &Session) -> Vec<(u8, f64, f64)> {
    let beats = |t: MusicalTime| t.0 as f64 / MusicalTime::BEAT.0 as f64;
    let track = s.document().tracks.iter().find(|t| t.id == KEYS);
    let clips = track.iter().flat_map(|t| t.midi_takes.iter().chain(&t.clips));
    let notes = clips.flat_map(|c| c.notes.iter().map(move |n| (c.start + n.start, n)));
    notes.map(|(at, n)| (n.pitch, beats(at), beats(n.len))).collect()
}

fn near(got: &[(u8, f64, f64)], want: &[(u8, f64, f64)]) -> bool {
    let same = |(a, b): (&(u8, f64, f64), &(u8, f64, f64))| {
        a.0 == b.0 && (a.1 - b.1).abs() < 0.05 && (a.2 - b.2).abs() < 0.25
    };
    got.len() == want.len() && got.iter().zip(want).all(same)
}

const DIES_HERE: &str = "APPLAUSE_TEST_DIES_HERE";

/// The program ends in the middle of a recording, as programs do: what was
/// played until then is there, with a key that was held, and though nobody was
/// looking at the window.
#[test]
fn notes_are_recovered_from_a_program_that_died() {
    if let Some(copy) = std::env::var_os(DIES_HERE) {
        let copy = std::path::PathBuf::from(copy);
        let mut rig = Rig::rolling();
        rig.run(BLOCK, 0.25);
        assert!(rig.s.record_aside(&copy));
        rig.s.autosave(&copy).unwrap();
        rig.run(BEAT, 0.25);
        rig.key(0x90, 60);
        rig.s.write_midi(RawMidi { frame: 0, data: [0xb0, 64, 127], len: 3 });
        rig.unseen(BEAT);
        rig.key(0x80, 60);
        rig.key(0x90, 64);
        rig.unseen(BEAT);
        std::process::abort();
    }
    let dir = tempfile::tempdir().unwrap();
    let copy = dir.path().join("copy");
    let died = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "notes_are_recovered_from_a_program_that_died"])
        .env(DIES_HERE, &copy)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&died.stderr);
    assert!(!died.status.success() && !said.contains("panicked"), "{said}");

    for rate in [48_000.0, 44_100.0] {
        let mut s = Session::new(Config { sample_rate: rate, ..Config::default() });
        s.recover(&copy).unwrap();
        assert!(s.is_dirty());
        let got = played(&s);
        assert!(near(&got, &[(60, 1.0, 1.0), (64, 2.0, 1.0)]), "{got:?}");
        assert_eq!(s.document().tracks[1].lanes.len(), 1, "and the pedal");
        assert_eq!(s.document().tracks[0].audio_clips.len(), 1, "and the sound");
    }
}

/// Take after take, with no autosave between them: each is there, once, and
/// none that an autosave has already.
#[test]
fn a_new_recording_leaves_the_copy_of_the_last() {
    let dir = tempfile::tempdir().unwrap();
    let copy = dir.path().join("copy");
    let mut rig = Rig::rolling();
    rig.run(BLOCK, 0.25);
    assert!(rig.s.record_aside(&copy));
    rig.s.autosave(&copy).unwrap();
    let take = |rig: &mut Rig, pitch: u8| {
        let had = rig.s.document().tracks[0].audio_clips.len();
        rig.key(0x90, pitch);
        rig.run(BEAT, 0.25);
        rig.s.record_aside(&copy);
        rig.key(0x80, pitch);
        rig.run(BEAT, 0.25);
        rig.s.transport(TransientCommand::Stop);
        rig.s.transport(TransientCommand::SetRecording { recording: false });
        rig.run(BEAT, 0.0);
        rig.wait(|s| s.document().tracks[0].audio_clips.len() > had && !s.take_due());
        rig.s.record_aside(&copy);
    };
    let again = |rig: &mut Rig, beat: i64| {
        let at = MusicalTime(MusicalTime::BEAT.0 * beat);
        rig.s.transport(TransientCommand::Locate { at });
        rig.s.transport(TransientCommand::SetRecording { recording: true });
        rig.s.transport(TransientCommand::Play);
        rig.run(BLOCK, 0.25);
        assert!(rig.s.record_aside(&copy));
    };
    let found = || {
        std::thread::sleep(Duration::from_millis(100));
        let mut s = Session::new(Config::default());
        s.recover(&copy).unwrap();
        let pitches: Vec<u8> = played(&s).iter().map(|n| n.0).collect();
        (pitches, s.document().tracks[0].audio_clips.len())
    };
    take(&mut rig, 60);
    again(&mut rig, 8);
    take(&mut rig, 62);
    again(&mut rig, 16);
    rig.key(0x90, 64);
    rig.run(BEAT, 0.25);
    assert_eq!(found(), (vec![60, 62, 64], 3));
    // The two that are over are in the document now, and the third is not.
    rig.s.autosave(&copy).unwrap();
    assert_eq!(found(), (vec![60, 62, 64], 3));
    take(&mut rig, 65);
    rig.s.autosave(&copy).unwrap();
    assert_eq!(found(), (vec![60, 62, 64, 65], 3));
    let left = std::fs::read_dir(copy.join("recording")).unwrap().flatten();
    assert_eq!(left.count(), 1, "the list, and nothing else");
    // Nor is what was recorded in one project found in the next.
    again(&mut rig, 24);
    take(&mut rig, 67);
    rig.s.new_project();
    // Cleared away by a thread, which a busy machine keeps waiting.
    let mut left = found().0;
    for _ in 0..50 {
        if left.len() == 4 {
            break;
        }
        left = found().0;
    }
    assert_eq!(left, [60, 62, 64, 65]);
}

/// Round a loop every pass is a take, also those that began and ended with
/// nobody looking. Of notes alone, for which there is no list.
#[test]
fn every_pass_of_a_loop_is_recovered() {
    let dir = tempfile::tempdir().unwrap();
    let copy = dir.path().join("copy");
    let mut rig = Rig::rolling();
    let end = MusicalTime(MusicalTime::BEAT.0 * 2);
    rig.s.edit(applause_model::transport::TransportCommand::SetLoop { start: MusicalTime::ZERO, end });
    rig.s.edit(TrackCommand::SetArm { id: VOICE, arm: false });
    rig.run(BLOCK, 0.25);
    rig.wait(|s| s.growing().len() == 1);
    assert!(rig.s.record_aside(&copy));
    rig.s.autosave(&copy).unwrap();
    for pitch in [60, 62, 64] {
        rig.unseen(BEAT / 2);
        rig.key(0x90, pitch);
        rig.unseen(BEAT / 2);
        rig.key(0x80, pitch);
        rig.unseen(BEAT);
    }
    let mut crashed = Session::new(Config::default());
    crashed.recover(&copy).unwrap();
    rig.s.transport(TransientCommand::Stop);
    rig.run(BEAT, 0.0);
    rig.wait(|s| !s.take_due());
    let (got, want) = (played(&crashed), played(&rig.s));
    assert_eq!(want.len(), 3, "{want:?}");
    assert!(near(&got, &want), "{got:?} for {want:?}");
}
