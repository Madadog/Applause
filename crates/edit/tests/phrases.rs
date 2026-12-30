//! **Notes made one phrase**: by the command, and through what else is done to
//! the notes.

use applause_edit_shared as _;

use applause_edit::{Driver, Focus, PianoTarget, Selection};
use applause_model::clip::ClipCommand;
use applause_model::ids::{ClipId, NoteId, PhraseId, TrackId};
use applause_model::note::NoteCommand;
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::Command;
use applause_session::{Config, Session};
use applause_time::MusicalTime;

const T: TrackId = TrackId(1);
const C: ClipId = ClipId(10);
/// Far from the numbers new notes are given.
const FIRST: u64 = 1000;

/// A clip with a note on each of these keys, a beat apart and numbered from 1.
fn session(keys: &[u8]) -> (Session, Driver) {
    let mut s = Session::new(Config::default());
    s.edit(TrackCommand::Add {
        id: T,
        kind: TrackKind::Midi,
        name: "Lead".into(),
    });
    s.edit(ClipCommand::AddMidi {
        track: T,
        clip: C,
        start: MusicalTime::ZERO,
        len: MusicalTime::BEAT * 8,
    });
    s.edit_all((1..).zip(keys).map(|(n, &pitch)| {
        Command::from(NoteCommand::Add {
            track: T,
            clip: C,
            note: NoteId(FIRST + n),
            pitch,
            start: MusicalTime::BEAT * (n as i64 - 1),
            len: MusicalTime::BEAT,
            velocity: 0.8,
        })
    }));
    let mut d = Driver::new();
    d.edit.focus = Focus::Piano(PianoTarget { track: T, clip: C });
    (s, d)
}

fn hold(d: &mut Driver, notes: &[u64]) {
    d.edit.selection = Selection::new();
    notes
        .iter()
        .for_each(|n| d.edit.selection.add_note(C, NoteId(FIRST + *n)));
}

/// The phrases of the notes, in order of when they begin.
fn phrases(s: &Session) -> Vec<Option<PhraseId>> {
    let clip = &s.document().track(T).unwrap().clips[0];
    let mut notes: Vec<_> = clip.notes.iter().collect();
    notes.sort_by_key(|n| (n.start, n.id));
    notes.iter().map(|n| n.expression.phrase).collect()
}

#[test]
fn the_command_makes_a_phrase_and_takes_it_apart() {
    let (mut s, mut d) = session(&[60, 62, 64, 65]);
    hold(&mut d, &[1, 2, 3]);
    d.run(&mut s, "note.phrase", None);
    let p = phrases(&s);
    assert!(p[0].is_some() && p[0] == p[1] && p[1] == p[2]);
    assert_eq!(p[3], None);

    // One more: not all of these are one phrase, so now they are.
    hold(&mut d, &[1, 2, 3, 4]);
    d.run(&mut s, "note.phrase", None);
    let p = phrases(&s);
    assert!(p[0].is_some() && p.iter().all(|q| *q == p[0]));

    // From one note to all the notes of its phrase.
    hold(&mut d, &[2]);
    d.run(&mut s, "note.select-phrase", None);
    assert_eq!(d.edit.selection.note_count(), 4);

    d.run(&mut s, "note.phrase", None);
    assert_eq!(phrases(&s), [None; 4]);
    d.run(&mut s, "edit.undo", None);
    assert_eq!(phrases(&s), p);
}

#[test]
fn a_copy_of_a_phrase_is_a_phrase_of_its_own() {
    let (mut s, mut d) = session(&[60, 62]);
    hold(&mut d, &[1, 2]);
    d.run(&mut s, "note.phrase", None);
    d.run(&mut s, "edit.duplicate", None);
    let p = phrases(&s);
    assert_eq!(p.len(), 4, "{p:?}");
    assert!(p[0] == p[1] && p[2] == p[3] && p[0] != p[2]);
    assert!(p[2].is_some());
}

#[test]
fn a_note_of_a_phrase_that_is_divided_stays_in_it() {
    let (mut s, mut d) = session(&[60, 62]);
    hold(&mut d, &[1, 2]);
    d.run(&mut s, "note.phrase", None);
    hold(&mut d, &[2]);
    d.run(&mut s, "note.divide-2", None);
    let p = phrases(&s);
    assert_eq!(p.len(), 3);
    assert!(p[0].is_some() && p.iter().all(|q| *q == p[0]));
}
