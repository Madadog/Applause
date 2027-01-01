//! **The pitch corrector.**

mod buzz;
mod choir;
pub mod ear;
pub mod frame;
pub mod hand;
mod panel;
pub mod params;
mod plain;
mod presets;
pub mod scale;
pub mod singer;
mod slots;
mod splice;
pub mod steer;
pub mod tape;
pub mod tuner;
pub mod vocoder;

use applause_plugin::Plugin;

use crate::shelf::Preset;

pub fn make() -> Box<dyn Plugin> {
    Box::new(tuner::VocalTune::new())
}

/// What it comes with.
pub fn presets() -> &'static [Preset] {
    presets::all()
}
