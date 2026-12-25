//! The few seconds of audio a saved project carries: what is in them, when
//! they are made, and everything they must never get in the way of.

use applause_session_shared as _;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use applause_model::clip::{AudioSource, ClipCommand};
use applause_model::glance::{glance, read_preview};
use applause_model::ids::{ClipId, TrackId};
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::{Command, PrefsCommand, TransientCommand};
use applause_session::{Config, Session};
use applause_time::MusicalTime;

const RATE: f32 = 48_000.0;

/// A session holding one audio track playing `samples` from the top.
fn playing(samples: Vec<f32>) -> Session {
    let mut s = Session::new(Config {
        sample_rate: RATE,
        ..Config::default()
    });
    s.set_song_previews(true);
    // 120 bpm, so a beat is half a second.
    let len = MusicalTime::from_beats(samples.len() as f64 / 24_000.0);
    s.adopt_take(1, vec![samples]);
    s.edit_all([
        Command::from(TrackCommand::Add {
            id: TrackId(1),
            kind: TrackKind::Audio,
            name: "Audio".into(),
        }),
        ClipCommand::AddAudio {
            track: TrackId(1),
            clip: ClipId(1),
            source: AudioSource::Take(1),
            start: MusicalTime::ZERO,
            len,
            offset_samples: 0,
        }
        .into(),
    ]);
    s
}

fn tone(seconds: f32, level: impl Fn(f32) -> f32) -> Vec<f32> {
    (0..(seconds * RATE) as usize)
        .map(|i| {
            let t = i as f32 / RATE;
            (t * 220.0 * std::f32::consts::TAU).sin() * level(t)
        })
        .collect()
}

fn heard(path: &Path) -> Vec<f32> {
    let bytes = read_preview(path).unwrap().expect("a preview");
    let (mut channels, rate) = applause_session::packed::unpack(&bytes, 60.0).unwrap();
    assert_eq!((channels.len(), rate), (1, 48_000));
    assert!(bytes.len() < 50_000, "{} bytes", bytes.len());
    channels.swap_remove(0)
}

fn peak(s: &[f32]) -> f32 {
    s.iter().fold(0.0, |p, s| p.max(s.abs()))
}

struct Dir(tempfile::TempDir);
impl Dir {
    fn new() -> Self {
        Dir(tempfile::tempdir().unwrap())
    }
    fn at(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }
}

#[test]
fn it_is_five_seconds_from_where_the_song_begins_to_be_heard() {
    let dir = Dir::new();
    let path = dir.at("a.applause");
    // Seven seconds of nothing, then a tone.
    let mut s = playing(tone(20.0, |t| if t < 7.0 { 0.0 } else { 0.5 }));
    s.save(&path).unwrap();
    assert_eq!(read_preview(&path).unwrap(), None, "the save did not wait");
    assert!(s.song_preview_due());
    assert!(s.finish_song_preview());
    assert!(!s.song_preview_due() && !s.is_dirty());

    let got = heard(&path);
    assert_eq!(got.len(), 5 * 48_000);
    assert!(peak(&got[..2000]) > 0.3, "it begins with the sound");
    assert!(got[0].abs() < 0.01 && got.last().unwrap().abs() < 0.01);
    assert!(glance(&path).unwrap().has_preview);
    // And it opens as it ever did.
    let mut again = Session::new(Config::default());
    again.open(&path, &dir.at("unpacked")).unwrap();
    assert_eq!(again.document().tracks.len(), 1);
}

#[test]
fn a_slow_fade_in_is_skipped_to_where_it_can_be_heard() {
    let dir = Dir::new();
    let path = dir.at("a.applause");
    // Twenty seconds rising from nothing: -36 dB is at about half a second in
    // every hundred of level.
    let mut s = playing(tone(20.0, |t| 0.4 * t / 20.0));
    s.save(&path).unwrap();
    assert!(s.finish_song_preview());
    let got = heard(&path);
    let first = peak(&got[200..4800]);
    assert!((0.015..0.06).contains(&first), "{first}");

    // One that is only ever quiet is heard from where it is heard at all,
    // not given up on.
    let path = dir.at("b.applause");
    let mut s = playing(tone(8.0, |t| if t < 3.0 { 0.0 } else { 0.01 }));
    s.save(&path).unwrap();
    assert!(s.finish_song_preview());
    let got = heard(&path);
    assert!(peak(&got[200..4800]) > 0.005);
    assert!(got.len().abs_diff(5 * 48_000) < 200);
}

#[test]
fn a_silent_song_has_none_and_neither_has_an_empty_one() {
    let dir = Dir::new();
    for (name, samples) in [("a.applause", vec![0.0; 96_000]), ("b.applause", vec![])] {
        let path = dir.at(name);
        let mut s = playing(samples);
        s.save(&path).unwrap();
        assert!(!s.finish_song_preview());
        assert!(!s.song_preview_due(), "asked and answered");
        assert_eq!(read_preview(&path).unwrap(), None);
    }
}

