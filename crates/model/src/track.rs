//! **Tracks** — a mixer strip that is also a bus.
//!
//! One type covers what other DAWs split into tracks, buses, groups and VCAs:
//! a [`Track`] has a fader, a pan, a route, an optional instrument, an fx chain,
//! clips, and automation lanes, and anything it lacks it simply leaves empty. A
//! bus is a track with no clips; a VCA master is a track other tracks name.
//!
//! Removing one is the interesting verb. A track is referenced from six places —
//! other tracks' routes and sends, VCA assignments, plugin side-chains — and
//! every one of those references must go with it, each as its own event, or a
//! folding client keeps a strip pointed at a track that no longer exists.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::automation::AutomationLane;
use crate::clip::{AudioClip, AudioSource, Clip};
use crate::command::Commands;
use crate::document::{reject, Document, Event};
use crate::drums::Drums;
use crate::harmony::Use;
use crate::ids::{ClipId, LaneId, ProcessorId, TrackId, VersionId};
use crate::list::List;
use crate::looper::Loop;
use crate::plugin::{PluginInstance, PluginSlot};
use crate::routing::{OutOf, Route, RoutingEvent, Send};
use crate::versions::Version;

/// What a track is for. Purely descriptive — the model imposes no difference in
/// what a track may hold, and the engine reads it only to decide what to record.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, Serialize, Deserialize)]
pub enum TrackKind {
    /// A MIDI instrument track: notes into an instrument plugin.
    #[default]
    Midi,
    /// An audio track: records input, plays stacked clips.
    Audio,
    /// A bus: no source of its own, just sums what routes into it.
    Bus,
}

/// A track's colour, as 8-bit sRGB.
///
/// For the eye only: the header, the strip and the clips wear it, so a track
/// can be found by colour. No engine reads it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub struct Colour(pub u8, pub u8, pub u8);

impl Colour {
    /// `#rrggbb`.
    pub fn hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.0, self.1, self.2)
    }

    /// `#rrggbb` or `rrggbb`, in either case.
    pub fn parse(text: &str) -> Option<Colour> {
        let digits = text.trim().trim_start_matches('#');
        if digits.len() != 6 || !digits.is_ascii() {
            return None;
        }
        let byte = |i: usize| u8::from_str_radix(&digits[i..i + 2], 16).ok();
        Some(Colour(byte(0)?, byte(2)?, byte(4)?))
    }
}

/// One track.
///
/// Field order mirrors the engine's node so the two read alike, minus the
/// realtime-only state (smoothed gain, compiled events, capture latches) that
/// belongs to [`applause_engine`](https://docs.rs/applause-engine) and not here.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Track {
    pub id: TrackId,
    pub name: String,
    pub kind: TrackKind,

    pub gain_db: f32,
    pub pan: f32,
    /// How wide its stereo is, before the pan places it: 1 is as it came, 0
    /// is mono, 2 has twice the difference between the sides.
    #[serde(default = "as_it_came", skip_serializing_if = "is_as_it_came")]
    pub width: f32,
    /// The two shelves at the end of its chain.
    #[serde(default, skip_serializing_if = "Shelves::is_untouched")]
    pub shelves: Shelves,
    pub mute: bool,
    pub solo: bool,
    pub arm: bool,
    /// Input/trim gain in dB, applied pre-FX for gain-staging.
    #[serde(default)]
    pub input_trim_db: f32,
    /// Polarity (phase) invert of the track input.
    #[serde(default)]
    pub polarity: bool,
    /// Stays audible while *other* tracks are soloed (Ardour's "solo isolate").
    /// Independent of `solo`.
    #[serde(default)]
    pub solo_isolate: bool,
    /// Not part of the song but something to hold it up to, a finished recording as a
    /// rule: heard only instead of the song and when that is asked for
    /// ([`SessionPrefs::monitor_reference`](crate::prefs::SessionPrefs::monitor_reference)),
    /// past the master channel, and never in what is exported.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reference: bool,
    /// The pair of outputs of the sound card it goes straight to, past the master and not
    /// in the song, as a mix for somebody's headphones does: 1 is outputs 3 and 4, the one
    /// after that 2. `None`, and for a reference always, is where its route goes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outputs: Option<u8>,
    /// A VCA master: another track whose fader scales this one's gain, without
    /// routing any audio.
    #[serde(default)]
    pub vca: Option<TrackId>,

    pub route: Route,
    /// Extra scaled destinations beyond `route`.
    #[serde(default)]
    pub sends: Vec<Send>,
    /// What a bus has of another track's instrument, besides what is sent to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hears: Option<OutOf>,

    pub instrument: Option<PluginInstance>,
    #[serde(default)]
    pub fx: Vec<PluginInstance>,

    #[serde(default)]
    pub clips: List<Clip>,
    #[serde(default)]
    pub audio_clips: List<AudioClip>,
    #[serde(default)]
    pub lanes: List<AutomationLane>,

    /// Inactive alternate audio takes (comping): parked out of `audio_clips` so
    /// only the *active* take of each group reaches the timeline and the engine.
    #[serde(default)]
    pub takes: List<AudioClip>,
    /// The MIDI analogue of [`takes`](Self::takes).
    #[serde(default)]
    pub midi_takes: List<Clip>,

    /// What it wears on screen. `None` is the frontend's colour for its kind.
    #[serde(default)]
    pub colour: Option<Colour>,

    /// Whether its notes count when the song's chords are worked out: up to
    /// the analysis, or decided by hand. See [`crate::harmony`].
    #[serde(default, skip_serializing_if = "is_auto")]
    pub harmony: Use,

    /// The keys whose notes in its clips are not played: the lanes of a drum roll
    /// that are muted. What is played on them by hand is heard.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub hushed: BTreeSet<u8>,

    /// Whether it goes by the song's tuning. Left to itself, unless it is drums:
    /// see [`crate::tuning`].
    #[serde(default, skip_serializing_if = "is_auto")]
    pub tuned: Use,

    /// Its place in a drum kit, if somebody has said it is drums. `None` is up
    /// to whoever draws it. See [`crate::drums`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drums: Option<Box<Drums>>,

    /// What it can play round and round, in the order of their slots. See
    /// [`crate::looper`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub loops: Vec<Loop>,

    /// The other timelines it could have, and which of them it does: none, on
    /// most tracks. See [`crate::versions`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub versions: Vec<Version>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<VersionId>,

    /// The project's LFOs and macros, which only the master channel has. See
    /// [`crate::movers`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub movers: Vec<crate::movers::Mover>,
}

