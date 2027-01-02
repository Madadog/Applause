//! **Another key**: the whole song, or a stretch of it, so many semitones up or down, with
//! everything in it that has a pitch.
//!
//! What has none is left where it is: a kit's notes say which drum, and a recording of
//! drums a tone up is another set of drums. Which recordings those are is not known here
//! but to whoever can listen to them, and is asked through [`Ears`].

use std::collections::{BTreeMap, BTreeSet};

use applause_model::clip::{AudioClip, ClipCommand, StretchAlgo};
use applause_model::document::{Command, Document};
use applause_model::harmony::{Chord, HarmonyCommand, Key, Use};
use applause_model::ids::{ClipId, IdAlloc, LinkId, TrackId};
use applause_model::note::NoteCommand;
use applause_model::track::Track;
use applause_music::theory::PitchClass;
use applause_time::MusicalTime;

/// From here to there. None is the whole song.
pub type Over = Option<(MusicalTime, MusicalTime)>;

/// What a key that is asked for comes to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum To {
    By(i32),
    /// This one. With a note and no more the kind of key stays what it is.
    Key { key: Key, bare: bool },
}

impl To {
    /// `+2`, `-3`, `D`, `F# minor`.
    pub fn parse(typed: &str) -> Result<Self, String> {
        let typed = typed.trim();
        if let Ok(by) = typed.trim_start_matches('+').replace('−', "-").parse::<i32>() {
            return match by {
                0 => Err("that is the key it is in".into()),
                -12..=12 => Ok(To::By(by)),
                _ => Err("no further than an octave, 12 semitones".into()),
            };
        }
        let bare = PitchClass::parse_prefix(typed).is_some_and(|(_, rest)| rest.trim().is_empty());
        match Key::parse(typed) {
            Some(key) => Ok(To::Key { key, bare }),
            None => Err(format!("`{typed}` is neither a key, like D or F# minor, nor semitones, like 2 or -3")),
        }
    }

    /// How many semitones that is from `now`, the short way round.
    pub fn from(self, now: Option<Key>) -> Result<i32, String> {
        let (key, bare) = match self {
            To::By(by) => return Ok(by),
            To::Key { key, bare } => (key, bare),
        };
        let now = now.ok_or("the song has no notes to tell its key from: type how many semitones")?;
        let up = match bare || key.mode == now.mode {
            true => i32::from(key.tonic.above(now.tonic)),
            // A minor one is where the major one with the same notes is.
            false if key.mode.is_minor() != now.mode.is_minor() => {
                let major = |k: Key| k.tonic.up(if k.mode.is_minor() { 3 } else { 0 });
                i32::from(major(key).above(major(now)))
            }
            false => i32::from(key.tonic.above(now.tonic)),
        };
        match up {
            0 => Err("that is the key it is in".into()),
            _ => Ok(if up > 6 { up - 12 } else { up }),
        }
    }
}

/// What has to be listened to.
pub trait Ears {
    /// Whether the recording of this clip is of something with a pitch.
    fn is_pitched(&mut self, clip: &AudioClip) -> bool;
    /// Whether this track's keys each play a thing of their own, as a kit's do.
    fn is_pieces(&mut self, track: &Track) -> bool;
}

/// What was done, and what was left as it is.
#[derive(Debug, Default)]
pub struct Moved {
    pub cmds: Vec<Command>,
    /// How many clips have gone along.
    pub clips: usize,
    /// The recordings with no pitch to be heard.
    pub left: BTreeSet<String>,
}

/// Cut the recordings that go on over the ends of the stretch. Notes are moved one by one,
/// and need no cutting.
pub fn cuts(
    doc: &Document,
    (from, to): (MusicalTime, MusicalTime),
    ids: &mut IdAlloc,
    samples: impl Fn(MusicalTime) -> u64,
) -> Vec<Command> {
    let tracks: Vec<TrackId> = (doc.tracks.iter())
        .filter(|t| !t.reference && !t.audio_clips.is_empty())
        .map(|t| t.id)
        .collect();
    super::time::split_span(doc, &tracks, (from, to), ids, samples).0
}

/// Everything in `over` that has a pitch `by` semitones from where it is.
pub fn moved(doc: &Document, by: i32, over: Over, heard: &crate::harmony::Analysis, ids: &mut IdAlloc, ears: &mut dyn Ears) -> Moved {
    let mut out = Moved::default();
    let (from, to) = over.unwrap_or((MusicalTime(i64::MIN), MusicalTime(i64::MAX)));
    let whole = |start: MusicalTime, len: MusicalTime| start >= from && start + len <= to;
    let tuned: Vec<&Track> = (doc.tracks.iter())
        .filter(|t| !t.reference && !t.clips.is_empty())
        .filter(|t| !t.is_kit() && crate::score::kit_of(doc, heard, t.id).is_none())
        .filter(|t| !ears.is_pieces(t))
        .collect();
    out.cmds = unlinked(doc, &tuned, whole, (from, to), ids);
    for t in tuned {
        // A scale of another number of keys to the octave is gone up by as much of it.
        let round = doc.tuning_of(t.id).map_or(12, |t| t.keys_round().clamp(1, 127) as i32);
        let keys = (f64::from(by * round) / 12.0).round() as i32;
        for c in &t.clips {
            let notes = c.notes.iter().filter(|n| (from..to).contains(&(c.start + n.start)) || over.is_none());
            let before = out.cmds.len();
            out.cmds.extend(notes.map(|n| {
                let (pitch, start) = (within(i32::from(n.pitch) + keys, round, 0, 127) as u8, n.start);
                NoteCommand::Move { track: t.id, clip: c.id, note: n.id, pitch, start }.into()
            }));
            out.clips += usize::from(out.cmds.len() > before);
        }
    }
    for t in doc.tracks.iter().filter(|t| !t.reference) {
        for c in t.audio_clips.iter().filter(|c| whole(c.start, c.len)) {
            let goes = match t.harmony {
                Use::Always => true,
                Use::Never => false,
                Use::Auto => ears.is_pitched(c),
            };
            match goes {
                true => {
                    out.clips += 1;
                    out.cmds.extend(pitched(t.id, c, by));
                }
                false => {
                    out.left.insert(c.name.clone().unwrap_or_else(|| t.name.clone()));
                }
            }
        }
    }
    out.cmds.extend(written(doc, by, (from, to)));
    out
}

