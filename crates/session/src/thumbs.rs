//! **What a file looks like** — a small picture of a sample, a MIDI file or a
//! whole project, for a browser to show beside its name.
//!
//! A [`Picture`] is plain numbers, all of them fractions of its own width and
//! height or facts to write beside it, so a frontend draws one at any size and
//! knows nothing about the file behind it. [`Picture::of`] makes one, off any
//! thread that cares; [`Thumbs`] is the making of many: asked every frame for
//! whatever is on screen, it answers with what it has and makes the rest on a
//! thread of its own, the most recently asked for first, because that is what
//! is being looked at.
//!
//! A picture costs the same whatever the file's size. A long recording is
//! looked into at a few hundred places rather than read, and a project is
//! [glanced at](applause_model::glance), not opened.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::SystemTime;

use applause_audio_file::{Codec, WavInfo};
use applause_model::track::{Colour, TrackKind};
use applause_model::Document;
use applause_time::MusicalTime;

use crate::banks;
use crate::preview::Phrase;
use crate::samples::{is_recording, key_name};

/// How many columns a waveform is drawn in.
const COLUMNS: usize = 256;
/// The most frames read for one column. Past it, a column is judged by looks
/// into it.
const LOOK: u64 = 4096;
/// The most notes, tracks, and clips on a track, that a picture holds.
const MOST_NOTES: usize = 2000;
const MOST_ROWS: usize = 40;
const MOST_BLOCKS: usize = 300;
/// How many pictures are kept, and how many may be waiting to be made.
const KEPT: usize = 1500;
const WAITING: usize = 96;

/// A file, as a picture.
#[derive(Clone, Debug, PartialEq)]
pub enum Picture {
    Wave(Wave),
    Roll(Roll),
    Song(Song),
    Keys(Keys),
    /// Nothing could be made of it, and why.
    Broken(String),
}

/// A sample.
#[derive(Clone, Debug, PartialEq)]
pub struct Wave {
    /// The lowest and highest sample in each column, left to right.
    pub columns: Vec<(f32, f32)>,
    pub seconds: f64,
    /// What kind of file it is, and how good.
    pub info: WavInfo,
}

/// A run of notes: a little piano roll, or a little drum grid.
#[derive(Clone, Debug, PartialEq)]
pub struct Roll {
    pub marks: Vec<Mark>,
    /// How many rows the marks are in.
    pub rows: u32,
    pub notes: usize,
    pub beats: f64,
    /// Rows are drums, one each, rather than semitones.
    pub drums: bool,
}

/// One note of a [`Roll`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    /// Where it starts and how long it lasts, as fractions of the whole.
    pub at: f32,
    pub len: f32,
    /// Its row, from the bottom.
    pub row: u32,
    pub velocity: f32,
}

/// An instrument of a SoundFont, by the keys that its recordings are on.
#[derive(Clone, Debug, PartialEq)]
pub struct Keys {
    /// The lowest and the highest key of each, and then of its velocities.
    pub zones: Vec<([u8; 2], [u8; 2])>,
    pub recordings: usize,
}

/// A project: its tracks as rows, their clips as blocks.
#[derive(Clone, Debug, PartialEq)]
pub struct Song {
    pub rows: Vec<Row>,
    /// How many tracks there are, which may be more than the rows drawn.
    pub tracks: usize,
    pub seconds: f64,
    pub bpm: f64,
    /// Whether it has a few seconds of audio to be played.
    pub has_preview: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub kind: TrackKind,
    /// The track's own, if it was given one.
    pub colour: Option<Colour>,
    /// Where each clip starts and how long it lasts, as fractions of the song.
    pub blocks: Vec<(f32, f32)>,
}

