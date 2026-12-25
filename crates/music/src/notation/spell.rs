//! What a note is called: which line or space it sits on, and what stands in
//! front of it.
//!
//! Names are worked out on the line of fifths (… Bb F C G D A E B F# …), where
//! a key is seven neighbours and everything a key commonly borrows is just
//! outside them.

use crate::theory::{Chord, Key, PitchClass, Quality};

/// A written pitch: a staff step (letters counted up from the C of MIDI note
/// 0, so middle C is 35) and how far its letter is bent.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
pub struct Spelled {
    pub step: i16,
    pub alter: i8,
}

/// The letters in order of fifths from F, as steps above C.
const LETTERS: [i16; 7] = [3, 0, 4, 1, 5, 2, 6];
/// Semitones above C of each step.
const NATURAL: [i32; 7] = [0, 2, 4, 5, 7, 9, 11];

impl Spelled {
    /// `pitch` as the name `fifths` places along the line from C.
    fn on_line(pitch: u8, fifths: i32) -> Self {
        let alter = (fifths + 1).div_euclid(7);
        let letter = LETTERS[(fifths + 1).rem_euclid(7) as usize];
        let natural = pitch as i32 - alter;
        Self {
            step: natural.div_euclid(12) as i16 * 7 + letter,
            alter: alter as i8,
        }
    }

    pub fn letter(self) -> char {
        ['C', 'D', 'E', 'F', 'G', 'A', 'B'][self.step.rem_euclid(7) as usize]
    }

    /// The octave a person says: middle C is C4.
    pub fn octave(self) -> i32 {
        self.step.div_euclid(7) as i32 - 1
    }

    pub fn pitch(self) -> i32 {
        pitch_of(self.step, self.alter)
    }
}

/// The MIDI note of a step bent by `alter`.
pub fn pitch_of(step: i16, alter: i8) -> i32 {
    step.div_euclid(7) as i32 * 12 + NATURAL[step.rem_euclid(7) as usize] + alter as i32
}

/// What a key signature does to a step: +1, 0 or -1.
pub fn signed(step: i16, fifths: i8) -> i8 {
    let order = LETTERS
        .iter()
        .position(|l| *l == step.rem_euclid(7))
        .unwrap_or(0) as i8;
    if fifths > order {
        1
    } else if fifths < 0 && 6 - order < -fifths {
        -1
    } else {
        0
    }
}

/// The note on a step as the signature has it.
pub fn in_key(step: i16, fifths: i8) -> i32 {
    pitch_of(step, signed(step, fifths))
}

/// The same place among the steps, `n` of them away: how a drag up a staff
/// moves a note. It lands on what the key has there.
pub fn step_by(pitch: u8, n: i32, fifths: i8, key: Option<Key>, chord: Option<Chord>) -> u8 {
    let from = spell(pitch, fifths, key, chord, 0);
    let to = from.step as i32 + n;
    in_key(to.clamp(0, 74) as i16, fifths).clamp(0, 127) as u8
}

/// How far along the line of fifths a pitch class is from C, in `lo..lo+12`.
fn place(pc: PitchClass, lo: i32) -> i32 {
    (pc.0 as i32 * 7 - lo).rem_euclid(12) + lo
}