/// `at`, or as many octaves from there as it takes to be in reach.
fn within(mut at: i32, octave: i32, least: i32, most: i32) -> i32 {
    while at > most {
        at -= octave;
    }
    while at < least {
        at += octave;
    }
    at
}

/// A recording so much higher, as long as it was.
fn pitched(track: TrackId, c: &AudioClip, by: i32) -> Vec<Command> {
    let clip = c.id;
    let mut out = Vec::new();
    // A tape cannot be higher and no faster.
    if c.algo == StretchAlgo::Resample {
        out.push(ClipCommand::SetAudioStretchAlgo { track, clip, algo: StretchAlgo::Spectral }.into());
    }
    let mut pitch = c.pitch_semitones + f64::from(by);
    if pitch.abs() > 24.0 {
        pitch -= 12.0 * pitch.signum();
    }
    let stretch = 1.0 / c.read_rate();
    out.push(ClipCommand::SetAudioWarp { track, clip, stretch, pitch_semitones: pitch }.into());
    out
}

/// The chords and the keys that were written, and not heard.
fn written(doc: &Document, by: i32, (from, to): (MusicalTime, MusicalTime)) -> Vec<Command> {
    let part = |at: MusicalTime, len: MusicalTime| {
        let (a, b) = (at.max(from), (at + len).min(to));
        (b > a).then(|| (a, b - a))
    };
    let chords = doc.harmony.chords.iter().filter_map(|p| {
        let (at, len) = part(p.at, p.len)?;
        let chord = p.chord.map(|c| Chord { root: c.root.up(by), bass: c.bass.map(|b| b.up(by)), ..c });
        Some(HarmonyCommand::PinChord { at, len, chord }.into())
    });
    let keys = doc.harmony.keys.iter().filter_map(|p| {
        let (at, len) = part(p.at, p.len)?;
        Some(HarmonyCommand::PinKey { at, len, key: Key::new(p.key.tonic.up(by), p.key.mode) }.into())
    });
    chords.chain(keys).collect()
}

/// Clips that have their notes in common with some that are left where they are have them
/// with the ones that go along instead, or are by themselves.
fn unlinked(
    doc: &Document,
    tracks: &[&Track],
    whole: impl Fn(MusicalTime, MusicalTime) -> bool,
    (from, to): (MusicalTime, MusicalTime),
    ids: &mut IdAlloc,
) -> Vec<Command> {
    let going: BTreeSet<TrackId> = tracks.iter().map(|t| t.id).collect();
    let mut groups: BTreeMap<LinkId, [Vec<(TrackId, ClipId)>; 3]> = BTreeMap::new();
    for t in &doc.tracks {
        for c in &t.clips {
            let Some(link) = c.link else { continue };
            let how = match going.contains(&t.id) && c.start < to && c.start + c.len > from {
                true if whole(c.start, c.len) => 0,
                true => 1,
                false => 2,
            };
            groups.entry(link).or_default()[how].push((t.id, c.id));
        }
    }
    let mut out = Vec::new();
    for [all, some, none] in groups.into_values() {
        if some.is_empty() && none.is_empty() {
            continue;
        }
        let link = (all.len() > 1).then(|| ids.link());
        out.extend(all.into_iter().map(|at| (at, link)));
        out.extend(some.into_iter().map(|at| (at, None)));
    }
    let set = |((track, clip), link)| ClipCommand::SetLink { track, clip, link }.into();
    out.into_iter().map(set).collect()
}

/// What to say of it: how far, over what, and what was left.
pub fn said(by: i32, now: Option<Key>, over: Option<String>, left: &BTreeSet<String>) -> String {
    let way = if by > 0 { "up" } else { "down" };
    let many = match by.abs() {
        1 => "1 semitone".into(),
        n => format!("{n} semitones"),
    };
    let what = over.unwrap_or_else(|| "the whole song".into());
    let keys = now.map_or(String::new(), |k| {
        format!(", from {} to {}", k.name(), Key::new(k.tonic.up(by), k.mode).name())
    });
    let mut out = format!("{many} {way}{keys}: {what}");
    if !left.is_empty() {
        let mut names: Vec<&str> = left.iter().take(3).map(String::as_str).collect();
        let more = left.len() - names.len();
        let rest = format!("{more} more");
        if more > 0 {
            names.push(&rest);
        }
        out += &format!(". Left as recorded, with no pitch to be heard: {}", names.join(", "));
    }
    out
}
