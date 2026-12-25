//! **Voices that work a whole phrase out before it is needed**, on a thread of
//! the bank's own: neural networks, and the statistical voices before them.
//!
//! The lines that are expected are put together into phrases, because a sung
//! syllable said on its own sounds like a word on its own: what is sung without
//! a breath is worked out as one, and cut up again into a [`Take`] for each
//! line. Those wait on a [`Shelf`] for the audio thread, which finds them by
//! [what is said](applause_speech::Line::key) and plays them back with
//! [`player`], following the note.
//!
//! What has been worked out is kept while there is room, so moving a note only
//! costs its own phrase, and playing the song again nothing.
//!
//! A take is found by its own line and the one before it, for that is all the
//! audio thread knows when it begins. So the same syllable after the same
//! syllable is the same take, whatever comes after.

pub(crate) mod flite;
pub(crate) mod hts;
pub(crate) mod kokoro;
mod letters;
mod mlsa;
pub(crate) mod net;
pub(crate) mod piper;
mod player;
mod prose;
mod smooth;

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::Path;
use std::sync::{Arc, Mutex};

use applause_speech::{voice::OWN, Bank, Body, Coming, Phone, Phoneme, Setting, Speaks};

use crate::shelf::Shelf;
use crate::sound::Sound;
use crate::work::{Wanted, Worker};

/// What is kept of what was worked out: an hour and a half of it.
const MOST_BYTES: usize = 256 << 20;
const MOST_TAKES: usize = 8192;
/// Breaths shorter than this are part of the phrase.
const BREATH: f32 = 0.35;
/// A pause that long is the end of a sentence.
const SENTENCE: f32 = 0.3;
/// The longest that is worked out in one go, in seconds and in sounds.
const LONGEST: f32 = 14.0;
const MOST_SOUNDS: usize = 160;

/// A voice that can say a phrase.
pub(crate) trait Says: Send {
    /// Every sound as long as the phrase has it, or if it is
    /// [free](Phrase::free), all of them together. Nothing if it was no longer
    /// `wanted` half way through.
    fn say(&mut self, phrase: &Phrase, wanted: &Wanted<'_>) -> Result<Option<Said>, String>;
}

/// What came of it.
pub(crate) struct Said {
    pub samples: Vec<f32>,
    /// Where each sound begins, and the last ends.
    pub starts: Vec<usize>,
    /// The pitch every [`HOP`](crate::sound::HOP), from a network that knows.
    pub pitch: Option<Vec<f32>>,
}

/// Lines that are worked out together.
#[derive(Clone)]
pub(crate) struct Phrase {
    pub phones: Vec<Phone>,
    /// The pitch each sound begins and ends at, for a network that can be told.
    pub hz: Vec<[f32; 2]>,
    pub free: bool,
    pub own: [f32; OWN],
    /// Each line's own.
    parts: Vec<Part>,
}

/// One line of a [`Phrase`].
#[derive(Clone)]
struct Part {
    key: u64,
    /// The same line on its own.
    alone: u64,
    /// Which of the sounds are its.
    sounds: Range<usize>,
}

impl Phrase {
    /// Whether the tune goes up at the end of free speech.
    pub fn asks(&self) -> bool {
        let n = self.hz.len();
        self.free && n > 3 && self.hz[n - 1][1] > 1.1 * self.hz[n - 4][0]
    }

    /// Something to say that is nobody's line.
    pub fn of(phones: Vec<Phone>, own: [f32; OWN]) -> Self {
        Self {
            hz: vec![[150.0; 2]; phones.len()],
            phones,
            free: true,
            own,
            parts: Vec::new(),
        }
    }
}

/// One line of a phrase that was worked out.
pub(crate) struct Take {
    pub sound: Arc<Sound>,
    /// From where to where each of its sounds is. Mostly one ends where the next
    /// begins, but not where the voice gave out before its time.
    pub sounds: Vec<[f32; 2]>,
    /// The pitch in the middle of the phrase.
    pub hz: f32,
}

/// What is known of a voice apart from its network.
#[derive(Default)]
pub(crate) struct About {
    pub name: String,
    pub rate: f32,
    pub settings: &'static [Setting],
    pub speakers: Vec<String>,
    /// The setting that says how much of its own melody it keeps in free
    /// speech.
    pub own_melody: usize,
    /// The pitch it speaks at.
    pub pitch: Option<f32>,
}

pub(crate) struct Ahead {
    about: Arc<About>,
    takes: Arc<Shelf<Take>>,
    /// With which settings each take was made.
    made: Arc<Mutex<HashMap<u64, u64>>>,
    worker: Worker<Arc<Phrase>>,
}

/// A line's take: what is said, and after what if it is sung on from that.
pub(crate) fn key(line: u64, before: Option<u64>) -> u64 {
    let before = before.map_or(0, |b| {
        b.rotate_left(23).wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1
    });
    // The highest bit is the shelf's.
    ((line ^ before) & !(1 << 63)).max(1)
}

/// Settings to be changed without working anything out again have no part in
/// this.
fn settings_key(about: &About, own: &[f32; OWN]) -> u64 {
    let n = about.settings.len();
    let counts = own[..n]
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != about.own_melody);
    counts.fold(7, |h, (_, v)| {
        (h ^ u64::from(v.to_bits())).wrapping_mul(0x0100_0000_01b3)
    })
}

