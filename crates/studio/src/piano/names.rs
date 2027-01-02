//! **What the keys are for besides notes**: the ones that choose how an
//! instrument is played, and the ones that have a name of their own.
//!
//! Three things have something to say. The strings and the winds have key
//! switches under or over their range, by the same [`Legend`] as the keyboard in
//! their window. A track of drums has its map, where it is known to be drums
//! and not guessed ([`applause_edit::drums::known_map`]). And a hosted plugin
//! may name its notes, which is how most of them say what their switches do.

use std::collections::BTreeMap;

use egui::Color32;

use applause_model::plugin::{BuiltinId, PluginInstance, PluginRef};
use applause_model::track::Track;

use crate::clavier::{Legend, Means};
use crate::faces::{strings, winds};
use crate::theme;

/// The names of one track's keys.
#[derive(Clone, Default, Debug)]
pub(crate) struct KeyNames {
    legend: Option<Legend>,
    named: BTreeMap<u8, String>,
    /// Where to look before anything is written: the lowest and highest of the main
    /// drums, or of what it plays most.
    home: Option<(u8, u8)>,
}

/// Where a bass mostly is: from its low E to two octaves over its A.
const LOW: (u8, u8) = (28, 48);

/// Where the sixteen pads of most kits are, and the second bass drum under them.
const PADS: std::ops::RangeInclusive<u8> = 35..=51;

fn legend(i: &PluginInstance) -> Option<Legend> {
    match i.plugin {
        PluginRef::Builtin(BuiltinId::Strings) => Some(strings::keys::legend_for(&i.params)),
        PluginRef::Builtin(BuiltinId::Winds) => Some(winds::keys::legend_for(&i.params)),
        _ => None,
    }
}

impl KeyNames {
    /// Those of `t`, whose plugin has said `said` of its notes.
    pub fn of(t: &Track, said: &[(u8, String)]) -> Self {
        let mut named = BTreeMap::new();
        let legend = t.instrument.as_ref().and_then(legend);
        let middle = |l: &Legend| (l.range.0 / 2 + l.range.1 / 2, l.range.0 / 2 + l.range.1 / 2);
        let low = crate::naming::plays_low(t).then_some(LOW);
        let mut home = low.or_else(|| legend.as_ref().map(middle));
        if let Some(map) = applause_edit::drums::known_map(t) {
            named.extend(map.get().lanes.iter().map(|l| (l.note, l.name.clone())));
            let keys = || named.keys().copied();
            let ends = |k: Vec<u8>| k.first().copied().zip(k.last().copied());
            home = ends(keys().filter(|k| PADS.contains(k)).collect())
                .or_else(|| ends(keys().take(16).collect()));
        }
        // What the plugin itself says is nearer the truth than a map for its kind,
        // but not than one somebody has chosen.
        for (key, name) in said.iter().filter(|(_, name)| !name.trim().is_empty()) {
            match t.drums.is_some() {
                true => drop(named.entry(*key).or_insert_with(|| name.clone())),
                false => drop(named.insert(*key, name.clone())),
            }
        }
        Self {
            legend,
            named,
            home,
        }
    }

    /// The keys to look at before anything is written, if not those round middle C.
    pub fn home(&self) -> Option<(u8, u8)> {
        self.home
    }

    /// What `key` does, if it chooses how to play and is no note.
    pub fn switch(&self, key: u8) -> Option<&Means> {
        self.legend.as_ref()?.of(key)
    }

    /// The colour of the keys that do that.
    pub fn colour(&self) -> Color32 {
        self.legend.as_ref().map_or(theme::selected(), |l| l.colour)
    }

    /// The word for `key`, if it has one that is not just its pitch.
    pub fn word(&self, key: u8) -> Option<&str> {
        let named = || self.named.get(&key).map(String::as_str);
        self.switch(key).map(|m| m.word).or_else(named)
    }

    /// The same in a line, for the pointer.
    pub fn says(&self, key: u8) -> Option<String> {
        match self.switch(key) {
            Some(m) => Some(format!("Key switch “{}”: {}", m.word, m.says)),
            None => self.word(key).map(str::to_string),
        }
    }

    /// The colour of a key that is `rest` where a key means nothing special.
    pub fn tint(&self, key: u8, rest: Color32) -> Color32 {
        self.legend.as_ref().map_or(rest, |l| l.tint(key, rest))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::ids::{ProcessorId, TrackId};
    use applause_model::track::TrackKind;

    fn track(name: &str, id: BuiltinId) -> Track {
        let mut t = Track::new(TrackId(1), TrackKind::Midi, name.into());
        t.instrument = Some(PluginInstance::new(ProcessorId(2), PluginRef::Builtin(id)));
        t
    }

    #[test]
    fn the_switches_are_those_of_the_instruments_own_keyboard() {
        for id in [BuiltinId::Strings, BuiltinId::Winds] {
            let names = KeyNames::of(&track("Band", id), &[]);
            let legend = names.legend.as_ref().expect("it has one");
            assert!(!legend.keys.is_empty(), "{id:?}");
            for m in &legend.keys {
                assert_eq!(names.word(m.key), Some(m.word));
                assert!(names.says(m.key).unwrap().contains(m.says));
            }
            // What is played on it is only a note.
            let middle = (legend.range.0 + legend.range.1) / 2;
            assert_eq!(names.word(middle), None);
        }
        let plain = KeyNames::of(&track("Lead", BuiltinId::PolySynth), &[]);
        assert!((0..128).all(|k| plain.word(k).is_none()));
    }

    #[test]
    fn drums_are_named_when_they_are_known_and_not_when_they_are_guessed() {
        let kit = KeyNames::of(&track("Beat", BuiltinId::DrumMachine), &[]);
        assert_eq!(kit.word(36), Some("Kick"));
        assert!(kit.switch(36).is_none());
        // A track that is only called something like it.
        let bass = KeyNames::of(&track("Kick bass", BuiltinId::PolySynth), &[]);
        assert_eq!(bass.word(36), None);
    }

    #[test]
    fn what_is_empty_is_looked_at_where_it_plays() {
        let home = |name, id| KeyNames::of(&track(name, id), &[]).home();
        assert_eq!(home("Beat", BuiltinId::DrumMachine), Some((35, 51)));
        assert_eq!(home("Finger Bass", BuiltinId::PolySynth), Some(LOW));
        // A sound under the heading of basses, whose name does not say so.
        assert_eq!(home("Acid 2", BuiltinId::PolySynth), Some(LOW));
        assert_eq!(home("Saw Lead", BuiltinId::PolySynth), None);
        assert!(home("Solo", BuiltinId::Winds).is_some());
    }

    #[test]
    fn a_plugins_own_names_are_used() {
        let said = [(24, "Legato".to_string()), (25, " ".into())];
        let names = KeyNames::of(&track("Hosted", BuiltinId::PolySynth), &said);
        assert_eq!(names.word(24), Some("Legato"));
        assert_eq!(names.word(25), None);
    }
}
