//! **What moves controls by itself, for the whole project**: LFOs, and macro knobs.
//!
//! A [`Mover`] gives one value at every moment of the song. What it moves are
//! automation lanes: a lane that has a [`Move`] reads its curve (or, with no
//! points, its control) *and* what each mover adds to that, as a part of the
//! control's travel. So anything that can be automated can be moved, by several
//! movers at once, and a hand on the control moves what it swings around.
//!
//! Each has one number of its own, [`Mover::value`]: where a macro's knob is, and
//! how much of an LFO there is. It can be automated and learnt as
//! [`AutomationTarget::Mover`] on the master channel, and that lane can have moves
//! too: a macro on the value of an LFO is how deep the LFO goes everywhere.
//!
//! They are kept on the master's [`Track`](crate::track::Track), the one strip a
//! project has for itself. An LFO is a function of where the song is and of nothing
//! else, so that a bounce is what was heard.

use serde::{Deserialize, Serialize};

use applause_time::MusicalTime;

use crate::automation::{AutomationEvent, AutomationTarget};
use crate::command::Commands;
use crate::document::{reject, Document, Event};
use crate::ids::{MoverId, TrackId};

/// The slowest and the fastest an LFO goes, in turns a second.
pub const HZ: (f64, f64) = (0.01, 20.0);

/// The shortest and the longest turn that is counted in beats.
pub const TURN: (MusicalTime, MusicalTime) = (MusicalTime(MusicalTime::BEAT.0 / 16), MusicalTime(MusicalTime::BEAT.0 * 256));

/// Something that moves controls.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Mover {
    pub id: MoverId,
    pub name: String,
    /// Where a macro's knob is; how much of an LFO there is. 0 to 1.
    pub value: f64,
    pub kind: MoverKind,
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum MoverKind {
    /// A knob, which is where it is put.
    Macro,
    Lfo(Lfo),
}

/// A shape that goes round and round.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Lfo {
    pub shape: LfoShape,
    pub turn: Turn,
    /// How far into its turn it is where the song begins, 0 to 1.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub phase: f64,
    /// Whether it only goes up from where the control is, and not to both sides.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub one_way: bool,
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

/// How long a turn of an LFO takes.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum Turn {
    /// This much of the song, whatever its tempo.
    Beats(MusicalTime),
    /// This many turns in a second.
    Hz(f64),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum LfoShape {
    #[default]
    Sine,
    Triangle,
    /// Slowly up, and down at once.
    Up,
    /// Down slowly, and up at once.
    Down,
    Square,
    /// Another level for every turn.
    Steps,
    /// From each of those levels to the next by and by.
    Drift,
}

impl LfoShape {
    pub const ALL: [LfoShape; 7] = [
        LfoShape::Sine,
        LfoShape::Triangle,
        LfoShape::Up,
        LfoShape::Down,
        LfoShape::Square,
        LfoShape::Steps,
        LfoShape::Drift,
    ];

    pub fn name(self) -> &'static str {
        match self {
            LfoShape::Sine => "Sine",
            LfoShape::Triangle => "Triangle",
            LfoShape::Up => "Ramp up",
            LfoShape::Down => "Ramp down",
            LfoShape::Square => "Square",
            LfoShape::Steps => "Random steps",
            LfoShape::Drift => "Random drift",
        }
    }

    /// What it is `turns` after it began, -1 to 1. `seed` tells one LFO's random
    /// levels from another's.
    pub fn at(self, turns: f64, seed: u64) -> f64 {
        let (whole, u) = (turns.floor(), turns - turns.floor());
        let level = |n: f64| random(seed, n as i64);
        match self {
            LfoShape::Sine => (std::f64::consts::TAU * u).sin(),
            LfoShape::Triangle => match u {
                u if u < 0.25 => 4.0 * u,
                u if u < 0.75 => 2.0 - 4.0 * u,
                u => 4.0 * u - 4.0,
            },
            LfoShape::Up => 2.0 * u - 1.0,
            LfoShape::Down => 1.0 - 2.0 * u,
            LfoShape::Square => match u < 0.5 {
                true => 1.0,
                false => -1.0,
            },
            LfoShape::Steps => level(whole),
            LfoShape::Drift => {
                let bend = 0.5 - 0.5 * (std::f64::consts::PI * u).cos();
                let from = level(whole);
                from + (level(whole + 1.0) - from) * bend
            }
        }
    }

    /// Where in a turn it has corners that a straight line has to have an end at.
    pub fn corners(self) -> &'static [f64] {
        match self {
            LfoShape::Triangle => &[0.25, 0.75],
            LfoShape::Square => &[0.0, 0.5],
            LfoShape::Up | LfoShape::Down | LfoShape::Steps => &[0.0],
            LfoShape::Sine | LfoShape::Drift => &[],
        }
    }

    /// Whether it is bent between its corners, and has to be cut into pieces.
    pub fn is_bent(self) -> bool {
        matches!(self, LfoShape::Sine | LfoShape::Drift)
    }

    /// Whether it jumps at its corners.
    pub fn jumps(self) -> bool {
        !self.is_bent() && self != LfoShape::Triangle
    }
}

