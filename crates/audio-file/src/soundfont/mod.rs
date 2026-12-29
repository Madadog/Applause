//! **What is in a SoundFont** (`.sf2`, `.sf3`): its presets, how each plays the
//! samples, and the samples themselves, each of which can be had as a WAV.
//!
//! Opening one reads its lists, which are a few hundred kilobytes at the end of
//! the file, and none of its audio, which may be half a gigabyte. A sample is
//! read when it is asked for ([`SoundFont::wav`]).
//!
//! | file | |
//! |---|---|
//! | `chunks` | where the lists and the audio are |
//! | [`layers`] | a preset, as the samples it plays and all that is said of each |
//! | [`sounds`] | the samples as recordings, two that are one in stereo together |
//! | `packed` | the samples of an `.sf3`, which are Ogg Vorbis |
//!
//! Banks come from anywhere, so nothing in one is believed: a number that names
//! what is not there names nothing, and how much is looked at is bounded by what
//! the format can say, whatever the file claims.

mod chunks;
pub mod layers;
mod packed;
pub mod sounds;
#[doc(hidden)]
pub mod testing;
#[cfg(test)]
mod tests;

use std::fs::File;
use std::io::{self, BufReader, Read, Seek};
use std::path::{Path, PathBuf};

use chunks::{chunks, Chunk};
use layers::{Budget, Mod};
pub use sounds::Sound;

/// What the names of banks end in.
pub const ENDINGS: [&str; 2] = ["sf2", "sf3"];

/// Whether a file is a bank by its name.
pub fn is_named(path: &Path) -> bool {
    let end = path.extension().and_then(|e| e.to_str());
    end.is_some_and(|end| ENDINGS.iter().any(|e| end.eq_ignore_ascii_case(e)))
}

/// No list in the format can be longer: its places are counted in 16 bits.
const MOST: u64 = 65_536;
/// The most settings that are read of one zone. There are sixty kinds of them.
const MOST_SETTINGS: usize = 128;

/// An open SoundFont.
#[derive(Debug)]
pub struct SoundFont {
    path: PathBuf,
    /// What it calls itself, or what the file is called.
    pub name: String,
    /// In order of their numbers, no two of one. None of them plays nothing.
    pub presets: Vec<Preset>,
    pub samples: Vec<Sample>,
    instruments: Vec<Named>,
    preset_zones: Zones,
    instrument_zones: Zones,
    sounds: Vec<Sound>,
    /// Where the audio is, and the lower eight bits of it if it has 24.
    audio: Chunk,
    low: Option<Chunk>,
}

/// One of its presets: what a program number plays.
#[derive(Clone, Debug, PartialEq)]
pub struct Preset {
    pub bank: u16,
    pub program: u8,
    pub name: String,
    zones: Run,
}

impl Preset {
    /// `bank × 128 + program`, which is what they are in order of.
    pub fn number(&self) -> u32 {
        u32::from(self.bank) * 128 + u32::from(self.program)
    }

    /// Whether it is a drum kit, as General MIDI numbers them.
    pub fn is_drums(&self) -> bool {
        self.bank == 128
    }
}

/// One of its samples.
#[derive(Clone, Debug, PartialEq)]
pub struct Sample {
    pub name: String,
    pub rate: u32,
    pub frames: u64,
    pub bits: u16,
    /// The key it sounds at as it is, and the cents that have to be added to
    /// play that key in tune: as the instruments that play it say, if they
    /// agree, and otherwise as is written beside it.
    pub root: u8,
    pub cents: f32,
    /// Where it goes round, for one that something plays going round: its first
    /// sample, and the first after it.
    pub looped: Option<(u64, u64)>,
    pub side: Option<Side>,
    /// The sample that is said to be its other side.
    other: usize,
    /// Where it is in the audio: its first sample, or byte if it is packed.
    at: u64,
    packed: Option<u64>,
    said: Said,
}

/// Which side of a stereo recording a sample is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

/// What is written beside a sample. Whoever plays it may say something else.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Said {
    root: u8,
    cents: i32,
    turn: (i64, i64),
}

/// An instrument, or a preset on its way in.
#[derive(Clone, Debug, PartialEq)]
struct Named {
    name: String,
    zones: Run,
}

/// Some of a list, from one place to another.
type Run = std::ops::Range<usize>;

/// The zones of all the presets, or of all the instruments: for each its
/// settings and what moves them.
#[derive(Debug, Default)]
struct Zones {
    runs: Vec<(Run, Run)>,
    settings: Vec<(u16, [u8; 2])>,
    mods: Vec<Mod>,
}

fn bad(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.to_string())
}

impl SoundFont {
    /// Read what is in the bank at `path`.
    pub fn open(path: &Path) -> io::Result<Self> {
        let mut src = BufReader::new(File::open(path)?);
        let end = src.seek(io::SeekFrom::End(0))?;
        src.rewind()?;
        let mut head = [0; 12];
        let whole = src.read_exact(&mut head).is_ok();
        if !whole || &head[..4] != b"RIFF" || &head[8..] != b"sfbk" {
            return Err(bad("not a SoundFont"));
        }
        let mut lists = Lists::default();
        for list in chunks(&mut src, 12, end)? {
            if &list.id == b"LIST" && list.size >= 4 {
                lists
                    .found
                    .extend(chunks(&mut src, list.at + 4, list.end())?);
            }
        }
        Self::from_lists(path, &mut src, &lists)
    }