/// Which end of the spectrum a channel's shelf lifts or lowers.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Shelf {
    Low,
    High,
}

/// How far a shelf goes either way, in decibels.
pub const SHELF_DB: f32 = 12.0;

/// The equaliser at the end of a channel's chain: how far each end is up or
/// down, in decibels, and the frequency it is halfway there at.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Shelves {
    pub low_db: f32,
    pub high_db: f32,
    pub low_hz: f32,
    pub high_hz: f32,
}

impl Default for Shelves {
    fn default() -> Self {
        Self {
            low_db: 0.0,
            high_db: 0.0,
            low_hz: 150.0,
            high_hz: 6_000.0,
        }
    }
}

impl Shelf {
    pub const BOTH: [Shelf; 2] = [Shelf::Low, Shelf::High];

    /// The frequencies it can be put at, lowest and highest.
    pub fn reach(self) -> (f32, f32) {
        match self {
            Shelf::Low => (20.0, 2_000.0),
            Shelf::High => (500.0, 20_000.0),
        }
    }
}

impl Shelves {
    /// Whether it does nothing, wherever its frequencies are.
    pub fn is_flat(&self) -> bool {
        (self.low_db, self.high_db) == (0.0, 0.0)
    }

    pub(crate) fn is_untouched(&self) -> bool {
        *self == Self::default()
    }

    pub fn db(&self, shelf: Shelf) -> f32 {
        match shelf {
            Shelf::Low => self.low_db,
            Shelf::High => self.high_db,
        }
    }

    pub fn hz(&self, shelf: Shelf) -> f32 {
        match shelf {
            Shelf::Low => self.low_hz,
            Shelf::High => self.high_hz,
        }
    }

    pub(crate) fn set(&mut self, shelf: Shelf, db: f32) {
        match shelf {
            Shelf::Low => self.low_db = db,
            Shelf::High => self.high_db = db,
        }
    }

    pub(crate) fn put(&mut self, shelf: Shelf, hz: f32) {
        match shelf {
            Shelf::Low => self.low_hz = hz,
            Shelf::High => self.high_hz = hz,
        }
    }

    /// What says all of it of the channel `id`.
    pub(crate) fn events(&self, id: TrackId) -> [TrackEvent; 4] {
        let [low, high] = Shelf::BOTH.map(|shelf| {
            let (db, hz) = (self.db(shelf), self.hz(shelf));
            [
                TrackEvent::ShelfChanged { id, shelf, db },
                TrackEvent::ShelfMoved { id, shelf, hz },
            ]
        });
        let ([a, b], [c, d]) = (low, high);
        [a, b, c, d]
    }
}

/// The events that give the channel `id`, which has `from`, the shelves `to`.
pub(crate) fn diff_shelves(
    events: &mut Vec<Event>,
    work: &mut Document,
    id: TrackId,
    (from, to): (Shelves, Shelves),
) {
    for (was, event) in from.events(id).into_iter().zip(to.events(id)) {
        if was != event {
            emit(events, work, event.into());
        }
    }
}

/// The widest a track's stereo can be set.
pub const WIDTH_MAX: f32 = 2.0;

/// The width that changes nothing, which is what a project that says none has.
pub(crate) fn as_it_came() -> f32 {
    1.0
}

pub(crate) fn is_as_it_came(width: &f32) -> bool {
    *width == 1.0
}

fn is_auto(u: &Use) -> bool {
    *u == Use::Auto
}

/// The last pair of outputs a track can go to: 15 and 16.
pub const LAST_PAIR: u8 = 7;

/// What a pair of outputs is called, as they are numbered on a sound card.
pub fn pair_name(pair: u8) -> String {
    let first = 2 * u32::from(pair) + 1;
    format!("Outputs {first} and {}", first + 1)
}

impl Track {
    /// Whether it is part of the song: neither what that is compared with nor what goes
    /// past it to somewhere else.
    pub fn in_song(&self) -> bool {
        !self.reference && self.outputs.is_none()
    }

    /// Whether it is known to be a drum kit, whatever it plays: somebody said so, or
    /// its instrument is one.
    pub fn is_kit(&self) -> bool {
        if self.drums.as_ref().is_some_and(|d| !d.piano) {
            return true;
        }
        self.instrument.as_ref().is_some_and(PluginInstance::is_kit)
    }

