//! **Which notes there are to go to**: a key's, less those somebody took out,
//! with those they put in; or the ones that are held.

use applause_plugin::NoteEvent;

/// What is done about each of the twelve notes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Say {
    /// Whatever the scale says.
    #[default]
    Scale,
    /// It is one to go to.
    In,
    /// It is not.
    Out,
    /// What is sung nearest to it is left as it was sung.
    Leave,
}

impl Say {
    pub fn from(value: f32) -> Self {
        match value.round() as i32 {
            1 => Say::In,
            2 => Say::Out,
            3 => Say::Leave,
            _ => Say::Scale,
        }
    }
}

/// The scales, by the semitones over the key that are in them. The first
/// twelve are the ones the song's own key can be in, in its order, after the
/// one with every note.
pub const SCALES: [(&str, &[u8]); 26] = [
    ("Chromatic", &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]),
    ("Major", &[0, 2, 4, 5, 7, 9, 11]),
    ("Minor", &[0, 2, 3, 5, 7, 8, 10]),
    ("Dorian", &[0, 2, 3, 5, 7, 9, 10]),
    ("Phrygian", &[0, 1, 3, 5, 7, 8, 10]),
    ("Lydian", &[0, 2, 4, 6, 7, 9, 11]),
    ("Mixolydian", &[0, 2, 4, 5, 7, 9, 10]),
    ("Locrian", &[0, 1, 3, 5, 6, 8, 10]),
    ("Harmonic minor", &[0, 2, 3, 5, 7, 8, 11]),
    ("Melodic minor", &[0, 2, 3, 5, 7, 9, 11]),
    ("Major pentatonic", &[0, 2, 4, 7, 9]),
    ("Minor pentatonic", &[0, 3, 5, 7, 10]),
    ("Blues", &[0, 3, 5, 6, 7, 10]),
    ("Major blues", &[0, 2, 3, 4, 7, 9]),
    ("Whole tone", &[0, 2, 4, 6, 8, 10]),
    ("Diminished, whole first", &[0, 2, 3, 5, 6, 8, 9, 11]),
    ("Diminished, half first", &[0, 1, 3, 4, 6, 7, 9, 10]),
    ("Phrygian dominant", &[0, 1, 4, 5, 7, 8, 10]),
    ("Double harmonic", &[0, 1, 4, 5, 7, 8, 11]),
    ("Hungarian minor", &[0, 2, 3, 6, 7, 8, 11]),
    ("Hirajoshi", &[0, 2, 3, 7, 8]),
    ("In", &[0, 1, 5, 7, 8]),
    ("Major chord", &[0, 4, 7]),
    ("Minor chord", &[0, 3, 7]),
    ("Fifths", &[0, 7]),
    ("One note", &[0]),
];

/// The notes there are, as a bit for each of the twelve.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Notes {
    pub go: u16,
    /// Notes that are left as they are sung.
    pub leave: u16,
}

impl Notes {
    pub fn new(key: u8, scale: usize, says: &[Say; 12]) -> Self {
        let mut n = Notes { go: 0, leave: 0 };
        for step in SCALES[scale.min(SCALES.len() - 1)].1 {
            n.go |= 1 << ((key + step) % 12);
        }
        for (k, say) in says.iter().enumerate() {
            let bit = 1u16 << k;
            match say {
                Say::Scale => {}
                Say::In => n.go |= bit,
                Say::Out => n.go &= !bit,
                Say::Leave => {
                    n.go |= bit;
                    n.leave |= bit;
                }
            }
        }
        n
    }

    #[inline]
    pub fn has(&self, note: i32) -> bool {
        self.go >> note.rem_euclid(12) & 1 == 1
    }

    #[inline]
    pub fn leaves(&self, note: i32) -> bool {
        self.leave >> note.rem_euclid(12) & 1 == 1
    }

    /// The nearest to `at` (a MIDI note, with a fraction), if there are any.
    pub fn nearest(&self, at: f32) -> Option<i32> {
        if self.go == 0 {
            return None;
        }
        let middle = at.round() as i32;
        let near = (0..=6).flat_map(|d| [middle - d, middle + d]);
        let near = near.filter(|n| self.has(*n));
        near.min_by(|a, b| (*a as f32 - at).abs().total_cmp(&(*b as f32 - at).abs()))
    }

    /// The note `steps` notes up from `note` or down, which need not be one of
    /// them itself.
    pub fn along(&self, note: i32, steps: i32) -> i32 {
        if self.go == 0 {
            return note;
        }
        let way = steps.signum();
        let (mut at, mut left) = (note, steps.abs());
        while left > 0 {
            at += way;
            left -= i32::from(self.has(at));
        }
        at
    }
}

/// The notes that are held, the newest last.
#[derive(Clone, Copy, Debug)]
pub struct Held {
    notes: [u8; Held::MOST],
    many: usize,
    /// Semitones the wheel is off by.
    pub bend: f32,
    /// The pedal is down, and what was let go of since.
    pedal: bool,
    gone: u128,
}

