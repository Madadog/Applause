//! **What was learned last time** — so that the second picker opening is
//! instant, and so a plugin that killed the scanner is not asked to do it
//! again.
//!
//! The cache is the other half of the out-of-process design, and it carries
//! more weight than a speed-up. A scan that had to load every installed plugin
//! on every launch would be slow *and* would meet the crashing one every time;
//! writing down "this bundle killed the child" turns a permanently broken DAW
//! into a plugin that is missing from the list and named in a report.
//!
//! # What invalidates an entry
//!
//! The unit's [`fingerprint`](crate::Unit::fingerprint) — size and mtime of
//! what is on disk. That is deliberately the *only* thing: no expiry, no
//! version-of-the-week. An answer about a file that has not changed does not
//! go stale, and a plugin that crashes is only worth retrying once its author
//! has shipped something new — which is exactly what a changed fingerprint
//! says. A user who disagrees has [`Cache::forget_bad`], reached from the CLI
//! and the picker.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::wire::Finding;

/// The cache file's own format version. A bump discards what is on disk rather
/// than trying to read it: this is a cache, and the cost of being wrong about
/// its shape is much higher than the cost of one more scan.
const FORMAT: u32 = 1;

/// How a unit's scan ended.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum Outcome {
    /// The child loaded it and lived. Possibly finding nothing, which is a
    /// real answer and worth remembering — a `.so` that is not a plugin is
    /// otherwise re-loaded on every scan forever.
    Ok(Vec<Finding>),
    /// The child died while this unit was open. What the whole design exists
    /// to convert a dead DAW into.
    Crashed { note: String },
    /// The child was still holding this unit when the parent gave up on it.
    /// A plugin that hangs is as unusable as one that crashes, and is far more
    /// confusing live: the DAW simply stops.
    TimedOut,
}

impl Outcome {
    /// Whether this is a unit the scanner refuses to load again.
    pub fn is_bad(&self) -> bool {
        !matches!(self, Outcome::Ok(_))
    }

    /// Why, in a few words, for a report or a picker footer.
    pub fn why(&self) -> String {
        match self {
            Outcome::Ok(_) => "ok".into(),
            Outcome::Crashed { note } => format!("crashed the scanner ({note})"),
            Outcome::TimedOut => "did not finish loading".into(),
        }
    }
}

/// One remembered unit.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Entry {
    pub fingerprint: String,
    pub outcome: Outcome,
}

/// Everything remembered about this machine's plugins.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Cache {
    #[serde(default)]
    format: u32,
    /// Keyed by [`Unit::id`](crate::Unit::id). A `BTreeMap` so the file is
    /// written in a stable order and a diff of two of them means something.
    #[serde(default)]
    entries: BTreeMap<String, Entry>,
}

impl Default for Cache {
    /// An empty cache **of the current format** — written by hand rather than
    /// derived, so that a cache in memory and the same cache read back off
    /// disk are the same value.
    fn default() -> Self {
        Cache {
            format: FORMAT,
            entries: BTreeMap::new(),
        }
    }
}

impl Cache {
    /// Read the cache, or start an empty one.
    ///
    /// Never fails: an unreadable, truncated or wrong-version cache is a cache
    /// miss and nothing more. The one thing this must not do is refuse to
    /// start a DAW because a file in `~/.cache` has a stray brace in it.
    pub fn load(path: &Path) -> Cache {
        let Ok(text) = std::fs::read_to_string(path) else {
            return Cache::default();
        };
        match serde_json::from_str::<Cache>(&text) {
            Ok(c) if c.format == FORMAT => c,
            _ => Cache::default(),
        }
    }

    /// Write it back, atomically — a crash mid-write leaves the previous cache
    /// rather than half of this one. (Which is not hypothetical here: the
    /// process this runs in is one whose *job* is to load code that crashes.)
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, json)?;
        std::fs::rename(&tmp, path)
    }

    /// What is remembered about this unit, if what is remembered is still
    /// about the thing that is on disk now.
    pub fn get(&self, unit_id: &str, fingerprint: &str) -> Option<&Outcome> {
        let e = self.entries.get(unit_id)?;
        (e.fingerprint == fingerprint).then_some(&e.outcome)
    }

    /// Write down what happened to a unit.
    pub fn put(&mut self, unit_id: &str, fingerprint: &str, outcome: Outcome) {
        self.entries.insert(
            unit_id.to_string(),
            Entry {
                fingerprint: fingerprint.to_string(),
                outcome,
            },
        );
    }

    /// Forget every quarantined unit, so the next scan tries them again.
    /// Returns how many were let out.
    ///
    /// The escape hatch for the case the fingerprint cannot see: a plugin that
    /// crashed because of something *else* on the machine — a missing library,
    /// a display that was not there — and now would not. Without this the only
    /// cure is deleting a file in `~/.cache` that the user has to know about.
    pub fn forget_bad(&mut self) -> usize {
        let before = self.entries.len();
        self.entries.retain(|_, e| !e.outcome.is_bad());
        before - self.entries.len()
    }

    /// Drop everything, good and bad — a full rescan.
    pub fn forget_all(&mut self) {
        self.entries.clear();
    }

    /// Forget units that are no longer installed, so an uninstalled plugin
    /// does not sit in the file (and in the "these were skipped" report)
    /// forever.
    pub fn retain(&mut self, live: impl Fn(&str) -> bool) {
        self.entries.retain(|id, _| live(id));
    }

    /// The quarantined units, by id — what a report tells the user about.
    pub fn bad(&self) -> Vec<(&str, &Outcome)> {
        self.entries
            .iter()
            .filter(|(_, e)| e.outcome.is_bad())
            .map(|(id, e)| (id.as_str(), &e.outcome))
            .collect()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Where the cache lives: `$XDG_CACHE_HOME/applause/plugins.json`, else
/// `$HOME/.cache/applause/plugins.json`, else a temp dir.
///
/// The cache directory and not the config one, because this is exactly what
/// XDG means by a cache: derived from the machine's state, rederivable at any
/// time, and no loss to the user if it is deleted.
pub fn default_path() -> PathBuf {
    root_from(
        std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from),
        std::env::var_os("HOME").map(PathBuf::from),
    )
    .join("plugins.json")
}