    /// A new track at engine defaults: 0 dB, centred, unmuted, routed to master,
    /// no plugins, no clips.
    pub fn new(id: TrackId, kind: TrackKind, name: String) -> Self {
        Self {
            id,
            name,
            kind,
            gain_db: 0.0,
            pan: 0.0,
            width: 1.0,
            shelves: Shelves::default(),
            mute: false,
            solo: false,
            arm: false,
            input_trim_db: 0.0,
            polarity: false,
            solo_isolate: false,
            reference: false,
            outputs: None,
            vca: None,
            route: Route::Master,
            hears: None,
            sends: Vec::new(),
            instrument: None,
            fx: Vec::new(),
            clips: List::new(),
            audio_clips: List::new(),
            lanes: List::new(),
            takes: List::new(),
            midi_takes: List::new(),
            colour: None,
            harmony: Use::Auto,
            tuned: Use::Auto,
            hushed: BTreeSet::new(),
            drums: None,
            loops: Vec::new(),
            versions: Vec::new(),
            version: None,
            movers: Vec::new(),
        }
    }

    /// Everything it plays that is audio: the clips, the alternate takes, those
    /// of its other versions, the layers of its loops, and the recordings its
    /// plugins play. Whoever loads,
    /// keeps, files or packs a project's audio asks here, so that none of them
    /// can forget a kind.
    pub fn audio_sources(&self) -> impl Iterator<Item = &AudioSource> {
        let parked = (self.versions.iter()).flat_map(|v| v.audio_clips.iter().chain(&v.takes));
        let clips = self.audio_clips.iter().chain(&self.takes).chain(parked);
        let layers = self.loops.iter().flat_map(|l| &l.layers);
        let looped = layers.filter_map(|l| l.source());
        let plugins = self.instrument.iter().chain(&self.fx);
        let played = plugins.flat_map(|p| &p.sounds);
        clips.map(|c| &c.source).chain(looped).chain(played)
    }

    pub fn audio_sources_mut(&mut self) -> impl Iterator<Item = &mut AudioSource> {
        let parked = self.versions.iter_mut();
        let parked = parked.flat_map(|v| v.audio_clips.iter_mut().chain(&mut v.takes));
        let clips = self.audio_clips.iter_mut().chain(&mut self.takes).chain(parked);
        let layers = self.loops.iter_mut().flat_map(|l| &mut l.layers);
        let looped = layers.filter_map(|l| l.source_mut());
        let plugins = self.instrument.iter_mut().chain(&mut self.fx);
        let played = plugins.flat_map(|p| &mut p.sounds);
        let clips = clips.map(|c| &mut c.source);
        clips.chain(looped).chain(played)
    }

    pub(crate) fn clip_ids(&self) -> Vec<ClipId> {
        let parked = self.versions.iter();
        let parked = parked.map(|v| (&v.clips, &v.midi_takes, &v.audio_clips, &v.takes));
        let all = parked.chain([(&self.clips, &self.midi_takes, &self.audio_clips, &self.takes)]);
        all.flat_map(|(a, b, c, d)| {
            let midi = a.iter().chain(b).map(|c| c.id);
            midi.chain(c.iter().chain(d).map(|c| c.id))
        })
        .collect()
    }

    /// A MIDI clip on this track by id, for mutation.
    pub(crate) fn clip_mut(&mut self, clip: ClipId) -> Option<&mut Clip> {
        self.clips.find_mut(|c| c.id == clip)
    }

    /// An audio clip on this track by id, for mutation.
    pub(crate) fn audio_clip_mut(&mut self, clip: ClipId) -> Option<&mut AudioClip> {
        self.audio_clips.find_mut(|c| c.id == clip)
    }

    /// An automation lane on this track by id.
    pub fn lane(&self, lane: LaneId) -> Option<&AutomationLane> {
        self.lanes.iter().find(|l| l.id == lane)
    }

    /// An automation lane on this track by id, for mutation.
    pub(crate) fn lane_mut(&mut self, lane: LaneId) -> Option<&mut AutomationLane> {
        self.lanes.find_mut(|l| l.id == lane)
    }

    /// The plugin instance in `slot`, if one is there.
    pub fn slot(&self, slot: PluginSlot) -> Option<&PluginInstance> {
        match slot {
            PluginSlot::Instrument => self.instrument.as_ref(),
            PluginSlot::Fx(i) => self.fx.get(i),
        }
    }

    /// The plugin instance in `slot` for mutation.
    pub(crate) fn slot_mut(&mut self, slot: PluginSlot) -> Option<&mut PluginInstance> {
        match slot {
            PluginSlot::Instrument => self.instrument.as_mut(),
            PluginSlot::Fx(i) => self.fx.get_mut(i),
        }
    }
}

