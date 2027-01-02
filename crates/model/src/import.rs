//! **The 1.0 importer** — reading every project the old Applause ever wrote.
//!
//! A 1.0 file is `{ "version": 1..=5, "project": { … } }`. This module turns one
//! into a [`Document`]. [`crate::file::read_json`] routes here automatically,
//! so nothing above has to know which generation a file is.
//!
//! # The schema here is frozen on purpose
//!
//! The `Legacy*` types below are a **standalone mirror** of 1.0's on-disk shape
//! (1.0's own code is no longer in the tree). They are *finished*: 1.0's format
//! ended at v5, so nothing here should ever need to change again.
//!
//! Types whose serialized shape is **identical** in both generations are shared
//! rather than mirrored — [`TempoMap`], `Route`, `Send`, `PluginInstance`,
//! `AutomationTarget`, `CcBinding`, the scene types, and the foundation enums.
//! The guard against one of those quietly drifting is not this file: it is
//! `tests/import_corpus.rs`, which imports **literal 1.0 JSON checked into the
//! repository**. That corpus is the real frozen schema; these types are only how
//! it is read.
//!
//! # What changes on the way across
//!
//! * **Beats become ticks.** Every position and duration was an `f64` beat and
//!   is now a [`MusicalTime`] at 1920 PPQN. This is the one lossy step, and it
//!   happens exactly here.
//! * **The playhead is dropped.** 1.0 stored `playing` and `playhead_beats` in
//!   the project. They belong to [`Transient`](crate::transport::Transient):
//!   a transport position is not a property of a piece of music.
//! * **The master strip becomes a struct.** 1.0's five flat `master_*`/`pan_law`
//!   /`solo_mode` fields are [`Master`].
//! * **`mixer_scenes` is renamed `scenes`**, unchanged in content.
//!
//! Everything else crosses unchanged, including the two migrations 1.0 itself
//! performed on load — pre-v4 positional plugin slots, and the pre-clip bare
//! automation curve — because a file that needed them is still a file someone
//! has.

use std::path::PathBuf;

use serde::Deserialize;

use applause_dsp::PanLaw;
use applause_stretch::{StretchAlgo, Warp};
use applause_time::{MusicalTime, TempoMap};

use crate::automation::{AutoMode, AutomationClip, AutomationLane, AutomationTarget};
use crate::clip::{AudioClip, AudioSource, Clip};
use crate::curve::{BreakpointCurve, Interp};
use crate::document::Document;
use crate::file::PackageError;
use crate::ids::{ClipId, CompId, LaneId, MarkerId, NoteId, TrackId};
use crate::learn::CcBinding;
use crate::marker::Marker;
use crate::note::Note;
use crate::plugin::PluginInstance;
use crate::routing::{Master, MixerScene, Route, Send, SoloMode};
use crate::track::{Track, TrackKind};

/// The last format version 1.0 ever wrote. 1.0 is frozen, so this is final: a
/// file claiming more than this is corrupt or forged, not from the future.
pub const LAST_1_0_VERSION: u32 = 5;

// --- the frozen 1.0 wire schema --------------------------------------------

/// The envelope. `version` is deliberately absent: it has already been read off
/// the untyped value by [`import_1_0`], which must know it *before* typed
/// deserialization in order to run the pre-v4 migration.
#[derive(Deserialize)]
struct LegacyFile {
    project: LegacyProject,
}

#[derive(Deserialize)]
struct LegacyProject {
    tempo: TempoMap,
    /// Transport state, read and discarded — see the module note.
    #[serde(default)]
    #[allow(dead_code)]
    playing: bool,
    #[serde(default)]
    #[allow(dead_code)]
    playhead_beats: f64,
    #[serde(default)]
    loop_region: Option<(f64, f64)>,

    #[serde(default)]
    master_gain_db: f32,
    #[serde(default)]
    master_pan: f32,
    #[serde(default)]
    master_mute: bool,
    #[serde(default)]
    pan_law: PanLaw,
    #[serde(default)]
    solo_mode: SoloMode,

    #[serde(default)]
    markers: Vec<LegacyMarker>,
    #[serde(default)]
    cc_bindings: Vec<CcBinding>,
    #[serde(default)]
    mixer_scenes: Vec<MixerScene>,
    #[serde(default)]
    tracks: Vec<LegacyTrack>,
}

#[derive(Deserialize)]
struct LegacyMarker {
    id: u64,
    beat: f64,
    name: String,
}

