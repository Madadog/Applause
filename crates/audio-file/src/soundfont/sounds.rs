//! **The samples of a bank as recordings**: what each is, which two are the
//! sides of one, and any of them as a WAV that says its note and its loop.

use std::fs::File;
use std::io;

use super::chunks::Chunk;
use super::layers::Round;
use super::{bad, packed, text, u16_at, u32_at, Said, Sample, Side, SoundFont};
use crate::exact::{self, Pcm};
use crate::{Loop, Marks};

/// What a sample's kind is made of: which side it is, and whether it is packed
/// or in a chip that is not in the file.
const RIGHT: u16 = 2;
const LEFT: u16 = 4;
const PACKED: u16 = 0x10;
const IN_A_CHIP: u16 = 0x8000;

/// How far from a sample its other side is looked for: they are written one
/// after the other, or nearly.
const NEAR: usize = 8;

/// A recording in a bank: a sample, or the left and the right of one in stereo.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Sound {
    One(usize),
    Pair(usize, usize),
}

impl Sound {
    /// The sample it is known by.
    pub fn first(&self) -> usize {
        match *self {
            Sound::One(n) | Sound::Pair(n, _) => n,
        }
    }

    pub fn channels(&self) -> u16 {
        match self {
            Sound::One(_) => 1,
            Sound::Pair(..) => 2,
        }
    }

    fn sides(&self) -> impl Iterator<Item = usize> {
        let (left, right) = match *self {
            Sound::One(n) => (n, None),
            Sound::Pair(left, right) => (left, Some(right)),
        };
        [Some(left), right].into_iter().flatten()
    }
}

/// A row of the list of samples.
pub(super) fn sample(audio: &Chunk, has_low: bool, row: &[u8; 46]) -> Sample {
    let place = |at: usize| u64::from(u32_at(row, at));
    let (from, to) = (place(20), place(24));
    let kind = u16_at(row, 44);
    let is_packed = kind & PACKED != 0;
    // Counted in bytes if it is packed.
    let there = if is_packed {
        audio.size
    } else {
        audio.size / 2
    };
    let to = if kind & IN_A_CHIP != 0 {
        from
    } else {
        to.clamp(from, there.max(from))
    };
    // Counted from the beginning of the sample, as they are already if it is
    // packed.
    let turn = [28, 32].map(|at| place(at) as i64 - if is_packed { 0 } else { from as i64 });
    let root = row[40];
    Sample {
        name: text(&row[..20]),
        // Some that were never filled in say nought.
        rate: match u32_at(row, 36) {
            rate @ 1..=1_000_000 => rate,
            _ => 44_100,
        },
        frames: to - from,
        bits: if has_low && !is_packed { 24 } else { 16 },
        root: 60,
        cents: 0.0,
        looped: None,
        side: match kind & 0xf {
            LEFT => Some(Side::Left),
            RIGHT => Some(Side::Right),
            _ => None,
        },
        other: usize::from(u16_at(row, 42)),
        at: from,
        packed: is_packed.then_some(to),
        said: Said {
            // One with no note of its own says so with a number over the last.
            root: if root < 128 { root } else { 60 },
            cents: i32::from(row[41] as i8),
            turn: (turn[0], turn[1]),
        },
    }
}

/// A key and the cents to be added to it, with no more of those than there are
/// to the next key.
pub fn nearest(root: u8, cents: f32) -> (u8, f32) {
    let key = (f32::from(root) - (cents / 100.0))
        .round()
        .clamp(0.0, 127.0);
    (key as u8, cents + 100.0 * (key - f32::from(root)))
}

/// What the zones that play one sample say of it: each note, and by how many.
#[derive(Default)]
struct Heard {
    roots: Vec<((u8, i32), usize)>,
    looped: Option<(u64, u64)>,
}

impl SoundFont {
    /// Work out what is to be said of each sample by itself, and which belong
    /// together.
    pub(super) fn settle(&mut self) {
        let mut heard: Vec<Heard> = Vec::new();
        heard.resize_with(self.samples.len(), Heard::default);
        self.each_zone(|layer| {
            let of = &mut heard[layer.sample];
            let root = (layer.root, layer.cents as i32);
            match of.roots.iter().position(|(r, _)| *r == root) {
                Some(n) => of.roots[n].1 += 1,
                None if of.roots.len() < 16 => of.roots.push((root, 1)),
                None => {}
            }
            if layer.round != Round::Never && of.looped.is_none() {
                of.looped = Some(layer.turn);
            }
        });
        for (sample, heard) in self.samples.iter_mut().zip(heard) {
            // Of as many, the first.
            let most = heard.roots.iter().rev().max_by_key(|(_, count)| *count);
            let said = (sample.said.root, sample.said.cents);
            let (root, cents) = most.map_or(said, |(root, _)| *root);
            (sample.root, sample.cents) = nearest(root, cents as f32);
            sample.looped = heard.looped;
        }
        self.sounds = self.pairs();
    }

    /// The recordings in it, in the order of its samples. Those with nothing in
    /// them are left out.
    pub fn sounds(&self) -> &[Sound] {
        &self.sounds
    }

    fn pairs(&self) -> Vec<Sound> {
        let mut taken = vec![false; self.samples.len()];
        let mut out = Vec::new();
        for (n, sample) in self.samples.iter().enumerate() {
            if taken[n] || sample.frames < 2 {
                continue;
            }
            let near = n + 1..(n + 1 + NEAR).min(self.samples.len());
            let linked = (sample.other > n && sample.other < self.samples.len())
                .then_some(sample.other)
                .filter(|other| self.samples[*other].other == n);
            let mut others = linked.into_iter().chain(near).filter(|m| !taken[*m]);
            let pair = others.find_map(|m| self.sides(n, m));
            out.push(match pair {
                Some((left, right)) => {
                    (taken[left], taken[right]) = (true, true);
                    Sound::Pair(left, right)
                }
                None => Sound::One(n),
            });
        }
        out
    }