impl Default for Held {
    fn default() -> Self {
        Self {
            notes: [0; Held::MOST],
            many: 0,
            bend: 0.0,
            pedal: false,
            gone: 0,
        }
    }
}

impl Held {
    pub const MOST: usize = 16;

    pub fn notes(&self) -> &[u8] {
        &self.notes[..self.many]
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// What an event does to them.
    pub fn take(&mut self, ev: &NoteEvent) {
        match *ev {
            NoteEvent::On {
                pitch, velocity, ..
            } if velocity > 0.0 => self.on(pitch),
            NoteEvent::On { pitch, .. } | NoteEvent::Off { pitch, .. } => self.off(pitch),
            NoteEvent::PitchBend { value, .. } => self.bend = 2.0 * f32::from(value) / 8_192.0,
            NoteEvent::Cc {
                controller: 64,
                value,
                ..
            } => self.pedal(value >= 64),
            NoteEvent::Cc {
                controller: 120 | 123,
                ..
            } => self.clear(),
            _ => {}
        }
    }

    pub fn on(&mut self, note: u8) {
        self.drop(note);
        self.gone &= !(1 << (note & 127));
        if self.many == Self::MOST {
            // The oldest makes room.
            self.notes.copy_within(1.., 0);
            self.many -= 1;
        }
        self.notes[self.many] = note & 127;
        self.many += 1;
    }

    pub fn off(&mut self, note: u8) {
        match self.pedal {
            true => self.gone |= 1 << (note & 127),
            false => self.drop(note),
        }
    }

    pub fn pedal(&mut self, down: bool) {
        self.pedal = down;
        if !down {
            let gone = std::mem::take(&mut self.gone);
            for note in 0..128u8 {
                if gone >> note & 1 == 1 {
                    self.drop(note);
                }
            }
        }
    }

    fn drop(&mut self, note: u8) {
        if let Some(k) = self.notes().iter().position(|n| *n == note & 127) {
            self.notes.copy_within(k + 1..self.many, k);
            self.many -= 1;
        }
    }

    /// The nearest to `at`: of the notes themselves, or of those notes in any
    /// octave.
    pub fn nearest(&self, at: f32, any_octave: bool) -> Option<i32> {
        let all = self.notes().iter().map(|n| i32::from(*n));
        match any_octave {
            false => all.min_by(|a, b| (*a as f32 - at).abs().total_cmp(&(*b as f32 - at).abs())),
            true => {
                let go = all.fold(0, |go, n| go | 1u16 << n.rem_euclid(12));
                Notes { go, leave: 0 }.nearest(at)
            }
        }
    }

    /// The `k`th from the bottom.
    pub fn from_below(&self, k: usize) -> Option<u8> {
        let mut all = self.notes;
        let all = &mut all[..self.many];
        all.sort_unstable();
        all.get(k).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_has_its_notes_and_what_was_put_in_and_not_what_was_taken_out() {
        let mut says = [Say::Scale; 12];
        let d_major = Notes::new(2, 1, &says);
        for (at, to) in [(60.2, 61), (61.6, 62), (65.4, 66), (63.1, 64), (-0.4, -1)] {
            assert_eq!(d_major.nearest(at), Some(to), "{at}");
        }
        says[0] = Say::In;
        says[1] = Say::Out;
        says[4] = Say::Leave;
        let mine = Notes::new(2, 1, &says);
        assert_eq!(mine.nearest(60.9), Some(60));
        assert!(mine.leaves(64) && !mine.leaves(62));
        assert_eq!(Notes { go: 0, leave: 0 }.nearest(60.0), None);
        assert_eq!(Notes::new(9, 25, &[Say::Scale; 12]).nearest(60.0), Some(57));
    }

    #[test]
    fn a_third_up_is_two_notes_up_whichever_they_are() {
        let c = Notes::new(0, 1, &[Say::Scale; 12]);
        assert_eq!(c.along(60, 2), 64);
        assert_eq!(c.along(62, 2), 65);
        assert_eq!(c.along(60, -2), 57);
        assert_eq!(c.along(60, 7), 72);
        assert_eq!(c.along(61, 1), 62, "from a note that is not one of them");
    }

    #[test]
    fn what_is_held_is_what_was_not_let_go_of() {
        let mut h = Held::default();
        for n in [60, 64, 67] {
            h.on(n);
        }
        h.off(64);
        assert_eq!(h.notes(), [60, 67]);
        assert_eq!(h.nearest(64.0, false), Some(67));
        assert_eq!(h.nearest(49.0, true), Some(48));
        h.pedal(true);
        h.off(60);
        h.on(72);
        assert_eq!(h.notes(), [60, 67, 72]);
        h.pedal(false);
        assert_eq!(h.notes(), [67, 72]);
        assert_eq!(h.from_below(1), Some(72));
        for n in 0..40 {
            h.on(n);
        }
        assert_eq!(h.notes().len(), Held::MOST);
        assert_eq!(h.notes()[Held::MOST - 1], 39);
    }
}
