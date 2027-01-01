//! **How wide a track's stereo is, and the shelves at the end of a channel**,
//! in the document: what may be set, what an
//! older project has, and that a scene keeps it.

use applause_model::document::{Document, Event};
use applause_model::ids::TrackId;
use applause_model::routing::RoutingCommand;
use applause_model::track::{Shelf, TrackCommand, TrackKind};

const T: TrackId = TrackId(1);

fn song() -> Document {
    let mut d = Document::default();
    d.apply(TrackCommand::Add {
        id: T,
        kind: TrackKind::Audio,
        name: "Keys".into(),
    });
    d
}

fn width(d: &Document) -> f32 {
    d.track(T).unwrap().width
}

#[test]
fn only_a_width_there_is_can_be_set() {
    let mut d = song();
    assert_eq!(width(&d), 1.0);
    for bad in [-0.1, 2.1, f32::NAN] {
        let said = d.apply(TrackCommand::SetWidth { id: T, width: bad });
        assert!(matches!(said.as_slice(), [Event::Rejected { .. }]), "{bad}");
    }
    d.apply(TrackCommand::SetWidth { id: T, width: 0.0 });
    assert_eq!(width(&d), 0.0);
}

#[test]
fn a_project_that_says_no_width_has_the_one_that_changes_nothing() {
    let mut d = song();
    let plain = serde_json::to_string(&d).unwrap();
    assert!(!plain.contains("\"width\""), "nothing to say is not said");
    assert_eq!(serde_json::from_str::<Document>(&plain).unwrap(), d);
    d.apply(TrackCommand::SetWidth { id: T, width: 0.5 });
    let said = serde_json::to_string(&d).unwrap();
    assert_eq!(width(&serde_json::from_str(&said).unwrap()), 0.5);
}

#[test]
fn a_scene_brings_the_width_back() {
    let mut d = song();
    d.apply(TrackCommand::SetWidth { id: T, width: 0.5 });
    d.apply(RoutingCommand::SaveScene { name: "narrow".into() });
    d.apply(TrackCommand::SetWidth { id: T, width: 2.0 });
    d.apply(RoutingCommand::RecallScene { index: 0 });
    assert_eq!(width(&d), 0.5);
}

#[test]
fn the_shelves_of_a_track_and_of_the_master_are_kept() {
    let mut d = song();
    let set = |id, db| TrackCommand::SetShelf { id, shelf: Shelf::High, db };
    assert!(!serde_json::to_string(&d).unwrap().contains("shelves"));
    for id in [T, TrackId::MASTER] {
        let said = d.apply(set(id, 12.5));
        assert!(matches!(said.as_slice(), [Event::Rejected { .. }]), "{said:?}");
        d.apply(set(id, 7.5));
        assert_eq!(d.track(id).unwrap().shelves.high_db, 7.5);
    }
    let said = serde_json::to_string(&d).unwrap();
    assert_eq!(serde_json::from_str::<Document>(&said).unwrap(), d);
}

#[test]
fn a_shelfs_frequency_is_its_own_and_older_files_have_the_usual_ones() {
    let mut d = song();
    let set = |shelf, hz| TrackCommand::SetShelfFrequency { id: T, shelf, hz };
    for (shelf, hz) in [(Shelf::Low, 2_100.0), (Shelf::High, 400.0)] {
        let said = d.apply(set(shelf, hz));
        assert!(matches!(said.as_slice(), [Event::Rejected { .. }]), "{said:?}");
    }
    // Kept also while the gain is nothing.
    d.apply(set(Shelf::High, 2_500.0));
    let s = d.track(T).unwrap().shelves;
    assert_eq!((s.low_hz, s.high_hz, s.is_flat()), (150.0, 2_500.0, true));
    let said = serde_json::to_string(&d).unwrap();
    assert_eq!(serde_json::from_str::<Document>(&said).unwrap(), d);
    let old: applause_model::track::Shelves =
        serde_json::from_str(r#"{"low_db":3.0,"high_db":0.0}"#).unwrap();
    assert_eq!((old.low_db, old.low_hz, old.high_hz), (3.0, 150.0, 6_000.0));
}

#[test]
fn a_scene_brings_the_shelves_back() {
    let mut d = song();
    let set = |db| TrackCommand::SetShelf { id: T, shelf: Shelf::Low, db };
    d.apply(set(-4.0));
    let at = |hz| TrackCommand::SetShelfFrequency { id: T, shelf: Shelf::Low, hz };
    d.apply(at(90.0));
    d.apply(RoutingCommand::SaveScene { name: "thin".into() });
    d.apply(set(6.0));
    d.apply(at(900.0));
    d.apply(RoutingCommand::RecallScene { index: 0 });
    let s = d.track(T).unwrap().shelves;
    assert_eq!((s.low_db, s.low_hz), (-4.0, 90.0));
}
