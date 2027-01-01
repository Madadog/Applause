//! **Tuning the song, and notes at ratios**, driven through a real session.

use applause_edit_shared as _;

use applause_edit::action::{Edit, Outcome, Request, Value};
use applause_edit::{harmony, Driver, Selection};
use applause_model::clip::ClipCommand;
use applause_model::document::Command;
use applause_model::ids::{ClipId, NoteId, TrackId};
use applause_model::note::{Note, NoteCommand};
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::tuning::pitch;
use applause_session::{Config, Session};
use applause_time::MusicalTime;

const TRACK: TrackId = TrackId(1);
const CLIP: ClipId = ClipId(10);

/// A clip with these notes struck together, and all of them selected.
fn chord(pitches: &[u8]) -> (Session, Driver) {
    let mut session = Session::new(Config::default());
    let mut cmds: Vec<Command> = vec![
        TrackCommand::Add {
            id: TRACK,
            kind: TrackKind::Midi,
            name: "keys".into(),
        }
        .into(),
        ClipCommand::AddMidi {
            track: TRACK,
            clip: CLIP,
            start: MusicalTime::ZERO,
            len: MusicalTime::BEAT * 8,
        }
        .into(),
    ];
    let mut selection = Selection::default();
    for (i, pitch) in pitches.iter().enumerate() {
        let note = NoteId(100 + i as u64);
        cmds.push(
            NoteCommand::Add {
                track: TRACK,
                clip: CLIP,
                note,
                pitch: *pitch,
                start: MusicalTime::ZERO,
                len: MusicalTime::BEAT,
                velocity: 0.8,
            }
            .into(),
        );
        selection.add_note(CLIP, note);
    }
    session.edit_all(cmds);
    let mut driver = Driver::default();
    driver.apply(&mut session, Outcome::edit(Edit::Selection(selection)));
    (session, driver)
}

fn typed(session: &mut Session, driver: &mut Driver, id: &str, text: &str) {
    driver.run(session, id, Some(Value::Text(text.into())));
}

fn notes(session: &Session) -> Vec<Note> {
    session.document().track(TRACK).unwrap().clips.iter().next().unwrap().notes.to_vec()
}

/// What they sound, in cents above middle C, from the lowest up.
fn heard(session: &Session) -> Vec<i64> {
    let tuning = session.document().tuning_of(TRACK);
    let mut all: Vec<i64> = (notes(session).iter())
        .map(|n| ((pitch(tuning, n).unwrap() - 60.0) * 100.0).round() as i64)
        .collect();
    all.sort_unstable();
    all
}

#[test]
fn a_chord_is_built_on_a_note_by_its_ratios() {
    let (mut session, mut driver) = chord(&[60]);
    typed(&mut session, &mut driver, "note.add-ratios", "4:5:6:7");
    assert_eq!(heard(&session), [0, 386, 702, 969]);
    let all = notes(&session);
    let seventh = all.iter().find(|n| n.pitch == 70).unwrap();
    assert!((seventh.expression.tune + 31.17).abs() < 0.01);
    // All of them are held, and asking again puts nothing on top.
    assert_eq!(driver.edit.selection.note_count(), 4);
    let mut first = Selection::default();
    first.add_note(CLIP, NoteId(100));
    driver.apply(&mut session, Outcome::edit(Edit::Selection(first)));
    typed(&mut session, &mut driver, "note.add-ratios", "4:5:6:7");
    assert_eq!(notes(&session).len(), 4);
    session.undo();
    assert_eq!(notes(&session).len(), 1, "one step back");
}