#[derive(Deserialize)]
struct LegacyTrack {
    id: u64,
    name: String,
    kind: TrackKind,
    gain_db: f32,
    pan: f32,
    mute: bool,
    solo: bool,
    arm: bool,
    #[serde(default)]
    input_trim_db: f32,
    #[serde(default)]
    polarity: bool,
    #[serde(default)]
    solo_isolate: bool,
    #[serde(default)]
    vca: Option<TrackId>,
    route: Route,
    instrument: Option<PluginInstance>,
    fx: Vec<PluginInstance>,
    clips: Vec<LegacyClip>,
    #[serde(default)]
    audio_clips: Vec<LegacyAudioClip>,
    #[serde(default)]
    lanes: Vec<LegacyLane>,
    #[serde(default)]
    sends: Vec<Send>,
    #[serde(default)]
    takes: Vec<LegacyAudioClip>,
    #[serde(default)]
    midi_takes: Vec<LegacyClip>,
}

#[derive(Deserialize)]
struct LegacyClip {
    id: u64,
    start_beats: f64,
    len_beats: f64,
    notes: Vec<LegacyNote>,
    #[serde(default)]
    comp: Option<u64>,
    #[serde(default)]
    muted: bool,
    #[serde(default)]
    name: Option<String>,
}

#[derive(Deserialize)]
struct LegacyNote {
    id: u64,
    pitch: u8,
    start_beats: f64,
    len_beats: f64,
    velocity: f32,
}

#[derive(Deserialize)]
struct LegacyAudioClip {
    id: u64,
    source: LegacyAudioSource,
    start_beats: f64,
    len_beats: f64,
    offset_samples: u64,
    #[serde(default)]
    gain_db: f32,
    #[serde(default)]
    fade_in_beats: f64,
    #[serde(default)]
    fade_out_beats: f64,
    #[serde(default = "one")]
    stretch: f64,
    #[serde(default)]
    pitch_semitones: f64,
    #[serde(default)]
    reversed: bool,
    #[serde(default)]
    algo: StretchAlgo,
    #[serde(default)]
    comp: Option<u64>,
    #[serde(default)]
    muted: bool,
    #[serde(default)]
    name: Option<String>,
}

fn one() -> f64 {
    1.0
}

#[derive(Deserialize)]
enum LegacyAudioSource {
    File(PathBuf),
    Take(u64),
}

/// The lane, in both of 1.0's shapes.
///
/// Before automation had clips, a lane serialized one bare `curve` spanning the
/// whole timeline. 1.0 grew a custom `Deserialize` to fold that into a single
/// full-width clip; the same fold is done here, in [`LegacyLane::into_lane`].
#[derive(Deserialize)]
struct LegacyLane {
    id: u64,
    target: AutomationTarget,
    #[serde(default)]
    default: Option<f64>,
    #[serde(default)]
    clips: Option<Vec<LegacyAutomationClip>>,
    /// The superseded pre-clip curve. Present only in old saves.
    #[serde(default)]
    curve: Option<LegacyCurve>,
    #[serde(default)]
    mode: AutoMode,
}

#[derive(Deserialize)]
struct LegacyAutomationClip {
    id: u64,
    start_beats: f64,
    len_beats: f64,
    curve: LegacyCurve,
}

/// 1.0's `BreakpointCurve` had private fields, so this mirrors them by name.
#[derive(Deserialize)]
struct LegacyCurve {
    points: Vec<LegacyBreakpoint>,
    default: f64,
}

#[derive(Deserialize)]
struct LegacyBreakpoint {
    beat: f64,
    value: f64,
    interp: Interp,
}

// --- the conversion ---------------------------------------------------------

/// Positions convert here and nowhere else.
fn ticks(beats: f64) -> MusicalTime {
    MusicalTime::from_beats(beats)
}

impl LegacyCurve {
    fn into_curve(self) -> BreakpointCurve {
        let mut curve = BreakpointCurve::new(self.default);
        // Built through `set` rather than by handing over a vector, so the
        // sorted/unique invariant holds by construction even for a hand-edited
        // file. Two 1.0 beats that round to one tick collapse to one point —
        // the later wins, which is what `set` means everywhere else.
        for p in self.points {
            curve.set(ticks(p.beat), p.value, p.interp);
        }
        curve
    }
}

