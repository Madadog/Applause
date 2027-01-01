//! **What a sound is like**, for a browser to put sounds in order by: the tempo of a loop, the
//! key of a phrase or the note of a hit, and how near it is to any other.
//!
//! [`Heard::of`] listens to one. [`Ears`] listens to many, as [`Thumbs`](crate::thumbs::Thumbs)
//! makes pictures of many: asked every frame, it answers with what it knows, and the rest is
//! listened to on threads of its own, what is on screen first. Listening takes a good deal
//! longer than making a picture, so what was heard is kept in a file when the program says where
//! ([`Ears::keep_in`]), and a folder is listened to once and not once a day.

use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use applause_dsp::likeness::{self, Key, Like};
use applause_dsp::sampler::names;
use applause_model::prefs::{Scale, ROOTS};

use crate::thumbs::Which;
use crate::{banks, own_tempo, samples};

/// As much of a recording is listened to as the longest loop lasts, in seconds.
const MOST: f64 = own_tempo::LONGEST;
/// Shorter than this is a hit with a note, and longer may be a phrase in a key.
const HIT: f64 = 1.5;
/// How many listen at once. The song plays meanwhile, and that goes first.
const LISTENERS: usize = 2;

/// What a sound is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tuned {
    /// One note, as a key of the keyboard.
    Note(u8),
    Key(Key),
}

impl Tuned {
    /// Its name in the least room: `F#1`, `Am`, `C`.
    pub fn short(self) -> String {
        match self {
            Tuned::Note(note) => samples::key_name(note),
            Tuned::Key(k) => format!("{}{}", ROOTS[usize::from(k.root % 12)], if k.minor { "m" } else { "" }),
        }
    }

    /// The same as it is read out: `A minor`.
    pub fn name(self) -> String {
        match self {
            Tuned::Note(_) => self.short(),
            Tuned::Key(k) => {
                let kind = if k.minor { "minor" } else { "major" };
                format!("{} {kind}", ROOTS[usize::from(k.root % 12)])
            }
        }
    }

    /// Its first note, from C.
    pub fn root(self) -> u8 {
        match self {
            Tuned::Note(note) => note % 12,
            Tuned::Key(k) => k.root % 12,
        }
    }

    /// How many of its notes are not in `scale`. A single one that is not is as far off as
    /// three of a key's, as there is nothing else of it to hear.
    pub fn outside(self, scale: Scale) -> u32 {
        match self {
            Tuned::Note(note) => 3 * u32::from(!scale.contains(note)),
            Tuned::Key(k) => (0..12).filter(|&n| k.notes() >> n & 1 == 1 && !scale.contains(n)).count() as u32,
        }
    }
}

/// What was heard in a recording.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Heard {
    /// In beats a minute, of a loop or of a whole song.
    pub tempo: Option<f64>,
    pub tuned: Option<Tuned>,
    /// What to tell it from others by. None for silence.
    pub like: Option<Like>,
}

impl Heard {
    /// Listen to a recording: a file, or one that is in a SoundFont. One that cannot be read
    /// is like one with nothing in it.
    pub fn of(path: &Path) -> Self {
        Self::listen(path).unwrap_or_default()
    }

    fn listen(path: &Path) -> Option<Self> {
        let mut file = banks::reader(path).ok()?;
        let info = file.info();
        if info.sample_rate == 0 {
            return None;
        }
        let rate = f64::from(info.sample_rate);
        let channels = file.read(0, (MOST * rate) as usize).ok()?;
        let each: Vec<&[f32]> = channels.iter().map(Vec::as_slice).collect();
        let n = each.iter().map(|c| c.len()).min()?;
        let part = 1.0 / each.len() as f32;
        let mono: Vec<f32> = (0..n).map(|i| each.iter().map(|c| c[i]).sum::<f32>() * part).collect();
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        let whole = info.seconds() <= MOST;
        let tempo = match whole {
            true => own_tempo::of(path, &each, rate, 120.0).map(|own| own.bpm),
            false => own_tempo::said_tempo(&name)
                .or_else(|| Some(applause_dsp::beat::beat(&mono, rate as f32)?.bpm)),
        };
        let hit = tempo.is_none() && info.seconds() < HIT;
        let tuned = said_key(&name).map(Tuned::Key).or_else(|| match hit {
            true => note(&name, &mono, info.sample_rate),
            false => (likeness::key(&mono, rate as f32).map(Tuned::Key))
                // A long note is a note still.
                .filter(|_| tempo.is_some() || names::read(&name).key.is_none())
                .or_else(|| note(&name, &mono, info.sample_rate).filter(|_| tempo.is_none())),
        });
        Some(Self { tempo, tuned, like: Like::of(&mono, rate as f32) })
    }

