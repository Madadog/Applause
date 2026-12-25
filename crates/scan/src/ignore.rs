//! **Plugins the user does not want to see** — a list they wrote, not one the
//! scanner deduced.
//!
//! Two different things keep a plugin out of a picker, and conflating them
//! would be a bug with a support ticket attached:
//!
//! | | who decided | where it lives | when it lapses |
//! |---|---|---|---|
//! | **quarantine** ([`crate::cache`]) | the scanner, because the plugin crashed or hung | the *cache* | when the plugin changes on disk |
//! | **ignored** (here) | the user, because they do not want it | the *config* | never; only they can undo it |
//!
//! Hence the separate file, and hence the directory. A cache is by definition
//! disposable — clearing it must cost nothing but a rescan — and a user's list
//! of the forty plugins they never want to scroll past is not disposable at
//! all.
//!
//! # By plugin, not by bundle
//!
//! A bundle can hold twenty plugins (Airwindows Consolidated holds hundreds),
//! and "hide this one" is the thing a person means. So the key is the
//! [`PluginRef`] — the same key a document holds — which also means ignoring a
//! plugin does **not** stop it being scanned or loaded: a project that already
//! uses it still opens and still plays. Hiding something from a list is not the
//! same as breaking a session that names it, and the second would be a
//! spectacular way to lose somebody's mix.

use std::path::{Path, PathBuf};

use applause_plugin::PluginRef;
use serde::{Deserialize, Serialize};

/// The user's hidden-plugin list, and where to write it back.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Ignored {
    /// `None` for a sealed list — one that never touches the disk. See
    /// [`Ignored::sealed`].
    path: Option<PathBuf>,
    plugins: Vec<PluginRef>,
}

/// The file's shape. A struct rather than a bare array so a later version can
/// add a field without the old files becoming unreadable.
#[derive(Default, Serialize, Deserialize)]
struct File {
    #[serde(default)]
    plugins: Vec<PluginRef>,
}

impl Ignored {
    /// Read the list, or start an empty one. Never fails: an unreadable or
    /// broken file means nothing is hidden, which is the safe direction — the
    /// failure a user can see and fix, rather than plugins silently missing.
    pub fn load(path: impl Into<PathBuf>) -> Ignored {
        let path = path.into();
        let plugins = std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| serde_json::from_str::<File>(&t).ok())
            .map(|f| f.plugins)
            .unwrap_or_default();
        Ignored {
            path: Some(path),
            plugins,
        }
    }

    /// A list that is only in memory: nothing is read and nothing is ever
    /// written.
    ///
    /// What a fixture holds, and the reason it exists is the same as
    /// [`Catalogue::builtins_only`]'s one layer up: a test that hid a plugin
    /// would otherwise hide it in the *developer's* copy of the application,
    /// permanently, in a file they have no reason to look at.
    ///
    /// [`Catalogue::builtins_only`]: https://docs.rs/applause-session
    pub fn sealed() -> Ignored {
        Ignored::default()
    }

    /// Where the list lives: `$XDG_CONFIG_HOME/applause/plugins-ignored.json`,
    /// else `$HOME/.config/…`, else a temp dir. Config and not cache — see the
    /// module docs.
    pub fn default_path() -> PathBuf {
        config_root(
            std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from),
            std::env::var_os("HOME").map(PathBuf::from),
        )
        .join("plugins-ignored.json")
    }

    /// Write it back, atomically. A no-op for a sealed list.
    pub fn save(&self) -> std::io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        write_whole(
            path,
            &File {
                plugins: self.plugins.clone(),
            },
        )
    }

    pub fn contains(&self, plugin: &PluginRef) -> bool {
        self.plugins.contains(plugin)
    }

    /// Hide or unhide one plugin. Returns whether anything changed, so a caller
    /// can skip writing a file that would come out identical.
    pub fn set(&mut self, plugin: &PluginRef, ignore: bool) -> bool {
        let at = self.plugins.iter().position(|p| p == plugin);
        match (at, ignore) {
            (None, true) => {
                self.plugins.push(plugin.clone());
                true
            }
            (Some(i), false) => {
                self.plugins.remove(i);
                true
            }
            _ => false,
        }
    }

    /// Unhide everything. Returns how many were shown again.
    pub fn clear(&mut self) -> usize {
        let n = self.plugins.len();
        self.plugins.clear();
        n
    }

    pub fn iter(&self) -> impl Iterator<Item = &PluginRef> {
        self.plugins.iter()
    }

    pub fn len(&self) -> usize {
        self.plugins.len()
    }

    pub fn is_empty(&self) -> bool {
        self.plugins.is_empty()
    }
}

