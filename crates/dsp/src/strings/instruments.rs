//! **The instruments**: where the parameters stand for each of them.
//!
//! An instrument is the ones that differ from where they rest, and from
//! another instrument's where it is a kind of that one. The numbers are from
//! what has been measured on real ones where that was to be had, named beside
//! them, and otherwise from what they are made of and how long they are.
//!
//! * Stiffness: guitars, Järveläinen and Karjalainen (2006) and Woodhouse
//!   (2004); pianos, Fletcher (1964) and Conklin (1999); tanpura, van Walstijn,
//!   Bridges and Mehes (2016).
//! * Hammers: Chaigne and Askenfelt (1994). Where they strike: Conklin (1996).
//! * How long a piano rings: Cheng, Dixon and Mauch (2015), figure 9; why in two
//!   stages, Weinreich (1977).
//! * Electric guitar: recordings of one, every string and all three positions of
//!   its switch. Its stiffness, how long its partials last, how strong its
//!   magnets are, where its pickups and the hand were, and how unlike one
//!   another its notes are (`examples/string_fit.rs` holds it against them).
//! * Banjo: Stephey and Moore (2008); Woodhouse, Politzer and Mansour (2021).
//!
//! The level of each was measured and not chosen: see [`super::trims`].

use super::params::param as p;
use super::trims::TRIMS;

/// One of them.
pub struct Instrument {
    pub family: &'static str,
    pub name: &'static str,
    /// The instrument it is a kind of.
    like: Option<&'static str>,
    sets: &'static [(u32, f32)],
}

/// The families, in the order they are listed.
pub const FAMILIES: &[&str] = &[
    "Guitars",
    "Heavy Guitars",
    "Basses",
    "Heavy Basses",
    "Bowed",
    "Lutes and Harps",
    "Sitars and Zithers",
    "Keyboards and Hammers",
    "Never Built",
    "Ensembles",
];

impl Instrument {
    /// Every parameter it sets, and how far it is turned up.
    pub fn params(&self) -> Vec<(u32, f32)> {
        let mut out = self.made();
        let n = INSTRUMENTS.iter().position(|i| i.name == self.name);
        if let Some(trim) = n.and_then(|n| TRIMS.get(n)) {
            out.insert(0, (p::VOLUME, *trim));
        }
        out
    }

    fn made(&self) -> Vec<(u32, f32)> {
        let mut out = match self.like.and_then(Instrument::named) {
            Some(other) => other.made(),
            None => Vec::new(),
        };
        for &(id, v) in self.sets {
            match out.iter_mut().find(|(i, _)| *i == id) {
                Some(had) => had.1 = v,
                None => out.push((id, v)),
            }
        }
        out
    }

    pub fn named(name: &str) -> Option<&'static Instrument> {
        INSTRUMENTS.iter().find(|i| i.name == name)
    }
}

/// With what.
const NAIL: f32 = 1.0;
const PICK: f32 = 2.0;
const QUILL: f32 = 3.0;
const THUMB: f32 = 4.0;
const HAMMER: f32 = 5.0;
const TANGENT: f32 = 6.0;
const BOW: f32 = 7.0;
const MAGNET: f32 = 8.0;
/// How notes find strings, besides a neck.
const KEYS: f32 = 1.0;
const ANY: f32 = 2.0;
/// What overlapping notes do, besides ring.
const SLUR: f32 = 1.0;
const LINE: f32 = 2.0;
const FRETLESS: f32 = 1.0;
const SLIDE: f32 = 2.0;
/// Where players sit, besides side by side.
const SIDES: f32 = 1.0;
const DESKS: f32 = 2.0;
/// What an ensemble of several kinds is.
const ORCHESTRA: f32 = 1.0;
const QUARTET: f32 = 2.0;
const MANDOLINS: f32 = 3.0;
const BALALAIKAS: f32 = 4.0;
const S: u32 = p::STRING;
/// Strokes: up only when there is no time to go down again.
const QUICK: f32 = 3.0;
/// The gauge that goes with how it is tuned.
const SUITS: f32 = 6.0;
/// Short low notes are muted, and from a keyboard those that are not held.
const HELD: f32 = 2.0;
/// Amplifiers.
const CRUNCH: f32 = 2.0;
const HOT: f32 = 3.0;
const DEEP: f32 = 4.0;
const TIGHT: f32 = 5.0;
const SINGING: f32 = 6.0;
const LOUD: f32 = 7.0;
const SOLID: f32 = 8.0;
const LOW: f32 = 9.0;
/// Cabinets.
const NEW: f32 = 4.0;
const OLD: f32 = 5.0;
const OPEN: f32 = 6.0;
const SMALL: f32 = 7.0;
const EIGHT: f32 = 8.0;
const FIFTEEN: f32 = 9.0;
/// What is before them.
const DISTORTION: f32 = 1.0;
const FUZZ: f32 = 2.0;
const CHAINSAW: f32 = 4.0;
/// What the wheel does.
const WAH: f32 = 7.0;
const HOWLS: f32 = 8.0;
const SWELLS: f32 = 9.0;
/// Rooms.
const STAGE: f32 = 5.0;
const CONCERT: f32 = 6.0;

macro_rules! instruments {
    ($( $family:literal { $( $name:literal $(like $like:literal)?: $($id:expr => $v:expr),* ; )* } )*) => {
        &[$($(Instrument {
            family: $family,
            name: $name,
            like: instruments!(@ $($like)?),
            sets: &[$(($id, $v as f32)),*],
        },)*)*]
    };
    (@) => { None };
    (@ $like:literal) => { Some($like) };
}

