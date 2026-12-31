//! **The document file** — a [`Document`] as versioned JSON, and the sniffing
//! that decides what a file on disk actually is.
//!
//! Saving is a deliberate user action off the audio thread, so this is plain
//! synchronous `std::fs`. The [`Document`] already serializes; what this module
//! adds is the envelope, the version policy, and an atomic write.
//!
//! # Two generations, one reader
//!
//! A 2.0 file is stamped with a **generation** as well as a version:
//!
//! ```json
//! { "applause": 2, "version": 2, "document": { … } }
//! ```
//!
//! A 1.0 file has no `applause` key — it is `{ "version": 1..5, "project": … }`.
//! [`read_json`] tells them apart by that key and routes a 1.0 file through
//! [`crate::import`], so *one* entry point opens anything Applause has ever
//! written and the caller never has to ask which it has.
//!
//! Splitting generation from version is what lets the version restart at 1
//! without ambiguity. Within a generation the rule is **older loads, newer
//! refuses.** Fields added since a file was written come
//! back via `#[serde(default)]`; a file from a *newer* build is
//! [`PackageError::Version`] rather than a silent misread of a layout this
//! binary doesn't know.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::document::Document;
use crate::ids::TrackId;
use crate::track::Track;

/// Which generation of Applause wrote a file. 1.0's format is generation 1 (it
/// predates the field and is recognised by its absence).
pub const GENERATION: u32 = 2;

/// The format version **within** [`GENERATION`]. Bump when the [`Document`]
/// layout changes in a way `#[serde(default)]` cannot absorb, and add the
/// migration next to the bump.
///
/// * **2**: an automation lane holds one curve in track time. A version-1 lane
///   held clips over a resting default; [`Document::adopt_old_lanes`] makes of
///   them the curve that reads the same.
pub const FORMAT_VERSION: u32 = 2;

/// The on-disk envelope: a document plus the stamps that say how to read it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct DocumentFile {
    /// [`GENERATION`]. Its *presence* is what distinguishes a 2.0 file from a
    /// 1.0 one, so it is never `skip_serializing_if`.
    pub applause: u32,
    pub version: u32,
    pub document: Document,
}

/// Anything that can go wrong reading or writing a project.
#[derive(Debug)]
pub enum PackageError {
    Io(std::io::Error),
    /// The bytes were not valid JSON, or did not match the expected shape.
    Json(serde_json::Error),
    /// An Applause project from a generation this build has no reader for
    /// (carries the generation found).
    Generation(u32),
    /// A project whose format version this build cannot read: a generation-2
    /// file from a newer build, or a "1.0" file claiming a version 1.0 never
    /// wrote. `supported` is the highest this build understands *for that
    /// generation*, which is why it travels with the error rather than being
    /// looked up from a constant the message picked.
    Version {
        found: u32,
        supported: u32,
    },
    /// Valid JSON, but not an Applause project.
    NotAProject,
}

impl std::fmt::Display for PackageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PackageError::Io(e) => write!(f, "project I/O error: {e}"),
            PackageError::Json(e) => write!(f, "project JSON error: {e}"),
            PackageError::Generation(g) => {
                write!(f, "this project was written by Applause generation {g}, which this build cannot read")
            }
            PackageError::Version { found, supported } => write!(
                f,
                "unsupported project format version {found} (this build understands up to {supported})"
            ),
            PackageError::NotAProject => write!(f, "not an Applause project"),
        }
    }
}

impl std::error::Error for PackageError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            PackageError::Io(e) => Some(e),
            PackageError::Json(e) => Some(e),
            _ => None,
        }
    }
}

impl From<std::io::Error> for PackageError {
    fn from(e: std::io::Error) -> Self {
        PackageError::Io(e)
    }
}

impl From<serde_json::Error> for PackageError {
    fn from(e: serde_json::Error) -> Self {
        PackageError::Json(e)
    }
}

