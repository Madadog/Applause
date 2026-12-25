//! **Ways of playing**, and the words for them.
//!
//! One table, [`WAYS`], as the strings have one
//! ([`strings::ways`](crate::strings::ways)), and used by the same: the
//! parameter that says how the instrument is played if nothing else is said,
//! the key switches under its range, and what is written on a note. What both
//! can do has one word in both. A note may have several, with spaces between:
//! `cup flutter`, `scoop wide fall`. The ones it does not know are passed over,
//! and of two that contradict each other the later one counts.
//!
//! What they all add up to is a [`Manner`], and that is all the player sees.

use std::ops::BitOr;

use super::bell::{PLUNGER, STOPPED};
use super::params::{param, Values};
use super::parts;
use super::tube::{Blown, Bore};

/// Which kinds of instrument something is for.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Kinds(pub u8);

impl Kinds {
    /// One reed or two.
    pub const REED: Kinds = Kinds(1);
    pub const LIPS: Kinds = Kinds(2);
    /// Flutes, recorders and whistles.
    pub const EDGE: Kinds = Kinds(4);
    /// Something with a bell that a mute or a hand goes into.
    pub const BELL: Kinds = Kinds(8);
    pub const ALL: Kinds = Kinds(15);

    pub fn meets(self, other: Kinds) -> bool {
        self.0 & other.0 != 0
    }
}

impl BitOr for Kinds {
    type Output = Kinds;
    fn bitor(self, other: Kinds) -> Kinds {
        Kinds(self.0 | other.0)
    }
}

/// How a note is begun.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Begin {
    /// With the tongue, unless it goes on from another.
    #[default]
    Usual,
    /// From the note before, which does not stop.
    Slur,
    /// With the tongue, whatever came before.
    Tongue,
    /// With the breath alone.
    Breath,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Length {
    #[default]
    Usual,
    Short,
    /// To its very end, and the next one only just touched.
    Full,
}

/// What there is to hear, if not the note.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Sound {
    #[default]
    Tone,
    /// Breath through the tube.
    Air,
    /// The tongue pulled off the reed, or struck against the mouthpiece.
    Slap,
    /// The keys or valves clapped shut, with nobody blowing.
    Keys,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Again {
    #[default]
    Once,
    /// Tongued over and over: *tu-ku-tu-ku*.
    Tongued,
    /// The tongue rolls an R.
    Flutter,
    Trill,
    /// To the next partial up and back, with the lips.
    Shake,
}

/// How it gets to the pitch.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Into {
    #[default]
    There,
    /// From a little below.
    Scoop,
    /// Dropped onto from above.
    Plop,
    /// Up through everything on the way.
    Rip,
    /// From wherever the last one was.
    Slide,
    /// Down a semitone or so and back.
    Bend,
}

/// How it leaves it.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Out {
    #[default]
    Stop,
    Fall,
    Doit,
}

/// How loud it is while it lasts.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Swell {
    #[default]
    Even,
    Louder,
    Softer,
    /// Struck, soft at once, and louder again.
    Struck,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Shake {
    #[default]
    Usual,
    Wide,
    Narrow,
}

/// The hand over the bell.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Hand {
    /// Wherever the parameter has it.
    #[default]
    Usual,
    Shut,
    /// Taken away as the note begins.
    Wah,
}

/// One note's way of being played.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Manner {
    pub begin: Begin,
    pub length: Length,
    pub sound: Sound,
    pub again: Again,
    /// A trill of a semitone and not of a tone.
    pub half: bool,
    pub into: Into,
    pub out: Out,
    pub swell: Swell,
    /// Harder than it was played, or softer.
    pub accent: bool,
    pub soft: bool,
    /// Swallowed.
    pub ghost: bool,
    pub vibrato: Option<bool>,
    pub shake: Shake,
    /// Which of [`MUTES`](super::bell::MUTES), if not the one that is in.
    pub mute: Option<usize>,
    pub hand: Hand,
    pub growl: bool,
    /// Somebody sings into it a fifth above.
    pub sing: bool,
    /// Hardly any reed: dark, and half of it breath.
    pub subtone: bool,
    pub breathy: bool,
    /// As if it were blown as hard as it bears.
    pub brassy: bool,
    /// Two notes that do not belong together.
    pub split: bool,
    /// Fingered an octave lower, and blown up to it.
    pub harmonic: bool,
    /// It goes wrong before it goes right.
    pub crack: bool,
}

