//! **The document** — the state that is saved, undone, and shared.
//!
//! [`Document`] is the whole piece: tempo, tracks, clips, notes, automation,
//! routing, markers. It is also the save format — everything in it serializes —
//! and it is the only state the undo stack and the diff operate on.
//!
//! # `apply` and `fold` are duals
//!
//! [`apply`](Document::apply) takes a [`Command`], **validates** it, mutates the
//! document, and reports the deltas. [`fold`](Document::fold) takes a delta that
//! was already validated and replays it: total, infallible, no fan-out. A client
//! caches a `Document` and advances it by folding the event stream; a
//! [`diff`](fn@crate::diff) of two documents is the event stream that turns one
//! into the other.
//!
//! The property that holds the three together is
//! `fold_all(diff(a, b))` applied to `a` equals `b`, and it is checked over the
//! whole command surface in [`crate::diff`](mod@crate::diff)'s tests. It is the
//! load-bearing wall of the model.
//!
//! # apply == fold by construction
//!
//! Wherever a command does something a folding client must reproduce exactly,
//! both paths call the *same* helper — `insert_plugin`, `remove_plugin`,
//! `delete_take`, `stash_in`. That is deliberate: the failure mode when they
//! diverge is not a crash but a client whose copy has silently drifted, which is
//! the kind of bug that surfaces days later as "the mix sounds different on
//! their machine".
//!
//! # Rejection is an event
//!
//! An invalid command yields a single [`Event::Rejected`] and leaves the
//! document untouched. It stays an event rather than becoming a `Result`
//! because a rejection is something the *user* needs to see — the status line
//! says why the drag was refused — and routing it through the same stream as
//! every other outcome means one path carries it to every client.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use applause_time::{MusicalTime, TempoMap};

use crate::automation::{AutomationCommand, AutomationEvent};
use crate::clip::{AudioClip, Care, ClipCommand, ClipEvent};
use crate::command::{CommandMeta, CommandSet};
use crate::harmony::{HarmonyCommand, HarmonyEvent, Pins};
use crate::movers::{MoverCommand, MoverEvent};
use crate::tuning::{Tuning, TuningCommand, TuningEvent};
use crate::mixes::OtherMix;
use crate::words::{WordsCommand, WordsEvent};
use crate::ids::TrackId;
use crate::learn::{CcBinding, LearnCommand, LearnEvent};
use crate::list::List;
use crate::looper::{LoopCommand, LoopEvent};
use crate::marker::{Marker, MarkerCommand, MarkerEvent};
use crate::note::{NoteCommand, NoteEvent};
use crate::plugin::{PluginCommand, PluginEvent};
use crate::routing::{Master, MixerScene, RoutingCommand, RoutingEvent, Route};
use crate::takes::{TakeCommand, TakeEvent};
use crate::tempo::{TempoCommand, TempoEvent};
use crate::track::{Track, TrackCommand, TrackEvent};
use crate::transport::{TransportCommand, TransportEvent};
use crate::versions::{VersionCommand, VersionEvent};

/// The piece.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Document {
    /// Beats to samples, and the meter. A constant-tempo session is a
    /// one-segment map.
    pub tempo: TempoMap,
    /// The sample rate that every place in a recording is counted at: where a
    /// clip or a layer begins to read. `None` until it matters, and then the
    /// rate it was made at — see [`rate`](Self::rate).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample_rate: Option<u32>,
    /// The loop, if one is set. Part of the document, unlike the playhead — see
    /// [`crate::transport`].
    #[serde(default)]
    pub loop_region: Option<(MusicalTime, MusicalTime)>,
    /// Where recording begins and ends, if it is to be only part of a pass:
    /// a punch. The song's, like the loop.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub punch: Option<(MusicalTime, MusicalTime)>,

    #[serde(default)]
    pub master: Master,
    #[serde(default)]
    pub markers: Vec<Marker>,
    #[serde(default)]
    pub cc_bindings: Vec<CcBinding>,
    /// How carefully audio clips are read between their samples where they play at
    /// another speed or pitch, but for those that say so themselves
    /// ([`AudioClip::resampling`](crate::clip::AudioClip::resampling)). The song's
    /// and not the machine's: it is part of how the song sounds.
    #[serde(default, skip_serializing_if = "is_as_ever")]
    pub resampling: Care,
    /// Named, recallable mixer snapshots.
    #[serde(default)]
    pub scenes: Vec<MixerScene>,
    /// The one of two mixes that is not heard, while two are compared.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other_mix: Option<Box<OtherMix>>,
    /// The chords and keys set by hand, over what the notes say.
    #[serde(default, skip_serializing_if = "Pins::is_empty")]
    pub harmony: Pins,
    /// Which pitch each key sounds, where that is not twelve equal steps: see
    /// [`crate::tuning`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tuning: Option<Tuning>,
    /// What is written in the song's notepad: see [`crate::words`].
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub words: String,

    /// Tracks in display and processing order — **order matters**, which is why
    /// every add and reorder event carries an index.
    #[serde(default)]
    pub tracks: List<Track>,
}

