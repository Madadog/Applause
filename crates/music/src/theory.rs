//! Keys and chords: what they are made of, and what they are called.

use applause_time::MusicalTime;
use serde::{Deserialize, Serialize};

/// A pitch without its octave: 0 = C … 11 = B.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PitchClass(pub u8);

impl PitchClass {
    pub const fn new(semitone: i32) -> Self {
        Self(semitone.rem_euclid(12) as u8)
    }

    pub const fn of(pitch: u8) -> Self {
        Self(pitch % 12)
    }

    pub const fn up(self, semitones: i32) -> Self {
        Self::new(self.0 as i32 + semitones)
    }

    /// Semitones from `from` up to this one, `0..12`.
    pub const fn above(self, from: PitchClass) -> u8 {
        (self.0 as i32 - from.0 as i32).rem_euclid(12) as u8
    }

    pub const fn sharp_name(self) -> &'static str {
        const N: [&str; 12] = [
            "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
        ];
        N[(self.0 % 12) as usize]
    }

    pub const fn flat_name(self) -> &'static str {
        const N: [&str; 12] = [
            "C", "Db", "D", "Eb", "E", "F", "Gb", "G", "Ab", "A", "Bb", "B",
        ];
        N[(self.0 % 12) as usize]
    }

    /// Reads a letter and any number of accidentals off the front of `text`,
    /// and returns what is left.
    pub fn parse_prefix(text: &str) -> Option<(Self, &str)> {
        let mut chars = text.char_indices();
        let base = match chars.next()?.1.to_ascii_uppercase() {
            'C' => 0,
            'D' => 2,
            'E' => 4,
            'F' => 5,
            'G' => 7,
            'A' => 9,
            'B' => 11,
            _ => return None,
        };
        let (mut semis, mut rest) = (base, &text[1..]);
        for (i, c) in chars {
            match c {
                '#' | '♯' => semis += 1,
                'b' | '♭' => semis -= 1,
                _ => break,
            }
            rest = &text[i + c.len_utf8()..];
        }
        Some((Self::new(semis), rest))
    }
}

/// Which seven (or five, or six) notes a key is made of.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Mode {
    Major,
    Minor,
    Dorian,
    Phrygian,
    Lydian,
    Mixolydian,
    Locrian,
    HarmonicMinor,
    MelodicMinor,
    MajorPentatonic,
    MinorPentatonic,
    Blues,
}

impl Mode {
    pub const ALL: [Mode; 12] = [
        Mode::Major,
        Mode::Minor,
        Mode::Dorian,
        Mode::Phrygian,
        Mode::Lydian,
        Mode::Mixolydian,
        Mode::Locrian,
        Mode::HarmonicMinor,
        Mode::MelodicMinor,
        Mode::MajorPentatonic,
        Mode::MinorPentatonic,
        Mode::Blues,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Mode::Major => "major",
            Mode::Minor => "minor",
            Mode::Dorian => "dorian",
            Mode::Phrygian => "phrygian",
            Mode::Lydian => "lydian",
            Mode::Mixolydian => "mixolydian",
            Mode::Locrian => "locrian",
            Mode::HarmonicMinor => "harmonic minor",
            Mode::MelodicMinor => "melodic minor",
            Mode::MajorPentatonic => "major pentatonic",
            Mode::MinorPentatonic => "minor pentatonic",
            Mode::Blues => "blues",
        }
    }

    /// Semitones above the tonic that belong, the tonic first.
    pub const fn steps(self) -> &'static [u8] {
        match self {
            Mode::Major => &[0, 2, 4, 5, 7, 9, 11],
            Mode::Minor => &[0, 2, 3, 5, 7, 8, 10],
            Mode::Dorian => &[0, 2, 3, 5, 7, 9, 10],
            Mode::Phrygian => &[0, 1, 3, 5, 7, 8, 10],
            Mode::Lydian => &[0, 2, 4, 6, 7, 9, 11],
            Mode::Mixolydian => &[0, 2, 4, 5, 7, 9, 10],
            Mode::Locrian => &[0, 1, 3, 5, 6, 8, 10],
            Mode::HarmonicMinor => &[0, 2, 3, 5, 7, 8, 11],
            Mode::MelodicMinor => &[0, 2, 3, 5, 7, 9, 11],
            Mode::MajorPentatonic => &[0, 2, 4, 7, 9],
            Mode::MinorPentatonic => &[0, 3, 5, 7, 10],
            Mode::Blues => &[0, 3, 5, 6, 7, 10],
        }
    }

    /// Whether the third above the tonic is a minor one.
    pub fn is_minor(self) -> bool {
        self.steps().contains(&3) && !self.steps().contains(&4)
    }
}

