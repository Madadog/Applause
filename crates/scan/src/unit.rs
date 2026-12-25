//! **What a scan is divided into** — and how it knows one has changed.
//!
//! A unit is one thing the child process loads: a CLAP bundle, a VST3 bundle,
//! or (see below) the whole of LV2. Units are the grain of everything else
//! here — the cache is keyed by unit, progress is counted in units, and a
//! crash is blamed on the unit that was in flight when the child died. Making
//! them any coarser would mean one bad plugin quarantining its neighbours;
//! making them finer is not possible, because a bundle is loaded whole.
//!
//! # Enumerating must not load anything
//!
//! The list is built in the **parent** — the DAW's own process — so every
//! function it uses is a directory walk and nothing more. `applause-hosts`
//! keeps that half separate for exactly this reason ([`clap_bundles`],
//! [`vst3_bundles`]): if enumeration could `dlopen`, the crash it is designed
//! to survive would happen before the child was ever spawned.
//!
//! [`clap_bundles`]: applause_hosts::clap_host::clap_bundles
//! [`vst3_bundles`]: applause_hosts::vst3_host::vst3_bundles
//!
//! # LV2 is one unit
//!
//! CLAP and VST3 are discovered by loading native code; LV2 is discovered by
//! parsing Turtle, and lilv builds a *world* or nothing — there is no "load
//! this one bundle" to divide it into. So the whole format is a single unit:
//! it is scanned in the child like the rest (a broken bundle can still take
//! lilv down with it), and its fingerprint is the set of installed `.lv2`
//! directories rather than one file's mtime.

use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use applause_plugin::PluginRef;

/// What an editor's [`id`](Unit::id) begins with.
pub(crate) const EDITOR: &str = "editor:";

/// One thing a child process loads in one go.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Unit {
    Clap(PathBuf),
    Vst3(PathBuf),
    /// Every installed LV2 bundle — see the module docs.
    Lv2,
    /// One plugin's editor, opened once where nobody sees it. Nothing is found
    /// by it; whether the child lives is the answer. Not part of a scan.
    Editor(PluginRef),
}

impl Unit {
    /// The cache key, and what the parent writes down the pipe. Stable across
    /// runs and readable in the cache file, which is worth more here than
    /// compactness: this is the string a user grepping for why their plugin
    /// never appears will find.
    pub fn id(&self) -> String {
        match self {
            Unit::Clap(p) => format!("clap:{}", p.display()),
            Unit::Vst3(p) => format!("vst3:{}", p.display()),
            Unit::Lv2 => "lv2:".to_string(),
            // One line, and no two of them alike.
            Unit::Editor(plugin) => {
                let plugin = serde_json::to_string(plugin).unwrap_or_default();
                format!("{EDITOR}{plugin}")
            }
        }
    }

    /// The way back from [`id`](Self::id) — how the child reads its work list.
    pub fn from_id(id: &str) -> Option<Unit> {
        let (format, rest) = id.split_once(':')?;
        match format {
            "clap" => Some(Unit::Clap(PathBuf::from(rest))),
            "vst3" => Some(Unit::Vst3(PathBuf::from(rest))),
            "lv2" => Some(Unit::Lv2),
            "editor" => serde_json::from_str(rest).ok().map(Unit::Editor),
            _ => None,
        }
    }

