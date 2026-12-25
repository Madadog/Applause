//! **Ways of playing**, and the words for them.
//!
//! One table, [`WAYS`]. Everything that names a way of playing uses it: the
//! parameter that says how the instrument is played if nothing else is said,
//! the key switches under its range, and what is written on a note. A note
//! may have several words on it, with spaces between: `harmonic bridge`,
//! `slide mute`. The ones it does not know are passed over, and of two that
//! contradict each other the later one counts.
//!
//! What they all add up to is a [`Manner`], and that is all the player sees.

use std::ops::BitOr;

use super::params::{param, Hands, Values};

/// Which kinds of instrument something is for.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Kinds(pub u8);

impl Kinds {
    /// Fingers, picks and plectra.
    pub const PLUCKED: Kinds = Kinds(1);
    pub const BOWED: Kinds = Kinds(2);
    /// Hammers and sticks.
    pub const STRUCK: Kinds = Kinds(4);
    /// Anything with a neck, where a string is stopped at more than one pitch.
    pub const NECK: Kinds = Kinds(8);
    pub const ALL: Kinds = Kinds(15);
    /// A neck with a pickup under its strings, and somebody who plucks them:
    /// what an amplifier is for. Only for an instrument that is all of it.
    pub const ELECTRIC: Kinds = Kinds(16);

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

/// What the string is set going with.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Tool {
    #[default]
    Finger,
    Nail,
    Pick,
    Quill,
    Thumb,
    Hammer,
    Tangent,
    Bow,
    Magnet,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Place {
    #[default]
    Usual,
    /// Near the bridge: thin and bright.
    Bridge,
    /// Over the neck: round.
    Neck,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Mute {
    #[default]
    Open,
    /// The side of the hand on the strings by the bridge, or a mute on it.
    Palm,
    /// No note at all, only the knock.
    Dead,
    /// The hand hardly touches them.
    Half,
    /// Pressed down hard by the bridge, and struck into: more thump than note.
    Chug,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Node {
    #[default]
    None,
    Harmonic,
    /// The thumb brushes the string as the pick leaves it.
    Pinch,
}

/// What else the right hand does to it.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Blow {
    #[default]
    None,
    Slap,
    Pop,
    /// Pulled so hard that it slaps against the fingerboard: Bartók's.
    Snap,
    /// A finger of the right hand hammers it on.
    Tap,
    /// Not struck: the edge of the pick goes down the windings.
    Scrape,
}

/// How the left hand gets to the note.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Left {
    #[default]
    Usual,
    Hammer,
    Pull,
    Slide,
    /// From a whole tone below.
    Bend,
    /// Bent before it is struck, and let down to the note.
    Release,
    /// On two strings, and the lower of them is bent up to the other.
    Unison,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Again {
    #[default]
    Once,
    Tremolo,
    Trill,
    /// A chord one string after another.
    Roll,
    /// A chord with the backs of all the nails.
    Rasgueado,
    /// One stroke over the strings, each of them stopped as the next one sounds.
    Sweep,
}

/// How a finger shakes the string, if not as it usually does.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Shake {
    #[default]
    Usual,
    /// Slow and more than half a tone.
    Wide,
    /// Quick and hardly more than a colour.
    Narrow,
}

/// What the bar at the bridge does to the strings.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Bar {
    #[default]
    None,
    /// Down as far as it goes, as long as the note lasts.
    Dive,
    /// Down and back.
    Dip,
    /// Struck with it down, and let up into the note.
    Scoop,
    /// Flicked, and it shakes by itself until it is still.
    Flutter,
}