/// Whether they are read as they were before anybody could say how, which is not
/// written down.
fn is_as_ever(care: &Care) -> bool {
    *care == Care::default()
}

impl Default for Document {
    /// An empty session at 120 bpm: no tracks, no loop, master at unity.
    fn default() -> Self {
        Self {
            tempo: TempoMap::constant(120.0),
            sample_rate: None,
            loop_region: None,
            punch: None,
            master: Master::default(),
            markers: Vec::new(),
            cc_bindings: Vec::new(),
            resampling: Care::default(),
            scenes: Vec::new(),
            other_mix: None,
            harmony: Pins::default(),
            tuning: None,
            words: String::new(),
            tracks: List::new(),
        }
    }
}

impl Document {
    /// The tracks that are silent only because another one is soloed: every
    /// one that is not soloed or isolated itself and that nothing which is
    /// feeds. None while solo is something to listen to beside the mix.
    pub fn silenced_by_solo(&self) -> Vec<TrackId> {
        use crate::routing::{Route, SoloMode};
        if self.master.solo_mode != SoloMode::Sip || !self.tracks.iter().any(|t| t.solo) {
            return Vec::new();
        }
        let heard = |t: &&Track| t.solo || t.solo_isolate;
        let mut kept: std::collections::BTreeSet<TrackId> = Default::default();
        let mut next: Vec<TrackId> = self.tracks.iter().filter(heard).map(|t| t.id).collect();
        while let Some(id) = next.pop() {
            if !kept.insert(id) {
                continue;
            }
            let Some(t) = self.track(id) else { continue };
            if let Route::Track(to) = t.route {
                next.push(to);
            }
            next.extend(t.sends.iter().map(|s| s.dest));
            next.extend(self.hearing(id));
        }
        // A reference is not in the mix that solo is about, nor is what goes past it.
        let mix = self.tracks.iter().filter(|t| t.in_song()).map(|t| t.id);
        mix.filter(|id| !kept.contains(id)).collect()
    }

    /// The rate that offsets into recordings are counted at, while it is played
    /// at `playing`.
    pub fn rate(&self, playing: u32) -> u32 {
        self.sample_rate.unwrap_or(playing)
    }

    /// An offset into a recording, as samples of it at the rate it is played at.
    pub fn offset_at(&self, playing: u32, offset: i64) -> i64 {
        crate::clip::recount(offset, self.rate(playing), playing)
    }

    /// How carefully `clip` is read where it plays at another speed or pitch.
    pub fn resampling_of(&self, clip: &AudioClip) -> Care {
        clip.resampling.unwrap_or(self.resampling)
    }

    /// The strip with this id: one of the [`tracks`](Self::tracks), or the
    /// master channel for [`TrackId::MASTER`].
    pub fn track(&self, id: TrackId) -> Option<&Track> {
        match id {
            TrackId::MASTER => Some(&self.master.strip),
            _ => self.tracks.iter().find(|t| t.id == id),
        }
    }

    pub fn track_mut(&mut self, id: TrackId) -> Option<&mut Track> {
        match id {
            TrackId::MASTER => Some(&mut self.master.strip),
            _ => self.tracks.find_mut(|t| t.id == id),
        }
    }

    /// Everything that can hold a plugin: the tracks in order, then the master
    /// channel. What looks for processors, for lanes or for the recordings a
    /// plugin plays asks here; what looks for clips asks
    /// [`tracks`](Self::tracks).
    pub fn strips(&self) -> impl DoubleEndedIterator<Item = &Track> + Clone {
        self.tracks.iter().chain(std::iter::once(&self.master.strip))
    }

    pub fn strips_mut(&mut self) -> impl DoubleEndedIterator<Item = &mut Track> {
        self.tracks
            .iter_mut()
            .chain(std::iter::once(&mut self.master.strip))
    }

