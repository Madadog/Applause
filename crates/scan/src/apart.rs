//! **Plugins that run in processes of their own**, because the user said so: the
//! ones they chose, or every one.
//!
//! Off for everything until then. What it costs and what it is good for are in
//! `applause_hosts::apart`; this is the choice, kept where the
//! [hidden plugins](crate::ignore) are and for the same reasons. It is this
//! machine's and not a project's: which plugins crash here is a fact about
//! what is installed here, and a project sounds the same either way.
//!
//! By plugin, as the hidden ones are, and so by format: the CLAP and the VST3 of
//! one synth are two programs, and one of them may well be fine.

use std::path::PathBuf;

use applause_plugin::PluginRef;
use serde::{Deserialize, Serialize};

use crate::ignore::{write_whole, Ignored};

/// Which plugins, and where that is written down.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Apart {
    /// `None` for a choice that never touches the disk ([`Apart::sealed`]).
    path: Option<PathBuf>,
    chosen: Choice,
}

#[derive(Clone, Default, PartialEq, Debug, Serialize, Deserialize)]
struct Choice {
    /// Every plugin, whatever `plugins` says.
    #[serde(default)]
    every: bool,
    /// The ones that were chosen, kept for when it is not every one.
    #[serde(default)]
    plugins: Vec<PluginRef>,
}

impl Apart {
    /// Read the choice. A file that is missing or broken is no plugin at all.
    pub fn load(path: impl Into<PathBuf>) -> Apart {
        let path = path.into();
        let said = std::fs::read_to_string(&path).ok();
        let chosen = said.and_then(|t| serde_json::from_str(&t).ok());
        Apart {
            path: Some(path),
            chosen: chosen.unwrap_or_default(),
        }
    }

    /// None, only in memory, for whoever is not the application on this machine.
    pub fn sealed() -> Apart {
        Apart::default()
    }

    /// Beside the list of hidden plugins.
    pub fn default_path() -> PathBuf {
        Ignored::default_path().with_file_name("plugins-apart.json")
    }

    /// Write it back. Nothing, for a sealed one.
    pub fn save(&self) -> std::io::Result<()> {
        match &self.path {
            Some(path) => write_whole(path, &self.chosen),
            None => Ok(()),
        }
    }

    /// Whether `plugin` runs in a process of its own. The built-ins never do.
    pub fn wants(&self, plugin: &PluginRef) -> bool {
        hosted(plugin) && (self.chosen.every || self.has(plugin))
    }

    /// Whether `plugin` is one of those chosen, which matters again when
    /// [`every`](Apart::every) does not hold.
    pub fn has(&self, plugin: &PluginRef) -> bool {
        self.chosen.plugins.contains(plugin)
    }

    /// Choose `plugin`, or not. Whether that changed anything.
    pub fn set(&mut self, plugin: &PluginRef, apart: bool) -> bool {
        if self.has(plugin) == apart || !hosted(plugin) {
            return false;
        }
        match apart {
            true => self.chosen.plugins.push(plugin.clone()),
            false => self.chosen.plugins.retain(|p| p != plugin),
        }
        true
    }

    pub fn every(&self) -> bool {
        self.chosen.every
    }

    /// Every plugin, or only those chosen. Whether that changed anything.
    pub fn set_every(&mut self, every: bool) -> bool {
        std::mem::replace(&mut self.chosen.every, every) != every
    }

    /// The ones chosen, in the order they were.
    pub fn chosen(&self) -> &[PluginRef] {
        &self.chosen.plugins
    }
}

/// Whether it is somebody else's code, which is all there is to keep apart.
pub fn hosted(plugin: &PluginRef) -> bool {
    match plugin {
        PluginRef::Clap { .. } | PluginRef::Lv2 { .. } | PluginRef::Vst3 { .. } => true,
        PluginRef::Builtin(_) | PluginRef::SoundFont { .. } => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::unit::tests::tmp_dir;
    use applause_plugin::BuiltinId;

    fn synth() -> PluginRef {
        PluginRef::Lv2 {
            uri: "urn:acme:synth".into(),
        }
    }

    #[test]
    fn nothing_is_chosen_until_somebody_does_and_that_is_remembered() {
        let dir = tmp_dir("apart");
        let path = dir.join("somewhere/plugins-apart.json");
        let mut apart = Apart::load(&path);
        assert!(!apart.wants(&synth()) && !apart.every() && apart.chosen().is_empty());
        assert!(apart.set(&synth(), true) && !apart.set(&synth(), true));
        apart.save().unwrap();
        assert!(!path.with_extension("json.tmp").exists());

        let mut apart = Apart::load(&path);
        assert_eq!(apart.chosen(), [synth()]);
        assert!(apart.wants(&synth()));
        assert!(apart.set(&synth(), false) && !apart.wants(&synth()));
        std::fs::write(&path, "{ no").unwrap();
        assert_eq!(Apart::load(&path).chosen(), []);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn every_plugin_is_every_one_that_is_not_built_in_and_forgets_no_choice() {
        let builtin = PluginRef::Builtin(BuiltinId::Reverb);
        let other = PluginRef::Lv2 { uri: "x:y".into() };
        let mut apart = Apart::sealed();
        assert!(!apart.set(&builtin, true));
        apart.set(&synth(), true);
        assert!(apart.set_every(true) && !apart.set_every(true));
        assert!(apart.wants(&other) && !apart.has(&other));
        assert!(!apart.wants(&builtin));
        let bank = PluginRef::SoundFont {
            path: "/x/piano.sf2".into(),
        };
        assert!(!apart.wants(&bank) && !apart.set(&bank, true));
        assert!(apart.set_every(false));
        assert!(apart.wants(&synth()) && !apart.wants(&other));
        apart.save().unwrap();
    }
}
