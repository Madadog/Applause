//! **Ways of singing**: what may be written on a note after its syllable, for
//! that note alone.
//!
//! `hel- /soft /scoop` is the syllable "hel-", softly, come at from below. Each
//! begins with a stroke, because a word without one is there to be sung. A
//! number straight after one says how much: `/scoop5`, `/vibrato80`. The later
//! of two that contradict each other counts.
//!
//! What they all add up to is a [`Manner`]. Nothing is allocated: a mark is read
//! on the audio thread too.

/// The sort of register a note is sung in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Folds {
    Falsetto,
    Belt,
}

/// How a note is sung, where that is not as the instrument is set. Nothing said
/// is [`Manner::default`].
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Manner {
    /// Sung on from the note before (true), or begun afresh (false).
    pub joins: Option<bool>,
    /// A breath is drawn before it.
    pub breath_before: bool,
    /// How much of its length it lasts.
    pub lasts: f32,
    /// How many times as long its consonants are.
    pub consonants: f32,
    /// Semitones under the note it begins, and semitones it falls at the end.
    pub scoop: Option<f32>,
    pub fall: Option<f32>,
    /// Seconds from the note before to this one.
    pub glide: Option<f32>,
    /// Semitones of vibrato, there from the beginning.
    pub vibrato: Option<f32>,
    /// Added to what the throat is set to.
    pub breath: f32,
    pub whisper: f32,
    pub rough: f32,
    pub press: f32,
    /// Semitones the mouth is further open.
    pub open: f32,
    pub folds: Option<Folds>,
    /// Decibels.
    pub louder: f32,
    /// Grows while it is held (1), or dies away (-1).
    pub swell: Option<f32>,
}

impl Manner {
    /// Nothing said about it.
    pub const PLAIN: Manner = Manner {
        joins: None,
        breath_before: false,
        lasts: 1.0,
        consonants: 1.0,
        scoop: None,
        fall: None,
        glide: None,
        vibrato: None,
        breath: 0.0,
        whisper: 0.0,
        rough: 0.0,
        press: 0.0,
        open: 0.0,
        folds: None,
        louder: 0.0,
        swell: None,
    };
}

impl Default for Manner {
    fn default() -> Self {
        Self::PLAIN
    }
}

/// One of them.
pub struct Way {
    /// As it is written, with its stroke.
    pub word: &'static str,
    pub says: &'static str,
    /// What the number after it is if there is none, and the least and the most.
    amount: [f32; 3],
    does: fn(&mut Manner, f32),
}

const fn way(
    word: &'static str,
    amount: [f32; 3],
    does: fn(&mut Manner, f32),
    says: &'static str,
) -> Way {
    Way {
        word,
        says,
        amount,
        does,
    }
}

/// For those that a number after them says nothing to.
const PLAIN: [f32; 3] = [100.0, 100.0, 100.0];
/// In percent.
const SHARE: [f32; 3] = [100.0, 0.0, 200.0];

/// All there are, in the order they are listed.
pub static WAYS: &[Way] = &[
    // How it is joined to its neighbours.
    way(
        "/legato",
        PLAIN,
        |m, _| m.joins = Some(true),
        "Sung on from the note before, over a gap or an overlap too",
    ),
    way(
        "/apart",
        PLAIN,
        |m, _| m.joins = Some(false),
        "Begun afresh, with no glide from the note before",
    ),
    way(
        "/breath",
        PLAIN,
        |m, _| {
            m.breath_before = true;
            m.joins = Some(false);
        },
        "A breath is taken before it",
    ),
    way(
        "/short",
        [45.0, 5.0, 100.0],
        |m, by| m.lasts = by / 100.0,
        "Let go early. A number is percent of its length: /short30",
    ),
    way(
        "/crisp",
        PLAIN,
        |m, _| m.consonants = 1.6,
        "Longer consonants",
    ),
    // Pitch.
    way(
        "/scoop",
        [2.0, 0.0, 24.0],
        |m, by| m.scoop = Some(by),
        "Comes up to the note from below. A number is semitones: /scoop5",
    ),
    way(
        "/fall",
        [4.0, 0.0, 24.0],
        |m, by| m.fall = Some(by),
        "Falls off at the end. A number is semitones: /fall7",
    ),
    way(
        "/slide",
        [250.0, 1.0, 2000.0],
        |m, by| m.glide = Some(by / 1000.0),
        "Slides slowly from the note before. A number is thousandths of a second: /slide400",
    ),
    way(
        "/straight",
        PLAIN,
        |m, _| m.vibrato = Some(0.0),
        "No vibrato",
    ),
    way(
        "/vibrato",
        [70.0, 0.0, 300.0],
        |m, by| m.vibrato = Some(by / 100.0),
        "Vibrato from the beginning. A number is hundredths of a semitone: /vibrato120",
    ),
    // Loudness.
    way(
        "/soft",
        SHARE,
        |m, by| {
            m.louder -= 0.07 * by;
            m.press -= 0.0025 * by;
            m.breath += 0.001 * by;
        },
        "Softer, and gentler with it. A number is percent: /soft50",
    ),
    way(
        "/loud",
        SHARE,
        |m, by| {
            m.louder += 0.05 * by;
            m.press += 0.003 * by;
        },
        "Louder, and harder with it. A number is percent: /loud50",
    ),
    way(
        "/swell",
        PLAIN,
        |m, _| m.swell = Some(1.0),
        "Grows while it is held",
    ),
    way(
        "/fade",
        PLAIN,
        |m, _| m.swell = Some(-1.0),
        "Dies away while it is held",
    ),
    // Colour.
    way(
        "/breathy",
        SHARE,
        |m, by| {
            m.breath += 0.006 * by;
            m.press -= 0.002 * by;
        },
        "More air. A number is percent: /breathy50",
    ),
    way(
        "/whisper",
        PLAIN,
        |m, _| m.whisper = 1.0,
        "Nothing but breath",
    ),
    way(
        "/growl",
        SHARE,
        |m, by| {
            m.rough += 0.007 * by;
            m.press += 0.002 * by;
        },
        "Rough. A number is percent: /growl50",
    ),
    way(
        "/belt",
        PLAIN,
        |m, _| {
            m.folds = Some(Folds::Belt);
            m.press += 0.5;
            m.open += 2.0;
            m.louder += 2.0;
        },
        "Pressed and bright, with an open mouth",
    ),
    way(
        "/falsetto",
        PLAIN,
        |m, _| {
            m.folds = Some(Folds::Falsetto);
            m.press -= 0.4;
            m.breath += 0.15;
        },
        "Light and thin",
    ),
];

