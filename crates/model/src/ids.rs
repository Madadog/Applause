//! **Typed ids** — one newtype per kind of thing the document names, so a
//! `ClipId` cannot be passed where a `TrackId` belongs. Such a mix-up would be
//! a lookup that silently finds nothing and a command that quietly rejects —
//! the worst failure shape, because it looks like a UI bug.
//!
//! # One pool, several types
//!
//! Clips, notes, lanes and comp groups are minted from a **single** id space,
//! which is what makes the kind-agnostic
//! lookups legal: [`ClipId`] is unique across a track's MIDI clips *and* its
//! audio clips, so "mute the clip with this id" needs no kind tag. [`IdAlloc`]
//! keeps that guarantee by minting all four from one counter.
//!
//! Tracks and processors have their own counters — nothing looks a track up by
//! a clip id, and keeping them separate makes the numbers readable in a saved
//! file.

use serde::{Deserialize, Serialize};

/// Declare an id newtype: a `u64` that serializes as a bare number.
///
/// `#[serde(transparent)]` matters for the format — an id is written as `7`, not
/// `{"0": 7}` — and it keeps a 1.0 file's bare integers loadable by the importer
/// without a shim.
macro_rules! id_type {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub u64);

        impl $name {
            /// The raw number, for a display label or a foreign key.
            pub const fn get(self) -> u64 {
                self.0
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(f, "{}", self.0)
            }
        }
    };
}

id_type! {
    /// A track (which is also a bus — see [`Track`](crate::track::Track)).
    TrackId
}

impl TrackId {
    /// The master channel, wherever something names a strip: see
    /// [`crate::master`]. The largest number there is, so that [`IdAlloc`],
    /// which counts up from one, never comes to it; not zero, which is what
    /// "no track" is written as where there has to be a number.
    pub const MASTER: TrackId = TrackId(u64::MAX);

    pub fn is_master(self) -> bool {
        self == Self::MASTER
    }
}

id_type! {
    /// A plugin instance: the instrument head or one fx insert.
    ///
    /// **Stable across reordering.** Persistent references — an automation lane's
    /// [`PluginParam`](crate::automation::AutomationTarget::PluginParam) target, a
    /// MIDI-learn binding — name a plugin by this id, never by its position, so
    /// inserting, removing or reordering the chain never misaligns them.
    ProcessorId
}

id_type! {
    /// A clip: MIDI, audio, or automation. Unique across all three within a
    /// project, so the kind-agnostic verbs (mute, rename) need no kind tag.
    ClipId
}

id_type! {
    /// A note inside a MIDI clip.
    NoteId
}

id_type! {
    /// Notes of one clip that are played as one line — see
    /// [`Expression::phrase`](crate::note::Expression::phrase). Nothing else has
    /// this id: a phrase *is* the notes that share it.
    PhraseId
}

id_type! {
    /// An automation lane on a track.
    LaneId
}

id_type! {
    /// A comp group: a set of alternate takes of one region. The active take
    /// lives in the track's clips; the rest are stashed.
    CompId
}

id_type! {
    /// Clips that have the same notes, and go on having them — see
    /// [`crate::links`]. Nothing else has this id: they *are* the clips that
    /// share it.
    LinkId
}

id_type! {
    /// A drum kit: the tracks that name the same one are shown as one — see
    /// [`Drums`](crate::drums::Drums). Nothing else has this id; a kit *is* the
    /// tracks that share it.
    KitId
}

id_type! {
    /// One of a track's timelines — see [`Version`](crate::versions::Version).
    VersionId
}

id_type! {
    /// A loop in a track's slot — see [`Loop`](crate::looper::Loop).
    LoopId
}
id_type! {
    /// An LFO or a macro of the project — see [`Mover`](crate::movers::Mover).
    MoverId
}
id_type! {
    /// A named timeline location.
    MarkerId
}

/// Mints ids that cannot collide.
///
/// **Central allocation is the point.** Two clients minting their own ids
/// would both mint "clip 7", both send an `Add`, and one would silently lose.
/// Keeping the counters in the model means the session is the only thing that
/// hands out identity — and a second client asks it, rather than guessing.
///
/// Ids start at **1**; `0` is never minted, so it stays available as the "not
/// assigned yet" sentinel a 1.0 file's pre-`ProcessorId` plugins carry.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdAlloc {
    tracks: u64,
    processors: u64,
    /// Clips, notes, phrases, lanes, loops, comp groups and kits share this counter — see the module
    /// note on why that is load-bearing rather than incidental.
    objects: u64,
}

