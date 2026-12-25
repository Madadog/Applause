//! **The two things about the loop that are not in the document**, driven
//! through a real session.
//!
//! The region itself is the document's and is tested where the sound is, in
//! `applause-session`. What is tested here is the *cursor's* half: that the
//! toggle comes back to the loop you had rather than a new one, and that the
//! automatic mode follows the selection without filling the undo stack.

use applause_edit_shared as _;

use applause_edit::action::{Edit, Outcome};
use applause_edit::{Driver, Selection};
use applause_model::clip::ClipCommand;
use applause_model::ids::{ClipId, TrackId};
use applause_model::track::{TrackCommand, TrackKind};
use applause_session::{Config, Session};
use applause_time::{MusicalTime, PPQN};

fn beat(n: i64) -> MusicalTime {
    MusicalTime(n * PPQN)
}

/// One track with two clips a long way apart, so "the selection" is a region
/// with an unambiguous extent and the two selections cannot be confused.
fn two_clips() -> (Session, Driver) {
    let mut session = Session::new(Config::default());
    session.edit(TrackCommand::Add {
        id: TrackId(1),
        kind: TrackKind::Midi,
        name: "keys".into(),
    });
    session.edit(ClipCommand::AddMidi {
        track: TrackId(1),
        clip: ClipId(10),
        start: beat(0),
        len: beat(4),
    });
    session.edit(ClipCommand::AddMidi {
        track: TrackId(1),
        clip: ClipId(11),
        start: beat(16),
        len: beat(4),
    });
    (session, Driver::new())
}

fn select(session: &mut Session, driver: &mut Driver, clip: ClipId) {
    let mut sel = Selection::default();
    sel.select_clip(TrackId(1), clip);
    driver.apply(session, Outcome::edit(Edit::Selection(sel)));
}

#[test]
fn toggling_the_loop_off_and_on_returns_to_the_same_region() {
    // "Off, then on" brings back the same loop rather than re-deriving one from
    // whatever is selected *now*: the button is for comparing two versions of
    // a passage, which it cannot do if the passage moves.
    let (mut session, mut driver) = two_clips();
    select(&mut session, &mut driver, ClipId(11));
    driver.run(&mut session, "transport.toggle-loop", None);
    let set = session.document().loop_region;
    assert_eq!(set, Some((beat(16), beat(20))), "the second clip's extent");

    // Move the selection somewhere else entirely, then off and on again.
    select(&mut session, &mut driver, ClipId(10));
    driver.run(&mut session, "transport.toggle-loop", None);
    assert_eq!(session.document().loop_region, None, "off");
    driver.run(&mut session, "transport.toggle-loop", None);
    assert_eq!(
        session.document().loop_region,
        set,
        "and back to the loop it had"
    );
}

#[test]
fn the_automatic_region_follows_the_selection() {
    let (mut session, mut driver) = two_clips();
    driver.run(&mut session, "transport.toggle-auto-loop", None);
    assert!(driver.edit.looping.auto);

    select(&mut session, &mut driver, ClipId(10));
    assert_eq!(session.document().loop_region, Some((beat(0), beat(4))));
    select(&mut session, &mut driver, ClipId(11));
    assert_eq!(
        session.document().loop_region,
        Some((beat(16), beat(20))),
        "the loop went where the selection did"
    );
}

#[test]
fn following_the_selection_costs_no_undo_entries() {
    // The reason it is a continuation and not an edit. A click is not something
    // the user did *to the project*, and an undo stack that gains an entry per
    // click is one you cannot use to get back to before the last real change.
    let (mut session, mut driver) = two_clips();
    // Turning the mode on sets a region, and that *is* an entry — it is a thing
    // the user asked for. Everything after it folds into that one.
    driver.run(&mut session, "transport.toggle-auto-loop", None);
    for _ in 0..8 {
        select(&mut session, &mut driver, ClipId(10));
        select(&mut session, &mut driver, ClipId(11));
    }

    session.undo(); // the whole automatic-loop entry, sixteen follows included
    session.undo(); // and now the edit before it
    assert!(
        session
            .document()
            .track(TrackId(1))
            .is_some_and(|t| t.clips.len() == 1),
        "two undos should reach past sixteen selections to the second clip"
    );
}

#[test]
fn moving_the_loop_by_hand_turns_the_automatic_mode_off() {
    // "Manual changes untoggle it" — the rule that keeps the mode from fighting
    // the user. Stated once, in `manual()`, and carried by every loop verb.
    let (mut session, mut driver) = two_clips();
    driver.run(&mut session, "transport.toggle-auto-loop", None);
    select(&mut session, &mut driver, ClipId(10));
    assert!(driver.edit.looping.auto);

    driver.run(&mut session, "transport.loop-selection", None);
    assert!(
        !driver.edit.looping.auto,
        "setting the loop by hand took the mode off"
    );

    // And the mode really is off: the loop no longer chases the selection.
    let before = session.document().loop_region;
    select(&mut session, &mut driver, ClipId(11));
    assert_eq!(
        session.document().loop_region,
        before,
        "it stayed where it was put"
    );
}

#[test]
fn the_stash_survives_an_undo_of_the_region() {
    // The stash is kept by `EditState::prune`, which runs after every change to
    // the document whichever direction it came from — so an undo is one of the
    // things it sees, and the region it undid *back to* is what comes back.
    let (mut session, mut driver) = two_clips();
    select(&mut session, &mut driver, ClipId(10));
    driver.run(&mut session, "transport.toggle-loop", None);
    assert_eq!(driver.edit.looping.stash, Some((beat(0), beat(4))));

    driver.run(&mut session, "transport.clear-loop", None);
    session.undo();
    driver.edit.prune(session.document());
    assert_eq!(driver.edit.looping.stash, Some((beat(0), beat(4))));
}
