//! **The timeline and the notes each have a grid**, and most of this file is
//! that they cannot be confused for one: changing the grid to arrange
//! coarsely must not change what `q` rounds a note to, and vice versa.

use applause_edit_shared as _;

use applause_edit::action::Value;
use applause_edit::focus::PianoTarget;
use applause_edit::{Driver, Focus, GridOf, Selection};
use applause_model::clip::ClipCommand;
use applause_model::ids::{ClipId, NoteId, TrackId};
use applause_model::note::NoteCommand;
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::transport::TransientCommand;
use applause_session::{Config, Session};
use applause_time::{MusicalTime, PPQN};

/// One MIDI clip with a note deliberately off the grid — 1/16 late of beat 2,
/// so a 1/8 quantize and a 1/16 quantize move it to different places.
fn off_grid() -> (Session, Driver) {
    let mut session = Session::new(Config::default());
    session.edit(TrackCommand::Add {
        id: TrackId(1),
        kind: TrackKind::Midi,
        name: "k".into(),
    });
    session.edit(ClipCommand::AddMidi {
        track: TrackId(1),
        clip: ClipId(10),
        start: MusicalTime::ZERO,
        len: MusicalTime(PPQN * 8),
    });
    session.edit(NoteCommand::Add {
        track: TrackId(1),
        clip: ClipId(10),
        note: NoteId(11),
        pitch: 60,
        // A hair past the 1/8 line after beat 1, so 1/8 rounds it back and
        // 1/16 leaves it where a sixteenth would be.
        start: MusicalTime(PPQN / 2 + PPQN / 4 - 20),
        len: MusicalTime(PPQN / 4),
        velocity: 1.0,
    });

    let mut driver = Driver::new();
    let mut sel = Selection::default();
    sel.select_note(ClipId(10), NoteId(11));
    driver.edit.selection = sel;
    (session, driver)
}

fn note_start(session: &Session) -> i64 {
    session.document().tracks[0].clips[0].notes[0].start.0
}

#[test]
fn quantizing_uses_the_notes_grid_and_not_the_timelines() {
    let (mut session, mut driver) = off_grid();
    // Arranging on bars, tightening to sixteenths — the ordinary combination,
    // and the one a single value could not express.
    driver.run(
        &mut session,
        "edit.set-snap",
        Some(Value::Text("1 bar".into())),
    );
    driver.run(
        &mut session,
        "edit.set-quantize",
        Some(Value::Text("1/16".into())),
    );

    driver.run(&mut session, "note.quantize", None);
    assert_eq!(
        note_start(&session),
        PPQN / 2 + PPQN / 4,
        "rounded to the nearest sixteenth, not dragged to the nearest bar"
    );
}

#[test]
fn q_on_a_clip_moves_the_clip_first_and_its_notes_once_that_is_on_the_grid() {
    let (mut session, mut driver) = off_grid();
    driver.run(&mut session, "edit.set-quantize", Some(Value::Text("1/16".into())));
    let track = session.document().tracks[0].id;
    driver.edit.selection = Selection::default();
    driver.edit.selection.select_clip(track, ClipId(10));
    let was = note_start(&session);
    let start = session.document().tracks[0].clips[0].start;
    assert_eq!(driver.edit.snap.nearest(start), start, "the clip is on it");

    let done = driver.run(&mut session, "clip.snap-to-grid", None).unwrap();
    assert!(done.status.is_some_and(|s| s.starts_with("1 note put on the 1/16")));
    assert_ne!(note_start(&session), was);
    assert_eq!(note_start(&session), PPQN / 2 + PPQN / 4);
    driver.run(&mut session, "clip.snap-to-grid", None);
    assert_eq!(note_start(&session), PPQN / 2 + PPQN / 4);
}

