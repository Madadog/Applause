//! **Where SoundFonts are installed** — the `.sf2` banks the instrument picker
//! offers without being asked for a file.
//!
//! A bank is data, not code, so finding one is a directory listing in the
//! calling process: nothing is opened, nothing can crash, and nothing is worth
//! caching. The only machine-dependent part is *which* folders, and that is
//! decided from the environment in [`soundfonts`] alone; everything else takes
//! the answer as an argument, so a test can hand it folders of its own.

use std::path::PathBuf;

use applause_plugin::PluginKind;

use crate::{PluginDesc, PluginKey};

/// The SoundFonts installed where SoundFonts are installed: `soundfonts/` and
/// `sounds/sf2/` under each XDG data directory (`~/.local/share`, then
/// `/usr/local/share` and `/usr/share` unless `XDG_DATA_DIRS` says otherwise),
/// a few levels deep.
///
/// A directory listing and nothing more — no file is opened, so a broken bank
/// is listed and fails when it is chosen, with the reason in the slot. Named
/// by file, because the name inside the file is a read away. `.sf3`
/// (Vorbis-compressed) banks are left out: the player cannot read them.
pub fn soundfonts() -> Vec<PluginDesc> {
    soundfonts_in(&soundfont_dirs(&|k| std::env::var(k).ok()))
}

/// Where [`soundfonts`] looks, given the environment.
pub fn soundfont_dirs(var: &dyn Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    let home = var("HOME").filter(|h| !h.is_empty());
    let data_home = var("XDG_DATA_HOME")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .or_else(|| home.map(|h| PathBuf::from(h).join(".local/share")));
    let data_dirs = var("XDG_DATA_DIRS")
        .filter(|d| !d.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let mut roots: Vec<PathBuf> = data_home.into_iter().collect();
    roots.extend(
        data_dirs
            .split(':')
            .filter(|d| !d.is_empty())
            .map(PathBuf::from),
    );
    let mut out = Vec::new();
    for root in roots {
        for sub in ["soundfonts", "sounds/sf2"] {
            let dir = root.join(sub);
            if !out.contains(&dir) {
                out.push(dir);
            }
        }
    }
    out
}

/// Every `.sf2` under `dirs`, as instrument offers, sorted by name. The same
/// file reached twice (a symlinked folder) is listed once.
pub fn soundfonts_in(dirs: &[PathBuf]) -> Vec<PluginDesc> {
    fn walk(dir: &std::path::Path, depth: u32, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if depth > 0 {
                    walk(&path, depth - 1, out);
                }
            } else if path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("sf2"))
            {
                out.push(path);
            }
        }
    }
    let mut files = Vec::new();
    for dir in dirs {
        walk(dir, 3, &mut files);
    }
    let mut seen = Vec::new();
    files.retain(|f| {
        let real = f.canonicalize().unwrap_or_else(|_| f.clone());
        let fresh = !seen.contains(&real);
        seen.push(real);
        fresh
    });
    let mut descs: Vec<PluginDesc> = files
        .into_iter()
        .map(|path| PluginDesc {
            name: path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default(),
            vendor: "SoundFont".into(),
            kind: PluginKind::Instrument,
            key: PluginKey::SoundFont { path },
        })
        .collect();
    descs.sort_by_key(|d| d.name.to_lowercase());
    descs
}
