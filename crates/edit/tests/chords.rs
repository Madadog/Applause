//! The chord verbs and the verbs that choose notes by a rule, run through the
//! registry as a key press or a menu row runs them.

use applause_edit_shared as _;

use applause_edit::action::Edit;
use applause_edit::{Ctx, EditState, Registry, Value};
use applause_model::clip::ClipCommand;
use applause_model::document::{Command, Document};
use applause_model::ids::{ClipId, IdAlloc, NoteId, TrackId};
use applause_model::note::NoteCommand;
use applause_model::track::{TrackCommand, TrackKind};
use applause_time::MusicalTime;

const TRACK: TrackId = TrackId(1);
const CLIP: ClipId = ClipId(100);

/// One clip, a chord a beat, each two beats long... a beat apart: C, then a
/// lone D on the off-beat, then F.
fn song() -> Document {
    let mut doc = Document::default();
    let mut cmds: Vec<Command> = vec![
        TrackCommand::Add {
            id: TRACK,
            kind: TrackKind::Midi,
            name: "Keys".into(),
        }
        .into(),
        ClipCommand::AddMidi {
            track: TRACK,
            clip: CLIP,
            start: MusicalTime::ZERO,
            len: MusicalTime::BEAT * 16,
        }
        .into(),
    ];
    let half = MusicalTime::BEAT.0 / 2;
    let notes: [(u64, u8, i64, f32); 7] = [
        (1, 60, 0, 0.9),
        (2, 64, 0, 0.5),
        (3, 67, 0, 0.5),
        (4, 62, 3 * half, 0.3),
        (5, 65, 4 * half, 0.9),
        (6, 69, 4 * half, 0.5),
        (7, 72, 4 * half, 0.5),
    ];
    for (id, pitch, start, velocity) in notes {
        cmds.push(
            NoteCommand::Add {
                track: TRACK,
                clip: CLIP,
                note: NoteId(id),
                pitch,
                start: MusicalTime(start),
                len: MusicalTime::BEAT,
                velocity,
            }
            .into(),
        );
    }
    for c in cmds {
        doc.apply(c);
    }
    doc
}

fn holding(notes: &[u64]) -> EditState {
    let mut edit = EditState::new();
    for n in notes {
        edit.selection.add_note(CLIP, NoteId(*n));
    }
    edit
}

/// Run a verb: the document after it, the notes left selected, what it said.
fn run(doc: &mut Document, edit: &mut EditState, id: &str, value: Option<&str>) -> Option<String> {
    let mut ids = IdAlloc::new();
    ids.observe(doc);
    let out = {
        let mut ctx = Ctx::new(edit, doc, &mut ids);
        ctx.value = value.map(|v| Value::Text(v.into()));
        Registry::standard().resolve(id, &mut ctx).expect("a verb")
    };
    for c in out.commands {
        doc.apply(c);
    }
    for e in out.edits {
        if let Edit::Selection(s) = e {
            edit.selection = s;
        }
    }
    out.status
}

fn held(edit: &EditState) -> Vec<u64> {
    let ids = edit.selection.notes(CLIP);
    let mut v: Vec<u64> = ids
        .map(|s| s.iter().map(|n| n.0).collect())
        .unwrap_or_default();
    v.sort_unstable();
    v
}

fn pitches(doc: &Document) -> Vec<(u64, u8)> {
    let mut v: Vec<(u64, u8)> = doc.tracks[0].clips[0]
        .notes
        .iter()
        .map(|n| (n.id.0, n.pitch))
        .collect();
    v.sort_unstable();
    v
}

#[test]
fn a_selected_chord_is_named_and_turned_over() {
    let mut doc = song();
    let mut edit = holding(&[1, 2, 3]);
    assert_eq!(
        run(&mut doc, &mut edit, "note.name-chord", None).as_deref(),
        Some("C")
    );
    run(&mut doc, &mut edit, "note.invert-up", None);
    assert_eq!(pitches(&doc)[..3], [(1, 72), (2, 64), (3, 67)]);
    assert_eq!(
        run(&mut doc, &mut edit, "note.name-chord", None).as_deref(),
        Some("C/E")
    );
    run(&mut doc, &mut edit, "note.invert-down", None);
    assert_eq!(pitches(&doc)[..3], [(1, 60), (2, 64), (3, 67)]);
    // One note is no chord: refused, and nothing changes.
    let mut one = holding(&[4]);
    let said = run(&mut doc, &mut one, "note.invert-up", None);
    assert!(said.is_some());
    assert_eq!(pitches(&doc)[3], (4, 62));
}