impl Ahead {
    pub fn open<S: Says + 'static>(about: About, mut says: S) -> Result<Arc<dyn Bank>, String> {
        let about = Arc::new(about);
        let takes: Arc<Shelf<Take>> = Shelf::new(MOST_TAKES, MOST_BYTES);
        let made = Arc::new(Mutex::new(HashMap::new()));
        let (a, t, m) = (about.clone(), takes.clone(), made.clone());
        let worker = Worker::start("voice, ahead", move || {
            let mut bias = Bias::default();
            move |phrase: Arc<Phrase>, wanted: &Wanted<'_>| {
                let said = match sentences(&mut says, &phrase, a.rate, wanted) {
                    Ok(Some(said)) => said,
                    Ok(None) => return,
                    // Silence in its place, or it would be tried for ever.
                    Err(_) => Said {
                        samples: vec![0.0; 16],
                        starts: vec![0; phrase.phones.len() + 1],
                        pitch: None,
                    },
                };
                put_away(&phrase, said, &mut bias, &a, &t, &m);
            }
        })?;
        Ok(Arc::new(Self {
            about,
            takes,
            made,
            worker,
        }))
    }
}

/// Say a phrase, a sentence of it at a time: that is what these networks were
/// taught with, and a page at once would take all of it to make a start.
fn sentences(
    says: &mut impl Says,
    phrase: &Phrase,
    rate: f32,
    wanted: &Wanted<'_>,
) -> Result<Option<Said>, String> {
    let phones = &phrase.phones;
    let mut out = Said {
        samples: Vec::new(),
        starts: Vec::with_capacity(phones.len() + 1),
        pitch: Some(Vec::new()),
    };
    let mut from = 0;
    while from < phones.len() {
        if phones[from].what.is_pause() {
            out.starts.push(out.samples.len());
            let rest = (phones[from].long.clamp(0.0, 10.0) * rate) as usize;
            out.samples.resize(out.samples.len() + rest, 0.0);
            from += 1;
            continue;
        }
        let mut seconds = 0.0;
        let mut to = from;
        while let Some(p) = phones.get(to) {
            let over = match p.what.is_pause() {
                true => phrase.free && p.long >= SENTENCE || seconds > LONGEST * 0.6,
                false => to - from >= 2 * MOST_SOUNDS,
            };
            if over {
                break;
            }
            seconds += p.long;
            to += 1;
        }
        let part = Phrase {
            phones: phones[from..to].to_vec(),
            hz: phrase.hz[from..to].to_vec(),
            parts: Vec::new(),
            ..*phrase
        };
        let Some(mut said) = says.say(&part, wanted)? else {
            return Ok(None);
        };
        for s in said.samples.iter_mut() {
            *s = if s.abs() <= 16.0 { *s } else { 0.0 };
        }
        if said.starts.len() != to - from + 1 {
            return Err("the voice lost count of the sounds".into());
        }
        // Only what is its own: not the silence before it and after it.
        let [first, last] = ends(&said, &part.phones, rate);
        let here = out.samples.len();
        out.starts.extend(
            said.starts[..to - from]
                .iter()
                .enumerate()
                // The first begins where the sound does.
                .map(|(i, s)| if i == 0 { &first } else { s })
                .map(|s| here + s.clamp(&first, &last) - first),
        );
        out.samples.extend(&said.samples[first..last]);
        match (&mut out.pitch, said.pitch) {
            (Some(all), Some(one)) if here == 0 => {
                let skip = (first as f32 / rate / crate::sound::HOP) as usize;
                all.extend(one.into_iter().skip(skip));
            }
            // Pieces of it would have to be fitted together: it is found again
            // just as well.
            (pitch, _) => *pitch = None,
        }
        from = to;
    }
    out.starts.push(out.samples.len());
    out.pitch = out.pitch.filter(|p| !p.is_empty());
    Ok(Some(out))
}

