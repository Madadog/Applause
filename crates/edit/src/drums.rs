//! **Drum kits as they are drawn and edited**: which tracks are drums, which
//! of their notes is which drum, and the one list of lanes that comes of it.
//!
//! A track is drums because somebody said so ([`Track::drums`]), or because it
//! looks like it ([`map_of`]). A [`Kit`] is then every track that shares the
//! first one's kit, and its lanes are theirs one after another. One track with
//! a whole kit on it and sixteen tracks with a drum each come out as the same
//! list, and that is what lets one grid edit both.
//!
//! Nothing here changes a document; [`crate::ops::drums`] does.

use applause_model::document::Document;
use applause_model::drums::{Drums, MapRef};
use applause_model::ids::{KitId, TrackId};
use applause_model::plugin::PluginRef;
use applause_model::track::{Track, TrackKind};
use applause_music::detect::{looks_like_drums, TrackNotes};
use applause_music::drums::{guess, map, DrumMap, Family, Lane as MapLane, Piece};

/// A kit: one or more tracks, as one list of lanes.
#[derive(Clone, PartialEq, Debug)]
pub struct Kit {
    /// `None` while nobody has said the track is drums: it only looks it.
    pub id: Option<KitId>,
    /// In the order of the track list.
    pub parts: Vec<Part>,
    /// Top to bottom, a track's together.
    pub lanes: Vec<Lane>,
}

/// One track of a kit.
#[derive(Clone, PartialEq, Debug)]
pub struct Part {
    pub track: TrackId,
    pub name: String,
    pub map: MapRef,
}

/// One row of the grid: a note of a track.
#[derive(Clone, PartialEq, Debug)]
pub struct Lane {
    pub track: TrackId,
    pub note: u8,
    pub name: String,
    pub piece: Option<Piece>,
    /// Another way of striking `piece`.
    pub alt: bool,
    /// Put away by the user. It still shows if anything is played on it.
    pub hidden: bool,
    /// A lane of the track's map, and not just a note that turned up.
    pub known: bool,
    /// How many notes the track has here, its other takes not counted.
    pub hits: u32,
}

impl Lane {
    pub fn family(&self) -> Option<Family> {
        self.piece.map(Piece::family)
    }

    /// Whether it is drawn when only lanes in use are asked for, or however few
    /// are: a note nobody has a name for is still a note.
    pub fn shows(&self, only_used: bool) -> bool {
        self.hits > 0 || !(self.hidden || only_used)
    }
}

impl Kit {
    /// The kit `track` is in, or `None` if it is not drums, or is to be shown
    /// as a piano roll all the same.
    pub fn of(doc: &Document, track: TrackId) -> Option<Kit> {
        let t = doc.track(track)?;
        match &t.drums {
            Some(d) if d.piano => None,
            Some(d) => Some(Self::shared(doc, d.kit)),
            None => {
                let map = map_of(t)?;
                Some(Self::build(None, vec![(t, map, None)]))
            }
        }
    }

    /// The kit a roll on `track` is a drum roll of, or `None` if it is a piano
    /// roll: which it is until somebody says otherwise. That a track looks like
    /// drums is no reason to take the keyboard away from who is writing on it.
    pub fn shown(doc: &Document, track: TrackId) -> Option<Kit> {
        let said = doc.track(track)?.drums.as_ref()?;
        (!said.piano).then(|| Self::shared(doc, said.kit))
    }

    /// Every track that names `kit`.
    pub fn shared(doc: &Document, kit: KitId) -> Kit {
        let tracks = doc.tracks.iter().filter_map(|t| {
            let d = t.drums.as_ref().filter(|d| d.kit == kit)?;
            Some((t, d.map.clone(), d.lanes.as_deref()))
        });
        Self::build(Some(kit), tracks.collect())
    }

    fn build(id: Option<KitId>, tracks: Vec<(&Track, MapRef, Option<&[u8]>)>) -> Kit {
        let mut lanes = Vec::new();
        for (t, map, own) in &tracks {
            lanes.extend(lanes_of(t, map.get(), *own));
        }
        let parts = tracks.into_iter().map(|(t, map, _)| Part {
            track: t.id,
            name: t.name.clone(),
            map,
        });
        Kit {
            id,
            parts: parts.collect(),
            lanes,
        }
    }

    /// The part of it that is on one track.
    pub fn only(&self, track: TrackId) -> Kit {
        let mut kit = self.clone();
        kit.parts.retain(|p| p.track == track);
        kit.lanes.retain(|l| l.track == track);
        kit
    }

    pub fn tracks(&self) -> impl Iterator<Item = TrackId> + '_ {
        self.parts.iter().map(|p| p.track)
    }

    pub fn part(&self, track: TrackId) -> Option<&Part> {
        self.parts.iter().find(|p| p.track == track)
    }

    pub fn lane(&self, track: TrackId, note: u8) -> Option<&Lane> {
        (self.lanes.iter()).find(|l| l.track == track && l.note == note)
    }
}

