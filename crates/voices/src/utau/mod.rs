//! **UTAU voice banks**: a folder of recordings of somebody singing syllables,
//! and an `oto.ini` in it that says where each one is. There are thousands,
//! mostly Japanese, made by their own singers since 2008, and several ways of
//! recording one; what is in the folder says which it is.
//!
//! | | recorded | asked for as |
//! |---|---|---|
//! | CV | one syllable at a time | か |
//! | VCV | strings of syllables, so each is had after each vowel | a か |
//! | CVVC | syllables, and each vowel going into each consonant | か, a k |
//! | Arpasing | English, two sounds at a time | hh ah |
//!
//! Opening one only reads the lists. The recordings are read and their pitch is
//! found on a thread of the bank's own, what is going to be sung first, and kept
//! while there is room.

pub(crate) mod mora;
pub(crate) mod oto;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use applause_audio_file::WavReader;
use applause_speech::{phoneme, voice::OWN, Bank, Body, Coming, Phone, Phoneme, Speaks};

use crate::join::{Chooses, Joiner, Pick, Unit};
use crate::shelf::Shelf;
use crate::sound::Sound;
use crate::text::decode;
use crate::work::{Wanted, Worker};
use mora::{BEFORE, BEFORE_NAMES, ROMAN_TOO, ROWS, SILENCE, VOWELS};

/// The most of any bank that is kept in memory. Four singers' worth of single
/// syllables, or the greater part of one recorded in strings at three pitches.
const MOST_BYTES: usize = 384 << 20;
/// Nothing anybody made is larger than these.
const MOST_ENTRIES: usize = 200_000;
const MOST_FOLDERS: usize = 300;
const LONGEST: u64 = 48_000 * 120;

/// No unit.
const NO: u32 = u32::MAX;

pub(crate) struct Utau {
    name: String,
    singer: Arc<Singer>,
    worker: Worker<(u64, bool)>,
}

/// What its voices share.
struct Singer {
    rate: f32,
    units: Vec<Unit>,
    files: Vec<PathBuf>,
    recordings: Arc<Shelf<Sound>>,
    registers: Vec<Register>,
    /// Which of them for each key of the piano.
    by_key: [u8; 128],
}

/// Where everything is for singing about this high.
struct Register {
    /// By what is before, row and vowel.
    syllables: Vec<u32>,
    lone_n: [u32; BEFORE],
    /// A vowel (or n) going into a row, and into silence.
    into: Vec<u32>,
    into_silence: [u32; BEFORE],
    /// English, sound to sound, if it is that kind of bank.
    pairs: Option<Box<[u32]>>,
}

const PAIRS: usize = phoneme::COUNT;

pub(crate) fn is_one(folder: &Path) -> bool {
    ["oto.ini", "character.txt", "character.yaml"]
        .iter()
        .any(|f| folder.join(f).is_file())
        || subfolders(folder, 2)
            .iter()
            .any(|f| f.join("oto.ini").is_file())
}

/// A folder and those in it, not looking further than `deep`.
fn subfolders(folder: &Path, deep: usize) -> Vec<PathBuf> {
    let mut out = vec![folder.to_path_buf()];
    let mut from = 0;
    for _ in 0..deep {
        let to = out.len();
        for i in from..to {
            let Ok(all) = std::fs::read_dir(&out[i]) else {
                continue;
            };
            // Sorted, so that a bank is the same on every machine.
            let mut inside: Vec<PathBuf> = all
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect();
            inside.sort();
            out.extend(inside);
            if out.len() > MOST_FOLDERS {
                out.truncate(MOST_FOLDERS);
                return out;
            }
        }
        from = to;
    }
    out
}

/// A text file of it, if it is there and of a sensible size.
fn text(path: &Path) -> Option<String> {
    let size = std::fs::metadata(path).ok()?.len();
    (size < 64 << 20).then_some(())?;
    Some(decode(&std::fs::read(path).ok()?))
}

/// The files in a folder by their names in small letters, however those are
/// written: an archive from Japan may have been unpacked without anybody
/// saying that its names were in Shift-JIS.
fn files_in(folder: &Path) -> HashMap<String, PathBuf> {
    let mut out = HashMap::new();
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = entry.file_name();
        out.insert(decode(name.as_encoded_bytes()).to_lowercase(), entry.path());
    }
    out
}

