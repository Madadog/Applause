//! **Plugins in the document** — which processor sits where, and its patch.
//!
//! The model never holds a live plugin. It holds a [`PluginRef`] (a *key* — a
//! built-in name, a `.clap` bundle path, an LV2 URI), the parameter values that
//! were set on it, whether it is bypassed, an optional side-chain source, and an
//! opaque state chunk. A host turns that key into a running processor; the
//! document stays loadable on a build with every plugin format switched off.
//!
//! # Position is not identity
//!
//! Each instance carries a [`ProcessorId`], and every persistent reference to a
//! plugin — an automation lane's target, a MIDI-learn binding — names *that*,
//! never a slot index. So inserting, removing or reordering the chain is a pure
//! permutation: no reference needs remapping, because no reference mentions a
//! position.
//!
//! The corollary is that removing a plugin *does* have to clean up: its id will
//! never resolve again, so every lane and binding aimed at it goes with it, or
//! the session keeps a lane that silently drives nothing.
//!
//! # The state chunk
//!
//! CLAP/VST3 plugins hold state a parameter list cannot express — a sampler's
//! loaded file, a wavetable, a whole patch. That is the `state` blob, and it is
//! captured **once, at save time** ([`Document::capture_plugin_state`]), not on
//! every edit: an undo entry must not carry a multi-kilobyte blob per plugin.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::automation::AutomationTarget;
use crate::clip::AudioSource;
use crate::command::Commands;
use crate::document::{reject, Document, Event};
use crate::ids::{IdAlloc, ProcessorId, TrackId};
use crate::split::Within;
use crate::track::Track;

pub use applause_plugin::{BuiltinId, MachineId, PluginRef, ShaperId};

impl Track {
    /// Its processors in the order they work in, with where each is kept.
    ///
    /// That is the instrument and then the effects, except that an effect for
    /// notes ([`PluginRef::shapes_notes`]) comes before the instrument, wherever
    /// among the effects it is. So there is no wrong place to put one, and a
    /// track is a head and a list as it always was.
    pub fn chain(&self) -> impl Iterator<Item = (PluginSlot, &PluginInstance)> {
        let all = || (0..).map(PluginSlot::Fx).zip(&self.fx);
        let notes = |(_, p): &(PluginSlot, &PluginInstance)| p.plugin.shapes_notes();
        let head = self.instrument.iter().map(|i| (PluginSlot::Instrument, i));
        all()
            .filter(notes)
            .chain(head)
            .chain(all().filter(move |p| !notes(p)))
    }
}

/// Which processor position on a track a verb targets.
///
/// A track has one instrument head and an ordered chain of inserts; this is how
/// a command says which. It is a *position*, deliberately — the verbs that
/// address a slot ("bypass the third insert") are the ones a user thinks of
/// positionally. Anything that must survive a reorder uses [`ProcessorId`].
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum PluginSlot {
    Instrument,
    Fx(usize),
}

/// **One-based**, because this is what a person reads and types.
///
/// `Fx(0)` is the first insert and prints as `fx 1` — the index is the `Vec`'s
/// and the number is the chain's. The parser that reads these back
/// (`applause_edit::actions::slot_named`) subtracts one, so a slot round-trips
/// through text.
impl std::fmt::Display for PluginSlot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PluginSlot::Instrument => f.write_str("instrument"),
            PluginSlot::Fx(i) => write!(f, "fx {}", i + 1),
        }
    }
}

/// One plugin as the document knows it: a key, a patch, and a stable identity.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PluginInstance {
    /// Stable identity. Persistent references name this, never a slot index.
    pub id: ProcessorId,
    /// Which plugin fills the slot — a key a host resolves, not an instance.
    pub plugin: PluginRef,
    /// Parameter values as `(id, value)` in insertion order, one entry per id.
    ///
    /// A `Vec` rather than a map because the document is compared, diffed and
    /// serialized: a `HashMap` would make two equal patches order-differently on
    /// disk and turn a no-op save into a diff.
    #[serde(default)]
    pub params: Vec<(u32, f64)>,
    /// Bypassed slots pass their input through untouched.
    #[serde(default)]
    pub bypass: bool,
    /// An opaque format-native state chunk (CLAP `clap.state` and friends), or
    /// `None` for a built-in (whose state *is* its params) and for a session
    /// that has not saved yet. Written as base64 so the file stays text.
    #[serde(
        default,
        with = "state_base64",
        skip_serializing_if = "Option::is_none"
    )]
    pub state: Option<State>,
    /// The recordings it plays: a sampler's samples, the room a reverb was
    /// measured in. Its state says what each is for, by its place in this list;
    /// that they are here, and not in there, is what has them read, kept while
    /// an undo could bring them back, and packed with the project, as a clip's
    /// are (see [`Track::audio_sources`](crate::track::Track::audio_sources)).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sounds: Vec<AudioSource>,
    /// A side-chain detector source: another track whose signal drives this
    /// slot's dynamics instead of its own input. `None` = internal detector.
    #[serde(default)]
    pub sidechain: Option<TrackId>,
    /// The part of a split it works on. `None` for one that is on the strip
    /// itself, as nearly all are. See [`crate::split`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub within: Option<Within>,
    /// Whether it is run faster than the project.
    #[serde(default, skip_serializing_if = "Oversampling::is_default")]
    pub oversampling: Oversampling,
}

impl PluginInstance {
    /// Whether it is an instrument that is a drum kit, as it is set.
    pub fn is_kit(&self) -> bool {
        /// The first preset of a SoundFont's percussion bank: the player keys a
        /// preset `bank × 128 + program`, and General MIDI puts the kits in bank
        /// 128.
        const PERCUSSION: f64 = 128.0 * 128.0;
        let preset = self.params.iter().find(|(id, _)| *id == 0).map(|(_, v)| *v);
        match self.plugin {
            PluginRef::Builtin(BuiltinId::DrumMachine) => true,
            PluginRef::SoundFont { .. } => preset.is_some_and(|p| p >= PERCUSSION),
            _ => false,
        }
    }
}

/// How many times faster than the project's sample rate a plugin is run, so that
/// what it adds over half that rate is filtered away instead of coming back down
/// as false tones.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Oversampling {
    /// 1, 2, 4 or 8: 1 is not at all. A project at a high rate already may run
    /// it at less ([`fitting`](applause_dsp::oversampled::fitting)).
    pub times: u8,
    /// Only where the song is written to a file. Played, it is as if there were
    /// none, and costs nothing.
    #[serde(default)]
    pub only_exporting: bool,
}

impl Default for Oversampling {
    fn default() -> Self {
        Self {
            times: 1,
            only_exporting: false,
        }
    }
}

impl Oversampling {
    /// What `times` can be.
    pub const TIMES: [u8; 4] = [1, 2, 4, 8];

    fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn is_on(&self) -> bool {
        self.times > 1
    }

