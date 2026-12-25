//! **Voices that come from files**, each as a [`Bank`](applause_speech::Bank)
//! for a speaking instrument to speak with.
//!
//! [`open`] takes whatever the user pointed at and finds out what it is.

// Named for its manifest alone: see `crates/one-build/Cargo.toml`.
use applause_one_build as _;

mod ahead;
mod bytes;
mod grains;
mod join;
#[cfg(test)]
mod kit;
pub mod play;
mod shelf;
mod sound;
mod text;
mod utau;
mod work;

use std::path::Path;
use std::sync::Arc;

use applause_speech::Bank;

/// Open a voice: a file or a folder. What is wrong with one that cannot be
/// opened is said in words for the screen.
pub fn open(path: &Path) -> Result<Arc<dyn Bank>, String> {
    // Nothing here is meant to panic, and a file nobody has thought of is still
    // no reason to lose the song.
    let open = std::panic::AssertUnwindSafe(|| open_any(path));
    std::panic::catch_unwind(open)
        .unwrap_or_else(|_| Err(format!("{} is damaged", file_name(path))))
}

fn open_any(path: &Path) -> Result<Arc<dyn Bank>, String> {
    let meta = std::fs::metadata(path)
        .map_err(|e| format!("{} cannot be opened: {e}", file_name(path)))?;
    // Any file of a folder that is a voice stands for the folder.
    let folder = match meta.is_dir() {
        true => Some(path),
        false => path.parent().filter(|folder| {
            let name = file_name(path).to_lowercase();
            let of_a_bank = ["ini", "txt", "yaml", "map", "wav", "frq"];
            let kind = name.rsplit_once('.').map_or("", |(_, kind)| kind);
            name == "oto.ini" || of_a_bank.contains(&kind) && utau::is_one(folder)
        }),
    };
    if let Some(folder) = folder {
        if utau::is_one(folder) {
            return utau::open(folder);
        }
        if let Some(network) = ahead::kokoro::in_folder(folder) {
            return ahead::kokoro::open(&network);
        }
        return Err(format!(
            "there is no voice of a kind known here in {}",
            file_name(folder)
        ));
    }
    let name = file_name(path);
    let kind = path.extension().and_then(|e| e.to_str());
    match kind.map(str::to_lowercase).as_deref() {
        Some("onnx") if path.with_file_name(format!("{name}.json")).is_file() => {
            ahead::piper::open(path)
        }
        Some("onnx") => ahead::kokoro::open(path),
        Some("flitevox") => ahead::flite::open(path),
        Some("htsvoice") => ahead::hts::open(path),
        // Either of the two that belong together.
        Some("json") if name.ends_with(".onnx.json") => {
            ahead::piper::open(&path.with_file_name(name.trim_end_matches(".json")))
        }
        _ => Err(format!("{name} is not a voice of a kind known here")),
    }
}

/// The last part of a path, for showing.
fn file_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}