/// A key: a tonic and a mode.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub struct Key {
    pub tonic: PitchClass,
    pub mode: Mode,
}

impl Key {
    pub const fn new(tonic: PitchClass, mode: Mode) -> Self {
        Self { tonic, mode }
    }

    pub fn contains(self, pitch: PitchClass) -> bool {
        self.mode.steps().contains(&pitch.above(self.tonic))
    }

    /// The `n`th note of the key, the tonic being 0, counting on past the
    /// octave: semitones above the tonic, negative below it.
    pub fn step(self, n: i32) -> i32 {
        let steps = self.mode.steps();
        let len = steps.len() as i32;
        n.div_euclid(len) * 12 + steps[n.rem_euclid(len) as usize] as i32
    }

    /// The position on the circle of fifths of the major key with the same
    /// notes: sharps counted up, flats down, `-6..=6`. What a key signature
    /// shows, and what decides whether a black key is a sharp or a flat.
    pub fn fifths(self) -> i32 {
        let to_major = match self.mode {
            Mode::Major | Mode::MajorPentatonic => 0,
            Mode::Minor
            | Mode::HarmonicMinor
            | Mode::MelodicMinor
            | Mode::MinorPentatonic
            | Mode::Blues => 3,
            Mode::Dorian => -2,
            Mode::Phrygian => -4,
            Mode::Lydian => -5,
            Mode::Mixolydian => 5,
            Mode::Locrian => 1,
        };
        let major = self.tonic.up(to_major);
        let f = (major.0 as i32 * 7).rem_euclid(12);
        if f > 6 {
            f - 12
        } else {
            f
        }
    }

    /// How this key spells a pitch: with flats in a flat key, else sharps.
    pub fn spell(self, pitch: PitchClass) -> &'static str {
        if self.fifths() < 0 {
            pitch.flat_name()
        } else {
            pitch.sharp_name()
        }
    }

    /// "D minor", "Bb major".
    pub fn name(self) -> String {
        format!("{} {}", self.spell(self.tonic), self.mode.name())
    }

    /// Reads a key as a person writes one: "D minor", "Dm", "f# dorian", and a
    /// letter alone for the major.
    pub fn parse(text: &str) -> Option<Key> {
        let (tonic, rest) = PitchClass::parse_prefix(text.trim())?;
        let rest = rest.trim();
        let mode = match rest.to_lowercase().as_str() {
            "" | "maj" => Mode::Major,
            "m" if rest == "M" => Mode::Major,
            "m" | "min" => Mode::Minor,
            name => *Mode::ALL.iter().find(|m| m.name() == name)?,
        };
        Some(Key { tonic, mode })
    }
}

/// What kind of chord, apart from its root.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Quality {
    Major,
    Minor,
    Diminished,
    Augmented,
    Sus2,
    Sus4,
    /// Root and fifth: neither major nor minor.
    Power,
    Dominant7,
    Major7,
    Minor7,
    MinorMajor7,
    HalfDiminished7,
    Diminished7,
    Major6,
    Minor6,
    Dominant9,
    Major9,
    Minor9,
    Add9,
    Dominant7Sus4,
}