    /// What there is to say about it, in a few words, or nothing.
    pub fn facts(&self) -> String {
        let tempo = self.tempo.map(|t| format!("{} bpm", round(t)));
        let all = [tempo, self.tuned.map(Tuned::name)];
        all.into_iter().flatten().collect::<Vec<_>>().join(", ")
    }
}

/// A tempo as it is written: to a tenth, and no more than there is.
pub fn round(bpm: f64) -> f64 {
    (bpm * 10.0).round() / 10.0
}

/// The note of a hit, if it has one: what its name says, where there is something to hear.
fn note(name: &str, mono: &[f32], rate: u32) -> Option<Tuned> {
    // The start of it is the part with the most in it.
    let some = mono.len().min(rate as usize * 4);
    let (heard, _) = samples::heard(&[mono[..some].to_vec()], rate)?;
    Some(Tuned::Note(names::read(name).key.unwrap_or(heard)))
}

/// The key that a name says: `Am`, `F#min`, `Bb major`. A letter by itself may as well be
/// the second of some takes, so that is left to the ear.
fn said_key(name: &str) -> Option<Key> {
    let words: Vec<&str> = name
        .split(|c: char| !(c.is_alphanumeric() || matches!(c, '#' | '♯' | '♭')))
        .filter(|w| !w.is_empty())
        .collect();
    let kind = |w: &str| match w {
        "m" => Some(true),
        "M" => Some(false),
        _ => match w.to_ascii_lowercase().as_str() {
            "min" | "minor" => Some(true),
            "maj" | "major" => Some(false),
            _ => None,
        },
    };
    let key = |k: usize| {
        let word = words[k];
        let base = match word.chars().next()? {
            'C' => 0,
            'D' => 2,
            'E' => 4,
            'F' => 5,
            'G' => 7,
            'A' => 9,
            'B' => 11,
            _ => return None,
        };
        let rest = &word[1..];
        let (up, rest) = match rest.chars().next() {
            Some('#' | '♯') => (1, &rest[rest.chars().next()?.len_utf8()..]),
            Some('b' | '♭') => (11, &rest[rest.chars().next()?.len_utf8()..]),
            _ => (0, rest),
        };
        let minor = match rest {
            "" => kind(words.get(k + 1)?)?,
            _ => kind(rest)?,
        };
        Some(Key { root: (base + up) % 12, minor })
    };
    // The last, as a name begins with what it is called and ends with such things.
    (0..words.len()).rev().find_map(key)
}

/// How many semitones to move the loop in `path` by, of which these `channels` are, so that it
/// is in the key `scale`: as few as will do, and none where it is hard to tell, or where there
/// is nothing in it that has a key.
///
/// A name is believed, and a key whose own chord is in the scale is left where it is: E minor
/// goes with a song in C. Any other goes to the nearest place where all of it is. Without a name it goes by the notes that are heard, which takes some that
/// are clearly out of the scale, and a place for them where next to nothing is.
pub fn into_key(path: &Path, channels: &[&[f32]], rate: f64, scale: Scale) -> i32 {
    const NEAREST: [i32; 12] = [0, 1, -1, 2, -2, 3, -3, 4, -4, 5, -5, 6];
    let inside = |note: i32| scale.contains(note.rem_euclid(12) as u8);
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    if let Some(key) = said_key(&name) {
        let root = i32::from(key.root);
        let third = if key.minor { 3 } else { 4 };
        if [0, third, 7].iter().all(|up| inside(root + up)) {
            return 0;
        }
        let out = |by: i32| (0..12).filter(|n| key.notes() >> n & 1 == 1 && !inside(n + by)).count();
        return NEAREST.into_iter().min_by_key(|&by| out(by)).unwrap_or(0);
    }
    let Some(n) = channels.iter().map(|c| c.len()).min() else { return 0 };
    let part = 1.0 / channels.len() as f32;
    let mono: Vec<f32> = (0..n).map(|i| channels.iter().map(|c| c[i]).sum::<f32>() * part).collect();
    let Some(much) = likeness::notes(&mono, rate as f32) else { return 0 };
    let all = || (0..12).zip(much);
    let most = much.iter().copied().fold(0.0, f32::max);
    // The parts of a low note can be out of the scale that it is in itself.
    if !all().any(|(n, x)| !inside(n) && x > 0.6 * most) {
        return 0;
    }
    let out = |by: i32| all().filter(|(n, _)| !inside(n + by)).map(|(_, x)| x).sum::<f32>();
    let cost = |by: i32| out(by) + 0.012 * by.abs() as f32;
    let best = NEAREST.into_iter().min_by(|a, b| cost(*a).total_cmp(&cost(*b))).unwrap_or(0);
    match out(0) - cost(best) > 0.12 && out(best) < 0.15 {
        true => best,
        false => 0,
    }
}