pub(crate) fn open(folder: &Path) -> Result<Arc<dyn Bank>, String> {
    let mut files: Vec<PathBuf> = Vec::new();
    let mut units: Vec<Unit> = Vec::new();
    let mut names: HashMap<String, u32> = HashMap::new();
    let mut missing = 0;
    for sub in subfolders(folder, 3) {
        let Some(list) = text(&sub.join("oto.ini")) else {
            continue;
        };
        let here = files_in(&sub);
        let mut numbers: HashMap<String, Option<u64>> = HashMap::new();
        for e in oto::read(&list) {
            if units.len() >= MOST_ENTRIES {
                break;
            }
            let number = *numbers
                .entry(e.file.to_lowercase())
                .or_insert_with_key(|name| {
                    let path = here.get(name)?;
                    files.push(path.clone());
                    Some(files.len() as u64)
                });
            let Some(sound) = number else {
                missing += 1;
                continue;
            };
            // The first of a name counts, as in UTAU.
            names.entry(e.name).or_insert(units.len() as u32);
            units.push(Unit {
                sound,
                from: e.from,
                meet: e.meet.max(e.from),
                fixed: e.fixed.max(e.meet),
                to: e.to,
                overlap: e.overlap,
            });
        }
    }
    if units.is_empty() {
        return Err(match missing {
            0 => "this folder has no UTAU voice in it: there is no oto.ini that lists any sounds"
                .into(),
            n => format!("the UTAU voice lists {n} sounds, but none of their recordings is there"),
        });
    }
    let first = files.iter().find_map(|f| WavReader::open(f).ok());
    let Some(first) = first else {
        return Err("none of the recordings of this UTAU voice can be read".into());
    };
    let rate = (first.info().sample_rate as f32).clamp(8000.0, crate::grains::FASTEST);

    let map = text(&folder.join("prefix.map")).map(|t| oto::registers(&t));
    let (affixes, by_key) = registers(map.unwrap_or_default());
    let registers: Vec<Register> = affixes.iter().map(|a| Register::new(&names, a)).collect();
    if registers.iter().all(Register::is_empty) {
        return Err(
            "the names in this UTAU voice are of a kind not known here: it can sing Japanese banks \
             (single syllables, VCV and CVVC, in kana or Roman letters) and Arpasing English ones"
                .into(),
        );
    }
    let recordings = Shelf::new(files.len().min(16_384), MOST_BYTES);
    let name = singers_name(folder);
    let singer = Arc::new(Singer {
        rate,
        units,
        files,
        recordings,
        registers,
        by_key,
    });
    let reads = singer.clone();
    let worker = Worker::start("utau voice", move || {
        move |(number, wanted): (u64, bool), _: &Wanted<'_>| reads.read(number, wanted)
    })?;
    worker.replace(singer.everything());
    Ok(Arc::new(Utau {
        name,
        singer,
        worker,
    }))
}

fn singers_name(folder: &Path) -> String {
    let said = text(&folder.join("character.txt")).and_then(|t| {
        let name = t
            .lines()
            .find_map(|l| l.trim().strip_prefix("name="))?
            .trim()
            .to_string();
        (!name.is_empty()).then(|| name.chars().take(80).collect())
    });
    said.unwrap_or_else(|| crate::file_name(folder))
}

/// The different pairs of something before and something after a name, and
/// which of them each key is sung with.
fn registers(map: HashMap<u8, (String, String)>) -> (Vec<(String, String)>, [u8; 128]) {
    let mut kinds: Vec<(String, String)> = Vec::new();
    let mut by_key = [0u8; 128];
    let mut known: Vec<(u8, u8)> = Vec::new();
    let mut keys: Vec<_> = map.into_iter().collect();
    keys.sort();
    for (key, affix) in keys {
        let i = match kinds.iter().position(|k| *k == affix) {
            Some(i) => i,
            None if kinds.len() < 16 => {
                kinds.push(affix);
                kinds.len() - 1
            }
            None => continue,
        };
        known.push((key, i as u8));
    }
    for (key, to) in by_key.iter_mut().enumerate() {
        let near = known
            .iter()
            .min_by_key(|(k, _)| usize::from(*k).abs_diff(key));
        *to = near.map_or(0, |(_, i)| *i);
    }
    if kinds.is_empty() {
        kinds.push(Default::default());
    }
    (kinds, by_key)
}