/// A level from -1 to 1 that is always the same for the same two numbers.
fn random(seed: u64, n: i64) -> f64 {
    let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (n as u64).wrapping_mul(0xD1B5_4A32_D192_ED03);
    x = (x ^ (x >> 32)).wrapping_mul(0xD6E8_FEB8_6659_FD93);
    x = (x ^ (x >> 32)).wrapping_mul(0xD6E8_FEB8_6659_FD93);
    (x ^ (x >> 32)) as u32 as f64 / f64::from(u32::MAX) * 2.0 - 1.0
}

impl Default for Lfo {
    /// A sine of a bar of four.
    fn default() -> Self {
        Self {
            shape: LfoShape::Sine,
            turn: Turn::Beats(MusicalTime::BEAT * 4),
            phase: 0.0,
            one_way: false,
        }
    }
}

impl Lfo {
    /// What it is `turns` after the song began, before its amount: -1 to 1, or 0
    /// to 1 if it goes one way.
    pub fn at(&self, turns: f64, seed: u64) -> f64 {
        let v = self.shape.at(turns + self.phase, seed);
        match self.one_way {
            true => 0.5 + 0.5 * v,
            false => v,
        }
    }

    /// The same with every number in its range.
    fn sane(mut self) -> Self {
        self.phase = match self.phase.is_finite() {
            true => self.phase.rem_euclid(1.0),
            false => 0.0,
        };
        self.turn = match self.turn {
            Turn::Beats(len) => Turn::Beats(len.clamp(TURN.0, TURN.1)),
            Turn::Hz(hz) if hz.is_finite() => Turn::Hz(hz.clamp(HZ.0, HZ.1)),
            Turn::Hz(_) => Turn::Hz(1.0),
        };
        self
    }
}

/// What a mover does to one lane.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Move {
    pub by: MoverId,
    /// How much of the control's whole travel the mover is at its most. Less than
    /// nothing goes the other way.
    pub depth: f64,
}

/// Editing the movers.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize, Commands)]
#[commands(domain = "movers", category = Automation)]
pub enum MoverCommand {
    #[cmd(title = "Add a Mover")]
    Add {
        id: MoverId,
        name: String,
        kind: MoverKind,
        value: f64,
    },
    /// Take it away, and with it what it does to any lane.
    #[cmd(title = "Remove a Mover")]
    Remove { id: MoverId },
    #[cmd(title = "Rename a Mover")]
    Rename { id: MoverId, name: String },
    #[cmd(title = "Turn a Macro")]
    SetValue { id: MoverId, value: f64 },
    #[cmd(title = "Set Up an LFO")]
    SetKind { id: MoverId, kind: MoverKind },
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum MoverEvent {
    /// There is this one at `index`, in place of the one with its id if there was.
    Put { index: usize, mover: Mover },
    Removed { id: MoverId },
}

impl Document {
    /// The LFOs and macros, in their order.
    pub fn movers(&self) -> &[Mover] {
        &self.master.strip.movers
    }

    pub fn mover(&self, id: MoverId) -> Option<&Mover> {
        self.movers().iter().find(|m| m.id == id)
    }