/// One way of playing.
pub struct Way {
    /// What is written on the note.
    pub word: &'static str,
    /// What it means, for a menu.
    pub says: &'static str,
    /// Which instruments it is for.
    pub kinds: Kinds,
    /// Other ways of writing it.
    also: &'static [&'static str],
    /// Whether there is a key for it.
    key: bool,
    does: fn(&mut Manner),
}

const R: Kinds = Kinds::REED;
const L: Kinds = Kinds::LIPS;
const M: Kinds = Kinds::BELL;
const RL: Kinds = Kinds(1 | 2);
const LE: Kinds = Kinds(2 | 4);
const ALL: Kinds = Kinds(1 | 2 | 4);

macro_rules! ways {
    ($( $word:literal, $says:literal, $kinds:expr, $key:literal, [$($also:literal),*], $does:expr; )*) => {
        &[$(Way {
            word: $word, says: $says, kinds: $kinds, key: $key,
            also: &[$($also),*], does: $does,
        },)*]
    };
}

/// Every way of playing there is. **Permanent order**: the parameter for the
/// usual way is a place in this list. Add at the end.
pub const WAYS: &[Way] = ways! {
    "open", "As the instrument is usually played", ALL, true, ["normal", "ordinary", "ord"],
        |m| *m = Manner::default();
    "legato", "Slurred from the note before, on one breath", ALL, true, ["slur", "slurred"],
        |m| m.begin = Begin::Slur;
    "tongue", "Tongued, even where it would be slurred", ALL, true, ["tongued", "detache"],
        |m| m.begin = Begin::Tongue;
    "staccato", "Short, and stopped with the tongue", ALL, true, ["stacc", "short"],
        |m| m.length = Length::Short;
    "tenuto", "Held for all it is worth, each only just touched with the tongue", ALL, true, ["ten", "portato"],
        |m| { m.length = Length::Full; m.begin = Begin::Tongue };
    "marcato", "Hit, and a little apart from the next", ALL, true, ["marc", "^"],
        |m| { m.accent = true; m.begin = Begin::Tongue; m.swell = Swell::Struck };
    "breath", "Begun with the breath and no tongue: out of nothing", ALL, true, ["niente"],
        |m| m.begin = Begin::Breath;
    "double", "Tongued over and over, as fast as it goes: tu-ku-tu-ku", ALL, true,
        ["tremolo", "trem", "triple"], |m| m.again = Again::Tongued;
    "flutter", "The tongue rolls an R while it sounds", ALL, true, ["frullato", "flz", "flatterzunge"],
        |m| m.again = Again::Flutter;
    "growl", "The player growls into it", RL, true, ["dirty"], |m| m.growl = true;
    "trill", "Back and forth with the tone above", ALL, true, ["tr"], |m| m.again = Again::Trill;
    "half", "A trill, but with the semitone above", ALL, true, ["semitone"],
        |m| { m.again = Again::Trill; m.half = true };
    "shake", "Up to the next note the tube has and back, with the lips", L, true, ["liptrill"],
        |m| m.again = Again::Shake;
    "scoop", "Begun below, and brought up into the note", ALL, true, ["bendup"],
        |m| m.into = Into::Scoop;
    "plop", "Dropped onto from above", ALL, true, ["drop"], |m| m.into = Into::Plop;
    "rip", "Torn upwards into the note, through everything on the way", ALL, true, ["gliss", "run"],
        |m| m.into = Into::Rip;
    "slide", "Slid into from the note before, or from below", ALL, true, ["glissando", "portamento", "smear"],
        |m| { m.into = Into::Slide; m.begin = Begin::Slur };
    "bend", "Let down a semitone and brought back", ALL, true, ["dip"], |m| m.into = Into::Bend;
    "fall", "Falls away at the end", ALL, true, ["falls"], |m| m.out = Out::Fall;
    "doit", "Shoots up at the end", ALL, true, ["lift"], |m| m.out = Out::Doit;
    "swell", "From soft to loud, for as long as the note is", ALL, true, ["crescendo", "cresc"],
        |m| m.swell = Swell::Louder;
    "fade", "From loud to nothing, for as long as the note is", ALL, true, ["diminuendo", "dim", "decresc"],
        |m| m.swell = Swell::Softer;
    "sforzando", "Struck, soft at once, and louder again", ALL, true, ["sfz", "fp", "sfp"],
        |m| { m.swell = Swell::Struck; m.length = Length::Full; m.accent = true };
    "vibrato", "With vibrato", ALL, false, ["vib"], |m| m.vibrato = Some(true);
    "straight", "Without vibrato", ALL, false, ["senza"], |m| m.vibrato = Some(false);
    "wide", "Vibrato that is slow and deep", ALL, false, [], |m| m.shake = Shake::Wide;
    "narrow", "Vibrato that is quick and shallow", ALL, false, [], |m| m.shake = Shake::Narrow;
    "accent", "Harder than the rest", ALL, false, [">"], |m| m.accent = true;
    "soft", "Softer than the rest", ALL, false, ["una"], |m| m.soft = true;
    "ghost", "Swallowed: hardly there", ALL, true, ["dead", "x"], |m| m.ghost = true;
    "air", "Nothing but breath, through the tube", ALL, true, ["wind"], |m| m.sound = Sound::Air;
    "slap", "The tongue torn off the mouthpiece: a pop, and no note after it", ALL, true, ["pizz", "ram"],
        |m| m.sound = Sound::Slap;
    "keys", "Only the keys, clapped shut", ALL, true, ["clicks", "valves"], |m| m.sound = Sound::Keys;
    "breathy", "With more air in it", ALL, true, ["airy"], |m| m.breathy = true;
    "subtone", "Dark and close, half of it breath", R, true, ["echo", "sub"], |m| m.subtone = true;
    "brassy", "Blared, however softly it is played", L, true, ["cuivre", "blare"], |m| m.brassy = true;
    "sing", "The player sings into it, a fifth above", ALL, true, ["voice", "hum"], |m| m.sing = true;
    "split", "Two notes at once that do not belong together", ALL, true, ["multiphonic", "multi"],
        |m| m.split = true;
    "harmonic", "Fingered lower and blown up to it: veiled", LE, true, ["harm", "overblown", "flageolet"],
        |m| m.harmonic = true;
    "crack", "It goes wrong before it goes right: a cracked note, a squeak", ALL, true,
        ["squeak", "cracked", "fluff"], |m| m.crack = true;
    "mute", "A straight mute in the bell", M, true, ["sordino", "muted", "straightmute"],
        |m| m.mute = Some(1);
    "cup", "A cup mute", M, true, [], |m| m.mute = Some(2);
    "harmon", "A Harmon mute with its stem out", M, true, ["wawa"], |m| m.mute = Some(3);
    "bucket", "A bucket over the bell", M, true, ["velvet"], |m| m.mute = Some(5);
    "stopped", "The hand in the bell shuts it: thin and snarling", M, true, ["gestopft", "+"],
        |m| m.mute = Some(STOPPED);
    "plunger", "A plunger held over the bell", M, true, ["closed"],
        |m| { m.mute = Some(PLUNGER); m.hand = Hand::Shut };
    "wah", "A plunger, or the hand on a Harmon, taken away as the note begins", M, true, ["doowah", "wahwah"],
        |m| {
            if m.mute != Some(4) { m.mute = Some(PLUNGER) }
            m.hand = Hand::Wah
        };
    "stem", "A Harmon mute with its stem in, for a hand", M, false, [], |m| m.mute = Some(4);
    "unmuted", "With nothing in the bell", M, false, ["senzasord", "o"], |m| m.mute = Some(0);
};

