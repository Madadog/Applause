//! **LFOs and macros, and what they move.** What they are is
//! [`applause_model::movers`].
//!
//! What a control is moved by is written on its lane, so one that has none gets one
//! here, and loses it again with the last thing that moved it if nothing was drawn
//! on it.

use applause_model::automation::{AutomationCommand, AutomationLane, AutomationTarget, Scale};
use applause_model::document::{Command, Document};
use applause_model::ids::{LaneId, MoverId, TrackId};
use applause_model::movers::{Lfo, Mover, MoverCommand, MoverKind};
use applause_model::track::Track;

/// How far an LFO moves a control that it was just given, and a macro.
const DEPTH: (f64, f64) = (0.25, 0.5);

/// A new LFO or macro, with the next name that is free. Nothing it is given to moves
/// until a macro is turned; an LFO is all there.
pub fn add(doc: &Document, id: MoverId, kind: MoverKind) -> Command {
    let (word, value) = match kind {
        MoverKind::Macro => ("Macro", 0.0),
        MoverKind::Lfo(_) => ("LFO", 1.0),
    };
    let taken = |name: &str| doc.movers().iter().any(|m| m.name == name);
    let mut names = (1..).map(|n| format!("{word} {n}"));
    let name = names.find(|n| !taken(n)).unwrap_or_default();
    MoverCommand::Add { id, name, kind, value }.into()
}

/// The LFO there is when one is asked for.
pub fn lfo() -> MoverKind {
    MoverKind::Lfo(Lfo::default())
}

/// How far `by` goes with a control it is given.
pub fn depth(kind: &MoverKind) -> f64 {
    match kind {
        MoverKind::Lfo(_) => DEPTH.0,
        MoverKind::Macro => DEPTH.1,
    }
}

/// Have `by` move `target` on `track`, on `lane` if it has none yet. `by` need not be
/// in the project: it may be added in the same breath.
pub fn give(
    doc: &Document,
    lane: LaneId,
    (track, target, scale): (TrackId, AutomationTarget, Option<Scale>),
    (by, kind): (MoverId, &MoverKind),
) -> Vec<Command> {
    let (mut cmds, lane) = match super::lanes::on(doc, track, target) {
        Some(lane) => (Vec::new(), lane),
        None => (super::lanes::add(doc, track, lane, target, scale), lane),
    };
    let depth = Some(depth(kind));
    cmds.push(AutomationCommand::SetMove { track, lane, by, depth }.into());
    cmds
}

/// Have `by` leave a lane alone. A lane that was only there for it goes too.
pub fn take(track: TrackId, lane: &AutomationLane, by: MoverId) -> Command {
    let only = lane.moves.iter().all(|m| m.by == by) && lane.curve.points().is_empty();
    let lane = lane.id;
    match only {
        true => AutomationCommand::RemoveLane { track, lane }.into(),
        false => AutomationCommand::SetMove { track, lane, by, depth: None }.into(),
    }
}

/// Take a mover away, with the lanes that were only there for it.
pub fn remove(doc: &Document, id: MoverId) -> Vec<Command> {
    let only = moved_by(doc, id).filter(|(t, l, _)| {
        matches!(take(t.id, l, id), Command::Automation(AutomationCommand::RemoveLane { .. }))
    });
    let mut cmds: Vec<Command> = only.map(|(t, l, _)| take(t.id, l, id)).collect();
    cmds.push(MoverCommand::Remove { id }.into());
    cmds
}

/// What `id` moves, and how far: in the order of the tracks, the master last.
pub fn moved_by(doc: &Document, id: MoverId) -> impl Iterator<Item = (&Track, &AutomationLane, f64)> {
    doc.strips().flat_map(move |t| {
        let lanes = t.lanes.iter();
        lanes.filter_map(move |l| {
            let m = l.moves.iter().find(|m| m.by == id)?;
            Some((t, l, m.depth))
        })
    })
}

/// Whether `by` could move `target`: nothing moves itself.
pub fn can(by: &Mover, target: AutomationTarget) -> bool {
    target != AutomationTarget::Mover { mover: by.id }
}