    /// The tracks that are not shown by themselves while `folded` are folded,
    /// each with the track that stands for it: the one it plays into, or the
    /// furthest on from there that is folded too.
    pub fn tucked(&self, folded: &BTreeSet<TrackId>) -> BTreeMap<TrackId, TrackId> {
        if folded.is_empty() {
            return BTreeMap::new();
        }
        let next: BTreeMap<TrackId, TrackId> = (self.tracks.iter())
            .filter_map(|t| match t.route {
                Route::Track(to) => Some((t.id, to)),
                Route::Master => None,
            })
            .collect();
        (next.keys())
            .filter_map(|&id| {
                // Nothing plays into itself, and a damaged file ends here too.
                let on = std::iter::successors(next.get(&id), |at| next.get(at));
                let stands = on.take(next.len()).filter(|at| folded.contains(at)).last()?;
                Some((id, *stands))
            })
            .collect()
    }

    /// Whether another track plays into this one, so that it can be folded.
    pub fn gathers(&self, id: TrackId) -> bool {
        self.tracks.iter().any(|t| t.route == Route::Track(id))
    }

    pub(crate) fn track_index(&self, id: TrackId) -> Option<usize> {
        self.tracks.iter().position(|t| t.id == id)
    }
}

/// Every command that edits the document, composed from the domain enums.
///
/// The domain enums are what code matches on; this is what a palette, a script
/// or a wire protocol carries. `From` impls mean a caller writes
/// `doc.apply(TrackCommand::SetGain { … })` and never names this type.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum Command {
    Track(TrackCommand),
    Routing(RoutingCommand),
    Plugin(PluginCommand),
    Clip(ClipCommand),
    Note(NoteCommand),
    Automation(AutomationCommand),
    Take(TakeCommand),
    Marker(MarkerCommand),
    Tempo(TempoCommand),
    Transport(TransportCommand),
    Learn(LearnCommand),
    Harmony(HarmonyCommand),
    Tuning(TuningCommand),
    Mover(MoverCommand),
    Loop(LoopCommand),
    Version(VersionCommand),
    Words(WordsCommand),
}

/// Every delta the document can report.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum Event {
    Track(TrackEvent),
    Routing(RoutingEvent),
    Plugin(PluginEvent),
    Clip(ClipEvent),
    Note(NoteEvent),
    Automation(AutomationEvent),
    Take(TakeEvent),
    Marker(MarkerEvent),
    Tempo(TempoEvent),
    Transport(TransportEvent),
    Learn(LearnEvent),
    Harmony(HarmonyEvent),
    Tuning(TuningEvent),
    Mover(MoverEvent),
    Loop(LoopEvent),
    Version(VersionEvent),
    Words(WordsEvent),

    /// A command was refused: unknown target, duplicate id, illegal value, or a
    /// routing cycle. The document is unchanged; `reason` is for a human.
    Rejected {
        reason: String,
    },
}

/// One rejection, as the `Vec` an `apply` arm returns.
pub(crate) fn reject(reason: String) -> Vec<Event> {
    vec![Event::Rejected { reason }]
}

/// Generate the `From` impls and the `apply`/`fold` dispatch arms together, so a
/// new domain cannot be wired into one and forgotten in the other.
macro_rules! domains {
    ($($variant:ident => ($cmd:ty, $ev:ty, $apply:ident, $fold:ident)),+ $(,)?) => {
        $(
            impl From<$cmd> for Command {
                fn from(c: $cmd) -> Self {
                    Command::$variant(c)
                }
            }
            impl From<$ev> for Event {
                fn from(e: $ev) -> Self {
                    Event::$variant(e)
                }
            }
        )+

        impl Document {
            /// Apply one command: validate it, mutate the document, and return
            /// the deltas a client should fold.
            ///
            /// Usually one event. A few commands fan out — removing a track
            /// un-names it everywhere first, and each un-naming is its own event
            /// so a folding client ends in the same place.
            pub fn apply(&mut self, cmd: impl Into<Command>) -> Vec<Event> {
                let cmd = cmd.into();
                if let Some(why) = crate::master::refuses(&cmd) {
                    return reject(why.into());
                }
                match cmd {
                    $(Command::$variant(c) => self.$apply(c),)+
                }
            }

            /// Replay one delta. Total and infallible: an event is the
            /// authoritative description of a change that already happened.
            pub fn fold(&mut self, ev: &Event) {
                match ev {
                    $(Event::$variant(e) => self.$fold(e),)+
                    // Nothing happened, so nothing is replayed.
                    Event::Rejected { .. } => {}
                }
            }
        }

        /// Every command in the model, for a palette or a CLI.
        ///
        /// Ordered by domain, then by declaration order within it.
        pub fn registry() -> Vec<CommandMeta> {
            let mut out = Vec::new();
            $(out.extend(<$cmd as CommandSet>::registry());)+
            out
        }
    };
}