    /// What to call this in a progress line: the bundle's own name, without the
    /// path that means nothing to the reader and without the extension that is
    /// already shown as a format tag.
    pub fn label(&self) -> String {
        match self {
            Unit::Clap(p) | Unit::Vst3(p) => p
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| p.display().to_string()),
            Unit::Lv2 => "LV2 plugins".to_string(),
            Unit::Editor(_) => "an editor".to_string(),
        }
    }

    /// Whether the thing on disk is the same thing the cache remembers.
    ///
    /// Size and mtime rather than a content hash: a plugin bundle is tens of
    /// megabytes and this runs for every installed plugin on the way to a
    /// picker opening, where the whole point is not to pay for the disk. The
    /// failure mode of the cheap answer is an in-place overwrite that keeps
    /// both — which package managers do not do, and which a rescan fixes.
    ///
    /// A bundle is a *directory* for VST3 (and may be for CLAP), so this walks
    /// it: the shared object inside is what changes when a plugin is upgraded,
    /// and the directory's own mtime does not follow it.
    pub fn fingerprint(&self) -> String {
        let mut h = Fnv::new();
        match self {
            Unit::Clap(p) | Unit::Vst3(p) => stamp_path(p, &mut h, 0),
            // The *set* of installed bundles, so an LV2 plugin appearing or
            // being removed invalidates the one cached answer that covers them
            // all. Their contents are not walked: an LV2 bundle's Turtle is
            // small but there are hundreds of them, and the directory mtime
            // moves when its files are written.
            #[cfg(feature = "lv2")]
            Unit::Lv2 => {
                for dir in applause_hosts::lv2_host::lv2_bundle_dirs() {
                    stamp_path(&dir, &mut h, 2);
                }
            }
            #[cfg(not(feature = "lv2"))]
            Unit::Lv2 => {}
            Unit::Editor(plugin) => match plugin {
                PluginRef::Clap { bundle, .. } => stamp_path(bundle, &mut h, 0),
                PluginRef::Vst3 { module, .. } => stamp_path(module, &mut h, 0),
                #[cfg(feature = "lv2")]
                PluginRef::Lv2 { uri } => {
                    if let Some(bundle) = applause_hosts::lv2_host::bundle_of(uri) {
                        stamp_path(&bundle, &mut h, 0);
                    }
                }
                _ => {}
            },
        }
        format!("{:016x}", h.0)
    }
}

/// Every unit this build could scan, cheapest first — nothing is loaded here.
///
/// Deterministic order (each format's own list is sorted, and the formats are
/// in a fixed sequence) so that a scan interrupted by a crash resumes over the
/// same list, and so the cache is written the same way twice.
pub fn enumerate() -> Vec<Unit> {
    #[allow(unused_mut)] // nothing extends it when every format feature is off
    let mut out = Vec::new();
    #[cfg(feature = "clap")]
    out.extend(
        applause_hosts::clap_host::clap_bundles()
            .into_iter()
            .map(Unit::Clap),
    );
    #[cfg(feature = "vst3")]
    out.extend(
        applause_hosts::vst3_host::vst3_bundles()
            .into_iter()
            .map(Unit::Vst3),
    );
    #[cfg(feature = "lv2")]
    out.push(Unit::Lv2);
    out
}

/// Fold one path's identity, size and mtime into `h`, recursing `depth` levels
/// into a directory.
///
/// The depth limit is what keeps this cheap on a VST3 bundle, whose payload is
/// two levels down (`Contents/x86_64-linux/name.so`) but which may also carry a
/// deep tree of resources that no plugin upgrade leaves untouched.
fn stamp_path(path: &Path, h: &mut Fnv, depth: u32) {
    h.write(path.to_string_lossy().as_bytes());
    let Ok(meta) = std::fs::metadata(path) else {
        // A path that vanished between enumeration and here still gets a
        // fingerprint, and it is a *different* one from the same path present.
        h.write(b"<gone>");
        return;
    };
    h.write(&meta.len().to_le_bytes());
    if let Ok(mtime) = meta.modified() {
        if let Ok(since) = mtime.duration_since(UNIX_EPOCH) {
            h.write(&since.as_secs().to_le_bytes());
            h.write(&since.subsec_nanos().to_le_bytes());
        }
    }
    if meta.is_dir() && depth < 3 {
        let Ok(entries) = std::fs::read_dir(path) else {
            return;
        };
        // Sorted: `read_dir` hands back whatever order the directory happens to
        // be in, and a fingerprint that depended on that would invalidate the
        // cache at random.
        let mut children: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        children.sort();
        for c in children {
            stamp_path(&c, h, depth + 1);
        }
    }
}

