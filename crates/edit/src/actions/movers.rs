//! **`modulation.*`** — LFOs and macros for the whole project.
//!
//! Giving one a control to move is a gesture on that control, and so the frontend's.

use applause_model::automation::AutomationCommand;
use applause_model::command::Category;
use applause_model::movers::{MoverCommand, MoverKind};

use crate::action::{Action, Ctx, Outcome, Registry};
use crate::ops::movers;

pub fn install(r: &mut Registry) {
    let a = Category::Automation;
    r.extend([
        Action::new("modulation.add-lfo", "Add LFO", a, |c| add(c, movers::lfo())),
        Action::new("modulation.add-macro", "Add Macro Knob", a, |c| add(c, MoverKind::Macro)),
        Action::new("modulation.remove-all", "Remove All LFOs and Macros", a, |c| {
            let lanes = c.doc.strips().flat_map(|t| t.lanes.iter().map(move |l| (t.id, l)));
            let only = lanes.filter(|(_, l)| !l.moves.is_empty() && l.curve.points().is_empty());
            let lanes = only.map(|(track, l)| AutomationCommand::RemoveLane { track, lane: l.id }.into());
            let movers = c.doc.movers().iter().map(|m| MoverCommand::Remove { id: m.id }.into());
            Outcome::commands(lanes.chain(movers).collect())
        })
        .needs(|c| !c.doc.movers().is_empty(), "There are none"),
    ]);
}

fn add(c: &mut Ctx, kind: MoverKind) -> Outcome {
    let id = c.ids.mover();
    Outcome::command(movers::add(c.doc, id, kind))
}
