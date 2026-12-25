//! **What a voice is given to say**: sounds in a row, each with how long it
//! lasts and how hard it is leaned on, and the melody they are said to.
//!
//! The melody is pinned to the sounds, not to the clock, so a [`Line`] can be
//! said faster or slower, or a vowel of it held, and the tune still turns where
//! it should.

use std::ops::Range;

use crate::phoneme::Phoneme;

/// How hard a syllable is leaned on. On its vowel, and on the consonants that
/// belong to it.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, PartialOrd, Ord)]
pub enum Stress {
    #[default]
    None,
    Second,
    First,
}

impl Stress {
    /// As ARPABET writes it after a vowel.
    pub fn digit(self) -> char {
        match self {
            Stress::None => '0',
            Stress::First => '1',
            Stress::Second => '2',
        }
    }
}

/// One sound of a line.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Phone {
    pub what: Phoneme,
    pub stress: Stress,
    /// Seconds.
    pub long: f32,
    /// What begins here: [`SYLLABLE`](Self::SYLLABLE) and the rest, together.
    pub begins: u8,
}

impl Phone {
    pub const SYLLABLE: u8 = 1;
    pub const WORD: u8 = 2;
    pub const PHRASE: u8 = 4;

    /// As long as it inherently is.
    pub fn new(what: Phoneme) -> Self {
        Self {
            what,
            stress: Stress::None,
            long: f32::from(what.sound().long) / 1000.0,
            begins: 0,
        }
    }

    pub fn stressed(mut self, stress: Stress) -> Self {
        self.stress = stress;
        self
    }

    pub fn is_start_of(&self, what: u8) -> bool {
        self.begins & what != 0
    }
}

/// A point the melody goes through: so far through this sound, so many
/// semitones from the speaker's own pitch. Straight lines between them.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Bend {
    pub phone: u16,
    /// 0 at its beginning, 1 at its end.
    pub through: f32,
    pub semis: f32,
}

/// One word of a line, for showing what is being said.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Word {
    /// Where it is in the text, in bytes.
    pub text: Range<usize>,
    /// Which sounds are its own.
    pub phones: Range<usize>,
}

/// Something to say.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Line {
    pub phones: Vec<Phone>,
    pub melody: Vec<Bend>,
    pub words: Vec<Word>,
}

impl Line {
    /// The most sounds one line may have: a voice copies it whole when it
    /// begins, into room it made beforehand. Over a minute of talk.
    pub const MOST: usize = 1024;
    /// And the most points in its melody.
    pub const MOST_BENDS: usize = 1024;

    /// Seconds from one end to the other.
    pub fn seconds(&self) -> f32 {
        self.phones.iter().map(|p| p.long).sum()
    }

    /// Which line this is, for a voice that worked it out beforehand to find
    /// it again: the same sounds at the same lengths to the same melody.
    pub fn key(&self) -> u64 {
        key(&self.phones, &self.melody)
    }

    /// What it says, as it would be typed in brackets.
    pub fn spelled(&self) -> String {
        let mut out = String::new();
        for p in &self.phones {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(p.what.name());
            if p.what.is_vowel() {
                out.push(p.stress.digit());
            }
        }
        out
    }
}

/// See [`Line::key`]. FNV-1a: no more is asked of it than that two lines of one
/// project differ.
pub fn key(phones: &[Phone], melody: &[Bend]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let mut eat = |x: u32| {
        for b in x.to_le_bytes() {
            h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
    };
    for p in phones {
        eat(p.what.index() as u32 | (p.stress as u32) << 8 | u32::from(p.begins) << 16);
        eat(p.long.to_bits());
    }
    for b in melody {
        eat(u32::from(b.phone));
        eat(b.through.to_bits());
        eat(b.semis.to_bits());
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_known_by_what_is_said_and_how() {
        let mut line = Line {
            phones: [Phoneme::HH, Phoneme::AY].map(Phone::new).into(),
            ..Line::default()
        };
        line.phones[0].begins = Phone::WORD | Phone::SYLLABLE;
        line.phones[1].stress = Stress::First;
        assert_eq!(line.spelled(), "HH AY1");
        assert!((line.seconds() - 0.33).abs() < 1e-6);
        let was = line.key();
        assert_eq!(was, line.clone().key());
        line.phones[1].long *= 2.0;
        assert_ne!(was, line.key());
    }
}