/// What is known of many recordings, and the finding out.
#[derive(Default)]
pub struct Ears {
    known: HashMap<Which, Arc<Heard>>,
    asked: HashSet<Which>,
    /// Goes up with everything that is heard.
    edition: u64,
    /// Where what was heard is kept.
    file: Option<PathBuf>,
    listeners: Option<Listeners>,
}

struct Listeners {
    queue: Arc<Queue>,
    heard: Receiver<(Which, Heard)>,
}

#[derive(Default)]
struct Queue {
    state: Mutex<(Vec<Which>, bool)>,
    wake: Condvar,
    /// What was kept, once the first listener has read it.
    kept: Mutex<Option<Kept>>,
}

impl Queue {
    fn lock(&self) -> MutexGuard<'_, (Vec<Which>, bool)> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn kept(&self) -> MutexGuard<'_, Option<Kept>> {
        self.kept.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn work(&self, file: Option<&Path>, heard: &Sender<(Which, Heard)>) {
        loop {
            let which = {
                let mut state = self.lock();
                loop {
                    if state.1 {
                        return;
                    }
                    if let Some(which) = state.0.pop() {
                        break which;
                    }
                    state = self.wake.wait(state).unwrap_or_else(|e| e.into_inner());
                }
            };
            let was = self.kept().get_or_insert_with(|| Kept::read(file)).all.remove(&which);
            let what = was.unwrap_or_else(|| {
                let what = Heard::of(&which.path);
                if let Some(kept) = self.kept().as_mut() {
                    kept.write(&which, &what);
                }
                what
            });
            if heard.send((which, what)).is_err() {
                return;
            }
        }
    }
}

impl Drop for Listeners {
    fn drop(&mut self) {
        // Told, not waited for: each finishes the one it is on and goes.
        self.queue.lock().1 = true;
        self.queue.wake.notify_all();
    }
}

impl Ears {
    /// Keep what is heard in `file` from now on, and begin with what is in it.
    pub fn keep_in(&mut self, file: PathBuf) {
        self.file = Some(file);
        self.listeners = None;
        self.asked.clear();
    }

    /// What is known of it, without finding out.
    pub fn known(&self, which: &Which) -> Option<&Arc<Heard>> {
        self.known.get(which)
    }

    /// What is known of it, or `None` while it is being listened to, before all else.
    pub fn get(&mut self, which: &Which) -> Option<Arc<Heard>> {
        if let Some(heard) = self.known.get(which) {
            return Some(Arc::clone(heard));
        }
        if self.asked.insert(which.clone()) {
            self.queue(|queue| queue.push(which.clone()));
        }
        None
    }

    /// Have all of these listened to, the first of them first, and after any that
    /// [`get`](Self::get) asks for. Whatever was waiting and is not among them is left.
    pub fn ask(&mut self, all: impl Iterator<Item = Which>) {
        let mut new: Vec<Which> = all.filter(|w| !self.known.contains_key(w)).collect();
        new.reverse();
        let waiting = match &self.listeners {
            Some(l) => std::mem::take(&mut l.queue.lock().0),
            None => Vec::new(),
        };
        for gone in &waiting {
            self.asked.remove(gone);
        }
        // What is being listened to this moment is not asked for again.
        new.retain(|w| self.asked.insert(w.clone()));
        if !new.is_empty() {
            self.queue(|queue| *queue = new);
        }
    }