impl Picture {
    /// Look at a file. What kind it is goes by its name.
    pub fn of(path: &Path) -> Self {
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase());
        let made = match ext.as_deref() {
            _ if is_recording(path) => wave(path).map_err(|e| e.to_string()),
            _ if banks::inside(path).is_some() => keys(path),
            Some("mid" | "midi") => std::fs::read(path)
                .map_err(|e| e.to_string())
                .and_then(|bytes| Phrase::of_file(&bytes))
                .map(|phrase| Self::of_phrase(&phrase)),
            Some("applause") => applause_model::glance::glance(path)
                .map(|g| Self::of_document(&g.document, g.has_preview))
                .map_err(|e| e.to_string()),
            _ => Err("not a kind of file with a picture".into()),
        };
        made.unwrap_or_else(Picture::Broken)
    }

    /// Notes in hand: what a loop that is not a file is drawn from.
    pub fn of_phrase(phrase: &Phrase) -> Self {
        let whole = phrase.len.0.max(1) as f32;
        // Drums get a row a drum; notes get a row a semitone, with at least an
        // octave of them, or a one-note part would fill the picture.
        let mut pitches: Vec<u8> = phrase.notes.iter().map(|n| n.pitch).collect();
        pitches.sort_unstable();
        pitches.dedup();
        let (low, high) = (
            pitches.first().copied().unwrap_or(60),
            pitches.last().copied().unwrap_or(60),
        );
        let spare = 12u32.saturating_sub(u32::from(high - low));
        let row = |pitch: u8| match phrase.drums {
            true => pitches.partition_point(|&p| p < pitch) as u32,
            false => u32::from(pitch - low) + spare / 2,
        };
        let marks = phrase
            .notes
            .iter()
            .take(MOST_NOTES)
            .map(|n| Mark {
                at: n.start.0 as f32 / whole,
                len: n.len.0 as f32 / whole,
                row: row(n.pitch),
                velocity: n.velocity,
            })
            .collect();
        Picture::Roll(Roll {
            marks,
            rows: match phrase.drums {
                true => (pitches.len() as u32).max(1),
                false => u32::from(high - low) + spare + 1,
            },
            notes: phrase.notes.len(),
            beats: phrase.len.beats(),
            drums: phrase.drums,
        })
    }

    /// A project's arrangement.
    pub fn of_document(doc: &Document, has_preview: bool) -> Self {
        let spans = |t: &applause_model::Track| -> Vec<(MusicalTime, MusicalTime)> {
            let midi = t.clips.iter().map(|c| (c.start, c.len));
            let audio = t.audio_clips.iter().map(|c| (c.start, c.len));
            midi.chain(audio).take(MOST_BLOCKS).collect()
        };
        let end = doc
            .tracks
            .iter()
            .flat_map(spans)
            .map(|(at, len)| at + len)
            .max()
            .unwrap_or_default();
        let whole = end.0.max(1) as f32;
        // Busses and folders have nothing to draw, so they give up their rows
        // first when there are too many.
        let many = doc.tracks.len() > MOST_ROWS;
        let rows = doc
            .tracks
            .iter()
            .filter(|t| !many || !t.clips.is_empty() || !t.audio_clips.is_empty())
            .take(MOST_ROWS)
            .map(|t| Row {
                kind: t.kind,
                colour: t.colour,
                blocks: spans(t)
                    .into_iter()
                    .map(|(at, len)| (at.0 as f32 / whole, len.0 as f32 / whole))
                    .collect(),
            })
            .collect();
        const RATE: u32 = 48_000;
        Picture::Song(Song {
            rows,
            tracks: doc.tracks.len(),
            seconds: doc.tempo.ticks_to_samples(end, RATE) as f64 / f64::from(RATE),
            bpm: doc.tempo.bpm_at_tick(MusicalTime::ZERO),
            has_preview,
        })
    }

    /// How long it plays for, where that is a fact about the file. A MIDI file
    /// is as long as the tempo makes it: see [`Roll::beats`].
    pub fn seconds(&self) -> Option<f64> {
        match self {
            Picture::Wave(w) => Some(w.seconds),
            Picture::Song(s) => Some(s.seconds),
            Picture::Roll(_) | Picture::Keys(_) | Picture::Broken(_) => None,
        }
    }

    /// What there is to say about it, in a few words.
    pub fn facts(&self) -> String {
        let some = |n: usize, what: &str| match n {
            1 => format!("1 {what}"),
            _ => format!("{n} {what}s"),
        };
        match self {
            Picture::Wave(w) => {
                format!("{}, {}", length(w.seconds), w.info.about())
            }
            Picture::Roll(r) => {
                let bars = r.beats / 4.0;
                let long = match bars.fract() == 0.0 {
                    true => some(bars as usize, "bar"),
                    false => some(r.beats.ceil() as usize, "beat"),
                };
                let what = if r.drums { "hit" } else { "note" };
                format!("{long}, {}", some(r.notes, what))
            }
            Picture::Song(s) => {
                let bpm = (s.bpm * 10.0).round() / 10.0;
                format!(
                    "{}, {bpm} bpm, {}",
                    length(s.seconds),
                    some(s.tracks, "track")
                )
            }
            Picture::Keys(k) => {
                let lowest = k.zones.iter().map(|(keys, _)| keys[0]).min();
                let highest = k.zones.iter().map(|(keys, _)| keys[1]).max();
                let on = match lowest.zip(highest) {
                    Some((a, b)) if a == b => format!(" on {}", key_name(a)),
                    Some((a, b)) => format!(", {} to {}", key_name(a), key_name(b)),
                    None => String::new(),
                };
                some(k.recordings, "recording") + &on
            }
            Picture::Broken(why) => why.clone(),
        }
    }
}