    pub(crate) fn apply_mover(&mut self, cmd: MoverCommand) -> Vec<Event> {
        use MoverCommand as C;
        let sane = |kind| match kind {
            MoverKind::Macro => MoverKind::Macro,
            MoverKind::Lfo(lfo) => MoverKind::Lfo(lfo.sane()),
        };
        let (id, next) = match cmd {
            C::Add { id, name, kind, value } => {
                if self.mover(id).is_some() {
                    return reject(format!("there is a mover {id} already"));
                }
                if !value.is_finite() {
                    return reject(format!("a mover's value must be finite, got {value}"));
                }
                let (kind, value) = (sane(kind), value.clamp(0.0, 1.0));
                (id, Some(Mover { id, name, value, kind }))
            }
            C::Remove { id } => {
                if self.mover(id).is_none() {
                    return reject(format!("no such mover {id}"));
                }
                let mut out = self.drop_mover(id);
                let ev = MoverEvent::Removed { id };
                self.fold_mover(&ev);
                out.push(ev.into());
                return out;
            }
            C::Rename { id, name } => (id, self.mover(id).map(|m| Mover { name, ..m.clone() })),
            C::SetValue { id, value } => {
                if !value.is_finite() {
                    return reject(format!("a mover's value must be finite, got {value}"));
                }
                let value = value.clamp(0.0, 1.0);
                (id, self.mover(id).map(|m| Mover { value, ..m.clone() }))
            }
            C::SetKind { id, kind } => {
                (id, self.mover(id).map(|m| Mover { kind: sane(kind), ..m.clone() }))
            }
        };
        let Some(mover) = next else {
            return reject(format!("no such mover {id}"));
        };
        let at = self.movers().iter().position(|m| m.id == id);
        let index = at.unwrap_or(self.movers().len());
        let ev = MoverEvent::Put { index, mover };
        self.fold_mover(&ev);
        vec![ev.into()]
    }

    pub(crate) fn fold_mover(&mut self, ev: &MoverEvent) {
        let movers = &mut self.master.strip.movers;
        match ev {
            MoverEvent::Put { index, mover } => {
                match movers.iter_mut().find(|m| m.id == mover.id) {
                    Some(m) => m.clone_from(mover),
                    None => movers.insert((*index).min(movers.len()), mover.clone()),
                }
            }
            MoverEvent::Removed { id } => movers.retain(|m| m.id != *id),
        }
    }