impl Quality {
    pub const ALL: [Quality; 20] = [
        Quality::Major,
        Quality::Minor,
        Quality::Diminished,
        Quality::Augmented,
        Quality::Sus2,
        Quality::Sus4,
        Quality::Power,
        Quality::Dominant7,
        Quality::Major7,
        Quality::Minor7,
        Quality::MinorMajor7,
        Quality::HalfDiminished7,
        Quality::Diminished7,
        Quality::Major6,
        Quality::Minor6,
        Quality::Dominant9,
        Quality::Major9,
        Quality::Minor9,
        Quality::Add9,
        Quality::Dominant7Sus4,
    ];

    /// Semitones above the root, the root first. A ninth is 14, not 2: it is
    /// voiced above the chord.
    pub const fn intervals(self) -> &'static [u8] {
        match self {
            Quality::Major => &[0, 4, 7],
            Quality::Minor => &[0, 3, 7],
            Quality::Diminished => &[0, 3, 6],
            Quality::Augmented => &[0, 4, 8],
            Quality::Sus2 => &[0, 2, 7],
            Quality::Sus4 => &[0, 5, 7],
            Quality::Power => &[0, 7],
            Quality::Dominant7 => &[0, 4, 7, 10],
            Quality::Major7 => &[0, 4, 7, 11],
            Quality::Minor7 => &[0, 3, 7, 10],
            Quality::MinorMajor7 => &[0, 3, 7, 11],
            Quality::HalfDiminished7 => &[0, 3, 6, 10],
            Quality::Diminished7 => &[0, 3, 6, 9],
            Quality::Major6 => &[0, 4, 7, 9],
            Quality::Minor6 => &[0, 3, 7, 9],
            Quality::Dominant9 => &[0, 4, 7, 10, 14],
            Quality::Major9 => &[0, 4, 7, 11, 14],
            Quality::Minor9 => &[0, 3, 7, 10, 14],
            Quality::Add9 => &[0, 4, 7, 14],
            Quality::Dominant7Sus4 => &[0, 5, 7, 10],
        }
    }

    /// What follows the root in a chord's name.
    pub const fn suffix(self) -> &'static str {
        match self {
            Quality::Major => "",
            Quality::Minor => "m",
            Quality::Diminished => "dim",
            Quality::Augmented => "aug",
            Quality::Sus2 => "sus2",
            Quality::Sus4 => "sus4",
            Quality::Power => "5",
            Quality::Dominant7 => "7",
            Quality::Major7 => "maj7",
            Quality::Minor7 => "m7",
            Quality::MinorMajor7 => "mMaj7",
            Quality::HalfDiminished7 => "m7b5",
            Quality::Diminished7 => "dim7",
            Quality::Major6 => "6",
            Quality::Minor6 => "m6",
            Quality::Dominant9 => "9",
            Quality::Major9 => "maj9",
            Quality::Minor9 => "m9",
            Quality::Add9 => "add9",
            Quality::Dominant7Sus4 => "7sus4",
        }
    }

    /// Reads a suffix, the usual alternatives included ("min7", "-7", "M7",
    /// "ø", "°").
    pub fn parse(text: &str) -> Option<Quality> {
        Some(match text {
            "" | "maj" | "M" | "major" => Quality::Major,
            "m" | "min" | "-" | "minor" => Quality::Minor,
            "dim" | "°" | "o" => Quality::Diminished,
            "aug" | "+" => Quality::Augmented,
            "sus2" => Quality::Sus2,
            "sus4" | "sus" => Quality::Sus4,
            "5" => Quality::Power,
            "7" | "dom7" => Quality::Dominant7,
            "maj7" | "M7" | "Maj7" | "Δ" | "Δ7" => Quality::Major7,
            "m7" | "min7" | "-7" => Quality::Minor7,
            "mMaj7" | "mM7" | "m(maj7)" | "minmaj7" => Quality::MinorMajor7,
            "m7b5" | "ø" | "ø7" | "min7b5" | "-7b5" => Quality::HalfDiminished7,
            "dim7" | "°7" | "o7" => Quality::Diminished7,
            "6" | "maj6" | "M6" => Quality::Major6,
            "m6" | "min6" | "-6" => Quality::Minor6,
            "9" => Quality::Dominant9,
            "maj9" | "M9" | "Maj9" => Quality::Major9,
            "m9" | "min9" | "-9" => Quality::Minor9,
            "add9" => Quality::Add9,
            "7sus4" | "7sus" => Quality::Dominant7Sus4,
            _ => return None,
        })
    }
}

