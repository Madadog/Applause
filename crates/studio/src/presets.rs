//! **Presets** — a plugin's sound kept by name on this machine, and put back on
//! any instance of the same plugin.
//!
//! A preset is a [`Patch`]: the parameter values and, for a plugin that keeps
//! one, its state chunk. It is stored as a small JSON file in a folder per
//! plugin under `$XDG_DATA_HOME/applause/presets`. The folder is named for the
//! plugin's identity, not its file — a CLAP by its id, a VST3 by its class — so
//! a plugin that is moved or upgraded keeps its presets.
//!
//! Loading one is an ordinary undoable edit (`PluginCommand::SetPatch`).
//! Machine-local, like the keymap: a project never carries a library, and
//! nothing here runs in a test unless the test points it at a folder of its
//! own.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::SystemTime;

use applause_model::plugin::{Patch, PluginInstance, PluginRef};

use crate::intent::{Intent, Preset};

/// `$XDG_DATA_HOME/applause/presets`, else `~/.local/share/applause/presets`,
/// else the temp directory.
pub fn root() -> PathBuf {
    let xdg = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute());
    let home = std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share"));
    xdg.or(home)
        .unwrap_or_else(std::env::temp_dir)
        .join("applause")
        .join("presets")
}

/// The presets on this machine.
#[derive(Clone, Debug)]
pub struct Library {
    root: PathBuf,
    read: Read,
}

/// The presets of one plugin, by name, in order.
pub type Kept = Rc<Vec<(String, Patch)>>;

/// What has been read, by folder, and when that folder was last written to. It is
/// asked for in every frame of a window that is open.
type Read = Rc<RefCell<HashMap<PathBuf, (Option<SystemTime>, Kept)>>>;

impl Library {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into(), read: Read::default() }
    }

    /// Every preset saved for `plugin`, by name, in order.
    pub fn names(&self, plugin: &PluginRef) -> Vec<String> {
        named_in(&self.folder(plugin))
    }

    /// Every preset saved for `plugin` and what is in it.
    pub fn kept(&self, plugin: &PluginRef) -> Kept {
        let folder = self.folder(plugin);
        let written = std::fs::metadata(&folder).and_then(|m| m.modified()).ok();
        if let Some((when, kept)) = self.read.borrow().get(&folder) {
            if *when == written {
                return kept.clone();
            }
        }
        let names = self.names(plugin).into_iter();
        let read = names.filter_map(|n| self.load(plugin, &n).ok().map(|patch| (n, patch)));
        let kept = Kept::new(read.collect());
        self.read.borrow_mut().insert(folder, (written, kept.clone()));
        kept
    }

    /// The names of every preset there is, by [`Self::key`] of their plugin.
    pub fn everything(&self) -> BTreeMap<String, Vec<String>> {
        let folders = std::fs::read_dir(&self.root).into_iter().flatten().flatten();
        let each = folders.filter(|e| e.path().is_dir()).map(|e| {
            let key = e.file_name().to_string_lossy().into_owned();
            (key, named_in(&e.path()))
        });
        each.collect()
    }

    /// What is in a "Presets" menu for `instance`: each of them, saving, and
    /// throwing away.
    pub fn menu(&self, ui: &mut egui::Ui, instance: &PluginInstance) -> Option<Intent> {
        let mut out = None;
        let names = self.names(&instance.plugin);
        for name in &names {
            if ui.button(name).clicked() {
                out = Some(Preset::Load(instance.id, name.clone()));
                ui.close();
            }
        }
        if names.is_empty() {
            ui.label(egui::RichText::new("none saved yet").weak());
        }
        ui.separator();
        if ui.button("Save Preset…").clicked() {
            out = Some(Preset::Save(instance.id));
            ui.close();
        }
        if !names.is_empty() {
            ui.menu_button("Rename", |ui| {
                for name in &names {
                    if ui.button(name).clicked() {
                        out = Some(Preset::Rename(instance.id, name.clone()));
                        ui.close();
                    }
                }
            });
            ui.menu_button("Delete", |ui| {
                for name in &names {
                    if ui.button(name).clicked() {
                        out = Some(Preset::Delete(instance.id, name.clone()));
                        ui.close();
                    }
                }
            });
        }
        out.map(Intent::Preset)
    }

    /// Keep `patch` as `name`, replacing a preset of that name. Returns the
    /// name it was stored under, which is `name` with anything a file system
    /// would object to replaced.
    pub fn save(&self, plugin: &PluginRef, name: &str, patch: &Patch) -> std::io::Result<String> {
        let name = clean(name);
        if name.is_empty() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "a preset needs a name",
            ));
        }
        let path = self.file(plugin, &name);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&path, serde_json::to_vec_pretty(patch)?)?;
        self.read.borrow_mut().clear();
        Ok(name)
    }

    /// The preset `name` for `plugin`.
    pub fn load(&self, plugin: &PluginRef, name: &str) -> std::io::Result<Patch> {
        let bytes = std::fs::read(self.file(plugin, name))?;
        serde_json::from_slice(&bytes).map_err(std::io::Error::other)
    }

    pub fn delete(&self, plugin: &PluginRef, name: &str) -> std::io::Result<()> {
        self.read.borrow_mut().clear();
        std::fs::remove_file(self.file(plugin, name))
    }

    /// Call the preset `name` something else, in place of one that is called so.
    /// Returns what it is called now: see [`Self::save`].
    pub fn rename(&self, plugin: &PluginRef, name: &str, to: &str) -> std::io::Result<String> {
        let patch = self.load(plugin, name)?;
        let to = self.save(plugin, to, &patch)?;
        // A disk that does not tell capitals apart has written over the old file,
        // and lists it once, as it was called.
        if to != name && self.names(plugin).contains(&to) {
            self.delete(plugin, name)?;
        }
        Ok(to)
    }

    fn file(&self, plugin: &PluginRef, name: &str) -> PathBuf {
        self.folder(plugin).join(format!("{name}.json"))
    }

    fn folder(&self, plugin: &PluginRef) -> PathBuf {
        self.root.join(Self::key(plugin))
    }

    /// What the folder of a plugin's presets is called.
    pub fn key(plugin: &PluginRef) -> String {
        let who = match plugin {
            PluginRef::Builtin(b) => format!("builtin-{b:?}"),
            PluginRef::Clap { id, .. } => format!("clap-{id}"),
            PluginRef::Lv2 { uri } => format!("lv2-{uri}"),
            PluginRef::Vst3 { uid, .. } => format!("vst3-{uid}"),
            // One folder for every bank: the player's parameters mean the same
            // whichever file it holds, so a patch is worth trying on another.
            PluginRef::SoundFont { .. } => "soundfont".to_string(),
        };
        clean(&who)
    }

    /// Where the library lives.
    pub fn root(&self) -> &Path {
        &self.root
    }
}