impl IdAlloc {
    /// A fresh allocator, minting from 1.
    pub fn new() -> Self {
        Self::default()
    }

    pub fn track(&mut self) -> TrackId {
        self.tracks += 1;
        TrackId(self.tracks)
    }

    pub fn processor(&mut self) -> ProcessorId {
        self.processors += 1;
        ProcessorId(self.processors)
    }

    pub fn clip(&mut self) -> ClipId {
        self.objects += 1;
        ClipId(self.objects)
    }

    pub fn note(&mut self) -> NoteId {
        self.objects += 1;
        NoteId(self.objects)
    }

    pub fn phrase(&mut self) -> PhraseId {
        self.objects += 1;
        PhraseId(self.objects)
    }

    pub fn lane(&mut self) -> LaneId {
        self.objects += 1;
        LaneId(self.objects)
    }

    pub fn comp(&mut self) -> CompId {
        self.objects += 1;
        CompId(self.objects)
    }

    pub fn link(&mut self) -> LinkId {
        self.objects += 1;
        LinkId(self.objects)
    }

    pub fn kit(&mut self) -> KitId {
        self.objects += 1;
        KitId(self.objects)
    }

    pub fn version(&mut self) -> VersionId {
        self.objects += 1;
        VersionId(self.objects)
    }

    pub fn looped(&mut self) -> LoopId {
        self.objects += 1;
        LoopId(self.objects)
    }

    pub fn marker(&mut self) -> MarkerId {
        self.objects += 1;
        MarkerId(self.objects)
    }

    pub fn mover(&mut self) -> MoverId {
        self.objects += 1;
        MoverId(self.objects)
    }