impl LegacyLane {
    /// The lane as 1.0 held it — clips over a default. The document turns
    /// those into one curve once every track is in
    /// ([`Document::adopt_old_lanes`]), since what a lane with no clips has to
    /// say depends on where its track's fader is.
    fn into_lane(self) -> AutomationLane {
        let id = LaneId(self.id);
        let (default, clips) = match (self.clips, self.curve) {
            // The current shape.
            (Some(clips), _) => (
                self.default.unwrap_or(0.0),
                clips
                    .into_iter()
                    .map(|c| AutomationClip {
                        id: ClipId(c.id),
                        start: ticks(c.start_beats),
                        len: ticks(c.len_beats),
                        curve: c.curve.into_curve(),
                    })
                    .collect(),
            ),
            // The pre-clip shape: one bare curve authored in track beats from
            // beat 0, spanning to the last of its points, with the curve's own
            // default as the lane's.
            (None, Some(curve)) => {
                let default = curve.default;
                let last = curve.points.last().map(|p| p.beat).unwrap_or(0.0).max(0.0);
                let clips = if curve.points.is_empty() {
                    Vec::new()
                } else {
                    vec![AutomationClip {
                        id: ClipId(self.id),
                        start: MusicalTime::ZERO,
                        len: ticks(last),
                        curve: curve.into_curve(),
                    }]
                };
                (default, clips)
            }
            // A fresh, empty lane.
            (None, None) => (self.default.unwrap_or(0.0), Vec::new()),
        };
        // A 1.0 project has no plugin-parameter ranges to import — 1.0 did not
        // keep them either, and looked one up from the live plugin when it had
        // one. A `PluginParam` lane therefore comes across scaleless and falls
        // back to 0..1, which is exactly what it drew on before. See
        // `AutomationLane::scale`.
        let mut lane = AutomationLane::new(id, self.target, default);
        lane.clips = clips;
        lane.mode = self.mode;
        lane
    }
}

impl LegacyClip {
    fn into_clip(self) -> Clip {
        Clip {
            id: ClipId(self.id),
            start: ticks(self.start_beats),
            len: ticks(self.len_beats),
            notes: self
                .notes
                .into_iter()
                .map(|n| Note {
                    expression: Default::default(),
                    id: NoteId(n.id),
                    pitch: n.pitch,
                    start: ticks(n.start_beats),
                    len: ticks(n.len_beats),
                    velocity: n.velocity,
                })
                .collect(),
            comp: self.comp.map(CompId),
            muted: self.muted,
            name: self.name,
            made: None,
            link: None,
        }
    }
}

impl LegacyAudioClip {
    fn into_clip(self) -> AudioClip {
        // 1.0 sanitized the warp at load, because a hand-edited or truncated
        // file can carry a 0 or NaN stretch past serde's defaults and the engine
        // would read at a rate of zero. Same guard, same place in the pipeline.
        let warp = Warp {
            stretch: self.stretch,
            pitch_semitones: self.pitch_semitones,
        };
        let warp = if warp.stretch.is_finite() && warp.pitch_semitones.is_finite() {
            warp.sanitized()
        } else {
            Warp::IDENTITY
        };
        AudioClip {
            id: ClipId(self.id),
            source: match self.source {
                LegacyAudioSource::File(p) => AudioSource::File(p),
                LegacyAudioSource::Take(t) => AudioSource::Take(t),
            },
            start: ticks(self.start_beats),
            len: ticks(self.len_beats),
            offset_samples: self.offset_samples as i64,
            gain_db: self.gain_db,
            fade_in: ticks(self.fade_in_beats),
            fade_out: ticks(self.fade_out_beats),
            stretch: warp.stretch,
            pitch_semitones: warp.pitch_semitones,
            reversed: self.reversed,
            algo: self.algo,
            soft: false,
            resampling: None,
            timing: Default::default(),
            levels: Default::default(),
            comp: self.comp.map(CompId),
            muted: self.muted,
            name: self.name,
        }
    }
}

impl LegacyTrack {
    fn into_track(self) -> Track {
        Track {
            id: TrackId(self.id),
            name: self.name,
            kind: self.kind,
            gain_db: self.gain_db,
            pan: self.pan,
            width: 1.0,
            shelves: Default::default(),
            mute: self.mute,
            solo: self.solo,
            arm: self.arm,
            input_trim_db: self.input_trim_db,
            polarity: self.polarity,
            solo_isolate: self.solo_isolate,
            reference: false,
            outputs: None,
            vca: self.vca,
            route: self.route,
            sends: self.sends,
            hears: None,
            instrument: self.instrument,
            fx: self.fx,
            clips: self.clips.into_iter().map(LegacyClip::into_clip).collect(),
            audio_clips: self
                .audio_clips
                .into_iter()
                .map(LegacyAudioClip::into_clip)
                .collect(),
            lanes: self.lanes.into_iter().map(LegacyLane::into_lane).collect(),
            takes: self
                .takes
                .into_iter()
                .map(LegacyAudioClip::into_clip)
                .collect(),
            midi_takes: self
                .midi_takes
                .into_iter()
                .map(LegacyClip::into_clip)
                .collect(),
            // 1.0 kept no colour in its document.
            colour: None,
            harmony: Default::default(),
            tuned: Default::default(),
            hushed: Default::default(),
            drums: None,
            loops: Vec::new(),
            versions: Vec::new(),
            version: None,
            movers: Vec::new(),
        }
    }
}

