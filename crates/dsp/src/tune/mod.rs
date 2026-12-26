//! **The pitch corrector.**

pub mod vocoder;

use applause_plugin::{Plugin, PluginKind};

use crate::shelf::Preset;

pub fn make() -> Box<dyn Plugin> {
    Box::new(crate::stub::Stub::new(PluginKind::Effect, "Vocal Tune"))
}

/// What it comes with.
pub fn presets() -> &'static [Preset] {
    &[]
}