/// Which generation a file came from, reported by [`read_json`] alongside the
/// document.
///
/// Worth surfacing because it changes what the caller should do next: a 1.0
/// project has been *converted*, and saving it writes a 2.0 file somewhere else
/// rather than overwriting the original. A UI that silently overwrote the only
/// copy of a 1.0 project with a file 1.0 cannot open would be a bad surprise.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Origin {
    /// Written by this generation.
    Native,
    /// Converted from a 1.0 file of the given format version.
    Imported { version: u32 },
}

/// Serialize `document` to pretty JSON under the current stamps.
///
/// # Panics
///
/// If it names a file whose name is not UTF-8, the one thing in a [`Document`]
/// there is no JSON for. [`write`] says so instead.
pub fn to_json(document: &Document) -> String {
    try_json(document).expect("a Document serializes to JSON")
}

fn try_json(document: &Document) -> serde_json::Result<String> {
    let file = DocumentFile {
        applause: GENERATION,
        version: FORMAT_VERSION,
        document: document.clone(),
    };
    serde_json::to_string_pretty(&file)
}

/// Parse a project from JSON — **either generation**.
///
/// The sniff order is deliberate. `applause` is checked first because it is the
/// only positive assertion in the format; only its absence sends us looking for
/// 1.0's `project` key. A file with neither is [`PackageError::NotAProject`],
/// which is a better answer than a serde error about a missing field for
/// someone who opened the wrong file.
pub fn read_json(s: &str) -> Result<(Document, Origin), PackageError> {
    let mut value: serde_json::Value = serde_json::from_str(s)?;
    crate::sane::numbers(&mut value);
    let value = value;
    let obj = value.as_object().ok_or(PackageError::NotAProject)?;

    if let Some(generation) = obj.get("applause").and_then(serde_json::Value::as_u64) {
        if generation as u32 != GENERATION {
            return Err(PackageError::Generation(generation as u32));
        }
        let version = obj
            .get("version")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0) as u32;
        if version > FORMAT_VERSION {
            return Err(PackageError::Version {
                found: version,
                supported: FORMAT_VERSION,
            });
        }
        let mut file: DocumentFile = serde_json::from_value(value)?;
        // Not a thing this program writes. Two strips of one id are a graph
        // the engine cannot run, so it is said here and not found out there.
        if file.document.tracks.iter().any(|t| t.id == TrackId::MASTER) {
            let why = "a track has the number that is the master channel's";
            return Err(PackageError::Json(serde::de::Error::custom(why)));
        }
        if version < 2 {
            file.document.adopt_old_lanes();
        }
        file.document.part_processors();
        file.document.strips_mut().for_each(Track::tidy_fx);
        file.document.settle_versions();
        file.document.settle_levels();
        return Ok((file.document, Origin::Native));
    }

    // No generation stamp. A 1.0 file is `{ version, project }`; anything else
    // is somebody else's JSON.
    if !obj.contains_key("project") {
        return Err(PackageError::NotAProject);
    }
    let version = obj
        .get("version")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0) as u32;
    let mut document = crate::import::import_1_0(value)?;
    document.settle_levels();
    Ok((document, Origin::Imported { version }))
}

/// Write `document` to `path` as a 2.0 file, creating parent directories.
///
/// **Atomic**: written to a sibling temp and renamed over `path`, so a crash or
/// a full disk mid-write leaves the previous good file intact rather than a
/// half-written one. The temp is a sibling rather than in `/tmp` because a
/// cross-filesystem rename is a copy, and a copy is not atomic.
pub fn write(document: &Document, path: impl AsRef<Path>) -> Result<(), PackageError> {
    let path = path.as_ref();
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let json = try_json(document)?;
    put(path, json.as_bytes())?;
    Ok(())
}

/// `path` with these bytes in it, all of them or the file as it was.
pub(crate) fn put(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = temp_sibling(path);
    let res = std::fs::write(&tmp, bytes).and_then(|()| settle(&tmp, path));
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp); // never orphan a half-written temp
    }
    res
}