#[test]
fn a_second_save_keeps_the_old_one_until_the_new_one_is_made() {
    for folder in [false, true] {
        let dir = Dir::new();
        let path = dir.at("a.applause");
        if folder {
            std::fs::create_dir(&path).unwrap();
        }
        let mut s = playing(tone(6.0, |_| 0.5));
        s.save(&path).unwrap();
        s.finish_song_preview();
        let first = read_preview(&path).unwrap().unwrap();

        s.save(&path).unwrap();
        assert!(!s.song_preview_due(), "nothing has changed");

        s.edit(TrackCommand::SetGain {
            id: TrackId(1),
            db: -12.0,
        });
        s.save(&path).unwrap();
        assert_eq!(read_preview(&path).unwrap().as_ref(), Some(&first));
        assert!(s.finish_song_preview());
        assert!(peak(&heard(&path)) < 0.2);

        // The same after being closed and opened again.
        let mut s = Session::new(Config::default());
        s.set_song_previews(true);
        s.open(&path, &dir.at("unpacked")).unwrap();
        s.save(&path).unwrap();
        assert!(peak(&heard(&path)) < 0.2, "what it came with, at once");
        assert!(s.song_preview_due(), "and a fresh one to follow");
    }
}

#[test]
fn it_can_be_turned_off_for_the_machine_or_for_one_project_and_then_goes_away() {
    for folder in [false, true] {
        let dir = Dir::new();
        let path = dir.at("a.applause");
        if folder {
            std::fs::create_dir(&path).unwrap();
        }
        let mut s = playing(tone(6.0, |_| 0.5));
        s.save(&path).unwrap();
        assert!(s.finish_song_preview());

        s.prefer(PrefsCommand::SetAudioPreview { on: Some(false) });
        s.save(&path).unwrap();
        assert!(!s.song_preview_due());
        assert_eq!(read_preview(&path).unwrap(), None);

        s.prefer(PrefsCommand::SetAudioPreview { on: None });
        s.set_song_previews(false);
        s.save(&path).unwrap();
        assert!(!s.song_preview_due());
        s.prefer(PrefsCommand::SetAudioPreview { on: Some(true) });
        s.save(&path).unwrap();
        assert!(read_preview(&path).unwrap().is_some() || s.finish_song_preview());
    }
}

#[test]
fn an_app_gets_it_by_polling_and_pressing_play_takes_the_engine_straight_back() {
    let dir = Dir::new();
    let path = dir.at("a.applause");
    // A minute of silence first, so that there is a render to interrupt.
    let mut s = playing(tone(100.0, |t| if t < 90.0 { 0.0 } else { 0.5 }));
    s.save(&path).unwrap();
    s.poll();
    let asked = Instant::now();
    s.transport(TransientCommand::Play);
    let (mut l, mut r) = ([0.0; 256], [0.0; 256]);
    for _ in 0..8 {
        s.render(&mut l, &mut r);
    }
    assert!(asked.elapsed() < Duration::from_secs(1));
    assert_eq!(s.engine_playhead(), 8 * 256, "and from where it was");
    assert!(s.song_preview_due(), "it will be tried again");
    for _ in 0..20 {
        s.poll();
    }
    assert_eq!(read_preview(&path).unwrap(), None, "but not while playing");

    s.transport(TransientCommand::Stop);
    let deadline = Instant::now() + Duration::from_secs(60);
    while s.song_preview_due() && Instant::now() < deadline {
        s.poll();
        std::thread::sleep(Duration::from_millis(2));
    }
    let got = heard(&path);
    assert!(peak(&got) > 0.3, "{} of {}", peak(&got), got.len());
    s.render(&mut l, &mut r);
    assert_eq!(s.engine_playhead(), 0);
    assert_eq!(peak(&l), 0.0, "nothing of it is left ringing");
}

#[test]
fn an_edit_calls_it_off_until_the_next_save() {
    let dir = Dir::new();
    let path = dir.at("a.applause");
    let mut s = playing(tone(6.0, |_| 0.5));
    s.save(&path).unwrap();
    s.edit(TrackCommand::SetGain {
        id: TrackId(1),
        db: -12.0,
    });
    for _ in 0..5 {
        s.poll();
    }
    assert!(!s.song_preview_due());
    assert_eq!(read_preview(&path).unwrap(), None);
    s.save(&path).unwrap();
    assert!(s.finish_song_preview());
}

#[test]
fn a_session_told_nothing_saves_nothing_extra() {
    let dir = Dir::new();
    let path = dir.at("a.applause");
    let mut s = playing(tone(6.0, |_| 0.5));
    s.set_song_previews(false);
    s.save(&path).unwrap();
    assert!(!s.song_preview_due());
    assert!(!glance(&path).unwrap().has_preview);
}