impl Way {
    /// The one a word is for.
    pub fn named(word: &str) -> Option<&'static Way> {
        WAYS.iter().find(|w| {
            let same = |x: &str| x.eq_ignore_ascii_case(word);
            same(w.word) || w.also.iter().any(|a| same(a))
        })
    }

    pub fn apply(&self, m: &mut Manner) {
        (self.does)(m);
    }
}

impl Manner {
    /// This, with what is written on a note on top. No more than reads: the
    /// audio thread does it.
    pub fn with(mut self, mark: &str) -> Manner {
        let words = mark.split(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '.'));
        for way in words.filter(|w| !w.is_empty()).filter_map(Way::named) {
            way.apply(&mut self);
        }
        self
    }

    /// The way at `number` in [`WAYS`].
    pub fn of(number: usize) -> Manner {
        let mut m = Manner::default();
        if let Some(way) = WAYS.get(number) {
            way.apply(&mut m);
        }
        m
    }
}

/// What kind of instrument the parameters make, and if several different ones
/// play, what kinds those are.
pub fn kinds(v: &Values) -> Kinds {
    let others = match v.get(param::PLAYERS) > 1.0 {
        true => parts::everything(v.get(param::KIND) as usize),
        false => parts::everything(0),
    };
    others.map(kind).fold(kind(v), Kinds::bitor)
}

