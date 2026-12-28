//! **What plays a part**, where nobody has said: the instrument it is cast
//! with ([`super::cast`]), or the user's own SoundFont at the right program.
//!
//! The same [`Voice`] is heard while browsing and given to the track that a
//! part makes for itself, so what arrives in the song is what was listened to.

use std::path::PathBuf;

use applause_model::document::Command;
use applause_model::ids::{ProcessorId, TrackId};
use applause_model::plugin::{
    BuiltinId, Patch, PluginCommand, PluginInstance, PluginRef, PluginSlot, State,
};
use applause_model::track::{Track, TrackCommand};
use applause_session::Through;
use serde::{Deserialize, Serialize};

use super::cast::{cast, kit_level, preset, side};
use super::{Chair, Recipe};

/// Where the sounds come from.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Sounds {
    #[default]
    Builtin,
    /// A General MIDI SoundFont.
    Font(PathBuf),
}

/// An instrument, how it is set, and how loud it is among the others.
#[derive(Clone, PartialEq, Debug)]
pub struct Voice {
    pub name: &'static str,
    pub plugin: PluginRef,
    pub params: Vec<(u32, f32)>,
    /// What it has beyond parameters.
    pub state: Option<State>,
    /// Where the fader of its track is, and its pan.
    pub gain_db: f32,
    pub pan: f32,
}

impl Voice {
    /// For a preview to play through.
    pub fn through(self) -> Through {
        match (self.plugin, self.state) {
            (PluginRef::SoundFont { path }, _) => Through::Font(path, self.params),
            (PluginRef::Builtin(id), None) => Through::Built(id, self.params),
            (PluginRef::Builtin(id), Some(state)) => Through::Drawn(id, self.params, state),
            _ => Through::Own,
        }
    }

    fn patch(&self) -> Patch {
        let params = self.params.iter().map(|&(id, v)| (id, f64::from(v)));
        Patch {
            params: params.collect(),
            state: self.state.clone(),
            sounds: Vec::new(),
        }
    }

    /// The commands that make it `track`'s instrument.
    pub fn put(&self, track: TrackId, id: ProcessorId) -> Vec<Command> {
        let slot = PluginSlot::Instrument;
        vec![
            PluginCommand::Insert {
                track,
                slot,
                id,
                plugin: self.plugin.clone(),
            }
            .into(),
            PluginCommand::SetPatch {
                track,
                slot,
                patch: self.patch(),
            }
            .into(),
        ]
    }

    /// The commands that set `track`'s fader and its pan to what suits it.
    pub fn mix(&self, track: TrackId) -> Vec<Command> {
        let (id, db, pan) = (track, self.gain_db, self.pan);
        vec![
            TrackCommand::SetGain { id, db }.into(),
            TrackCommand::SetPan { id, pan }.into(),
        ]
    }

    /// Whether `track` has this for an instrument, and nobody has touched it.
    pub fn is_on(&self, track: &Track) -> bool {
        let as_it_was = |i: &PluginInstance| {
            let patch = self.patch();
            i.plugin == self.plugin && i.params == patch.params && i.state == patch.state
        };
        track.instrument.as_ref().is_some_and(as_it_was)
    }

    /// Whether `track`'s fader and its pan are where [`mix`](Self::mix) puts
    /// them.
    pub fn is_mixed_on(&self, track: &Track) -> bool {
        (track.gain_db, track.pan) == (self.gain_db, self.pan)
    }
}

/// What to play `chair`'s part of `recipe` on.
pub fn voice(recipe: &Recipe, chair: Chair, sounds: &Sounds) -> Voice {
    let program = recipe.program(chair);
    let name = match chair {
        Chair::Drums => "Drums",
        _ => called(program),
    };
    if let Sounds::Font(path) = sounds {
        let preset = match chair {
            Chair::Drums => 128.0 * 128.0 + f32::from(kit(recipe.genre()).1),
            _ => f32::from(program),
        };
        return Voice {
            name,
            plugin: PluginRef::SoundFont { path: path.clone() },
            params: vec![(0, preset)],
            state: None,
            gain_db: 0.0,
            pan: 0.0,
        };
    }
    let (instrument, (params, state), gain_db) = match chair {
        Chair::Drums => {
            let kit = kit(recipe.genre()).0;
            let params = vec![(0, f32::from(kit))];
            (BuiltinId::DrumMachine, (params, None), kit_level(kit))
        }
        _ => {
            let entry = recipe.player(chair).map_or("", |p| p.id);
            let (on, name, db) = cast(entry).unwrap_or((BuiltinId::PolySynth, "Keys", 0.0));
            (on, preset(on, name).unwrap_or_default(), db)
        }
    };
    Voice {
        name,
        plugin: PluginRef::Builtin(instrument),
        params,
        state: state.map(State::from),
        gain_db,
        pan: match chair {
            Chair::Chords => side(program),
            _ => 0.0,
        },
    }
}