/// A chord: a root, a quality, and the note at the bottom when that is not
/// the root.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub struct Chord {
    pub root: PitchClass,
    pub quality: Quality,
    pub bass: Option<PitchClass>,
}

impl Chord {
    pub const fn new(root: PitchClass, quality: Quality) -> Self {
        Self {
            root,
            quality,
            bass: None,
        }
    }

    /// The chord's pitch classes, the root first.
    pub fn tones(self) -> impl Iterator<Item = PitchClass> {
        let root = self.root;
        self.quality
            .intervals()
            .iter()
            .map(move |&i| root.up(i as i32))
    }

    pub fn contains(self, pitch: PitchClass) -> bool {
        self.tones().any(|t| t == pitch)
    }

    /// The note the bass plays: the slash note, or the root.
    pub fn lowest(self) -> PitchClass {
        self.bass.unwrap_or(self.root)
    }

    /// "Am7", "D/F#" — spelled as `key` spells its notes, or with sharps.
    pub fn name(self, key: Option<Key>) -> String {
        let mut out = format!("{}{}", self.root_name(key), self.quality.suffix());
        if let Some(bass) = self.bass {
            out.push('/');
            out.push_str(&self.spell(bass, key));
        }
        out
    }

    /// The root, spelled. One the key does not have is a flat when the chord
    /// has a major third: Ab and Bb in C major are borrowed from C minor, and
    /// nobody calls them G# and A#.
    pub fn root_name(self, key: Option<Key>) -> &'static str {
        match key {
            Some(k) if !k.contains(self.root) && self.contains(self.root.up(4)) => {
                self.root.flat_name()
            }
            Some(k) => k.spell(self.root),
            None => self.root.sharp_name(),
        }
    }

    /// How this chord spells a pitch: its own notes by the letters a chord is
    /// counted in (the third of D is F#, in whatever key), any other as the key
    /// does.
    pub fn spell(self, pitch: PitchClass, key: Option<Key>) -> String {
        let above = pitch.above(self.root);
        let other = || {
            key.map_or(pitch.sharp_name(), |k| k.spell(pitch))
                .to_string()
        };
        let Some(i) = (self.quality.intervals().iter()).find(|i| **i % 12 == above) else {
            return other();
        };
        let letters = match i {
            0 => 0,
            2 | 14 => 1,
            3 | 4 => 2,
            5 => 3,
            6..=8 => 4,
            9 if self.quality != Quality::Diminished7 => 5,
            _ => 6,
        };
        const LETTERS: [(char, i32); 7] = [
            ('C', 0),
            ('D', 2),
            ('E', 4),
            ('F', 5),
            ('G', 7),
            ('A', 9),
            ('B', 11),
        ];
        let root = self.root_name(key).chars().next();
        let from = LETTERS
            .iter()
            .position(|(l, _)| Some(*l) == root)
            .unwrap_or(0);
        let (letter, natural) = LETTERS[(from + letters) % 7];
        match (pitch.0 as i32 - natural + 6).rem_euclid(12) - 6 {
            0 => letter.to_string(),
            1 => format!("{letter}#"),
            -1 => format!("{letter}b"),
            // A double sharp is right and helps nobody.
            _ => other(),
        }
    }

    /// The chord these pitches make, sounding together: "what is this?" asked
    /// of a handful of notes.
    ///
    /// Every pitch class has to be accounted for, so the answer is a name for
    /// all of it or none. The lowest note is tried as the root first, which
    /// is how C E G A reads as C6 and A C E G as Am7; a chord whose root is
    /// not at the bottom is a slash chord. A chord may be missing its fifth
    /// (C E Bb is still C7), and of two that fit the one with the fewest
    /// notes left out is taken.
    pub fn of(pitches: &[u8]) -> Option<Chord> {
        let lowest = PitchClass::of(*pitches.iter().min()?);
        let mut heard = 0u16;
        for p in pitches {
            heard |= 1 << (p % 12);
        }
        if heard.count_ones() < 2 {
            return None;
        }
        let mut best: Option<(u32, Chord)> = None;
        // The bottom note first, then the others from the bottom up.
        let mut roots = vec![lowest];
        roots.extend(
            (1..12)
                .map(|i| lowest.up(i))
                .filter(|r| heard & (1 << r.0) != 0),
        );
        for (order, root) in roots.into_iter().enumerate() {
            for quality in Quality::ALL {
                let mut tones = 0u16;
                for i in quality.intervals() {
                    tones |= 1 << root.up(*i as i32).0;
                }
                if heard & !tones != 0 || heard & (1 << root.0) == 0 {
                    continue;
                }
                let fifth = 1u16 << root.up(7).0;
                let left_out = tones & !heard;
                // Only a fifth may be left out, and not of a chord that is
                // little else.
                if left_out & !fifth != 0 || (left_out != 0 && quality.intervals().len() < 4) {
                    continue;
                }
                let cost = left_out.count_ones() * 4 + order.min(1) as u32 * 2;
                if best.is_none_or(|(c, _)| cost < c) {
                    let bass = (root != lowest).then_some(lowest);
                    best = Some((
                        cost,
                        Chord {
                            root,
                            quality,
                            bass,
                        },
                    ));
                }
            }
        }
        best.map(|(_, c)| c)
    }

    /// Reads "Am7", "Bbmaj7", "D/F#".
    pub fn parse(text: &str) -> Option<Chord> {
        let text = text.trim();
        let (root, rest) = PitchClass::parse_prefix(text)?;
        let (quality, bass) = match rest.rsplit_once('/') {
            Some((q, b)) => {
                let (bass, left) = PitchClass::parse_prefix(b)?;
                if !left.is_empty() {
                    return None;
                }
                (q, Some(bass))
            }
            None => (rest, None),
        };
        Some(Chord {
            root,
            quality: Quality::parse(quality)?,
            bass: bass.filter(|b| *b != root),
        })
    }
}

