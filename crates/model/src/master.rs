//! **The master channel**: the one destination every route bottoms out at, and
//! a strip with effects of its own.
//!
//! # A strip that is in no list
//!
//! Its fader, its pan, its inserts and the lanes that move them are a
//! [`Track`]'s, so they are kept in one, under an id nothing else can have:
//! [`TrackId::MASTER`]. [`Document::track`] finds it by that id, which is all
//! it takes for the verbs that change a chain (insert, move, bypass, a knob, a
//! patch), a lane, a MIDI binding, undo, the diff and every surface that is
//! handed a track's id to work on the master too, with no second set of them.
//!
//! What it is *not* is one of [`Document::tracks`]. It has no place in their
//! order, holds no clips, goes nowhere else, and cannot be deleted, armed or
//! soloed. Whatever walks the tracks to draw a row or play a clip therefore
//! never meets it; whatever is looking for **plugins** has to ask for
//! [`Document::strips`], which is the tracks and then this.
//!
//! # What is refused
//!
//! [`Document::apply`] turns away every command that names the master and is
//! not about what it has. The list is of what is let through, so that a command
//! that is new tomorrow is refused until somebody says otherwise.

use serde::{Deserialize, Serialize};

use applause_dsp::PanLaw;

use crate::automation::{AutomationCommand, AutomationLane, AutomationTarget};
use crate::command::CommandSet;
use crate::document::{Command, Document, Event};
use crate::ids::TrackId;
use crate::learn::LearnCommand;
use crate::movers::Mover;
use crate::list::List;
use crate::plugin::{PluginCommand, PluginInstance, PluginSlot};
use crate::routing::SoloMode;
use crate::track::{Shelves, Track, TrackCommand, TrackKind};

/// The master channel. See the module note.
///
/// Written with the strip's few fields side by side, as they always were; the
/// chain and its lanes only when there are any, so a project that uses neither
/// is written as it was before there were such things.
#[derive(Clone, PartialEq, Debug)]
pub struct Master {
    /// Its fader, pan and mute, its inserts and its lanes.
    pub strip: Track,
    /// Applied to every track's pan, not just the master's.
    pub pan_law: PanLaw,
    pub solo_mode: SoloMode,
}

impl Default for Master {
    /// At unity, with nothing on it.
    fn default() -> Self {
        Self {
            strip: Track::new(TrackId::MASTER, TrackKind::Bus, "Master".into()),
            pan_law: PanLaw::default(),
            solo_mode: SoloMode::default(),
        }
    }
}

impl Master {
    /// Give it this fader. For a file that knows only of that much.
    pub fn at(gain_db: f32, pan: f32, mute: bool) -> Self {
        let mut master = Self::default();
        master.strip.gain_db = gain_db;
        master.strip.pan = pan;
        master.strip.mute = mute;
        master
    }
}

impl Serialize for Master {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Written<'a> {
            gain_db: f32,
            pan: f32,
            mute: bool,
            #[serde(skip_serializing_if = "Shelves::is_untouched")]
            shelves: Shelves,
            pan_law: PanLaw,
            solo_mode: SoloMode,
            #[serde(skip_serializing_if = "<[_]>::is_empty")]
            fx: &'a [PluginInstance],
            #[serde(skip_serializing_if = "List::is_empty")]
            lanes: &'a List<AutomationLane>,
            #[serde(skip_serializing_if = "<[_]>::is_empty")]
            movers: &'a [Mover],
        }
        let strip = &self.strip;
        Written {
            gain_db: strip.gain_db,
            pan: strip.pan,
            mute: strip.mute,
            shelves: strip.shelves,
            pan_law: self.pan_law,
            solo_mode: self.solo_mode,
            fx: &strip.fx,
            lanes: &strip.lanes,
            movers: &strip.movers,
        }
        .serialize(s)
    }
}