    /// How many times faster it is run in a project at `rate`, being exported or
    /// played.
    pub fn at(&self, rate: f32, exporting: bool) -> usize {
        match self.only_exporting && !exporting {
            true => 1,
            false => applause_dsp::oversampled::fitting(self.times.into(), rate),
        }
    }
}

impl PluginInstance {
    /// A fresh instance of `plugin` with identity `id`: no parameter overrides,
    /// not bypassed, no state chunk, no side-chain.
    pub fn new(id: ProcessorId, plugin: PluginRef) -> Self {
        Self {
            id,
            plugin,
            params: Vec::new(),
            bypass: false,
            state: None,
            sounds: Vec::new(),
            sidechain: None,
            within: None,
            oversampling: Oversampling::default(),
        }
    }

    /// Upsert `value` for parameter `param`, keeping one entry per id.
    fn set_param(&mut self, param: u32, value: f64) {
        match self.params.iter_mut().find(|(p, _)| *p == param) {
            Some(pair) => pair.1 = value,
            None => self.params.push((param, value)),
        }
    }

    /// The current value of `param`, if it has been set.
    fn param(&self, param: u32) -> Option<f64> {
        self.params
            .iter()
            .find(|(p, _)| *p == param)
            .map(|(_, v)| *v)
    }
}

/// A state chunk. Shared, because every step of the undo history is a whole
/// document and a drawn wavetable would be in all of them.
pub type State = std::sync::Arc<[u8]>;

/// Write an `Option<State>` as base64 text rather than a JSON array of
/// integers — a 4 KB patch is 5.4 KB of base64 and about 15 KB of `[1,2,3,…]`,
/// and the array form makes the file unskimmable. Hand-rolled: the alphabet is
/// tiny and this is the only use site in the workspace.
/// Everything that makes a plugin sound the way it does: its parameter values
/// and, for a plugin that keeps one, its opaque state chunk with the recordings
/// that is about. What a preset
/// stores, and what [`PluginCommand::SetPatch`] puts back.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Patch {
    #[serde(default)]
    pub params: Vec<(u32, f64)>,
    #[serde(
        default,
        with = "state_base64",
        skip_serializing_if = "Option::is_none"
    )]
    pub state: Option<State>,
    /// See [`PluginInstance::sounds`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sounds: Vec<AudioSource>,
}

mod state_base64 {
    use serde::{Deserialize, Deserializer, Serializer};

    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

    /// Standard base64 with `=` padding.
    fn encode(bytes: &[u8]) -> String {
        let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
        for chunk in bytes.chunks(3) {
            let b0 = chunk[0] as u32;
            let b1 = *chunk.get(1).unwrap_or(&0) as u32;
            let b2 = *chunk.get(2).unwrap_or(&0) as u32;
            let n = (b0 << 16) | (b1 << 8) | b2;
            out.push(ALPHABET[(n >> 18 & 63) as usize] as char);
            out.push(ALPHABET[(n >> 12 & 63) as usize] as char);
            out.push(if chunk.len() > 1 {
                ALPHABET[(n >> 6 & 63) as usize] as char
            } else {
                '='
            });
            out.push(if chunk.len() > 2 {
                ALPHABET[(n & 63) as usize] as char
            } else {
                '='
            });
        }
        out
    }

    /// Standard base64 decode; `None` on any invalid character or bad length.
    fn decode(s: &str) -> Option<Vec<u8>> {
        /// A base64 char's 6-bit value (255 = invalid).
        fn val(c: u8) -> u8 {
            match c {
                b'A'..=b'Z' => c - b'A',
                b'a'..=b'z' => c - b'a' + 26,
                b'0'..=b'9' => c - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                _ => 255,
            }
        }
        let bytes = s.trim().as_bytes();
        if !bytes.len().is_multiple_of(4) {
            return None;
        }
        let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
        for chunk in bytes.chunks(4) {
            let pad = chunk.iter().filter(|&&c| c == b'=').count();
            let mut n = 0u32;
            for (i, &c) in chunk.iter().enumerate() {
                let v = if c == b'=' { 0 } else { val(c) };
                if v == 255 {
                    return None;
                }
                n |= (v as u32) << (18 - 6 * i);
            }
            out.push((n >> 16 & 0xFF) as u8);
            if pad < 2 {
                out.push((n >> 8 & 0xFF) as u8);
            }
            if pad < 1 {
                out.push((n & 0xFF) as u8);
            }
        }
        Some(out)
    }