/// The first and the last sample of what was said. A network is vague about
/// where that is: a sound may be heard before its first frame and after its
/// last, and an `h` that is cut off is missed.
fn ends(said: &Said, phones: &[Phone], rate: f32) -> [usize; 2] {
    let hop = (crate::sound::HOP * rate) as usize;
    let level = |from: usize| {
        let piece = said.samples.get(from..from + hop).unwrap_or(&[]);
        piece.iter().map(|s| s * s).sum::<f32>()
    };
    let loudest = (0..said.samples.len() / hop.max(1)).map(|i| level(i * hop));
    let quiet = 1e-4 * loudest.fold(0.0, f32::max);
    let heard = |p: Option<&Phone>| p.is_some_and(|p| !p.what.is_pause());
    let last = said.starts.last().map_or(0, |&l| l.min(said.samples.len()));
    let mut out = [said.starts[0].min(last), last];
    for _ in 0..(VAGUE / crate::sound::HOP) as usize {
        if heard(phones.first()) && out[0] >= hop && level(out[0] - hop) > quiet {
            out[0] -= hop;
        }
        if heard(phones.last()) && level(out[1]) > quiet {
            out[1] += hop;
        }
    }
    out
}

/// The most it is off by, in seconds.
const VAGUE: f32 = 0.08;

/// How far a voice is off when it says where its vowels begin, as found lately.
///
/// A network gives each letter some frames, and where the sound of one letter
/// goes over into the next is its own business: one is fifty milliseconds early
/// throughout, another is not. Sung, that is heard. Where a vowel comes after
/// a consonant without voice its beginning can be seen, and what is seen there
/// is taken to hold for the others.
#[derive(Default)]
struct Bias(std::collections::VecDeque<f32>);

impl Bias {
    /// Move the beginnings of the vowels to where they are. All in samples.
    fn right(&mut self, phrase: &Phrase, said: &mut Said, pitch: &[f32], rate: f32) {
        let hop = crate::sound::HOP * rate;
        let power = |f: usize| {
            let from = ((f as f32 - 0.5).max(0.0) * hop) as usize;
            let piece = said.samples.get(from..from + hop as usize).unwrap_or(&[]);
            piece.iter().map(|s| s * s).sum::<f32>()
        };
        let consonant = |p: &Phone| !p.what.is_vowel() && !p.what.is_pause();
        let meets: Vec<usize> = (1..phrase.phones.len())
            .filter(|&k| phrase.phones[k].what.is_vowel() && consonant(&phrase.phones[k - 1]))
            .collect();
        let mut seen: Vec<(usize, f32)> = Vec::new();
        for &k in meets
            .iter()
            .filter(|&&k| !phrase.phones[k - 1].what.is_voiced())
        {
            let [from, at, to] = [k - 1, k, k + 1].map(|k| said.starts[k] as f32 / hop);
            let last = (to - 4.0).min(at + 0.15 / crate::sound::HOP) as usize;
            let loudest = (at as usize..to as usize + 1)
                .map(power)
                .fold(0.0, f32::max);
            let sounds =
                |f: usize| pitch.get(f).is_some_and(|&hz| hz > 0.0) && power(f) > 0.08 * loudest;
            let first = (from as usize + 2..=last).find(|&f| (f..f + 4).all(sounds));
            if let Some(f) = first {
                let off = f as f32 * hop - said.starts[k] as f32;
                seen.push((k, off));
                self.0.push_back(off);
            }
        }
        while self.0.len() > 40 {
            self.0.pop_front();
        }
        let mut lately: Vec<f32> = self.0.iter().copied().collect();
        lately.sort_unstable_by(f32::total_cmp);
        let usual = lately.get(lately.len() / 2).copied().unwrap_or(0.0);
        for k in meets {
            let off = seen
                .iter()
                .find(|(s, _)| *s == k)
                .map_or(usual, |(_, off)| *off);
            // Both sounds keep something of what they had.
            let [from, at, to] = [k - 1, k, k + 1].map(|k| said.starts[k] as f32);
            let place = (at + off).clamp(from + 0.2 * (at - from), at + 0.6 * (to - at).max(0.0));
            said.starts[k] = place as usize;
        }
    }
}

