//! **Saving while the project goes on.**
//!
//! What a save writes is the project as it was when it was asked for, and it is
//! written on another thread. To be sure of that and not of a fast disk, the
//! tests have it read a sound from a pipe, which gives it nothing until the test
//! does: until then the save cannot end, and whatever waited for it would hang.
#![cfg(unix)]

use applause_session_shared as _;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use applause_model::clip::{AudioSource, ClipCommand};
use applause_model::ids::{ClipId, TrackId};
use applause_model::track::{TrackCommand, TrackKind};
use applause_session::{Config, Session};
use applause_time::MusicalTime;

fn track(session: &mut Session, id: u64, kind: TrackKind) {
    session.edit(TrackCommand::Add {
        id: TrackId(id),
        kind,
        name: format!("t{id}"),
    });
}

fn clip(session: &mut Session, source: AudioSource) {
    session.edit(ClipCommand::AddAudio {
        track: TrackId(1),
        clip: ClipId(2),
        source,
        start: MusicalTime::ZERO,
        len: MusicalTime::BEAT,
        offset_samples: 0,
    });
}

/// A session with a sound in it that cannot be read again until
/// [`Pipe::give`]n.
struct Pipe(PathBuf, Vec<u8>);

impl Pipe {
    fn give(&self) {
        std::fs::write(&self.0, &self.1).unwrap();
    }
}

fn held_up(dir: &Path) -> (Session, Pipe) {
    let mut session = Session::new(Config::default());
    session.set_takes_dir(dir.join("takes"));
    let sound = dir.join("vox.wav");
    applause_audio_file::write_f32(&sound, &[&[0.5f32; 4_800]], 48_000).unwrap();
    track(&mut session, 1, TrackKind::Audio);
    clip(&mut session, AudioSource::File(sound.clone()));
    let bytes = std::fs::read(&sound).unwrap();
    std::fs::remove_file(&sound).unwrap();
    // Not by running `mkfifo`: a program being started holds for a moment whatever this
    // one has open, also the far end of another test's pipe. What was given then went to
    // nobody, and that test waited for ever.
    let name = std::ffi::CString::new(sound.to_str().unwrap()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
    (session, Pipe(sound, bytes))
}

/// Look after the session as a window does, until nothing is being written.
fn wait(session: &mut Session) {
    let begun = Instant::now();
    while session.writes_pending() {
        assert!(begun.elapsed() < Duration::from_secs(20), "it never ended");
        session.poll();
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn tracks_in(path: &Path, dir: &Path) -> usize {
    let mut session = Session::new(Config::default());
    session.open(path, &dir.join("unpacked")).expect("opens");
    session.document().tracks.len()
}

#[test]
fn the_project_can_be_edited_while_it_is_saved() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Song.applause");
    let (mut s, pipe) = held_up(dir.path());

    s.begin_save(&path);
    assert_eq!(s.saving_to(), Some(path.as_path()));
    track(&mut s, 5, TrackKind::Midi);
    s.poll();
    assert!(s.writes_pending() && s.is_dirty());
    assert!(s.path().is_none() && !path.exists(), "it is not there yet");

    pipe.give();
    wait(&mut s);
    let saved = s.take_saved();
    assert_eq!(saved.len(), 1);
    assert!(saved[0].result.as_ref().unwrap().is_complete());
    assert_eq!(s.path(), Some(path.as_path()));
    assert!(s.is_dirty(), "the track added since is not saved");
    assert_eq!(tracks_in(&path, dir.path()), 1, "nor is it in the file");
    assert_eq!(s.document().tracks.len(), 2);
}

#[test]
fn what_is_not_touched_while_it_is_saved_is_clean() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new(Config::default());
    track(&mut s, 1, TrackKind::Midi);
    s.begin_save(&dir.path().join("Song.applause"));
    wait(&mut s);
    assert!(!s.is_dirty() && !s.has_unsaved_work());
}

#[test]
fn saves_asked_for_meanwhile_have_their_turn() {
    let dir = tempfile::tempdir().unwrap();
    let at = |name: &str| dir.path().join(name);
    let (mut s, pipe) = held_up(dir.path());
    s.begin_save(&at("One.applause"));
    track(&mut s, 5, TrackKind::Midi);
    // Asked for twice, as by somebody who is not sure of the first.
    s.begin_save(&at("Two.applause"));
    s.begin_save(&at("Two.applause"));
    assert!(!s.begin_autosave(&at("aside")), "one thing at a time");
    assert_eq!(s.saving_to(), Some(at("Two.applause").as_path()));
    pipe.give();
    // The second reads the sound as well.
    while s.take_saved().is_empty() {
        s.poll();
    }
    pipe.give();
    wait(&mut s);
    assert_eq!(s.take_saved().len(), 1);
    assert_eq!(s.path(), Some(at("Two.applause").as_path()));
    assert!(!s.is_dirty());
    assert_eq!(tracks_in(&at("One.applause"), dir.path()), 1);
    assert_eq!(tracks_in(&at("Two.applause"), dir.path()), 2);
}

#[test]
fn a_save_that_fails_leaves_the_project_unsaved() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new(Config::default());
    track(&mut s, 1, TrackKind::Midi);
    s.begin_save(&dir.path().join("nowhere/Song.applause"));
    wait(&mut s);
    let saved = s.take_saved();
    assert!(saved.len() == 1 && saved[0].result.is_err());
    assert!(s.is_dirty() && s.path().is_none());
}

