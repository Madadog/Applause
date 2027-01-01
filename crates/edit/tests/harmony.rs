//! **Correcting the chords and keys**, driven through a real session: which
//! stretch a verb means, what undo gives back, and what a project remembers.

use applause_edit_shared as _;

use applause_edit::action::{Edit, Outcome, Value};
use applause_edit::harmony::{self, Use};
use applause_edit::{Driver, Selection};
use applause_model::clip::ClipCommand;
use applause_model::document::Command;
use applause_model::ids::{ClipId, NoteId, TrackId};
use applause_model::note::NoteCommand;
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::transport::{TransientCommand, TransportCommand};
use applause_session::{Config, Session};
use applause_time::MusicalTime;

fn bar(n: i64) -> MusicalTime {
    MusicalTime::from_beats((n - 1) as f64 * 4.0)
}

/// Eight bars of block chords: C, F, G, C, twice.
fn song() -> (Session, Driver) {
    let mut session = Session::new(Config::default());
    let (track, clip) = (TrackId(1), ClipId(10));
    let mut cmds: Vec<Command> = vec![
        TrackCommand::Add {
            id: track,
            kind: TrackKind::Midi,
            name: "keys".into(),
        }
        .into(),
        ClipCommand::AddMidi {
            track,
            clip,
            start: bar(1),
            len: bar(9),
        }
        .into(),
    ];
    let mut id = 100;
    for b in 0..8i64 {
        let root = [48u8, 53, 55, 48][b as usize % 4];
        for pitch in [root, root + 4, root + 7] {
            id += 1;
            cmds.push(
                NoteCommand::Add {
                    track,
                    clip,
                    note: NoteId(id),
                    pitch,
                    start: bar(b + 1),
                    len: bar(2),
                    velocity: 0.8,
                }
                .into(),
            );
        }
    }
    session.edit_all(cmds);
    (session, Driver::new())
}

fn typed(session: &mut Session, driver: &mut Driver, id: &str, text: &str) {
    driver.run(session, id, Some(Value::Text(text.into())));
}

fn chord_at(session: &Session, at: MusicalTime) -> String {
    let heard = harmony::of(session.document());
    heard
        .chord_at(at)
        .map_or("none".into(), |c| c.chord.name(None))
}

#[test]
fn a_typed_chord_takes_the_playheads_bar_and_undo_gives_the_heard_one_back() {
    let (mut session, mut driver) = song();
    assert_eq!(chord_at(&session, bar(2)), "F");
    session.transport(TransientCommand::Locate {
        at: bar(2) + MusicalTime::BEAT,
    });
    typed(&mut session, &mut driver, "harmony.set-chord", "Dm7");
    assert_eq!(chord_at(&session, bar(1)), "C");
    assert_eq!(chord_at(&session, bar(2)), "Dm7");
    assert_eq!(chord_at(&session, bar(3)), "G");
    session.undo();
    assert_eq!(chord_at(&session, bar(2)), "F");
}

#[test]
fn a_typed_chord_takes_the_loop_when_the_playhead_is_in_it() {
    let (mut session, mut driver) = song();
    session.edit(TransportCommand::SetLoop {
        start: bar(2),
        end: bar(4),
    });
    session.transport(TransientCommand::Locate { at: bar(3) });
    typed(&mut session, &mut driver, "harmony.set-chord", "none");
    for b in [2, 3] {
        assert_eq!(chord_at(&session, bar(b)), "none");
    }
    assert_eq!(chord_at(&session, bar(4)), "C");
}

#[test]
fn a_typed_key_runs_to_the_next_one_set_or_the_end_of_the_song() {
    let (mut session, mut driver) = song();
    session.transport(TransientCommand::Locate { at: bar(5) });
    typed(&mut session, &mut driver, "harmony.set-key", "A minor");
    session.transport(TransientCommand::Locate { at: bar(2) });
    typed(&mut session, &mut driver, "harmony.set-key", "F");
    let keys: Vec<_> = (session.document().harmony.keys.iter())
        .map(|k| (k.at, k.len, k.key.name()))
        .collect();
    assert_eq!(
        keys,
        [
            (bar(2), bar(4), "F major".into()),
            (bar(5), bar(5), "A minor".into())
        ]
    );
}