/// What a track is called that plays a General MIDI program.
fn called(program: u8) -> &'static str {
    match program {
        0..=3 => "Piano",
        4..=5 => "Electric Piano",
        7 => "Clavinet",
        8..=15 => "Bells",
        16..=19 => "Organ",
        20..=23 => "Accordion",
        24..=25 => "Acoustic Guitar",
        26..=31 => "Electric Guitar",
        32 | 43 => "Upright Bass",
        38..=39 => "Synth Bass",
        33..=37 => "Bass",
        40..=55 => "Strings",
        58 => "Tuba",
        56..=79 => "Brass",
        88..=95 => "Pad",
        _ => "Synth",
    }
}

/// The drum machine's kits of struck drums, by what it calls them.
const STUDIO: u8 = 20;
const BIG_ROCK: u8 = 21;
const JAZZ_KIT: u8 = 22;
const BRUSHES: u8 = 23;
const DRY_FUNK: u8 = 24;
const PERCUSSION: u8 = 25;

/// The drum machine's kit for a genre, and the program of the General MIDI one.
/// The first that says the genre, or its family, or everybody's.
fn kit(genre: &str) -> (u8, u8) {
    const STANDARD: u8 = 0;
    const ROOM: u8 = 8;
    const POWER: u8 = 16;
    const ELECTRONIC: u8 = 24;
    const TR808: u8 = 25;
    const JAZZ: u8 = 32;
    const BRUSH: u8 = 40;
    const ORCHESTRA: u8 = 48;
    let (family, own) = genre.split_once('/').unwrap_or((genre, ""));
    match (family, own) {
        ("Afro", "Amapiano" | "Gqom") => (33, ELECTRONIC),
        (
            "Afro" | "Brazilian" | "Latin" | "Middle Eastern" | "Flamenco",
            "Urbano" | "Reggaeton",
        ) => (34, TR808),
        ("Afro" | "Brazilian" | "Latin" | "Middle Eastern" | "Flamenco", _) => {
            (PERCUSSION, STANDARD)
        }
        ("Ballad", "Pop") => (STUDIO, ROOM),
        ("Ballad", "Rock") => (BIG_ROCK, ROOM),
        ("Disco", "Nu") => (33, ELECTRONIC),
        ("Drum & Bass", _) => (1, ELECTRONIC),
        ("Electronic", "Ambient") => (50, ELECTRONIC),
        ("Electronic", "Downtempo" | "Trip Hop") => (48, STANDARD),
        ("Electronic", "Dubstep" | "Grime") => (35, ELECTRONIC),
        ("Electronic", "Electro" | "Footwork") => (36, TR808),
        ("Electronic", "Gabber" | "Hardstyle") => (39, ELECTRONIC),
        ("Electronic", "Industrial") => (38, ELECTRONIC),
        ("Electronic", "Synthwave") => (37, ELECTRONIC),
        ("Electronic", "IDM" | "Experimental") => (51, ELECTRONIC),
        ("Electronic", "Breaks" | "Big Beat") => (DRY_FUNK, POWER),
        ("Electronic", _) => (1, ELECTRONIC),
        ("Hip Hop", "Boom Bap" | "Golden Age" | "Lo-fi") => (48, STANDARD),
        ("Hip Hop", "Old School" | "West Coast") => (0, TR808),
        ("Hip Hop", _) => (34, TR808),
        ("House", "Chicago") => (1, ELECTRONIC),
        ("House", _) => (33, ELECTRONIC),
        ("Indian", _) => (PERCUSSION, STANDARD),
        ("Jazz", "Ballad" | "Waltz" | "Cool") => (BRUSHES, BRUSH),
        ("Jazz", "Fusion") => (STUDIO, STANDARD),
        ("Jazz", _) => (JAZZ_KIT, JAZZ),
        ("Metal", _) => (BIG_ROCK, POWER),
        ("Orchestral", _) => (STUDIO, ORCHESTRA),
        ("Pop", "Synth" | "Dance" | "Modern") => (33, ELECTRONIC),
        ("R&B", "New Jack" | "Slow Jam") => (1, TR808),
        ("R&B", _) => (DRY_FUNK, STANDARD),
        ("Reggae", "Dancehall") => (33, ELECTRONIC),
        ("Disco" | "Funk" | "Reggae" | "Soul", _) => (DRY_FUNK, STANDARD),
        ("Rock", "Krautrock" | "Indie") => (STUDIO, STANDARD),
        ("Rock", _) => (BIG_ROCK, ROOM),
        ("Techno", "Minimal" | "Dub") => (51, ELECTRONIC),
        ("Techno", _) => (32, ELECTRONIC),
        _ => (STUDIO, STANDARD),
    }
}