/// A chord and where it holds.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct ChordSpan {
    pub at: MusicalTime,
    pub len: MusicalTime,
    pub chord: Chord,
}

/// A key and where it holds.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct KeySpan {
    pub at: MusicalTime,
    pub len: MusicalTime,
    pub key: Key,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(name: &str, mode: Mode) -> Key {
        Key::new(PitchClass::parse_prefix(name).unwrap().0, mode)
    }

    #[test]
    fn a_chords_name_reads_back_as_the_chord() {
        for root in 0..12 {
            for q in Quality::ALL {
                let c = Chord::new(PitchClass(root), q);
                assert_eq!(Chord::parse(&c.name(None)), Some(c), "{}", c.name(None));
                let slash = Chord {
                    bass: Some(PitchClass(root).up(7)),
                    ..c
                };
                assert_eq!(Chord::parse(&slash.name(None)), Some(slash));
            }
        }
        assert_eq!(Chord::parse("H7"), None);
        assert_eq!(Chord::parse("Cwhat"), None);
        assert_eq!(
            Chord::parse("Bb").unwrap().root,
            PitchClass(10),
            "b is a flat after a letter"
        );
    }

    #[test]
    fn a_handful_of_notes_is_named_as_the_chord_it_makes() {
        let name = |p: &[u8]| Chord::of(p).map(|c| c.name(None));
        assert_eq!(name(&[60, 64, 67]).as_deref(), Some("C"));
        assert_eq!(name(&[57, 60, 64, 67]).as_deref(), Some("Am7"));
        assert_eq!(
            name(&[60, 64, 67, 69]).as_deref(),
            Some("C6"),
            "by its bass"
        );
        assert_eq!(name(&[64, 67, 72]).as_deref(), Some("C/E"), "an inversion");
        assert_eq!(
            name(&[60, 64, 70]).as_deref(),
            Some("C7"),
            "without its fifth"
        );
        assert_eq!(name(&[48, 55, 60, 67]).as_deref(), Some("C5"), "doubled");
        assert_eq!(name(&[62, 65, 69, 72, 76]).as_deref(), Some("Dm9"));
        assert_eq!(name(&[60]), None, "one note is not a chord");
        assert_eq!(name(&[60, 72]), None);
        assert_eq!(name(&[60, 61, 62]), None, "a cluster has no name here");
        assert_eq!(name(&[]), None);
        // Every chord there is a name for is given it back, in every key.
        for root in 0..12u8 {
            for q in Quality::ALL {
                let pitches: Vec<u8> = q.intervals().iter().map(|i| 48 + root + i).collect();
                let got = Chord::of(&pitches).expect("a chord");
                let same: Vec<PitchClass> = got.tones().collect();
                for p in &pitches {
                    assert!(same.contains(&PitchClass::of(*p)), "{q:?} on {root}");
                }
                assert_eq!(
                    got.root,
                    PitchClass(root),
                    "{q:?} on {root}: {}",
                    got.name(None)
                );
            }
        }
    }

    #[test]
    fn a_chord_is_spelled_by_its_own_letters() {
        let name = |c: &str, k| Chord::parse(c).unwrap().name(k);
        let c = Some(key("C", Mode::Major));
        let f = Some(key("F", Mode::Major));
        assert_eq!(name("G#", c), "Ab", "borrowed from the minor");
        assert_eq!(name("G#dim", c), "G#dim", "on the way to A minor");
        assert_eq!(name("D/F#", f), "D/F#", "in a flat key too");
        assert_eq!(name("A#/D", f), "Bb/D");
        let spell = |c: &str, p| Chord::parse(c).unwrap().spell(PitchClass(p), f);
        assert_eq!(spell("E7", 8), "G#");
        assert_eq!(spell("Edim7", 1), "Db");
        assert_eq!(
            spell("F", 8),
            "Ab",
            "not in the chord: as the key spells it"
        );
    }

    #[test]
    fn a_key_signature_counts_sharps_up_and_flats_down() {
        assert_eq!(key("C", Mode::Major).fifths(), 0);
        assert_eq!(key("A", Mode::Minor).fifths(), 0);
        assert_eq!(key("D", Mode::Dorian).fifths(), 0);
        assert_eq!(key("E", Mode::Phrygian).fifths(), 0);
        assert_eq!(key("F", Mode::Lydian).fifths(), 0);
        assert_eq!(key("G", Mode::Mixolydian).fifths(), 0);
        assert_eq!(key("B", Mode::Locrian).fifths(), 0);
        assert_eq!(key("D", Mode::Major).fifths(), 2);
        assert_eq!(key("Eb", Mode::Major).fifths(), -3);
        assert_eq!(key("C", Mode::Minor).fifths(), -3);
    }

    #[test]
    fn a_key_is_read_the_ways_people_write_one() {
        for t in 0..12 {
            for m in Mode::ALL {
                let k = Key::new(PitchClass(t), m);
                assert_eq!(Key::parse(&k.name()), Some(k), "{}", k.name());
            }
        }
        assert_eq!(Key::parse("Dm"), Some(key("D", Mode::Minor)));
        assert_eq!(Key::parse(" f# Dorian "), Some(key("F#", Mode::Dorian)));
        assert_eq!(Key::parse("Bb"), Some(key("Bb", Mode::Major)));
        assert_eq!(Key::parse("D nonsense"), None);
        assert_eq!(Key::parse(""), None);
    }

    #[test]
    fn a_key_spells_its_own_notes() {
        assert_eq!(key("Bb", Mode::Major).name(), "Bb major");
        assert_eq!(key("C", Mode::Minor).spell(PitchClass(3)), "Eb");
        assert_eq!(key("E", Mode::Major).spell(PitchClass(8)), "G#");
    }

    #[test]
    fn steps_run_on_past_the_octave_both_ways() {
        let c = key("C", Mode::Major);
        assert_eq!([0, 2, 4, 7, 9].map(|n| c.step(n)), [0, 4, 7, 12, 16]);
        assert_eq!(c.step(-1), -1);
        assert_eq!(c.step(-7), -12);
    }
}