impl Register {
    fn new(names: &HashMap<String, u32>, (before, after): &(String, String)) -> Self {
        let exactly = |name: &str| {
            let with = names.get(&format!("{before}{name}{after}"));
            with.or_else(|| names.get(name)).copied()
        };
        let mut syllables = vec![NO; BEFORE * ROWS.len() * VOWELS];
        let mut into = vec![NO; BEFORE * ROWS.len()];
        let mut lone_n = [NO; BEFORE];
        let mut into_silence = [NO; BEFORE];
        // A syllable after each ending: as it was recorded after that, or
        // after silence, or with nothing said about it.
        let find = |p: usize, name: &str| {
            exactly(&format!("{} {name}", BEFORE_NAMES[p]))
                .or_else(|| exactly(name))
                .or_else(|| exactly(&format!("- {name}")))
        };
        for p in 0..BEFORE {
            for (r, row) in ROWS.iter().enumerate() {
                for v in 0..VOWELS {
                    let roman = format!("{}{}", row.roman, BEFORE_NAMES[v]);
                    let too = ROMAN_TOO.iter().find(|(a, _)| *a == roman).map(|(_, b)| *b);
                    let found = find(p, row.kana[v])
                        .or_else(|| find(p, &hiragana_v(row.kana[v])))
                        .or_else(|| find(p, &roman))
                        .or_else(|| too.and_then(|t| find(p, t)));
                    syllables[(p * ROWS.len() + r) * VOWELS + v] = found.unwrap_or(NO);
                }
                if !row.roman.is_empty() && p != SILENCE {
                    let pair = exactly(&format!("{} {}", BEFORE_NAMES[p], row.roman));
                    into[p * ROWS.len() + r] = pair.unwrap_or(NO);
                }
            }
            lone_n[p] = find(p, "ん").or_else(|| find(p, "n")).unwrap_or(NO);
            into_silence[p] = ["-", "R", "・", "息"]
                .iter()
                .find_map(|s| exactly(&format!("{} {s}", BEFORE_NAMES[p])))
                .filter(|_| p != SILENCE)
                .unwrap_or(NO);
        }
        // What is not there is sung with the nearest there is.
        for p in 0..BEFORE {
            for v in 0..VOWELS {
                for r in 0..ROWS.len() {
                    let at = |r: usize| (p * ROWS.len() + r) * VOWELS + v;
                    let mut other = r;
                    for _ in 0..4 {
                        if syllables[at(other)] != NO {
                            break;
                        }
                        other = ROWS[other].instead;
                    }
                    syllables[at(r)] = syllables[at(other)];
                }
            }
        }
        Self {
            syllables,
            lone_n,
            into,
            into_silence,
            pairs: pairs(&exactly),
        }
    }

    fn is_empty(&self) -> bool {
        let units: std::collections::HashSet<_> =
            self.syllables.iter().filter(|&&u| u != NO).collect();
        self.pairs.is_none() && units.len() < VOWELS
    }
}

/// ヴ as some banks write it.
fn hiragana_v(kana: &str) -> String {
    kana.replace('ヴ', "ゔ")
}