    pub fn serialize<S: Serializer>(v: &Option<super::State>, s: S) -> Result<S::Ok, S::Error> {
        match v {
            Some(bytes) => s.serialize_str(&encode(bytes)),
            None => s.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<super::State>, D::Error> {
        match Option::<String>::deserialize(d)? {
            Some(s) => decode(&s)
                .map(|bytes| Some(bytes.into()))
                .ok_or_else(|| serde::de::Error::custom("invalid base64 plugin state")),
            None => Ok(None),
        }
    }
}

/// Processor-chain edits.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize, Commands)]
#[commands(domain = "plugin", category = Plugin)]
pub enum PluginCommand {
    /// Put `plugin` in `slot`, with the caller-chosen identity `id`.
    ///
    /// `id` travels on the command so the event carries it too and a folding
    /// client mints the *same* instance rather than one with an id of its own.
    Insert {
        track: TrackId,
        slot: PluginSlot,
        id: ProcessorId,
        plugin: PluginRef,
    },
    Remove {
        track: TrackId,
        slot: PluginSlot,
    },

    #[cmd(title = "Set Plugin Parameter")]
    SetParam {
        track: TrackId,
        slot: PluginSlot,
        param: u32,
        value: f64,
    },
    SetBypass {
        track: TrackId,
        slot: PluginSlot,
        bypass: bool,
    },

    #[cmd(title = "Set Side-chain Source")]
    SetSidechain {
        track: TrackId,
        slot: PluginSlot,
        source: TrackId,
    },
    ClearSidechain {
        track: TrackId,
        slot: PluginSlot,
    },

    /// Run a plugin at 2, 4 or 8 `times` the project's sample rate, or, with 1,
    /// as it is; always, or only where the song is written to a file.
    #[cmd(title = "Set Plugin Oversampling")]
    SetOversampling {
        track: TrackId,
        slot: PluginSlot,
        times: u8,
        only_exporting: bool,
    },

    /// Replace a slot's whole patch — every parameter, the state chunk and the
    /// recordings it plays — as one edit: loading a preset. A parameter the patch does not name goes
    /// back to the plugin's own default.
    #[cmd(title = "Load Plugin Patch")]
    SetPatch {
        track: TrackId,
        slot: PluginSlot,
        patch: Patch,
    },

    /// Point a SoundFont slot at another file, keeping everything else: its
    /// identity (so its automation lanes and MIDI bindings), its parameters,
    /// bypass and side-chain. The synth section a user dialled in stays
    /// dialled in when they try the same patch on another bank.
    ///
    /// Only for a slot that already holds the SoundFont player: another
    /// plugin's parameter ids would mean nothing to it. Inserting one is an
    /// ordinary [`Insert`](Self::Insert).
    #[cmd(id = "set-soundfont", title = "Load SoundFont File")]
    SetSoundFont {
        track: TrackId,
        slot: PluginSlot,
        path: std::path::PathBuf,
    },

    /// Reorder the fx chain: take the insert at `from` and put it at `to`.
    #[cmd(title = "Move FX (Reorder)")]
    MoveFx {
        track: TrackId,
        from: usize,
        to: usize,
    },

    /// Put the effect at `from`, and with a split everything inside it, in a part
    /// of a split, or for `None` on the strip itself: with `to` of those that are
    /// right there before it. See [`crate::split`].
    #[cmd(title = "Place FX in a Split")]
    PlaceFx {
        track: TrackId,
        from: usize,
        within: Option<Within>,
        to: usize,
    },
}

/// What actually changed in a processor chain.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum PluginEvent {
    Inserted {
        track: TrackId,
        slot: PluginSlot,
        id: ProcessorId,
        plugin: PluginRef,
    },
    Removed {
        track: TrackId,
        slot: PluginSlot,
    },
    ParamChanged {
        track: TrackId,
        slot: PluginSlot,
        param: u32,
        value: f64,
    },
    /// The whole parameter list was replaced.
    ///
    /// No command produces this either — [`diff`](fn@crate::diff) does, and only
    /// when a parameter has to be *un*set. No verb removes one, so
    /// [`ParamChanged`](Self::ParamChanged) cannot express "this parameter is
    /// back to whatever the plugin itself defaults to", which is exactly the
    /// state undoing the first tweak of a knob has to restore. Editing stays
    /// granular; this is the escape hatch for the one shape it cannot say.
    ParamsReplaced {
        track: TrackId,
        slot: PluginSlot,
        params: Vec<(u32, f64)>,
    },
    BypassChanged {
        track: TrackId,
        slot: PluginSlot,
        bypass: bool,
    },
    SidechainChanged {
        track: TrackId,
        slot: PluginSlot,
        source: Option<TrackId>,
    },
    OversamplingChanged {
        track: TrackId,
        slot: PluginSlot,
        oversampling: Oversampling,
    },
    FxReordered {
        track: TrackId,
        from: usize,
        to: usize,
    },
    /// An effect went into a part of a split, or out of one, or to another place
    /// in one: [`PluginCommand::PlaceFx`].
    FxPlaced {
        track: TrackId,
        from: usize,
        within: Option<Within>,
        to: usize,
    },
    /// The processor in a slot now plays from a different key — the same
    /// processor, keeping its identity and patch ([`PluginRef::same_processor`]).
    Repointed {
        track: TrackId,
        slot: PluginSlot,
        plugin: PluginRef,
    },
    /// A state chunk was captured (or cleared).
    ///
    /// No command produces this — [`Document::capture_plugin_state`] does, at
    /// save time, and [`diff`](fn@crate::diff) does, so that opening a project
    /// carries every patch across. Ordinary editing never emits one, which is
    /// what keeps undo entries small.
    StateCaptured {
        track: TrackId,
        slot: PluginSlot,
        #[serde(default, with = "state_base64")]
        state: Option<State>,
    },
    /// The recordings a slot plays are these now.
    SoundsReplaced {
        track: TrackId,
        slot: PluginSlot,
        sounds: Vec<AudioSource>,
    },
}

impl Document {
    /// The processor with this id, wherever it is.
    ///
    /// By id rather than by `(track, slot)` because that is how everything
    /// *outside* the document refers to one: an open editor, a parked
    /// instance, an automation lane's target. A processor's slot is where it
    /// happens to sit today and moves when the chain is reordered.
    pub fn processor(&self, id: ProcessorId) -> Option<&PluginInstance> {
        self.strips().find_map(|t| {
            t.instrument
                .iter()
                .chain(t.fx.iter())
                .find(|inst| inst.id == id)
        })
    }

