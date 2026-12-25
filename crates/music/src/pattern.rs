//! A few bars of notes that belong to no track yet.

use applause_time::MusicalTime;
use serde::{Deserialize, Serialize};

/// One note, positioned from the start of whatever holds it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PatternNote {
    pub at: MusicalTime,
    pub len: MusicalTime,
    /// A MIDI note number. In a drum pattern, General MIDI's — see
    /// [`Piece::gm`](crate::drums::Piece::gm).
    pub pitch: u8,
    /// `0.0..=1.0`, as in the document.
    pub velocity: f32,
}

/// A stretch of notes with a length of its own, which may be longer than the
/// last note: the rest at the end of a bar is part of the pattern.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pattern {
    pub name: String,
    pub len: MusicalTime,
    /// Beats per bar, and which note is the beat.
    pub meter: (u8, u8),
    /// Sorted by position, then pitch — [`Pattern::new`] sees to it.
    pub notes: Vec<PatternNote>,
}

impl Pattern {
    /// A pattern with its notes put in order. Notes that start at or past the
    /// end are dropped: they would never be heard, and a loop would play them
    /// on top of its next pass.
    pub fn new(
        name: impl Into<String>,
        meter: (u8, u8),
        len: MusicalTime,
        mut notes: Vec<PatternNote>,
    ) -> Self {
        notes.retain(|n| n.at.0 >= 0 && n.at < len);
        notes.sort_by_key(|n| (n.at, n.pitch));
        Self {
            name: name.into(),
            len,
            meter,
            notes,
        }
    }

    /// The length of one bar of `meter`.
    pub fn bar(meter: (u8, u8)) -> MusicalTime {
        MusicalTime(MusicalTime::from_beats(4.0).0 * meter.0 as i64 / meter.1.max(1) as i64)
    }

    /// How many bars the pattern runs, counting a part of one as a whole.
    pub fn bars(&self) -> u32 {
        let bar = Self::bar(self.meter).0.max(1);
        ((self.len.0 + bar - 1) / bar).max(0) as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(at: i64, pitch: u8) -> PatternNote {
        PatternNote {
            at: MusicalTime(at),
            len: MusicalTime(240),
            pitch,
            velocity: 0.8,
        }
    }

    #[test]
    fn a_pattern_keeps_its_notes_in_order_and_inside_itself() {
        let bar = Pattern::bar((4, 4));
        let p = Pattern::new(
            "x",
            (4, 4),
            bar,
            vec![note(960, 38), note(0, 42), note(0, 36), note(bar.0, 36)],
        );
        let got: Vec<_> = p.notes.iter().map(|n| (n.at.0, n.pitch)).collect();
        assert_eq!(got, [(0, 36), (0, 42), (960, 38)]);
        assert_eq!(p.bars(), 1);
    }

    #[test]
    fn a_bar_is_as_long_as_its_meter_says() {
        assert_eq!(Pattern::bar((4, 4)), MusicalTime(7680));
        assert_eq!(Pattern::bar((3, 4)), MusicalTime(5760));
        assert_eq!(Pattern::bar((6, 8)), MusicalTime(5760));
        assert_eq!(Pattern::bar((7, 8)), MusicalTime(6720));
    }
}
