//! What a bass player and a pianist both need to know about the chords: which
//! one holds now, which comes next, and which notes lead there.
//!
//! [`Backing`] is the question asked of them: a key, some chords, a meter, a
//! length, and which part of the song each bar is. [`Harmony`] is the same
//! chords with the gaps closed, so that there is always an answer.

use crate::grooves::PartKind;
use crate::pattern::Pattern;
use crate::theory::{Chord, ChordSpan, Key, Mode, PitchClass, Quality};
use applause_time::MusicalTime;

/// What to play over. Everything but the key has a sensible resting place: no
/// chords means the key's own chord, and no plan means it is all main.
#[derive(Clone, Debug, PartialEq)]
pub struct Backing {
    pub key: Key,
    /// In any order, gaps allowed. A gap goes on with the chord before it.
    pub chords: Vec<ChordSpan>,
    pub meter: (u8, u8),
    pub len: MusicalTime,
    /// What each stretch of bars is for; bars it does not reach are main.
    pub plan: Vec<(PartKind, u32)>,
    /// Lowest and highest note to use, in place of the preset's own.
    pub range: Option<(u8, u8)>,
    /// Where the drums hit during a break, so the others can hit with them.
    pub hits: Vec<MusicalTime>,
}

impl Backing {
    pub fn new(key: Key, meter: (u8, u8), bars: u32) -> Self {
        Self {
            key,
            chords: vec![],
            meter,
            len: MusicalTime(Pattern::bar(meter).0 * bars.max(1) as i64),
            plan: vec![],
            range: None,
            hits: vec![],
        }
    }

    pub fn with_chords(mut self, chords: Vec<ChordSpan>) -> Self {
        self.chords = chords;
        self
    }

    /// All of it one part: what a preview of "the bridge" asks for.
    pub fn with_part(mut self, part: PartKind) -> Self {
        self.plan = vec![(part, self.bars())];
        self
    }

    pub fn with_plan(mut self, plan: Vec<(PartKind, u32)>) -> Self {
        self.plan = plan;
        self
    }

    pub fn with_range(mut self, low: u8, high: u8) -> Self {
        self.range = Some((low, high));
        self
    }

    pub fn bars(&self) -> u32 {
        let bar = Pattern::bar(self.meter).0.max(1);
        ((self.len.0 + bar - 1) / bar).max(1) as u32
    }

    /// What bar `n` is for.
    pub fn part(&self, n: u32) -> PartKind {
        let mut end = 0;
        for &(kind, bars) in &self.plan {
            end += bars;
            if n < end {
                return kind;
            }
        }
        PartKind::Main
    }
}

/// One chord, from where it starts to where the next one does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Segment {
    pub at: i64,
    pub end: i64,
    pub chord: Chord,
}

/// Chords with no gaps, no overlaps and no changes to the same chord.
#[derive(Clone, Debug, PartialEq)]
pub struct Harmony {
    pub key: Key,
    segments: Vec<Segment>,
}

impl Harmony {
    /// Closes the gaps in `chords` over `0..len`. Before the first chord, and
    /// where there are none at all, it is the key's own.
    pub fn new(key: Key, chords: &[ChordSpan], len: MusicalTime) -> Self {
        let len = len.0.max(1);
        let home = chord_on(key, 0, false);
        let mut given: Vec<(i64, Chord)> = chords
            .iter()
            .filter(|c| c.len.0 > 0 && c.at.0 < len && c.at.0 + c.len.0 > 0)
            .map(|c| (c.at.0.max(0), c.chord))
            .collect();
        given.sort_by_key(|c| c.0);
        if given.first().is_none_or(|c| c.0 > 0) {
            given.insert(0, (0, home));
        }
        let mut segments: Vec<Segment> = Vec::new();
        for (at, chord) in given {
            if let Some(last) = segments.last_mut() {
                if last.chord == chord {
                    continue;
                }
                if last.at == at {
                    last.chord = chord;
                    continue;
                }
                last.end = at;
            }
            segments.push(Segment {
                at,
                end: len,
                chord,
            });
        }
        Self { key, segments }
    }

