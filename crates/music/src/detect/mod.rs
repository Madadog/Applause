//! **Which chord, which key** — read from the notes a song already has.
//!
//! [`analyse`] takes every track's notes and says which chord and which key
//! holds where, which tracks it believed, and why it did not believe the rest.
//!
//! # In two passes
//!
//! A track of one repeated note says nothing about harmony if it is a kick
//! drum, and says everything if it is the pad holding the third. The notes of
//! that track alone cannot tell the two apart; the rest of the song can. So the
//! first pass listens only to tracks that are plainly pitched, and the second
//! admits a doubtful one if it agrees with what the first one heard (see
//! `tracks`).
//!
//! # What it is made of
//!
//! | | |
//! |---|---|
//! | `grid` | the song cut into beats, each with how strongly it is felt |
//! | `tracks` | which tracks count, and for how much |
//! | `evidence` | what is sounding in each beat, decorations played down |
//! | `chords` | the cheapest way to explain the beats as a row of chords |
//! | `keys` | the same for the bars, as a row of keys |
//! | [`notes`] | what one note is: the third, a scale tone, a passing note |
//!
//! Everything is integer ticks in and plain spans out. Nothing here knows about
//! a document or a screen, and the same input always gives the same answer.

use applause_time::{MusicalTime, TempoMap};
use serde::{Deserialize, Serialize};

use crate::pattern::PatternNote;
use crate::theory::{Chord, ChordSpan, Key, KeySpan};

mod chords;
mod evidence;
mod grid;
mod keys;
pub mod notes;
mod tracks;

#[cfg(test)]
mod tests;

pub use notes::{Figure, NoteLabel, Tone};
pub use tracks::{looks_like_drums, TrackVerdict, Why};

/// Whether a track's notes are to count, as the person decided it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, Serialize, Deserialize)]
pub enum Use {
    /// Let the notes decide.
    #[default]
    Auto,
    Always,
    Never,
}

/// One track, as the analysis sees it.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct TrackNotes {
    pub name: String,
    /// Known to be a drum kit, from its instrument rather than its notes.
    pub drums: bool,
    pub usage: Use,
    /// In song time. Any order.
    pub notes: Vec<PatternNote>,
}

/// A chord a person put there. `None` is "no chord", which is also an answer.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct ChordPin {
    pub at: MusicalTime,
    pub len: MusicalTime,
    pub chord: Option<Chord>,
}

/// Everything the analysis reads.
#[derive(Clone, PartialEq, Debug)]
pub struct Input {
    pub tracks: Vec<TrackNotes>,
    /// For its bar lines. Tempo itself changes nothing.
    pub tempo: TempoMap,
    /// Answers given by hand. Each holds exactly where it says, and the keys
    /// are worked out with the pinned chords in place.
    pub chord_pins: Vec<ChordPin>,
    pub key_pins: Vec<KeySpan>,
    /// Chords that some of the notes were made from, which those may be too few to say: a
    /// bass line's. Not an answer, but something to go by along with the notes.
    pub said: Vec<ChordSpan>,
}

/// What [`analyse`] found. Spans are in order and do not overlap; a gap between
/// chords is a place with no chord.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Analysis {
    pub chords: Vec<ChordSpan>,
    pub keys: Vec<KeySpan>,
    /// One per input track, in the same order.
    pub tracks: Vec<TrackVerdict>,
}

/// The harmony at one moment.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Harmony {
    pub chord: Option<Chord>,
    pub key: Option<Key>,
}

/// The span that `at` is in, of a sorted row of spans that do not overlap.
fn find<T>(
    spans: &[T],
    at: MusicalTime,
    range: impl Fn(&T) -> (MusicalTime, MusicalTime),
) -> Option<&T> {
    let i = spans.partition_point(|s| range(s).0 <= at);
    spans[..i].last().filter(|s| {
        let (start, len) = range(s);
        at < start + len
    })
}

/// The spans of a sorted row that touch `from..to`.
fn within<T>(
    spans: &[T],
    from: MusicalTime,
    to: MusicalTime,
    range: impl Fn(&T) -> (MusicalTime, MusicalTime),
) -> &[T] {
    let lo = spans.partition_point(|s| {
        let (at, len) = range(s);
        at + len <= from
    });
    let hi = spans.partition_point(|s| range(s).0 < to);
    &spans[lo..hi.max(lo)]
}

impl Analysis {
    pub fn chord_at(&self, at: MusicalTime) -> Option<&ChordSpan> {
        find(&self.chords, at, |s| (s.at, s.len))
    }

    pub fn key_at(&self, at: MusicalTime) -> Option<&KeySpan> {
        find(&self.keys, at, |s| (s.at, s.len))
    }

    /// Chord and key at one moment.
    pub fn at(&self, at: MusicalTime) -> Harmony {
        Harmony {
            chord: self.chord_at(at).map(|s| s.chord),
            key: self.key_at(at).map(|s| s.key),
        }
    }

    /// Every chord that sounds somewhere in `from..to`, whole.
    pub fn chords_in(&self, from: MusicalTime, to: MusicalTime) -> &[ChordSpan] {
        within(&self.chords, from, to, |s| (s.at, s.len))
    }