/// The resolution, with the environment passed in — pure, so it can be tested
/// without a test setting `HOME` out from under whichever test runs beside it.
fn root_from(xdg: Option<PathBuf>, home: Option<PathBuf>) -> PathBuf {
    xdg.filter(|p| p.is_absolute())
        .or_else(|| home.map(|h| h.join(".cache")))
        .unwrap_or_else(std::env::temp_dir)
        .join("applause")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::unit::tests::tmp_dir;
    use applause_plugin::PluginRef;

    fn finding(name: &str) -> Finding {
        Finding {
            plugin: PluginRef::Lv2 {
                uri: format!("urn:test:{name}"),
            },
            name: name.into(),
            vendor: "t".into(),
            instrument: false,
        }
    }

    #[test]
    fn what_was_learned_is_still_there_next_launch() {
        let dir = tmp_dir("cache-roundtrip");
        let path = dir.join("plugins.json");

        let mut c = Cache::default();
        c.put("clap:/x/a.clap", "f1", Outcome::Ok(vec![finding("A")]));
        c.put(
            "vst3:/x/b.vst3",
            "f2",
            Outcome::Crashed {
                note: "signal 11".into(),
            },
        );
        c.save(&path).expect("save");

        let back = Cache::load(&path);
        assert_eq!(back, c, "the cache did not survive being written down");
        assert_eq!(
            back.get("clap:/x/a.clap", "f1"),
            Some(&Outcome::Ok(vec![finding("A")]))
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn an_entry_is_only_about_the_file_it_was_about() {
        // The upgrade case. An entry that answered for any fingerprint would
        // pin a plugin to the version it had when it was first scanned — and,
        // worse, keep an upgraded plugin quarantined for the crash the old
        // build caused.
        let mut c = Cache::default();
        c.put("clap:/x/a.clap", "old", Outcome::Ok(vec![finding("A")]));
        assert!(c.get("clap:/x/a.clap", "new").is_none());
        assert!(c.get("clap:/x/other.clap", "old").is_none());
    }

    #[test]
    fn a_broken_cache_file_is_a_miss_and_not_a_failure() {
        let dir = tmp_dir("cache-broken");
        let path = dir.join("plugins.json");

        assert!(Cache::load(&path).is_empty(), "a missing file is empty");

        std::fs::write(&path, "{ this is not json").expect("write");
        assert!(
            Cache::load(&path).is_empty(),
            "garbage must not stop a scan"
        );

        // A file from a future (or past) version is discarded, not misread.
        std::fs::write(
            &path,
            r#"{"format":99,"entries":{"clap:/x":{"fingerprint":"f","outcome":{"Ok":[]}}}}"#,
        )
        .expect("write");
        assert!(Cache::load(&path).is_empty());

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn quarantine_can_be_let_out_without_losing_the_good_answers() {
        // What the user reaches for when a plugin crashed for a reason that
        // was not the plugin's fault. It must not cost them the scan of every
        // *working* plugin, or nobody will use it twice.
        let mut c = Cache::default();
        c.put("clap:/x/a.clap", "f", Outcome::Ok(vec![finding("A")]));
        c.put(
            "vst3:/x/b.vst3",
            "f",
            Outcome::Crashed {
                note: "boom".into(),
            },
        );
        c.put("lv2:", "f", Outcome::TimedOut);

        assert_eq!(c.bad().len(), 2);
        assert_eq!(c.forget_bad(), 2);
        assert!(c.bad().is_empty());
        assert!(
            c.get("clap:/x/a.clap", "f").is_some(),
            "the good answer went with it"
        );
    }

    #[test]
    fn an_uninstalled_plugin_stops_being_remembered() {
        let mut c = Cache::default();
        c.put("clap:/x/a.clap", "f", Outcome::Ok(vec![]));
        c.put(
            "clap:/x/gone.clap",
            "f",
            Outcome::Crashed { note: "x".into() },
        );
        c.retain(|id| id != "clap:/x/gone.clap");
        assert_eq!(c.len(), 1);
        assert!(
            c.bad().is_empty(),
            "a plugin that is not installed is not a problem"
        );
    }

    #[test]
    fn xdg_wins_then_home_then_a_temp_dir() {
        assert_eq!(
            root_from(Some("/xdg".into()), Some("/home/a".into())),
            PathBuf::from("/xdg/applause")
        );
        assert_eq!(
            root_from(None, Some("/home/a".into())),
            PathBuf::from("/home/a/.cache/applause")
        );
        // A relative XDG_CACHE_HOME is ignored by the spec — honouring it would
        // put the cache wherever the app happened to be started from.
        assert_eq!(
            root_from(Some("rel".into()), Some("/home/a".into())),
            PathBuf::from("/home/a/.cache/applause")
        );
        assert!(root_from(None, None).starts_with(std::env::temp_dir()));
    }
}