/// Spell a pitch. What the signature has is spelled as it has it; a note
/// outside it by the chord it belongs to, then by where it leads (`lean`: +1
/// up a semitone, -1 down one), then as the key usually borrows it.
pub fn spell(pitch: u8, fifths: i8, key: Option<Key>, chord: Option<Chord>, lean: i8) -> Spelled {
    let f = fifths as i32;
    let pc = PitchClass::of(pitch);
    let sharp = place(pc, f - 1);
    if sharp <= f + 5 {
        return Spelled::on_line(pitch, sharp);
    }
    let flat = sharp - 12;
    let minor = key.is_some_and(|k| k.mode.is_minor());
    let usual = match sharp <= f + if minor { 8 } else { 6 } {
        true => sharp,
        false => flat,
    };
    let by_chord = chord.and_then(|c| {
        let up = c
            .quality
            .intervals()
            .iter()
            .find(|i| **i % 12 == pc.above(c.root))?;
        let along = match up % 12 {
            0 => 0,
            1 => -5,
            2 => 2,
            3 => -3,
            4 => 4,
            5 => -1,
            6 => -6,
            7 => 1,
            8 => 8,
            9 if c.quality == Quality::Diminished7 => -9,
            9 => 3,
            10 => -2,
            _ => 5,
        };
        // The root: as the signature has it, or else a flat if the chord is a
        // major one (Ab and Bb in C), or else what is usual.
        let root = place(c.root, f - 1);
        let major = c.quality.intervals().contains(&4);
        let root = match root <= f + 5 || (!major && root <= f + 8) {
            true => root,
            false => root - 12,
        };
        Some(root + along)
    });
    let lean = match lean {
        1 => Some(sharp),
        -1 => Some(flat),
        _ => None,
    };
    // A double sharp is right and helps nobody.
    [by_chord, lean, Some(usual), Some(sharp), Some(flat)]
        .into_iter()
        .flatten()
        .map(|t| Spelled::on_line(pitch, t))
        .find(|s| s.alter.abs() <= 1)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theory::Chord;

    fn name(s: Spelled) -> String {
        let bend = match s.alter {
            1 => "#",
            -1 => "b",
            2 => "##",
            -2 => "bb",
            _ => "",
        };
        format!("{}{bend}{}", s.letter(), s.octave())
    }

    fn says(pitch: u8, key: &str, chord: &str, lean: i8) -> String {
        let key = Key::parse(key).unwrap();
        name(spell(
            pitch,
            key.fifths() as i8,
            Some(key),
            Chord::parse(chord),
            lean,
        ))
    }

    #[test]
    fn a_note_is_spelled_by_its_key() {
        assert_eq!(says(66, "G major", "", 0), "F#4");
        assert_eq!(says(66, "Db major", "", 0), "Gb4");
        assert_eq!(says(66, "C major", "", 0), "F#4");
        assert_eq!(says(70, "C major", "", 0), "Bb4");
        assert_eq!(says(68, "A minor", "", 0), "G#4");
        assert_eq!(says(71, "C minor", "", 0), "B4");
        assert_eq!(says(60, "C# minor", "", 0), "B#3");
        assert_eq!(says(65, "F# major", "", 0), "E#4");
    }

    #[test]
    fn a_borrowed_note_is_spelled_by_its_chord() {
        assert_eq!(says(68, "C major", "E7", 0), "G#4");
        assert_eq!(says(68, "C major", "Fm", 0), "Ab4");
        assert_eq!(says(66, "C major", "D7", 0), "F#4");
        assert_eq!(says(66, "F major", "Gb", 0), "Gb4");
        assert_eq!(says(61, "C major", "A7", 0), "C#4");
    }

    #[test]
    fn a_passing_note_is_spelled_by_where_it_goes() {
        assert_eq!(says(63, "C major", "C", 1), "D#4");
        assert_eq!(says(63, "C major", "C", -1), "Eb4");
    }

    #[test]
    fn every_pitch_in_every_key_is_spelled_as_itself() {
        for fifths in -6..=6 {
            for pitch in 0..=127u8 {
                for lean in [-1, 0, 1] {
                    let s = spell(pitch, fifths, None, None, lean);
                    assert_eq!(s.pitch(), pitch as i32, "{fifths} {pitch} {s:?}");
                    assert!(s.alter.abs() <= 1);
                }
            }
        }
    }

    #[test]
    fn a_signature_bends_its_letters_in_order() {
        // Two sharps: F and C. Three flats: B, E and A.
        let bent = |f: i8| -> String {
            (35..42)
                .filter(|s| signed(*s, f) != 0)
                .map(|step| Spelled { step, alter: 0 }.letter())
                .collect()
        };
        assert_eq!(bent(2), "CF");
        assert_eq!(bent(-3), "EAB");
        assert_eq!(bent(0), "");
        assert_eq!(bent(7), "CDEFGAB");
    }

    #[test]
    fn a_step_up_the_staff_stays_in_the_key() {
        // Up from E in C major: F, not F#. Up from a blue Eb: F.
        assert_eq!(step_by(64, 1, 0, None, None), 65);
        assert_eq!(step_by(63, 1, 0, None, None), 65);
        assert_eq!(step_by(64, 1, 1, None, None), 66);
        assert_eq!(step_by(60, 7, 0, None, None), 72);
    }
}