/// The table of an Arpasing bank: from each sound to each.
fn pairs(exactly: &impl Fn(&str) -> Option<u32>) -> Option<Box<[u32]>> {
    let name = |p: Phoneme| match p.is_pause() {
        true => "-".to_string(),
        false => p.nearest().sound().arpa.to_lowercase(),
    };
    let names: Vec<String> = Phoneme::all().map(name).collect();
    let mut table = vec![NO; PAIRS * PAIRS];
    let mut found = 0;
    for (a, first) in names.iter().enumerate() {
        for (b, second) in names.iter().enumerate() {
            // Reduced vowels are spelled several ways.
            let other = |n: &str| {
                match n {
                    "ax" => "ah",
                    "axr" => "er",
                    "ix" => "ih",
                    "lx" => "l",
                    "ux" => "uw",
                    "wh" => "w",
                    _ => "",
                }
                .to_string()
            };
            let (a2, b2) = (other(first), other(second));
            let unit = exactly(&format!("{first} {second}"))
                .or_else(|| exactly(&format!("{a2} {second}")))
                .or_else(|| exactly(&format!("{first} {b2}")))
                .or_else(|| exactly(&format!("{a2} {b2}")));
            if let Some(unit) = unit {
                table[a * PAIRS + b] = unit;
                found += 1;
            }
        }
    }
    // "a k" and "n s" are in a Japanese bank too; "hh ae" is not.
    let english = ["hh ah", "hh iy", "k ae", "- ae", "s ih", "l iy"];
    let sure = english.iter().filter(|n| exactly(n).is_some()).count() >= 2;
    (found > 100 && sure).then(|| table.into_boxed_slice())
}

impl Singer {
    /// Every recording, the register in the middle of the voice first.
    fn everything(&self) -> Vec<(u64, bool)> {
        let mut first: Vec<u64> = Vec::new();
        let middle = usize::from(self.by_key[60]);
        let order =
            std::iter::once(middle).chain((0..self.registers.len()).filter(|r| *r != middle));
        for r in order {
            let r = &self.registers[r];
            let pairs = r.pairs.iter().flat_map(|p| p.iter());
            let all = r
                .syllables
                .iter()
                .chain(&r.lone_n)
                .chain(&r.into)
                .chain(pairs);
            first.extend(
                all.filter(|&&u| u != NO)
                    .map(|&u| self.units[u as usize].sound),
            );
        }
        let mut seen = vec![false; self.files.len() + 1];
        first.retain(|&s| !std::mem::replace(&mut seen[s as usize], true));
        first.into_iter().map(|s| (s, false)).collect()
    }

    fn read(&self, number: u64, wanted: bool) {
        if self.recordings.has(number) {
            return;
        }
        let Some(sound) = self.load(number) else {
            // Found out once that it is not to be had: silence in its place.
            self.recordings.put(number, Sound::default(), 1);
            return;
        };
        let bytes = sound.bytes();
        match wanted {
            true => self.recordings.put(number, sound, bytes),
            false => self.recordings.put_if_room(number, sound, bytes),
        };
    }

    fn load(&self, number: u64) -> Option<Sound> {
        let path = self
            .files
            .get(usize::try_from(number).ok()?.checked_sub(1)?)?;
        let mut wav = WavReader::open(path).ok()?;
        let info = wav.info();
        if info.frames > LONGEST || info.channels > 8 {
            return None;
        }
        let rate = info.sample_rate as f32;
        let channels = wav.read(0, info.frames as usize).ok()?;
        let mut samples = channels.into_iter().next()?;
        let stem = path.file_stem()?.to_owned();
        let mut frq = stem;
        frq.push("_wav.frq");
        let frq = std::fs::read(path.with_file_name(frq)).ok();
        let pitch = frq.and_then(|f| oto::pitch(&f, rate));
        if (rate - self.rate).abs() > 0.5 {
            samples = applause_audio_file::resample(&samples, info.sample_rate, self.rate as u32);
        }
        Some(Sound::new(&samples, self.rate, pitch))
    }

    /// The recordings a line will want.
    fn needed(&self, line: &Coming, before: Option<Phoneme>, to: &mut Vec<u64>) {
        let phones = &line.line.phones;
        let register = self.register(line.hz);
        for j in 0..=phones.len() {
            if let Some(pick) = self.pick(phones, j, before, register) {
                to.push(self.units[pick.unit as usize].sound);
            }
            let second = phones.get(j).and_then(|p| self.second(p.what, register));
            to.extend(second.map(|u| self.units[u as usize].sound));
        }
    }
}

