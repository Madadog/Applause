//! **Long recordings on the disk**: they leave the memory and sound the same.

use applause_session_shared as _;

use std::time::{Duration, Instant};

use applause_engine::Config;
use applause_model::Command;
use applause_model::clip::{AudioSource, ClipCommand};
use applause_model::ids::{ClipId, TrackId};
use applause_model::track::{TrackCommand, TrackKind};
use applause_session::Session;
use applause_time::MusicalTime;

const BEAT: MusicalTime = MusicalTime(applause_time::PPQN);
/// A second a beat and a half, at 120 bpm and this rate: small, so that little is rendered.
const RATE: u32 = 8_000;

/// Two recordings of `frames`, one after the other on a track, each another noise.
fn recorded(frames: usize) -> Session {
    let mut s = Session::new(Config {
        sample_rate: RATE as f32,
        max_block: 256,
        ..Config::default()
    });
    let track = TrackId(1);
    let (kind, name) = (TrackKind::Audio, "Vox".into());
    s.edit_all([Command::from(TrackCommand::Add { id: track, kind, name })]);
    for take in 1..=2u64 {
        let mut x = take as u32;
        let noise = || {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (x >> 8) as f32 / (1 << 24) as f32 - 0.5
        };
        s.adopt_take(take, vec![std::iter::repeat_with(noise).take(frames).collect()]);
        let add = ClipCommand::AddAudio {
            track,
            clip: ClipId(10 + take),
            source: AudioSource::Take(take),
            start: BEAT * (4 * (take as i64 - 1)),
            len: BEAT * 4,
            offset_samples: 100,
        };
        s.edit_all([Command::from(add)]);
    }
    s
}

/// Poll until `done`, or for as long as it may take.
fn wait(s: &mut Session, done: impl Fn(&Session) -> bool) -> bool {
    let by = Instant::now() + Duration::from_secs(20);
    while !done(s) && Instant::now() < by {
        s.poll();
        std::thread::sleep(Duration::from_millis(5));
    }
    done(s)
}

#[test]
fn what_is_too_much_to_hold_is_played_from_the_disk() {
    let dir = tempfile::tempdir().expect("a folder");
    let mut s = recorded(20_000);
    s.set_takes_dir(dir.path().to_path_buf());
    let held = s.bounce(MusicalTime::ZERO, BEAT * 8);
    for _ in 0..20 {
        s.poll();
    }
    assert_eq!(s.holding(), 40_000, "there is room for it");
    // One of the two has to go.
    s.hold_at_most(30_000);
    s.adopt_take(3, vec![vec![0.0; 10]]);
    assert!(wait(&mut s, |s| s.holding() <= 30_000), "{} are held", s.holding());
    assert_eq!(s.holding(), 20_010);
    // And then the other.
    s.hold_at_most(15_000);
    s.adopt_take(4, vec![vec![0.0; 10]]);
    assert!(wait(&mut s, |s| s.holding() <= 15_000), "{} are held", s.holding());
    assert!(s.bounce(MusicalTime::ZERO, BEAT * 8) == held, "and it sounds the same");
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0, "nothing is left lying about");
}

#[test]
fn with_no_room_on_the_disk_it_is_held_as_before() {
    let file = tempfile::NamedTempFile::new().expect("a file");
    let mut s = recorded(20_000);
    s.set_takes_dir(file.path().to_path_buf());
    let before = s.bounce(MusicalTime::ZERO, BEAT * 8);
    s.hold_at_most(1_000);
    s.adopt_take(3, vec![vec![0.0; 10]]);
    for _ in 0..50 {
        s.poll();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(s.holding(), 40_010);
    assert!(s.bounce(MusicalTime::ZERO, BEAT * 8) == before);
}

/// How much of this program's memory is its own, in bytes.
#[cfg(target_os = "linux")]
fn own_memory() -> usize {
    let all = std::fs::read_to_string("/proc/self/smaps_rollup").expect("what is used");
    let line = all.lines().find(|l| l.starts_with("Anonymous:")).expect("a line of it");
    let kb: usize = line.split_whitespace().nth(1).and_then(|n| n.parse().ok()).expect("a number");
    kb * 1024
}

/// Nothing may keep the one that was held: not the song that plays, nor its picture.
#[cfg(target_os = "linux")]
#[test]
fn the_memory_is_given_back() {
    const LONG: usize = 20_000_000;
    let dir = tempfile::tempdir().expect("a folder");
    let mut s = recorded(LONG);
    s.set_takes_dir(dir.path().to_path_buf());
    for _ in 0..5 {
        s.poll();
    }
    let before = own_memory();
    s.hold_at_most(1_000_000);
    s.adopt_take(3, vec![vec![0.0; 10]]);
    assert!(wait(&mut s, |s| s.holding() <= 1_000_000), "{} are held", s.holding());
    // The engine hands back the last song it had once it plays the next.
    let by = Instant::now() + Duration::from_secs(5);
    let gone = |now: usize| before.saturating_sub(now) > 2 * LONG * 4 * 9 / 10;
    while !gone(own_memory()) && Instant::now() < by {
        s.render(&mut [0.0; 256], &mut [0.0; 256]);
        s.poll();
    }
    let now = own_memory();
    assert!(gone(now), "{before} bytes before and {now} after");
}
