//! What one note is: the third of the chord, a note of the scale, or neither.
//!
//! And, for a note the chord does not have, what it is *doing*: passing between
//! two chord tones, turning round one, leaning on the next. That is read from
//! the notes either side of it on the same track, and it is what separates an
//! ornament from a wrong note.

use serde::{Deserialize, Serialize};

use crate::pattern::PatternNote;
use crate::theory::{Chord, Key, PitchClass, Quality};

use super::evidence::neighbours;
use super::Analysis;

/// Where a note stands.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Tone {
    /// In the chord, by its semitones above the root (`0` the root, `4` a major
    /// third, `14` a ninth).
    Chord(u8),
    /// In the key, not in the chord.
    Scale,
    /// In neither: an accidental.
    Outside,
    /// Nothing to say: no chord and no key here.
    Unknown,
}

/// What a note that is not in the chord is doing there.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Figure {
    /// By step, on in the same direction.
    Passing,
    /// By step, and back.
    Neighbour,
    /// On the beat, resolving by step.
    Appoggiatura,
    /// Held over from the chord before, resolving by step.
    Suspension,
    /// Very short, before the note it belongs to.
    Grace,
}

impl Figure {
    pub fn name(self) -> &'static str {
        match self {
            Figure::Passing => "passing note",
            Figure::Neighbour => "neighbour note",
            Figure::Appoggiatura => "appoggiatura",
            Figure::Suspension => "suspension",
            Figure::Grace => "grace note",
        }
    }
}

/// One note, read.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct NoteLabel {
    pub tone: Tone,
    pub figure: Option<Figure>,
}

impl NoteLabel {
    /// Whether it decorates the harmony rather than being part of it.
    pub fn is_decoration(self) -> bool {
        self.figure.is_some()
    }
}

impl Tone {
    /// What a pitch is under a chord and a key.
    pub fn of(pitch: u8, chord: Option<Chord>, key: Option<Key>) -> Tone {
        let pc = PitchClass::of(pitch);
        if let Some(c) = chord {
            let above = pc.above(c.root);
            if let Some(i) = c.quality.intervals().iter().find(|i| **i % 12 == above) {
                return Tone::Chord(*i);
            }
        }
        match key {
            Some(k) if k.contains(pc) => Tone::Scale,
            Some(_) => Tone::Outside,
            // With a chord and no key there is still a chord to be outside of.
            None if chord.is_some() => Tone::Outside,
            None => Tone::Unknown,
        }
    }
}

/// What a chord tone is called: "3rd", "root".
pub fn degree(interval: u8, quality: Quality) -> &'static str {
    match interval {
        0 => "root",
        2 => "2nd",
        3 | 4 => "3rd",
        5 => "4th",
        6..=8 => "5th",
        9 if quality == Quality::Diminished7 => "7th",
        9 => "6th",
        10 | 11 => "7th",
        _ => "9th",
    }
}

/// A sentence about one note: "D, the 3rd of Bb".
pub fn describe(pitch: u8, label: NoteLabel, chord: Option<Chord>, key: Option<Key>) -> String {
    let pc = PitchClass::of(pitch);
    let name = match (chord, key) {
        (Some(c), _) => c.spell(pc, key),
        (None, Some(k)) => k.spell(pc).to_string(),
        (None, None) => pc.sharp_name().to_string(),
    };
    let mut out = match (label.tone, chord, key) {
        (Tone::Chord(i), Some(c), _) => {
            format!("{name}, the {} of {}", degree(i, c.quality), c.name(key))
        }
        (Tone::Scale, Some(c), Some(k)) => {
            format!("{name}, in {} but not in {}", k.name(), c.name(key))
        }
        (Tone::Scale, None, Some(k)) => format!("{name}, in {}", k.name()),
        (Tone::Outside, _, Some(k)) => format!("{name}, outside {}", k.name()),
        (Tone::Outside, Some(c), None) => format!("{name}, not in {}", c.name(key)),
        _ => name,
    };
    if let Some(f) = label.figure {
        out.push_str(": ");
        out.push_str(match f {
            Figure::Appoggiatura => "an ",
            _ => "a ",
        });
        out.push_str(f.name());
    }
    out
}

/// Every note of one track, in order.
pub fn label(analysis: &Analysis, notes: &[PatternNote]) -> Vec<NoteLabel> {
    (0..notes.len())
        .map(|i| label_one(analysis, notes, i))
        .collect()
}

/// Where a note is read: a hair into it, because one played just ahead of the
/// bar line belongs to the chord it was aimed at.
pub(super) fn aimed(n: &PatternNote) -> applause_time::MusicalTime {
    n.at + applause_time::MusicalTime((n.len.0 / 4).min(240))
}

fn label_one(a: &Analysis, notes: &[PatternNote], i: usize) -> NoteLabel {
    let n = &notes[i];
    let aimed = aimed(n);
    let here = a.at(aimed);
    let tone = Tone::of(n.pitch, here.chord, here.key);
    let plain = |tone| NoteLabel { tone, figure: None };
    if matches!(tone, Tone::Chord(_) | Tone::Unknown) || here.chord.is_none() {
        return plain(tone);
    }
    let (into, out) = neighbours(notes, i);
    let step = |s: i32| (1..=2).contains(&s.abs());
    let Some((leaves, next_len)) = out.filter(|(s, _)| step(*s)) else {
        return plain(tone);
    };
    let eighth = applause_time::MusicalTime::note(8).0;
    if n.len.0 * 3 <= eighth && next_len >= n.len.0 * 2 {
        return NoteLabel {
            tone,
            figure: Some(Figure::Grace),
        };
    }
    let starts_chord = a
        .chord_at(aimed)
        .is_some_and(|s| (s.at.0 - n.at.0).abs() < eighth / 4);
    let figure = match into {
        Some(0) if starts_chord && leaves < 0 => Figure::Suspension,
        Some(s) if step(s) && s.signum() == leaves.signum() => Figure::Passing,
        Some(s) if step(s) => Figure::Neighbour,
        _ if n.at.is_on(applause_time::MusicalTime::BEAT) => Figure::Appoggiatura,
        _ => return plain(tone),
    };
    NoteLabel {
        tone,
        figure: Some(figure),
    }
}