/// From where to where each sound can be heard. A network that was given too
/// many frames for a vowel may say it and then nothing, and nothing cannot be
/// drawn out.
fn sounding(phrase: &Phrase, said: &Said, pitch: &[f32], rate: f32) -> Vec<[f32; 2]> {
    let hop = crate::sound::HOP * rate;
    let level = |f: usize| {
        let from = (f as f32 * hop) as usize;
        let piece = said.samples.get(from..from + hop as usize).unwrap_or(&[]);
        piece.iter().map(|s| s * s).sum::<f32>().sqrt()
    };
    let edges = said.starts.windows(2).zip(&phrase.phones);
    edges
        .map(|(w, p)| {
            let whole = [w[0] as f32, w[1] as f32];
            let (from, to) = ((whole[0] / hop) as usize, (whole[1] / hop) as usize);
            if !p.what.is_vowel() || to < from + 12 {
                return whole;
            }
            let top = (from..to).map(level).fold(0.0, f32::max);
            let sounds =
                |&f: &usize| pitch.get(f).is_some_and(|&hz| hz > 0.0) && level(f) > 0.2 * top;
            match (from..to).rev().find(sounds) {
                Some(last) if last + 6 < to && last > from + 8 => [whole[0], last as f32 * hop],
                _ => whole,
            }
        })
        .collect()
}

/// Keep the vowels up. Somebody who talks lets each one die away, and somebody
/// who sings does not: what is lost between the beginning of one and its end is
/// given back, and a vowel that was only muttered is brought nearer to the
/// others.
fn sustain(phrase: &Phrase, said: &mut Said, rate: f32) {
    let hop = (rate * 0.01) as usize;
    let n = said.samples.len() / hop;
    let level: Vec<f32> = (0..n)
        .map(|f| {
            let from = (f * hop).saturating_sub(hop / 2);
            let piece = &said.samples[from..(from + 2 * hop).min(said.samples.len())];
            (piece.iter().map(|s| s * s).sum::<f32>() / piece.len().max(1) as f32).sqrt()
        })
        .collect();
    let vowels = said
        .starts
        .windows(2)
        .zip(&phrase.phones)
        .filter(|(_, p)| p.what.is_vowel());
    let vowels: Vec<Range<usize>> = vowels
        .map(|(w, _)| w[0] / hop..(w[1] / hop).min(n))
        .collect();
    let mut all: Vec<f32> = vowels
        .iter()
        .flat_map(|v| level[v.start.min(v.end)..v.end].iter().copied())
        .collect();
    if all.len() < 4 {
        return;
    }
    all.sort_unstable_by(f32::total_cmp);
    let usual = all[all.len() * 7 / 10].max(1e-5);
    let mut gain = vec![1.0f32; n + 1];
    for v in vowels.into_iter().filter(|v| v.len() >= 4) {
        // Not its first moments or its last: those are the way in and out.
        let (first, last) = (v.start + 3, v.end - 2);
        for (gain, f) in gain[v.clone()].iter_mut().zip(v) {
            let f2 = f.clamp(first.min(last), last);
            *gain = (usual / level[f2].max(0.05 * usual))
                .powf(0.8)
                .clamp(0.6, 3.5);
        }
    }
    // Turned up and down gently.
    let even: Vec<f32> = (0..=n)
        .map(|f| {
            let near = &gain[f.saturating_sub(2)..(f + 3).min(n + 1)];
            near.iter().sum::<f32>() / near.len() as f32
        })
        .collect();
    for (i, s) in said.samples.iter_mut().enumerate() {
        let (f, part) = (i / hop, (i % hop) as f32 / hop as f32);
        let (a, b) = (even[f.min(n)], even[(f + 1).min(n)]);
        *s = (*s * (a + (b - a) * part)).clamp(-16.0, 16.0);
    }
}