    /// Every key that holds somewhere in `from..to`, whole.
    pub fn keys_in(&self, from: MusicalTime, to: MusicalTime) -> &[KeySpan] {
        within(&self.keys, from, to, |s| (s.at, s.len))
    }

    /// What each note of one track is: see [`notes`]. `track` must be in order
    /// of position; the answer is in the same order.
    pub fn label(&self, track: &[PatternNote]) -> Vec<NoteLabel> {
        notes::label(self, track)
    }

    /// A sentence about one labelled note: "D, the 3rd of Bb".
    pub fn describe(&self, note: &PatternNote, label: NoteLabel) -> String {
        let here = self.at(notes::aimed(note));
        notes::describe(note.pitch, label, here.chord, here.key)
    }
}

/// How far chords are believed that notes were made from. Less than a part that plays others.
const SAID: f32 = 0.5;

/// Read the harmony of a song.
pub fn analyse(input: &Input) -> Analysis {
    let sorted: Vec<Vec<PatternNote>> = input.tracks.iter().map(|t| in_order(&t.notes)).collect();
    let grid = grid::Grid::new(&input.tempo, &sorted);
    let shapes: Vec<tracks::Shape> = sorted.iter().map(|n| tracks::Shape::of(n)).collect();
    let first: Vec<tracks::First> = input
        .tracks
        .iter()
        .zip(&shapes)
        .map(|(t, s)| tracks::first(t, s))
        .collect();

    // Pass one: the tracks nobody would argue with.
    let mut heard = evidence::Evidence::new(&grid);
    for (notes, first) in sorted.iter().zip(&first) {
        if let tracks::First::Yes(_, weight) = first {
            heard.add(&grid, notes, *weight);
        }
    }
    let mut row = chords::row(&grid, &heard, None);

    if !input.said.is_empty() {
        heard.add(&grid, &chords::as_notes(&input.said), SAID);
    }

    // Where those say nothing, the held single notes may say it between them:
    // three tracks of one note each are a chord.
    let held: Vec<usize> = (0..first.len())
        .filter(|&i| matches!(first[i], tracks::First::Ask(_)) && shapes[i].is_held())
        .collect();
    let silent = held.len() > 1
        && !held
            .iter()
            .any(|&i| tracks::agreement(&grid, &sorted[i], &row, &[]).is_some());
    if silent {
        let mut together = heard.clone();
        for &i in &held {
            together.add(&grid, &sorted[i], tracks::HELD);
        }
        row = chords::row(&grid, &together, None);
    }
    let keys = keys::row(&grid, &heard, &row);

    // Pass two: ask the rest of the song about the doubtful ones.
    let mut verdicts = Vec::with_capacity(first.len());
    for ((t, notes), (first, shape)) in input
        .tracks
        .iter()
        .zip(&sorted)
        .zip(first.iter().zip(&shapes))
    {
        let verdict = match first {
            tracks::First::Yes(why, weight) => TrackVerdict::yes(*why, *weight),
            tracks::First::No(why) => TrackVerdict::no(*why),
            tracks::First::Ask(doubt) => {
                let agreed = tracks::agreement(&grid, notes, &row, &keys);
                let v = tracks::second(t, shape, *doubt, agreed);
                if v.used {
                    heard.add(&grid, notes, v.weight);
                }
                v
            }
        };
        verdicts.push(verdict);
    }

    let keys = keys::row(&grid, &heard, &row);
    let row = chords::row(&grid, &heard, Some(&keys));
    let mut spans = chords::spans(&grid, &heard, &row);
    for pin in &input.chord_pins {
        lay(&mut spans, pin.at, pin.len, pin.chord);
    }
    let row = match input.chord_pins.is_empty() {
        true => row,
        false => chords::resample(&grid, &spans, row),
    };
    let per_bar = keys::row(&grid, &heard, &row);
    Analysis {
        chords: spans,
        keys: keys::spans(&grid, &per_bar, &input.key_pins),
        tracks: verdicts,
    }
}

fn in_order(notes: &[PatternNote]) -> Vec<PatternNote> {
    let mut out: Vec<PatternNote> = notes.iter().filter(|n| n.len.0 > 0).copied().collect();
    if !out.is_sorted_by_key(|n| (n.at, n.pitch)) {
        out.sort_by_key(|n| (n.at, n.pitch));
    }
    out
}

/// Put one answer over whatever is there, cutting what it overlaps.
fn lay(spans: &mut Vec<ChordSpan>, at: MusicalTime, len: MusicalTime, chord: Option<Chord>) {
    let end = at + len;
    let mut out = Vec::with_capacity(spans.len() + 2);
    for s in spans.iter() {
        let s_end = s.at + s.len;
        if s_end <= at || s.at >= end {
            out.push(*s);
            continue;
        }
        if s.at < at {
            out.push(ChordSpan {
                len: at - s.at,
                ..*s
            });
        }
        if s_end > end {
            out.push(ChordSpan {
                at: end,
                len: s_end - end,
                ..*s
            });
        }
    }
    if let Some(chord) = chord {
        out.push(ChordSpan { at, len, chord });
    }
    out.sort_by_key(|s| s.at);
    *spans = out;
}
