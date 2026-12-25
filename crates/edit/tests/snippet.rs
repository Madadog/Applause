//! **`clip.save-snippet`**: the selection as a MIDI file, from its own
//! beginning, which comes back as what it was.

use applause_edit_shared as _;

use applause_edit::action::{Ctx, Registry, Value};
use applause_edit::focus::{Focus, PianoTarget};
use applause_edit::{Driver, Outcome};
use applause_model::clip::ClipCommand;
use applause_model::document::Command;
use applause_model::ids::{ClipId, NoteId, TrackId};
use applause_model::note::NoteCommand;
use applause_model::tempo::TempoCommand;
use applause_model::track::{TrackCommand, TrackKind};
use applause_session::{Config, Phrase, Session};
use applause_time::MusicalTime;

const BAR: i64 = 4;

/// A two-bar clip in bar three, with a note on its second beat, one that runs
/// past its end, and one wholly outside it.
fn song() -> (Session, Driver) {
    let mut s = Session::new(Config::default());
    let beat = |b: i64| MusicalTime::BEAT * b;
    let (track, clip) = (TrackId(1), ClipId(1));
    let note = |id, pitch, start, len| -> Command {
        NoteCommand::Add {
            track,
            clip,
            note: NoteId(id),
            pitch,
            start: beat(start),
            len: beat(len),
            velocity: 0.5,
        }
        .into()
    };
    s.edit_all([
        Command::from(TrackCommand::Add {
            id: track,
            kind: TrackKind::Midi,
            name: "Keys".into(),
        }),
        ClipCommand::AddMidi {
            track,
            clip,
            start: beat(2 * BAR),
            len: beat(2 * BAR),
        }
        .into(),
        note(1, 60, 1, 1),
        note(2, 64, 7, 4),
        note(3, 67, 9, 1),
        TempoCommand::Set { bpm: 93.0 }.into(),
    ]);
    (s, Driver::new())
}

fn save(s: &mut Session, d: &mut Driver, path: &std::path::Path) -> String {
    let to = Value::Text(path.display().to_string());
    let done = d.run(s, "clip.save-snippet", Some(to)).expect("registered");
    assert!(done.unavailable.is_empty(), "{:?}", done.unavailable);
    done.status.unwrap_or_default()
}

fn read(path: &std::path::Path) -> Vec<(u8, i64, i64)> {
    let phrase = Phrase::of_file(&std::fs::read(path).unwrap()).unwrap();
    let beats = |t: MusicalTime| t.beats().round() as i64;
    let notes = phrase.notes.iter();
    notes
        .map(|n| (n.pitch, beats(n.start), beats(n.len)))
        .collect()
}

#[test]
fn a_clip_is_saved_from_its_own_start_with_only_what_it_lets_be_heard() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("riff.mid");
    let (mut s, mut d) = song();
    d.edit.selection.select_clip(TrackId(1), ClipId(1));
    assert_eq!(save(&mut s, &mut d, &path), "Saved 2 note(s) as riff.mid");
    assert_eq!(read(&path), [(60, 1, 1), (64, 7, 1)]);
    // At the tempo it was written at.
    let mut other = Session::new(Config::default());
    other.import_midi(&path).unwrap();
    let bpm = other.document().tempo.bpm_at_tick(MusicalTime::ZERO);
    assert!((bpm - 93.0).abs() < 0.01);
}

#[test]
fn in_the_roll_it_is_the_selected_notes_from_the_start_of_their_bar() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("one");
    let (mut s, mut d) = song();
    let (track, clip) = (TrackId(1), ClipId(1));
    d.edit.selection.select_clip(track, clip);
    d.edit.selection.select_note(clip, NoteId(2));
    d.edit.focus = Focus::Piano(PianoTarget { track, clip });
    save(&mut s, &mut d, &path);
    // Beat seven of the clip is the last of its second bar.
    assert_eq!(read(&path.with_extension("mid")), [(64, 3, 4)]);
}

#[test]
fn nothing_to_save_is_refused_rather_than_written() {
    let registry = Registry::standard();
    let (s, d) = song();
    let mut ids = applause_model::ids::IdAlloc::new();
    let mut ctx = Ctx::new(&d.edit, s.document(), &mut ids);
    ctx.value = Some(Value::Text("/nowhere/x.mid".into()));
    let out: Outcome = registry.resolve("clip.save-snippet", &mut ctx).unwrap();
    assert!(out.requests.is_empty());
}