    pub fn segments(&self) -> &[Segment] {
        &self.segments
    }

    /// Which segment holds at `at`; the ends answer for what is outside.
    pub(crate) fn index_at(&self, at: i64) -> usize {
        self.segments
            .iter()
            .rposition(|s| s.at <= at)
            .unwrap_or_default()
    }

    pub fn chord_at(&self, at: MusicalTime) -> Chord {
        self.segments[self.index_at(at.0)].chord
    }

    /// The same chords at another speed: what half-time and double-time are to
    /// somebody who plays a fixed number of notes to the bar.
    pub(crate) fn scaled(&self, num: i64, den: i64) -> Self {
        let mut out = self.clone();
        for s in &mut out.segments {
            s.at = s.at * num / den;
            s.end = s.end * num / den;
        }
        out
    }
}

/// A mode of seven notes to find chords and passing notes in: the five-note
/// ones borrow the two they leave out.
fn full_mode(mode: Mode) -> Mode {
    match mode {
        Mode::MajorPentatonic => Mode::Major,
        Mode::MinorPentatonic | Mode::Blues => Mode::Minor,
        m => m,
    }
}

/// The key with all seven of its notes.
pub(crate) fn full_key(key: Key) -> Key {
    Key::new(key.tonic, full_mode(key.mode))
}

/// The chord that stands on a degree of the key (0 is the tonic), in thirds
/// from the key's own notes.
pub fn chord_on(key: Key, degree: i32, seventh: bool) -> Chord {
    let key = full_key(key);
    let root = key.step(degree);
    let above = |n: i32| key.step(degree + n) - root;
    let (third, fifth, top) = (above(2), above(4), above(6));
    use Quality::*;
    let quality = match (third, fifth, top) {
        (4, 7, 11) if seventh => Major7,
        (4, 7, _) if seventh => Dominant7,
        (3, 7, 11) if seventh => MinorMajor7,
        (3, 7, _) if seventh => Minor7,
        (3, 6, 9) if seventh => Diminished7,
        (3, 6, _) if seventh => HalfDiminished7,
        (4, 8, _) => Augmented,
        (3, 6, _) => Diminished,
        (3, _, _) => Minor,
        _ => Major,
    };
    Chord::new(key.tonic.up(root), quality)
}

/// Reads a progression in Roman numerals over a key: one chord to the bar,
/// hyphens to share one. `"i VI-VII i"`, `"I7 IV7 V7"`, `"bVII IV I"`.
///
/// The degree is the key's own (VI in a minor key is its sixth note); capitals
/// are major and small letters minor; what follows is the chord's suffix as
/// [`Quality::parse`] reads it. `None` if any of it is not a chord.
pub fn parse_numerals(text: &str, key: Key, meter: (u8, u8)) -> Option<Vec<ChordSpan>> {
    let bar = Pattern::bar(meter).0;
    let mut out = Vec::new();
    for (n, word) in text.split_whitespace().enumerate() {
        let shared: Vec<&str> = word.split('-').collect();
        let len = bar / shared.len() as i64;
        for (i, numeral) in shared.into_iter().enumerate() {
            out.push(ChordSpan {
                at: MusicalTime(n as i64 * bar + i as i64 * len),
                len: MusicalTime(len),
                chord: numeral_chord(numeral, key)?,
            });
        }
    }
    (!out.is_empty()).then_some(out)
}

