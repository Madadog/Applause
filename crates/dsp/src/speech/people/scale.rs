//! **Keys and scales**: which note is nearest to one that is sung, and which is
//! so many steps away.

pub const KEYS: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];
pub const SCALES: [&str; 9] = [
    "every note",
    "major",
    "minor",
    "harmonic minor",
    "dorian",
    "mixolydian",
    "five notes, major",
    "five notes, minor",
    "blues",
];

/// The notes of each, the lowest bit the first.
const NOTES: [u16; 9] = [
    0b1111_1111_1111,
    0b1010_1011_0101,
    0b0101_1010_1101,
    0b1001_1010_1101,
    0b0110_1010_1101,
    0b0110_1011_0101,
    0b0010_1001_0101,
    0b0100_1010_1001,
    0b0100_1110_1001,
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scale {
    pub key: i32,
    pub notes: u16,
}

impl Scale {
    pub const EVERY: Scale = Scale {
        key: 0,
        notes: NOTES[0],
    };

    pub fn new(key: f32, scale: f32) -> Scale {
        Scale {
            key: key.round().clamp(0.0, 11.0) as i32,
            notes: NOTES[(scale.round().max(0.0) as usize).min(NOTES.len() - 1)],
        }
    }

    pub fn has(&self, note: i32) -> bool {
        self.notes >> (note - self.key).rem_euclid(12) & 1 == 1
    }

    /// The note of it that is nearest to `at`. One that is held already (`was`)
    /// is kept until another is nearer by a tenth of a semitone.
    pub fn nearest(&self, at: f32, was: f32) -> f32 {
        let mut best = (f32::MAX, at);
        let mid = at.round() as i32;
        for note in mid - 6..=mid + 6 {
            if !self.has(note) {
                continue;
            }
            let held = if note as f32 == was { 0.1 } else { 0.0 };
            let far = (at - note as f32).abs() - held;
            if far < best.0 {
                best = (far, note as f32);
            }
        }
        best.1
    }

    /// Semitones from `note` to the one `steps` of the scale away: a third is
    /// two. From a note that is not in it, from the nearest one under it, and as
    /// far out.
    pub fn steps(&self, note: i32, steps: i32) -> i32 {
        let mut from = note;
        while !self.has(from) && from > note - 12 {
            from -= 1;
        }
        let mut at = from;
        for _ in 0..steps.unsigned_abs() {
            at += steps.signum();
            while !self.has(at) && (at - from).abs() < 60 {
                at += steps.signum();
            }
        }
        at - from
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_third_is_the_one_that_is_in_the_key() {
        let c = Scale::new(0.0, 1.0);
        assert_eq!([60, 62, 64, 65].map(|n| c.steps(n, 2)), [4, 3, 3, 4]);
        assert_eq!(c.steps(64, -2), -4);
        assert_eq!(c.steps(60, 7), 12);
        assert_eq!(c.steps(60, 4), 7);
        assert_eq!(c.steps(71, 4), 6);
        let a = Scale::new(9.0, 2.0);
        assert_eq!(a.steps(69, 2), 3);
        for (name, notes) in SCALES.iter().zip(NOTES) {
            assert!(notes & 1 == 1 && notes < 4096, "{name}");
        }
    }

    #[test]
    fn the_nearest_note_lets_go_late() {
        let c = Scale::new(0.0, 1.0);
        assert_eq!(c.nearest(60.4, f32::MAX), 60.0);
        assert_eq!(c.nearest(61.04, 60.0), 60.0);
        assert_eq!(c.nearest(61.04, 62.0), 62.0);
        assert_eq!(c.nearest(61.2, 60.0), 62.0);
    }
}
