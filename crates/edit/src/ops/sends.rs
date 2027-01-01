//! A send pointed somewhere else.

use applause_model::automation::AutomationTarget;
use applause_model::document::{Command, Document};
use applause_model::ids::TrackId;
use applause_model::learn::LearnCommand;
use applause_model::routing::RoutingCommand;

/// The commands that have `track`'s send to `from` go to `to` instead: as loud,
/// from the same side of the fader, with its automation and the controllers
/// bound to it. Nothing if there is no such send, or there is one to `to`.
pub fn point_at(doc: &Document, track: TrackId, from: TrackId, to: TrackId) -> Vec<Command> {
    let Some(t) = doc.track(track) else {
        return Vec::new();
    };
    let Some(send) = t.sends.iter().find(|s| s.dest == from) else {
        return Vec::new();
    };
    if from == to || t.sends.iter().any(|s| s.dest == to) {
        return Vec::new();
    }
    let (was, target) = (
        AutomationTarget::SendLevel { dest: from },
        AutomationTarget::SendLevel { dest: to },
    );
    let (level_db, pre) = (send.level_db, send.pre);
    let mut cmds: Vec<Command> = vec![
        RoutingCommand::RemoveSend { id: track, dest: from }.into(),
        RoutingCommand::AddSend { id: track, dest: to, level_db, pre }.into(),
    ];
    for lane in t.lanes.iter().filter(|l| l.target == was) {
        let mut lane = lane.clone();
        lane.target = target;
        cmds.extend(super::plugins::lay(&lane, track));
    }
    for b in doc.cc_bindings.iter().filter(|b| b.track == track && b.target == was) {
        let (cc, min, max) = (b.cc, b.min, b.max);
        cmds.push(LearnCommand::SetCcBinding { cc, track, target, min, max }.into());
    }
    cmds
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::automation::AutomationCommand;
    use applause_model::document::Event;
    use applause_model::ids::LaneId;
    use applause_model::track::{TrackCommand, TrackKind};

    #[test]
    fn its_level_its_place_and_its_lane_go_with_it() {
        let mut d = Document::default();
        let id = TrackId;
        for n in 1..=3 {
            d.apply(TrackCommand::Add { id: id(n), kind: TrackKind::Audio, name: "t".into() });
        }
        d.apply(RoutingCommand::AddSend { id: id(1), dest: id(2), level_db: -9.0, pre: true });
        let target = AutomationTarget::SendLevel { dest: id(2) };
        let lane = LaneId(7);
        d.apply(AutomationCommand::AddLane { track: id(1), lane, target, default: -9.0, scale: None });
        for cmd in point_at(&d, id(1), id(2), id(3)) {
            assert!(!d.apply(cmd).iter().any(Event::is_rejection));
        }
        let t = d.track(id(1)).unwrap();
        let sends: Vec<_> = t.sends.iter().map(|s| (s.dest, s.level_db, s.pre)).collect();
        assert_eq!(sends, [(id(3), -9.0, true)]);
        let lanes: Vec<_> = t.lanes.iter().map(|l| (l.id, l.target)).collect();
        assert_eq!(lanes, [(lane, AutomationTarget::SendLevel { dest: id(3) })]);
        assert!(point_at(&d, id(1), id(2), id(3)).is_empty());
    }
}
