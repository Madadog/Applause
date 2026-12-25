//! **How the strings are tuned**, to pick from.

use super::params::{param, NECK_STRINGS};

/// One way to tune a neck.
pub struct Tuning {
    /// What it is for.
    pub on: &'static str,
    pub name: &'static str,
    /// The strings as they lie, the one by the thumb first, as notes.
    pub strings: &'static [u8],
}

macro_rules! tunings {
    ($( $on:literal { $( $name:literal: $($s:literal)+; )* } )*) => {
        &[$($(Tuning { on: $on, name: $name, strings: &[$($s),+] },)*)*]
    };
}

pub static TUNINGS: &[Tuning] = tunings! {
    "Guitar" {
        "Standard": 40 45 50 55 59 64;
        "Drop D": 38 45 50 55 59 64;
        "Double Drop D": 38 45 50 55 59 62;
        "DADGAD": 38 45 50 55 57 62;
        "Open D": 38 45 50 54 57 62;
        "Open E": 40 47 52 56 59 64;
        "Open G": 38 43 50 55 59 62;
        "Open A": 40 45 52 57 61 64;
        "Open C": 36 43 48 55 60 64;
        "Half a tone down": 39 44 49 54 58 63;
        "A tone down": 38 43 48 53 57 62;
        "Drop C sharp": 37 44 49 54 58 63;
        "Drop C": 36 43 48 53 57 62;
        "Three semitones down": 37 42 47 52 56 61;
        "Two tones down": 36 41 46 51 55 60;
        "Drop B": 35 42 47 52 56 61;
        "Drop A": 33 40 45 50 54 59;
        "Baritone": 35 40 45 50 54 59;
        "Baritone in A": 33 38 43 48 52 57;
        "Seven strings": 35 40 45 50 55 59 64;
        "Seven strings, half a tone down": 34 39 44 49 54 58 63;
        "Seven strings, drop A": 33 40 45 50 55 59 64;
        "Eight strings": 30 35 40 45 50 55 59 64;
        "Eight strings, drop E": 28 35 40 45 50 55 59 64;
        "All fourths": 40 45 50 55 60 65;
        "Nashville": 52 57 62 67 59 64;
    }
    "Bass" {
        "Standard": 28 33 38 43;
        "Drop D": 26 33 38 43;
        "Half a tone down": 27 32 37 42;
        "Drop C": 24 31 36 41;
        "Two tones down": 24 29 34 39;
        "Five strings": 23 28 33 38 43;
        "Six strings": 23 28 33 38 43 48;
        "Solo": 30 35 40 45;
        "In fifths": 24 31 38 45;
    }
    "Fiddles" {
        "Violin": 55 62 69 76;
        "Violin, cross-tuned A": 57 64 69 76;
        "Viola": 48 55 62 69;
        "Cello": 36 43 50 57;
        "Cello, down to B flat": 34 43 50 57;
        "Erhu": 62 69;
        "Hardanger": 57 62 69 76;
        "Nyckelharpa": 48 55 60 69;
    }
    "Banjo, Mandolin and Ukulele" {
        "Banjo, open G": 67 50 55 59 62;
        "Banjo, double C": 67 48 55 60 62;
        "Banjo, sawmill": 67 50 55 60 62;
        "Tenor banjo": 48 55 62 69;
        "Mandolin": 55 62 69 76;
        "Octave mandolin": 43 50 57 64;
        "Irish bouzouki": 43 50 57 62;
        "Greek bouzouki": 48 53 57 62;
        "Ukulele": 67 60 64 69;
        "Ukulele, low G": 55 60 64 69;
        "Baritone ukulele": 50 55 59 64;
        "Balalaika": 64 64 69;
    }
    "Lutes" {
        "Renaissance lute": 43 48 53 57 62 67;
        "Baroque lute": 33 38 41 45 50 53;
        "Arabic oud": 36 41 45 50 55 60;
        "Turkish oud": 37 42 47 52 57 62;
        "Pipa": 45 50 52 57;
        "Shamisen, honchoshi": 48 53 60;
        "Shamisen, niagari": 48 55 60;
        "Shamisen, sansagari": 48 53 58;
    }
    "Sitar and Tanpura" {
        "Sitar": 50 48 43 36;
        "Tanpura on C, fifth": 43 48 48 36;
        "Tanpura on C, fourth": 41 48 48 36;
        "Tanpura on C, seventh": 47 48 48 36;
        "Tanpura on G, fifth": 50 55 55 43;
    }
};

impl Tuning {
    /// What it sets: all twelve, the ones there are not to nothing.
    pub fn params(&self) -> impl Iterator<Item = (u32, f32)> + '_ {
        (0..NECK_STRINGS).map(|n| {
            let pitch = self.strings.get(n).copied().unwrap_or(0);
            (param::STRING + n as u32, f32::from(pitch))
        })
    }

    /// The one the strings stand at, if it is one of these.
    pub fn of(strings: &[f32]) -> Option<&'static Tuning> {
        TUNINGS.iter().find(|t| {
            t.strings.len() == strings.len()
                && t.strings
                    .iter()
                    .zip(strings)
                    .all(|(a, b)| f32::from(*a) == *b)
        })
    }
}