domains! {
    Track => (TrackCommand, TrackEvent, apply_track, fold_track),
    Routing => (RoutingCommand, RoutingEvent, apply_routing, fold_routing),
    Plugin => (PluginCommand, PluginEvent, apply_plugin, fold_plugin),
    Clip => (ClipCommand, ClipEvent, apply_clip, fold_clip),
    Note => (NoteCommand, NoteEvent, apply_note, fold_note),
    Automation => (AutomationCommand, AutomationEvent, apply_automation, fold_automation),
    Take => (TakeCommand, TakeEvent, apply_take, fold_take),
    Marker => (MarkerCommand, MarkerEvent, apply_marker, fold_marker),
    Tempo => (TempoCommand, TempoEvent, apply_tempo, fold_tempo),
    Transport => (TransportCommand, TransportEvent, apply_transport, fold_transport),
    Learn => (LearnCommand, LearnEvent, apply_learn, fold_learn),
    Harmony => (HarmonyCommand, HarmonyEvent, apply_harmony, fold_harmony),
    Tuning => (TuningCommand, TuningEvent, apply_tuning, fold_tuning),
    Mover => (MoverCommand, MoverEvent, apply_mover, fold_mover),
    Loop => (LoopCommand, LoopEvent, apply_loop, fold_loop),
    Version => (VersionCommand, VersionEvent, apply_version, fold_version),
    Words => (WordsCommand, WordsEvent, apply_words, fold_words),
}