fn numeral_chord(text: &str, key: Key) -> Option<Chord> {
    let (shift, rest) = match text.as_bytes().first()? {
        b'b' => (-1, &text[1..]),
        b'#' => (1, &text[1..]),
        _ => (0, text),
    };
    let end = rest
        .find(|c: char| !matches!(c, 'I' | 'V' | 'i' | 'v'))
        .unwrap_or(rest.len());
    let (numeral, suffix) = rest.split_at(end);
    const DEGREES: [&str; 7] = ["I", "II", "III", "IV", "V", "VI", "VII"];
    let degree = DEGREES
        .iter()
        .position(|d| d.eq_ignore_ascii_case(numeral))?;
    let small = numeral.starts_with(|c: char| c.is_lowercase());
    let quality = match (small, suffix) {
        (true, "") => Quality::Minor,
        (true, "7") => Quality::Minor7,
        (true, "9") => Quality::Minor9,
        (true, "6") => Quality::Minor6,
        (_, s) => Quality::parse(s)?,
    };
    let root = full_key(key).step(degree as i32) + shift;
    Some(Chord::new(key.tonic.up(root), quality))
}

/// A well-known set of changes, for hearing a preset over something.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Progression {
    /// Stable.
    pub id: &'static str,
    pub name: &'static str,
    /// Whether it belongs to a minor key.
    pub minor: bool,
    /// See [`parse_numerals`].
    pub numerals: &'static str,
}

const fn changes(
    id: &'static str,
    name: &'static str,
    minor: bool,
    numerals: &'static str,
) -> Progression {
    Progression {
        id,
        name,
        minor,
        numerals,
    }
}

/// The changes every player knows.
pub const PROGRESSIONS: &[Progression] = &[
    changes("one-chord", "One chord", false, "I"),
    changes("one-chord-minor", "One minor chord", true, "i"),
    changes("pop", "I V vi IV", false, "I V vi IV"),
    changes("fifties", "I vi IV V", false, "I vi IV V"),
    changes("three-chord", "Three chords", false, "I IV V I"),
    changes("folk", "I IV I V", false, "I IV I V"),
    changes("mixolydian", "I bVII IV I", false, "I bVII IV I"),
    changes(
        "blues",
        "Twelve-bar blues",
        false,
        "I7 I7 I7 I7 IV7 IV7 I7 I7 V7 IV7 I7 V7",
    ),
    changes(
        "minor-blues",
        "Minor blues",
        true,
        "i7 i7 i7 i7 iv7 iv7 i7 i7 VI7 V7 i7 V7",
    ),
    changes("two-five", "ii V I", false, "ii7 V7 Imaj7 Imaj7"),
    changes("minor-two-five", "Minor ii V i", true, "iim7b5 V7 i7 i7"),
    changes(
        "turnaround",
        "Turnaround",
        false,
        "Imaj7-vi7 ii7-V7 Imaj7-vi7 ii7-V7",
    ),
    changes("bossa", "Bossa", false, "Imaj7 II7 ii7 V7"),
    changes("minor-pop", "i VI III VII", true, "i VI III VII"),
    changes("andalusian", "Andalusian", true, "i VII VI V"),
    changes("minor-vamp", "Minor vamp", true, "i7 iv7"),
    changes("dorian-vamp", "Dorian vamp", true, "i7 IV7"),
    changes("salsa", "Salsa", true, "i iv V7 iv"),
    changes("soul", "Soul", false, "Imaj7 iii7 vi7 ii7-V7"),
    changes("gospel", "Gospel", false, "I I7 IV iv I-vi II7-V7 I V7"),
    changes("epic", "Epic", true, "i i VI VII"),
    changes("house", "House", true, "i9 i9 VImaj7 v7"),
    changes("doom", "Doom", true, "i5 i5 bII5 i5"),
    changes("punk", "Punk", false, "I5 V5 IV5 V5"),
];

impl Progression {
    /// How many bars it is, once through.
    pub fn bars(&self, key: Key, meter: (u8, u8)) -> u32 {
        let bar = Pattern::bar(meter).0.max(1);
        let once = parse_numerals(self.numerals, key, meter).unwrap_or_default();
        once.last()
            .map_or(1, |c| ((c.at.0 + c.len.0 + bar - 1) / bar) as u32)
    }

