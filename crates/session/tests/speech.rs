//! **A song sung**: notes with syllables on them, in a project, through a
//! session.

use applause_session_shared as _;

use applause_model::clip::ClipCommand;
use applause_model::ids::{ClipId, NoteId, ProcessorId, TrackId};
use applause_model::note::NoteCommand;
use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
use applause_model::track::{TrackCommand, TrackKind};
use applause_session::speech::params::param as p;
use applause_session::{Config, Session};
use applause_time::MusicalTime;

const T: TrackId = TrackId(1);

/// Two bars from the beginning: "see" on the second beat for two, with what is
/// `written` on it, and "you" right after.
fn song(sings: bool, written: [&str; 2]) -> Vec<f32> {
    let mut s = Session::new(Config::default());
    let beat = MusicalTime::BEAT;
    let clip = ClipId(10);
    s.edit_all([
        TrackCommand::Add {
            id: T,
            kind: TrackKind::Midi,
            name: "Choir".into(),
        }
        .into(),
        PluginCommand::Insert {
            track: T,
            slot: PluginSlot::Instrument,
            id: ProcessorId(5),
            plugin: PluginRef::Builtin(BuiltinId::Speech),
        }
        .into(),
        PluginCommand::SetParam {
            track: T,
            slot: PluginSlot::Instrument,
            param: p::MODE,
            value: f64::from(u8::from(sings)),
        }
        .into(),
        ClipCommand::AddMidi {
            track: T,
            clip,
            start: MusicalTime::ZERO,
            len: beat * 8,
        }
        .into(),
    ]);
    for (k, mark) in written.into_iter().enumerate() {
        let note = NoteId(20 + k as u64);
        s.edit(NoteCommand::Add {
            track: T,
            clip,
            note,
            pitch: 57 + 2 * k as u8,
            start: beat * (1 + 2 * k as i64),
            len: beat * 2,
            velocity: 0.8,
        });
        s.edit(NoteCommand::SetMark {
            track: T,
            clip,
            note,
            mark: mark.into(),
        });
    }
    let (l, _) = s.bounce(MusicalTime::ZERO, beat * 8);
    l
}

fn loud(y: &[f32], from: f64, to: f64) -> f64 {
    let at = |t: f64| (t * f64::from(Config::default().sample_rate)) as usize;
    let y = &y[at(from)..at(to)];
    let sum: f64 = y.iter().map(|v| f64::from(*v).powi(2)).sum();
    (sum / y.len() as f64).sqrt()
}

#[test]
fn the_notes_of_a_project_are_sung_with_their_consonants_before_the_beat() {
    // A beat is half a second.
    let y = song(true, ["see", "you"]);
    assert!(loud(&y, 0.0, 0.25) < 1e-4, "nothing yet");
    let s = loud(&y, 0.42, 0.48);
    let ee = loud(&y, 0.6, 1.3);
    assert!(s > 0.002, "the s comes before the note: {s}");
    assert!(ee > 3.0 * s, "and the vowel is on it: {ee}");
    assert!(loud(&y, 1.6, 2.3) > 0.02, "the second one");
    assert!(loud(&y, 3.0, 3.9) < 1e-4, "and then it is over");
}

#[test]
fn what_is_written_on_a_note_is_what_it_says() {
    // Spoken, a note says all that is written on it, however long it is.
    let y = song(false, ["good morning everybody", "yes"]);
    assert!(loud(&y, 0.0, 0.45) < 1e-4);
    assert!(loud(&y, 0.55, 1.4) > 0.01);
    let other = song(false, ["no", "yes"]);
    assert!(loud(&other, 1.1, 1.4) < 0.5 * loud(&y, 1.1, 1.4));
    // The same again is the same.
    assert_eq!(y, song(false, ["good morning everybody", "yes"]));
}
