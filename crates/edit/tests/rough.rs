//! **Rough levels**: the faders where a mix can begin from, whatever level each track was
//! recorded at.

use applause_edit_shared as _;

use applause_edit::Driver;
use applause_model::automation::{AutomationCommand, AutomationTarget};
use applause_model::clip::{AudioSource, ClipCommand};
use applause_model::ids::{ClipId, LaneId, TrackId};
use applause_model::track::{TrackCommand, TrackKind};
use applause_session::{Config, Session};
use applause_time::MusicalTime;

const RATE: f32 = 48_000.0;
const BAR: MusicalTime = MusicalTime(MusicalTime::BEAT.0 * 4);

/// A track of its name with a steady tone at `level` on it, from `bar` on for `bars`.
fn track(s: &mut Session, id: u64, name: &str, level: f32, (bar, bars): (i64, i64)) -> TrackId {
    let at = |k: usize| (std::f64::consts::TAU * 1000.0 * k as f64 / f64::from(RATE)).sin();
    let tone = (0..2 * RATE as usize * bars as usize).map(|k| at(k) as f32 * level).collect();
    s.adopt_take(id, vec![tone]);
    let t = TrackId(id);
    s.edit(TrackCommand::Add { id: t, kind: TrackKind::Audio, name: name.into() });
    s.edit(ClipCommand::AddAudio {
        track: t,
        clip: ClipId(id + 1000),
        source: AudioSource::Take(id),
        start: BAR * bar,
        len: BAR * bars,
        offset_samples: 0,
    });
    t
}

fn gain(s: &Session, t: TrackId) -> f32 {
    s.document().track(t).unwrap().gain_db
}

fn set(s: &mut Session) -> String {
    let done = Driver::new().run(s, "mixer.rough-levels", None).expect("it is an action");
    assert!(done.unavailable.is_empty(), "{:?}", done.unavailable);
    done.status.unwrap_or_default()
}

/// How loud a tone at `level` is once its fader is there, in dB.
fn comes_to(s: &Session, t: TrackId, level: f32) -> f32 {
    20.0 * level.log10() + gain(s, t)
}

#[test]
fn each_track_is_as_loud_as_what_it_does_is_usually_mixed() {
    let mut s = Session::new(Config { sample_rate: RATE, ..Config::default() });
    let voice = track(&mut s, 1, "Vocals", 0.05, (0, 4));
    let back = track(&mut s, 2, "Backing Vocals", 0.5, (0, 4));
    let bass = track(&mut s, 3, "Bass", 0.9, (0, 4));
    let hats = track(&mut s, 4, "Hats", 0.3, (0, 4));
    let was = s.document().clone();

    let said = set(&mut s);
    assert!(said.contains("4 tracks"), "{said}");
    let sung = comes_to(&s, voice, 0.05);
    for (t, level, under) in [(back, 0.5, 7.0), (bass, 0.9, 4.0), (hats, 0.3, 12.0)] {
        let by = sung - comes_to(&s, t, level);
        assert!((by - under).abs() < 0.3, "{by} dB under the voice, not {under}");
    }
    // Once more changes nothing, and one undo takes all of it back.
    let now = s.document().clone();
    assert!(set(&mut s).contains("already"));
    assert_eq!(*s.document(), now);
    s.undo();
    assert_eq!(s.document().tracks, was.tracks);
}

#[test]
fn a_track_that_plays_once_late_in_a_long_song_is_heard_too() {
    let mut s = Session::new(Config { sample_rate: RATE, ..Config::default() });
    let long = track(&mut s, 1, "Lead", 0.5, (0, 40));
    let short = track(&mut s, 2, "Vocals", 0.5, (11, 1));
    set(&mut s);
    let by = gain(&s, short) - gain(&s, long);
    assert!((by - 2.0).abs() < 1.0, "{by}");
}

#[test]
fn what_is_muted_or_automated_is_left_and_said() {
    let mut s = Session::new(Config { sample_rate: RATE, ..Config::default() });
    track(&mut s, 1, "Vocals", 0.5, (0, 4));
    let muted = track(&mut s, 2, "Lead", 0.5, (0, 4));
    let moved = track(&mut s, 3, "Pad", 0.5, (0, 4));
    let faint = track(&mut s, 4, "Keys", 0.0005, (0, 4));
    s.edit(TrackCommand::SetMute { id: muted, mute: true });
    s.edit(AutomationCommand::AddLane {
        track: moved,
        lane: LaneId(70),
        target: AutomationTarget::TrackGain,
        default: 0.0,
        scale: None,
    });
    let said = set(&mut s);
    assert!(said.contains("2 tracks") && said.contains("automated: Pad"), "{said}");
    assert!(said.contains("at the top: Keys"), "{said}");
    assert_eq!((gain(&s, muted), gain(&s, moved)), (0.0, 0.0));
    assert_eq!(gain(&s, faint), 6.0);
}