/// Track-strip edits.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize, Commands)]
#[commands(domain = "track", category = Track)]
pub enum TrackCommand {
    Add {
        id: TrackId,
        kind: TrackKind,
        name: String,
    },
    Remove {
        id: TrackId,
    },
    /// Put a whole track, contents and all, at `index` — what duplicating one
    /// is. Every id in it must be new to the document, and everything it
    /// routes or sends to must already be there.
    Insert {
        track: Box<Track>,
        index: usize,
    },
    Rename {
        id: TrackId,
        name: String,
    },
    Reorder {
        id: TrackId,
        to: usize,
    },
    /// Give the track a colour, or with `None` take it back to its kind's.
    SetColour {
        id: TrackId,
        colour: Option<Colour>,
    },
    /// Count this track's notes when the chords are worked out, or do not, or
    /// leave it to the analysis.
    SetHarmonyUse {
        id: TrackId,
        usage: Use,
    },
    /// Whether the track goes by the song's tuning. Left to itself it does unless
    /// it is drums.
    SetTuned {
        id: TrackId,
        usage: Use,
    },
    /// Leave out what its clips have on these keys, and play all others.
    SetHushed {
        id: TrackId,
        keys: BTreeSet<u8>,
    },
    /// Make the track drums, part of a kit, with a map that says which note is
    /// which; or with `None` stop saying so.
    SetDrums {
        id: TrackId,
        drums: Option<Box<Drums>>,
    },
    /// Turn a track into a bus, or a bus into a track. What it holds stays:
    /// the kind is what it is for, not what it can do.
    SetKind {
        id: TrackId,
        kind: TrackKind,
    },

    #[cmd(title = "Set Gain")]
    SetGain {
        id: TrackId,
        db: f32,
    },
    SetInputTrim {
        id: TrackId,
        db: f32,
    },
    SetPolarity {
        id: TrackId,
        invert: bool,
    },
    SetPan {
        id: TrackId,
        #[param(min = -1.0, max = 1.0)]
        pan: f32,
    },
    SetWidth {
        id: TrackId,
        #[param(min = 0.0, max = 2.0)]
        width: f32,
    },
    /// One of the two shelves at the end of a channel's chain.
    SetShelf {
        id: TrackId,
        shelf: Shelf,
        #[param(min = -12.0, max = 12.0)]
        db: f32,
    },
    /// Put one of them at another frequency.
    SetShelfFrequency {
        id: TrackId,
        shelf: Shelf,
        #[param(min = 20.0, max = 20000.0)]
        hz: f32,
    },
    SetMute {
        id: TrackId,
        mute: bool,
    },
    SetSolo {
        id: TrackId,
        solo: bool,
    },
    /// Exempt this track from being silenced by other tracks' solo.
    SetSoloIsolate {
        id: TrackId,
        isolate: bool,
    },
    /// Make an audio track something to compare the song with, or part of it again. See
    /// [`Track::reference`].
    SetReference {
        id: TrackId,
        on: bool,
    },
    /// Send it straight to a pair of outputs of the sound card, or where its route goes
    /// again. See [`Track::outputs`].
    SetOutputs {
        id: TrackId,
        pair: Option<u8>,
    },
    SetArm {
        id: TrackId,
        arm: bool,
    },

    /// Assign this track to a VCA master, whose fader scales its gain.
    AssignVca {
        id: TrackId,
        vca: TrackId,
    },
    ClearVca {
        id: TrackId,
    },
}

/// What actually changed on a track strip.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum TrackEvent {
    /// `index` is where it landed, so a folding client inserts it in the same
    /// place rather than appending and drifting.
    Added {
        id: TrackId,
        kind: TrackKind,
        name: String,
        index: usize,
    },
    Removed {
        id: TrackId,
    },
    Inserted {
        track: Box<Track>,
        index: usize,
    },
    Renamed {
        id: TrackId,
        name: String,
    },
    Reordered {
        id: TrackId,
        to: usize,
    },
    ColourChanged {
        id: TrackId,
        colour: Option<Colour>,
    },
    HarmonyUseChanged {
        id: TrackId,
        usage: Use,
    },
    TunedChanged {
        id: TrackId,
        usage: Use,
    },
    HushedChanged {
        id: TrackId,
        keys: BTreeSet<u8>,
    },
    DrumsChanged {
        id: TrackId,
        drums: Option<Box<Drums>>,
    },
    KindChanged {
        id: TrackId,
        kind: TrackKind,
    },

    GainChanged {
        id: TrackId,
        db: f32,
    },
    InputTrimChanged {
        id: TrackId,
        db: f32,
    },
    PolarityChanged {
        id: TrackId,
        invert: bool,
    },
    PanChanged {
        id: TrackId,
        pan: f32,
    },
    WidthChanged {
        id: TrackId,
        width: f32,
    },
    ShelfChanged {
        id: TrackId,
        shelf: Shelf,
        db: f32,
    },
    ShelfMoved {
        id: TrackId,
        shelf: Shelf,
        hz: f32,
    },
    MuteChanged {
        id: TrackId,
        mute: bool,
    },
    SoloChanged {
        id: TrackId,
        solo: bool,
    },
    SoloIsolateChanged {
        id: TrackId,
        isolate: bool,
    },
    ReferenceChanged {
        id: TrackId,
        on: bool,
    },
    OutputsChanged {
        id: TrackId,
        pair: Option<u8>,
    },
    ArmChanged {
        id: TrackId,
        arm: bool,
    },
    VcaAssigned {
        id: TrackId,
        vca: Option<TrackId>,
    },
}

