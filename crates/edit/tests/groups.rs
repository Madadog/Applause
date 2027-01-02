//! **Tracks are grouped on a bus, and folded away under it.**

use applause_edit_shared as _;

use applause_edit::action::{Edit, Outcome};
use applause_edit::{Driver, Selection};
use applause_model::ids::TrackId;
use applause_model::routing::{Route, RoutingCommand};
use applause_model::track::{TrackCommand, TrackKind};
use applause_session::{Config, Session};

/// Five audio tracks, `a` to `e`.
fn desk() -> (Session, Driver, Vec<TrackId>) {
    let mut s = Session::new(Config::default());
    let ids: Vec<TrackId> = (900..905).map(TrackId).collect();
    for (id, name) in ids.iter().zip(["a", "b", "c", "d", "e"]) {
        s.edit(TrackCommand::Add { id: *id, kind: TrackKind::Audio, name: name.into() });
    }
    (s, Driver::new(), ids)
}

fn select(s: &mut Session, d: &mut Driver, ids: &[TrackId]) {
    let mut sel = Selection::new();
    ids.iter().for_each(|id| sel.add_track(*id));
    let edits = vec![Edit::Selection(sel)];
    d.apply(s, Outcome { edits, ..Outcome::nothing() });
}

fn run(s: &mut Session, d: &mut Driver, id: &str) {
    let done = d.run(s, id, None).unwrap();
    assert_eq!(done.unavailable, Vec::<String>::new(), "{id}");
}

fn names(s: &Session) -> Vec<&str> {
    s.document().tracks.iter().map(|t| t.name.as_str()).collect()
}

fn route(s: &Session, id: TrackId) -> Route {
    s.document().track(id).unwrap().route
}

#[test]
fn a_group_is_a_bus_above_its_tracks_and_as_loud() {
    let (mut s, mut d, ids) = desk();
    select(&mut s, &mut d, &[ids[1], ids[3]]);
    run(&mut s, &mut d, "track.group-selected");
    assert_eq!(names(&s), ["a", "Group 1", "b", "d", "c", "e"]);
    let bus = s.document().tracks.iter().nth(1).unwrap().clone();
    assert_eq!(d.edit.selection.track(), Some(bus.id));
    assert_eq!((route(&s, ids[1]), route(&s, ids[3])), (Route::Track(bus.id), Route::Track(bus.id)));
    assert_eq!((route(&s, ids[2]), bus.route), (Route::Master, Route::Master));
    // The pan law takes 3 dB off what is in the middle.
    assert_eq!(s.document().master.pan_law, applause_model::routing::PanLaw::Minus3dB);
    assert!((bus.input_trim_db - 3.0103).abs() < 1e-3, "{}", bus.input_trim_db);

    // A group in a group: only the inner bus plays into the outer one.
    select(&mut s, &mut d, &[bus.id, ids[1], ids[3], ids[2]]);
    run(&mut s, &mut d, "track.group-selected");
    assert_eq!(names(&s), ["a", "Group 2", "Group 1", "b", "d", "c", "e"]);
    let outer = s.document().tracks.iter().nth(1).unwrap().id;
    assert_eq!((route(&s, bus.id), route(&s, ids[2])), (Route::Track(outer), Route::Track(outer)));
    assert_eq!(route(&s, ids[1]), Route::Track(bus.id));

    // The inner one alone goes, then both at once, each in one step.
    select(&mut s, &mut d, &[bus.id]);
    run(&mut s, &mut d, "track.ungroup-selected");
    assert_eq!(names(&s), ["a", "Group 2", "b", "d", "c", "e"]);
    assert_eq!(route(&s, ids[1]), Route::Track(outer));
    s.undo();
    select(&mut s, &mut d, &[bus.id, outer]);
    run(&mut s, &mut d, "track.ungroup-selected");
    assert_eq!(names(&s), ["a", "b", "d", "c", "e"]);
    assert!(ids.iter().all(|id| route(&s, *id) == Route::Master));
}

#[test]
fn a_folded_group_moves_and_is_stepped_over_as_one_track() {
    let (mut s, mut d, ids) = desk();
    select(&mut s, &mut d, &[ids[1], ids[2]]);
    run(&mut s, &mut d, "track.group-selected");
    let bus = d.edit.selection.track().unwrap();
    let steps = s.revision();

    // From one of its tracks, and that is not left selected out of sight.
    select(&mut s, &mut d, &[ids[2]]);
    run(&mut s, &mut d, "track.toggle-fold-selected");
    assert!(s.prefs().folded.contains(&bus));
    assert_eq!(s.revision(), steps, "to fold is not to edit");
    assert_eq!(d.edit.selection.track(), Some(bus));

    run(&mut s, &mut d, "track.select-next");
    assert_eq!(d.edit.selection.track(), Some(ids[3]), "past the two in the group");
    run(&mut s, &mut d, "track.select-previous");
    run(&mut s, &mut d, "track.move-down-selected");
    assert_eq!(names(&s), ["a", "d", "Group 1", "b", "c", "e"]);
    run(&mut s, &mut d, "track.move-down-selected");
    assert_eq!(names(&s), ["a", "d", "e", "Group 1", "b", "c"]);
    let done = d.run(&mut s, "track.move-down-selected", None).unwrap();
    assert!(!done.unavailable.is_empty() || done.status.is_some(), "it is at the bottom");

    // Nothing plays into it any more, and its tracks are to be seen again.
    for id in [ids[1], ids[2]] {
        s.edit(RoutingCommand::SetRoute { id, route: Route::Master });
    }
    assert!(s.document().tucked(&s.prefs().folded).is_empty());
}

#[test]
fn a_group_of_one_kind_is_called_that() {
    let (mut s, mut d, ids) = desk();
    for (id, name) in ids.iter().zip(["Kick", "Snare", "Gtr", "Hat", "Toms"]) {
        s.edit(TrackCommand::Rename { id: *id, name: name.into() });
    }
    for (these, name) in [([0, 1], "Drums"), ([1, 2], "Group 1"), ([3, 4], "Group 2")] {
        select(&mut s, &mut d, &these.map(|n| ids[n]));
        run(&mut s, &mut d, "track.group-selected");
        let bus = d.edit.selection.track().unwrap();
        assert_eq!(s.document().track(bus).unwrap().name, name);
    }
}
