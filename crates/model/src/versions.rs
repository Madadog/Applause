//! **Versions of a track** — other timelines it could have.
//!
//! Takes are choices over one stretch. A version is all there is on the track's
//! timeline at once: its clips, their other takes and its automation. The track
//! has the one that is current, in the lists everything reads; the others are
//! parked here, whole, and none of them is heard. Its fader, its plugins and
//! where it goes are the track's and stay.
//!
//! The current one is in [`Track::versions`] too, empty, for its name and its
//! place in the order.

use serde::{Deserialize, Serialize};

use crate::automation::AutomationLane;
use crate::clip::{AudioClip, Clip};
use crate::command::Commands;
use crate::document::{reject, Document, Event};
use crate::ids::{TrackId, VersionId};
use crate::list::List;
use crate::track::Track;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Version {
    pub id: VersionId,
    pub name: String,
    #[serde(default, skip_serializing_if = "List::is_empty")]
    pub clips: List<Clip>,
    #[serde(default, skip_serializing_if = "List::is_empty")]
    pub midi_takes: List<Clip>,
    #[serde(default, skip_serializing_if = "List::is_empty")]
    pub audio_clips: List<AudioClip>,
    #[serde(default, skip_serializing_if = "List::is_empty")]
    pub takes: List<AudioClip>,
    #[serde(default, skip_serializing_if = "List::is_empty")]
    pub lanes: List<AutomationLane>,
}

impl Version {
    pub fn new(id: VersionId, name: String) -> Self {
        Self {
            id,
            name,
            clips: List::new(),
            midi_takes: List::new(),
            audio_clips: List::new(),
            takes: List::new(),
            lanes: List::new(),
        }
    }

    fn is_bare(&self) -> bool {
        self.clips.is_empty()
            && self.midi_takes.is_empty()
            && self.audio_clips.is_empty()
            && self.takes.is_empty()
            && self.lanes.is_empty()
    }
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize, Commands)]
#[commands(domain = "version", category = Track)]
pub enum VersionCommand {
    /// Call what is on the track's timeline a version of it: the first.
    Begin {
        track: TrackId,
        version: VersionId,
        name: String,
    },
    /// Put another beside them, parked. Every id in it must be new.
    Insert {
        track: TrackId,
        version: Box<Version>,
        index: usize,
    },
    /// Have this one on the timeline, and park the one that is.
    Select { track: TrackId, version: VersionId },
    Rename {
        track: TrackId,
        version: VersionId,
        name: String,
    },
    /// Throw a parked one away. With one left there is nothing to tell apart,
    /// and the track has none again.
    Remove { track: TrackId, version: VersionId },
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum VersionEvent {
    /// What is parked, and which is current. Nothing on the timeline changed.
    Changed {
        track: TrackId,
        versions: Vec<Version>,
        current: Option<VersionId>,
    },
    /// This one is on the timeline, and the one that was is parked.
    Selected { track: TrackId, version: VersionId },
}

impl Track {
    /// The version on the timeline, if the track has any to tell apart.
    pub fn current_version(&self) -> Option<&Version> {
        self.versions.iter().find(|v| Some(v.id) == self.version)
    }

    fn change_places(&mut self, id: VersionId) {
        use std::mem::swap;
        let Some(was) = self.version.filter(|was| *was != id) else {
            return;
        };
        if !self.versions.iter().any(|v| v.id == id) {
            return;
        }
        for turn in [was, id] {
            let mut all = std::mem::take(&mut self.versions);
            if let Some(v) = all.iter_mut().find(|v| v.id == turn) {
                swap(&mut self.clips, &mut v.clips);
                swap(&mut self.midi_takes, &mut v.midi_takes);
                swap(&mut self.audio_clips, &mut v.audio_clips);
                swap(&mut self.takes, &mut v.takes);
                swap(&mut self.lanes, &mut v.lanes);
            }
            self.versions = all;
        }
        self.version = Some(id);
    }

    fn versions_changed(&self) -> Vec<Event> {
        vec![VersionEvent::Changed {
            track: self.id,
            versions: self.versions.clone(),
            current: self.version,
        }
        .into()]
    }
}

impl Document {
    pub(crate) fn apply_version(&mut self, cmd: VersionCommand) -> Vec<Event> {
        use VersionCommand as C;
        let (C::Begin { track, .. }
        | C::Insert { track, .. }
        | C::Select { track, .. }
        | C::Rename { track, .. }
        | C::Remove { track, .. }) = &cmd;
        let track = *track;
        if let C::Insert { version, .. } = &cmd {
            // Once they are on the timeline, a clip of this number is one thing.
            let clips = |v: &Version| -> Vec<crate::ids::ClipId> {
                let midi = v.clips.iter().chain(&v.midi_takes).map(|c| c.id);
                let audio = v.audio_clips.iter().chain(&v.takes).map(|c| c.id);
                midi.chain(audio).collect()
            };
            let mine = clips(version);
            if let Some(id) = self.clip_ids().into_iter().find(|id| mine.contains(id)) {
                return reject(format!("clip {id} already exists"));
            }
        }
        let Some(t) = self.track_mut(track) else {
            return reject(format!("no such track {track}"));
        };
        let there = |t: &Track, id: VersionId| t.versions.iter().position(|v| v.id == id);
        match cmd {
            C::Begin { version, name, .. } => {
                if !t.versions.is_empty() {
                    return reject(format!("track {track} has versions already"));
                }
                t.versions.push(Version::new(version, name));
                t.version = Some(version);
            }
            C::Insert { version, index, .. } => {
                if t.version.is_none() {
                    return reject(format!("track {track} has no versions to put one beside"));
                }
                if there(t, version.id).is_some() {
                    return reject(format!("version {} already exists", version.id));
                }
                let index = index.min(t.versions.len());
                t.versions.insert(index, *version);
            }
            C::Select { version, .. } => {
                if there(t, version).is_none() {
                    return reject(format!("no version {version} of track {track}"));
                }
                if t.version == Some(version) {
                    return Vec::new();
                }
                t.change_places(version);
                return vec![VersionEvent::Selected { track, version }.into()];
            }
            C::Rename { version, name, .. } => {
                let Some(i) = there(t, version) else {
                    return reject(format!("no version {version} of track {track}"));
                };
                t.versions[i].name = name;
            }
            C::Remove { version, .. } => {
                let Some(i) = there(t, version) else {
                    return reject(format!("no version {version} of track {track}"));
                };
                if t.version == Some(version) {
                    return reject("the version on the timeline cannot be removed".into());
                }
                t.versions.remove(i);
                if t.versions.len() == 1 {
                    t.versions.clear();
                    t.version = None;
                }
            }
        }
        t.versions_changed()
    }