impl Document {
    pub(crate) fn apply_track(&mut self, cmd: TrackCommand) -> Vec<Event> {
        use TrackCommand as C;
        use TrackEvent as E;
        match cmd {
            C::Add { id, kind, name } => {
                if self.track_index(id).is_some() {
                    return reject(format!("track {id} already exists"));
                }
                let index = self.tracks.len();
                self.tracks.push(Track::new(id, kind, name.clone()));
                vec![E::Added {
                    id,
                    kind,
                    name,
                    index,
                }
                .into()]
            }

            // The fan-out verb: everything that named this track has to be
            // un-named, and each un-naming is its own event so a client folding
            // the stream ends in the same place.
            C::Remove { id } => {
                let Some(index) = self.track_index(id) else {
                    return reject(format!("no such track {id}"));
                };
                let mut events = Vec::new();
                for t in self.strips_mut() {
                    let src = t.id;
                    if t.route == Route::Track(id) {
                        t.route = Route::Master;
                        events.push(
                            RoutingEvent::RouteChanged {
                                id: src,
                                route: Route::Master,
                            }
                            .into(),
                        );
                    }
                    if t.sends.iter().any(|s| s.dest == id) {
                        t.sends.retain(|s| s.dest != id);
                        events.push(RoutingEvent::SendRemoved { id: src, dest: id }.into());
                    }
                    if t.hears.is_some_and(|of| of.track == id) {
                        t.hears = None;
                        events.push(RoutingEvent::HearsChanged { id: src, hears: None }.into());
                    }
                    events.extend(t.drop_send_lanes(id));
                    if t.vca == Some(id) {
                        t.vca = None;
                        events.push(E::VcaAssigned { id: src, vca: None }.into());
                    }
                    if let Some(inst) = t.instrument.as_mut() {
                        if inst.sidechain == Some(id) {
                            inst.sidechain = None;
                            events.push(
                                crate::plugin::PluginEvent::SidechainChanged {
                                    track: src,
                                    slot: PluginSlot::Instrument,
                                    source: None,
                                }
                                .into(),
                            );
                        }
                    }
                    for (fi, inst) in t.fx.iter_mut().enumerate() {
                        if inst.sidechain == Some(id) {
                            inst.sidechain = None;
                            events.push(
                                crate::plugin::PluginEvent::SidechainChanged {
                                    track: src,
                                    slot: PluginSlot::Fx(fi),
                                    source: None,
                                }
                                .into(),
                            );
                        }
                    }
                }
                self.tracks.remove(index);
                events.push(E::Removed { id }.into());
                events
            }

            C::Insert { track, index } => {
                if let Some(why) = self.cannot_insert(&track) {
                    return reject(why);
                }
                let index = index.min(self.tracks.len());
                self.tracks.insert(index, (*track).clone());
                vec![E::Inserted { track, index }.into()]
            }
            C::Rename { id, name } => {
                match self.track_mut(id) {
                    Some(t) => t.name = name.clone(),
                    None => return reject(format!("no such track {id}")),
                }
                vec![E::Renamed { id, name }.into()]
            }
            C::Reorder { id, to } => {
                let Some(from) = self.track_index(id) else {
                    return reject(format!("no such track {id}"));
                };
                let to = to.min(self.tracks.len() - 1);
                let t = self.tracks.remove(from);
                self.tracks.insert(to, t);
                vec![E::Reordered { id, to }.into()]
            }
            C::SetColour { id, colour } => {
                match self.track_mut(id) {
                    Some(t) => t.colour = colour,
                    None => return reject(format!("no such track {id}")),
                }
                vec![E::ColourChanged { id, colour }.into()]
            }
            C::SetHarmonyUse { id, usage } => {
                match self.track_mut(id) {
                    Some(t) => t.harmony = usage,
                    None => return reject(format!("no such track {id}")),
                }
                vec![E::HarmonyUseChanged { id, usage }.into()]
            }
            C::SetTuned { id, usage } => {
                match self.track_mut(id) {
                    Some(t) => t.tuned = usage,
                    None => return reject(format!("no such track {id}")),
                }
                vec![E::TunedChanged { id, usage }.into()]
            }
            C::SetHushed { id, keys } => {
                match self.track_mut(id) {
                    Some(t) => t.hushed = keys.clone(),
                    None => return reject(format!("no such track {id}")),
                }
                vec![E::HushedChanged { id, keys }.into()]
            }
            C::SetDrums { id, drums } => {
                if let Some(Err(why)) = drums.as_ref().map(|d| d.check()) {
                    return reject(why);
                }
                match self.track_mut(id) {
                    Some(t) => t.drums = drums.clone(),
                    None => return reject(format!("no such track {id}")),
                }
                vec![E::DrumsChanged { id, drums }.into()]
            }
            C::SetKind { id, kind } => {
                match self.track_mut(id) {
                    Some(t) => t.kind = kind,
                    None => return reject(format!("no such track {id}")),
                }
                vec![E::KindChanged { id, kind }.into()]
            }

            C::SetGain { id, db } => {
                if !db.is_finite() {
                    return reject(format!("gain must be finite, got {db}"));
                }
                match self.track_mut(id) {
                    Some(t) => t.gain_db = db,
                    None => return reject(format!("no such track {id}")),
                }
                vec![E::GainChanged { id, db }.into()]
            }
            C::SetInputTrim { id, db } => {
                if !db.is_finite() {
                    return reject(format!("input trim must be finite, got {db}"));
                }
                match self.track_mut(id) {
                    Some(t) => t.input_trim_db = db,
                    None => return reject(format!("no such track {id}")),
                }
                vec![E::InputTrimChanged { id, db }.into()]
            }
            C::SetPolarity { id, invert } => {
                match self.track_mut(id) {
                    Some(t) => t.polarity = invert,
                    None => return reject(format!("no such track {id}")),
                }
                vec![E::PolarityChanged { id, invert }.into()]
            }
            C::SetPan { id, pan } => {
                if !pan.is_finite() || !(-1.0..=1.0).contains(&pan) {
                    return reject(format!("pan must be in [-1, 1], got {pan}"));
                }
                match self.track_mut(id) {
                    Some(t) => t.pan = pan,
                    None => return reject(format!("no such track {id}")),
                }
                vec![E::PanChanged { id, pan }.into()]
            }
            C::SetWidth { id, width } => {
                if !(0.0..=WIDTH_MAX).contains(&width) {
                    return reject(format!("width must be in [0, {WIDTH_MAX}], got {width}"));
                }
                match self.track_mut(id) {
                    Some(t) => t.width = width,
                    None => return reject(format!("no such track {id}")),
                }
                vec![E::WidthChanged { id, width }.into()]
            }
            C::SetShelf { id, shelf, db } => {
                if !(-SHELF_DB..=SHELF_DB).contains(&db) {
                    return reject(format!(
                        "a shelf goes {SHELF_DB} dB either way, got {db}"
                    ));
                }
                match self.track_mut(id) {
                    Some(t) => t.shelves.set(shelf, db),
                    None => return reject(format!("no such track {id}")),
                }
                vec![E::ShelfChanged { id, shelf, db }.into()]
            }
            C::SetShelfFrequency { id, shelf, hz } => {
                let (lo, hi) = shelf.reach();
                if !(lo..=hi).contains(&hz) {
                    return reject(format!(
                        "that shelf goes from {lo} to {hi} Hz, got {hz}"
                    ));
                }
                match self.track_mut(id) {
                    Some(t) => t.shelves.put(shelf, hz),
                    None => return reject(format!("no such track {id}")),
                }
                vec![E::ShelfMoved { id, shelf, hz }.into()]
            }
            C::SetMute { id, mute } => {
                match self.track_mut(id) {
                    Some(t) => t.mute = mute,
                    None => return reject(format!("no such track {id}")),
                }
                vec![E::MuteChanged { id, mute }.into()]
            }
            C::SetSolo { id, solo } => {
                match self.track_mut(id) {
                    Some(t) => t.solo = solo,
                    None => return reject(format!("no such track {id}")),
                }
                vec![E::SoloChanged { id, solo }.into()]
            }
            C::SetSoloIsolate { id, isolate } => {
                match self.track_mut(id) {
                    Some(t) => t.solo_isolate = isolate,
                    None => return reject(format!("no such track {id}")),
                }
                vec![E::SoloIsolateChanged { id, isolate }.into()]
            }
            C::SetReference { id, on } => {
                match self.track_mut(id) {
                    Some(t) if on && t.kind != TrackKind::Audio => {
                        return reject("only an audio track can be a reference".to_string())
                    }
                    Some(t) => t.reference = on,
                    None => return reject(format!("no such track {id}")),
                }
                vec![E::ReferenceChanged { id, on }.into()]
            }
            C::SetOutputs { id, pair } => {
                if pair.is_some_and(|p| !(1..=LAST_PAIR).contains(&p)) {
                    return reject("there are no such outputs".to_string());
                }
                match self.track_mut(id) {
                    Some(t) => t.outputs = pair,
                    None => return reject(format!("no such track {id}")),
                }
                vec![E::OutputsChanged { id, pair }.into()]
            }
            C::SetArm { id, arm } => {
                match self.track_mut(id) {
                    Some(t) => t.arm = arm,
                    None => return reject(format!("no such track {id}")),
                }
                vec![E::ArmChanged { id, arm }.into()]
            }

            C::AssignVca { id, vca } => {
                if self.track(id).is_none() {
                    return reject(format!("no such track {id}"));
                }
                if self.track(vca).is_none() {
                    return reject(format!("no such VCA master {vca}"));
                }
                if id == vca {
                    return reject("a track cannot be its own VCA master".into());
                }
                // Walk the prospective master's own VCA chain: if it leads back
                // here, the assignment closes a loop and the gain summation would
                // never terminate.
                let mut cur = Some(vca);
                let mut steps = 0;
                while let Some(c) = cur {
                    if c == id {
                        return reject(format!("VCA assignment {id} -> {vca} would cycle"));
                    }
                    cur = self.track(c).and_then(|t| t.vca);
                    steps += 1;
                    if steps > self.tracks.len() {
                        break;
                    }
                }
                self.track_mut(id).expect("checked").vca = Some(vca);
                vec![E::VcaAssigned { id, vca: Some(vca) }.into()]
            }
            C::ClearVca { id } => {
                match self.track_mut(id) {
                    Some(t) => t.vca = None,
                    None => return reject(format!("no such track {id}")),
                }
                vec![E::VcaAssigned { id, vca: None }.into()]
            }
        }
    }