/// Write `what` to `path` as JSON, all of it or none.
pub(crate) fn write_whole(path: &Path, what: &impl Serialize) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let json = serde_json::to_string_pretty(what)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, json)?;
    std::fs::rename(&tmp, path)
}

/// The config directory, with the environment passed in — pure, so a test can
/// check the rules without setting `HOME` out from under whichever test runs
/// beside it. Same rules as everywhere else in this workspace.
fn config_root(xdg: Option<PathBuf>, home: Option<PathBuf>) -> PathBuf {
    xdg.filter(|p| p.is_absolute())
        .or_else(|| home.map(|h| h.join(".config")))
        .unwrap_or_else(std::env::temp_dir)
        .join("applause")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::unit::tests::tmp_dir;
    use applause_plugin::BuiltinId;

    fn reverb() -> PluginRef {
        PluginRef::Builtin(BuiltinId::Reverb)
    }

    fn clap() -> PluginRef {
        PluginRef::Clap {
            bundle: "/x/a.clap".into(),
            id: "acme.synth".into(),
        }
    }

    #[test]
    fn a_hidden_plugin_is_still_hidden_next_launch() {
        let dir = tmp_dir("ignored");
        let path = dir.join("plugins-ignored.json");

        let mut list = Ignored::load(&path);
        assert!(list.is_empty(), "a missing file hides nothing");
        assert!(list.set(&clap(), true));
        list.save().expect("save");

        let back = Ignored::load(&path);
        assert!(back.contains(&clap()));
        assert!(!back.contains(&reverb()));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn hiding_twice_and_showing_what_was_never_hidden_change_nothing() {
        // The return value is what decides whether a file is written, so a
        // wrong one means either a lost choice or an fsync per frame.
        let mut list = Ignored::sealed();
        assert!(list.set(&clap(), true));
        assert!(!list.set(&clap(), true));
        assert!(list.set(&clap(), false));
        assert!(!list.set(&clap(), false));
        assert!(!list.set(&reverb(), false));
        assert!(list.is_empty());
    }

    #[test]
    fn a_sealed_list_never_writes_anything() {
        // What a fixture relies on. Without it, a test that hides a plugin
        // hides it in the developer's own application, in a file they have no
        // reason to go and look at.
        let mut list = Ignored::sealed();
        list.set(&clap(), true);
        list.save()
            .expect("a sealed save is a no-op, not a failure");
        assert_eq!(list.len(), 1, "sealed means unwritten, not inert");
    }

    #[test]
    fn a_broken_file_hides_nothing_rather_than_failing_to_start() {
        let dir = tmp_dir("ignored-broken");
        let path = dir.join("plugins-ignored.json");
        std::fs::write(&path, "{ not json").expect("write");
        assert!(Ignored::load(&path).is_empty());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_list_lives_in_the_config_directory_and_not_the_cache() {
        // The distinction the module docs are about: clearing a cache must not
        // cost the user their choices.
        assert_eq!(
            config_root(Some("/xdg".into()), Some("/home/a".into())),
            PathBuf::from("/xdg/applause")
        );
        assert_eq!(
            config_root(None, Some("/home/a".into())),
            PathBuf::from("/home/a/.config/applause")
        );
        assert!(Ignored::default_path().ends_with("plugins-ignored.json"));
        assert_ne!(
            Ignored::default_path().parent(),
            crate::cache::default_path().parent(),
            "the user's choices and the disposable cache share a directory"
        );
    }
}
