//! **The convolution reverb.**

use applause_plugin::{Plugin, PluginKind};

use crate::shelf::Preset;

pub fn make() -> Box<dyn Plugin> {
    Box::new(crate::stub::Stub::new(
        PluginKind::Effect,
        "Convolution Reverb",
    ))
}

/// What it comes with.
pub fn presets() -> &'static [Preset] {
    &[]
}
