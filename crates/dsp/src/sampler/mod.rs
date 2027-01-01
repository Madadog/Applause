//! **The sampler**: an instrument made of your own recordings.
//!
//! One recording across the keyboard, or thousands over keys and velocities, or
//! a loop cut into pieces: all of them are a [`map::Map`], which a project keeps
//! as a few bytes, over a list of recordings, which it keeps as files. The
//! knobs ([`params`]) are for the whole of it.
//!
//! | file | |
//! |---|---|
//! | [`map`], `bytes` | zones and groups, and what a project keeps of them |
//! | [`play`] | a map made ready, and where it is left for the audio thread |
//! | [`kernel`] | reading between two samples |
//! | [`levels`] | copies at half the rate, for playing far up |
//! | [`seam`] | the turn of a loop |
//! | [`voice`], [`env`], [`filter`], [`matrix`] | one note |
//! | `quick` | what moves something at the speed of sound |
//! | [`synth`] | the instrument |
//! | [`board`] | what can move what, for the window |
//! | [`made`] | sounds that come with it |
//! | [`names`], [`sfz`], [`bank`] | maps from file names, from SFZ and from a SoundFont |
//! | [`onsets`], [`pitch`] | where a loop can be cut, and what note a sound is |

pub mod bank;
pub mod board;
mod bytes;
pub mod env;
pub mod filter;
pub mod kernel;
mod laid;
pub mod levels;
pub mod made;
pub mod map;
pub mod matrix;
pub mod names;
pub mod onsets;
pub mod params;
pub mod pitch;
pub mod play;
pub mod presets;
mod quick;
pub mod seam;
pub mod sfz;
pub mod synth;
pub mod voice;

use applause_plugin::Plugin;

use crate::shelf::Preset;

pub fn make() -> Box<dyn Plugin> {
    Box::new(synth::Sampler::new())
}

/// What it comes with: where the knobs stand, over one of the sounds in
/// [`made`]. Loaded over somebody's own recordings, they are only the knobs.
pub fn presets() -> &'static [Preset] {
    presets::all()
}