    pub(crate) fn apply_plugin(&mut self, cmd: PluginCommand) -> Vec<Event> {
        use PluginCommand as C;
        use PluginEvent as E;
        match cmd {
            C::Insert {
                track,
                slot,
                id,
                plugin,
            } => {
                if self.track(track).is_none() {
                    return reject(format!("no such track {track}"));
                }
                // What a new one is told is said here and not left to what the
                // plugin is made as: a project that says nothing has to find
                // what it was saved with, so only what is said can be bettered.
                // An event of its own, and `Inserted` folds as it always did.
                let mut inst = PluginInstance::new(id, plugin.clone());
                if let PluginRef::Builtin(builtin) = &plugin {
                    let fresh = applause_dsp::fresh(*builtin);
                    inst.params = fresh.iter().map(|&(p, v)| (p, f64::from(v))).collect();
                }
                let params = inst.params.clone();
                self.insert_plugin(track, slot, inst);
                let mut events = vec![E::Inserted {
                    track,
                    slot,
                    id,
                    plugin,
                }
                .into()];
                if !params.is_empty() {
                    events.push(
                        E::ParamsReplaced {
                            track,
                            slot,
                            params,
                        }
                        .into(),
                    );
                }
                events
            }

            C::Remove { track, slot } => {
                match self.track(track) {
                    None => return reject(format!("no such track {track}")),
                    Some(t) if t.slot(slot).is_none() => {
                        return reject(format!("track {track} has no plugin in {slot}"));
                    }
                    Some(_) => {}
                }
                self.remove_plugin(track, slot);
                vec![E::Removed { track, slot }.into()]
            }

            C::SetParam {
                track,
                slot,
                param,
                value,
            } => {
                if !value.is_finite() {
                    return reject(format!("parameter value must be finite, got {value}"));
                }
                match self.track_mut(track).and_then(|t| t.slot_mut(slot)) {
                    Some(inst) => inst.set_param(param, value),
                    None => return reject(format!("track {track} has no plugin in {slot}")),
                }
                vec![E::ParamChanged {
                    track,
                    slot,
                    param,
                    value,
                }
                .into()]
            }
            C::SetPatch { track, slot, patch } => {
                if patch.params.iter().any(|(_, v)| !v.is_finite()) {
                    return reject("parameter values must be finite".to_string());
                }
                let Some(inst) = self.track_mut(track).and_then(|t| t.slot_mut(slot)) else {
                    return reject(format!("track {track} has no plugin in {slot}"));
                };
                // Through `set_param`, so a patch that names an id twice still
                // leaves one entry per id.
                inst.params.clear();
                for &(param, value) in &patch.params {
                    inst.set_param(param, value);
                }
                inst.state = patch.state.clone();
                let mut out = vec![
                    E::ParamsReplaced {
                        track,
                        slot,
                        params: inst.params.clone(),
                    }
                    .into(),
                    E::StateCaptured {
                        track,
                        slot,
                        state: patch.state,
                    }
                    .into(),
                ];
                if inst.sounds != patch.sounds {
                    inst.sounds = patch.sounds.clone();
                    let sounds = patch.sounds;
                    out.push(
                        E::SoundsReplaced {
                            track,
                            slot,
                            sounds,
                        }
                        .into(),
                    );
                }
                out
            }
            C::SetBypass {
                track,
                slot,
                bypass,
            } => {
                match self.track_mut(track).and_then(|t| t.slot_mut(slot)) {
                    Some(inst) => inst.bypass = bypass,
                    None => return reject(format!("track {track} has no plugin in {slot}")),
                }
                vec![E::BypassChanged {
                    track,
                    slot,
                    bypass,
                }
                .into()]
            }

            C::SetSidechain {
                track,
                slot,
                source,
            } => {
                if self.track(source).is_none() {
                    return reject(format!("no such side-chain source {source}"));
                }
                // A slot detecting its own track's signal is the degenerate case
                // of a feedback path: the detector would be listening to the
                // output it is shaping.
                if source == track {
                    return reject("a slot cannot side-chain from its own track".into());
                }
                match self.track_mut(track).and_then(|t| t.slot_mut(slot)) {
                    Some(inst) => inst.sidechain = Some(source),
                    None => return reject(format!("track {track} has no plugin in {slot}")),
                }
                vec![E::SidechainChanged {
                    track,
                    slot,
                    source: Some(source),
                }
                .into()]
            }
            C::ClearSidechain { track, slot } => {
                match self.track_mut(track).and_then(|t| t.slot_mut(slot)) {
                    Some(inst) => inst.sidechain = None,
                    None => return reject(format!("track {track} has no plugin in {slot}")),
                }
                vec![E::SidechainChanged {
                    track,
                    slot,
                    source: None,
                }
                .into()]
            }

            C::SetOversampling {
                track,
                slot,
                times,
                only_exporting,
            } => {
                if !Oversampling::TIMES.contains(&times) {
                    return reject(format!("oversampling is 1, 2, 4 or 8 times, not {times}"));
                }
                let oversampling = Oversampling {
                    times,
                    only_exporting,
                };
                match self.track_mut(track).and_then(|t| t.slot_mut(slot)) {
                    Some(inst) if inst.plugin.shapes_notes() => {
                        return reject("an effect for notes has no sound to oversample".into())
                    }
                    Some(inst) if !inst.plugin.oversamples() => {
                        return reject("a split is not oversampled, but what is on its parts can be".into())
                    }
                    Some(inst) if inst.oversampling == oversampling => return vec![],
                    Some(inst) => inst.oversampling = oversampling,
                    None => return reject(format!("track {track} has no plugin in {slot}")),
                }
                vec![E::OversamplingChanged {
                    track,
                    slot,
                    oversampling,
                }
                .into()]
            }

            C::SetSoundFont { track, slot, path } => {
                let Some(inst) = self.track_mut(track).and_then(|t| t.slot_mut(slot)) else {
                    return reject(format!("track {track} has no plugin in {slot}"));
                };
                let plugin = PluginRef::SoundFont { path };
                if !inst.plugin.same_processor(&plugin) {
                    return reject(format!(
                        "the plugin in {slot} is not the SoundFont player; insert one instead"
                    ));
                }
                if inst.plugin == plugin {
                    return vec![];
                }
                inst.plugin = plugin.clone();
                vec![E::Repointed {
                    track,
                    slot,
                    plugin,
                }
                .into()]
            }

            C::MoveFx { track, from, to } => {
                if self.track(track).is_none() {
                    return reject(format!("no such track {track}"));
                }
                // An out-of-range or identity move records nothing: no event, so
                // no undo entry for a gesture that changed nothing.
                match self.move_fx(track, from, to) {
                    Some(to) => vec![E::FxReordered { track, from, to }.into()],
                    None => vec![],
                }
            }

            C::PlaceFx {
                track,
                from,
                within,
                to,
            } => {
                let Some(t) = self.track_mut(track) else {
                    return reject(format!("no such track {track}"));
                };
                if from >= t.fx.len() {
                    return reject(format!(
                        "track {track} has no plugin in {}",
                        PluginSlot::Fx(from)
                    ));
                }
                if let Some(why) = t.cannot_place(from, within) {
                    return reject(why);
                }
                match t.place_fx(from, within, to) {
                    Some(_) => vec![E::FxPlaced {
                        track,
                        from,
                        within,
                        to,
                    }
                    .into()],
                    None => vec![],
                }
            }
        }
    }

    pub(crate) fn fold_plugin(&mut self, ev: &PluginEvent) {
        use PluginEvent as E;
        match ev {
            // Both arms go through the same helpers `apply` used, so a folding
            // client cannot end up with a different chain than the model.
            E::Inserted {
                track,
                slot,
                id,
                plugin,
            } => {
                self.insert_plugin(*track, *slot, PluginInstance::new(*id, plugin.clone()));
            }
            E::Removed { track, slot } => self.remove_plugin(*track, *slot),
            E::ParamChanged {
                track,
                slot,
                param,
                value,
            } => {
                if let Some(inst) = self.track_mut(*track).and_then(|t| t.slot_mut(*slot)) {
                    inst.set_param(*param, *value);
                }
            }
            E::ParamsReplaced {
                track,
                slot,
                params,
            } => {
                if let Some(inst) = self.track_mut(*track).and_then(|t| t.slot_mut(*slot)) {
                    inst.params = params.clone();
                }
            }
            E::BypassChanged {
                track,
                slot,
                bypass,
            } => {
                if let Some(inst) = self.track_mut(*track).and_then(|t| t.slot_mut(*slot)) {
                    inst.bypass = *bypass;
                }
            }
            E::SidechainChanged {
                track,
                slot,
                source,
            } => {
                if let Some(inst) = self.track_mut(*track).and_then(|t| t.slot_mut(*slot)) {
                    inst.sidechain = *source;
                }
            }
            E::OversamplingChanged {
                track,
                slot,
                oversampling,
            } => {
                if let Some(inst) = self.track_mut(*track).and_then(|t| t.slot_mut(*slot)) {
                    inst.oversampling = *oversampling;
                }
            }
            E::FxReordered { track, from, to } => {
                self.move_fx(*track, *from, *to);
            }
            E::FxPlaced {
                track,
                from,
                within,
                to,
            } => {
                if let Some(t) = self.track_mut(*track) {
                    t.place_fx(*from, *within, *to);
                }
            }
            E::Repointed {
                track,
                slot,
                plugin,
            } => {
                if let Some(inst) = self.track_mut(*track).and_then(|t| t.slot_mut(*slot)) {
                    inst.plugin = plugin.clone();
                }
            }
            E::StateCaptured { track, slot, state } => {
                if let Some(inst) = self.track_mut(*track).and_then(|t| t.slot_mut(*slot)) {
                    inst.state = state.clone();
                }
            }
            E::SoundsReplaced {
                track,
                slot,
                sounds,
            } => {
                if let Some(inst) = self.track_mut(*track).and_then(|t| t.slot_mut(*slot)) {
                    inst.sounds = sounds.clone();
                }
            }
        }
    }