#[test]
fn with_no_note_selected_a_note_verb_is_for_the_whole_clip() {
    let (mut session, mut driver) = off_grid();
    let track = session.document().tracks[0].id;
    let pitch = |s: &Session| s.document().tracks[0].clips[0].notes[0].pitch;
    let was = pitch(&session);
    driver.edit.selection = Selection::default();
    let _ = driver.run(&mut session, "note.transpose", Some(Value::Number(5.0)));
    assert_eq!(pitch(&session), was, "nothing is selected");
    driver.edit.selection.select_clip(track, ClipId(10));
    driver.run(&mut session, "note.transpose", Some(Value::Number(5.0)));
    assert_eq!(pitch(&session), was + 5);
}

#[test]
fn changing_the_timelines_grid_does_not_change_what_q_does() {
    let quantized_with = |snap: &str| {
        let (mut session, mut driver) = off_grid();
        driver.run(
            &mut session,
            "edit.set-snap",
            Some(Value::Text(snap.into())),
        );
        driver.run(
            &mut session,
            "edit.set-quantize",
            Some(Value::Text("1/8".into())),
        );
        driver.run(&mut session, "note.quantize", None);
        note_start(&session)
    };
    assert_eq!(
        quantized_with("1 bar"),
        quantized_with("1/32"),
        "the grid is not the quantize"
    );
    assert_eq!(
        quantized_with("1 bar"),
        PPQN / 2,
        "and both rounded to the nearest eighth"
    );
}

#[test]
fn the_grid_cycles_both_ways() {
    let (mut session, mut driver) = off_grid();
    driver.run(
        &mut session,
        "edit.set-snap",
        Some(Value::Text("1/8".into())),
    );

    driver.run(&mut session, "edit.cycle-snap", None);
    assert_eq!(driver.edit.snap.label(), "1/16");
    driver.run(&mut session, "edit.cycle-snap-back", None);
    assert_eq!(
        driver.edit.snap.label(),
        "1/8",
        "straight back where it was"
    );
    driver.run(&mut session, "edit.cycle-snap-back", None);
    assert_eq!(driver.edit.snap.label(), "1/4");
}

#[test]
fn both_sizes_are_saved_and_come_back_separately() {
    // They are preferences, not project state — but they are *two* preferences,
    // and a save that folded them back together would undo the split on the
    // next launch.
    let (mut session, mut driver) = off_grid();
    driver.run(
        &mut session,
        "edit.set-snap",
        Some(Value::Text("1 bar".into())),
    );
    driver.run(
        &mut session,
        "edit.set-quantize",
        Some(Value::Text("1/32".into())),
    );

    assert_eq!(session.prefs().snap, MusicalTime(PPQN * 4));
    assert_eq!(session.prefs().quantize, MusicalTime(PPQN / 8));
    assert_eq!(
        driver.edit.snap.grid,
        session.prefs().snap,
        "the live grid agrees"
    );
    assert_eq!(
        driver.edit.notes.grid,
        session.prefs().quantize,
        "and so does the live grid of the notes"
    );
}

/// The clip begins a hair after beat 3, as one does that was recorded: from
/// where the take began. What is in it is on the song's grid all the same.
fn off_the_line() -> (Session, Driver) {
    let (mut session, mut driver) = off_grid();
    session.edit(ClipCommand::Move {
        track: TrackId(1),
        clip: ClipId(10),
        start: MusicalTime(PPQN * 2 + 130),
    });
    driver.run(
        &mut session,
        "edit.set-quantize",
        Some(Value::Text("1/4".into())),
    );
    (session, driver)
}

/// Where the clip and its first note are, in the song.
fn in_the_song(session: &Session) -> (i64, i64) {
    let c = &session.document().tracks[0].clips[0];
    (c.start.0, (c.start + c.notes[0].start).0)
}

#[test]
fn quantizing_is_to_the_lines_of_the_song_and_not_of_the_clip() {
    let (mut session, mut driver) = off_the_line();
    driver.run(&mut session, "note.quantize", None);
    assert_eq!(in_the_song(&session).1, PPQN * 3, "on a beat of the song");
}

