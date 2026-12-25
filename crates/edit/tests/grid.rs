//! **The grid and the quantize size are two numbers**, and the whole of this
//! file is that they cannot be confused for one: changing the grid to arrange
//! coarsely must not change what `q` rounds a note to, and vice versa.

use applause_edit_shared as _;

use applause_edit::action::Value;
use applause_edit::{Driver, Selection};
use applause_model::clip::ClipCommand;
use applause_model::ids::{ClipId, NoteId, TrackId};
use applause_model::note::NoteCommand;
use applause_model::track::{TrackCommand, TrackKind};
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
fn quantizing_uses_the_quantize_size_and_not_the_drag_grid() {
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
fn changing_the_drag_grid_does_not_change_what_q_does() {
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
    // Five sizes behind one key means walking past the one you wanted costs
    // four more presses. `g` goes finer, `alt+g` goes back.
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
        driver.edit.quantize,
        session.prefs().quantize,
        "and so does the live quantize"
    );
}