    pub(crate) fn fold_version(&mut self, ev: &VersionEvent) {
        match ev {
            VersionEvent::Changed {
                track,
                versions,
                current,
            } => {
                if let Some(t) = self.track_mut(*track) {
                    (t.versions, t.version) = (versions.clone(), *current);
                }
            }
            VersionEvent::Selected { track, version } => {
                if let Some(t) = self.track_mut(*track) {
                    t.change_places(*version);
                }
            }
        }
    }

    /// Hold every track to what the rest leans on, for a file written by hand:
    /// a current one that is there, and is empty.
    pub(crate) fn settle_versions(&mut self) {
        for t in &mut self.tracks {
            let current = t.versions.iter().find(|v| Some(v.id) == t.version);
            if !current.is_some_and(Version::is_bare) {
                (t.versions, t.version) = (Vec::new(), None);
            }
        }
    }
}

/// The versions first: what is on the timeline is then told as on any track.
pub(crate) fn diff_versions(events: &mut Vec<Event>, work: &mut Document, nt: &Track) {
    let same = |t: &Track| t.version == nt.version && t.versions == nt.versions;
    if !work.track(nt.id).is_some_and(same) {
        nt.versions_changed().into_iter().for_each(|e| crate::diff::emit(events, work, e));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip::{AudioSource, ClipCommand};
    use crate::diff::diff;
    use crate::ids::ClipId;
    use crate::track::{TrackCommand, TrackKind};
    use applause_time::MusicalTime;

    const T: TrackId = TrackId(1);

    fn add(doc: &mut Document, clip: u64) {
        doc.apply(ClipCommand::AddAudio {
            track: T,
            clip: ClipId(clip),
            source: AudioSource::Take(clip),
            start: MusicalTime::ZERO,
            len: MusicalTime::BEAT,
            offset_samples: 0,
        });
    }

    fn two() -> Document {
        let mut doc = Document::default();
        doc.apply(TrackCommand::Add { id: T, kind: TrackKind::Audio, name: "t".into() });
        add(&mut doc, 1);
        let (first, second) = (VersionId(20), VersionId(21));
        doc.apply(VersionCommand::Begin { track: T, version: first, name: "one".into() });
        let version = Box::new(Version::new(second, "two".into()));
        doc.apply(VersionCommand::Insert { track: T, version, index: 1 });
        doc
    }

    fn on(doc: &Document) -> Vec<u64> {
        doc.tracks[0].audio_clips.iter().map(|c| c.id.0).collect()
    }

    #[test]
    fn each_version_keeps_what_is_on_it() {
        let mut doc = two();
        let was = doc.clone();
        let to = |version| VersionCommand::Select { track: T, version: VersionId(version) };
        let events = doc.apply(to(21));
        let mut folded = was.clone();
        events.iter().for_each(|e| folded.fold(e));
        assert_eq!(folded, doc);
        assert_eq!(on(&doc), [0u64; 0], "a new one is empty");
        add(&mut doc, 2);
        assert_eq!(on(&doc), [2]);
        let other = doc.clone();
        doc.apply(to(20));
        assert_eq!(on(&doc), [1]);
        doc.apply(to(21));
        assert_eq!(doc, other);
        // And every state of it can be got to from every other.
        for (a, b) in [(&was, &other), (&other, &was), (&Document::default(), &other)] {
            let mut w = a.clone();
            diff(a, b).iter().for_each(|e| w.fold(e));
            assert_eq!(&w, b);
        }
    }

    #[test]
    fn the_recordings_of_a_version_that_is_parked_are_the_tracks() {
        let mut doc = two();
        doc.apply(VersionCommand::Select { track: T, version: VersionId(21) });
        assert_eq!(doc.tracks[0].audio_sources().count(), 1);
        let mut ids = crate::ids::IdAlloc::new();
        ids.observe(&doc);
        assert_eq!(ids.clip().0, 22);
    }

    #[test]
    fn the_last_one_left_is_only_the_track() {
        let mut doc = two();
        let gone = |version| VersionCommand::Remove { track: T, version: VersionId(version) };
        assert!(doc.apply(gone(20))[0].is_rejection(), "it is on the timeline");
        doc.apply(gone(21));
        assert!(doc.tracks[0].versions.is_empty() && doc.tracks[0].version.is_none());
        assert_eq!(on(&doc), [1]);
    }
}