/// The word without the number after it.
pub fn bare(word: &str) -> &str {
    word.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.')
}

fn find(word: &str) -> Option<&'static Way> {
    let bare = bare(word);
    WAYS.iter().find(|w| w.word.eq_ignore_ascii_case(bare))
}

/// Whether this is one of them, with or without a number.
pub fn is_way(word: &str) -> bool {
    word.starts_with('/') && find(word).is_some()
}

fn between(c: char) -> bool {
    c.is_whitespace() || matches!(c, ',' | ';' | '+')
}

/// A mark in two: what is sung, and the ways of singing after it. One that has
/// none is all the first.
pub fn split(mark: &str) -> (&str, &str) {
    let mut begins = true;
    for (at, c) in mark.char_indices() {
        if c == '/' && begins {
            let word = mark[at..].split(between).next().unwrap_or("");
            if is_way(word) {
                return (mark[..at].trim_end_matches(between), &mark[at..]);
            }
        }
        begins = between(c);
    }
    (mark, "")
}

/// What is sung of a mark, and how.
pub fn read(mark: &str) -> (&str, Manner) {
    let (text, ways) = split(mark);
    let mut m = Manner::default();
    for word in ways.split(between).filter(|w| w.starts_with('/')) {
        let Some(way) = find(word) else { continue };
        let [usual, least, most] = way.amount;
        let by = word[bare(word).len()..].parse().unwrap_or(usual);
        (way.does)(&mut m, by.clamp(least, most));
    }
    (text, m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_sung_is_told_from_how() {
        for (mark, text, ways) in [
            ("hel- /soft /scoop", "hel-", "/soft /scoop"),
            ("[HH AH0] /belt", "[HH AH0]", "/belt"),
            ("/whisper", "", "/whisper"),
            ("la, /soft", "la", "/soft"),
            ("- /fall7", "-", "/fall7"),
            // What is no way of singing is there to be sung, as it always was.
            ("soft", "soft", ""),
            ("and/or", "and/or", ""),
            ("/hello", "/hello", ""),
            ("", "", ""),
        ] {
            assert_eq!(split(mark), (text, ways), "{mark}");
        }
    }

    #[test]
    fn a_number_says_how_much_and_the_last_counts() {
        let of = |mark| read(mark).1;
        assert_eq!(of("la"), Manner::default());
        assert_eq!(of("la /scoop").scoop, Some(2.0));
        assert_eq!(of("la /scoop5").scoop, Some(5.0));
        assert_eq!(of("la /scoop900").scoop, Some(24.0));
        assert_eq!(of("la /Scoop1.5").scoop, Some(1.5));
        assert_eq!(of("la /vibrato /straight").vibrato, Some(0.0));
        assert_eq!(of("la /legato, /apart").joins, Some(false));
        assert_eq!(of("la /soft50").louder, 0.5 * of("la /soft").louder);
        // Something is said about each, and it does something.
        for w in WAYS {
            assert!(!w.says.is_empty() && is_way(w.word));
            assert_ne!(of(w.word), Manner::default(), "{}", w.word);
        }
    }
}