/// Give a file that has been written the name it is for. What is in it is on the
/// disk first: if the power goes, a name that got there before it is a name for
/// nothing, and the old file is gone.
pub(crate) fn settle(tmp: &Path, path: &Path) -> std::io::Result<()> {
    // Some systems do it only for one that may write, and a copy of a file that
    // nobody may write to is another.
    match std::fs::File::options().write(true).open(tmp) {
        Ok(file) => file.sync_all()?,
        Err(_) => drop(std::fs::File::open(tmp)?.sync_all()),
    }
    std::fs::rename(tmp, path)?;
    // And the name. Not everywhere can a folder be opened to say so.
    #[cfg(unix)]
    if let Some(folder) = path.parent().filter(|f| !f.as_os_str().is_empty()) {
        let _ = std::fs::File::open(folder).and_then(|f| f.sync_all());
    }
    Ok(())
}

/// Read a project from `path` — 1.0 or 2.0, decided by [`read_json`].
pub fn read(path: impl AsRef<Path>) -> Result<(Document, Origin), PackageError> {
    read_json(&std::fs::read_to_string(path)?)
}

/// A temp path beside `target`, unique per process and per call.
pub(crate) fn temp_sibling(target: &Path) -> std::path::PathBuf {
    let mut name = target.as_os_str().to_owned();
    name.push(format!(
        ".saving-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::path::PathBuf::from(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip::AudioSource;
    use crate::ids::ClipId;
    use crate::plugin::PluginSlot;
    use crate::track::TrackKind;
    use applause_plugin::{BuiltinId, PluginRef};
    use applause_time::MusicalTime;

    /// A document with something in every corner, built through the command API
    /// so it is a document the program could actually have produced.
    pub(crate) fn rich() -> Document {
        use crate::automation::AutomationCommand as A;
        use crate::clip::ClipCommand as C;
        use crate::note::NoteCommand as N;
        use crate::plugin::PluginCommand as P;
        use crate::track::TrackCommand as T;

        let mut d = Document::default();
        let go = |d: &mut Document, c: crate::document::Command| {
            let evs = d.apply(c.clone());
            assert!(
                !matches!(evs.as_slice(), [crate::document::Event::Rejected { .. }]),
                "setup command rejected: {c:?} -> {evs:?}"
            );
        };

        go(
            &mut d,
            T::Add {
                id: TrackId(1),
                kind: TrackKind::Midi,
                name: "lead".into(),
            }
            .into(),
        );
        go(
            &mut d,
            T::Add {
                id: TrackId(2),
                kind: TrackKind::Audio,
                name: "vox".into(),
            }
            .into(),
        );
        go(
            &mut d,
            T::SetGain {
                id: TrackId(1),
                db: -3.0,
            }
            .into(),
        );
        go(
            &mut d,
            P::Insert {
                track: TrackId(1),
                slot: PluginSlot::Instrument,
                id: crate::ids::ProcessorId(1),
                plugin: PluginRef::Builtin(BuiltinId::PolySynth),
            }
            .into(),
        );
        go(
            &mut d,
            C::AddMidi {
                track: TrackId(1),
                clip: ClipId(10),
                start: MusicalTime::ZERO,
                len: MusicalTime::from_beats(4.0),
            }
            .into(),
        );
        go(
            &mut d,
            N::Add {
                track: TrackId(1),
                clip: ClipId(10),
                note: crate::ids::NoteId(11),
                pitch: 64,
                start: MusicalTime::BEAT,
                len: MusicalTime::note(8),
                velocity: 0.8,
            }
            .into(),
        );
        go(
            &mut d,
            C::AddAudio {
                track: TrackId(2),
                clip: ClipId(20),
                source: AudioSource::File("/takes/vox.wav".into()),
                start: MusicalTime::from_beats(4.0),
                len: MusicalTime::from_beats(8.0),
                offset_samples: 2048,
            }
            .into(),
        );
        go(
            &mut d,
            A::AddLane {
                track: TrackId(1),
                lane: crate::ids::LaneId(30),
                target: crate::automation::AutomationTarget::TrackGain,
                default: 0.0,
                scale: None,
            }
            .into(),
        );
        d
    }

    #[test]
    fn a_document_round_trips_through_its_own_format() {
        let d = rich();
        let (back, origin) = read_json(&to_json(&d)).expect("reads what it wrote");
        assert_eq!(back, d, "round-trip changed the document");
        assert_eq!(origin, Origin::Native);
    }

    #[test]
    fn the_file_carries_both_stamps() {
        let json = to_json(&Document::default());
        assert!(
            json.contains("\"applause\": 2"),
            "the generation is stamped:\n{json}"
        );
        assert!(
            json.contains(&format!("\"version\": {FORMAT_VERSION}")),
            "the version is stamped:\n{json}"
        );
    }

    #[test]
    fn a_version_1_file_opens_with_its_lanes_reading_what_they_read() {
        // Version 1 kept a lane as clips over a default. Written by hand here,
        // as that build wrote it: a newer build cannot write one.
        let mut v: serde_json::Value = serde_json::from_str(&to_json(&rich())).unwrap();
        v["version"] = serde_json::json!(1);
        v["document"]["tracks"][0]["lanes"][0] = serde_json::json!({
            "id": 30, "target": "TrackGain", "default": -3.0, "mode": "Read", "scale": null,
            "clips": [{
                "id": 31, "start": 1920, "len": 3840,
                "curve": { "default": -3.0, "points": [
                    { "at": 0, "value": -12.0, "interp": "Linear" },
                    { "at": 1920, "value": 0.0, "interp": "Linear" }
                ] }
            }]
        });
        let (d, origin) = read_json(&v.to_string()).expect("an older file loads");
        assert_eq!(origin, Origin::Native);
        let lane = &d.tracks[0].lanes[0];
        assert!(lane.clips.is_empty());
        let read = |ticks: i64| lane.value_at(MusicalTime(ticks)).unwrap();
        assert_eq!(read(0), -3.0, "the default, before the clip");
        assert_eq!(read(1920), -12.0);
        assert_eq!(read(2880), -6.0, "half way up its ramp");
        assert_eq!(read(4000), 0.0, "its last point, held to its end");
        assert_eq!(read(5760), -3.0, "and the default again after it");
        // Saved, it is a version-2 file with no clips in it, and reads the same.
        let again = to_json(&d);
        assert!(!again.contains("\"clips\": [\n            {"), "{again}");
        assert_eq!(read_json(&again).unwrap().0, d);
    }

    #[test]
    fn a_newer_version_is_refused_rather_than_misread() {
        let mut v: serde_json::Value =
            serde_json::from_str(&to_json(&Document::default())).unwrap();
        v["version"] = serde_json::json!(999);
        match read_json(&v.to_string()) {
            Err(PackageError::Version {
                found: 999,
                supported: FORMAT_VERSION,
            }) => {}
            other => panic!("expected Version {{ found: 999 }}, got {other:?}"),
        }
    }

    #[test]
    fn a_future_generation_is_refused_by_name() {
        let mut v: serde_json::Value =
            serde_json::from_str(&to_json(&Document::default())).unwrap();
        v["applause"] = serde_json::json!(3);
        match read_json(&v.to_string()) {
            Err(PackageError::Generation(3)) => {}
            other => panic!("expected Generation(3), got {other:?}"),
        }
    }

    #[test]
    fn foreign_json_says_not_a_project_rather_than_a_serde_error() {
        // The case that matters for a human: they picked the wrong file.
        match read_json(r#"{"tempo": 120, "tracks": []}"#) {
            Err(PackageError::NotAProject) => {}
            other => panic!("expected NotAProject, got {other:?}"),
        }
        match read_json("[1, 2, 3]") {
            Err(PackageError::NotAProject) => {}
            other => panic!("expected NotAProject for a non-object, got {other:?}"),
        }
        assert!(matches!(
            read_json("not json at all"),
            Err(PackageError::Json(_))
        ));
    }

    #[test]
    fn write_then_read_round_trips_and_leaves_no_temp_file() {
        let dir = crate::package::tests::scratch("file");
        let path = dir.join("Song.applause/project.json");
        write(&rich(), &path).expect("write");
        assert!(path.exists());
        let siblings: Vec<_> = std::fs::read_dir(path.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            siblings,
            vec!["project.json"],
            "the temp was renamed away, not left behind"
        );
        assert_eq!(read(&path).expect("read").0, rich());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