    pub(crate) fn fold_track(&mut self, ev: &TrackEvent) {
        use TrackEvent as E;
        match ev {
            E::Added {
                id,
                kind,
                name,
                index,
            } => {
                let at = (*index).min(self.tracks.len());
                self.tracks.insert(at, Track::new(*id, *kind, name.clone()));
            }
            E::Removed { id } => {
                if let Some(i) = self.track_index(*id) {
                    self.tracks.remove(i);
                }
            }
            E::Inserted { track, index } => {
                let at = (*index).min(self.tracks.len());
                self.tracks.insert(at, (**track).clone());
            }
            E::Renamed { id, name } => {
                if let Some(t) = self.track_mut(*id) {
                    t.name = name.clone();
                }
            }
            E::Reordered { id, to } => {
                if let Some(from) = self.track_index(*id) {
                    let to = (*to).min(self.tracks.len() - 1);
                    let t = self.tracks.remove(from);
                    self.tracks.insert(to, t);
                }
            }
            E::ColourChanged { id, colour } => {
                if let Some(t) = self.track_mut(*id) {
                    t.colour = *colour;
                }
            }
            E::HarmonyUseChanged { id, usage } => {
                if let Some(t) = self.track_mut(*id) {
                    t.harmony = *usage;
                }
            }
            E::TunedChanged { id, usage } => {
                if let Some(t) = self.track_mut(*id) {
                    t.tuned = *usage;
                }
            }
            E::HushedChanged { id, keys } => {
                if let Some(t) = self.track_mut(*id) {
                    t.hushed = keys.clone();
                }
            }
            E::DrumsChanged { id, drums } => {
                if let Some(t) = self.track_mut(*id) {
                    t.drums = drums.clone();
                }
            }
            E::KindChanged { id, kind } => {
                if let Some(t) = self.track_mut(*id) {
                    t.kind = *kind;
                }
            }
            E::GainChanged { id, db } => {
                if let Some(t) = self.track_mut(*id) {
                    t.gain_db = *db;
                }
            }
            E::InputTrimChanged { id, db } => {
                if let Some(t) = self.track_mut(*id) {
                    t.input_trim_db = *db;
                }
            }
            E::PolarityChanged { id, invert } => {
                if let Some(t) = self.track_mut(*id) {
                    t.polarity = *invert;
                }
            }
            E::PanChanged { id, pan } => {
                if let Some(t) = self.track_mut(*id) {
                    t.pan = *pan;
                }
            }
            E::WidthChanged { id, width } => {
                if let Some(t) = self.track_mut(*id) {
                    t.width = *width;
                }
            }
            E::ShelfChanged { id, shelf, db } => {
                if let Some(t) = self.track_mut(*id) {
                    t.shelves.set(*shelf, *db);
                }
            }
            E::ShelfMoved { id, shelf, hz } => {
                if let Some(t) = self.track_mut(*id) {
                    t.shelves.put(*shelf, *hz);
                }
            }
            E::MuteChanged { id, mute } => {
                if let Some(t) = self.track_mut(*id) {
                    t.mute = *mute;
                }
            }
            E::SoloChanged { id, solo } => {
                if let Some(t) = self.track_mut(*id) {
                    t.solo = *solo;
                }
            }
            E::SoloIsolateChanged { id, isolate } => {
                if let Some(t) = self.track_mut(*id) {
                    t.solo_isolate = *isolate;
                }
            }
            E::ReferenceChanged { id, on } => {
                if let Some(t) = self.track_mut(*id) {
                    t.reference = *on;
                }
            }
            E::OutputsChanged { id, pair } => {
                if let Some(t) = self.track_mut(*id) {
                    t.outputs = *pair;
                }
            }
            E::ArmChanged { id, arm } => {
                if let Some(t) = self.track_mut(*id) {
                    t.arm = *arm;
                }
            }
            E::VcaAssigned { id, vca } => {
                if let Some(t) = self.track_mut(*id) {
                    t.vca = *vca;
                }
            }
        }
    }