/// It is the old project's, and says nothing of the one that takes its place.
#[test]
fn a_new_project_waits_for_the_last_one_to_be_saved() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Song.applause");
    let (mut s, pipe) = held_up(dir.path());
    s.begin_save(&path);
    let giving = std::thread::spawn(move || pipe.give());
    s.new_project();
    giving.join().unwrap();
    assert!(s.path().is_none() && !s.is_dirty() && !s.writes_pending());
    assert_eq!(tracks_in(&path, dir.path()), 1);
}

#[test]
fn a_session_that_goes_finishes_what_it_was_writing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Song.applause");
    let (mut s, pipe) = held_up(dir.path());
    s.begin_save(&path);
    let giving = std::thread::spawn(move || pipe.give());
    drop(s);
    giving.join().unwrap();
    assert_eq!(tracks_in(&path, dir.path()), 1);
}

/// A recording that is heard before it is finished is another sound under the
/// same number by the time the first half of it is on the disk.
#[test]
fn a_take_that_grows_while_it_is_saved_is_saved_whole_the_next_time() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Song.applause");
    let mut s = Session::new(Config::default());
    s.set_takes_dir(dir.path().join("takes"));
    track(&mut s, 1, TrackKind::Audio);
    s.adopt_take(7, vec![vec![0.5; 4_800]]);
    clip(&mut s, AudioSource::Take(7));
    s.begin_save(&path);
    s.adopt_take(7, vec![vec![0.5; 9_600]]);
    wait(&mut s);
    let source = s.document().tracks[0].audio_clips[0].source.clone();
    assert_eq!(source, AudioSource::Take(7), "the file is not all of it");

    s.save(&path).unwrap();
    let AudioSource::File(file) = s.document().tracks[0].audio_clips[0].source.clone() else {
        panic!("saving gives the take a file");
    };
    let (channels, _) = applause_audio_file::read_channels(&file).unwrap();
    assert_eq!(channels[0].len(), 9_600);
}

#[test]
fn an_autosave_goes_on_meanwhile_and_can_be_called_off() {
    let dir = tempfile::tempdir().unwrap();
    let aside = dir.path().join("aside");
    let mut s = Session::new(Config::default());
    track(&mut s, 1, TrackKind::Midi);
    let revision = s.revision();
    assert!(s.begin_autosave(&aside));
    track(&mut s, 2, TrackKind::Midi);
    wait(&mut s);
    assert_eq!(s.take_autosaved().unwrap().unwrap(), revision);
    assert!(s.is_dirty(), "the work is as unsaved as it was");
    let mut back = Session::new(Config::default());
    back.recover(&aside).unwrap();
    assert_eq!(back.document().tracks.len(), 1);

    assert!(s.begin_autosave(&aside));
    s.call_off_autosave();
    assert!(!s.writes_pending() && s.take_autosaved().is_none());
}
