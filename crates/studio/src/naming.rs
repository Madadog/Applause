//! **A track goes by its sound until somebody names it.** A new one is *MIDI 3*, which says
//! nothing in a mixer. What is chosen to play on it is a name that does, and it changes with
//! the sound for as long as nobody has typed one.

use applause_model::ids::TrackId;
use applause_model::plugin::PluginInstance;
use applause_model::track::{Track, TrackCommand, TrackKind};
use applause_model::{Command, Document};

use crate::faces::presets;

/// `name` without the number that keeps it apart from another of the same.
fn bare(name: &str) -> &str {
    match name.rsplit_once(' ') {
        Some((before, n)) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => before,
        _ => name,
    }
}

/// Whether the name of `t` is one it was given for what it is, and that nobody typed.
fn given(t: &Track) -> bool {
    let is = |name: &str| {
        let of_sound = |i: &PluginInstance| {
            crate::rack::name(i) == name || presets::factory(&i.plugin).iter().any(|(n, _)| *n == name)
        };
        name == "MIDI" || t.instrument.as_ref().is_some_and(of_sound)
    };
    is(bare(&t.name)) || is(&t.name)
}

/// Whether `t` plays low: by its name, or by the heading that the sound it is named for is
/// under.
pub(crate) fn plays_low(t: &Track) -> bool {
    use applause_edit::ops::form::{named, Role};
    let sound = |i: &PluginInstance| {
        let under = |of: &str| presets::families(&i.plugin).iter().any(|(f, all)| *f == "Bass" && all.contains(&of));
        named(&crate::rack::name(i)) == Some(Role::Bass) || given(t) && under(bare(&t.name))
    };
    named(&t.name) == Some(Role::Bass) || t.instrument.as_ref().is_some_and(sound)
}

/// `track` named for `sound`, which it is about to play, if its name is not somebody's own.
pub(crate) fn after(doc: &Document, track: TrackId, sound: &str) -> Option<Command> {
    let t = doc.track(track)?;
    if t.kind != TrackKind::Midi || sound.trim().is_empty() || !given(t) || bare(&t.name) == sound {
        return None;
    }
    let taken = |name: &str| doc.tracks.iter().any(|o| o.id != track && o.name == name);
    let more = (2..).map(|n| format!("{sound} {n}"));
    let name = std::iter::once(sound.to_string()).chain(more).find(|name| !taken(name))?;
    Some(TrackCommand::Rename { id: track, name }.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::ids::ProcessorId;
    use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};

    fn song(names: &[&str]) -> Document {
        let mut d = Document::default();
        for (i, name) in names.iter().enumerate() {
            let (track, kind) = (TrackId(i as u64 + 1), TrackKind::Midi);
            d.apply(TrackCommand::Add { id: track, kind, name: (*name).into() });
            d.apply(PluginCommand::Insert {
                track,
                slot: PluginSlot::Instrument,
                id: ProcessorId(i as u64 + 1),
                plugin: PluginRef::Builtin(BuiltinId::PolySynth),
            });
        }
        d
    }

    fn named(d: &Document, track: u64, sound: &str) -> Option<String> {
        match after(d, TrackId(track), sound)? {
            Command::Track(TrackCommand::Rename { name, .. }) => Some(name),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_track_goes_by_its_sound_until_somebody_names_it() {
        let d = song(&["MIDI 1", "Finger Bass", "Verse keys", "PolySynth 2"]);
        assert_eq!(named(&d, 1, "Saw Lead").as_deref(), Some("Saw Lead"));
        assert_eq!(named(&d, 1, "Finger Bass").as_deref(), Some("Finger Bass 2"));
        assert_eq!(named(&d, 2, "Acid").as_deref(), Some("Acid"));
        assert_eq!(named(&d, 2, "Finger Bass"), None);
        assert_eq!(named(&d, 3, "Acid"), None);
        assert_eq!(named(&d, 4, "Acid").as_deref(), Some("Acid"));
    }
}