/// Convert a parsed 1.0 file into a [`Document`].
///
/// Takes an already-parsed [`serde_json::Value`] because the pre-v4 migration
/// has to rewrite the JSON *before* typed deserialization — the id-addressed
/// `AutomationTarget::PluginParam` has no `slot` field, so a pre-v4 file simply
/// cannot deserialize into it.
pub fn import_1_0(mut value: serde_json::Value) -> Result<Document, PackageError> {
    let version = value
        .get("version")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0) as u32;
    if version > LAST_1_0_VERSION {
        return Err(PackageError::Version {
            found: version,
            supported: LAST_1_0_VERSION,
        });
    }
    if version < 4 {
        migrate_pre_processor_ids(&mut value);
    }
    let file: LegacyFile = serde_json::from_value(value)?;
    let p = file.project;

    let mut document = Document {
        sample_rate: None,
        tempo: p.tempo,
        loop_region: p.loop_region.map(|(a, b)| (ticks(a), ticks(b))),
        punch: None,
        master: Master {
            pan_law: p.pan_law,
            solo_mode: p.solo_mode,
            ..Master::at(p.master_gain_db, p.master_pan, p.master_mute)
        },
        markers: sorted_markers(p.markers),
        cc_bindings: p.cc_bindings,
        resampling: Default::default(),
        scenes: p.mixer_scenes,
        harmony: Default::default(),
        tuning: None,
        words: String::new(),
        other_mix: None,
        tracks: p.tracks.into_iter().map(LegacyTrack::into_track).collect(),
    };
    // 1.0's lanes held clips; ours hold one curve that reads the same.
    document.adopt_old_lanes();
    Ok(document)
}

/// Convert and order the markers.
///
/// 1.0 kept them in insertion order, so a project where a marker was deleted and
/// undone has one out of place. The invariant here is `(at, id)` order — see
/// [`crate::marker`] — and an import is the right moment to establish it.
fn sorted_markers(markers: Vec<LegacyMarker>) -> Vec<Marker> {
    let mut out: Vec<Marker> = markers
        .into_iter()
        .map(|m| Marker {
            id: MarkerId(m.id),
            at: ticks(m.beat),
            name: m.name,
        })
        .collect();
    out.sort_by_key(|m| (m.at, m.id));
    out
}

// --- 1.0's own pre-v4 load migration, ported verbatim ------------------------

/// Migrate a pre-v4 project in place to the id-addressed shape: give every
/// plugin a stable id (the instrument, then each fx, in order), then rewrite
/// every `PluginParam` automation and CC target from the old positional
/// `{ "slot": … }` to `{ "processor": id }`.
///
/// Ids come from one project-wide counter starting at `1`, so `0` stays the
/// unassigned sentinel. Best-effort and idempotent: malformed fields are left
/// for typed deserialization to reject, and an already-id'd target is skipped.
fn migrate_pre_processor_ids(value: &mut serde_json::Value) {
    use serde_json::Value;
    let Some(project) = value.get_mut("project") else {
        return;
    };
    let mut next_id: u64 = 1;
    // Per track: assign ids, remember (track id, instrument id, fx ids), and
    // rewrite that track's own lane targets.
    let mut maps: Vec<(u64, Option<u64>, Vec<u64>)> = Vec::new();
    if let Some(tracks) = project.get_mut("tracks").and_then(Value::as_array_mut) {
        for track in tracks.iter_mut() {
            let track_id = track.get("id").and_then(Value::as_u64).unwrap_or(0);
            let instrument_id = track
                .get_mut("instrument")
                .filter(|v| v.is_object())
                .map(|inst| assign_processor_id(inst, &mut next_id));
            let mut fx_ids = Vec::new();
            if let Some(fx) = track.get_mut("fx").and_then(Value::as_array_mut) {
                for f in fx.iter_mut() {
                    fx_ids.push(assign_processor_id(f, &mut next_id));
                }
            }
            if let Some(lanes) = track.get_mut("lanes").and_then(Value::as_array_mut) {
                for lane in lanes.iter_mut() {
                    if let Some(target) = lane.get_mut("target") {
                        rewrite_plugin_param_target(target, instrument_id, &fx_ids);
                    }
                }
            }
            maps.push((track_id, instrument_id, fx_ids));
        }
    }
    // CC bindings are project-level but keyed to a track.
    if let Some(ccs) = project.get_mut("cc_bindings").and_then(Value::as_array_mut) {
        for cc in ccs.iter_mut() {
            let track_id = cc.get("track").and_then(Value::as_u64).unwrap_or(0);
            // Rewrite EVERY binding, including an orphan whose track was removed
            // (1.0's RemoveTrack didn't prune `cc_bindings`). Skipping an orphan
            // would leave the old `{slot}` shape, which the typed
            // `processor`-only target cannot deserialize — and then the *whole
            // project* fails to load over a binding that does nothing. No track
            // map resolves to the `0` sentinel: a harmless orphan, as before.
            let found = maps.iter().find(|(t, ..)| *t == track_id);
            if let Some(target) = cc.get_mut("target") {
                match found {
                    Some((_, instrument_id, fx_ids)) => {
                        rewrite_plugin_param_target(target, *instrument_id, fx_ids)
                    }
                    None => rewrite_plugin_param_target(target, None, &[]),
                }
            }
        }
    }
}