    /// The number of every clip there is, heard or not.
    pub(crate) fn clip_ids(&self) -> Vec<ClipId> {
        self.tracks.iter().flat_map(|t| t.clip_ids()).collect()
    }

    /// Why `t` cannot go into this document as it is, if it cannot: an id it
    /// carries is already taken, or something it points at is not there.
    fn cannot_insert(&self, t: &Track) -> Option<String> {
        if self.track(t.id).is_some() {
            return Some(format!("track {} already exists", t.id));
        }
        let taken_processor = t
            .instrument
            .iter()
            .chain(&t.fx)
            .find(|p| self.processor(p.id).is_some());
        if let Some(p) = taken_processor {
            return Some(format!("processor {} already exists", p.id));
        }
        let clips = self.clip_ids();
        let mine = t.clip_ids();
        for id in mine {
            if clips.contains(&id) {
                return Some(format!("clip {id} already exists"));
            }
        }
        let lanes: Vec<LaneId> = self
            .strips()
            .flat_map(|o| o.lanes.iter().map(|l| l.id))
            .collect();
        if let Some(l) = t.lanes.iter().find(|l| lanes.contains(&l.id)) {
            return Some(format!("lane {} already exists", l.id));
        }
        // Nothing points at a new track yet, so nothing it points at can make
        // a loop — but each of them has to exist.
        let pointed = match t.route {
            Route::Track(d) => Some(d),
            Route::Master => None,
        }
        .into_iter()
        .chain(t.sends.iter().map(|s| s.dest))
        .chain(t.vca)
        .chain(t.hears.map(|of| of.track))
        .chain(t.instrument.iter().chain(&t.fx).filter_map(|p| p.sidechain));
        for dest in pointed {
            if dest == t.id || self.track_index(dest).is_none() {
                return Some(format!("track {dest} is not there to point at"));
            }
        }
        // But it may feed the one whose instrument it hears.
        if let Some(of) = t.hears {
            let route = match t.route {
                Route::Track(to) => Some(to),
                Route::Master => None,
            };
            let mut feeds = route.into_iter().chain(t.sends.iter().map(|s| s.dest));
            if feeds.any(|to| to == of.track || self.reaches(to, of.track)) {
                return Some(format!("track {} would feed what it hears", t.id));
            }
        }
        None
    }