#[test]
fn a_note_whose_line_is_before_its_clip_has_the_clip_begin_there() {
    let (mut session, mut driver) = off_the_line();
    session.edit(NoteCommand::Move {
        track: TrackId(1),
        clip: ClipId(10),
        note: NoteId(11),
        pitch: 60,
        start: MusicalTime(40),
    });
    session.edit(NoteCommand::Add {
        track: TrackId(1),
        clip: ClipId(10),
        note: NoteId(12),
        pitch: 62,
        start: MusicalTime(PPQN),
        len: MusicalTime(PPQN / 4),
        velocity: 1.0,
    });
    let end = session.document().tracks[0].clips[0].start.0 + PPQN * 8;
    driver.run(&mut session, "note.quantize", None);
    assert_eq!(
        in_the_song(&session),
        (PPQN * 2, PPQN * 2),
        "the clip goes with it"
    );
    let c = &session.document().tracks[0].clips[0];
    assert_eq!((c.start + c.len).0, end, "and ends where it did");
    let other = c.notes.iter().find(|n| n.id == NoteId(12)).unwrap();
    assert_eq!(
        (c.start + other.start).0,
        PPQN * 3 + 130,
        "one not selected stays"
    );
    session.undo();
    assert_eq!(in_the_song(&session).0, PPQN * 2 + 130, "one step back");

    // Up against another clip there is no room, and it stays in its own.
    session.edit(ClipCommand::AddMidi {
        track: TrackId(1),
        clip: ClipId(20),
        start: MusicalTime::ZERO,
        len: MusicalTime(PPQN * 2 + 130),
    });
    driver.run(&mut session, "note.quantize", None);
    assert_eq!(in_the_song(&session), (PPQN * 2 + 130, PPQN * 2 + 130));
}

#[test]
fn notes_are_pasted_on_a_line_of_the_song() {
    let (mut session, mut driver) = off_the_line();
    driver.edit.focus = Focus::Piano(PianoTarget {
        track: TrackId(1),
        clip: ClipId(10),
    });
    driver.run(&mut session, "edit.copy", None);
    driver.run(
        &mut session,
        "edit.set-quantize",
        Some(Value::Text("1/4".into())),
    );
    session.transport(TransientCommand::Locate {
        at: MusicalTime(PPQN * 5 + 300),
    });
    driver.run(&mut session, "edit.paste", None);
    let c = &session.document().tracks[0].clips[0];
    assert_eq!(c.notes.len(), 2);
    assert_eq!((c.start + c.notes[1].start).0, PPQN * 5);
}

fn say(session: &mut Session, driver: &mut Driver, id: &str, text: &str) {
    driver.run(session, id, Some(Value::Text(text.into())));
}

fn in_the_roll(driver: &mut Driver) {
    driver.edit.focus = Focus::Piano(PianoTarget {
        track: TrackId(1),
        clip: ClipId(10),
    });
}

#[test]
fn what_is_done_to_notes_goes_by_the_notes_grid_and_to_clips_by_the_timelines() {
    let (mut session, mut driver) = off_grid();
    say(&mut session, &mut driver, "edit.set-snap", "1 bar");
    say(&mut session, &mut driver, "edit.set-quantize", "1/32");
    let was = note_start(&session);
    driver.run(&mut session, "note.nudge-right", None);
    assert_eq!(note_start(&session), was + PPQN / 8, "a note by a 1/32");
    driver.run(&mut session, "note.lengthen", None);

    let clip = |s: &Session| s.document().tracks[0].clips[0].start.0;
    let was = clip(&session);
    driver.edit.selection.select_clip(TrackId(1), ClipId(10));
    driver.run(&mut session, "clip.nudge-right", None);
    assert_eq!(clip(&session), was + PPQN * 4, "a clip by a bar");

    // The playhead goes by the lines it is seen among.
    let playhead = |s: &Session| s.transient().playhead.0;
    let was = playhead(&session);
    driver.run(&mut session, "transport.nudge-playhead-right", None);
    assert_eq!(playhead(&session), was + PPQN * 4);
    in_the_roll(&mut driver);
    driver.run(&mut session, "transport.nudge-playhead-right", None);
    assert_eq!(playhead(&session), was + PPQN * 4 + PPQN / 8);
}