    fn from_lists(path: &Path, src: &mut (impl Read + Seek), lists: &Lists) -> io::Result<Self> {
        let audio = lists.of(b"smpl").ok_or(bad("there are no samples in it"))?;
        let headers = lists.rows::<38>(src, b"phdr")?;
        let instruments = lists.rows::<22>(src, b"inst")?;
        // Kept only where there is as much of it as there should be.
        let low = lists.of(b"sm24").filter(|c| c.size >= audio.size / 2);
        let mut font = Self {
            path: path.to_path_buf(),
            name: lists.name(src)?.unwrap_or_else(|| stem(path)),
            presets: Vec::new(),
            samples: Vec::new(),
            instruments: runs(&instruments, |row| u16_at(row, 20)),
            preset_zones: Zones::read(src, lists, [b"pbag", b"pgen", b"pmod"])?,
            instrument_zones: Zones::read(src, lists, [b"ibag", b"igen", b"imod"])?,
            sounds: Vec::new(),
            audio,
            low,
        };
        let samples = lists.rows::<46>(src, b"shdr")?;
        // The last row says that there are no more.
        let samples = samples.iter().take(samples.len() - 1);
        font.samples = samples
            .map(|row| sounds::sample(&font.audio, font.low.is_some(), row))
            .collect();
        packed::measure(src, &font.audio, &mut font.samples)?;
        let named = runs(&headers, |row| u16_at(row, 24));
        let mut presets: Vec<Preset> = named
            .into_iter()
            .zip(&headers)
            .map(|(named, row)| Preset {
                bank: u16_at(row, 22),
                program: u16_at(row, 20).min(127) as u8,
                name: named.name,
                zones: named.zones,
            })
            .collect();
        let mut budget = Budget::default();
        presets.retain(|p| font.plays(p, &mut budget));
        presets.sort_by_key(Preset::number);
        // Of two that claim one number the first has it, as in every player.
        presets.dedup_by_key(|p| p.number());
        font.presets = presets;
        font.settle();
        if font.presets.is_empty() && font.sounds.is_empty() {
            return Err(bad("there is nothing in it to play"));
        }
        Ok(font)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The preset of this number, by where it is in the list.
    pub fn numbered(&self, number: u32) -> Option<usize> {
        self.presets
            .binary_search_by_key(&number, Preset::number)
            .ok()
    }
}

/// Every chunk of every list in the file.
#[derive(Default)]
struct Lists {
    found: Vec<Chunk>,
}

impl Lists {
    fn of(&self, id: &[u8; 4]) -> Option<Chunk> {
        self.found.iter().find(|c| &c.id == id).copied()
    }

    /// A list of rows of `N` bytes: at least one, or it is no list.
    fn rows<const N: usize>(
        &self,
        src: &mut (impl Read + Seek),
        id: &[u8; 4],
    ) -> io::Result<Vec<[u8; N]>> {
        let chunk = self.of(id).ok_or(bad("it is cut short, or damaged"))?;
        let bytes = chunk.read(src, MOST * N as u64)?;
        let (rows, _) = bytes.as_chunks::<N>();
        match rows.is_empty() {
            true => Err(bad("it is damaged: one of its lists is empty")),
            false => Ok(rows.to_vec()),
        }
    }

    fn name(&self, src: &mut (impl Read + Seek)) -> io::Result<Option<String>> {
        let Some(chunk) = self.of(b"INAM") else {
            return Ok(None);
        };
        Ok(Some(text(&chunk.read(src, 256)?)).filter(|n| !n.is_empty()))
    }
}

impl Zones {
    fn read(
        src: &mut (impl Read + Seek),
        lists: &Lists,
        [bags, settings, mods]: [&[u8; 4]; 3],
    ) -> io::Result<Self> {
        let bags = lists.rows::<4>(src, bags)?;
        let settings = lists.rows::<4>(src, settings)?;
        // Few have any that do anything, and some leave the list out.
        let mods = lists.rows::<10>(src, mods).unwrap_or_default();
        let runs = bags
            .windows(2)
            .map(|two| {
                let run = |at: usize, len: usize| {
                    let (from, to) = (u16_at(&two[0], at), u16_at(&two[1], at));
                    let to = usize::from(to).min(len);
                    let from = usize::from(from).min(to);
                    from..to.min(from + MOST_SETTINGS)
                };
                (run(0, settings.len()), run(2, mods.len()))
            })
            .collect();
        Ok(Self {
            runs,
            settings: settings
                .iter()
                .map(|row| (u16_at(row, 0), [row[2], row[3]]))
                .collect(),
            mods: mods.iter().map(Mod::read).collect(),
        })
    }
}

/// Rows that each say where their zones begin, and end where the next one's do.
/// The last is only there to say that.
fn runs<const N: usize>(rows: &[[u8; N]], first: impl Fn(&[u8]) -> u16) -> Vec<Named> {
    let one = |two: &[[u8; N]]| {
        let to = usize::from(first(&two[1]));
        Named {
            name: text(&two[0][..20]),
            zones: usize::from(first(&two[0])).min(to)..to,
        }
    };
    rows.windows(2).map(one).collect()
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// A name, up to the first nought. Some are from before everybody wrote UTF-8.
fn text(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    let bytes = &bytes[..end];
    let all: String = match std::str::from_utf8(bytes) {
        Ok(text) => text.into(),
        Err(_) => bytes.iter().map(|b| char::from(*b)).collect(),
    };
    let shown: String = all.chars().filter(|c| !c.is_control()).collect();
    shown.trim().to_string()
}

fn stem(path: &Path) -> String {
    path.file_stem()
        .map_or_else(String::new, |s| s.to_string_lossy().into_owned())
}