    /// Drop every persistent reference to the plugin with id `processor` on
    /// `track`: its automation lanes (track-local) and its CC bindings
    /// (document-level, keyed by track).
    ///
    /// Called when a plugin is removed — its id will never resolve again, so a
    /// lingering reference would be a lane that silently drives nothing.
    pub(crate) fn drop_processor_refs(&mut self, track: TrackId, processor: ProcessorId) {
        if let Some(t) = self.track_mut(track) {
            let parked = t.versions.iter_mut().map(|v| &mut v.lanes);
            for lanes in parked.chain([&mut t.lanes]) {
                lanes.retain(|l| !l.target.targets_processor(processor));
            }
        }
        self.cc_bindings
            .retain(|b| !(b.track == track && b.target.targets_processor(processor)));
    }
}

// ---------------------------------------------------------------------------
// diff support
// ---------------------------------------------------------------------------

use crate::diff::emit;

/// Diff one track present in both documents.
///
/// A just-added track is present in `work` at its defaults, so this both fills
/// in a new track and updates an existing one — one code path, so a fresh track
/// and an edited one can't disagree about what a field's default is.
pub(crate) fn diff_track(events: &mut Vec<Event>, work: &mut Document, nt: &Track) {
    let id = nt.id;
    let wt = work.track(id).expect("track present").clone();

    if wt.name != nt.name {
        emit(
            events,
            work,
            TrackEvent::Renamed {
                id,
                name: nt.name.clone(),
            }
            .into(),
        );
    }
    if wt.colour != nt.colour {
        emit(
            events,
            work,
            TrackEvent::ColourChanged {
                id,
                colour: nt.colour,
            }
            .into(),
        );
    }
    if wt.harmony != nt.harmony {
        let usage = nt.harmony;
        emit(
            events,
            work,
            TrackEvent::HarmonyUseChanged { id, usage }.into(),
        );
    }
    if wt.tuned != nt.tuned {
        let usage = nt.tuned;
        emit(events, work, TrackEvent::TunedChanged { id, usage }.into());
    }
    if wt.hushed != nt.hushed {
        let keys = nt.hushed.clone();
        emit(events, work, TrackEvent::HushedChanged { id, keys }.into());
    }
    if wt.drums != nt.drums {
        let drums = nt.drums.clone();
        emit(events, work, TrackEvent::DrumsChanged { id, drums }.into());
    }
    crate::looper::diff_loops(events, work, nt);
    if wt.kind != nt.kind {
        let kind = nt.kind;
        emit(events, work, TrackEvent::KindChanged { id, kind }.into());
    }
    if wt.gain_db != nt.gain_db {
        emit(
            events,
            work,
            TrackEvent::GainChanged { id, db: nt.gain_db }.into(),
        );
    }
    if wt.input_trim_db != nt.input_trim_db {
        emit(
            events,
            work,
            TrackEvent::InputTrimChanged {
                id,
                db: nt.input_trim_db,
            }
            .into(),
        );
    }
    if wt.polarity != nt.polarity {
        emit(
            events,
            work,
            TrackEvent::PolarityChanged {
                id,
                invert: nt.polarity,
            }
            .into(),
        );
    }
    if wt.vca != nt.vca {
        emit(
            events,
            work,
            TrackEvent::VcaAssigned { id, vca: nt.vca }.into(),
        );
    }
    if wt.pan != nt.pan {
        emit(
            events,
            work,
            TrackEvent::PanChanged { id, pan: nt.pan }.into(),
        );
    }
    if wt.width != nt.width {
        let width = nt.width;
        emit(events, work, TrackEvent::WidthChanged { id, width }.into());
    }
    diff_shelves(events, work, id, (wt.shelves, nt.shelves));
    if wt.mute != nt.mute {
        emit(
            events,
            work,
            TrackEvent::MuteChanged { id, mute: nt.mute }.into(),
        );
    }
    if wt.solo != nt.solo {
        emit(
            events,
            work,
            TrackEvent::SoloChanged { id, solo: nt.solo }.into(),
        );
    }
    if wt.solo_isolate != nt.solo_isolate {
        emit(
            events,
            work,
            TrackEvent::SoloIsolateChanged {
                id,
                isolate: nt.solo_isolate,
            }
            .into(),
        );
    }
    if wt.reference != nt.reference {
        let on = nt.reference;
        emit(events, work, TrackEvent::ReferenceChanged { id, on }.into());
    }
    if wt.outputs != nt.outputs {
        let pair = nt.outputs;
        emit(events, work, TrackEvent::OutputsChanged { id, pair }.into());
    }
    if wt.arm != nt.arm {
        emit(
            events,
            work,
            TrackEvent::ArmChanged { id, arm: nt.arm }.into(),
        );
    }
    if wt.route != nt.route {
        emit(
            events,
            work,
            RoutingEvent::RouteChanged {
                id,
                route: nt.route,
            }
            .into(),
        );
    }

    if wt.hears != nt.hears {
        let hears = nt.hears;
        emit(events, work, RoutingEvent::HearsChanged { id, hears }.into());
    }

    crate::plugin::diff_instrument(events, work, id, nt);
    crate::plugin::diff_fx(events, work, id, nt);
    crate::versions::diff_versions(events, work, nt);
    crate::clip::diff_clips(events, work, id, nt);
    crate::clip::diff_audio_clips(events, work, id, nt);
    crate::automation::diff_lanes(events, work, id, nt);
    crate::routing::diff_sends(events, work, id, nt);
}