/// What the presets in a folder are called, in order.
fn named_in(folder: &Path) -> Vec<String> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let files = entries.map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json"));
    let names = files.filter_map(|p| Some(p.file_stem()?.to_string_lossy().into_owned()));
    let mut names: Vec<String> = names.collect();
    names.sort_by_key(|n| n.to_lowercase());
    names
}

/// A name a file system will take: path separators and control characters
/// replaced, surrounding space and dots trimmed.
pub(crate) fn clean(name: &str) -> String {
    let replaced: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    replaced.trim().trim_matches('.').trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::plugin::BuiltinId;

    /// A library in a folder of this test's own, removed as its thread ends.
    fn library(tag: &str) -> Library {
        thread_local! {
            static ROOT: tempfile::TempDir = tempfile::Builder::new()
                .prefix("applause-presets-")
                .tempdir()
                .expect("a scratch folder");
        }
        Library::new(ROOT.with(|root| root.path().join(tag)))
    }

    #[test]
    fn a_preset_is_kept_by_name_for_its_plugin_alone() {
        let lib = library("kept");
        let synth = PluginRef::Builtin(BuiltinId::PolySynth);
        let reverb = PluginRef::Builtin(BuiltinId::Reverb);
        let patch = Patch {
            params: vec![(0, 0.25), (3, 1.0)],
            state: Some([0, 255, 7].into()),
            ..Patch::default()
        };
        assert_eq!(lib.save(&synth, "Warm Pad", &patch).unwrap(), "Warm Pad");
        lib.save(&synth, "bass", &Patch::default()).unwrap();

        assert_eq!(lib.names(&synth), ["bass", "Warm Pad"], "case-blind order");
        assert!(lib.names(&reverb).is_empty(), "another plugin's library");
        assert_eq!(
            lib.load(&synth, "Warm Pad").unwrap(),
            patch,
            "state included"
        );

        lib.delete(&synth, "bass").unwrap();
        assert_eq!(lib.names(&synth), ["Warm Pad"]);
    }

    #[test]
    fn a_preset_is_called_something_else_and_what_is_read_keeps_up() {
        let lib = library("renamed");
        let synth = PluginRef::Builtin(BuiltinId::PolySynth);
        let patch = Patch { params: vec![(0, 0.25)], ..Patch::default() };
        assert!(lib.kept(&synth).is_empty());
        lib.save(&synth, "Preset 1", &patch).unwrap();
        assert_eq!(*lib.kept(&synth), [("Preset 1".to_string(), patch.clone())]);
        // Another copy of the library is the same one.
        let same = lib.clone();
        assert_eq!(same.rename(&synth, "Preset 1", "Howling").unwrap(), "Howling");
        assert_eq!(*lib.kept(&synth), [("Howling".to_string(), patch.clone())]);
        assert_eq!(lib.rename(&synth, "Howling", "Howling").unwrap(), "Howling");
        assert_eq!(lib.names(&synth), ["Howling"], "its own name is no loss");
        let all = lib.everything();
        assert_eq!(all[&Library::key(&synth)], ["Howling"]);

        let other = Patch { params: vec![(0, 0.5)], ..Patch::default() };
        lib.save(&synth, "Howling", &other).unwrap();
        assert_eq!(lib.kept(&synth)[0].1, other, "written over");
        lib.delete(&synth, "Howling").unwrap();
        assert!(lib.kept(&synth).is_empty());
    }

    #[test]
    fn a_name_is_made_safe_and_an_empty_one_refused() {
        let lib = library("names");
        let synth = PluginRef::Builtin(BuiltinId::PolySynth);
        assert_eq!(
            lib.save(&synth, " a/b: c ", &Patch::default()).unwrap(),
            "a_b_ c"
        );
        assert!(lib.save(&synth, " .. ", &Patch::default()).is_err());
    }

    #[test]
    fn a_plugin_is_known_by_its_identity_not_its_file() {
        let lib = library("identity");
        let here = PluginRef::Clap {
            bundle: "/usr/lib/clap/Synth.clap".into(),
            id: "com.example.synth".into(),
        };
        let moved = PluginRef::Clap {
            bundle: "/home/me/.clap/Synth.clap".into(),
            id: "com.example.synth".into(),
        };
        lib.save(&here, "lead", &Patch::default()).unwrap();
        assert_eq!(lib.names(&moved), ["lead"]);
    }
}