#[test]
fn each_grid_is_turned_on_and_off_by_itself_until_they_are_one() {
    let (mut session, mut driver) = off_grid();
    let on = |d: &Driver, s: &Session| {
        assert_eq!(d.edit.snap.on, s.prefs().snap_on);
        assert_eq!(d.edit.notes.on, s.prefs().notes_on());
        (d.edit.snap.on, d.edit.notes.on)
    };
    driver.run(&mut session, "edit.toggle-snap", None);
    assert_eq!(on(&driver, &session), (false, true));
    driver.run(&mut session, "edit.toggle-note-grid", None);
    driver.run(&mut session, "edit.toggle-snap", None);
    assert_eq!(on(&driver, &session), (true, false));

    say(&mut session, &mut driver, "edit.set-snap", "1/2");
    say(&mut session, &mut driver, "edit.set-quantize", "1/32t");
    assert_eq!(on(&driver, &session), (true, true), "a size chosen is one to go by");

    say(&mut session, &mut driver, "edit.link-grids", "notes");
    let sizes = |d: &Driver, s: &Session| {
        assert_eq!(d.edit.snap.grid, s.prefs().snap);
        assert_eq!(d.edit.notes.grid, s.prefs().quantize);
        (d.edit.snap.label(), d.edit.notes.label())
    };
    let both = |of: &str| (of.to_string(), of.to_string());
    assert_eq!(sizes(&driver, &session), both("1/32t"), "the named one's");
    driver.run(&mut session, "edit.cycle-snap", None);
    assert_eq!(sizes(&driver, &session), both("1/64t"));
    driver.run(&mut session, "edit.note-grid-dotted", None);
    assert_eq!(sizes(&driver, &session), both("1/64."));
    driver.run(&mut session, "edit.toggle-note-grid", None);
    assert_eq!(on(&driver, &session), (false, false));

    driver.run(&mut session, "edit.link-grids", None);
    say(&mut session, &mut driver, "edit.set-snap", "1/4");
    assert_eq!(sizes(&driver, &session), ("1/4".into(), "1/64.".into()));
}

#[test]
fn a_key_changes_the_grid_of_the_place_it_is_pressed_in() {
    use applause_edit::{Keymap, KeyChord};
    let (mut session, mut driver) = off_grid();
    say(&mut session, &mut driver, "edit.set-snap", "1/16");
    let keymap = Keymap::standard();
    let mut press = |driver: &mut Driver, chord: &str| {
        let chord: KeyChord = chord.parse().unwrap();
        let id = keymap.resolve(chord, driver.edit.focus, false).unwrap();
        driver.run(&mut session, id, None).unwrap();
        (driver.edit.snap.label(), driver.edit.notes.label())
    };
    let is = |timeline: &str, notes: &str| (timeline.to_string(), notes.to_string());
    assert_eq!(press(&mut driver, "g"), is("1/32", "1/16"));
    assert_eq!(press(&mut driver, "shift+g"), is("1/16", "1/16"));
    assert_eq!(press(&mut driver, "alt+g"), is("1/8", "1/16"));
    assert_eq!(press(&mut driver, "t"), is("1/8t", "1/16"));
    assert_eq!(press(&mut driver, "d"), is("1/8.", "1/16"));
    in_the_roll(&mut driver);
    assert_eq!(press(&mut driver, "g"), is("1/8.", "1/32"));
    assert_eq!(press(&mut driver, "t"), is("1/8.", "1/32t"));
    assert_eq!(press(&mut driver, "g"), is("1/8.", "1/64t"));
    assert_eq!(press(&mut driver, "g"), is("1/8.", "1/128t"));
    assert_eq!(press(&mut driver, "g"), is("1/8.", "1/128t"), "it stops at the end");
    assert_eq!(press(&mut driver, "shift+g"), is("1/8.", "1/64t"));
    press(&mut driver, "ctrl+g");
    assert!(driver.edit.snap.on && !driver.edit.notes.on);
}