/// FNV-1a, 64-bit. A hash and not a checksum: what is being detected is a
/// plugin being *upgraded*, not one being tampered with, and this needs no
/// dependency and no allocation.
struct Fnv(u64);

impl Fnv {
    fn new() -> Self {
        Fnv(0xcbf2_9ce4_8422_2325)
    }
    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 ^= *b as u64;
            self.0 = self.0.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn a_unit_survives_the_trip_down_the_pipe() {
        // The child reconstructs its work list from these strings, so an id
        // that did not round-trip would be a unit silently scanned as another
        // one — or, for a path with a colon in it, not at all.
        for u in [
            Unit::Clap("/home/a/.clap/Surge XT.clap".into()),
            Unit::Vst3("/usr/lib/vst3/Dexed.vst3".into()),
            Unit::Clap("/odd/name:with:colons.clap".into()),
            Unit::Lv2,
            Unit::Editor(PluginRef::Clap {
                bundle: "/odd/name \"quoted\".clap".into(),
                id: "a:b".into(),
            }),
        ] {
            assert!(!u.id().contains('\n'), "a line each");
            assert_eq!(Unit::from_id(&u.id()), Some(u.clone()), "{}", u.id());
        }
        assert_eq!(Unit::from_id("nonsense"), None);
        assert_eq!(
            Unit::from_id("ladspa:/x"),
            None,
            "an unknown format is not a unit"
        );
    }

    #[test]
    fn a_bundle_is_named_by_what_is_written_on_it() {
        assert_eq!(
            Unit::Clap("/home/a/.clap/Surge XT.clap".into()).label(),
            "Surge XT"
        );
        assert_eq!(
            Unit::Vst3("/usr/lib/vst3/Dexed.vst3".into()).label(),
            "Dexed"
        );
    }

    #[test]
    fn the_fingerprint_follows_the_file_and_not_the_clock() {
        let dir = tmp_dir("fingerprint");
        let bundle = dir.join("a.clap");
        std::fs::write(&bundle, b"one").expect("write");
        let unit = Unit::Clap(bundle.clone());

        let first = unit.fingerprint();
        assert_eq!(
            first,
            unit.fingerprint(),
            "the same file twice, two answers"
        );

        // The size changes, so this one is caught however coarse the clock is.
        std::fs::write(&bundle, b"a longer plugin").expect("write");
        assert_ne!(
            first,
            unit.fingerprint(),
            "an upgraded plugin looked unchanged"
        );

        // And a plugin that is no longer there is not the same as one that is.
        let gone = unit.fingerprint();
        std::fs::remove_file(&bundle).expect("remove");
        assert_ne!(gone, unit.fingerprint());

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_bundle_directory_is_fingerprinted_by_what_is_inside_it() {
        // The VST3 case, and the reason `stamp_path` recurses: a plugin
        // upgrade rewrites `Contents/x86_64-linux/*.so` and need not touch the
        // bundle directory itself. A fingerprint that stopped at the top would
        // serve a stale cache entry forever.
        let dir = tmp_dir("bundle");
        let inner = dir.join("Plug.vst3").join("Contents").join("x86_64-linux");
        std::fs::create_dir_all(&inner).expect("mkdir");
        std::fs::write(inner.join("Plug.so"), b"v1").expect("write");
        let unit = Unit::Vst3(dir.join("Plug.vst3"));

        let before = unit.fingerprint();
        std::fs::write(inner.join("Plug.so"), b"version two").expect("write");
        assert_ne!(before, unit.fingerprint(), "the payload changed unnoticed");

        // A file appearing inside the bundle counts too.
        let after = unit.fingerprint();
        std::fs::write(inner.join("extra.so"), b"x").expect("write");
        assert_ne!(after, unit.fingerprint());

        std::fs::remove_dir_all(&dir).ok();
    }

    /// A test directory of our own, so nothing here depends on the machine's
    /// plugins — which is the whole reason this crate exists.
    pub(crate) fn tmp_dir(what: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "applause-scan-test-{what}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).expect("make a test dir");
        dir
    }
}