    /// Record `state` as the plugin in `slot`'s opaque patch, and return the
    /// event that puts a client's copy in the same place.
    ///
    /// **Not a command.** The user did not do this — the save flow did, by
    /// asking each live plugin for its chunk — so it must not land on the undo
    /// stack, and there is no palette entry for it. It still produces an event,
    /// because a second client's copy of the document has to agree.
    pub fn capture_plugin_state(
        &mut self,
        track: TrackId,
        slot: PluginSlot,
        state: Option<State>,
    ) -> Option<Event> {
        let inst = self.track_mut(track).and_then(|t| t.slot_mut(slot))?;
        if inst.state == state {
            return None;
        }
        inst.state = state.clone();
        Some(PluginEvent::StateCaptured { track, slot, state }.into())
    }

    /// Give every processor a number of its own, where a project was saved with
    /// one number on several: copying effects between strips did that until
    /// 2026-12-27, and the engine refuses such a graph.
    ///
    /// The first to have a number keeps it. Lanes and controller bindings name
    /// a processor on their own track, so those of a track whose processor is
    /// renumbered follow it, unless the one that kept the number is there too.
    pub(crate) fn part_processors(&mut self) {
        let mut ids = IdAlloc::new();
        ids.observe(self);
        let mut first: HashMap<ProcessorId, TrackId> = HashMap::new();
        let mut moved: HashMap<(TrackId, ProcessorId), ProcessorId> = HashMap::new();
        for t in self.strips_mut() {
            let track = t.id;
            for p in t.instrument.iter_mut().chain(&mut t.fx) {
                let Some(&holder) = first.get(&p.id) else {
                    first.insert(p.id, track);
                    continue;
                };
                let fresh = ids.processor();
                if holder != track {
                    moved.entry((track, p.id)).or_insert(fresh);
                }
                p.id = fresh;
            }
        }
        if moved.is_empty() {
            return;
        }
        let follow = |track: TrackId, target: &mut AutomationTarget| {
            if let AutomationTarget::PluginParam { processor, .. }
            | AutomationTarget::PluginBypass { processor } = target
            {
                if let Some(fresh) = moved.get(&(track, *processor)) {
                    *processor = *fresh;
                }
            }
        };
        for t in self.strips_mut() {
            let track = t.id;
            t.lanes.iter_mut().for_each(|l| follow(track, &mut l.target));
        }
        for t in self.strips_mut() {
            let track = t.id;
            for w in t.fx.iter_mut().filter_map(|p| p.within.as_mut()) {
                w.split = moved.get(&(track, w.split)).copied().unwrap_or(w.split);
            }
        }
        for b in &mut self.cc_bindings {
            follow(b.track, &mut b.target);
        }
    }

    /// Put `instance` in `slot`. The single source of truth for an insert,
    /// called from both `apply` and `fold` so the two cannot diverge.
    ///
    /// Filling the instrument slot *replaces* whatever was there — the picker
    /// swaps an instrument with a bare insert, no remove first — so this is the
    /// only place the replaced instrument's references get dropped.
    fn insert_plugin(&mut self, track: TrackId, slot: PluginSlot, instance: PluginInstance) {
        match slot {
            PluginSlot::Instrument => {
                let old = self
                    .track(track)
                    .and_then(|t| t.instrument.as_ref())
                    .map(|i| i.id);
                if let Some(old) = old {
                    self.drop_processor_refs(track, old);
                }
                if let Some(t) = self.track_mut(track) {
                    t.instrument = Some(instance);
                }
            }
            PluginSlot::Fx(at) => {
                if let Some(t) = self.track_mut(track) {
                    // Clamped: `at == len` is the append convention. Before one
                    // that is in a part of a split, it is in that part too.
                    let at = at.min(t.fx.len());
                    let mut instance = instance;
                    if crate::split::fits_a_part(&instance.plugin) {
                        instance.within = t.fx.get(at).and_then(|p| p.within);
                    }
                    t.fx.insert(at, instance);
                    t.tidy_fx();
                }
            }
        }
    }

    /// Empty `slot`, dropping every persistent reference to what was in it. The
    /// single source of truth for a remove, shared by `apply` and `fold`.
    ///
    /// Surviving plugins keep their ids however far they shift, so nothing but
    /// the removed one's references is touched.
    fn remove_plugin(&mut self, track: TrackId, slot: PluginSlot) {
        let removed = match slot {
            PluginSlot::Instrument => self
                .track_mut(track)
                .and_then(|t| t.instrument.take())
                .map(|i| vec![i.id])
                .unwrap_or_default(),
            // A split goes with what is in it: that has no sound to work on
            // any more.
            PluginSlot::Fx(i) => self.track_mut(track).map_or_else(Vec::new, |t| {
                let whole = t.whole_of(i);
                t.fx.drain(whole).map(|p| p.id).collect()
            }),
        };
        for removed in removed {
            self.drop_processor_refs(track, removed);
        }
    }