/// A length in seconds as it is read out: `0.4 s`, `12.3 s`, `3:07`.
pub fn length(seconds: f64) -> String {
    match seconds < 60.0 {
        true => format!("{seconds:.1} s"),
        false => {
            let s = seconds.round() as u64;
            format!("{}:{:02}", s / 60, s % 60)
        }
    }
}

fn keys(path: &Path) -> Result<Picture, String> {
    let (font, at, _) = banks::instrument(path)?;
    let layers = font.layers(at);
    let mut zones: Vec<_> = layers.iter().map(|l| (l.keys, l.velocities)).collect();
    // The two sides of a stereo recording are one.
    zones.sort_unstable();
    zones.dedup();
    let sounds = font.sounds().iter().filter(|s| {
        let is = |n| layers.iter().any(|l| l.sample == n);
        match s {
            banks::Sound::One(n) => is(*n),
            banks::Sound::Pair(l, r) => is(*l) || is(*r),
        }
    });
    let recordings = sounds.count();
    Ok(Picture::Keys(Keys { zones, recordings }))
}

fn wave(path: &Path) -> std::io::Result<Picture> {
    let mut wav = banks::reader(path)?;
    let info = wav.info();
    let n = COLUMNS.min(info.frames.max(1) as usize);
    // Where every look has to be unpacked from a little before it, one is made
    // to do.
    let looks = match info.codec {
        Codec::Plain | Codec::ALaw | Codec::MuLaw | Codec::Adpcm => 4,
        _ => 1,
    };
    let edge = |i: usize| info.frames * i as u64 / n as u64;
    let mut columns = Vec::with_capacity(n);
    for i in 0..n {
        let (from, to) = (edge(i), edge(i + 1));
        let mut span = |from: u64, frames: u64| wav.extremes(from, frames as usize);
        let whole = to - from;
        columns.push(if whole <= LOOK {
            span(from, whole)?
        } else {
            // A few looks, spread across it.
            let (mut lo, mut hi) = (0.0f32, 0.0f32);
            for k in 0..looks {
                let (l, h) = span(from + whole * k / looks, LOOK / 4)?;
                (lo, hi) = (lo.min(l), hi.max(h));
            }
            (lo, hi)
        });
    }
    Ok(Picture::Wave(Wave {
        columns,
        seconds: info.seconds(),
        info,
    }))
}

/// How long a file lasts, reading as little of it as says so: seconds for a
/// sample or a project, and beats at 120 for a MIDI file, so that they sort.
pub(crate) fn seconds_of(path: &Path) -> Option<f32> {
    if is_recording(path) {
        return Some(banks::reader(path).ok()?.info().seconds() as f32);
    }
    Some(match Picture::of(path) {
        Picture::Song(s) => s.seconds as f32,
        Picture::Roll(r) => (r.beats * 0.5) as f32,
        _ => return None,
    })
}