    /// Take away what names the mover `id`: what it does to every lane, its own
    /// lane, and the knob that was learnt for it.
    fn drop_mover(&mut self, id: MoverId) -> Vec<Event> {
        let target = AutomationTarget::Mover { mover: id };
        let mut out = Vec::new();
        for t in self.strips_mut() {
            let track = t.id;
            for lane in t.lanes.iter().filter(|l| l.target == target).map(|l| l.id).collect::<Vec<_>>() {
                t.lanes.retain(|l| l.id != lane);
                out.push(AutomationEvent::LaneRemoved { track, lane }.into());
            }
            if t.lanes.iter().any(|l| l.moves.iter().any(|m| m.by == id)) {
                for l in t.lanes.iter_mut().filter(|l| l.moves.iter().any(|m| m.by == id)) {
                    l.moves.retain(|m| m.by != id);
                    let (lane, by) = (l.id, id);
                    out.push(AutomationEvent::MoveChanged { track, lane, by, depth: None }.into());
                }
            }
            for l in t.versions.iter_mut().flat_map(|v| v.lanes.iter_mut()) {
                if l.moves.iter().any(|m| m.by == id) {
                    l.moves.retain(|m| m.by != id);
                }
            }
        }
        for b in self.cc_bindings.iter().filter(|b| b.target == target) {
            out.push(crate::learn::LearnEvent::CcBindingCleared { cc: b.cc }.into());
        }
        self.cc_bindings.retain(|b| b.target != target);
        out
    }
}

// ---------------------------------------------------------------------------
// diff support
// ---------------------------------------------------------------------------

use crate::diff::emit;

pub(crate) fn diff_movers(events: &mut Vec<Event>, work: &mut Document, new: &Document) {
    debug_assert!(new.tracks.iter().all(|t| t.movers.is_empty() && !TrackId::is_master(t.id)));
    if work.movers() == new.movers() {
        return;
    }
    let ids = |d: &Document| d.movers().iter().map(|m| m.id).collect::<Vec<_>>();
    // In another order, or with others: from the beginning.
    if ids(work) != ids(new) {
        for id in ids(work) {
            emit(events, work, MoverEvent::Removed { id }.into());
        }
    }
    for (index, mover) in new.movers().iter().enumerate() {
        if work.movers().get(index) != Some(mover) {
            let mover = mover.clone();
            emit(events, work, MoverEvent::Put { index, mover }.into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::automation::AutomationCommand;
    use crate::diff::diff;
    use crate::ids::LaneId;
    use crate::learn::LearnCommand;
    use crate::track::{TrackCommand, TrackKind};

    fn song() -> Document {
        let mut d = Document::default();
        let id = TrackId(1);
        d.apply(TrackCommand::Add { id, kind: TrackKind::Midi, name: "t".into() });
        let (lane, target) = (LaneId(10), AutomationTarget::TrackGain);
        d.apply(AutomationCommand::AddLane { track: id, lane, target, default: 0.0, scale: None });
        let kind = MoverKind::Lfo(Lfo::default());
        for (id, name, kind) in [(5, "Macro 1", MoverKind::Macro), (6, "LFO 1", kind)] {
            let evs = d.apply(MoverCommand::Add { id: MoverId(id), name: name.into(), kind, value: 0.5 });
            assert!(!evs[0].is_rejection(), "{evs:?}");
        }
        let by = MoverId(6);
        d.apply(AutomationCommand::SetMove { track: id, lane, by, depth: Some(0.25) });
        d
    }

    #[test]
    fn a_project_without_any_says_nothing_of_them_and_one_with_them_comes_back() {
        let json = serde_json::to_string(&Document::default()).unwrap();
        assert!(!json.contains("movers") && !json.contains("moves"), "{json}");
        let d = song();
        let back: Document = serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
        assert_eq!(back, d);
        assert_eq!(back.movers().len(), 2);
        assert_eq!(back.tracks[0].lanes[0].moves, [Move { by: MoverId(6), depth: 0.25 }]);
    }

    #[test]
    fn a_mover_that_goes_takes_what_it_did_with_it() {
        let mut d = song();
        let (by, master) = (MoverId(6), TrackId::MASTER);
        let target = AutomationTarget::Mover { mover: by };
        let lane = LaneId(11);
        d.apply(AutomationCommand::AddLane { track: master, lane, target, default: 1.0, scale: None });
        d.apply(LearnCommand::SetCcBinding { cc: 20, track: master, target, min: 0.0, max: 1.0 });
        // The macro is how much of the LFO there is.
        let evs = d.apply(AutomationCommand::SetMove { track: master, lane, by: MoverId(5), depth: Some(1.0) });
        assert!(!evs[0].is_rejection());
        assert!(d.apply(AutomationCommand::SetMove { track: master, lane, by, depth: Some(1.0) })[0].is_rejection());

        let (before, mut folded) = (d.clone(), d.clone());
        for ev in d.apply(MoverCommand::Remove { id: by }) {
            folded.fold(&ev);
        }
        assert_eq!(folded, d);
        assert!(d.tracks[0].lanes[0].moves.is_empty());
        assert!(d.master.strip.lanes.is_empty() && d.cc_bindings.is_empty());
        for (from, to) in [(&before, &d), (&d, &before)] {
            let mut got = from.clone();
            diff(from, to).iter().for_each(|ev| got.fold(ev));
            assert_eq!(&got, to);
        }
    }

    #[test]
    fn the_shapes_stay_in_bounds_and_random_ones_repeat() {
        for shape in LfoShape::ALL {
            for k in 0..400 {
                let (t, v) = (f64::from(k) / 37.0, shape.at(f64::from(k) / 37.0, 9));
                assert!((-1.0..=1.0).contains(&v), "{shape:?} {t} {v}");
                assert_eq!(v, shape.at(t, 9));
            }
        }
        assert_eq!(LfoShape::Triangle.at(0.25, 0), 1.0);
        assert_ne!(LfoShape::Steps.at(3.0, 1), LfoShape::Steps.at(3.0, 2));
    }
}