#[test]
fn a_name_that_is_no_chord_changes_nothing() {
    let (mut session, mut driver) = song();
    let was = session.revision();
    typed(&mut session, &mut driver, "harmony.set-chord", "Hm");
    typed(&mut session, &mut driver, "harmony.set-key", "sideways");
    assert_eq!(session.revision(), was);
    assert!(session.document().harmony.is_empty());
}

#[test]
fn a_track_told_never_to_be_heard_is_not_and_says_so() {
    let (mut session, mut driver) = song();
    let mut sel = Selection::default();
    sel.select_track(TrackId(1));
    driver.apply(&mut session, Outcome::edit(Edit::Selection(sel)));
    typed(&mut session, &mut driver, "harmony.set-track-use", "never");
    let track = session.document().track(TrackId(1)).unwrap();
    assert_eq!(track.harmony, Use::Never);
    assert_eq!(chord_at(&session, bar(1)), "none");
    let heard = harmony::of(session.document());
    assert!(!heard.tracks[0].used);

    typed(&mut session, &mut driver, "harmony.set-track-use", "Auto");
    assert_eq!(chord_at(&session, bar(1)), "C");
}

#[test]
fn back_to_automatic_takes_every_correction_out_in_one_undo() {
    let (mut session, mut driver) = song();
    session.transport(TransientCommand::Locate { at: bar(2) });
    typed(&mut session, &mut driver, "harmony.set-chord", "Dm7");
    typed(&mut session, &mut driver, "harmony.set-key", "F");
    driver.run(&mut session, "harmony.clear", None);
    assert!(session.document().harmony.is_empty());
    session.undo();
    assert_eq!(session.document().harmony.chords.len(), 1);
    assert_eq!(session.document().harmony.keys.len(), 1);
}

#[test]
fn a_progression_is_typed_and_written_down_as_notes() {
    let mut session = Session::new(Config::default());
    let mut driver = Driver::new();
    driver.run(&mut session, "track.add-midi", None);
    let id = session.document().tracks[0].id;
    typed(&mut session, &mut driver, "harmony.set-chord", "C | Am F | G7");
    let names = |s: &Session| {
        [bar(1), bar(2), bar(2) + MusicalTime::BEAT * 2, bar(3), bar(4)].map(|at| chord_at(s, at))
    };
    assert_eq!(names(&session), ["C", "Am", "F", "G7", "none"]);
    let mut sel = Selection::default();
    sel.select_track(id);
    driver.apply(&mut session, Outcome::edit(Edit::Selection(sel)));
    driver.run(&mut session, "harmony.write-chords", None);
    let clips = &session.document().tracks[0].clips;
    assert_eq!((clips.len(), clips[0].start, clips[0].len), (1, bar(1), bar(4)));
    let mut lows: Vec<_> = clips[0].notes.iter().filter(|n| n.pitch < 50).map(|n| (n.start, n.pitch)).collect();
    lows.sort();
    let half = bar(2) + MusicalTime::BEAT * 2;
    assert_eq!(lows, [(bar(1), 36), (bar(2), 45), (half, 41), (bar(3), 43)]);
    // Left to be heard, they are what was typed.
    driver.run(&mut session, "harmony.clear", None);
    assert_eq!(names(&session)[..4], ["C", "Am", "F", "G7"]);
    // Not twice in one place: the second goes on a track of its own.
    driver.run(&mut session, "harmony.write-chords", None);
    let tracks = &session.document().tracks;
    assert_eq!((tracks.len(), tracks[0].clips.len(), tracks[1].clips.len()), (2, 1, 1));
    assert_eq!(tracks[1].name, "Chords");
}