fn put_away(
    phrase: &Phrase,
    mut said: Said,
    bias: &mut Bias,
    about: &About,
    takes: &Shelf<Take>,
    made: &Mutex<HashMap<u64, u64>>,
) {
    let mut sounds: Vec<[f32; 2]> = Vec::new();
    let found = said.pitch.take();
    let mut pitch = found.unwrap_or_else(|| crate::sound::pitch(&said.samples, about.rate));
    if !phrase.free {
        bias.right(phrase, &mut said, &pitch, about.rate);
        sounds = sounding(phrase, &said, &pitch, about.rate);
        // Some vowels are only muttered; sung, they are to have their note.
        let voiced = |p: &Phone| p.what.is_sonorant() && p.what.is_voiced();
        let edges = said.starts.windows(2).zip(&phrase.phones);
        let places = edges.filter(|(_, p)| voiced(p));
        let places = places.map(|(w, _)| [w[0] as f32 / about.rate, w[1] as f32 / about.rate]);
        crate::sound::fill(&mut pitch, places);
        sustain(phrase, &mut said, about.rate);
    }
    if sounds.is_empty() {
        sounds = said
            .starts
            .windows(2)
            .map(|w| [w[0] as f32, w[1] as f32])
            .collect();
    }
    let sound = Arc::new(Sound::new(&said.samples, about.rate, Some(pitch)));
    let hz = sound.usual_pitch();
    let settings = settings_key(about, &phrase.own);
    let mut made = made.lock().unwrap_or_else(|e| e.into_inner());
    // The recording is shared, and is gone when the last of them is.
    let bytes = sound.bytes() / phrase.parts.len().max(1);
    for Part {
        key,
        alone,
        sounds: range,
    } in &phrase.parts
    {
        if made.get(key) == Some(&settings) && takes.has(*key) {
            continue;
        }
        let take = || Take {
            sound: sound.clone(),
            sounds: sounds[range.clone()].to_vec(),
            hz,
        };
        let small = 64 + 8 * range.len();
        if takes.replace(*key, take(), bytes + small) {
            made.insert(*key, settings);
        }
        // Whoever begins in the middle of a song has no line before this one.
        // It does for that, and is not what was asked for.
        if alone != key && made.get(alone) != Some(&settings) {
            made.remove(alone);
            takes.replace(*alone, take(), small);
        }
    }
}

/// The lines as phrases, with every line's key.
fn phrases(lines: &[Coming], own: &[f32; OWN]) -> Vec<Phrase> {
    let mut out: Vec<Phrase> = Vec::new();
    let mut before = None;
    let mut last_free = true;
    let mut seconds = 0.0;
    for coming in lines {
        let line = &coming.line;
        let own_key = line.key();
        let joined = coming.gap <= 0.0 && before.is_some();
        let alone = key(own_key, None);
        let key = key(own_key, before.filter(|_| joined));
        before = Some(own_key);
        if line.phones.is_empty() {
            continue;
        }
        let long = line.seconds() + coming.gap;
        let on = !coming.free && !last_free && coming.gap < BREATH;
        let room = out.last().is_some_and(|p| {
            seconds + long < LONGEST && p.phones.len() + line.phones.len() < MOST_SOUNDS
        });
        if !(on && room) {
            seconds = 0.0;
            out.push(Phrase {
                phones: Vec::new(),
                hz: Vec::new(),
                free: coming.free,
                own: *own,
                parts: Vec::new(),
            });
        }
        seconds += long;
        last_free = coming.free;
        let phrase = out.last_mut().expect("one was just put there");
        if !phrase.phones.is_empty() && coming.gap > 0.0 {
            let mut rest = Phone::new(Phoneme::SIL);
            rest.long = coming.gap;
            phrase.phones.push(rest);
            phrase.hz.push([coming.hz; 2]);
        }
        let from = phrase.phones.len();
        phrase.phones.extend(&line.phones);
        let hz = |at: f32| coming.hz * 2f32.powf(crate::play::tune(&line.melody, at) / 12.0);
        phrase
            .hz
            .extend((0..line.phones.len()).map(|i| [hz(i as f32), hz(i as f32 + 0.999)]));
        phrase.parts.push(Part {
            key,
            alone,
            sounds: from..phrase.phones.len(),
        });
    }
    out
}

impl Bank for Ahead {
    fn name(&self) -> &str {
        &self.about.name
    }

    fn speaker(&self) -> Box<dyn Speaks> {
        Box::new(player::Player::new(self.about.clone(), self.takes.clone()))
    }