    fn queue(&mut self, put: impl FnOnce(&mut Vec<Which>)) {
        let listeners = self.listeners.get_or_insert_with(|| {
            let queue = Arc::new(Queue::default());
            let (tx, heard) = std::sync::mpsc::channel();
            for _ in 0..LISTENERS {
                let (shared, tx, file) = (Arc::clone(&queue), tx.clone(), self.file.clone());
                let _ = std::thread::Builder::new()
                    .name("applause-ears".into())
                    .spawn(move || shared.work(file.as_deref(), &tx));
            }
            Listeners { queue, heard }
        });
        put(&mut listeners.queue.lock().0);
        listeners.queue.wake.notify_all();
    }

    /// Take in what has been heard since the last call. `true` if anything was.
    pub fn poll(&mut self) -> bool {
        let Some(listeners) = &self.listeners else {
            return false;
        };
        let was = self.edition;
        while let Ok((which, heard)) = listeners.heard.try_recv() {
            self.asked.remove(&which);
            self.known.insert(which, Arc::new(heard));
            self.edition += 1;
        }
        self.edition != was
    }

    /// A number that is another one whenever more is known.
    pub fn edition(&self) -> u64 {
        self.edition
    }

    /// How many have still to be listened to.
    pub fn waiting(&self) -> usize {
        self.asked.len()
    }
}

/// What the file begins with. Another number for another way of listening.
const HEAD: &[u8; 8] = b"APEARS01";

/// What was heard before, and the file it goes on in.
#[derive(Default)]
struct Kept {
    all: HashMap<Which, Heard>,
    file: Option<std::fs::File>,
}

impl Kept {
    /// What is in `file`, which is made if it is not there, and begun again if it is not
    /// what it should be from beginning to end.
    fn read(file: Option<&Path>) -> Self {
        let Some(path) = file else { return Self::default() };
        let mut bytes = Vec::new();
        if let Ok(mut f) = std::fs::File::open(path) {
            let _ = f.read_to_end(&mut bytes);
        }
        let (mut all, mut records) = (HashMap::new(), 0);
        let mut rest = bytes.strip_prefix(HEAD);
        let mut whole = false;
        while let Some(r) = rest {
            if r.is_empty() {
                whole = true;
                break;
            }
            let Some((one, after)) = record(r) else { break };
            all.insert(one.0, one.1);
            records += 1;
            rest = Some(after);
        }
        // Files that were written over leave what was heard in them before.
        if !whole || records > 2 * all.len() + 1000 {
            let mut bytes = HEAD.to_vec();
            all.iter().for_each(|(which, heard)| put(&mut bytes, which, heard));
            let _ = path.parent().map(std::fs::create_dir_all);
            let aside = path.with_extension("new");
            let _ = std::fs::write(&aside, bytes).and_then(|()| std::fs::rename(&aside, path));
        }
        let file = std::fs::OpenOptions::new().append(true).open(path).ok();
        Self { all, file }
    }