    /// The chords over `bars` bars of a key, going round as often as it takes.
    pub fn over(&self, key: Key, meter: (u8, u8), bars: u32) -> Vec<ChordSpan> {
        let Some(once) = parse_numerals(self.numerals, key, meter) else {
            return vec![];
        };
        let bar = Pattern::bar(meter).0;
        let long = once.last().map_or(bar, |c| c.at.0 + c.len.0);
        let len = bar * bars as i64;
        (0..)
            .flat_map(|n| {
                once.iter().map(move |c| ChordSpan {
                    at: MusicalTime(c.at.0 + n * long),
                    ..*c
                })
            })
            .take_while(|c| c.at.0 < len)
            .collect()
    }
}

/// The progression with this id.
pub fn progression(id: &str) -> Option<&'static Progression> {
    PROGRESSIONS.iter().find(|p| p.id == id)
}

/// Semitones from the chord's root up to one of its notes, or to the note the
/// key would put there when the chord does not say.
pub(crate) mod above {
    use super::*;

    fn in_key(key: Key, root: PitchClass, choices: &[i32]) -> i32 {
        let key = full_key(key);
        let found = choices.iter().find(|&&c| key.contains(root.up(c)));
        *found.unwrap_or(&choices[0])
    }

    fn has(chord: Chord, choices: &[u8]) -> Option<i32> {
        let found = chord
            .quality
            .intervals()
            .iter()
            .find(|i| choices.contains(i));
        found.map(|i| *i as i32)
    }

    /// The third, or what is there instead of one.
    pub(crate) fn third(chord: Chord, key: Key) -> i32 {
        has(chord, &[3, 4])
            .or(has(chord, &[5, 2]))
            .unwrap_or_else(|| in_key(key, chord.root, &[4, 3]))
    }

    pub(crate) fn fifth(chord: Chord) -> i32 {
        has(chord, &[6, 7, 8]).unwrap_or(7)
    }

    pub(crate) fn seventh(chord: Chord, key: Key) -> i32 {
        // Over a plain major chord the flat one is what a riff wants, unless
        // the key is sure of the other.
        has(chord, &[10, 11, 9]).unwrap_or_else(|| in_key(key, chord.root, &[10, 11]))
    }

    pub(crate) fn sixth(chord: Chord, key: Key) -> i32 {
        match chord.quality {
            Quality::Diminished7 => 9,
            _ if third(chord, key) == 4 => 9,
            _ => in_key(key, chord.root, &[9, 8]),
        }
    }

    pub(crate) fn second(chord: Chord, key: Key) -> i32 {
        in_key(key, chord.root, &[2, 1])
    }

    pub(crate) fn fourth(chord: Chord, key: Key) -> i32 {
        in_key(key, chord.root, &[5, 6])
    }
}

/// Whether a pitch belongs to the chord, its slash note included.
pub(crate) fn fits(chord: Chord, pitch: i32) -> bool {
    let pc = PitchClass::new(pitch);
    chord.contains(pc) || chord.lowest() == pc
}

/// The next note of the key above (`dir` 1) or below (-1) a pitch.
pub(crate) fn neighbour(key: Key, pitch: i32, dir: i32) -> i32 {
    let key = full_key(key);
    (1..=3)
        .map(|n| pitch + n * dir)
        .find(|p| key.contains(PitchClass::new(*p)))
        .unwrap_or(pitch + 2 * dir)
}

/// The pitch of class `pc` nearest to `to`, kept inside `low..=high` if there
/// is one there at all.
pub(crate) fn nearest(pc: PitchClass, to: i32, low: i32, high: i32) -> i32 {
    let first = low + pc.above(PitchClass::new(low)) as i32;
    (0..)
        .map(|n| first + 12 * n)
        .take_while(|p| *p <= high.max(first))
        .min_by_key(|p| (p - to).abs())
        .unwrap_or(first)
}

#[cfg(test)]
mod tests {
    use super::*;