#[test]
fn a_grid_that_follows_the_zoom_is_the_zooms_until_a_size_is_chosen() {
    let (mut session, mut driver) = off_grid();
    say(&mut session, &mut driver, "edit.set-quantize", "1/8");
    driver.run(&mut session, "edit.note-grid-follows-zoom", None);
    let zoom = |driver: &mut Driver, session: &Session, beat: f64| {
        for of in [GridOf::Timeline, GridOf::Notes] {
            driver.edit.follow_zoom(of, session.prefs(), beat / PPQN as f64);
        }
        (driver.edit.snap.label(), driver.edit.notes.label())
    };
    let is = |timeline: &str, notes: &str| (timeline.to_string(), notes.to_string());
    assert_eq!(zoom(&mut driver, &session, 640.0), is("1/16", "1/128"));
    assert_eq!(zoom(&mut driver, &session, 40.0), is("1/16", "1/8"));
    assert_eq!(session.prefs().quantize, MusicalTime(PPQN / 2), "none of it is saved");

    // Triplets go on following it.
    driver.run(&mut session, "edit.note-grid-triplet", None);
    assert_eq!(driver.edit.notes.label(), "1/8t", "at once");
    assert_eq!(zoom(&mut driver, &session, 160.0), is("1/16", "1/16t"));

    // Something else changing is not a change of the grid.
    driver.run(&mut session, "transport.toggle-metronome", None);
    assert_eq!(driver.edit.notes.label(), "1/16t");

    // Finer than what is seen, and from there on it is chosen.
    driver.run(&mut session, "edit.cycle-quantize", None);
    assert_eq!(zoom(&mut driver, &session, 40.0), is("1/16", "1/32t"));
    assert!(!session.prefs().quantize_follows);

    // Switched off again it goes back to the size there was.
    driver.run(&mut session, "edit.note-grid-follows-zoom", None);
    zoom(&mut driver, &session, 4.0);
    driver.run(&mut session, "edit.note-grid-follows-zoom", None);
    assert_eq!(driver.edit.notes.label(), "1/32t");
}

#[test]
fn a_project_is_opened_with_both_its_grids() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("grids.applause");
    let (mut session, mut driver) = off_grid();
    say(&mut session, &mut driver, "edit.set-snap", "1/2");
    say(&mut session, &mut driver, "edit.set-quantize", "1/64");
    driver.run(&mut session, "edit.toggle-note-grid", None);
    driver.run(&mut session, "project.save-as", Some(Value::Text(path.display().to_string())));

    let (mut session, mut driver) = off_grid();
    driver.run(&mut session, "project.open", Some(Value::Text(path.display().to_string())));
    assert_eq!(driver.edit.snap.label(), "1/2");
    assert_eq!(driver.edit.notes.label(), "1/64");
    assert!(driver.edit.snap.on && !driver.edit.notes.on);
}

#[test]
fn notes_are_shortened_and_divided_down_to_a_128th() {
    let (mut session, mut driver) = off_grid();
    let lens = |s: &Session| -> Vec<i64> {
        let notes = &s.document().tracks[0].clips[0].notes;
        notes.iter().map(|n| n.len.0).collect()
    };
    say(&mut session, &mut driver, "edit.set-quantize", "1/128");
    for _ in 0..40 {
        driver.run(&mut session, "note.shorten", None);
    }
    assert_eq!(lens(&session), [60], "one step is left");
    driver.run(&mut session, "note.lengthen", None);
    driver.run(&mut session, "note.divide-2", None);
    assert_eq!(lens(&session), [60, 60]);
    driver.run(&mut session, "note.divide-2", None);
    assert_eq!(lens(&session), [60, 60], "and no shorter");

    // On a coarser grid a short note is left as it is, not made longer.
    say(&mut session, &mut driver, "edit.set-quantize", "1/4");
    driver.run(&mut session, "note.shorten", None);
    assert_eq!(lens(&session), [60, 60]);
}