impl Chooses for Singer {
    fn pick(
        &self,
        phones: &[Phone],
        j: usize,
        before: Option<Phoneme>,
        register: usize,
    ) -> Option<Pick> {
        let r = self.registers.get(register).or(self.registers.first())?;
        let next = phones.get(j).map(|p| p.what);
        let last = |at: usize| match at.checked_sub(1) {
            Some(i) => Some(phones[i].what),
            None => before,
        };
        let some = |unit: u32, whole, reaches| {
            (unit != NO).then_some(Pick {
                unit,
                whole,
                reaches,
            })
        };
        if let Some(pairs) = &r.pairs {
            let index = |p: Option<Phoneme>| p.unwrap_or(Phoneme::SIL).index();
            let (a, b) = (index(last(j)), index(next));
            return some(pairs[a * PAIRS + b], 0, true);
        }
        let syllable =
            |p: usize, row: usize, v: usize| r.syllables[(p * ROWS.len() + row) * VOWELS + v];
        match next {
            Some(p) if p.is_vowel() => {
                let (first, _) = mora::vowel(p)?;
                let (row, whole) = mora::into_vowel(phones, j);
                let p = mora::ending(last(j - whole));
                // Does it say so itself that it comes after a vowel?
                some(syllable(p, row, first), whole, p != SILENCE)
            }
            next => {
                // A consonant that no vowel follows is spoken for here, by the
                // beginning of a syllable that is never finished.
                let alone = j.checked_sub(1).and_then(|i| {
                    let p = phones[i].what;
                    match mora::onset(p, false)? {
                        mora::Onset::Row(row)
                            if next != Some(Phoneme::Y) && next != Some(Phoneme::W) =>
                        {
                            let p = mora::ending(last(i));
                            some(syllable(p, row, mora::lent(row)), 1, false)
                        }
                        _ => None,
                    }
                });
                if alone.is_some() {
                    return alone;
                }
                let p = mora::ending(last(j));
                let Some(next) = next.filter(|p| !p.is_pause()) else {
                    return some(r.into_silence[p], 0, true);
                };
                let vowel_next = phones.get(j + 1).is_some_and(|p| p.what.is_vowel());
                match mora::onset(next, vowel_next)? {
                    mora::Onset::N => some(r.lone_n[p], 0, true),
                    mora::Onset::Row(row) => some(r.into[p * ROWS.len() + row], 0, true),
                }
            }
        }
    }

    fn second(&self, p: Phoneme, register: usize) -> Option<u32> {
        let r = self.registers.get(register).or(self.registers.first())?;
        let (first, second) = mora::vowel(p).filter(|_| r.pairs.is_none())?;
        let unit = r.syllables[first * ROWS.len() * VOWELS + second?];
        (unit != NO).then_some(unit)
    }

    fn unit(&self, index: u32) -> &Unit {
        &self.units[index as usize]
    }

    fn register(&self, hz: f32) -> usize {
        let key = 69.0 + 12.0 * (hz.max(8.0) / 440.0).log2();
        usize::from(self.by_key[(key.round() as usize).min(127)])
    }

    fn rate(&self) -> f32 {
        self.rate
    }

    fn recordings(&self) -> &Arc<Shelf<Sound>> {
        &self.recordings
    }
}

impl Bank for Utau {
    fn name(&self) -> &str {
        &self.name
    }

    fn speaker(&self) -> Box<dyn Speaks> {
        Box::new(Joiner::new(self.singer.clone()))
    }

    fn expect(&self, lines: &[Coming], _: &Body, _: &[f32; OWN]) {
        let mut needed = Vec::new();
        let mut before = None;
        for line in lines {
            before = before.filter(|_| line.gap <= 0.0);
            self.singer.needed(line, before, &mut needed);
            before = line.line.phones.last().map(|p| p.what);
        }
        let mut seen = vec![false; self.singer.files.len() + 1];
        needed.retain(|&s| !std::mem::replace(&mut seen[s as usize], true));
        needed.retain(|&s| !self.singer.recordings.has(s));
        let rest = self
            .singer
            .everything()
            .into_iter()
            .filter(|(s, _)| !seen[*s as usize]);
        let wanted: Vec<_> = needed.into_iter().map(|s| (s, true)).chain(rest).collect();
        self.worker.replace(wanted);
    }

    fn waiting(&self) -> usize {
        self.worker.left_that(|(_, wanted)| *wanted)
    }
}

#[cfg(test)]
mod tests;