/// What is played with one key besides its own note.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum More {
    /// Whatever the instrument does.
    #[default]
    Usual,
    Nothing,
    Fifth,
    Power,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Stroke {
    /// As long as the note.
    #[default]
    Long,
    Martele,
    Spiccato,
    Staccato,
    Flautando,
    /// With the stick of the bow.
    Wood,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Length {
    #[default]
    Usual,
    Ring,
    Short,
}

/// One note's way of being played.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Manner {
    /// Something other than what the instrument is played with.
    pub tool: Option<Tool>,
    pub place: Place,
    /// Down, or up; whichever comes next if it is not said.
    pub down: Option<bool>,
    pub mute: Mute,
    pub node: Node,
    pub blow: Blow,
    pub left: Left,
    pub again: Again,
    pub stroke: Stroke,
    pub length: Length,
    /// Harder than it was played, or softer.
    pub accent: bool,
    pub soft: bool,
    /// With vibrato, or without, whatever is usual.
    pub vibrato: Option<bool>,
    pub shake: Shake,
    pub bar: Bar,
    pub more: More,
    /// Muted strings are struck on the way to it.
    pub rake: bool,
    /// The finger lets go of it downwards.
    pub fall: bool,
    /// The amplifier takes it over.
    pub howl: bool,
    /// The string does not outlive the note: it breaks.
    pub breaks: bool,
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

const P: Kinds = Kinds::PLUCKED;
const B: Kinds = Kinds::BOWED;
const N: Kinds = Kinds::NECK;
const PB: Kinds = Kinds(1 | 2);
const PS: Kinds = Kinds(1 | 4);
const ALL: Kinds = Kinds::ALL;
const K: Kinds = Kinds::ELECTRIC;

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
    "open", "As the instrument is usually played", ALL, true, ["arco", "normal", "ordinary", "ord"],
        |m| *m = Manner { down: m.down, ..Manner::default() };
    "mute", "The side of the hand on the strings; a mute on the bridge of a bowed one", PB, true,
        ["palm", "pm", "sordino", "muted"], |m| m.mute = Mute::Palm;
    "dead", "Only the knock, with the string held still", P, true, ["x", "ghost"],
        |m| m.mute = Mute::Dead;
    "harmonic", "A finger resting on a node: the note an octave or more above its string", PB, true,
        ["harm", "flageolet", "artificial"], |m| m.node = Node::Harmonic;
    "pinch", "The thumb touches the string as the pick leaves it, and it squeals", P, true,
        ["squeal"], |m| m.node = Node::Pinch;
    "slap", "Struck with the thumb against the frets", P, true, [], |m| m.blow = Blow::Slap;
    "pop", "Pulled up and let go against the frets", P, true, [], |m| m.blow = Blow::Pop;
    "snap", "Pulled so hard that it hits the fingerboard, and whole afterwards: Bartók's pizzicato", PB, true, ["bartok"], |m| {
        m.blow = Blow::Snap;
        pizz(m);
    };
    "tap", "Hammered on by a finger of the right hand, without plucking", N, true, [],
        |m| m.blow = Blow::Tap;
    "pizz", "Plucked with the finger", B, true, ["pizzicato"], pizz;
    "slide", "Slid into from the note before, or from below", N, true, ["gliss", "glissando", "portamento"],
        |m| m.left = Left::Slide;
    "hammer", "A finger comes down on the string that is sounding", N, true, ["hammer-on", "ho", "legato"],
        |m| m.left = Left::Hammer;
    "pull", "A finger leaves the string and plucks it going", N, true, ["pull-off", "po"],
        |m| m.left = Left::Pull;
    "bend", "Pushed up to the note from a whole tone below", N, true, [], |m| m.left = Left::Bend;
    "trill", "Back and forth with the note above", N, true, ["tr"], |m| m.again = Again::Trill;
    "tremolo", "Over and over, as fast as the hand goes", ALL, true, ["trem"],
        |m| m.again = Again::Tremolo;
    "roll", "A chord one string after another", PS, true, ["arpeggio"], |m| m.again = Again::Roll;
    "rasgueado", "A chord with the backs of the nails, one after another", P, true, ["rasg"],
        |m| m.again = Again::Rasgueado;
    "up", "An upstroke; an up-bow", PB, false, [], |m| m.down = Some(false);
    "down", "A downstroke; a down-bow", PB, false, [], |m| m.down = Some(true);
    "bridge", "Close to the bridge: thin and bright", ALL, true, ["ponticello", "pont"],
        |m| m.place = Place::Bridge;
    "neck", "Over the neck: round and soft", ALL, true, ["tasto"], |m| m.place = Place::Neck;
    "finger", "With the flesh of the finger", P, false, ["flesh"], |m| m.tool = Some(Tool::Finger);
    "nail", "With the nail", P, false, [], |m| m.tool = Some(Tool::Nail);
    "pick", "With a pick", P, false, ["plectrum"], |m| m.tool = Some(Tool::Pick);
    "thumb", "With the side of the thumb", P, false, [], |m| m.tool = Some(Tool::Thumb);
    "martele", "Bitten, then hardly any bow", B, true, ["martellato", "hammered"],
        |m| m.stroke = Stroke::Martele;
    "spiccato", "The bow bounces off", B, true, ["spicc"], |m| m.stroke = Stroke::Spiccato;
    "staccato", "Short, and stopped", B, true, ["stacc"], |m| m.stroke = Stroke::Staccato;
    "flautando", "Light and fast over the fingerboard, like a flute", B, true, ["flute"],
        |m| m.stroke = Stroke::Flautando;
    "wood", "Struck with the stick of the bow", B, true, ["legno"], |m| m.stroke = Stroke::Wood;
    "ring", "Left to ring when the note ends", ALL, true, ["let", "lv"], |m| m.length = Length::Ring;
    "short", "Stopped as soon as it is played", ALL, true, ["secco", "choke"],
        |m| m.length = Length::Short;
    "accent", "Harder than the rest", ALL, false, [">"], |m| m.accent = true;
    "soft", "Softer than the rest; a piano's left pedal", ALL, false, ["una"], |m| m.soft = true;
    "vibrato", "With vibrato", N, false, ["vib"], |m| m.vibrato = Some(true);
    "straight", "Without vibrato", N, false, ["senza"], |m| m.vibrato = Some(false);
    "chug", "Pressed down hard by the bridge and struck into: more thump than note", K, true, [],
        |m| m.mute = Mute::Chug;
    "half", "The hand hardly touches the strings", K, true, [], |m| m.mute = Mute::Half;
    "scrape", "The edge of the pick down the windings, as long as the note", K, true, [],
        |m| m.blow = Blow::Scrape;
    "dive", "The bar is pushed down as long as the note lasts", K, true, ["divebomb"],
        |m| m.bar = Bar::Dive;
    "power", "With its fifth and its octave", K, true, ["fifths"], |m| m.more = More::Power;
    "feedback", "The amplifier takes it over, and it goes up into a harmonic", K, true, ["howl"],
        |m| m.howl = true;
    "rake", "Muted strings struck on the way to it", K, true, [], |m| m.rake = true;
    "sweep", "One stroke over the strings, each stopped as the next one sounds", K, true, [],
        |m| m.again = Again::Sweep;
    "unison", "On two strings, the lower one bent up to the other", K, true, [],
        |m| m.left = Left::Unison;
    "release", "Bent before it is struck, then let down to the note", N, true, ["prebend"],
        |m| m.left = Left::Release;
    "dip", "The bar down and back", K, true, [], |m| m.bar = Bar::Dip;
    "scoop", "Struck with the bar down, and let up into the note", K, true, [],
        |m| m.bar = Bar::Scoop;
    "flutter", "The bar flicked, and left to shake", K, true, ["gargle"], |m| m.bar = Bar::Flutter;
    "fall", "The finger slides off down the neck at the end", N, true, ["falls"], |m| m.fall = true;
    "wide", "Vibrato that is slow and deep", N, false, [], |m| m.shake = Shake::Wide;
    "narrow", "Vibrato that is quick and shallow", N, false, [], |m| m.shake = Shake::Narrow;
    "fifth", "With its fifth", K, false, [], |m| m.more = More::Fifth;
    "single", "The note by itself, where one key would give more", K, false, ["solo"],
        |m| m.more = More::Nothing;
    "break", "The string itself breaks: a crack, the note falls away, the loose end flaps. Bartók's is snap", ALL,
        true,
        ["breaks", "broken", "burst"], |m| m.breaks = true;
};