impl Event {
    /// Whether this event reports a refusal rather than a change.
    pub fn is_rejection(&self) -> bool {
        matches!(self, Event::Rejected { .. })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip::AudioSource;
    use crate::ids::{ClipId, LaneId, MarkerId, NoteId, ProcessorId};
    use crate::plugin::{PluginRef, PluginSlot};
    use crate::track::TrackKind;
    use applause_plugin::BuiltinId;

    #[test]
    fn what_a_solo_silences_is_what_it_does_not_feed() {
        use crate::routing::{Route, SoloMode};
        let mut doc = Document::default();
        let mut add = |n: u64, kind| {
            doc.apply(TrackCommand::Add { id: TrackId(n), kind, name: "t".into() });
        };
        (1..=4).for_each(|n| add(n, TrackKind::Midi));
        (5..=7).for_each(|n| add(n, TrackKind::Bus));
        assert!(doc.silenced_by_solo().is_empty());
        let set = |doc: &mut Document, c: Command| {
            doc.apply(c);
        };
        // The first is soloed, plays through the fifth and is sent to the
        // sixth; the second is let through whatever is soloed.
        set(&mut doc, RoutingCommand::SetRoute { id: TrackId(1), route: Route::Track(TrackId(5)) }.into());
        let send = RoutingCommand::AddSend { id: TrackId(1), dest: TrackId(6), level_db: 0.0, pre: false };
        set(&mut doc, send.into());
        set(&mut doc, TrackCommand::SetSoloIsolate { id: TrackId(2), isolate: true }.into());
        set(&mut doc, TrackCommand::SetSolo { id: TrackId(1), solo: true }.into());
        assert_eq!(doc.silenced_by_solo(), [TrackId(3), TrackId(4), TrackId(7)]);
        // Listened to beside the mix, it takes nothing out of it.
        doc.master.solo_mode = SoloMode::Pfl;
        assert!(doc.silenced_by_solo().is_empty());
    }

    /// One command from every domain, so the dispatch table is exercised whole.
    fn one_of_each() -> Vec<Command> {
        use crate::automation::{AutomationCommand as A, AutomationTarget};
        vec![
            TrackCommand::Add {
                id: TrackId(1),
                kind: TrackKind::Midi,
                name: "t".into(),
            }
            .into(),
            RoutingCommand::SetMasterGain { db: -3.0 }.into(),
            PluginCommand::Insert {
                track: TrackId(1),
                slot: PluginSlot::Instrument,
                id: ProcessorId(1),
                plugin: PluginRef::Builtin(BuiltinId::PolySynth),
            }
            .into(),
            ClipCommand::AddMidi {
                track: TrackId(1),
                clip: ClipId(10),
                start: MusicalTime::ZERO,
                len: MusicalTime::BEAT * 4,
            }
            .into(),
            NoteCommand::Add {
                track: TrackId(1),
                clip: ClipId(10),
                note: NoteId(20),
                pitch: 60,
                start: MusicalTime::ZERO,
                len: MusicalTime::BEAT,
                velocity: 0.8,
            }
            .into(),
            A::AddLane {
                track: TrackId(1),
                lane: LaneId(30),
                target: AutomationTarget::TrackGain,
                default: 0.0,
                scale: None,
            }
            .into(),
            ClipCommand::AddAudio {
                track: TrackId(1),
                clip: ClipId(40),
                source: AudioSource::Take(1),
                start: MusicalTime::ZERO,
                len: MusicalTime::BEAT,
                offset_samples: 0,
            }
            .into(),
            ClipCommand::AddAudio {
                track: TrackId(1),
                clip: ClipId(41),
                source: AudioSource::Take(2),
                start: MusicalTime::ZERO,
                len: MusicalTime::BEAT,
                offset_samples: 0,
            }
            .into(),
            TakeCommand::Stash {
                track: TrackId(1),
                comp: crate::ids::CompId(50),
                stash: ClipId(40),
                active: ClipId(41),
            }
            .into(),
            MarkerCommand::Add {
                id: MarkerId(60),
                at: MusicalTime::BEAT,
                name: "verse".into(),
            }
            .into(),
            TempoCommand::Set { bpm: 128.0 }.into(),
            TransportCommand::SetLoop {
                start: MusicalTime::ZERO,
                end: MusicalTime::BEAT * 8,
            }
            .into(),
            LearnCommand::SetCcBinding {
                cc: 7,
                track: TrackId(1),
                target: AutomationTarget::TrackGain,
                min: -60.0,
                max: 0.0,
            }
            .into(),
            HarmonyCommand::PinChord {
                at: MusicalTime::ZERO,
                len: MusicalTime::BEAT * 4,
                chord: crate::harmony::Chord::parse("Am7"),
            }
            .into(),
        ]
    }

    #[test]
    fn every_domain_dispatches_and_none_rejects() {
        let mut d = Document::default();
        for cmd in one_of_each() {
            let evs = d.apply(cmd.clone());
            assert!(
                !evs.iter().any(Event::is_rejection),
                "{cmd:?} was refused: {evs:?}"
            );
            assert!(!evs.is_empty(), "{cmd:?} reported nothing");
        }
    }

    #[test]
    fn folding_what_apply_emits_reproduces_the_document() {
        // The invariant that makes a client's cached copy trustworthy. Every
        // command's events, replayed onto a fresh document, must land in the
        // same place the command left the original.
        let mut applied = Document::default();
        let mut folded = Document::default();
        for cmd in one_of_each() {
            for ev in applied.apply(cmd) {
                folded.fold(&ev);
            }
        }
        assert_eq!(folded, applied);
    }

    #[test]
    fn a_rejected_command_leaves_the_document_untouched() {
        let mut d = Document::default();
        d.apply(TrackCommand::Add {
            id: TrackId(1),
            kind: TrackKind::Midi,
            name: "t".into(),
        });
        let before = d.clone();
        let evs = d.apply(TrackCommand::SetPan {
            id: TrackId(1),
            pan: 9.0,
        });
        assert!(matches!(evs.as_slice(), [Event::Rejected { .. }]));
        assert_eq!(d, before);
    }

    #[test]
    fn folding_a_rejection_is_a_no_op() {
        let mut d = Document::default();
        let before = d.clone();
        d.fold(&Event::Rejected {
            reason: "nope".into(),
        });
        assert_eq!(d, before);
    }

    #[test]
    fn the_registry_has_no_duplicate_ids_across_domains() {
        // Per-domain uniqueness is checked in each module; this is the check
        // that two *different* domains did not claim the same name.
        let ids: Vec<&str> = registry().iter().map(|m| m.id).collect();
        let mut sorted = ids.clone();
        sorted.sort_unstable();
        let before = sorted.len();
        sorted.dedup();
        assert_eq!(before, sorted.len(), "duplicate command id in {ids:?}");
    }

    #[test]
    fn a_document_round_trips_through_json() {
        let mut d = Document::default();
        for cmd in one_of_each() {
            d.apply(cmd);
        }
        let back: Document = serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
        assert_eq!(back, d);
    }

    #[test]
    fn commands_and_events_round_trip_through_json() {
        // They travel on a wire between clients, so both directions must survive
        // serialization — including the composed outer enum.
        let mut d = Document::default();
        for cmd in one_of_each() {
            let json = serde_json::to_string(&cmd).unwrap();
            assert_eq!(serde_json::from_str::<Command>(&json).unwrap(), cmd);
            for ev in d.apply(cmd) {
                let json = serde_json::to_string(&ev).unwrap();
                assert_eq!(serde_json::from_str::<Event>(&json).unwrap(), ev);
            }
        }
    }
}