impl<'de> Deserialize<'de> for Master {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Default, Deserialize)]
        #[serde(default)]
        struct Read {
            gain_db: f32,
            pan: f32,
            mute: bool,
            shelves: Shelves,
            pan_law: PanLaw,
            solo_mode: SoloMode,
            fx: Vec<PluginInstance>,
            lanes: List<AutomationLane>,
            movers: Vec<Mover>,
        }
        let read = Read::deserialize(d)?;
        let mut master = Master {
            pan_law: read.pan_law,
            solo_mode: read.solo_mode,
            ..Master::at(read.gain_db, read.pan, read.mute)
        };
        master.strip.shelves = read.shelves;
        master.strip.fx = read.fx;
        master.strip.lanes = read.lanes;
        master.strip.movers = read.movers;
        Ok(master)
    }
}

/// Why `cmd` cannot be done to the master, if it names it and cannot.
pub(crate) fn refuses(cmd: &Command) -> Option<&'static str> {
    const MASTER: TrackId = TrackId::MASTER;
    const TRACK: &str = "the master channel takes effects and automation; that is for tracks";
    let an_effects = |target: &AutomationTarget| {
        matches!(
            target,
            AutomationTarget::PluginParam { .. } | AutomationTarget::PluginBypass { .. }
        )
    };
    let its_own = |target: &AutomationTarget| {
        matches!(
            target,
            AutomationTarget::TrackGain
                | AutomationTarget::TrackPan
                | AutomationTarget::TrackShelf { .. }
                | AutomationTarget::ShelfFrequency { .. }
                | AutomationTarget::TrackMute
                | AutomationTarget::Mover { .. }
        )
    };
    match cmd {
        Command::Plugin(PluginCommand::Insert { track, slot, .. }) => (*track == MASTER
            && *slot == PluginSlot::Instrument)
            .then_some("the master channel has effects and no instrument"),
        // It would be listening to what it is itself part of, a block late and
        // so differently at every size of block.
        Command::Plugin(PluginCommand::SetSidechain { source, .. }) => (*source == MASTER)
            .then_some("a side-chain cannot listen to the master: everything is in it already"),
        Command::Plugin(_) => None,
        // Anything there is a control for.
        Command::Automation(AutomationCommand::AddLane { track, target, .. }) => (*track == MASTER
            && !an_effects(target)
            && !its_own(target))
        .then_some("the master channel has no such control to automate"),
        Command::Learn(LearnCommand::SetCcBinding { track, target, .. }) => {
            (*track == MASTER && !an_effects(target) && !its_own(target))
                .then_some("the master channel has no such control")
        }
        Command::Automation(_) | Command::Learn(_) => None,
        Command::Track(TrackCommand::SetGain { .. })
        | Command::Track(TrackCommand::SetPan { .. })
        | Command::Track(TrackCommand::SetShelf { .. })
        | Command::Track(TrackCommand::SetShelfFrequency { .. })
        | Command::Track(TrackCommand::SetMute { .. }) => None,
        Command::Track(c) => c.names(MASTER).then_some(TRACK),
        Command::Routing(c) => c.names(MASTER).then_some(TRACK),
        Command::Clip(c) => c.names(MASTER).then_some(TRACK),
        Command::Note(c) => c.names(MASTER).then_some(TRACK),
        Command::Take(c) => c.names(MASTER).then_some(TRACK),
        Command::Marker(c) => c.names(MASTER).then_some(TRACK),
        Command::Tempo(c) => c.names(MASTER).then_some(TRACK),
        Command::Transport(c) => c.names(MASTER).then_some(TRACK),
        Command::Harmony(c) => c.names(MASTER).then_some(TRACK),
        Command::Mover(_) | Command::Words(_) => None,
        Command::Tuning(c) => c.names(MASTER).then_some(TRACK),
        Command::Loop(c) => c.names(MASTER).then_some(TRACK),
        Command::Version(c) => c.names(MASTER).then_some(TRACK),
    }
}

/// The events that give `work`'s master what `new`'s has: its chain and its
/// lanes. After the tracks, since a side-chain names one.
pub(crate) fn diff_strip(events: &mut Vec<Event>, work: &mut Document, new: &Document) {
    let strip = &new.master.strip;
    crate::plugin::diff_fx(events, work, TrackId::MASTER, strip);
    crate::automation::diff_lanes(events, work, TrackId::MASTER, strip);
}