    /// Raise every counter so that nothing already in `doc` can be minted again.
    ///
    /// Called after loading a project or importing a 1.0 one: the file carries
    /// ids but not the allocator, and re-minting a live id is the corruption this
    /// prevents.
    pub fn observe(&mut self, doc: &crate::document::Document) {
        let mixes = doc.scenes.iter().chain(doc.other_mix.iter().map(|o| &o.mix));
        for fx in mixes.flat_map(|m| m.strips()).flat_map(|t| t.fx.iter().flatten()) {
            self.processors = self.processors.max(fx.id.0);
        }
        for t in doc.strips() {
            // Nobody counted to half of what there is: such a number is the
            // master's, or was written by hand, and going on from it would run
            // out, at the master.
            if t.id.0 < u64::MAX / 2 {
                self.tracks = self.tracks.max(t.id.0);
            }
            if let Some(i) = &t.instrument {
                self.processors = self.processors.max(i.id.0);
            }
            for fx in &t.fx {
                self.processors = self.processors.max(fx.id.0);
            }
            let parked = t.versions.iter().flat_map(|v| v.clips.iter().chain(&v.midi_takes));
            for c in t.clips.iter().chain(&t.midi_takes).chain(parked) {
                self.objects = self.objects.max(c.id.0);
                if let Some(g) = c.comp {
                    self.objects = self.objects.max(g.0);
                }
                if let Some(l) = c.link {
                    self.objects = self.objects.max(l.0);
                }
                for n in &c.notes {
                    self.objects = self.objects.max(n.most_id());
                }
            }
            let parked = t.versions.iter().flat_map(|v| v.audio_clips.iter().chain(&v.takes));
            for c in t.audio_clips.iter().chain(&t.takes).chain(parked) {
                self.objects = self.objects.max(c.id.0);
                if let Some(g) = c.comp {
                    self.objects = self.objects.max(g.0);
                }
            }
            for l in &t.loops {
                self.objects = self.objects.max(l.id.0);
                for layer in &l.layers {
                    if let crate::looper::Material::Notes(notes) = &layer.material {
                        let most = notes.iter().map(|n| n.most_id()).max().unwrap_or(0);
                        self.objects = self.objects.max(most);
                    }
                }
            }
            if let Some(d) = &t.drums {
                self.objects = self.objects.max(d.kit.0);
            }
            for v in &t.versions {
                self.objects = self.objects.max(v.id.0);
            }
            let parked = t.versions.iter().flat_map(|v| &v.lanes);
            for l in t.lanes.iter().chain(parked) {
                self.objects = self.objects.max(l.id.0);
            }
        }
        for m in doc.movers() {
            self.objects = self.objects.max(m.id.0);
        }
        for m in &doc.markers {
            self.objects = self.objects.max(m.id.0);
        }
        // What still names a track or a plugin that is gone: given its number
        // again, a new one would answer to its knob and its scenes.
        let scenes = doc.scenes.iter().flat_map(|s| &s.tracks);
        let named = scenes.flat_map(|t| t.sends.iter().map(|s| s.dest).chain([t.track]));
        for id in named.chain(doc.cc_bindings.iter().map(|b| b.track)) {
            if id.0 < u64::MAX / 2 {
                self.tracks = self.tracks.max(id.0);
            }
        }
        for b in &doc.cc_bindings {
            use crate::automation::AutomationTarget as T;
            if let T::PluginParam { processor, .. } | T::PluginBypass { processor } = b.target {
                self.processors = self.processors.max(processor.0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Document;
    use crate::track::TrackKind;
    use applause_time::MusicalTime;

    #[test]
    fn ids_serialize_as_bare_numbers() {
        // The format matters: `"id": 7`, not `"id": {"0": 7}` — and it is what
        // lets the 1.0 importer read a v3 file's integers straight into these.
        assert_eq!(serde_json::to_string(&TrackId(7)).unwrap(), "7");
        assert_eq!(serde_json::from_str::<ClipId>("42").unwrap(), ClipId(42));
    }

    #[test]
    fn clips_notes_lanes_and_comps_come_from_one_counter() {
        // The kind-agnostic lookups depend on this: a ClipId must be unique
        // against note/lane/comp ids too, or "the object with id 3" is ambiguous.
        let mut a = IdAlloc::new();
        let raws = [a.clip().0, a.note().0, a.lane().0, a.comp().0, a.marker().0];
        let mut sorted = raws.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(
            sorted.len(),
            raws.len(),
            "one pool, so no two share a number: {raws:?}"
        );
    }

    #[test]
    fn zero_is_never_minted_so_it_can_stay_the_unassigned_sentinel() {
        let mut a = IdAlloc::new();
        assert_eq!(a.track(), TrackId(1));
        assert_eq!(a.processor(), ProcessorId(1));
        assert_eq!(a.clip(), ClipId(1));
    }

    #[test]
    fn observing_a_loaded_document_never_remints_a_live_id() {
        // The load path's real hazard: a file carries ids but not the counter, so
        // a fresh allocator would hand out 1 again over a track already called 1.
        let mut doc = Document::default();
        let mut a = IdAlloc::new();
        doc.apply(crate::track::TrackCommand::Add {
            id: TrackId(9),
            kind: TrackKind::Midi,
            name: "loaded".into(),
        });
        doc.apply(crate::clip::ClipCommand::AddMidi {
            track: TrackId(9),
            clip: ClipId(400),
            start: MusicalTime::ZERO,
            len: MusicalTime::BEAT,
        });
        a.observe(&doc);
        assert_eq!(a.track(), TrackId(10));
        assert_eq!(a.clip(), ClipId(401));
    }

    #[test]
    fn a_track_that_is_gone_but_still_named_does_not_give_its_id_away() {
        let mut doc = Document::default();
        for id in [1, 2] {
            doc.apply(crate::track::TrackCommand::Add {
                id: TrackId(id),
                kind: TrackKind::Audio,
                name: "t".into(),
            });
        }
        doc.apply(crate::learn::LearnCommand::SetCcBinding {
            cc: 7,
            track: TrackId(2),
            target: crate::automation::AutomationTarget::TrackGain,
            min: -60.0,
            max: 6.0,
        });
        doc.apply(crate::routing::RoutingCommand::SaveScene { name: "mix".into() });
        doc.apply(crate::track::TrackCommand::Remove { id: TrackId(2) });
        let mut a = IdAlloc::new();
        a.observe(&doc);
        assert_eq!(a.track(), TrackId(3), "the knob and the scene still say 2");
    }
}