/// A file as a listing saw it: which one, and which version of it. A file
/// written over is a different picture.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Which {
    pub path: PathBuf,
    pub size: u64,
    pub modified: Option<SystemTime>,
}

impl Which {
    /// A file nobody has listed.
    pub fn of(path: &Path) -> Self {
        let meta = std::fs::metadata(banks::file(path)).ok();
        Self {
            path: path.to_path_buf(),
            size: meta.as_ref().map_or(0, |m| m.len()),
            modified: meta.and_then(|m| m.modified().ok()),
        }
    }
}

/// Pictures of files, made as they are asked for.
#[derive(Default)]
pub struct Thumbs {
    kept: HashMap<Which, (Arc<Picture>, u64)>,
    /// A clock that ticks once a lookup, for knowing what was used last.
    tick: u64,
    asked: HashSet<Which>,
    maker: Option<Maker>,
}

struct Maker {
    queue: Arc<Queue>,
    made: Receiver<(Which, Picture)>,
}

#[derive(Default)]
struct Queue {
    state: Mutex<(Vec<Which>, bool)>,
    wake: Condvar,
}

impl Queue {
    fn lock(&self) -> MutexGuard<'_, (Vec<Which>, bool)> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn work(&self, made: &Sender<(Which, Picture)>) {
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
            let picture = Picture::of(&which.path);
            if made.send((which, picture)).is_err() {
                return;
            }
        }
    }
}

impl Drop for Maker {
    fn drop(&mut self) {
        // Told, not waited for: it finishes the picture it is on and goes.
        self.queue.lock().1 = true;
        self.queue.wake.notify_all();
    }
}

impl Thumbs {
    /// The picture of a file, or `None` while it is being made. To be asked
    /// every frame for what is on screen, and only for that: asking is what
    /// gets one made.
    pub fn get(&mut self, which: &Which) -> Option<Arc<Picture>> {
        self.tick += 1;
        if let Some((picture, used)) = self.kept.get_mut(which) {
            *used = self.tick;
            return Some(Arc::clone(picture));
        }
        if self.asked.contains(which) {
            return None;
        }
        let maker = self.maker.get_or_insert_with(|| {
            let queue = Arc::new(Queue::default());
            let (tx, made) = std::sync::mpsc::channel();
            let shared = Arc::clone(&queue);
            let _ = std::thread::Builder::new()
                .name("applause-thumbs".into())
                .spawn(move || shared.work(&tx));
            Maker { queue, made }
        });
        let mut state = maker.queue.lock();
        state.0.push(which.clone());
        self.asked.insert(which.clone());
        // What was asked for longest ago has been scrolled past. If it comes
        // back on screen it is asked for again.
        while state.0.len() > WAITING {
            let gone = state.0.remove(0);
            self.asked.remove(&gone);
        }
        drop(state);
        maker.queue.wake.notify_one();
        None
    }

    /// Take in what has been made since the last call. `true` if anything was,
    /// which is a reason to draw again.
    pub fn poll(&mut self) -> bool {
        let Some(maker) = &self.maker else {
            return false;
        };
        let mut any = false;
        while let Ok((which, picture)) = maker.made.try_recv() {
            self.asked.remove(&which);
            self.kept.insert(which, (Arc::new(picture), self.tick));
            any = true;
        }
        if self.kept.len() > KEPT {
            // A quarter at a time, so that this is rare.
            let mut used: Vec<u64> = self.kept.values().map(|(_, u)| *u).collect();
            used.sort_unstable();
            let floor = used[KEPT / 4];
            self.kept.retain(|_, (_, u)| *u > floor);
        }
        any
    }

    /// Whether there are pictures on their way.
    pub fn is_busy(&self) -> bool {
        !self.asked.is_empty()
    }

