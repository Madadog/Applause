//! **The granular effect.**

use applause_plugin::{Plugin, PluginKind};

use crate::shelf::Preset;

pub fn make() -> Box<dyn Plugin> {
    Box::new(crate::stub::Stub::new(PluginKind::Effect, "Granular"))
}

/// What it comes with.
pub fn presets() -> &'static [Preset] {
    &[]
}
