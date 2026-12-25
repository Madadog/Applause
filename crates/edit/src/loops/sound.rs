//! **What plays a part**, where nobody has said: an instrument that always
//! works, set up to be something like the one the part was written for, or the
//! user's own SoundFont at the right program.
//!
//! The same [`Voice`] is heard while browsing and given to the track that a
//! part makes for itself, so what arrives in the song is what was listened to.

use std::path::PathBuf;

use applause_model::document::Command;
use applause_model::ids::{ProcessorId, TrackId};
use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
use applause_session::Through;
use serde::{Deserialize, Serialize};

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

/// An instrument and how it is set.
#[derive(Clone, PartialEq, Debug)]
pub struct Voice {
    pub name: &'static str,
    pub plugin: PluginRef,
    pub params: Vec<(u32, f32)>,
}

impl Voice {
    /// For a preview to play through.
    pub fn through(self) -> Through {
        match self.plugin {
            PluginRef::SoundFont { path } => Through::Font(path, self.params),
            PluginRef::Builtin(id) => Through::Built(id, self.params),
            _ => Through::Own,
        }
    }

    /// The commands that make it `track`'s instrument.
    pub fn put(&self, track: TrackId, id: ProcessorId) -> Vec<Command> {
        let slot = PluginSlot::Instrument;
        let mut cmds: Vec<Command> = vec![PluginCommand::Insert {
            track,
            slot,
            id,
            plugin: self.plugin.clone(),
        }
        .into()];
        cmds.extend(self.params.iter().map(|&(param, value)| {
            PluginCommand::SetParam {
                track,
                slot,
                param,
                value: f64::from(value),
            }
            .into()
        }));
        cmds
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
        };
    }
    let (plugin, params) = match chair {
        Chair::Drums => {
            let params = vec![(0, f32::from(kit(recipe.genre()).0))];
            (BuiltinId::DrumMachine, params)
        }
        _ => (BuiltinId::PolySynth, patch(program).to_vec()),
    };
    Voice {
        name,
        plugin: PluginRef::Builtin(plugin),
        params,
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

// The synth's parameters, which the document knows by number.
const WAVE: u32 = 0;
const ATTACK: u32 = 1;
const DECAY: u32 = 2;
const SUSTAIN: u32 = 3;
const RELEASE: u32 = 4;
const CUTOFF: u32 = 5;
const LEVEL: u32 = 6;
const RESONANCE: u32 = 7;
const ENV: u32 = 8;
const ENV_DECAY: u32 = 10;
const ENV_SUSTAIN: u32 = 11;
const TOUCH: u32 = 13;
const WIDTH: u32 = 14;

const SINE: f32 = 0.0;
const SAW: f32 = 1.0;
const SQUARE: f32 = 2.0;
const TRIANGLE: f32 = 3.0;
const PULSE: f32 = 4.0;

/// The synth made into something that does what a General MIDI program does in
/// a band: a pluck where there is a pluck, held where it is held. It does not
/// sound like a piano.
fn patch(program: u8) -> &'static [(u32, f32)] {
    match program {
        // Piano, and what is struck.
        0..=3 => &[
            (WAVE, TRIANGLE),
            (ATTACK, 0.002),
            (DECAY, 1.1),
            (SUSTAIN, 0.08),
            (RELEASE, 0.18),
            (CUTOFF, 1400.0),
            (LEVEL, 0.34),
            (ENV, 1.8),
            (ENV_DECAY, 0.35),
            (TOUCH, 1.2),
        ],
        4..=5 => &[
            (WAVE, SINE),
            (ATTACK, 0.002),
            (DECAY, 1.4),
            (SUSTAIN, 0.15),
            (RELEASE, 0.25),
            (CUTOFF, 2600.0),
            (LEVEL, 0.32),
            (TOUCH, 1.0),
        ],
        7 => &[
            (WAVE, PULSE),
            (WIDTH, 0.22),
            (ATTACK, 0.001),
            (DECAY, 0.35),
            (SUSTAIN, 0.1),
            (RELEASE, 0.05),
            (CUTOFF, 1500.0),
            (LEVEL, 0.22),
            (RESONANCE, 2.0),
            (ENV, 1.5),
            (ENV_DECAY, 0.12),
            (TOUCH, 1.2),
        ],
        8..=15 => &[
            (WAVE, SINE),
            (ATTACK, 0.001),
            (DECAY, 0.9),
            (SUSTAIN, 0.0),
            (RELEASE, 0.6),
            (CUTOFF, 9000.0),
            (LEVEL, 0.34),
        ],
        // What is blown through or pumped.
        16..=23 => &[
            (WAVE, SQUARE),
            (ATTACK, 0.008),
            (DECAY, 0.1),
            (SUSTAIN, 0.9),
            (RELEASE, 0.06),
            (CUTOFF, 1800.0),
            (LEVEL, 0.19),
        ],
        // Guitars: the last two are the driven ones.
        24..=28 => &[
            (WAVE, SAW),
            (ATTACK, 0.002),
            (DECAY, 0.7),
            (SUSTAIN, 0.06),
            (RELEASE, 0.12),
            (CUTOFF, 1100.0),
            (LEVEL, 0.27),
            (ENV, 1.8),
            (ENV_DECAY, 0.18),
            (TOUCH, 1.4),
        ],
        29..=31 => &[
            (WAVE, SAW),
            (ATTACK, 0.003),
            (DECAY, 1.2),
            (SUSTAIN, 0.6),
            (RELEASE, 0.08),
            (CUTOFF, 2200.0),
            (LEVEL, 0.2),
            (RESONANCE, 1.2),
            (ENV, 0.8),
            (ENV_DECAY, 0.2),
        ],
        // Basses: one that is plucked, one with a wire in it, and the synths.
        32 | 35 | 43 => &[
            (WAVE, TRIANGLE),
            (ATTACK, 0.004),
            (DECAY, 0.9),
            (SUSTAIN, 0.25),
            (RELEASE, 0.08),
            (CUTOFF, 500.0),
            (LEVEL, 0.62),
            (ENV, 1.2),
            (ENV_DECAY, 0.12),
            (TOUCH, 0.8),
        ],
        33 | 34 | 36 | 37 => &[
            (WAVE, SAW),
            (ATTACK, 0.002),
            (DECAY, 0.9),
            (SUSTAIN, 0.35),
            (RELEASE, 0.06),
            (CUTOFF, 380.0),
            (LEVEL, 0.62),
            (RESONANCE, 0.9),
            (ENV, 2.0),
            (ENV_DECAY, 0.14),
            (TOUCH, 1.0),
        ],
        38..=39 => &[
            (WAVE, SAW),
            (ATTACK, 0.002),
            (DECAY, 0.3),
            (SUSTAIN, 0.7),
            (RELEASE, 0.05),
            (CUTOFF, 420.0),
            (LEVEL, 0.55),
            (RESONANCE, 2.5),
            (ENV, 2.2),
            (ENV_DECAY, 0.18),
            (ENV_SUSTAIN, 0.2),
        ],
        // Bowed, blown and swelling.
        40..=55 | 88..=103 => &[
            (WAVE, SAW),
            (ATTACK, 0.12),
            (DECAY, 0.5),
            (SUSTAIN, 0.85),
            (RELEASE, 0.4),
            (CUTOFF, 1500.0),
            (LEVEL, 0.25),
        ],
        56..=79 => &[
            (WAVE, SAW),
            (ATTACK, 0.02),
            (DECAY, 0.3),
            (SUSTAIN, 0.75),
            (RELEASE, 0.08),
            (CUTOFF, 900.0),
            (LEVEL, 0.4),
            (ENV, 1.3),
            (ENV_DECAY, 0.3),
            (ENV_SUSTAIN, 0.5),
            (TOUCH, 1.2),
        ],
        _ => &[
            (WAVE, SAW),
            (ATTACK, 0.003),
            (DECAY, 0.4),
            (SUSTAIN, 0.6),
            (RELEASE, 0.15),
            (CUTOFF, 2400.0),
            (LEVEL, 0.27),
            (ENV, 1.2),
            (ENV_DECAY, 0.2),
        ],
    }
}
