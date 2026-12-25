//! The looper's verbs, as a key or a foot switch runs them: on the slot the
//! cursor is on, through the same driver as everything else.

use applause_edit_shared as _;

use applause_edit::drive::Driver;
use applause_edit::focus::LOOPER;
use applause_edit::keymap::{KeyChord, Named};
use applause_edit::{Focus, Keymap, Registry};
use applause_model::clip::ClipCommand;
use applause_model::ids::{ClipId, NoteId, TrackId};
use applause_model::note::NoteCommand;
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::transport::TransportCommand;
use applause_model::Command;
use applause_session::{Config, Session};
use applause_time::MusicalTime;

const KEYS: TrackId = TrackId(1);

fn song() -> (Session, Driver) {
    let mut s = Session::new(Config::default());
    let beats = |n: i64| MusicalTime::BEAT * n;
    s.edit_all([
        Command::from(TrackCommand::Add {
            id: KEYS,
            kind: TrackKind::Midi,
            name: "keys".into(),
        }),
        ClipCommand::AddMidi {
            track: KEYS,
            clip: ClipId(2),
            start: beats(4),
            len: beats(4),
        }
        .into(),
        NoteCommand::Add {
            track: KEYS,
            clip: ClipId(2),
            note: NoteId(3),
            pitch: 60,
            start: beats(1),
            len: beats(1),
            velocity: 1.0,
        }
        .into(),
    ]);
    let mut d = Driver::new();
    d.edit.selection.select_track(KEYS);
    (s, d)
}

#[test]
fn clips_go_to_the_looper_and_come_back_at_the_playhead() {
    let (mut s, mut d) = song();
    d.edit.selection.select_clip(KEYS, ClipId(2));
    let done = d.run(&mut s, "looper.send", None);
    assert_eq!(done.unwrap().status.as_deref(), Some("Sent to the looper"));
    let t = s.document().track(KEYS).unwrap();
    assert_eq!(t.loop_in(0).unwrap().len, MusicalTime::BEAT * 4);
    d.run(&mut s, "looper.put", None);
    let t = s.document().track(KEYS).unwrap();
    assert_eq!(t.clips.len(), 2);
    assert_eq!(t.clips[1].start, MusicalTime::ZERO);
    assert_eq!(t.clips[1].notes[0].start, MusicalTime::BEAT);
    // Each of them one step.
    s.undo();
    s.undo();
    assert!(s.document().track(KEYS).unwrap().loops.is_empty());
}

#[test]
fn with_nothing_selected_it_is_the_songs_loop_that_is_sent() {
    let (mut s, mut d) = song();
    d.edit.selection.clear();
    let (start, end) = (MusicalTime::BEAT * 4, MusicalTime::BEAT * 6);
    s.edit(TransportCommand::SetLoop { start, end });
    d.run(&mut s, "looper.send", None);
    let t = s.document().track(KEYS).unwrap();
    assert_eq!(t.loop_in(0).unwrap().len, MusicalTime::BEAT * 2);
}

#[test]
fn a_verb_is_about_the_slot_the_cursor_is_on() {
    let (mut s, mut d) = song();
    d.edit.selection.select_clip(KEYS, ClipId(2));
    d.run(&mut s, "looper.send", None);
    d.run(&mut s, "looper.send", None);
    d.run(&mut s, "looper.next-slot", None);
    assert_eq!(d.edit.slot, 1);
    d.run(&mut s, "looper.double-length", None);
    let lens = |s: &Session| -> Vec<f64> {
        let t = s.document().track(KEYS).unwrap();
        t.loops.iter().map(|l| l.len.beats()).collect()
    };
    assert_eq!(lens(&s), [4.0, 8.0]);
    d.run(&mut s, "looper.clear", None);
    assert_eq!(lens(&s), [4.0]);
    let refused = d.run(&mut s, "looper.reverse", None);
    assert!(refused.unwrap().events.is_empty(), "there is nothing in it");
    d.run(&mut s, "looper.previous-slot", None);
    d.run(&mut s, "looper.previous-slot", None);
    assert_eq!(d.edit.slot, 0);
}

#[test]
fn what_cannot_be_done_is_said() {
    let (mut s, mut d) = song();
    let done = d.run(&mut s, "looper.overdub", None);
    let why = done.unwrap().status.unwrap_or_default();
    assert!(why.contains("no loop going"), "{why}");
}

#[test]
fn the_looper_has_the_keys_while_it_has_the_focus() {
    let (keys, all) = (Keymap::standard(), Registry::standard());
    let enter = KeyChord::named(Named::Enter);
    assert_eq!(
        keys.resolve(enter, Focus::Arrange, false),
        Some("transport.rewind")
    );
    let here = Focus::Panel(LOOPER);
    assert_eq!(keys.resolve(enter, here, false), Some("looper.press"));
    assert_eq!(
        keys.resolve(KeyChord::named(Named::Space), here, false),
        Some("transport.play-stop")
    );
    assert!(here.owns("looper.press"));
    assert!(keys.unknown(&all).is_empty());
}