/// Stamp a fresh `id` onto a plugin value, keeping any pre-existing nonzero one
/// so the migration is idempotent. Returns the id now on the plugin.
fn assign_processor_id(plugin: &mut serde_json::Value, next_id: &mut u64) -> u64 {
    let existing = plugin
        .get("id")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0);
    let id = if existing != 0 {
        existing
    } else {
        let id = *next_id;
        *next_id += 1;
        id
    };
    if let Some(obj) = plugin.as_object_mut() {
        obj.insert("id".to_string(), serde_json::json!(id));
    }
    id
}

/// Rewrite one target from `PluginParam { slot: Instrument | { Fx: i } }` to
/// `PluginParam { processor: id }`. Other targets and already-migrated ones are
/// untouched; a slot that no longer resolves maps to the `0` sentinel, which
/// simply names no plugin.
fn rewrite_plugin_param_target(
    target: &mut serde_json::Value,
    instrument_id: Option<u64>,
    fx_ids: &[u64],
) {
    let Some(obj) = target
        .get_mut("PluginParam")
        .and_then(serde_json::Value::as_object_mut)
    else {
        return;
    };
    if obj.contains_key("processor") {
        return; // already id-addressed
    }
    let Some(slot) = obj.remove("slot") else {
        return;
    };
    let processor = if slot == serde_json::json!("Instrument") {
        instrument_id.unwrap_or(0)
    } else if let Some(i) = slot.get("Fx").and_then(serde_json::Value::as_u64) {
        fx_ids.get(i as usize).copied().unwrap_or(0)
    } else {
        0
    };
    obj.insert("processor".to_string(), serde_json::json!(processor));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file::{read_json, Origin};
    use applause_time::PPQN;

    /// The smallest legal 1.0 file, as literal JSON.
    fn minimal(version: u32) -> String {
        format!(
            r#"{{ "version": {version}, "project": {{
                "tempo": {{ "segments": [{{ "start_beat": 0.0, "bpm": 120.0, "numer": 4, "denom": 4 }}] }},
                "playing": false, "playhead_beats": 0.0, "loop_region": null, "tracks": []
            }} }}"#
        )
    }

    fn import(json: &str) -> Document {
        let (doc, origin) = read_json(json).expect("a 1.0 file imports");
        assert!(
            matches!(origin, Origin::Imported { .. }),
            "reported as an import"
        );
        doc
    }

    #[test]
    fn a_minimal_file_imports_to_the_default_document() {
        assert_eq!(import(&minimal(5)), Document::default());
    }

    #[test]
    fn read_json_routes_a_1_0_file_here_and_reports_its_version() {
        let (_, origin) = read_json(&minimal(3)).unwrap();
        assert_eq!(origin, Origin::Imported { version: 3 });
    }

    #[test]
    fn a_version_beyond_1_0s_last_is_refused() {
        // 1.0 is frozen at v5, so a v6 file is corrupt, not from the future.
        match read_json(&minimal(6)) {
            Err(PackageError::Version {
                found: 6,
                supported: 5,
            }) => {}
            other => panic!("expected Version {{ found: 6, supported: 5 }}, got {other:?}"),
        }
    }

    #[test]
    fn beats_become_ticks_at_1920_ppqn() {
        let json = r#"{ "version": 5, "project": {
            "tempo": { "segments": [{ "start_beat": 0.0, "bpm": 120.0, "numer": 4, "denom": 4 }] },
            "playing": false, "playhead_beats": 0.0,
            "loop_region": [0.0, 16.0],
            "tracks": [{
                "id": 1, "name": "lead", "kind": "Midi",
                "gain_db": 0.0, "pan": 0.0, "mute": false, "solo": false, "arm": false,
                "route": "Master", "instrument": null, "fx": [],
                "clips": [{
                    "id": 10, "start_beats": 2.5, "len_beats": 4.0,
                    "notes": [{ "id": 11, "pitch": 64, "start_beats": 0.25, "len_beats": 0.5, "velocity": 0.8 }]
                }]
            }]
        } }"#;
        let d = import(json);
        assert_eq!(
            d.loop_region,
            Some((MusicalTime::ZERO, MusicalTime(16 * PPQN)))
        );
        let clip = &d.tracks[0].clips[0];
        assert_eq!(clip.start, MusicalTime(2 * PPQN + PPQN / 2), "2.5 beats");
        assert_eq!(clip.len, MusicalTime(4 * PPQN));
        assert_eq!(clip.notes[0].start, MusicalTime(PPQN / 4), "a sixteenth");
        assert_eq!(clip.notes[0].len, MusicalTime(PPQN / 2));
    }

    #[test]
    fn the_playhead_is_left_behind() {
        // The structural point of the split: there is no field for it to land in.
        let json = minimal(5).replace("\"playhead_beats\": 0.0", "\"playhead_beats\": 12.5");
        let d = import(&json);
        assert!(
            !crate::file::to_json(&d).contains("playhead"),
            "no playhead survives the import"
        );
        assert_eq!(d, Document::default(), "and nothing else moved either");
    }

    #[test]
    fn the_flat_master_fields_become_the_master_strip() {
        let json = minimal(5).replace(
            "\"tracks\": []",
            "\"master_gain_db\": -3.0, \"master_pan\": 0.25, \"master_mute\": true, \
             \"pan_law\": \"Minus6dB\", \"solo_mode\": \"Afl\", \"tracks\": []",
        );
        let d = import(&json);
        assert_eq!(
            d.master,
            Master {
                pan_law: PanLaw::Minus6dB,
                solo_mode: SoloMode::Afl,
                ..Master::at(-3.0, 0.25, true)
            }
        );
    }

    #[test]
    fn a_corrupt_clip_warp_is_sanitized_on_the_way_in() {
        // A 0 stretch is a read rate of zero. 1.0 clamped this at load; so do we.
        let json = r#"{ "version": 5, "project": {
            "tempo": { "segments": [{ "start_beat": 0.0, "bpm": 120.0, "numer": 4, "denom": 4 }] },
            "playing": false, "playhead_beats": 0.0,
            "tracks": [{
                "id": 1, "name": "a", "kind": "Audio",
                "gain_db": 0.0, "pan": 0.0, "mute": false, "solo": false, "arm": false,
                "route": "Master", "instrument": null, "fx": [], "clips": [],
                "audio_clips": [{
                    "id": 1, "source": { "Take": 1 }, "start_beats": 0.0, "len_beats": 4.0,
                    "offset_samples": 0, "stretch": 0.0, "pitch_semitones": 999.0
                }]
            }]
        } }"#;
        let c = &import(json).tracks[0].audio_clips[0];
        assert!(
            (0.1..=10.0).contains(&c.stretch),
            "stretch sanitized: {}",
            c.stretch
        );
        assert!(
            c.pitch_semitones.abs() <= 24.0,
            "pitch sanitized: {}",
            c.pitch_semitones
        );
    }

    #[test]
    fn the_pre_clip_bare_automation_curve_becomes_the_lanes_curve() {
        let json = r#"{ "version": 5, "project": {
            "tempo": { "segments": [{ "start_beat": 0.0, "bpm": 120.0, "numer": 4, "denom": 4 }] },
            "playing": false, "playhead_beats": 0.0,
            "tracks": [{
                "id": 1, "name": "a", "kind": "Midi",
                "gain_db": 0.0, "pan": 0.0, "mute": false, "solo": false, "arm": false,
                "route": "Master", "instrument": null, "fx": [], "clips": [],
                "lanes": [{
                    "id": 7, "target": "TrackGain",
                    "curve": { "default": -6.0, "points": [
                        { "beat": 0.0, "value": -6.0, "interp": "Linear" },
                        { "beat": 8.0, "value": 0.0, "interp": "Hold" }
                    ] }
                }]
            }]
        } }"#;
        let lane = &import(json).tracks[0].lanes[0];
        assert_eq!(
            lane.default, -6.0,
            "the curve's default is promoted to the lane's"
        );
        assert!(lane.clips.is_empty(), "nothing is left in clips");
        let at: Vec<i64> = lane.curve.points().iter().map(|p| p.at.0).collect();
        assert_eq!(
            at,
            [0, 8 * PPQN, 8 * PPQN + 1],
            "its two points, and the step back to the default 1.0 made after the last"
        );
        assert_eq!(lane.value_at(MusicalTime(4 * PPQN)), Some(-3.0));
        assert_eq!(lane.value_at(MusicalTime(8 * PPQN)), Some(0.0));
        assert_eq!(lane.value_at(MusicalTime(9 * PPQN)), Some(-6.0));
    }

    #[test]
    fn an_empty_pre_clip_curve_still_says_its_default() {
        let json = minimal(5).replace(
            "\"tracks\": []",
            r#""tracks": [{
                "id": 1, "name": "a", "kind": "Midi",
                "gain_db": 0.0, "pan": 0.0, "mute": false, "solo": false, "arm": false,
                "route": "Master", "instrument": null, "fx": [], "clips": [],
                "lanes": [{ "id": 7, "target": "TrackPan",
                            "curve": { "default": 0.5, "points": [] } }]
            }]"#,
        );
        let lane = &import(&json).tracks[0].lanes[0];
        assert_eq!(lane.default, 0.5);
        assert_eq!(
            lane.value_at(MusicalTime(123_456)),
            Some(0.5),
            "just the default, everywhere, where the pan knob says centre"
        );
    }

    #[test]
    fn markers_arrive_in_timeline_order_even_if_the_file_had_them_shuffled() {
        // 1.0 appended, so undoing a marker deletion left one at the end.
        let json = minimal(5).replace(
            "\"tracks\": []",
            r#""markers": [ { "id": 3, "beat": 8.0, "name": "C" },
                           { "id": 1, "beat": 0.0, "name": "A" },
                           { "id": 2, "beat": 4.0, "name": "B" } ], "tracks": []"#,
        );
        let d = import(&json);
        let names: Vec<&str> = d.markers.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, ["A", "B", "C"]);
    }

    #[test]
    fn a_pre_v4_file_gets_stable_plugin_ids_and_id_addressed_automation() {
        // The data-critical migration: positional `Fx(i)` targets become ids.
        // Off by one here silently automates the wrong plugin.
        let json = r#"{ "version": 3, "project": {
            "tempo": { "segments": [{ "start_beat": 0.0, "bpm": 120.0, "numer": 4, "denom": 4 }] },
            "playing": false, "playhead_beats": 0.0,
            "cc_bindings": [
                { "cc": 7, "track": 1, "target": { "PluginParam": { "slot": { "Fx": 0 }, "param": 1 } },
                  "min": 0.0, "max": 1.0 },
                { "cc": 8, "track": 99, "target": { "PluginParam": { "slot": { "Fx": 0 }, "param": 2 } },
                  "min": 0.0, "max": 1.0 }
            ],
            "tracks": [{
                "id": 1, "name": "lead", "kind": "Midi",
                "gain_db": 0.0, "pan": 0.0, "mute": false, "solo": false, "arm": false,
                "route": "Master",
                "instrument": { "plugin": { "Builtin": "PolySynth" }, "params": [], "bypass": false },
                "fx": [ { "plugin": { "Builtin": "Gain" }, "params": [], "bypass": false },
                        { "plugin": { "Builtin": "Delay" }, "params": [], "bypass": false } ],
                "clips": [],
                "lanes": [
                  { "id": 10, "target": { "PluginParam": { "slot": { "Fx": 1 }, "param": 0 } },
                    "default": 0.0, "clips": [] },
                  { "id": 11, "target": { "PluginParam": { "slot": "Instrument", "param": 2 } },
                    "default": 0.0, "clips": [] }
                ]
            }]
        } }"#;
        let d = import(json);
        let t = &d.tracks[0];
        // Instrument first, then fx in order, from one counter starting at 1.
        assert_eq!(
            t.instrument.as_ref().unwrap().id,
            crate::ids::ProcessorId(1)
        );
        assert_eq!(
            (t.fx[0].id, t.fx[1].id),
            (crate::ids::ProcessorId(2), crate::ids::ProcessorId(3))
        );
        let target = |lane: u64| {
            t.lanes
                .iter()
                .find(|l| l.id == LaneId(lane))
                .unwrap()
                .target
        };
        assert_eq!(
            target(10),
            AutomationTarget::PluginParam {
                processor: crate::ids::ProcessorId(3),
                param: 0
            },
            "Fx(1) now names fx1's id"
        );
        assert_eq!(
            target(11),
            AutomationTarget::PluginParam {
                processor: crate::ids::ProcessorId(1),
                param: 2
            },
            "Instrument now names the instrument's id"
        );
        assert_eq!(
            d.cc_bindings[0].target,
            AutomationTarget::PluginParam {
                processor: crate::ids::ProcessorId(2),
                param: 1
            }
        );
        // The orphan (its track was removed by a 1.0 RemoveTrack, which didn't
        // prune bindings) must still lose its `slot` — otherwise the whole
        // project fails to load over a binding that does nothing.
        assert_eq!(
            d.cc_bindings[1].target,
            AutomationTarget::PluginParam {
                processor: crate::ids::ProcessorId(0),
                param: 2
            },
            "an unresolvable slot maps to the 0 sentinel"
        );
    }

    #[test]
    fn a_v4_or_later_file_is_not_re_migrated() {
        // Ids already assigned must be left alone: renumbering them would
        // re-point every automation lane at the wrong plugin.
        let json = r#"{ "version": 5, "project": {
            "tempo": { "segments": [{ "start_beat": 0.0, "bpm": 120.0, "numer": 4, "denom": 4 }] },
            "playing": false, "playhead_beats": 0.0,
            "tracks": [{
                "id": 1, "name": "lead", "kind": "Midi",
                "gain_db": 0.0, "pan": 0.0, "mute": false, "solo": false, "arm": false,
                "route": "Master",
                "instrument": { "id": 42, "plugin": { "Builtin": "PolySynth" }, "params": [], "bypass": false },
                "fx": [], "clips": [],
                "lanes": [{ "id": 10, "target": { "PluginParam": { "processor": 42, "param": 0 } },
                            "default": 0.0, "clips": [] }]
            }]
        } }"#;
        let d = import(json);
        assert_eq!(
            d.tracks[0].instrument.as_ref().unwrap().id,
            crate::ids::ProcessorId(42)
        );
        assert_eq!(
            d.tracks[0].lanes[0].target,
            AutomationTarget::PluginParam {
                processor: crate::ids::ProcessorId(42),
                param: 0
            }
        );
    }

    #[test]
    fn an_imported_document_is_a_document_like_any_other() {
        // The real proof that the conversion produced something well-formed: it
        // survives the same round-trip property every edit does.
        let json = r#"{ "version": 5, "project": {
            "tempo": { "segments": [{ "start_beat": 0.0, "bpm": 132.0, "numer": 3, "denom": 4 }] },
            "playing": true, "playhead_beats": 9.0, "loop_region": [0.0, 8.0],
            "master_gain_db": -1.5, "markers": [{ "id": 1, "beat": 4.0, "name": "verse" }],
            "tracks": [{
                "id": 1, "name": "lead", "kind": "Midi",
                "gain_db": -3.0, "pan": -0.25, "mute": false, "solo": true, "arm": false,
                "route": "Master",
                "instrument": { "id": 1, "plugin": { "Builtin": "PolySynth" }, "params": [[0, 0.5]], "bypass": false },
                "fx": [], "clips": [{
                    "id": 10, "start_beats": 0.0, "len_beats": 4.0,
                    "notes": [{ "id": 11, "pitch": 60, "start_beats": 0.0, "len_beats": 1.0, "velocity": 1.0 }]
                }]
            }]
        } }"#;
        let imported = import(json);

        // 1. It round-trips through the current file format unchanged.
        let (reread, origin) = read_json(&crate::file::to_json(&imported)).unwrap();
        assert_eq!((reread, origin), (imported.clone(), Origin::Native));

        // 2. And a client that folds `diff(default, imported)` arrives at it —
        //    which is how a project actually reaches the engine and every
        //    connected client.
        let mut built = Document::default();
        for ev in crate::diff(&Document::default(), &imported) {
            built.fold(&ev);
        }
        assert_eq!(
            built, imported,
            "the import is reachable as an event stream"
        );
    }
}
