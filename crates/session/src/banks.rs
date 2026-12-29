//! **What is in a SoundFont, as though it were a folder.**
//!
//! A bank is one file with hundreds of recordings in it and the instruments
//! they are for. Everything here that takes a file takes a path, so what is
//! in a bank has one too ([`place`]): the bank's own, then what it is and its
//! number, then its name. `Strings.sf2/sample 12/Cello C3.wav` is a recording
//! and `Strings.sf2/instrument 42/Cello` is an instrument. There is no such
//! file, and [`inside`] says so and what is meant.
//!
//! To be listened to or drawn, a recording is read out of the bank
//! ([`reader`]). To be used it has to be a file of its own, that a project can
//! find again, that another program can open and that is still there when the
//! bank is not: [`unpack`] writes one, once.

use std::io::{self, Cursor};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

#[doc(hidden)]
pub use applause_audio_file::soundfont::testing;
pub use applause_audio_file::soundfont::{Preset, Sample, Sound, SoundFont};
use applause_audio_file::WavReader;

use crate::samples::called;

mod all;
mod listen;
pub use all::Unpacking;
pub(crate) use listen::{held, tune, Held};

/// What the names of banks end in.
pub const ENDINGS: [&str; 1] = ["sf2"];

/// How many banks are remembered, of those looked into last. What there is to
/// remember of one is a few hundred kilobytes: none of its audio.
const REMEMBERED: usize = 4;

/// How long a file's name may be, in letters.
const LONGEST_NAME: usize = 80;

/// What can be taken out of a bank.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Inside {
    /// By the number the SoundFont player has for it
    /// ([`Preset::number`](applause_audio_file::soundfont::Preset::number)).
    Instrument(u32),
    /// The sample that a recording is known by.
    Sound(usize),
}

pub fn is_bank(path: &Path) -> bool {
    let end = path.extension().and_then(|e| e.to_str());
    end.is_some_and(|end| ENDINGS.iter().any(|e| end.eq_ignore_ascii_case(e)))
}

/// Where something in a bank is, for whoever wants a path.
pub fn place(bank: &Path, what: Inside, name: &str) -> PathBuf {
    let name = safe(name);
    match what {
        Inside::Instrument(n) => bank.join(format!("instrument {n}")).join(name),
        Inside::Sound(n) => bank.join(format!("sample {n}")).join(name + ".wav"),
    }
}

/// The bank a path leads into, and what is meant in it. Nothing for one that is
/// only a file.
pub fn inside(path: &Path) -> Option<(PathBuf, Inside)> {
    let numbered = path.parent()?;
    let bank = numbered.parent().filter(|p| is_bank(p))?;
    let (what, n) = numbered.file_name()?.to_str()?.split_once(' ')?;
    let what = match what {
        "instrument" => Inside::Instrument(n.parse().ok()?),
        "sample" => Inside::Sound(n.parse().ok()?),
        _ => return None,
    };
    Some((bank.to_path_buf(), what))
}

/// The file that a path leads to, or into.
pub fn file(path: &Path) -> PathBuf {
    inside(path).map_or_else(|| path.to_path_buf(), |(bank, _)| bank)
}

/// A bank that was looked into, and how the file was then.
struct Known {
    path: PathBuf,
    stamp: (Option<SystemTime>, u64),
    font: Arc<SoundFont>,
}

static KNOWN: Mutex<Vec<Known>> = Mutex::new(Vec::new());

/// What is in a bank. It is read again only if the file has changed.
pub fn open(path: &Path) -> Result<Arc<SoundFont>, String> {
    let wrong = |e: io::Error| format!("{}: {e}", called(path));
    let meta = std::fs::metadata(path).map_err(wrong)?;
    let stamp = (meta.modified().ok(), meta.len());
    let known = || KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    let same = |k: &Known| k.path == path && k.stamp == stamp;
    if let Some(k) = known().iter().find(|k| same(k)) {
        return Ok(k.font.clone());
    }
    let font = Arc::new(SoundFont::open(path).map_err(wrong)?);
    let mut all = known();
    all.retain(|k| k.path != path);
    all.truncate(REMEMBERED - 1);
    all.insert(
        0,
        Known {
            path: path.to_path_buf(),
            stamp,
            font: font.clone(),
        },
    );
    Ok(font)
}

/// The one instrument there is in a bank, or nothing if there are more to
/// choose from.
pub fn only(bank: &Path) -> Result<Option<PathBuf>, String> {
    let font = open(bank)?;
    Ok(match font.presets.as_slice() {
        [one] => Some(place(bank, Inside::Instrument(one.number()), &one.name)),
        _ => None,
    })
}

/// The recording known by sample `n`.
pub fn sound(font: &SoundFont, n: usize) -> Option<Sound> {
    let all = font.sounds();
    let is = |s: &&Sound| s.first() == n;
    all.iter().find(is).copied()
}

