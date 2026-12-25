//! **What makes a track drums**: whose notes mean what, and which kit it is
//! part of.
//!
//! A track without this may still be a drum track: a frontend can tell by its
//! instrument, its name or its notes. This is for what cannot be told that way,
//! or that somebody has decided.
//!
//! # One kit, however many tracks
//!
//! A kit is not a thing in the document. It is the tracks that name the same
//! [`KitId`], so a whole kit on one track, a track to each drum, and anything
//! between are the same kind of thing and one editor does for all of them.
//! Which lanes are whose is [`Drums::lanes`].

pub use applause_music::drums::{map, DrumMap, Family, Piece};
use serde::{Deserialize, Serialize};

use crate::ids::KitId;

/// A track's place in a drum kit.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Drums {
    pub kit: KitId,
    /// Which of its notes plays which drum.
    pub map: MapRef,
    /// The notes of `map` that are this track's, or every one. What a kick
    /// track split out of a kit has: the kit's map and one lane of it, so that
    /// an empty track is still somewhere to draw a kick.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lanes: Option<Vec<u8>>,
    /// Shown as a piano roll all the same.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub piano: bool,
}

impl Drums {
    pub fn new(kit: KitId, map: MapRef) -> Self {
        Self {
            kit,
            map,
            lanes: None,
            piano: false,
        }
    }

    /// Whether `note` is one of this track's lanes.
    pub fn owns(&self, note: u8) -> bool {
        match &self.lanes {
            Some(mine) => mine.contains(&note),
            None => self.map.get().lane(note).is_some(),
        }
    }

    pub(crate) fn check(&self) -> Result<(), String> {
        let MapRef::Own(map) = &self.map else {
            return Ok(());
        };
        let mut seen = [false; 128];
        for l in &map.lanes {
            match seen.get_mut(l.note as usize) {
                None => return Err(format!("{} is not a note", l.note)),
                Some(true) => return Err(format!("note {} is in the drum map twice", l.note)),
                Some(new) => *new = true,
            }
        }
        Ok(())
    }
}

/// A drum map: one that comes with the program, by name, or one of the song's
/// own, whole. In the file the first is a word and the second is a map.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum MapRef {
    Builtin(String),
    Own(Box<DrumMap>),
}

impl MapRef {
    pub fn builtin(id: &str) -> Self {
        MapRef::Builtin(id.into())
    }

    pub fn own(map: DrumMap) -> Self {
        MapRef::Own(Box::new(map))
    }

    /// The map itself. A name this version does not know (a file from a later
    /// one) is read as General MIDI: every note is still shown, and the name is
    /// kept for a version that does know it.
    pub fn get(&self) -> &DrumMap {
        match self {
            MapRef::Builtin(id) => map::builtin(id).map_or(map::general(), |b| &b.map),
            MapRef::Own(map) => map,
        }
    }

    /// The song's own copy, to change. A built-in map becomes one.
    pub fn edited(&self) -> DrumMap {
        let mut map = self.get().clone();
        if matches!(self, MapRef::Builtin(_)) {
            map.name = format!("{} (edited)", map.name);
        }
        map
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_music::drums::Lane;

    #[test]
    fn a_built_in_map_is_saved_as_its_name_and_an_own_map_whole() {
        let gm = Drums::new(KitId(3), MapRef::builtin("gm"));
        let text = serde_json::to_string(&gm).unwrap();
        assert_eq!(text, r#"{"kit":3,"map":"gm"}"#);
        assert_eq!(serde_json::from_str::<Drums>(&text).unwrap(), gm);

        let own = Drums::new(
            KitId(3),
            MapRef::own(DrumMap {
                name: "Mine".into(),
                lanes: vec![Lane::named(60, "Kick")],
            }),
        );
        let text = serde_json::to_string(&own).unwrap();
        assert_eq!(
            text,
            r#"{"kit":3,"map":{"name":"Mine","lanes":[{"note":60,"name":"Kick","piece":"Kick"}]}}"#
        );
        assert_eq!(serde_json::from_str::<Drums>(&text).unwrap(), own);
    }

    #[test]
    fn a_map_from_a_later_version_is_read_as_general_midi_and_kept() {
        let d: Drums = serde_json::from_str(r#"{"kit":1,"map":"something-new"}"#).unwrap();
        assert_eq!(d.map.get().name, "General MIDI");
        assert!(serde_json::to_string(&d).unwrap().contains("something-new"));
    }
}