    /// The two in order, if they are the sides of one recording: they say so, or
    /// are called the same but for that, and are as long and go round the same.
    fn sides(&self, a: usize, b: usize) -> Option<(usize, usize)> {
        let (one, two) = (&self.samples[a], &self.samples[b]);
        let ((name_a, side_a), (name_b, side_b)) = (one.sided(), two.sided());
        let linked = one.other == b && two.other == a;
        if !self.may_join(a, b) || !(linked || name_a == name_b) {
            return None;
        }
        match (side_a?, side_b?) {
            (Side::Left, Side::Right) => Some((a, b)),
            (Side::Right, Side::Left) => Some((b, a)),
            _ => None,
        }
    }

    /// Whether two samples can be the sides of one recording.
    fn may_join(&self, a: usize, b: usize) -> bool {
        let (Some(a), Some(b)) = (self.samples.get(a), self.samples.get(b)) else {
            return false;
        };
        let alike = |s: &Sample| (s.rate, s.frames, s.looped, s.root, s.packed.is_some());
        alike(a) == alike(b) && a.cents == b.cents && a.frames > 1
    }

    /// What to call a recording: of two sides, what is common to them.
    pub fn called(&self, sound: Sound) -> String {
        let sample = &self.samples[sound.first()];
        let name = match sound {
            Sound::One(_) => sample.name.clone(),
            Sound::Pair(..) => sample.sided().0.to_string(),
        };
        match name.is_empty() {
            true => format!("Sample {}", sound.first() + 1),
            false => name,
        }
    }

    /// The note and the loop a recording has, as a WAV says them.
    pub fn marks(&self, sound: Sound) -> Marks {
        let sample = &self.samples[sound.first()];
        let looped = sample.looped.map(|(from, to)| Loop {
            from,
            to,
            both: false,
        });
        Marks {
            root: Some((sample.root, sample.cents)),
            loops: looped.into_iter().collect(),
            cues: Vec::new(),
        }
    }

    /// A recording as a WAV file: the very samples that are in the bank, and in
    /// a `smpl` chunk the note and the loop.
    pub fn wav(&self, sound: Sound) -> io::Result<Vec<u8>> {
        let sides: Vec<Vec<u8>> = sound
            .sides()
            .map(|n| self.pcm(n))
            .collect::<Result<_, _>>()?;
        let sample = &self.samples[sound.first()];
        let format = Pcm {
            channels: sound.channels(),
            rate: sample.rate,
            bits: sample.bits,
        };
        exact::wav(&format, &sides, &self.marks(sound))
    }

    /// The samples of one, as a WAV keeps them.
    fn pcm(&self, n: usize) -> io::Result<Vec<u8>> {
        let sample = self.samples.get(n).ok_or(bad("there is no such sample"))?;
        if sample.frames < 2 {
            return Err(bad("there is nothing in it"));
        }
        let high = self.high(n)?;
        let Some(low) = self.low.filter(|_| !sample.is_packed()) else {
            return Ok(high);
        };
        let low = self.stretch(&low, sample.at, sample.frames)?;
        let all = high.chunks_exact(2).zip(low);
        Ok(all
            .flat_map(|(high, low)| [low, high[0], high[1]])
            .collect())
    }

    /// The upper sixteen bits of a sample, which are all there are of most.
    pub(super) fn high(&self, n: usize) -> io::Result<Vec<u8>> {
        let sample = &self.samples[n];
        match sample.packed {
            Some(to) => {
                let bytes = self.stretch(&self.audio, sample.at, to - sample.at)?;
                packed::unpack(bytes, sample.frames)
            }
            None => self.stretch(&self.audio, 2 * sample.at, 2 * sample.frames),
        }
    }

    /// Some bytes of the audio.
    fn stretch(&self, of: &Chunk, from: u64, size: u64) -> io::Result<Vec<u8>> {
        let at = of.at + from;
        let some = Chunk { at, size, ..*of };
        some.read(&mut File::open(&self.path)?, size)
    }
}

impl Sample {
    /// How long it is, in seconds.
    pub fn seconds(&self) -> f64 {
        self.frames as f64 / f64::from(self.rate)
    }

    /// Whether it is packed in the file, and has to be unpacked to be played.
    pub fn is_packed(&self) -> bool {
        self.packed.is_some()
    }

    /// Its name without the letter for its side, and which that is.
    fn sided(&self) -> (&str, Option<Side>) {
        let (name, side) = split(&self.name);
        (name, self.side.or(side))
    }
}

/// `Piano C4 L`, `Piano C4(R)` or `Piano C4_left`, in two. An `l` that is only
/// the last letter of a word is no side.
pub(super) fn split(name: &str) -> (&str, Option<Side>) {
    let bare = name.trim_end_matches([')', ']', ' ']);
    let ends = [
        ("left", Side::Left),
        ("right", Side::Right),
        ("l", Side::Left),
        ("r", Side::Right),
    ];
    for (end, side) in ends {
        let Some(at) = bare.len().checked_sub(end.len()) else {
            continue;
        };
        let Some((rest, last)) = bare.split_at_checked(at) else {
            continue;
        };
        let apart = rest.ends_with([' ', '-', '_', '.', '(', '[']);
        // `C4L` too, but not `BELL`.
        let after_number = rest.ends_with(|c: char| c.is_ascii_digit());
        if last.eq_ignore_ascii_case(end) && (apart || after_number) {
            let rest = rest.trim_end_matches([' ', '-', '_', '.', '(', '[']);
            return (rest, Some(side));
        }
    }
    (name, None)
}