/// The instrument at a path that leads to one: its bank, where it is in that and
/// its number.
pub(crate) fn instrument(path: &Path) -> Result<(Arc<SoundFont>, usize, u32), String> {
    let Some((bank, Inside::Instrument(n))) = inside(path) else {
        return Err(format!("{} is not an instrument", called(path)));
    };
    let font = open(&bank)?;
    let at = font.numbered(n).ok_or("it is not in the bank")?;
    Ok((font, at, n))
}

/// What is in the recording at a path that leads into a bank.
fn wav(bank: &Path, n: usize) -> io::Result<Vec<u8>> {
    let font = open(bank).map_err(io::Error::other)?;
    let sound = sound(&font, n).ok_or(io::Error::other("it is not in the bank"))?;
    font.wav(sound)
}

/// A recording, whether it is a file or in a bank.
pub fn reader(path: &Path) -> io::Result<WavReader<'static>> {
    match inside(path) {
        Some((bank, Inside::Sound(n))) => WavReader::new(Cursor::new(wav(&bank, n)?)),
        _ => WavReader::open(path),
    }
}

/// The recording at a path that leads into a bank, as a file of its own in
/// `into`. Any other path is what it was.
pub fn unpack(path: &Path, into: Option<&Path>) -> Result<PathBuf, String> {
    let Some((bank, Inside::Sound(n))) = inside(path) else {
        return Ok(path.to_path_buf());
    };
    let font = open(&bank)?;
    let sound = sound(&font, n).ok_or(format!("{}: it is not in the bank", called(path)))?;
    let mut files = unpack_all(&font, &[sound], into)?;
    files.pop().ok_or("there is nothing in it".into())
}

/// Recordings of a bank as files, in a folder in `into` that is called what the
/// bank is.
pub fn unpack_all(
    font: &SoundFont,
    sounds: &[Sound],
    into: Option<&Path>,
) -> Result<Vec<PathBuf>, String> {
    let into = into.ok_or("there is no folder to unpack it into")?;
    let name = font.path().file_stem().unwrap_or_default();
    let folder = into.join(safe(&name.to_string_lossy()));
    let wrong = |e: io::Error| format!("{}: {e}", folder.display());
    std::fs::create_dir_all(&folder).map_err(wrong)?;
    let one = |sound: &Sound| {
        let wav = font.wav(*sound)?;
        keep(&folder, &safe(&font.called(*sound)), &wav)
    };
    sounds.iter().map(|s| one(s).map_err(wrong)).collect()
}

/// Have `bytes` in a file called `name` in a folder, or in the next one that is
/// free where something else is called so. One that is there already is left.
fn keep(folder: &Path, name: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    /// More recordings of one name than a bank has samples.
    const MOST: usize = 70_000;
    for n in 1..MOST {
        let path = match n {
            1 => folder.join(format!("{name}.wav")),
            n => folder.join(format!("{name} {n}.wav")),
        };
        if !path.exists() {
            write(folder, &path, bytes)?;
            return Ok(path);
        }
        if holds(&path, bytes) {
            return Ok(path);
        }
    }
    Err(io::Error::other("too many files have its name"))
}

/// Whether what is in a file is this.
fn holds(path: &Path, bytes: &[u8]) -> bool {
    let long = std::fs::metadata(path).map(|m| m.len());
    long.is_ok_and(|l| l == bytes.len() as u64) && std::fs::read(path).is_ok_and(|b| b == bytes)
}

/// Write a file so that there is never half of one by its name.
fn write(folder: &Path, path: &Path, bytes: &[u8]) -> io::Result<()> {
    let half = folder.join(format!(".unpacking-{}", std::process::id()));
    let done = std::fs::write(&half, bytes).and_then(|()| std::fs::rename(&half, path));
    if done.is_err() {
        let _ = std::fs::remove_file(&half);
    }
    done
}

/// A name from a bank as a file can have it anywhere. A bank can say anything,
/// and a file must not end up in another folder for it.
fn safe(name: &str) -> String {
    let bad = |c: char| c.is_control() || r#"/\:*?"<>|"#.contains(c);
    let name: String = name.chars().map(|c| if bad(c) { '_' } else { c }).collect();
    let name: String = name.trim().chars().take(LONGEST_NAME).collect();
    let name = name.trim_end_matches(['.', ' ']);
    match name.strip_prefix('.') {
        // It would be hidden.
        Some(rest) => format!("_{rest}"),
        None if name.is_empty() => "_".into(),
        None => name.into(),
    }
}

/// Where this person's unpacked recordings go: in a folder of theirs, because
/// projects play them, and not where a cache is cleared.
pub fn folder() -> Option<PathBuf> {
    let set = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    let home = || std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share"));
    let data = set.filter(|p| p.is_absolute()).or_else(home)?;
    Some(data.join("applause").join("soundfonts"))
}
