//! LFOs and macros are given controls to move, and take their lanes with them.

use applause_edit_shared as _;

use applause_edit::ops::movers;
use applause_model::automation::{AutomationCommand, AutomationTarget};
use applause_model::curve::Interp;
use applause_model::ids::{IdAlloc, LaneId, MoverId, TrackId};
use applause_model::movers::MoverKind;
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::{Document, History};
use applause_time::{MusicalTime, TempoMap};

const T: TrackId = TrackId(1);
const A: MoverId = MoverId(50);
const B: MoverId = MoverId(51);

fn run(h: &mut History, cmds: Vec<applause_model::document::Command>) {
    for cmd in cmds {
        let said = h.edit(cmd);
        assert!(!said.iter().any(|e| e.is_rejection()), "{said:?}");
    }
}

fn song() -> History {
    let mut h = History::new(Document::default());
    h.edit(TrackCommand::Add { id: T, kind: TrackKind::Midi, name: "t".into() });
    let add = movers::add(h.document(), A, movers::lfo());
    run(&mut h, vec![add]);
    let add = movers::add(h.document(), B, MoverKind::Macro);
    run(&mut h, vec![add]);
    h
}

fn give(h: &mut History, lane: u64, target: AutomationTarget, by: MoverId) {
    let kind = h.document().mover(by).unwrap().kind;
    let cmds = movers::give(h.document(), LaneId(lane), (T, target, None), (by, &kind));
    run(h, cmds);
}

#[test]
fn a_lane_comes_and_goes_with_what_moves_it_unless_something_is_drawn_on_it() {
    let mut h = song();
    let names: Vec<_> = h.document().movers().iter().map(|m| m.name.clone()).collect();
    assert_eq!(names, ["LFO 1", "Macro 1"]);
    give(&mut h, 10, AutomationTarget::TrackGain, A);
    give(&mut h, 11, AutomationTarget::TrackGain, B);
    give(&mut h, 12, AutomationTarget::TrackPan, A);
    let t = h.document().track(T).unwrap();
    assert_eq!(t.lanes.len(), 2, "one lane for both");
    assert_eq!(movers::moved_by(h.document(), A).count(), 2);

    let cmd = movers::take(T, &t.lanes[0], A);
    run(&mut h, vec![cmd]);
    assert_eq!(h.document().track(T).unwrap().lanes[0].moves.len(), 1);
    let at = MusicalTime::BEAT;
    let (interp, tension) = (Interp::Linear, 0.0);
    run(&mut h, vec![AutomationCommand::SetPoint { track: T, lane: LaneId(10), at, value: -3.0, interp, tension }.into()]);

    let cmds = [A, B].into_iter().flat_map(|id| movers::remove(h.document(), id)).collect();
    run(&mut h, cmds);
    let t = h.document().track(T).unwrap();
    let left: Vec<_> = t.lanes.iter().map(|l| (l.id, l.moves.len())).collect();
    assert_eq!(left, [(LaneId(10), 0)]);
    assert!(h.document().movers().is_empty());
}

#[test]
fn tracks_taken_to_another_project_stand_still_there() {
    let mut h = song();
    give(&mut h, 10, AutomationTarget::TrackGain, A);
    let here = TempoMap::default();
    let tracks = applause_edit::ops::tracks::from_elsewhere(h.document(), (&here, 48_000), &mut IdAlloc::default());
    assert!(tracks[0].lanes.is_empty());
}