fn kind(v: &Values) -> Kinds {
    match v.blown() {
        Blown::Reed => Kinds::REED,
        Blown::Lips if v.bore() == Bore::Flared => Kinds::LIPS | Kinds::BELL,
        Blown::Lips => Kinds::LIPS,
        Blown::Edge => Kinds::EDGE,
    }
}

/// The ways of playing there are on the instrument as its parameters stand, in
/// the order of [`WAYS`]: what to offer for a note of it. The parameters may be
/// all of them or only those that have been moved, as a document has them.
pub fn ways_for(params: &[(u32, f64)]) -> impl Iterator<Item = &'static Way> {
    let mut v = Values::default();
    for &(id, x) in params {
        v.set(id, x as f32);
    }
    ways_of(kinds(&v))
}

/// The ways there are for some kinds of instrument.
pub fn ways_of(kinds: Kinds) -> impl Iterator<Item = &'static Way> {
    WAYS.iter().filter(move |w| w.kinds.meets(kinds))
}

/// The key switches: which key, and the way it chooses. They begin at the
/// lowest, go up by semitones and stop short of the instrument's first note.
/// What there is no room for there goes on over its last.
pub fn switches(v: &Values) -> impl Iterator<Item = (u8, usize, &'static Way)> {
    let kinds = kinds(v);
    let from = v.get(param::SWITCH_FROM) as u8;
    let on = v.get(param::SWITCHES) > 0.5;
    let (low, high) = v.range();
    let room = low.saturating_sub(from);
    WAYS.iter()
        .enumerate()
        .filter(move |(_, w)| on && w.key && w.kinds.meets(kinds))
        .zip((from..from.saturating_add(room)).chain(high.saturating_add(1)..128))
        .map(|((n, w), key)| (key, n, w))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mark_is_words_with_spaces_between() {
        let m = Manner::default().with("cup  Flutter");
        assert_eq!(m.mute, Some(2));
        assert_eq!(m.again, Again::Flutter);
        assert_eq!(Manner::default().with(""), Manner::default());
        // What it does not know it leaves alone, a syllable among them.
        assert_eq!(Manner::default().with("hel- mute").mute, Some(1));
        // The later of two counts, and `open` takes everything back.
        assert_eq!(Manner::default().with("mute cup").mute, Some(2));
        assert_eq!(Manner::default().with("cup trill open"), Manner::default());
        // The hand goes over the Harmon that has a stem for it, if it is in.
        assert_eq!(Manner::default().with("stem wah").mute, Some(4));
    }

    #[test]
    fn no_word_means_two_things_and_every_one_does_something() {
        let mut seen: Vec<&str> = Vec::new();
        for way in WAYS {
            for word in std::iter::once(&way.word).chain(way.also) {
                assert!(!seen.contains(word), "{word} twice");
                assert_eq!(*word, word.to_ascii_lowercase());
                seen.push(word);
            }
            assert!(!way.says.is_empty() && way.kinds != Kinds::default());
            let mut m = Manner::default();
            way.apply(&mut m);
            assert_eq!(way.word == "open", m == Manner::default(), "{}", way.word);
        }
    }

    #[test]
    fn a_band_can_do_what_anybody_in_it_can() {
        let named = |name| super::super::instruments::Instrument::named(name).unwrap();
        let of = |name| kinds(&Values::of(&named(name).params()));
        assert_eq!(of("Flute"), Kinds::EDGE);
        assert_eq!(of("Flutes, Three"), Kinds::EDGE);
        assert_eq!(of("Trumpet"), Kinds::LIPS | Kinds::BELL);
        assert_eq!(of("Wind Band"), Kinds::ALL);
        assert_eq!(of("Recorder Consort"), Kinds::EDGE);
    }

    /// What is written for a guitar is played by a trumpet as near as it can.
    #[test]
    fn what_both_can_do_has_one_word_in_the_strings_and_here() {
        for word in [
            "open", "trill", "tremolo", "slide", "bend", "fall", "staccato", "accent", "soft",
            "vibrato", "straight", "wide", "narrow", "mute", "harmonic", "scoop", "flutter",
            "slap", "short", "dead",
        ] {
            assert!(Way::named(word).is_some(), "{word}");
            assert!(crate::strings::Way::named(word).is_some(), "{word}");
        }
    }
}