#[test]
fn a_rule_chooses_from_the_whole_clip_or_narrows_a_selection() {
    let mut doc = song();
    // Nothing selected and no roll in focus: there is nowhere to look.
    let mut none = EditState::new();
    assert!(Registry::standard()
        .get("note.select-top-line")
        .is_some_and(|a| {
            let mut ids = IdAlloc::new();
            !(a.enabled)(&Ctx::new(&none, &doc, &mut ids))
        }));
    let _ = &mut none;

    // One note selected: the rule looks at its whole clip.
    let mut edit = holding(&[1]);
    run(&mut doc, &mut edit, "note.select-top-line", None);
    assert_eq!(held(&edit), [3, 4, 7]);
    let mut edit = holding(&[1]);
    run(&mut doc, &mut edit, "note.select-bottom-line", None);
    assert_eq!(held(&edit), [1, 4, 5]);
    let mut edit = holding(&[1]);
    run(&mut doc, &mut edit, "note.select-off-beat", None);
    assert_eq!(held(&edit), [4]);
    let mut edit = holding(&[1]);
    run(&mut doc, &mut edit, "note.select-on-beat", None);
    assert_eq!(held(&edit), [1, 2, 3, 5, 6, 7]);
    let mut edit = holding(&[1]);
    run(&mut doc, &mut edit, "note.select-louder", Some("100"));
    assert_eq!(held(&edit), [1, 5]);
    let mut edit = holding(&[1]);
    run(&mut doc, &mut edit, "note.select-every", Some("2"));
    assert_eq!(held(&edit), [1, 2, 3, 5, 6, 7], "chords count as one");
    let mut edit = holding(&[1]);
    run(&mut doc, &mut edit, "note.select-same-note", None);
    assert_eq!(held(&edit), [1, 7], "C in both octaves");

    // Several selected: the rule narrows them.
    let mut edit = holding(&[1, 2, 3, 4]);
    run(&mut doc, &mut edit, "note.select-quieter", Some("60"));
    assert_eq!(held(&edit), [4]);
    // A rule nothing fits leaves the selection alone and says so.
    let mut edit = holding(&[1, 2]);
    let said = run(&mut doc, &mut edit, "note.select-shorter", Some("0.25"));
    assert!(said.is_some());
    assert_eq!(held(&edit), [1, 2]);
    // The other notes.
    let mut edit = holding(&[1, 2, 3]);
    run(&mut doc, &mut edit, "note.select-inverse", None);
    assert_eq!(held(&edit), [4, 5, 6, 7]);
    // A length nobody would write does not panic.
    let mut edit = holding(&[1]);
    run(&mut doc, &mut edit, "note.select-every", Some("0"));
    run(&mut doc, &mut edit, "note.select-every", Some("-3"));
    run(&mut doc, &mut edit, "note.select-longer", Some("1e30"));
}

#[test]
fn tab_walks_from_note_to_note_and_stops_at_the_ends() {
    let mut doc = song();
    let mut edit = holding(&[3]);
    run(&mut doc, &mut edit, "note.select-next", None);
    assert_eq!(held(&edit), [4]);
    run(&mut doc, &mut edit, "note.select-next", None);
    assert_eq!(held(&edit), [5], "through a chord from the bottom");
    run(&mut doc, &mut edit, "note.select-previous", None);
    run(&mut doc, &mut edit, "note.select-previous", None);
    assert_eq!(held(&edit), [3]);
    let mut edit = holding(&[7]);
    assert!(run(&mut doc, &mut edit, "note.select-next", None).is_some());
    assert_eq!(held(&edit), [7], "nothing after the last");
    let mut edit = holding(&[1]);
    run(&mut doc, &mut edit, "note.select-previous", None);
    assert_eq!(held(&edit), [1]);
}