    /// How many are held.
    pub fn held(&self) -> usize {
        self.kept.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preview::PhraseNote;
    use applause_time::PPQN;

    fn note(pitch: u8, beat: i64) -> PhraseNote {
        PhraseNote {
            pitch,
            velocity: 1.0,
            start: MusicalTime(beat * PPQN),
            len: MusicalTime(PPQN),
            channel: 0,
        }
    }

    #[test]
    fn a_waveform_shows_where_the_sound_is_however_long_the_file() {
        let dir = tempfile::tempdir().unwrap();
        for seconds in [1usize, 60] {
            let path = dir.path().join("a.wav");
            let n = 8000 * seconds;
            let s: Vec<f32> = (0..n)
                .map(|i| match i > n / 2 {
                    true => (i as f32 * 0.3).sin(),
                    false => 0.0,
                })
                .collect();
            applause_audio_file::write_f32(&path, &[&s], 8000).unwrap();
            let Picture::Wave(w) = Picture::of(&path) else {
                panic!()
            };
            assert_eq!(w.columns.len(), COLUMNS);
            assert_eq!(w.columns[COLUMNS / 4], (0.0, 0.0));
            assert!(w.columns[COLUMNS * 3 / 4].1 > 0.9);
            assert_eq!((w.seconds, w.info.channels), (seconds as f64, 1));
        }
        assert_eq!(
            Picture::of(&dir.path().join("a.wav")).facts(),
            "1:00, WAV, 32-bit float, 8 kHz, mono"
        );
    }

    #[test]
    fn notes_are_rows_of_semitones_and_drums_are_rows_of_drums() {
        let Picture::Roll(r) = Picture::of_phrase(&Phrase::new(vec![note(60, 0), note(64, 2)]))
        else {
            panic!()
        };
        assert!(r.rows >= 12 && !r.drums);
        assert_eq!(r.marks[1].row - r.marks[0].row, 4);
        assert_eq!((r.marks[1].at, r.marks[1].len), (0.5, 0.25));

        let mut kit = Phrase::new(vec![note(36, 0), note(42, 0), note(38, 1)]);
        kit.drums = true;
        let p = Picture::of_phrase(&kit);
        let Picture::Roll(r) = &p else { panic!() };
        assert_eq!(r.rows, 3);
        assert_eq!(r.marks.iter().map(|m| m.row).collect::<Vec<_>>(), [0, 2, 1]);
        assert_eq!(p.facts(), "1 bar, 3 hits");
    }

    #[test]
    fn what_cannot_be_read_says_so_and_nothing_panics() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["x.wav", "x.mid", "x.applause", "x.txt"] {
            let path = dir.path().join(name);
            std::fs::write(&path, b"rubbish").unwrap();
            assert!(matches!(Picture::of(&path), Picture::Broken(_)), "{name}");
            assert!(seconds_of(&path).is_none());
        }
        assert!(matches!(
            Picture::of(&dir.path().join("gone.wav")),
            Picture::Broken(_)
        ));
    }

    #[test]
    fn they_are_made_once_kept_and_made_again_for_a_file_that_changed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.wav");
        let write = |n: usize| applause_audio_file::write(&path, &vec![0.5; n], 8000).unwrap();
        write(8000);
        let mut t = Thumbs::default();
        assert!(!t.poll() && !t.is_busy());
        let wait = |t: &mut Thumbs, which: &Which| {
            let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while std::time::Instant::now() < until {
                if let Some(p) = t.get(which) {
                    return p;
                }
                t.poll();
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            panic!("never made")
        };
        let first = wait(&mut t, &Which::of(&path));
        assert!(Arc::ptr_eq(&first, &wait(&mut t, &Which::of(&path))));
        write(16_000);
        assert_eq!(wait(&mut t, &Which::of(&path)).seconds(), Some(2.0));
        assert_eq!(t.held(), 2);
    }

    #[test]
    fn scrolling_past_a_thousand_files_does_not_queue_a_thousand() {
        let mut t = Thumbs::default();
        for i in 0..1000 {
            t.get(&Which::of(Path::new(&format!("/nowhere/{i}.wav"))));
        }
        let queued = t.maker.as_ref().unwrap().queue.lock().0.len();
        assert!(queued <= WAITING, "{queued}");
    }
}