#[test]
fn ratios_are_from_where_a_note_sounds_in_the_songs_tuning() {
    let (mut session, mut driver) = chord(&[78]);
    typed(&mut session, &mut driver, "tuning.set", "31");
    // The fifth of 31 steps, and an exact one on top of it.
    assert_eq!(heard(&session), [697]);
    typed(&mut session, &mut driver, "note.add-ratios", "3/2");
    assert_eq!(heard(&session), [697, 1399]);
    let added = notes(&session).iter().find(|n| n.pitch != 78).unwrap().clone();
    assert_eq!(added.pitch, 96, "the nearest of 31 keys");
    assert!(added.expression.tune.abs() < 20.0);
}

#[test]
fn a_played_chord_is_made_exact_from_its_lowest_note() {
    let (mut session, mut driver) = chord(&[60, 64, 67, 70]);
    driver.run(&mut session, "note.tune-to-ratios", None);
    assert_eq!(heard(&session), [0, 386, 702, 996]);
    driver.run(&mut session, "note.tune-to-ratios-within", Some(Value::Number(7.0)));
    assert_eq!(heard(&session), [0, 386, 702, 969]);
    // Moved together it stays what it was.
    driver.run(&mut session, "note.transpose", Some(Value::Number(2.0)));
    assert_eq!(heard(&session), [200, 586, 902, 1169]);
    driver.run(&mut session, "note.clear-detune", None);
    assert_eq!(heard(&session), [200, 600, 900, 1200]);
}

#[test]
fn an_octave_is_as_many_keys_as_the_scale_has() {
    let (mut session, mut driver) = chord(&[60]);
    typed(&mut session, &mut driver, "tuning.set", "19");
    driver.run(&mut session, "note.transpose-octave-up", None);
    assert_eq!(notes(&session)[0].pitch, 79);
    assert_eq!(heard(&session), [1200]);
}

#[test]
fn a_chord_has_its_name_from_what_it_sounds() {
    // C, E and G in 31 steps are keys 60, 70 and 78.
    let (mut session, mut driver) = chord(&[60, 70, 78]);
    let named = |s: &Session| {
        let at = harmony::of(s.document()).at(MusicalTime::BEAT / 2);
        at.chord.map(|c| c.name(None))
    };
    assert_ne!(named(&session).as_deref(), Some("C"));
    typed(&mut session, &mut driver, "tuning.set", "31");
    assert_eq!(named(&session).as_deref(), Some("C"));
}

#[test]
fn scala_files_are_written_and_read_again() {
    let dir = std::env::temp_dir().join(format!("applause-tuning-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (mut session, mut driver) = chord(&[60]);
    typed(&mut session, &mut driver, "tuning.set", "partch");
    typed(&mut session, &mut driver, "tuning.set-root", "G3");
    typed(&mut session, &mut driver, "tuning.set-reference", "G3 = 196");
    let was = session.document().tuning.clone().unwrap();
    let at = |name: &str| dir.join(name).to_string_lossy().into_owned();
    typed(&mut session, &mut driver, "tuning.save-scale", &at("own"));
    typed(&mut session, &mut driver, "tuning.save-keys", &at("own.kbm"));
    typed(&mut session, &mut driver, "tuning.set", "none");
    assert_eq!(session.document().tuning, None);
    let load = |s: &mut Session, d: &mut Driver, name: &str| {
        d.apply(s, Outcome::request(Request::LoadTuning(dir.join(name))));
    };
    load(&mut session, &mut driver, "own.scl");
    load(&mut session, &mut driver, "own.kbm");
    let back = session.document().tuning.clone().unwrap();
    for key in 0..128 {
        let (a, b) = (was.pitch(key), back.pitch(key));
        assert_eq!(a.is_some(), b.is_some());
        assert!(a.zip(b).is_none_or(|(a, b)| (a - b).abs() < 1e-5), "{key}: {a:?} {b:?}");
    }
    // What is no scale changes nothing.
    std::fs::write(dir.join("bad.scl"), "! nothing\nname\n 3\n 9/8\n").unwrap();
    load(&mut session, &mut driver, "bad.scl");
    assert_eq!(session.document().tuning, Some(back));
    std::fs::remove_dir_all(&dir).unwrap();
}