#[test]
fn louder_keeps_a_phrases_shape_and_never_reaches_silence() {
    let mut doc = song();
    let mut edit = holding(&[1, 4]);
    let v = |doc: &Document, id: u64| {
        let notes = &doc.tracks[0].clips[0].notes;
        notes.iter().find(|n| n.id.0 == id).unwrap().velocity
    };
    run(&mut doc, &mut edit, "note.louder", None);
    assert!((v(&doc, 1) - (0.9 + 8.0 / 127.0)).abs() < 1e-6);
    assert!((v(&doc, 4) - (0.3 + 8.0 / 127.0)).abs() < 1e-6);
    for _ in 0..40 {
        run(&mut doc, &mut edit, "note.softer", None);
    }
    assert!(v(&doc, 1) > 0.0 && v(&doc, 4) > 0.0);
    for _ in 0..40 {
        run(&mut doc, &mut edit, "note.louder", None);
    }
    assert_eq!(v(&doc, 1), 1.0);
}

#[test]
fn a_chord_is_strummed_and_broken_up_from_the_palette() {
    let mut doc = song();
    let mut edit = holding(&[5, 6, 7]);
    run(&mut doc, &mut edit, "note.strum", Some("60"));
    let notes = &doc.tracks[0].clips[0].notes;
    let start = |id: u64| notes.iter().find(|n| n.id.0 == id).unwrap().start.0;
    assert_eq!((start(6) - start(5), start(7) - start(5)), (60, 120));

    let mut edit = holding(&[1, 2, 3]);
    run(
        &mut doc,
        &mut edit,
        "note.arpeggiate",
        Some("16, updown, 1"),
    );
    let made = held(&edit);
    assert_eq!(
        made.len(),
        4,
        "a beat of sixteenths, and they are what is held"
    );
    let notes = &doc.tracks[0].clips[0].notes;
    let mut got: Vec<(i64, u8)> = notes
        .iter()
        .filter(|n| made.contains(&n.id.0))
        .map(|n| (n.start.0, n.pitch))
        .collect();
    got.sort_unstable();
    assert_eq!(got, [(0, 60), (480, 64), (960, 67), (1440, 64)]);
    assert!(notes.iter().all(|n| ![1, 2, 3].contains(&n.id.0)));
    // Nonsense is refused, not obeyed.
    let mut edit = holding(&[5, 6, 7]);
    assert!(run(&mut doc, &mut edit, "note.arpeggiate", Some("0, up")).is_some());
    assert!(run(&mut doc, &mut edit, "note.arpeggiate", Some("16, sideways")).is_some());
    assert_eq!(doc.tracks[0].clips[0].notes.len(), 8);
}

#[test]
fn a_note_is_divided_into_a_ratchet_that_fills_the_note_exactly() {
    let mut doc = song();
    let mut edit = holding(&[4]);
    run(&mut doc, &mut edit, "note.divide", Some("3"));
    let made = held(&edit);
    assert_eq!(made.len(), 3, "the note and the two it became");
    let notes = &doc.tracks[0].clips[0].notes;
    let mut parts: Vec<(i64, i64)> = notes
        .iter()
        .filter(|n| made.contains(&n.id.0))
        .map(|n| (n.start.0, n.len.0))
        .collect();
    parts.sort_unstable();
    let beat = MusicalTime::BEAT.0;
    let from = 3 * beat / 2;
    assert_eq!(parts, [(from, 640), (from + 640, 640), (from + 1280, 640)]);
    assert!(notes.iter().filter(|n| made.contains(&n.id.0)).all(|n| n.pitch == 62));
    // Seven of a beat does not divide: the last takes up the remainder, and
    // the pieces still end where the note did.
    let mut edit = holding(&[1]);
    run(&mut doc, &mut edit, "note.divide", Some("7"));
    let notes = &doc.tracks[0].clips[0].notes;
    let end = notes
        .iter()
        .filter(|n| held(&edit).contains(&n.id.0))
        .map(|n| n.start.0 + n.len.0)
        .max();
    assert_eq!(end, Some(beat));
    // More pieces than there is room for makes as many as fit; one is none.
    let mut edit = holding(&[2]);
    run(&mut doc, &mut edit, "note.divide", Some("1000"));
    assert_eq!(held(&edit).len(), 48, "128th triplets are the least");
    let mut edit = holding(&[3]);
    assert!(run(&mut doc, &mut edit, "note.divide", Some("1")).is_some());
    assert!(run(&mut doc, &mut edit, "note.divide", Some("0")).is_some());
}