/// A track's lanes: those of its map that are its own, in the map's order, and
/// then every other note it plays, high to low.
fn lanes_of(t: &Track, map: &DrumMap, own: Option<&[u8]>) -> Vec<Lane> {
    let hits = hits(t);
    let lane = |l: &MapLane| Lane {
        track: t.id,
        note: l.note,
        name: l.name.clone(),
        piece: l.piece,
        alt: l.alt,
        hidden: l.hidden,
        known: true,
        hits: hits[l.note as usize & 127],
    };
    let mine = |l: &&MapLane| {
        own.is_none_or(|own| own.contains(&l.note)) || hits[l.note as usize & 127] > 0
    };
    let mut out: Vec<Lane> = map.lanes.iter().filter(mine).map(lane).collect();
    let strangers = (0..128u8).rev().filter(|n| hits[*n as usize] > 0);
    for note in strangers.filter(|n| map.lane(*n).is_none()) {
        out.push(Lane {
            track: t.id,
            note,
            name: crate::ops::notes::pitch_name(note),
            piece: None,
            alt: false,
            hidden: false,
            known: false,
            hits: hits[note as usize],
        });
    }
    out
}

/// How often a track plays each note.
pub fn hits(t: &Track) -> [u32; 128] {
    let mut hits = [0; 128];
    for n in t.clips.iter().flat_map(|c| &c.notes) {
        hits[n.pitch as usize & 127] += 1;
    }
    hits
}

/// What the document says about a track being drums, or what it looks like.
/// For somebody about to say so: the kit id is only right for a track that has
/// one, and `None` means nothing about it is like drums.
pub fn map_of(t: &Track) -> Option<MapRef> {
    if let Some(d) = &t.drums {
        return Some(d.map.clone());
    }
    if t.kind != TrackKind::Midi {
        return None;
    }
    if let Some(map) = played_on(t) {
        return Some(map);
    }
    let hits = hits(t);
    // A track called "Kick" that only ever plays one note is a kick, whatever
    // note it is: that is what a sample player on a track of its own looks like.
    if let Some((piece, _)) = guess(&t.name) {
        let mut played = (0..128u8).filter(|n| hits[*n as usize] > 0);
        match (played.next(), played.next()) {
            (Some(note), None) => return Some(single(t, note)),
            (None, _) if t.instrument.is_some() => return Some(single(t, piece.gm())),
            _ => {}
        }
    }
    let asked = TrackNotes {
        name: t.name.clone(),
        notes: crate::harmony::song_notes(t, None),
        ..Default::default()
    };
    // Drums, but nobody's we know, are General MIDI: the notes it has no name
    // for are lanes all the same.
    looks_like_drums(&asked)
        .then(|| map::fitting(&hits).map_or(MapRef::builtin("gm"), |b| MapRef::builtin(b.id)))
}

/// The map of the drums a track's instrument has, where the instrument is one
/// that has drums and nothing else. Its name and its notes are not asked.
fn played_on(t: &Track) -> Option<MapRef> {
    if crate::harmony::is_kit(t) {
        return Some(MapRef::builtin("gm"));
    }
    let id = product(&t.instrument.as_ref()?.plugin)?;
    Some(MapRef::builtin(id))
}

/// What a track's notes are known to be: by what somebody said, or by its
/// instrument. For writing on a keyboard's keys, where a guess would be a
/// melody with the names of drums on it.
pub fn known_map(t: &Track) -> Option<MapRef> {
    match &t.drums {
        Some(d) => Some(d.map.clone()),
        None => played_on(t),
    }
}

/// The built-in map for a plugin, by what it or its file is called.
fn product(plugin: &PluginRef) -> Option<&'static str> {
    let file = |p: &std::path::Path| p.file_name().map(|n| n.to_string_lossy().into_owned());
    let text = match plugin {
        PluginRef::Builtin(_) | PluginRef::SoundFont { .. } => return None,
        PluginRef::Clap { bundle, id } => format!("{} {id}", file(bundle).unwrap_or_default()),
        PluginRef::Lv2 { uri } => uri.clone(),
        PluginRef::Vst3 { module, .. } => file(module)?,
    };
    map::for_product(&text).map(|b| b.id)
}

/// A map of one lane: the whole track, at `note`.
pub fn single(t: &Track, note: u8) -> MapRef {
    MapRef::own(DrumMap {
        name: t.name.clone(),
        lanes: vec![MapLane::named(note, t.name.clone())],
    })
}

/// The drum data a track has, or would have if somebody said it was what it
/// looks like. `kit` is the id for a track that has none.
pub fn declared(t: &Track, kit: impl FnOnce() -> KitId) -> Drums {
    match &t.drums {
        Some(d) => (**d).clone(),
        None => {
            let map = map_of(t).unwrap_or_else(|| MapRef::builtin("gm"));
            Drums::new(kit(), map)
        }
    }
}

/// A map by what a person types or a menu passes: its id, or its name.
pub fn map_named(typed: &str) -> Option<MapRef> {
    let typed = typed.trim();
    let same = |s: &str| s.eq_ignore_ascii_case(typed);
    map::builtins()
        .iter()
        .find(|b| same(b.id) || same(&b.map.name))
        .map(|b| MapRef::builtin(b.id))
}