fn pizz(m: &mut Manner) {
    if !matches!(m.tool, Some(Tool::Nail | Tool::Pick | Tool::Thumb)) {
        m.tool = Some(Tool::Finger);
    }
}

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
        let words = mark.split(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '.' | '+'));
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

/// What kind of instrument the parameters make.
pub fn kinds(v: &Values) -> Kinds {
    let with = match v.tool() {
        Tool::Hammer | Tool::Tangent => Kinds::STRUCK,
        Tool::Bow => Kinds::BOWED,
        _ => Kinds::PLUCKED,
    };
    match v.hands() {
        Hands::Neck if with == Kinds::PLUCKED && v.get(param::PICKUP) > 0.5 => {
            with | Kinds::NECK | Kinds::ELECTRIC
        }
        Hands::Neck => with | Kinds::NECK,
        _ => with,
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

/// The ways there are for some kinds of instrument. What needs a neck is only
/// for those that have one.
pub fn ways_of(kinds: Kinds) -> impl Iterator<Item = &'static Way> {
    WAYS.iter().filter(move |w| w.kinds.meets(kinds))
}

/// The key switches: which key, and the way it chooses. They begin at the
/// lowest, go up by semitones and stop short of the instrument's first note.
/// What there is no room for there goes on over its last, where an instrument
/// with a neck has one.
pub fn switches(v: &Values) -> impl Iterator<Item = (u8, usize, &'static Way)> {
    let kinds = kinds(v);
    let from = v.get(param::SWITCH_FROM) as u8;
    let on = v.get(param::SWITCHES) > 0.5;
    let room = v.lowest().saturating_sub(from);
    let over = match kinds.meets(Kinds::ELECTRIC) {
        true => v.highest().saturating_add(1)..128,
        false => 128..128,
    };
    WAYS.iter()
        .enumerate()
        .filter(move |(_, w)| on && w.key && w.kinds.meets(kinds))
        .zip((from..from.saturating_add(room)).chain(over))
        .map(|((n, w), key)| (key, n, w))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mark_is_words_with_spaces_between() {
        let m = Manner::default().with("harmonic  Bridge");
        assert_eq!(m.node, Node::Harmonic);
        assert_eq!(m.place, Place::Bridge);
        assert_eq!(Manner::default().with(""), Manner::default());
        // What it does not know it leaves alone, a syllable among them.
        assert_eq!(Manner::default().with("hel- mute").mute, Mute::Palm);
        // The later of two counts, and `open` takes everything back.
        assert_eq!(Manner::default().with("bridge neck").place, Place::Neck);
        assert_eq!(Manner::default().with("mute trill open"), Manner::default());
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
}