    fn write(&mut self, which: &Which, heard: &Heard) {
        let mut bytes = Vec::new();
        put(&mut bytes, which, heard);
        // In one piece, as another window may be writing to it too.
        if let Some(file) = &mut self.file {
            let _ = file.write_all(&bytes);
        }
    }
}

/// One recording's record: how long the rest of it is; the file's size, time and path; its
/// tempo; what it is in; and its likeness.
fn put(out: &mut Vec<u8>, which: &Which, heard: &Heard) {
    let Some(path) = which.path.to_str() else { return };
    let when = which.modified.and_then(|m| m.duration_since(UNIX_EPOCH).ok());
    let mut b = Vec::with_capacity(64 + path.len());
    b.extend(which.size.to_le_bytes());
    b.extend(when.map_or(u64::MAX, |w| w.as_nanos() as u64).to_le_bytes());
    b.extend((path.len() as u32).to_le_bytes());
    b.extend(path.as_bytes());
    b.extend(heard.tempo.unwrap_or(0.0).to_le_bytes());
    b.extend(match heard.tuned {
        None => [0, 0],
        Some(Tuned::Note(note)) => [1, note],
        Some(Tuned::Key(k)) => [2 + u8::from(k.minor), k.root],
    });
    b.extend(heard.like.iter().flat_map(Like::bytes));
    out.extend((b.len() as u32).to_le_bytes());
    out.extend(b);
}

/// The first record in `bytes`, and what comes after it.
fn record(bytes: &[u8]) -> Option<((Which, Heard), &[u8])> {
    let (long, rest) = bytes.split_first_chunk::<4>()?;
    let (mut b, after) = rest.split_at_checked(u32::from_le_bytes(*long) as usize)?;
    let mut eight = || {
        let (x, rest) = b.split_first_chunk::<8>()?;
        b = rest;
        Some(*x)
    };
    let (size, when) = (u64::from_le_bytes(eight()?), u64::from_le_bytes(eight()?));
    let (long, rest) = b.split_first_chunk::<4>()?;
    let (path, rest) = rest.split_at_checked(u32::from_le_bytes(*long) as usize)?;
    let (tempo, rest) = rest.split_first_chunk::<8>()?;
    let ([kind, root], like) = rest.split_first_chunk::<2>()?;
    let which = Which {
        path: PathBuf::from(std::str::from_utf8(path).ok()?),
        size,
        modified: (when != u64::MAX).then(|| SystemTime::UNIX_EPOCH + Duration::from_nanos(when)),
    };
    let tempo = f64::from_le_bytes(*tempo);
    let heard = Heard {
        tempo: (tempo.is_finite() && tempo > 0.0).then_some(tempo),
        tuned: match kind {
            1 => Some(Tuned::Note(*root)),
            2 | 3 => Some(Tuned::Key(Key { root: *root % 12, minor: *kind == 3 })),
            _ => None,
        },
        like: match like.is_empty() {
            true => None,
            false => Some(Like::from_bytes(like)?),
        },
    };
    Some(((which, heard), after))
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::prefs::ScaleKind;

    #[test]
    fn a_name_says_its_key_and_a_word_is_not_one() {
        let key = |root, minor| Some(Key { root, minor });
        for (name, want) in [
            ("drums_124_Am", key(9, true)),
            ("Bass F#min 90", key(6, true)),
            ("Bb major pad", key(10, false)),
            ("Pad Eb_Maj", key(3, false)),
            ("keys C 120bpm", None),
            ("Kick A", None),
            ("Big Beat", None),
            ("am I here", None),
            ("♭ and é", None),
            ("", None),
        ] {
            assert_eq!(said_key(name), want, "{name}");
        }
    }

    #[test]
    fn what_is_in_the_songs_key_is_nearer_than_what_is_not() {
        let scale = Scale { root: 0, kind: ScaleKind::Major };
        let of = |root, minor| Tuned::Key(Key { root, minor }).outside(scale);
        assert_eq!([of(0, false), of(9, true), of(7, false), of(6, false)], [0, 0, 1, 5]);
        assert_eq!([Tuned::Note(64), Tuned::Note(61)].map(|n| n.outside(scale)), [0, 3]);
        let pentatonic = Scale { root: 9, kind: ScaleKind::MinorPentatonic };
        assert!(Tuned::Key(Key { root: 9, minor: true }).outside(pentatonic) < 3);
    }

    #[test]
    fn a_loop_is_moved_to_the_songs_key_and_no_further_than_it_has_to_be() {
        let scale = Scale { root: 0, kind: ScaleKind::Major };
        let rate = 44_100.0;
        // Two beats each of some chords, every note with a few parts over it.
        let sound = |chords: &[[i32; 3]], up: i32| -> Vec<f32> {
            let one = |i: usize| {
                let t = i as f32 / rate as f32;
                let chord = chords[(t as usize).min(chords.len() - 1)];
                let note = |n: i32| {
                    let hz = 440.0 * ((n + up - 69) as f32 / 12.0).exp2();
                    (1..6).map(|k| (t * hz * k as f32 * std::f32::consts::TAU).sin() / k as f32).sum::<f32>()
                };
                chord.into_iter().map(note).sum::<f32>() * 0.1
            };
            (0..chords.len() * rate as usize).map(one).collect()
        };
        let chords = [[57, 60, 64], [53, 57, 60], [48, 52, 55], [55, 59, 62]];
        for up in -5..=6 {
            let x = sound(&chords, up);
            // A neighbour has one note that is not in it, which is heard once here: it stays.
            let want = match up {
                5 | -5 => 0,
                6 => 6,
                _ => -up,
            };
            assert_eq!(into_key(Path::new("keys.wav"), &[&x], rate, scale), want, "{up}");
        }
        // One low note has parts that are out of the key, and is not.
        let drone = sound(&[[33, 33, 33]; 3], 0);
        assert_eq!(into_key(Path::new("bass.wav"), &[&drone, &drone], rate, scale), 0);
        // A name goes before what is heard, and the nearest place it can be in is taken.
        let named = |name: &str| into_key(Path::new(name), &[&drone], rate, scale);
        assert_eq!(["a Em.wav", "b F#m.wav", "c Bb maj.wav", "d Am.wav"].map(named), [0, 3, 2, 0]);
        let quiet = vec![0.0; 1000];
        assert_eq!(into_key(Path::new("x.wav"), &[&quiet], rate, scale), 0);
        assert_eq!(into_key(Path::new("x.wav"), &[], rate, scale), 0);
    }

    fn wait(ears: &mut Ears) {
        let until = std::time::Instant::now() + Duration::from_secs(60);
        while ears.waiting() > 0 {
            assert!(std::time::Instant::now() < until, "never heard");
            ears.poll();
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn it_is_listened_to_once_and_again_only_if_it_changed() {
        let dir = tempfile::tempdir().unwrap();
        let (path, kept) = (dir.path().join("A tone.wav"), dir.path().join("cache/ears"));
        let write = |hz: f32| {
            let one = |i: usize| (i as f32 * hz * std::f32::consts::TAU / 44_100.0).sin() * 0.5;
            let x: Vec<f32> = (0..22_050).map(one).collect();
            applause_audio_file::write(&path, &x, 44_100).unwrap();
            std::fs::metadata(&path).unwrap().modified().unwrap()
        };
        let was = write(220.0);
        let hear = || {
            let mut ears = Ears::default();
            ears.keep_in(kept.clone());
            let which = Which::of(&path);
            assert!(ears.get(&which).is_none());
            wait(&mut ears);
            ears.get(&which).unwrap()
        };
        let first = hear();
        assert_eq!((first.tempo, first.tuned), (None, Some(Tuned::Note(57))));
        assert!(first.like.is_some());

        // Another sound that says it is the same file: what is known is believed.
        write(440.0);
        let same = std::fs::File::options().write(true).open(&path).unwrap();
        same.set_modified(was).unwrap();
        assert_eq!(hear(), first);
        same.set_modified(was + Duration::from_secs(1)).unwrap();
        assert_eq!(hear().tuned, Some(Tuned::Note(69)));

        // A file that was cut short gives what is whole in it, and goes on.
        let bytes = std::fs::read(&kept).unwrap();
        std::fs::write(&kept, &bytes[..bytes.len() - 5]).unwrap();
        assert_eq!(Kept::read(Some(&kept)).all.len(), 1);
        assert_eq!(hear().tuned, Some(Tuned::Note(69)));
        assert_eq!(Kept::read(Some(&kept)).all.len(), 2);
        std::fs::write(&kept, b"something else").unwrap();
        assert_eq!(Kept::read(Some(&kept)).all.len(), 0);
    }

    #[test]
    fn asking_for_others_leaves_those_that_waited() {
        let mut ears = Ears::default();
        let some = |from: usize| (from..from + 500).map(|i| Which::of(Path::new(&format!("/nowhere/{i}.wav"))));
        ears.ask(some(0));
        ears.ask(some(1000));
        ears.poll();
        assert!(ears.waiting() <= 500 + LISTENERS, "{}", ears.waiting());
        wait(&mut ears);
        assert!(some(1000).all(|w| ears.known(&w).is_some_and(|h| **h == Heard::default())));
    }
}