    fn expect(&self, lines: &[Coming], _: &Body, own: &[f32; OWN]) {
        let settings = settings_key(&self.about, own);
        let mut made = self.made.lock().unwrap_or_else(|e| e.into_inner());
        if made.len() > 4 * MOST_TAKES {
            made.retain(|key, _| self.takes.has(*key));
        }
        let missing = |key: &u64| made.get(key) != Some(&settings) || !self.takes.has(*key);
        let mut asked = HashSet::new();
        let todo: Vec<Arc<Phrase>> = phrases(lines, own)
            .into_iter()
            .filter(|p| {
                // What an earlier phrase will bring is not missing.
                let new = p
                    .parts
                    .iter()
                    .filter(|p| missing(&p.key) && !asked.contains(&p.key))
                    .count();
                asked.extend(p.parts.iter().map(|p| p.key));
                new > 0
            })
            .map(Arc::new)
            .collect();
        drop(made);
        self.worker.replace(todo);
    }

    fn waiting(&self) -> usize {
        self.worker.left()
    }

    fn pitch(&self) -> Option<f32> {
        self.about.pitch
    }

    fn settings(&self) -> &'static [Setting] {
        self.about.settings
    }

    fn speakers(&self) -> &[String] {
        &self.about.speakers
    }
}

/// Settings as a voice's own file has them. A handful of bytes that are never
/// given back, for each voice that is opened: they are asked for as if they
/// were part of the program.
pub(crate) fn settings(list: Vec<Setting>) -> &'static [Setting] {
    Box::leak(list.into_boxed_slice())
}

fn from_0_to_1(name: &'static str, usual: f32) -> Setting {
    Setting {
        name,
        least: 0.0,
        most: 1.0,
        usual: usual.clamp(0.0, 1.0),
        names: &[],
    }
}

/// The whole of a small file, or why it is none of those that begin like this.
fn file(path: &Path, begins: &[u8], kind: &str) -> Result<Vec<u8>, String> {
    /// There are none a tenth as large.
    const LARGEST: u64 = 256 << 20;
    let name = crate::file_name(path);
    let size = std::fs::metadata(path).map_or(0, |m| m.len());
    if size > LARGEST {
        return Err(format!("{name} is too large to be {kind}"));
    }
    let data = std::fs::read(path).map_err(|e| format!("{name} cannot be read: {e}"))?;
    match data.starts_with(begins) {
        true => Ok(data),
        false => Err(format!("{name} is not {kind}")),
    }
}

/// What the statistical voices can be told: whose melody to speak with, and how
/// sharp their formants are.
const SHARPNESS: usize = 1;

/// Ready to speak, once it has said a word to find out how high it speaks.
fn statistical(
    name: String,
    rate: f32,
    sharpness: f32,
    mut voice: impl Says + 'static,
) -> Result<Arc<dyn Bank>, String> {
    // Sounds that all of them have.
    let word = [Phoneme::N, Phoneme::AA, Phoneme::N, Phoneme::IY].map(Phone::new);
    let word = Phrase::of(word.to_vec(), [0.0; OWN]);
    let said = voice.say(&word, &Wanted::always())?;
    let mut hz: Vec<f32> = said.and_then(|s| s.pitch).unwrap_or_default();
    hz.retain(|&h| h > 0.0);
    hz.sort_unstable_by(f32::total_cmp);
    let about = About {
        name,
        rate,
        settings: settings(vec![
            from_0_to_1("Own melody", 1.0),
            from_0_to_1("Sharpness", sharpness),
        ]),
        speakers: Vec::new(),
        own_melody: 0,
        pitch: hz.get(hz.len() / 2).copied(),
    };
    Ahead::open(about, voice)
}

/// Numbers spread as a network expects its noise: evenly round nothing, most of
/// them near it. The same ones every time, so that a song is the same song when
/// it is played again.
pub(crate) struct Noise(u64);

impl Noise {
    pub fn new(seed: u64) -> Self {
        Self(seed | 1)
    }

    fn even(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 40) as f32 + 0.5) / (1u64 << 24) as f32
    }

    /// Box and Muller's way.
    pub fn some(&mut self, n: usize) -> Vec<f32> {
        let mut out = Vec::with_capacity(n + 1);
        while out.len() < n {
            let r = (-2.0 * self.even().ln()).sqrt();
            let (sin, cos) = (std::f32::consts::TAU * self.even()).sin_cos();
            out.extend([r * cos, r * sin]);
        }
        out.truncate(n);
        out
    }
}

#[cfg(test)]
mod tests;