    /// Move the insert at `from` to `to` (clamped to the last slot — the
    /// `remove(from); insert(to)` convention). Returns where it landed, or
    /// `None` for a no-op.
    ///
    /// **A reorder touches nothing else.** Every persistent reference names a
    /// [`ProcessorId`], so a permutation of the chain leaves them all resolving
    /// to the same plugins; the instance carries its own params, bypass and
    /// state, so those travel with it.
    fn move_fx(&mut self, track: TrackId, from: usize, to: usize) -> Option<usize> {
        let t = self.track_mut(track)?;
        if from >= t.fx.len() {
            return None;
        }
        let to = to.min(t.fx.len() - 1);
        if from == to {
            return None;
        }
        // It takes the place of the one that is at `to`, which is in a part of a
        // split or is not, and that one moves over to where it came from.
        let within = t.fx[to].within;
        if t.fx.iter().all(|p| p.within.is_none()) {
            let inst = t.fx.remove(from);
            t.fx.insert(to, inst);
            return Some(to);
        }
        let id = t.fx[to].id;
        let row = t.row_of(within).filter(|i| *i != from);
        let nth = row.map(|i| t.fx[i].id).position(|p| p == id)?;
        t.place_fx(from, within, nth + usize::from(to > from)).map(|_| to)
    }
}

// ---------------------------------------------------------------------------
// diff support
// ---------------------------------------------------------------------------

use crate::diff::emit;

/// Diff the instrument slot. A change in *which* processor fills it rebuilds the
/// slot; the same one in place only diffs its patch.
pub(crate) fn diff_instrument(
    events: &mut Vec<Event>,
    work: &mut Document,
    id: TrackId,
    nt: &Track,
) {
    let wt = work.track(id).expect("track present");
    // Identity includes the id: the same plugin with a different id is a
    // different processor, and rebuilding is what re-establishes that id. The
    // same processor reading a different file is *not* a rebuild — that would
    // drop its automation — but a repoint.
    let (same, repoint) = match (&wt.instrument, &nt.instrument) {
        (Some(a), Some(b)) => (
            a.plugin.same_processor(&b.plugin) && a.id == b.id,
            a.plugin != b.plugin,
        ),
        (None, None) => (true, false),
        _ => (false, false),
    };
    let slot = PluginSlot::Instrument;
    match (&nt.instrument, same) {
        (Some(inst), false) => {
            emit(
                events,
                work,
                PluginEvent::Inserted {
                    track: id,
                    slot,
                    id: inst.id,
                    plugin: inst.plugin.clone(),
                }
                .into(),
            );
            sync_plugin_state(events, work, id, slot, inst);
        }
        (None, false) => emit(
            events,
            work,
            PluginEvent::Removed { track: id, slot }.into(),
        ),
        (Some(inst), true) => {
            if repoint {
                emit(
                    events,
                    work,
                    PluginEvent::Repointed {
                        track: id,
                        slot,
                        plugin: inst.plugin.clone(),
                    }
                    .into(),
                );
            }
            sync_plugin_state(events, work, id, slot, inst)
        }
        (None, true) => {}
    }
}

/// Diff the fx chain. If the sequence of `(ref, id)` pairs matches position for
/// position, each slot's patch is diffed in place — so the common edit (turn a
/// knob) stays one event. Any structural change rebuilds the chain instead,
/// which is unambiguously correct where a positional diff would have to guess
/// whether a plugin moved or was replaced.
pub(crate) fn diff_fx(events: &mut Vec<Event>, work: &mut Document, id: TrackId, nt: &Track) {
    let wt = work.track(id).expect("track present").clone();
    let refs_match = wt.fx.len() == nt.fx.len()
        && wt
            .fx
            .iter()
            .zip(&nt.fx)
            .all(|(a, b)| {
                a.plugin.same_processor(&b.plugin) && a.id == b.id && a.within == b.within
            });

    if refs_match {
        for (i, inst) in nt.fx.iter().enumerate() {
            let slot = PluginSlot::Fx(i);
            if wt.fx[i].plugin != inst.plugin {
                emit(
                    events,
                    work,
                    PluginEvent::Repointed {
                        track: id,
                        slot,
                        plugin: inst.plugin.clone(),
                    }
                    .into(),
                );
            }
            sync_plugin_state(events, work, id, slot, inst);
        }
        return;
    }
    // Removing slot 0 repeatedly shifts the rest down, so this empties the chain.
    // One that is a split takes several with it.
    while work.track(id).is_some_and(|t| !t.fx.is_empty()) {
        emit(
            events,
            work,
            PluginEvent::Removed {
                track: id,
                slot: PluginSlot::Fx(0),
            }
            .into(),
        );
    }
    for (i, inst) in nt.fx.iter().enumerate() {
        let slot = PluginSlot::Fx(i);
        emit(
            events,
            work,
            PluginEvent::Inserted {
                track: id,
                slot,
                id: inst.id,
                plugin: inst.plugin.clone(),
            }
            .into(),
        );
        // At the end of the list, which is where the last so far belongs
        // whatever it is in.
        if inst.within.is_some() {
            emit(
                events,
                work,
                PluginEvent::FxPlaced {
                    track: id,
                    from: i,
                    within: inst.within,
                    to: usize::MAX,
                }
                .into(),
            );
        }
        sync_plugin_state(events, work, id, slot, inst);
    }
}

/// Emit the deltas that bring the plugin already in `slot` to `target`'s patch:
/// parameters, bypass, side-chain, state chunk.
fn sync_plugin_state(
    events: &mut Vec<Event>,
    work: &mut Document,
    track: TrackId,
    slot: PluginSlot,
    target: &PluginInstance,
) {
    // Parameters, granularly where possible. An id the working copy lacks reads
    // as `None` and so differs, which covers everything `target` has.
    let stale = work
        .track(track)
        .and_then(|t| t.slot(slot))
        .is_some_and(|i| {
            i.params
                .iter()
                .any(|(p, _)| !target.params.iter().any(|(q, _)| q == p))
        });
    if stale {
        // The working copy holds a parameter `target` does not, and no granular
        // event can unset one — replace the list. Reached by undoing the first
        // tweak of a knob, and by little else.
        emit(
            events,
            work,
            PluginEvent::ParamsReplaced {
                track,
                slot,
                params: target.params.clone(),
            }
            .into(),
        );
    } else {
        for &(param, value) in &target.params {
            let cur = work
                .track(track)
                .and_then(|t| t.slot(slot))
                .and_then(|i| i.param(param));
            if cur != Some(value) {
                emit(
                    events,
                    work,
                    PluginEvent::ParamChanged {
                        track,
                        slot,
                        param,
                        value,
                    }
                    .into(),
                );
            }
        }
    }
    let cur = work
        .track(track)
        .and_then(|t| t.slot(slot))
        .map(|i| i.bypass);
    if cur != Some(target.bypass) {
        emit(
            events,
            work,
            PluginEvent::BypassChanged {
                track,
                slot,
                bypass: target.bypass,
            }
            .into(),
        );
    }
    let cur = work
        .track(track)
        .and_then(|t| t.slot(slot))
        .and_then(|i| i.sidechain);
    if cur != target.sidechain {
        emit(
            events,
            work,
            PluginEvent::SidechainChanged {
                track,
                slot,
                source: target.sidechain,
            }
            .into(),
        );
    }
    let cur = work
        .track(track)
        .and_then(|t| t.slot(slot))
        .map(|i| i.oversampling);
    if cur != Some(target.oversampling) {
        emit(
            events,
            work,
            PluginEvent::OversamplingChanged {
                track,
                slot,
                oversampling: target.oversampling,
            }
            .into(),
        );
    }
    // The chunk travels, so opening a project restores every patch on the
    // client's copy too.
    let cur = work
        .track(track)
        .and_then(|t| t.slot(slot))
        .and_then(|i| i.state.clone());
    if cur != target.state {
        emit(
            events,
            work,
            PluginEvent::StateCaptured {
                track,
                slot,
                state: target.state.clone(),
            }
            .into(),
        );
    }
    let cur = work.track(track).and_then(|t| t.slot(slot));
    if cur.is_some_and(|i| i.sounds != target.sounds) {
        let sounds = target.sounds.clone();
        let changed = PluginEvent::SoundsReplaced {
            track,
            slot,
            sounds,
        };
        emit(events, work, changed.into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A track with a SoundFont instrument whose cutoff is automated and
    /// turned — everything a repoint must keep.
    fn soundfont_track() -> Document {
        use crate::automation::{AutomationCommand, AutomationTarget};
        use crate::ids::LaneId;
        use crate::track::{TrackCommand, TrackKind};
        let mut d = Document::default();
        let script: [crate::document::Command; 4] = [
            TrackCommand::Add {
                id: TrackId(1),
                kind: TrackKind::Midi,
                name: "keys".into(),
            }
            .into(),
            PluginCommand::Insert {
                track: TrackId(1),
                slot: PluginSlot::Instrument,
                id: ProcessorId(7),
                plugin: PluginRef::soundfont("/banks/a.sf2"),
            }
            .into(),
            PluginCommand::SetParam {
                track: TrackId(1),
                slot: PluginSlot::Instrument,
                param: 15,
                value: 900.0,
            }
            .into(),
            AutomationCommand::AddLane {
                track: TrackId(1),
                lane: LaneId(3),
                target: AutomationTarget::PluginParam {
                    processor: ProcessorId(7),
                    param: 15,
                },
                default: 900.0,
                scale: Some(applause_plugin::Scale::new(20.0, 20_000.0).logarithmic()),
            }
            .into(),
        ];
        for cmd in script {
            let evs = d.apply(cmd);
            assert!(!evs.iter().any(Event::is_rejection), "{evs:?}");
        }
        d
    }

    #[test]
    fn a_soundfont_slot_changes_file_and_keeps_its_patch_and_its_lanes() {
        let mut d = soundfont_track();
        let evs = d.apply(PluginCommand::SetSoundFont {
            track: TrackId(1),
            slot: PluginSlot::Instrument,
            path: "/banks/b.sf2".into(),
        });
        assert_eq!(evs.len(), 1, "{evs:?}");
        let t = d.track(TrackId(1)).unwrap();
        let inst = t.instrument.as_ref().unwrap();
        assert_eq!(inst.plugin, PluginRef::soundfont("/banks/b.sf2"));
        assert_eq!(inst.id, ProcessorId(7));
        assert_eq!(inst.params, vec![(15, 900.0)]);
        assert_eq!(t.lanes.len(), 1, "the lane on its cutoff survived");

        // And the undo of it — a diff back — keeps them too, rather than
        // rebuilding the slot (which would drop the lane).
        let before = soundfont_track();
        let back = crate::diff::diff(&d, &before);
        assert!(
            !back.iter().any(|e| matches!(
                e,
                Event::Plugin(PluginEvent::Inserted { .. } | PluginEvent::Removed { .. })
            )),
            "a repoint, not a rebuild: {back:?}"
        );
        let mut undone = d.clone();
        for e in &back {
            undone.fold(e);
        }
        assert_eq!(undone, before);
    }

    #[test]
    fn only_the_soundfont_player_can_be_pointed_at_a_file() {
        let mut d = soundfont_track();
        d.apply(PluginCommand::Insert {
            track: TrackId(1),
            slot: PluginSlot::Instrument,
            id: ProcessorId(8),
            plugin: PluginRef::Builtin(BuiltinId::PolySynth),
        });
        let evs = d.apply(PluginCommand::SetSoundFont {
            track: TrackId(1),
            slot: PluginSlot::Instrument,
            path: "/banks/b.sf2".into(),
        });
        assert!(evs.iter().any(Event::is_rejection), "{evs:?}");
        // And the same file again is not an edit at all.
        let mut d = soundfont_track();
        let evs = d.apply(PluginCommand::SetSoundFont {
            track: TrackId(1),
            slot: PluginSlot::Instrument,
            path: "/banks/a.sf2".into(),
        });
        assert!(evs.is_empty(), "{evs:?}");
    }
    use crate::automation::AutomationCommand;
    use crate::ids::LaneId;
    use crate::track::{TrackCommand, TrackKind};

    fn doc() -> Document {
        let mut d = Document::default();
        d.apply(TrackCommand::Add {
            id: TrackId(1),
            kind: TrackKind::Midi,
            name: "synth".into(),
        });
        d
    }

    fn insert(d: &mut Document, id: u64, slot: PluginSlot, plugin: BuiltinId) -> Vec<Event> {
        d.apply(PluginCommand::Insert {
            track: TrackId(1),
            slot,
            id: ProcessorId(id),
            plugin: PluginRef::Builtin(plugin),
        })
    }

    #[test]
    fn a_project_saved_with_one_number_on_several_opens_with_a_number_each() {
        let mut d = doc();
        d.apply(TrackCommand::Add {
            id: TrackId(2),
            kind: TrackKind::Audio,
            name: "vox".into(),
        });
        for (i, plugin) in [BuiltinId::Eq, BuiltinId::Compressor, BuiltinId::Reverb]
            .into_iter()
            .enumerate()
        {
            insert(&mut d, 14, PluginSlot::Fx(i), plugin);
        }
        d.apply(PluginCommand::Insert {
            track: TrackId(2),
            slot: PluginSlot::Fx(0),
            id: ProcessorId(14),
            plugin: PluginRef::Builtin(BuiltinId::Delay),
        });
        for track in [1, 2] {
            d.apply(AutomationCommand::AddLane {
                track: TrackId(track),
                lane: LaneId(track),
                target: AutomationTarget::PluginParam {
                    processor: ProcessorId(14),
                    param: 0,
                },
                default: 0.0,
                scale: Some(applause_plugin::Scale::new(0.0, 1.0)),
            });
        }

        let (back, _) = crate::file::read_json(&crate::file::to_json(&d)).unwrap();
        let ids = |n| -> Vec<u64> {
            let t = back.track(TrackId(n)).unwrap();
            t.fx.iter().map(|p| p.id.0).collect()
        };
        assert_eq!((ids(1), ids(2)), (vec![14, 15, 16], vec![17]));
        let aimed = |n| back.track(TrackId(n)).unwrap().lanes[0].target;
        assert!(aimed(1).targets_processor(ProcessorId(14)));
        assert!(aimed(2).targets_processor(ProcessorId(17)), "it is on its own track's");
        // And one that has nothing wrong with it is left as it is.
        let (again, _) = crate::file::read_json(&crate::file::to_json(&back)).unwrap();
        assert_eq!(again, back);
    }

    #[test]
    fn reordering_leaves_every_reference_resolving_to_the_same_plugin() {
        // The whole point of ProcessorId. A lane aimed at the plugin that starts
        // at slot 0 must still drive it once it is at slot 2.
        let mut d = doc();
        insert(&mut d, 1, PluginSlot::Fx(0), BuiltinId::Delay);
        insert(&mut d, 2, PluginSlot::Fx(1), BuiltinId::Reverb);
        insert(&mut d, 3, PluginSlot::Fx(2), BuiltinId::Gain);
        d.apply(AutomationCommand::AddLane {
            track: TrackId(1),
            lane: LaneId(10),
            target: AutomationTarget::PluginParam {
                processor: ProcessorId(1),
                param: 4,
            },
            default: 0.0,
            scale: Some(applause_plugin::Scale::new(0.0, 1.0)),
        });

        d.apply(PluginCommand::MoveFx {
            track: TrackId(1),
            from: 0,
            to: 2,
        });

        let t = d.track(TrackId(1)).unwrap();
        assert_eq!(
            t.fx.iter().map(|f| f.id.0).collect::<Vec<_>>(),
            vec![2, 3, 1]
        );
        assert_eq!(t.lanes.len(), 1, "the lane survives a reorder untouched");
        assert!(matches!(
            t.lanes[0].target,
            AutomationTarget::PluginParam {
                processor: ProcessorId(1),
                param: 4
            }
        ));
    }

    #[test]
    fn removing_a_plugin_takes_its_lanes_with_it() {
        // A lane naming an id that will never resolve again is a lane that
        // silently drives nothing — the failure that looks like a UI bug.
        let mut d = doc();
        insert(&mut d, 1, PluginSlot::Fx(0), BuiltinId::Delay);
        insert(&mut d, 2, PluginSlot::Fx(1), BuiltinId::Reverb);
        for (lane, processor) in [(10u64, 1u64), (11, 2)] {
            d.apply(AutomationCommand::AddLane {
                track: TrackId(1),
                lane: LaneId(lane),
                target: AutomationTarget::PluginParam {
                    processor: ProcessorId(processor),
                    param: 0,
                },
                default: 0.0,
                scale: Some(applause_plugin::Scale::new(0.0, 1.0)),
            });
        }

        d.apply(PluginCommand::Remove {
            track: TrackId(1),
            slot: PluginSlot::Fx(0),
        });

        let t = d.track(TrackId(1)).unwrap();
        assert_eq!(t.lanes.len(), 1);
        assert_eq!(
            t.lanes[0].id,
            LaneId(11),
            "only the surviving plugin's lane is left"
        );
    }

    #[test]
    fn swapping_the_instrument_drops_the_old_ones_refs() {
        // The picker swaps an instrument with a bare Insert — no Remove first —
        // so this arm is the only chance to clean up.
        let mut d = doc();
        insert(&mut d, 1, PluginSlot::Instrument, BuiltinId::PolySynth);
        d.apply(AutomationCommand::AddLane {
            track: TrackId(1),
            lane: LaneId(10),
            target: AutomationTarget::PluginParam {
                processor: ProcessorId(1),
                param: 0,
            },
            default: 0.0,
            scale: Some(applause_plugin::Scale::new(0.0, 1.0)),
        });

        insert(&mut d, 2, PluginSlot::Instrument, BuiltinId::PolySynth);

        assert!(d.track(TrackId(1)).unwrap().lanes.is_empty());
    }

    #[test]
    fn a_slot_cannot_sidechain_from_its_own_track() {
        let mut d = doc();
        insert(&mut d, 1, PluginSlot::Fx(0), BuiltinId::Compressor);
        let evs = d.apply(PluginCommand::SetSidechain {
            track: TrackId(1),
            slot: PluginSlot::Fx(0),
            source: TrackId(1),
        });
        assert!(matches!(evs.as_slice(), [Event::Rejected { .. }]));
        assert_eq!(d.track(TrackId(1)).unwrap().fx[0].sidechain, None);
    }

    #[test]
    fn an_identity_move_records_nothing() {
        let mut d = doc();
        insert(&mut d, 1, PluginSlot::Fx(0), BuiltinId::Delay);
        assert!(d
            .apply(PluginCommand::MoveFx {
                track: TrackId(1),
                from: 0,
                to: 0
            })
            .is_empty());
        assert!(d
            .apply(PluginCommand::MoveFx {
                track: TrackId(1),
                from: 9,
                to: 0
            })
            .is_empty());
    }

    #[test]
    fn params_upsert_rather_than_accumulate() {
        let mut d = doc();
        insert(&mut d, 1, PluginSlot::Fx(0), BuiltinId::Delay);
        for v in [0.1, 0.2, 0.3] {
            d.apply(PluginCommand::SetParam {
                track: TrackId(1),
                slot: PluginSlot::Fx(0),
                param: 7,
                value: v,
            });
        }
        assert_eq!(d.track(TrackId(1)).unwrap().fx[0].params, vec![(7, 0.3)]);
    }

    /// What a new string instrument is, is said in the project, every parameter
    /// of it; what is put in by an event alone, as an old project's were, says
    /// nothing and is what the parameters are made as; and folding what
    /// inserting emits makes the same document.
    #[test]
    fn a_new_string_instrument_says_what_it_is() {
        let mut d = doc();
        let events = insert(&mut d, 1, PluginSlot::Instrument, BuiltinId::Strings);
        let said = d
            .track(TrackId(1))
            .unwrap()
            .instrument
            .clone()
            .unwrap()
            .params;
        let fresh = applause_dsp::fresh(BuiltinId::Strings);
        assert!(fresh.len() > 200);
        assert_eq!(said.len(), fresh.len());
        assert!(said
            .iter()
            .zip(&fresh)
            .all(|(a, b)| a.0 == b.0 && a.1 == f64::from(b.1)));
        let mut folded = doc();
        events.iter().for_each(|e| folded.fold(e));
        assert_eq!(folded, d);
        let mut old = doc();
        old.fold(&events[0]);
        assert!(old
            .track(TrackId(1))
            .unwrap()
            .instrument
            .clone()
            .unwrap()
            .params
            .is_empty());
        // Nothing else has anything to say.
        let events = insert(&mut d, 2, PluginSlot::Fx(0), BuiltinId::Delay);
        assert_eq!(events.len(), 1);
        assert!(d.track(TrackId(1)).unwrap().fx[0].params.is_empty());
    }

    #[test]
    fn a_state_chunk_survives_a_json_round_trip_as_base64() {
        let mut inst = PluginInstance::new(ProcessorId(1), PluginRef::Builtin(BuiltinId::Delay));
        inst.state = Some((0u8..=255).collect());
        let json = serde_json::to_string(&inst).unwrap();
        assert!(
            json.contains("\"state\":\""),
            "written as a base64 string, not an array: {json}"
        );
        assert_eq!(serde_json::from_str::<PluginInstance>(&json).unwrap(), inst);
    }

    #[test]
    fn capturing_state_is_idempotent_and_off_the_undo_stack() {
        let mut d = doc();
        insert(&mut d, 1, PluginSlot::Fx(0), BuiltinId::Delay);
        let slot = PluginSlot::Fx(0);
        assert!(d
            .capture_plugin_state(TrackId(1), slot, Some([1, 2, 3].into()))
            .is_some());
        assert!(
            d.capture_plugin_state(TrackId(1), slot, Some([1, 2, 3].into()))
                .is_none(),
            "an unchanged chunk is not a change"
        );
        assert_eq!(
            d.track(TrackId(1)).unwrap().fx[0].state,
            Some([1, 2, 3].into())
        );
    }
}