/// Six, four, three strings and so on: the rest of the twelve are off.
pub static INSTRUMENTS: &[Instrument] = instruments! {
    "Guitars" {
        // (What it is before anything is set, so it cannot be set to anything
        // else: a project that never touched it has nothing saved but that.)
        // A top that rings (`body::Smear`), the nail heard on the string and
        // highs that last: a recorded classical guitar has 34 dB less from 2 to
        // 4 kHz than below it while it rings, and this 33 where it was 72; in
        // the first 30 ms it has 26 less from 4 kHz up, and this 34 where it
        // was 50. No fret of it is more than 2.2 dB from its neighbours, where
        // one was 5.3.
        "Nylon Guitar":
            p::TOP => 1, p::HIGHS => 0.8, p::HARD => 70, p::SCRAPE => 55;
        "Nylon, Fingertips" like "Nylon Guitar":
            p::TOOL => 0, p::HARD => 45, p::PLACE => 24, p::SCRAPE => 6;
        // With more nail yet, and newer strings.
        "Nylon, Concert" like "Nylon Guitar":
            p::HARD => 82, p::HIGHS => 1.6;
        // What it was before its top rang: every parameter as it is made.
        "Nylon Guitar, As It Was": ;
        "Steel Guitar":
            p::BODY => 2, p::RING => 6, p::RING_KEY => 50, p::HIGHS => 1.5, p::STIFF => 0.5,
            p::TOOL => PICK, p::PLACE => 17, p::HARD => 70, p::SCRAPE => 55, p::FRETS => 20,
            p::STOPPED => 85, p::SWING => 40, p::SYMPATHY => 25, p::GIVE => 8, p::STRUM => 16,
            p::TOP => 1;
        "Steel Guitar, As It Was":
            p::BODY => 2, p::RING => 6, p::RING_KEY => 50, p::HIGHS => 0.95, p::STIFF => 0.5,
            p::TOOL => PICK, p::PLACE => 17, p::HARD => 48, p::SCRAPE => 25, p::FRETS => 20,
            p::STOPPED => 85, p::SWING => 40, p::SYMPATHY => 25, p::GIVE => 8, p::STRUM => 16;
        "Steel, Fingers" like "Steel Guitar":
            p::TOOL => 0, p::HARD => 60, p::PLACE => 21, p::SCRAPE => 10;
        "Twelve-String" like "Steel Guitar":
            p::STRANDS => 2, p::SPLIT => 5, p::OCTAVES => 4, p::JOIN => 6, p::STRUM => 22,
            p::HARD => 55;
        "Dreadnought, Open G" like "Steel Guitar":
            S => 38, S + 1 => 43, S + 2 => 50, S + 3 => 55, S + 4 => 59, S + 5 => 62,
            p::NECK => SLIDE, p::OVERLAP => SLUR, p::SLUR_TOGETHER => 30, p::SLIDE => 0.16, p::VIBRATO => 18,
            p::VIBRATO_RATE => 5.5, p::HIGHS => 0.8, p::TOOL => THUMB, p::HARD => 72;
        "Electric, Neck Pickup":
            p::BODY => 0, p::PICKUP => 1, p::PICKUP_1 => 24.5, p::PICKUP_2 => 7.3, p::RING => 16,
            p::RING_KEY => 20, p::HIGHS => 2, p::HIGHS_KEY => 170, p::STIFF => 0.2,
            p::STIFF_KEY => -170, p::TOOL => PICK, p::PLACE => 20, p::HARD => 75, p::SCRAPE => 12,
            p::STOPPED => 75, p::SWING => 100, p::SLANT => 32, p::RATTLE => 25, p::HUMAN => 45,
            p::SYMPATHY => 0, p::GIVE => 5, p::MAGNET => 130, p::CABINET => 1, p::TONE => 85,
            p::WIDTH => 25, p::CLATTER => 4;
        "Electric, Bridge Pickup" like "Electric, Neck Pickup":
            p::PICKUP_MIX => 100, p::PLACE => 10;
        "Electric, Both" like "Electric, Neck Pickup":
            p::PICKUP_MIX => 50, p::PLACE => 14;
        "Electric, Fingernail" like "Electric, Bridge Pickup":
            p::TOOL => NAIL, p::PLACE => 6.5, p::HARD => 90, p::SCRAPE => 40, p::RATTLE => 35,
            p::HUMAN => 75;
        "Electric, Warm" like "Electric, Neck Pickup":
            p::PICKUP => 2, p::TONE => 28, p::STIFF => 0.3, p::HIGHS => 0.9, p::TOOL => THUMB,
            p::HARD => 55, p::RING => 5, p::PLACE => 20, p::SCRAPE => 5, p::SLANT => 0;
        "Electric, Driven" like "Electric, Neck Pickup":
            p::PICKUP => 2, p::PICKUP_MIX => 100, p::AMP => CRUNCH, p::DRIVE => 48,
            p::CABINET => OLD, p::PLACE => 10, p::OVERLAP => SLUR, p::SLUR_TOGETHER => 30, p::WIDTH => 0,
            p::DYNAMICS => 45, p::SLANT => 0, p::HARD => 50;
        "Electric, Lead" like "Electric, Driven":
            p::AMP => SINGING, p::DRIVE => 54, p::OVERLAP => LINE, p::SLUR_TOGETHER => 30, p::VIBRATO => 22,
            p::VIBRATO_WAY => 1,
            p::VIBRATO_WAIT => 0.35;
        "Baritone" like "Electric, Both":
            S => 35, S + 1 => 40, S + 2 => 45, S + 3 => 50, S + 4 => 54, S + 5 => 59,
            p::STIFF => 0.25;
        "Lap Steel" like "Electric, Bridge Pickup":
            S => 43, S + 1 => 47, S + 2 => 50, S + 3 => 55, S + 4 => 59, S + 5 => 62,
            p::NECK => SLIDE, p::OVERLAP => LINE, p::SLUR_TOGETHER => 30, p::SLIDE => 0.2, p::VIBRATO => 24,
            p::VIBRATO_RATE => 5.8, p::PICKUP_MIX => 80, p::TOOL => THUMB, p::HARD => 80,
            p::DRIVE => 12, p::FRETS => 36, p::RATTLE => 0;
    }
    "Basses" {
        "Electric Bass, Fingers":
            S => 28, S + 1 => 33, S + 2 => 38, S + 3 => 43, S + 4 => 0, S + 5 => 0,
            p::BODY => 0, p::PICKUP => 4, p::PICKUP_1 => 15, p::PICKUP_2 => 7, p::RING => 6,
            p::RING_KEY => 25, p::HIGHS => 0.5, p::STIFF => 1.2, p::TOOL => 0, p::PLACE => 14,
            p::HARD => 55, p::SCRAPE => 8, p::STOPPED => 85, p::SWING => 20, p::SYMPATHY => 0,
            p::CABINET => 3, p::TONE => 65, p::WIDTH => 0, p::ACTION => 30, p::GIVE => 2,
            p::STRUM => 0, p::CLATTER => 5, p::DYNAMICS => 55;
        "Electric Bass, Pick" like "Electric Bass, Fingers":
            p::TOOL => PICK, p::HARD => 35, p::PLACE => 11, p::TONE => 80, p::HIGHS => 0.7;
        "Slap Bass" like "Electric Bass, Fingers":
            p::WAY => 5, p::HIGHS => 1.1, p::TONE => 92, p::PICKUP_MIX => 45, p::ACTION => 22,
            p::SCRAPE => 14;
        "Fretless Bass" like "Electric Bass, Fingers":
            p::NECK => FRETLESS, p::OVERLAP => LINE, p::SLUR_TOGETHER => 30, p::STOPPED => 45, p::PICKUP_MIX => 75,
            p::VIBRATO => 14, p::VIBRATO_RATE => 5, p::PLACE => 10, p::HIGHS => 0.4,
            p::BUZZ => 22, p::BUZZ_PLACE => 4, p::BUZZ_GAP => 12;
        "Upright Bass":
            S => 28, S + 1 => 33, S + 2 => 38, S + 3 => 43, S + 4 => 0, S + 5 => 0,
            p::BODY => 11, p::RING => 1.6, p::RING_KEY => 45, p::HIGHS => 0.16, p::STIFF => 1.0,
            p::TOOL => 0, p::PLACE => 26, p::HARD => 45, p::SCRAPE => 14, p::NECK => FRETLESS,
            p::STOPPED => 45, p::SWING => 30, p::SYMPATHY => 15, p::STRUM => 0, p::ACTION => 60,
            p::OVERLAP => SLUR, p::SLUR_TOGETHER => 30, p::WIDTH => 15, p::GIVE => 10, p::DYNAMICS => 55, p::CLATTER => 8;
    }
    "Bowed" {
        "Violin":
            S => 55, S + 1 => 62, S + 2 => 69, S + 3 => 76, S + 4 => 0, S + 5 => 0,
            p::BODY => 8, p::TOOL => BOW, p::RING => 1.6, p::RING_KEY => 60, p::HIGHS => 0.16,
            p::STIFF => 0.15, p::PLACE => 11, p::PLACE_KEY => 0, p::NECK => FRETLESS,
            p::FRETS => 36, p::STOPPED => 35, p::SWING => 0, p::SYMPATHY => 20, p::OVERLAP => LINE, p::SLUR_TOGETHER => 30,
            p::VIBRATO => 20, p::VIBRATO_RATE => 5.8, p::WIDTH => 20, p::HARD => 45,
            p::SLIDE => 0.1, p::RELEASE => 0.25, p::STRUM => 0, p::CLATTER => 0;
        "Viola" like "Violin":
            S => 48, S + 1 => 55, S + 2 => 62, S + 3 => 69, p::BODY => 9, p::RING => 1.9,
            p::VIBRATO_RATE => 5.5, p::SWELL => 0.07;
        "Cello" like "Violin":
            S => 36, S + 1 => 43, S + 2 => 50, S + 3 => 57, p::BODY => 10, p::RING => 1.8,
            p::RING_KEY => 70, p::STIFF => 0.15, p::VIBRATO_RATE => 5.2, p::VIBRATO => 18,
            p::SWELL => 0.06, p::PLACE => 8, p::BOW_PRESSURE => 74;
        "Double Bass" like "Violin":
            S => 28, S + 1 => 33, S + 2 => 38, S + 3 => 43, p::BODY => 11, p::RING => 1.5,
            p::RING_KEY => 55, p::STIFF => 0.3, p::STOPPED => 45, p::VIBRATO_RATE => 4.6, p::VIBRATO => 12,
            p::SWELL => 0.07, p::PLACE => 8, p::BOW_PRESSURE => 75;
        "Violin Section" like "Violin":
            p::PLAYERS => 8, p::DIVIDE => 1, p::SEATING => DESKS, p::WIDTH => 85, p::SWELL => 0.1,
            p::LIFT => 0.14, p::SYMPATHY => 0, p::HUMAN => 35;
        "Cello Section" like "Cello":
            p::PLAYERS => 6, p::DIVIDE => 1, p::SEATING => DESKS, p::WIDTH => 75, p::SWELL => 0.12,
            p::LIFT => 0.16, p::SYMPATHY => 0, p::HUMAN => 35;
        "Hardanger Fiddle" like "Violin":
            S => 57, S + 1 => 62, S + 2 => 69, S + 3 => 76, p::EXTRA => 5, p::EXTRA_FROM => 62,
            p::EXTRA_SCALE => 6, p::EXTRA_RING => 5, p::EXTRA_LEVEL => 70, p::VIBRATO => 5,
            p::BOW_PRESSURE => 45;
        "Erhu" like "Violin":
            S => 62, S + 1 => 69, S + 2 => 0, S + 3 => 0, p::BODY => 18, p::VIBRATO => 32,
            p::VIBRATO_RATE => 6, p::SLIDE => 0.16, p::PLACE => 10, p::HIGHS => 0.2,
            p::HAIR => 30, p::SYMPATHY => 0;
        "Hurdy-Gurdy" like "Violin":
            S => 43, S + 1 => 55, S + 2 => 67, S + 3 => 0, p::DRONES => 2, p::VIBRATO => 0,
            p::STOPPED => 70, p::NECK => 0, p::BOW_PRESSURE => 62, p::HAIR => 45, p::BITE => 10,
            p::BUZZ => 35, p::BUZZ_PLACE => 2, p::BUZZ_GAP => 6, p::EXTRA => 6,
            p::EXTRA_FROM => 67, p::EXTRA_SCALE => 3, p::EXTRA_RING => 5, p::EXTRA_LEVEL => 50,
            p::SWELL => 0.04, p::HUMAN => 8, p::DYNAMICS => 30;
    }
    "Lutes and Harps" {
        "Lute":
            S => 43, S + 1 => 48, S + 2 => 53, S + 3 => 57, S + 4 => 62, S + 5 => 67,
            p::BODY => 4, p::RING => 2.0, p::RING_KEY => 55, p::HIGHS => 0.26, p::STIFF => 0.25,
            p::STRANDS => 2, p::SPLIT => 4, p::OCTAVES => 3, p::JOIN => 5, p::TOOL => 0,
            p::HARD => 62, p::PLACE => 14, p::SCRAPE => 8, p::FRETS => 12, p::STOPPED => 70,
            p::SYMPATHY => 25, p::STRUM => 24, p::TOP => 1;
        "Oud":
            S => 36, S + 1 => 41, S + 2 => 45, S + 3 => 50, S + 4 => 55, S + 5 => 60,
            p::BODY => 4, p::BODY_SIZE => 118, p::RING => 1.6, p::RING_KEY => 45,
            p::HIGHS => 0.22, p::STIFF => 0.3, p::STRANDS => 2, p::SPLIT => 4, p::JOIN => 5,
            p::TOOL => PICK, p::HARD => 22, p::PLACE => 16, p::NECK => FRETLESS, p::FRETS => 24,
            p::STOPPED => 50, p::SLIDE => 0.09, p::STRUM => 20, p::SINGLE_BELOW => 38, p::TOP => 1;
        "Bluegrass Banjo":
            S => 67, S + 1 => 50, S + 2 => 55, S + 3 => 59, S + 4 => 62, S + 5 => 0,
            p::BODY => 6, p::RING => 1.5, p::RING_KEY => 60, p::HIGHS => 0.8, p::STIFF => 0.2,
            p::TOOL => PICK, p::HARD => 74, p::PLACE => 11, p::SCRAPE => 20, p::STOPPED => 80,
            p::SWING => 20, p::SYMPATHY => 15, p::STRUM => 12, p::TOP => 1;
        "Mandolin":
            S => 55, S + 1 => 62, S + 2 => 69, S + 3 => 76, S + 4 => 0, S + 5 => 0,
            p::BODY => 5, p::RING => 2.6, p::RING_KEY => 60, p::HIGHS => 0.7, p::STIFF => 0.6,
            p::STRANDS => 2, p::SPLIT => 4, p::JOIN => 8, p::TOOL => PICK, p::HARD => 58,
            p::PLACE => 15, p::SCRAPE => 22, p::SYMPATHY => 15, p::STRUM => 10, p::REPEAT => 13, p::TOP => 1;
        "Bouzouki" like "Mandolin":
            S => 48, S + 1 => 53, S + 2 => 57, S + 3 => 62, p::BODY_SIZE => 135, p::OCTAVES => 2,
            p::RING => 3.4, p::HIGHS => 0.9, p::FRETS => 26;
        "Ukulele":
            S => 67, S + 1 => 60, S + 2 => 64, S + 3 => 69, S + 4 => 0, S + 5 => 0,
            p::BODY => 3, p::RING => 1.5, p::RING_KEY => 60, p::HIGHS => 0.16, p::STIFF => 0.4,
            p::TOOL => 0, p::HARD => 62, p::PLACE => 20, p::STOPPED => 75, p::STRUM => 20,
            p::SCRAPE => 14, p::TOP => 1;
        "Harp":
            p::HANDS => KEYS, p::LOWEST => 23, p::HIGHEST => 104, p::BODY => 12, p::RING => 3.4,
            p::RING_KEY => 65, p::HIGHS => 0.5, p::STIFF => 0.4, p::TOOL => 0, p::HARD => 54,
            p::PLACE => 38, p::SCRAPE => 5, p::RELEASE => 30, p::SYMPATHY => 30, p::WIDTH => 80,
            p::SWING => 35, p::STRUM => 60, p::CLATTER => 0;
        "Kora":
            p::HANDS => KEYS, p::LOWEST => 41, p::HIGHEST => 81, p::BODY => 17, p::RING => 1.8,
            p::RING_KEY => 60, p::HIGHS => 0.3, p::STIFF => 0.5, p::TOOL => 0, p::HARD => 75,
            p::PLACE => 14, p::SCRAPE => 10, p::RELEASE => 30, p::SYMPATHY => 35, p::WIDTH => 60,
            p::CLATTER => 0;
        "Pipa":
            S => 45, S + 1 => 50, S + 2 => 52, S + 3 => 57, S + 4 => 0, S + 5 => 0,
            p::BODY => 4, p::BODY_SIZE => 72, p::RING => 2, p::RING_KEY => 50, p::HIGHS => 0.45,
            p::STIFF => 0.6, p::TOOL => NAIL, p::HARD => 72, p::PLACE => 10, p::SCRAPE => 25,
            p::FRETS => 30, p::REPEAT => 16, p::VIBRATO => 10, p::STRUM => 12, p::BEND_RANGE => 4, p::TOP => 1;
        "Shamisen":
            S => 48, S + 1 => 53, S + 2 => 60, S + 3 => 0, S + 4 => 0, S + 5 => 0,
            p::BODY => 7, p::RING => 0.9, p::RING_KEY => 45, p::HIGHS => 0.2, p::STIFF => 0.5,
            p::TOOL => PICK, p::HARD => 66, p::PLACE => 9, p::SCRAPE => 45, p::NECK => FRETLESS,
            p::FRETS => 24, p::STOPPED => 55, p::BUZZ => 18, p::BUZZ_PLACE => 2.5,
            p::BUZZ_GAP => 9, p::SYMPATHY => 10, p::STRUM => 8, p::TOP => 1;
    }
    "Sitars and Zithers" {
        "Sitar":
            S => 50, S + 1 => 48, S + 2 => 43, S + 3 => 36, S + 4 => 0, S + 5 => 0,
            p::BODY => 16, p::RING => 4.5, p::RING_KEY => 45, p::HIGHS => 1.6, p::STIFF => 0.08,
            p::TOOL => PICK, p::HARD => 45, p::PLACE => 12, p::SCRAPE => 18, p::FRETS => 30,
            p::BUZZ => 45, p::BUZZ_PLACE => 1.5, p::BUZZ_GAP => 2.2, p::EXTRA => 13,
            p::EXTRA_FROM => 48, p::EXTRA_SCALE => 5, p::EXTRA_RING => 6, p::EXTRA_LEVEL => 60,
            p::EXTRA_BUZZ => 25, p::BEND_RANGE => 7, p::OVERLAP => SLUR, p::SLUR_TOGETHER => 30, p::SYMPATHY => 20,
            p::RELEASE => 0.5, p::VIBRATO_WAY => 1;
        "Tanpura":
            S => 43, S + 1 => 48, S + 2 => 48, S + 3 => 36, S + 4 => 0, S + 5 => 0,
            p::BODY => 16, p::BODY_SIZE => 130, p::RING => 9, p::RING_KEY => 25,
            p::HIGHS => 3.0, p::STIFF => 0.19, p::TOOL => 0, p::HARD => 35, p::PLACE => 45,
            p::SCRAPE => 0, p::BUZZ => 60, p::BUZZ_PLACE => 0.8, p::BUZZ_GAP => 0.35,
            p::RELEASE => 30, p::SYMPATHY => 30, p::SWING => 50, p::CLATTER => 0;
        "Koto":
            p::HANDS => KEYS, p::LOWEST => 38, p::HIGHEST => 86, p::BODY => 15, p::RING => 2.6,
            p::RING_KEY => 50, p::HIGHS => 0.6, p::STIFF => 0.5, p::TOOL => QUILL,
            p::HARD => 25, p::PLACE => 7, p::SCRAPE => 22, p::RELEASE => 30, p::SYMPATHY => 20,
            p::BEND_RANGE => 3, p::WIDTH => 60, p::CLATTER => 0;
        "Guzheng" like "Koto":
            p::RING => 4.5, p::HIGHS => 0.9, p::TOOL => NAIL, p::HARD => 70, p::PLACE => 9,
            p::LOWEST => 38, p::HIGHEST => 86, p::SYMPATHY => 35, p::REPEAT => 13, p::STIFF => 0.3;
    }
    "Keyboards and Hammers" {
        // Strung as a concert grand is (`scale.rs`), key by key; what is here is
        // the middle C of it and what goes for every key.
        "Grand Piano":
            p::HELD_RING => 1, p::VOICED => 1, p::BODY_RING => 70,
            p::HANDS => KEYS, p::BODY => 20, p::TOOL => HAMMER, p::STRUNG => 1, p::RING => 53,
            p::RING_KEY => 0, p::HIGHS => 4.5, p::HIGHS_KEY => 0, p::STIFF => 3.1,
            p::STIFF_KEY => 0, p::STRANDS => 3, p::SPLIT => 1.0, p::JOIN => 50,
            p::SINGLE_BELOW => 0, p::STRETCH => 0, p::PLACE => 12, p::PLACE_KEY => 0,
            p::HARD => 52, p::WEIGHT => 0.25, p::WEIGHT_KEY => 0, p::HARD_KEY => 0,
            p::BALANCE => -1.6, p::SCRAPE => 20, p::TOUCH => 40, p::KNOCK => 50,
            p::RELEASE => 0.22, p::UNDAMPED => 89, p::SYMPATHY => 30, p::WIDTH => 55,
            p::PEDALLING => 1, p::PEDAL_NOISE => 40, p::STRUM => 0, p::CLATTER => 15,
            p::HUMAN => 5;
        "Small Grand" like "Grand Piano":
            p::STRUNG => 2, p::BODY_SIZE => 86, p::HARD => 58, p::KNOCK => 55, p::WIDTH => 45;
        "Upright Piano" like "Grand Piano":
            p::STRUNG => 3, p::BODY => 22, p::HARD => 50, p::KNOCK => 65, p::CLATTER => 25,
            p::WIDTH => 35, p::SYMPATHY => 24;
        "Felt Piano" like "Upright Piano":
            p::HARD => 15, p::TOUCH => 30, p::DYNAMICS => 55, p::HIGHS => 2.5, p::KNOCK => 100,
            p::CLATTER => 55, p::PEDAL_NOISE => 70, p::TILT => -2;
        "Soft Piano" like "Grand Piano":
            p::HARD => 30, p::TILT => -3, p::DYNAMICS => 55, p::TOUCH => 35, p::CLATTER => 30;
        "Honky-Tonk Piano" like "Upright Piano":
            p::SPLIT => 13, p::HARD => 64, p::TILT => 2, p::KNOCK => 80, p::RING => 40;
        "Tack Piano" like "Upright Piano":
            p::HARD => 90, p::SPLIT => 3, p::TILT => 3, p::RING => 30, p::SCRAPE => 60,
            p::TOUCH => 25;
        "Fortepiano" like "Small Grand":
            p::HARD => 76, p::WEIGHT => 0.12, p::RING => 24, p::HIGHS => 2.5, p::BODY_SIZE => 76,
            p::RELEASE => 0.3, p::KNOCK => 75, p::LOWEST => 29, p::HIGHEST => 89,
            p::UNDAMPED => 128, p::PEDAL_NOISE => 25;
        "Prepared Piano" like "Grand Piano":
            p::BOLT => 55, p::BOLT_PLACE => 14, p::RING => 10, p::HIGHS => 0.6, p::BUZZ => 12,
            p::BUZZ_PLACE => 14, p::BUZZ_GAP => 10;
        // The piano this was before its strings were strung key by key: one
        // rule from the bottom to the top, and a body that is not a board.
        "Grand Piano, As It Was":
            p::HANDS => KEYS, p::BODY => 13, p::TOOL => HAMMER, p::RING => 14, p::RING_KEY => 30,
            p::HIGHS => 1.0, p::STIFF => 3.8, p::STIFF_KEY => 125, p::STRANDS => 3,
            p::SPLIT => 0.9, p::JOIN => 25, p::SINGLE_BELOW => 37, p::STRETCH => 1.2,
            p::PLACE => 12, p::PLACE_KEY => 8, p::HARD => 50, p::WEIGHT => 0.75,
            p::WEIGHT_KEY => 95, p::HARD_KEY => 36, p::BALANCE => -1.6, p::SCRAPE => 20, p::TOUCH => 60,
            p::RELEASE => 0.22, p::UNDAMPED => 89, p::SYMPATHY => 30, p::WIDTH => 55,
            p::STRUM => 0, p::CLATTER => 15, p::HUMAN => 5;
        "Harpsichord":
            p::HANDS => KEYS, p::BODY => 14, p::TOOL => QUILL, p::LOWEST => 29, p::HIGHEST => 89,
            p::RING => 6, p::RING_KEY => 60, p::HIGHS => 1.1, p::STIFF => 0.4, p::STIFF_KEY => 60,
            p::PLACE => 13, p::HARD => 50, p::SCRAPE => 45,
            p::DYNAMICS => 8, p::TOUCH => 5, p::RELEASE => 0.16, p::CLATTER => 60, p::SWING => 20,
            p::SYMPATHY => 15, p::WIDTH => 50, p::STRUM => 0, p::HUMAN => 5;
        "Harpsichord, Two Choirs" like "Harpsichord":
            p::STRANDS => 2, p::SPLIT => 2.5, p::JOIN => 5;
        "Clavichord":
            p::HANDS => KEYS, p::BODY => 14, p::BODY_SIZE => 70, p::TOOL => TANGENT,
            p::LOWEST => 29, p::HIGHEST => 89, p::RING => 3, p::RING_KEY => 60, p::HIGHS => 0.5,
            p::STIFF => 0.4, p::STRANDS => 2, p::SPLIT => 1.5, p::JOIN => 10, p::HARD => 60,
            p::RELEASE => 0.06, p::SYMPATHY => 0, p::PRESSURE => 5, p::BEND_RANGE => 1,
            p::STRUM => 0, p::CLATTER => 30, p::WIDTH => 40, p::HUMAN => 5;
        "Clavinet":
            p::HANDS => KEYS, p::BODY => 0, p::PICKUP => 5, p::PICKUP_1 => 13, p::PICKUP_2 => 24,
            p::PICKUP_MIX => 0, p::TOOL => TANGENT, p::LOWEST => 29, p::HIGHEST => 88,
            p::RING => 4, p::RING_KEY => 45, p::HIGHS => 0.9, p::STIFF => 0.8, p::HARD => 82,
            p::SWING => 0, p::RELEASE => 0.035, p::SYMPATHY => 0, p::STRUM => 0, p::WIDTH => 0,
            p::TONE => 92, p::DYNAMICS => 50, p::CLATTER => 0, p::HUMAN => 5;
        "Hammered Dulcimer":
            p::HANDS => KEYS, p::BODY => 14, p::BODY_SIZE => 90, p::TOOL => HAMMER,
            p::LOWEST => 43, p::HIGHEST => 91, p::RING => 5, p::RING_KEY => 55, p::HIGHS => 1.0,
            p::STIFF => 0.5, p::STIFF_KEY => 40, p::STRANDS => 2, p::SPLIT => 4, p::JOIN => 10,
            p::PLACE => 10, p::HARD => 82, p::HARD_KEY => 15, p::WEIGHT => 1.0,
            p::WEIGHT_KEY => 40, p::SCRAPE => 45, p::RELEASE => 30, p::SYMPATHY => 35,
            p::WIDTH => 65, p::REPEAT => 13, p::STRUM => 0, p::CLATTER => 0;
        "Santur" like "Hammered Dulcimer":
            p::STRANDS => 4, p::HARD => 92, p::WEIGHT => 0.5, p::PLACE => 7, p::RING => 4,
            p::LOWEST => 52, p::HIGHEST => 96;
        "Cimbalom" like "Hammered Dulcimer":
            p::STRANDS => 3, p::LOWEST => 36, p::HARD => 66, p::WEIGHT => 1.4, p::PLACE => 9,
            p::RING => 7, p::BODY => 13, p::BODY_SIZE => 80, p::RELEASE => 0.4;
        "Berimbau":
            S => 48, S + 1 => 0, S + 2 => 0, S + 3 => 0, S + 4 => 0, S + 5 => 0,
            p::BODY => 19, p::TOOL => HAMMER, p::RING => 2.2, p::HIGHS => 0.7, p::STIFF => 2.2,
            p::HARD => 90, p::WEIGHT => 0.6, p::PLACE => 28, p::SCRAPE => 70, p::FRETS => 2,
            p::STOPPED => 60, p::BUZZ => 8, p::BUZZ_PLACE => 30, p::BUZZ_GAP => 60,
            p::OVERLAP => SLUR, p::SLUR_TOGETHER => 30, p::WHEEL => 4, p::SYMPATHY => 0;
    }
    "Never Built" {
        "Everlasting Guitar" like "Electric, Neck Pickup":
            p::TOOL => MAGNET, p::SWING => 0, p::VIBRATO => 12, p::OVERLAP => LINE, p::SLUR_TOGETHER => 30,
            p::RATTLE => 0;
        "Bowed Piano" like "Grand Piano, As It Was":
            p::TOOL => BOW, p::STRANDS => 1, p::HANDS => ANY, p::PLACE => 9, p::SWELL => 0.5,
            p::RING => 12, p::RING_KEY => 75,
            p::LIFT => 0.5, p::RELEASE => 2, p::STIFF => 0.6, p::STIFF_KEY => 0, p::HIGHS => 0.5;
        "Cathedral Harp" like "Harp":
            p::RING => 22, p::RING_KEY => 30, p::HIGHS => 2.6, p::HARD => 75, p::PLACE => 24, p::EXTRA => 24,
            p::EXTRA_FROM => 36, p::EXTRA_SCALE => 7, p::EXTRA_RING => 20, p::EXTRA_LEVEL => 80,
            p::BODY_SIZE => 170;
        "Jawari Bass" like "Fretless Bass":
            p::BUZZ => 50, p::BUZZ_PLACE => 1.2, p::BUZZ_GAP => 2.5, p::HIGHS => 1.8,
            p::RING => 12, p::PICKUP => 0, p::CABINET => 0, p::BODY => 16, p::BODY_SIZE => 180;
        "Wire Gamelan" like "Hammered Dulcimer":
            p::BOLT => 75, p::BOLT_PLACE => 21, p::STIFF => 12, p::RING => 9, p::SPLIT => 9,
            p::LOWEST => 36;
    }
    "Ensembles" {
        "First Violins" like "Violin Section":
            p::WIDTH => 60, p::PAN => -28, p::WHO => 11, p::BOW_SOFT => 100, p::WHEEL => SWELLS,
            p::BODY_AMOUNT => 85, p::TILT => -2, p::ROOM => CONCERT, p::ROOM_AMOUNT => 40, p::ROOM_FAR => 35;
        "Second Violins" like "First Violins":
            p::PLAYERS => 7, p::WIDTH => 55, p::PAN => -12, p::WHO => 12, p::VIBRATO => 17,
            p::TILT => -3, p::DEPTH => 130;
        "Violas" like "Viola":
            p::BOW_SOFT => 100, p::WHEEL => SWELLS, p::BODY_AMOUNT => 75, p::TILT => -3,
            p::ROOM => CONCERT, p::ROOM_AMOUNT => 40, p::ROOM_FAR => 35,
            p::PLAYERS => 6, p::DIVIDE => 1, p::SEATING => DESKS, p::WIDTH => 55, p::PAN => 12,
            p::SWELL => 0.11, p::LIFT => 0.15, p::SYMPATHY => 0, p::HUMAN => 35, p::WHO => 42,
            p::DEPTH => 130;
        "Cellos" like "Cello Section":
            p::BOW_SOFT => 100, p::WHEEL => SWELLS, p::BODY_AMOUNT => 70, p::TILT => -4,
            p::ROOM => CONCERT, p::ROOM_AMOUNT => 40, p::ROOM_FAR => 35,
            p::WIDTH => 55, p::PAN => 26, p::WHO => 49;
        "Double Basses" like "Double Bass":
            p::BOW_SOFT => 100, p::WHEEL => SWELLS, p::BODY_AMOUNT => 40, p::TILT => -4,
            p::ROOM => CONCERT, p::ROOM_AMOUNT => 35, p::ROOM_FAR => 35,
            p::PLAYERS => 4, p::DIVIDE => 1, p::SEATING => DESKS, p::WIDTH => 45, p::PAN => 30,
            p::SWELL => 0.12, p::LIFT => 0.16, p::SYMPATHY => 0, p::HUMAN => 35, p::WHO => 43,
            p::DEPTH => 160;
        "String Orchestra" like "Violin Section":
            p::BOW_SOFT => 100, p::WHEEL => SWELLS, p::BODY_AMOUNT => 45, p::TILT => -4,
            p::ROOM => CONCERT, p::ROOM_AMOUNT => 45, p::ROOM_FAR => 40,
            p::KIND => ORCHESTRA, p::PLAYERS => 14, p::EACH => 2, p::WIDTH => 100, p::WHO => 45;
        "Chamber Orchestra" like "String Orchestra":
            p::PLAYERS => 10, p::EACH => 1, p::LOOSE => 40, p::APART => 10, p::WHO => 47,
            p::ROOM => STAGE, p::ROOM_AMOUNT => 45, p::ROOM_FAR => 30;
        "String Quartet" like "String Orchestra":
            p::KIND => QUARTET, p::PLAYERS => 4, p::EACH => 1, p::LOOSE => 40, p::APART => 8,
            p::SWELL => 0.06, p::LIFT => 0.1, p::WIDTH => 70, p::WHO => 18, p::TILT => -2,
            p::ROOM => STAGE, p::ROOM_AMOUNT => 35, p::ROOM_FAR => 15;
        "Guitar Orchestra" like "Nylon Guitar":
            p::PLAYERS => 8, p::SEATING => DESKS, p::WIDTH => 90, p::SYMPATHY => 0, p::LOOSE => 45,
            p::APART => 7, p::WHO => 21;
        "Guitars, Divided" like "Guitar Orchestra":
            p::PLAYERS => 6, p::DIVIDE => 1, p::EACH => 2, p::WHO => 22;
        "Steel Guitar, Twice" like "Steel Guitar":
            p::PLAYERS => 2, p::SEATING => SIDES, p::WIDTH => 85, p::LOOSE => 40, p::APART => 6,
            p::SYMPATHY => 15, p::WHO => 23;
        "Electric, Double-Tracked" like "Electric, Driven":
            p::PLAYERS => 2, p::SEATING => SIDES, p::WIDTH => 100, p::LOOSE => 30, p::APART => 6,
            p::OVERLAP => 0, p::WHO => 24;
        "Electric, Four Takes" like "Electric, Double-Tracked":
            p::PLAYERS => 4, p::UNLIKE => 140, p::WHO => 25;
        "Ukulele Group" like "Ukulele":
            p::PLAYERS => 8, p::WIDTH => 85, p::SEATING => DESKS, p::LOOSE => 75, p::APART => 13,
            p::WHO => 26;
        "Bouzouki Band" like "Bouzouki":
            p::PLAYERS => 4, p::WIDTH => 85, p::LOOSE => 50, p::APART => 8, p::SYMPATHY => 0,
            p::WHO => 27;
        "Mandolin Orchestra" like "Mandolin":
            p::KIND => MANDOLINS, p::PLAYERS => 10, p::DIVIDE => 1, p::EACH => 2,
            p::SEATING => DESKS, p::WIDTH => 100, p::SYMPATHY => 0, p::APART => 9, p::WHO => 28;
        "Balalaika Orchestra" like "Mandolin Orchestra":
            S => 64, S + 1 => 64, S + 2 => 69, S + 3 => 0, p::STRANDS => 1, p::KIND => BALALAIKAS,
            p::BODY => 3, p::BODY_SIZE => 95, p::RING => 1.9, p::HIGHS => 0.45, p::STIFF => 0.5,
            p::TOOL => 0, p::HARD => 78, p::PLACE => 14, p::SCRAPE => 16, p::WHO => 29;
        "Harps" like "Harp":
            p::PLAYERS => 3, p::SEATING => 0, p::WIDTH => 90, p::SYMPATHY => 15, p::LOOSE => 45,
            p::APART => 6, p::WHO => 30;
        "Kotos" like "Koto":
            p::PLAYERS => 5, p::DIVIDE => 1, p::EACH => 2, p::WIDTH => 90, p::SYMPATHY => 0,
            p::APART => 8, p::WHO => 31;
    }
    "Heavy Guitars" {
        "Hard Rock Crunch" like "Electric, Bridge Pickup":
            p::PICKUP => 2, p::AMP => CRUNCH, p::DRIVE => 55, p::CABINET => OLD, p::BASS => 50,
            p::MIDDLE => 62, p::TREBLE => 58, p::STROKE => QUICK, p::HUMAN => 28,
            p::OVERLAP => SLUR, p::SLUR_TOGETHER => 30, p::WIDTH => 0, p::DYNAMICS => 45, p::GIVE => 3, p::OTHERS => 12,
            p::PALM => 70, p::THUMP => 20, p::MIC_OTHER => 20, p::SLANT => 0, p::HARD => 55;
        "Classic Metal Rhythm" like "Hard Rock Crunch":
            p::AMP => HOT, p::DRIVE => 49, p::BOOST => 35, p::TIGHT => 60, p::GATE => 51,
            p::MIDDLE => 55, p::PRESENCE => 58, p::CHUG => HELD, p::CHUG_SHORT => 190,
            p::PALM => 86, p::THUMP => 35, p::PALM_TOUCH => 25, p::RELEASE => 0.07;
        "Classic Metal Lead" like "Classic Metal Rhythm":
            p::DRIVE => 65, p::CHUG => 0, p::OVERLAP => LINE, p::SLUR_TOGETHER => 30, p::VIBRATO => 26,
            p::VIBRATO_WAY => 1, p::VIBRATO_RATE => 5.6, p::VIBRATO_WAIT => 0.3, p::GATE => 26,
            p::MIDDLE => 70, p::BAR => 12, p::FEEDBACK => 30, p::FEEDBACK_AFTER => 1.6,
            p::SQUEAL => 5, p::MIC_FAR => 30, p::RELEASE => 0.1;
        "Thrash Rhythm" like "Classic Metal Rhythm":
            p::AMP => TIGHT, p::DRIVE => 51, p::CABINET => NEW, p::BASS => 60, p::MIDDLE => 28,
            p::TREBLE => 64, p::PRESENCE => 60, p::BOOST => 50, p::TIGHT => 75, p::GATE => 56,
            p::SHUTS => 18, p::PALM => 86, p::THUMP => 45, p::HARD => 66, p::REPEAT => 13,
            p::RELEASE => 0.05;
        "Death, Chainsaw" like "Classic Metal Rhythm":
            S => 35, S + 1 => 40, S + 2 => 45, S + 3 => 50, S + 4 => 54, S + 5 => 59,
            p::GAUGE => SUITS, p::DIRT => CHAINSAW, p::DIRT_MUCH => 88, p::DIRT_TONE => 62,
            p::BOOST => 0, p::AMP => CRUNCH, p::DRIVE => 42, p::GATE => 51, p::MIDDLE => 60,
            p::PALM => 86, p::REPEAT => 13, p::RELEASE => 0.06, p::GIVE => 2.5,
            p::RATTLE => 15;
        "Black, Thin and Quick" like "Thrash Rhythm":
            p::AMP => SOLID, p::DRIVE => 59, p::CABINET => SMALL, p::BASS => 18, p::MIDDLE => 40,
            p::TREBLE => 72, p::PRESENCE => 70, p::CHUG => 0, p::GATE => 21, p::BOOST => 20,
            p::REPEAT => 14, p::OVERLAP => 0, p::MIC_FAR => 60, p::MIC_EDGE => 15,
            p::RELEASE => 0.1;
        "Doom, Fuzz" like "Hard Rock Crunch":
            S => 36, S + 1 => 41, S + 2 => 46, S + 3 => 51, S + 4 => 55, S + 5 => 60,
            p::GAUGE => SUITS, p::PICKUP_MIX => 25, p::DIRT => FUZZ, p::DIRT_MUCH => 72,
            p::DIRT_TONE => 42, p::AMP => LOUD, p::DRIVE => 58, p::BASS => 62, p::MIDDLE => 55,
            p::TREBLE => 45, p::STROKE => 0, p::GIVE => 3.5, p::VIBRATO => 18,
            p::VIBRATO_RATE => 4.4, p::VIBRATO_WAIT => 0.6, p::VIBRATO_WAY => 1,
            p::FEEDBACK => 35, p::FEEDBACK_AFTER => 2.0, p::MIC_OTHER => 45;
        "Sludge" like "Doom, Fuzz":
            S => 33, S + 1 => 40, S + 2 => 45, S + 3 => 50, S + 4 => 54, S + 5 => 59,
            p::PICKUP_MIX => 80, p::DIRT => DISTORTION, p::DIRT_MUCH => 55, p::DIRT_TONE => 38,
            p::AMP => DEEP, p::DRIVE => 46, p::CABINET => NEW, p::AMP_DEPTH => 68, p::PALM => 74,
            p::THUMP => 40, p::GATE => 46, p::CHUG => HELD, p::CHUG_SHORT => 190,
            p::RELEASE => 0.08;
        "Groove, Drop D" like "Thrash Rhythm":
            S => 38, p::AMP => SOLID, p::DRIVE => 52, p::BASS => 62, p::MIDDLE => 30,
            p::TREBLE => 60, p::GATE => 68, p::SHUTS => 9, p::THUMP => 55, p::SQUEAL => 5;
        "Nu, Seven Strings" like "Thrash Rhythm":
            S => 33, S + 1 => 40, S + 2 => 45, S + 3 => 50, S + 4 => 55, S + 5 => 59,
            S + 6 => 64, p::AMP => DEEP, p::DRIVE => 43, p::BASS => 62, p::MIDDLE => 32,
            p::TREBLE => 52, p::AMP_DEPTH => 66, p::BOOST => 30, p::THUMP => 55, p::GAUGE => SUITS,
            p::STROKE => 0;
        "Djent, Eight Strings" like "Thrash Rhythm":
            S => 30, S + 1 => 35, S + 2 => 40, S + 3 => 45, S + 4 => 50, S + 5 => 55,
            S + 6 => 59, S + 7 => 64, p::AMP => TIGHT, p::DRIVE => 38, p::BASS => 44,
            p::MIDDLE => 58, p::TREBLE => 60, p::BOOST => 65, p::TIGHT => 92, p::GATE => 84,
            p::SHUTS => 5, p::THUMP => 80, p::PALM => 92, p::HARD => 74, p::PLACE => 8,
            p::GAUGE => SUITS, p::GIVE => 3.5, p::OTHERS => 4, p::RELEASE => 0.035;
        "Metalcore, Drop C" like "Thrash Rhythm":
            S => 36, S + 1 => 43, S + 2 => 48, S + 3 => 53, S + 4 => 57, S + 5 => 62,
            p::GAUGE => SUITS, p::DRIVE => 44, p::MIDDLE => 46, p::BOOST => 60, p::TIGHT => 85,
            p::GATE => 72, p::SHUTS => 8, p::THUMP => 60, p::MIC_OTHER => 25, p::RELEASE => 0.04;
        "Industrial" like "Thrash Rhythm":
            S => 38, p::AMP => SOLID, p::DRIVE => 64, p::DIRT => DISTORTION, p::DIRT_MUCH => 50,
            p::DIRT_TONE => 66, p::GATE => 94, p::SHUTS => 2, p::HUMAN => 4, p::STROKE => 0,
            p::MIC_EDGE => 10, p::MIC_FAR => 0, p::OTHERS => 0, p::REPEAT => 12, p::RELEASE => 0.03;
        "Punk, Downstrokes" like "Hard Rock Crunch":
            p::ONE_KEY => 2, p::STROKE => 0, p::DRIVE => 62, p::TREBLE => 66, p::MIDDLE => 66,
            p::HUMAN => 38, p::STRUM => 9, p::OTHERS => 20;
        "Shred Lead" like "Classic Metal Lead":
            p::AMP => SINGING, p::DRIVE => 65, p::CABINET => NEW, p::OTHERS => 4, p::BAR => 24,
            p::VIBRATO => 30, p::SWEEP => 52, p::SQUEAL => 0, p::FRETS => 24;
        "Neoclassical Lead" like "Classic Metal Lead":
            p::PICKUP => 1, p::PICKUP_MIX => 0, p::AMP => HOT, p::DRIVE => 61, p::BOOST => 50,
            p::TIGHT => 30, p::VIBRATO => 42, p::VIBRATO_RATE => 6.4, p::VIBRATO_WAIT => 0.16,
            p::BASS => 40, p::SWEEP => 58, p::BAR => 5, p::FEEDBACK => 0;
        "Harmony Leads, A Minor" like "Classic Metal Lead":
            p::ONE_KEY => 5, p::IN_KEY => 19, p::FEEDBACK => 0, p::VIBRATO => 18,
            p::WIDTH => 100;
        "Wah Lead" like "Classic Metal Lead":
            p::WAH => 1, p::TREADLE => 45, p::WHEEL => WAH, p::AMP => CRUNCH, p::DRIVE => 73,
            p::FEEDBACK => 0;
        "Slide, Overdriven" like "Dreadnought, Open G":
            p::SCRAPE => 25, p::BODY => 0, p::PICKUP => 2, p::PICKUP_1 => 25, p::PICKUP_2 => 7,
            p::PICKUP_MIX => 70, p::RING => 9, p::HIGHS => 1.2, p::SYMPATHY => 0,
            p::MAGNET => 100, p::AMP => 1, p::DRIVE => 74, p::CABINET => OPEN, p::WIDTH => 0,
            p::OVERLAP => LINE, p::SLUR_TOGETHER => 30, p::VIBRATO_WAY => 0, p::OTHERS => 10, p::DYNAMICS => 45;
        "Feedback, Drifting" like "Classic Metal Lead":
            p::PICKUP_MIX => 30, p::FEEDBACK => 85, p::FEEDBACK_AFTER => 0.25, p::GATE => 0,
            p::DRIVE => 76, p::WHEEL => HOWLS, p::RELEASE => 1.6, p::VIBRATO => 14,
            p::VIBRATO_WAIT => 1.2, p::VIBRATO_RATE => 4.2, p::VIBRATO_WAY => 0, p::BAR => 12,
            p::MIC_FAR => 85, p::MIC_OTHER => 50, p::TREBLE => 42;
        "Thrash, Two Takes" like "Thrash Rhythm":
            p::PLAYERS => 2, p::SEATING => SIDES, p::WIDTH => 100, p::LOOSE => 22, p::APART => 5,
            p::WHO => 41;
        "Djent, Two Takes" like "Djent, Eight Strings":
            p::PLAYERS => 2, p::SEATING => SIDES, p::WIDTH => 100, p::LOOSE => 15, p::APART => 3,
            p::WHO => 42;
        "Metalcore, Four Takes" like "Metalcore, Drop C":
            p::PLAYERS => 4, p::SEATING => SIDES, p::WIDTH => 100, p::LOOSE => 22, p::APART => 5,
            p::UNLIKE => 140, p::WHO => 43;
    }
    "Heavy Basses" {
        "Bass, Picked and Driven" like "Electric Bass, Pick":
            p::AMP => LOW, p::DRIVE => 52, p::CABINET => EIGHT, p::STROKE => QUICK,
            p::MIDDLE => 58, p::TREBLE => 58, p::PALM => 70, p::RELEASE => 0.06, p::GATE => 30;
        "Bass, Clanky" like "Bass, Picked and Driven":
            p::HIGHS => 1.4, p::ACTION => 12, p::HARD => 62, p::DRIVE => 38, p::CLEAN => 120,
            p::TREBLE => 72, p::PRESENCE => 70, p::PLACE => 8, p::TONE => 95, p::GAUGE => SUITS;
        "Bass, Fuzz" like "Electric Bass, Fingers":
            p::DIRT => FUZZ, p::DIRT_MUCH => 66, p::DIRT_TONE => 40, p::AMP => LOW,
            p::DRIVE => 34, p::CABINET => FIFTEEN, p::CLEAN => 90, p::RELEASE => 0.07,
            p::GATE => 30;
        "Bass, Clean and Driven" like "Bass, Picked and Driven":
            S => 23, S + 1 => 28, S + 2 => 33, S + 3 => 38, S + 4 => 43,
            p::AMP => TIGHT, p::DRIVE => 52, p::CABINET => NEW, p::CLEAN => 230, p::HARD => 55;
    }
};