    const C: Key = Key::new(PitchClass(0), Mode::Major);
    const A_MINOR: Key = Key::new(PitchClass(9), Mode::Minor);

    fn span(at: i64, len: i64, name: &str) -> ChordSpan {
        ChordSpan {
            at: MusicalTime(at),
            len: MusicalTime(len),
            chord: Chord::parse(name).unwrap(),
        }
    }

    fn names(spans: &[ChordSpan]) -> Vec<String> {
        spans.iter().map(|c| c.chord.name(None)).collect()
    }

    #[test]
    fn a_key_knows_its_own_chords() {
        let triads: Vec<String> = (0..7).map(|d| chord_on(C, d, false).name(None)).collect();
        assert_eq!(triads, ["C", "Dm", "Em", "F", "G", "Am", "Bdim"]);
        let sevenths: Vec<String> = (0..7).map(|d| chord_on(C, d, true).name(None)).collect();
        assert_eq!(
            sevenths,
            ["Cmaj7", "Dm7", "Em7", "Fmaj7", "G7", "Am7", "Bm7b5"]
        );
        let pentatonic = Key::new(PitchClass(9), Mode::MinorPentatonic);
        assert_eq!(chord_on(pentatonic, 0, false).name(None), "Am");
    }

    #[test]
    fn numerals_are_read_in_the_key() {
        let read = |t, k| names(&parse_numerals(t, k, (4, 4)).unwrap());
        assert_eq!(read("I V vi IV", C), ["C", "G", "Am", "F"]);
        assert_eq!(read("i VI III VII", A_MINOR), ["Am", "F", "C", "G"]);
        assert_eq!(read("ii7 V7 Imaj7", C), ["Dm7", "G7", "Cmaj7"]);
        assert_eq!(read("bVII IV", C), ["A#", "F"]);
        assert_eq!(parse_numerals("I X", C, (4, 4)), None);
        let shared = parse_numerals("I-V vi", C, (4, 4)).unwrap();
        assert_eq!(shared[1].at, MusicalTime(3840));
    }

    #[test]
    fn every_progression_reads_in_every_key() {
        for p in PROGRESSIONS {
            for tonic in 0..12 {
                let mode = if p.minor { Mode::Minor } else { Mode::Major };
                let spans = p.over(Key::new(PitchClass(tonic), mode), (4, 4), 16);
                assert!(!spans.is_empty(), "{}", p.id);
                let end = spans.last().map(|c| c.at.0 + c.len.0).unwrap();
                assert!(end >= 16 * 7680, "{} goes round", p.id);
            }
        }
    }

    #[test]
    fn gaps_are_closed_and_nothing_changes_to_itself() {
        let len = MusicalTime(4 * 7680);
        let h = Harmony::new(
            C,
            &[
                span(7680, 100, "F"),
                span(7680 * 2, 7680, "F"),
                span(7680 * 3, 7680, "G"),
            ],
            len,
        );
        let got: Vec<_> = h
            .segments()
            .iter()
            .map(|s| (s.at / 7680, s.end / 7680, s.chord.name(None)))
            .collect();
        assert_eq!(
            got,
            [
                (0, 1, "C".into()),
                (1, 3, "F".into()),
                (3, 4, "G".to_string())
            ]
        );
        assert_eq!(h.chord_at(MusicalTime(99999999)).name(None), "G");
        assert_eq!(Harmony::new(A_MINOR, &[], len).segments().len(), 1);
    }

    #[test]
    fn the_nearest_note_stays_in_range() {
        assert_eq!(nearest(PitchClass(0), 40, 28, 55), 36);
        assert_eq!(nearest(PitchClass(0), 60, 28, 55), 48);
        assert_eq!(nearest(PitchClass(4), 10, 28, 55), 28);
        assert_eq!(neighbour(C, 60, 1), 62);
        assert_eq!(neighbour(C, 60, -1), 59);
    }
}
