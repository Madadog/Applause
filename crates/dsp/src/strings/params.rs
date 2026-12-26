//! **The parameters**: their permanent numbers, what each spans, and
//! [`Settings`], which is all of them worked out for the player.
//!
//! An instrument is nothing but where these stand (see
//! [`instruments`](super::instruments)), so any of them can be moved to make
//! one that nobody has built.

use applause_plugin::ParamInfo;

use crate::crowd::Seats;

use super::amp::Knobs;
use super::body::{Shape, WOODS};
use super::room;
use super::cab::{Mic, CABINETS};
use super::electric::{Coil, COILS};
use super::parts::{KINDS, KINDS_ARE};
use super::pedals::{Pedals, DIRT, WAHS};
use super::rig::Rig;
use super::scale::STRUNG;
use super::strum::{self, PATTERNS};
use super::ways::{Manner, Tool, WAYS};

/// Parameter ids. **Stable**: a saved project stores them, so never renumber.
/// Sixteen to a block; what is unused in one is room to grow.
pub mod param {
    pub const VOLUME: u32 = 0;
    pub const PAN: u32 = 1;
    pub const WIDTH: u32 = 2;
    pub const TUNE: u32 = 3;
    pub const TRANSPOSE: u32 = 4;
    pub const DYNAMICS: u32 = 5;
    pub const TOUCH: u32 = 6;
    pub const HUMAN: u32 = 7;
    pub const STRETCH: u32 = 8;
    pub const BALANCE: u32 = 9;
    pub const AGE: u32 = 10;

    pub const RING: u32 = 16;
    pub const RING_KEY: u32 = 17;
    pub const HIGHS: u32 = 18;
    pub const STIFF: u32 = 19;
    pub const STIFF_KEY: u32 = 20;
    pub const STRANDS: u32 = 21;
    pub const SPLIT: u32 = 22;
    pub const OCTAVES: u32 = 23;
    pub const JOIN: u32 = 24;
    pub const SWING: u32 = 25;
    pub const GIVE: u32 = 26;
    pub const STOPPED: u32 = 27;
    pub const SINGLE_BELOW: u32 = 28;
    pub const STRUNG: u32 = 29;

    pub const TOOL: u32 = 32;
    pub const PLACE: u32 = 33;
    pub const HARD: u32 = 34;
    pub const SCRAPE: u32 = 35;
    pub const WEIGHT: u32 = 36;
    pub const WEIGHT_KEY: u32 = 37;
    pub const HARD_KEY: u32 = 38;
    pub const PLACE_KEY: u32 = 39;
    pub const ACTION: u32 = 40;
    pub const KNOCK: u32 = 41;

    pub const BOW_SPEED: u32 = 48;
    pub const BOW_PRESSURE: u32 = 49;
    pub const BITE: u32 = 50;
    pub const HAIR: u32 = 51;
    pub const SWELL: u32 = 52;
    pub const LIFT: u32 = 53;

    pub const HANDS: u32 = 64;
    pub const NECK: u32 = 65;
    pub const FRETS: u32 = 66;
    pub const CAPO: u32 = 67;
    pub const OVERLAP: u32 = 68;
    pub const SLIDE: u32 = 69;
    pub const WAY: u32 = 70;
    pub const SWITCHES: u32 = 71;
    pub const SWITCH_FROM: u32 = 72;
    pub const STRUM: u32 = 73;
    pub const STROKE: u32 = 74;
    pub const REPEAT: u32 = 75;
    pub const TRILL: u32 = 76;
    pub const BEND_RANGE: u32 = 77;
    pub const WHEEL: u32 = 78;
    pub const PRESSURE: u32 = 79;

    pub const VIBRATO: u32 = 80;
    pub const VIBRATO_RATE: u32 = 81;
    pub const VIBRATO_WAIT: u32 = 82;
    pub const VIBRATO_GROW: u32 = 83;
    pub const VIBRATO_WAY: u32 = 84;
    pub const VIBRATO_MOST: u32 = 85;
    pub const SLUR_TOGETHER: u32 = 86;
    pub const SLUR_BELOW: u32 = 87;
    pub const SLUR_REACH: u32 = 88;

    /// The first of twelve strings, one after another across the neck; 0 for
    /// none there.
    pub const STRING: u32 = 96;
    pub const DRONES: u32 = 108;
    pub const LOWEST: u32 = 109;
    pub const HIGHEST: u32 = 110;

    pub const RELEASE: u32 = 112;
    pub const UNDAMPED: u32 = 113;
    pub const PALM: u32 = 114;
    pub const CLATTER: u32 = 115;
    pub const PEDALLING: u32 = 116;
    pub const PEDAL_NOISE: u32 = 117;

    pub const BUZZ: u32 = 128;
    pub const BUZZ_PLACE: u32 = 129;
    pub const BUZZ_GAP: u32 = 130;
    pub const BOLT: u32 = 131;
    pub const BOLT_PLACE: u32 = 132;

    pub const SYMPATHY: u32 = 144;
    pub const EXTRA: u32 = 145;
    pub const EXTRA_FROM: u32 = 146;
    pub const EXTRA_SCALE: u32 = 147;
    pub const EXTRA_RING: u32 = 148;
    pub const EXTRA_LEVEL: u32 = 149;
    pub const EXTRA_BUZZ: u32 = 150;

    pub const BODY: u32 = 160;
    pub const BODY_AMOUNT: u32 = 161;
    pub const BODY_SIZE: u32 = 162;
    pub const BODY_RING: u32 = 163;
    pub const TILT: u32 = 164;
    pub const MUTE: u32 = 165;

    pub const PICKUP: u32 = 176;
    pub const PICKUP_1: u32 = 177;
    pub const PICKUP_2: u32 = 178;
    pub const PICKUP_MIX: u32 = 179;
    pub const TONE: u32 = 180;
    pub const DRIVE: u32 = 181;
    pub const CABINET: u32 = 182;
    pub const MAGNET: u32 = 183;
    pub const HIGHS_KEY: u32 = 184;
    pub const RATTLE: u32 = 185;
    pub const SLANT: u32 = 186;

    pub const PLAYERS: u32 = 192;
    pub const APART: u32 = 193;
    pub const LOOSE: u32 = 194;
    pub const DIVIDE: u32 = 195;
    pub const SEATING: u32 = 196;
    pub const DEPTH: u32 = 197;
    pub const UNLIKE: u32 = 198;
    pub const EACH: u32 = 199;
    pub const KIND: u32 = 200;
    pub const WHO: u32 = 201;

    pub const GATE: u32 = 208;
    pub const SHUTS: u32 = 209;
    pub const BOOST: u32 = 210;
    pub const TIGHT: u32 = 211;
    pub const DIRT: u32 = 212;
    pub const DIRT_MUCH: u32 = 213;
    pub const DIRT_TONE: u32 = 214;
    pub const UNDER: u32 = 215;
    pub const WAH: u32 = 216;
    pub const TREADLE: u32 = 217;
    pub const AMP: u32 = 218;
    pub const BASS: u32 = 219;
    pub const MIDDLE: u32 = 220;
    pub const TREBLE: u32 = 221;
    pub const PRESENCE: u32 = 222;
    pub const AMP_DEPTH: u32 = 223;
    pub const MASTER: u32 = 224;
    pub const SAG: u32 = 225;
    pub const CLEAN: u32 = 226;
    pub const MIC_EDGE: u32 = 227;
    pub const MIC_FAR: u32 = 228;
    pub const MIC_OTHER: u32 = 229;

    pub const CHUG: u32 = 230;
    pub const CHUG_SHORT: u32 = 231;
    pub const PALM_TOUCH: u32 = 232;
    pub const THUMP: u32 = 233;
    pub const ONE_KEY: u32 = 234;
    pub const IN_KEY: u32 = 235;
    pub const OTHERS: u32 = 236;
    pub const SQUEAL: u32 = 237;
    pub const FEEDBACK: u32 = 238;
    pub const FEEDBACK_AT: u32 = 239;
    pub const FEEDBACK_AFTER: u32 = 240;
    pub const BAR: u32 = 241;
    pub const BEND_BY: u32 = 242;
    pub const BEND_TIME: u32 = 243;
    pub const GAUGE: u32 = 244;
    pub const SWEEP: u32 = 245;

    /// What each of the twelve strings of a neck is by itself, in the order
    /// of [`STRING`]: cents off its note, dB over the others, how old it is,
    /// and where it is heard from.
    pub const STRING_CENTS: u32 = 256;
    pub const STRING_LEVEL: u32 = 272;
    pub const STRING_AGE: u32 = 288;
    pub const STRING_PAN: u32 = 304;

    /// The hand that strums and picks a chord that is held: see
    /// [`strum`](super::super::strum).
    pub const HAND: u32 = 320;
    pub const HAND_PATTERN: u32 = 321;
    pub const HAND_SPEED: u32 = 322;
    pub const HAND_SWING: u32 = 323;
    pub const HAND_VOICE: u32 = 324;
    pub const HAND_FRET: u32 = 325;
    pub const HAND_ACCENT: u32 = 326;
    pub const HAND_QUICK: u32 = 327;
    pub const HAND_KEYS: u32 = 328;
    pub const HAND_UP: u32 = 329;
    /// How a box's top is made: as it was, or ringing.
    pub const TOP: u32 = 330;
    /// The room they play in: which, how much, how long, how far off.
    pub const ROOM: u32 = 331;
    pub const ROOM_AMOUNT: u32 = 332;
    pub const ROOM_RING: u32 = 333;
    pub const ROOM_FAR: u32 = 334;
    /// The strings of a key that is held down ring along with what else is
    /// played, as they do with their dampers off them.
    pub const HELD_RING: u32 = 335;
    /// Where a piano is heard from: the player's seat, or the audience.
    pub const VIEW: u32 = 336;
    /// Whether a piano's keys are voiced as they were, or again.
    pub const VOICED: u32 = 337;
    /// How much darker a bow is that goes slower than it usually does.
    pub const BOW_SOFT: u32 = 338;

    /// One more than the last of them.
    pub const COUNT: usize = 384;
}

/// The most strings a neck has.
pub const NECK_STRINGS: usize = 12;
/// The most strings that only ring along.
pub const EXTRAS: usize = 24;

/// The most people there are to play.
pub const PLAYERS: usize = 16;

/// Who plays what, when there are several.
pub const DIVIDES: &[&str] = &["everybody plays it all", "divided among them"];

/// How they sit.
pub const SEATINGS: &[(&str, Seats)] = &[
    ("side by side", Seats::Across),
    ("left and right", Seats::Sides),
    ("in desks", Seats::Desks),
    ("in three rows", Seats::Rows(3)),
];

/// How notes find strings.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hands {
    /// A few strings with a neck, each stopped where it has to be.
    Neck,
    /// A string for every key.
    Keys,
    /// As many strings as there are notes.
    Any,
}

pub const TOOLS: &[&str] = &[
    "Fingertip",
    "Nail",
    "Pick",
    "Quill",
    "Thumb",
    "Hammer",
    "Tangent",
    "Bow",
    "Electromagnet",
];

/// What the wheel, or pressure, does.
pub const DOES: &[&str] = &[
    "nothing",
    "vibrato",
    "louder",
    "nearer the bridge",
    "mute",
    "bend",
    "the bar, down",
    "wah",
    "feedback",
    "swell",
];

/// What a foot can do with the pedal that lifts the dampers.
pub const PEDALLINGS: &[&str] = &["down or up", "anywhere between"];

/// Which notes a hand lies on by itself.
pub const CHUGS: &[&str] = &["as written", "short low notes", "low notes, until held"];

/// What one key plays.
pub const ONE_KEYS: &[&str] = &[
    "its note",
    "and its fifth",
    "fifth and octave",
    "and a fourth up",
    "and an octave",
    "a third up, in the key",
    "a third down, in the key",
];

pub const KEYS: &[&str] = &[
    "C major", "C minor", "C# major", "C# minor", "D major", "D minor", "Eb major", "Eb minor",
    "E major", "E minor", "F major", "F minor", "F# major", "F# minor", "G major", "G minor",
    "Ab major", "Ab minor", "A major", "A minor", "Bb major", "Bb minor", "B major", "B minor",
];

/// Which partial of a string an amplifier makes it howl at.
pub const HOWLS: &[&str] = &[
    "whichever is nearest",
    "the note",
    "an octave up",
    "an octave and a fifth",
    "two octaves",
    "two octaves and a third",
];

/// What set of strings is on it, by its thinnest in thousandths of an inch.
pub const GAUGES: &[&str] = &[
    "as it was made",
    "9",
    "10",
    "11",
    "12",
    "13",
    "to suit the tuning",
];

/// What the extra strings are tuned to, in semitones up from the first.
pub const SCALES: &[(&str, &[u8])] = &[
    ("Major", &[0, 2, 4, 5, 7, 9, 11]),
    ("Minor", &[0, 2, 3, 5, 7, 8, 10]),
    ("Dorian", &[0, 2, 3, 5, 7, 9, 10]),
    ("Mixolydian", &[0, 2, 4, 5, 7, 9, 10]),
    ("Bhairav", &[0, 1, 4, 5, 7, 8, 11]),
    ("Kalyan", &[0, 2, 4, 6, 7, 9, 11]),
    ("Pentatonic", &[0, 2, 4, 7, 9]),
    ("Fifths and octaves", &[0, 7]),
    ("Every semitone", &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]),
];

/// What kind of control one is.
#[derive(Clone, Copy)]
enum Kind {
    Line,
    Log,
    Whole,
    Pick(&'static [&'static str]),
}

struct Spec {
    id: u32,
    name: &'static str,
    section: &'static str,
    min: f32,
    max: f32,
    rest: f32,
    kind: Kind,
}

const ON: &[&str] = &["off", "on"];

/// The names in a list of something more.
macro_rules! names {
    ($list:expr, $field:tt) => {
        &{
            let mut names = [""; $list.len()];
            let mut n = 0;
            while n < names.len() {
                names[n] = $list[n].$field;
                n += 1;
            }
            names
        }
    };
}

const COIL_NAMES: &[&str] = names!(COILS, 0);
const SCALE_NAMES: &[&str] = names!(SCALES, 0);
const SEAT_NAMES: &[&str] = names!(SEATINGS, 0);
const KIND_NAMES: &[&str] = names!(KINDS_ARE, name);
const WAY_NAMES: &[&str] = names!(WAYS, word);
const PATTERN_NAMES: &[&str] = names!(PATTERNS, name);
/// A const cannot read a static, so the amplifiers' and the bodies' names are
/// here too; a test holds them to [`AMPS`](super::amp::AMPS) and [`WOODS`].
const AMP_NAMES: &[&str] = &[
    "One curve",
    "Edge of breakup",
    "Crunch",
    "Hot-rodded",
    "Modern, deep",
    "Modern, tight",
    "Singing",
    "Loud and clean",
    "Transistors",
    "Bass, valves",
];
const ROOM_NAMES: &[&str] = &[
    "None",
    "Booth",
    "Room",
    "Chamber",
    "Hall",
    "Stage",
    "Concert Hall",
];
const TOP_NAMES: &[&str] = &["A few modes, as it was", "Ringing"];
const WOOD_NAMES: &[&str] = &[
    "None",
    "Classical guitar",
    "Steel guitar",
    "Small guitar (ukulele)",
    "Lute",
    "Mandolin",
    "Banjo",
    "Skin box (shamisen)",
    "Violin",
    "Viola",
    "Cello",
    "Double bass",
    "Harp",
    "Piano soundboard",
    "Harpsichord",
    "Long zither (koto)",
    "Gourd and wood (sitar)",
    "Skin gourd (kora)",
    "Snakeskin tube (erhu)",
    "Open gourd (berimbau)",
    "Grand piano",
    "Upright piano",
    "Upright piano, small board",
];

macro_rules! specs {
    ($( $section:literal { $( $id:expr, $name:literal, $min:literal .. $max:literal, $rest:literal, $kind:expr; )* } )*) => {
        &[$($(Spec {
            id: $id, name: $name, section: $section,
            min: $min, max: $max, rest: $rest, kind: $kind,
        },)*)*]
    };
}

use param as p;
use Kind::{Line, Log, Pick, Whole};

/// The top of a list to pick from is worked out from the names.
static SPECS: &[Spec] = specs! {
    "Main" {
        p::VOLUME, "volume", -48.0..24.0, -4.9, Line;
        p::PAN, "pan", -100.0..100.0, 0.0, Line;
        p::WIDTH, "width", 0.0..100.0, 60.0, Line;
        p::TUNE, "tune", -100.0..100.0, 0.0, Line;
        p::TRANSPOSE, "transpose", -36.0..36.0, 0.0, Whole;
        p::DYNAMICS, "velocity to loudness", 0.0..100.0, 70.0, Line;
        p::TOUCH, "velocity to brightness", 0.0..100.0, 60.0, Line;
        p::HUMAN, "unevenness", 0.0..100.0, 20.0, Line;
        p::STRETCH, "octaves stretched", 0.0..6.0, 0.0, Line;
        p::BALANCE, "louder higher up", -6.0..6.0, 0.0, Line;
    }
    "String" {
        p::RING, "ring", 0.05..60.0, 3.2, Log;
        p::RING_KEY, "shorter higher up", 0.0..200.0, 55.0, Line;
        p::HIGHS, "ring of the highs", 0.01..10.0, 0.3, Log;
        p::STIFF, "stiffness", 0.01..200.0, 0.35, Log;
        p::HIGHS_KEY, "highs shorter lower down", 0.0..400.0, 0.0, Line;
        p::STIFF_KEY, "stiffer higher up", -300.0..300.0, 0.0, Line;
        p::STRANDS, "strings a note", 1.0..4.0, 1.0, Whole;
        p::SPLIT, "apart", 0.0..50.0, 2.0, Line;
        p::OCTAVES, "pairs in octaves", 0.0..12.0, 0.0, Whole;
        p::JOIN, "joined at the bridge", 0.0..100.0, 10.0, Line;
        p::SWING, "swings two ways", 0.0..100.0, 35.0, Line;
        p::GIVE, "a hard note is sharp", 0.0..200.0, 0.0, Line;
        p::STOPPED, "ring when stopped", 5.0..100.0, 75.0, Line;
        p::SINGLE_BELOW, "single string below", 0.0..127.0, 0.0, Whole;
        p::STRUNG, "strung as", 0.0..-1.0, 0.0, Pick(STRUNG);
        p::AGE, "age of the strings", 0.0..100.0, 0.0, Line;
    }
    "Played with" {
        p::TOOL, "played with", 0.0..-1.0, 1.0, Pick(TOOLS);
        p::PLACE, "where on the string", 0.5..50.0, 17.0, Log;
        p::HARD, "hardness", 0.0..100.0, 38.0, Line;
        p::SCRAPE, "scrape", 0.0..100.0, 12.0, Line;
        p::WEIGHT, "hammer weight", 0.005..4.0, 0.2, Log;
        p::WEIGHT_KEY, "heavier higher up", 0.0..200.0, 80.0, Line;
        p::HARD_KEY, "quicker higher up", 0.0..200.0, 50.0, Line;
        p::PLACE_KEY, "nearer the bridge higher up", 0.0..100.0, 0.0, Line;
        p::ACTION, "height over the frets", 2.0..100.0, 45.0, Log;
        p::RATTLE, "frets in the way", 0.0..100.0, 0.0, Line;
        p::KNOCK, "knock of the hammer", 0.0..100.0, 0.0, Line;
    }
    "Bow" {
        p::BOW_SPEED, "bow speed", 0.02..1.0, 0.25, Log;
        p::BOW_PRESSURE, "bow pressure", 0.0..100.0, 50.0, Line;
        p::BITE, "bite", 0.0..100.0, 35.0, Line;
        p::HAIR, "hair", 0.0..100.0, 20.0, Line;
        p::SWELL, "bow attack", 0.005..2.0, 0.06, Log;
        p::LIFT, "bow lift", 0.01..1.0, 0.07, Log;
    }
    "Hands" {
        p::HANDS, "notes find", 0.0..-1.0, 0.0,
            Pick(&["a string on the neck", "a string for every key", "as many as they need"]);
        p::NECK, "neck", 0.0..-1.0, 0.0, Pick(&["frets", "no frets", "a slide"]);
        p::FRETS, "frets", 1.0..48.0, 19.0, Whole;
        p::CAPO, "capo", 0.0..12.0, 0.0, Whole;
        p::OVERLAP, "notes that overlap", 0.0..-1.0, 0.0,
            Pick(&["ring together", "slur on one string", "one line, slurred"]);
        p::SLIDE, "slide time", 0.01..1.0, 0.12, Log;
        p::WAY, "played", 0.0..-1.0, 0.0, Pick(WAY_NAMES);
        p::SWITCHES, "key switches", 0.0..-1.0, 1.0, Pick(ON);
        p::SWITCH_FROM, "key switches from", 0.0..108.0, 12.0, Whole;
        p::STRUM, "strum", 0.0..120.0, 18.0, Line;
        p::STROKE, "strokes", 0.0..-1.0, 0.0,
            Pick(&["down", "up", "down and up", "up only when quick"]);
        p::REPEAT, "tremolo rate", 2.0..30.0, 11.0, Log;
        p::TRILL, "trill", 1.0..7.0, 2.0, Whole;
        p::BEND_RANGE, "bend range", 0.0..24.0, 2.0, Whole;
        p::WHEEL, "wheel", 0.0..-1.0, 1.0, Pick(DOES);
        p::PRESSURE, "pressure", 0.0..-1.0, 1.0, Pick(DOES);
        p::SLUR_TOGETHER, "a chord if within", 0.0..150.0, 0.0, Line;
        p::SLUR_BELOW, "slurred if softer than", 0.0..100.0, 100.0, Line;
        p::SLUR_REACH, "slurred as far as", 0.0..24.0, 0.0, Whole;
    }
    "Vibrato" {
        p::VIBRATO, "vibrato", 0.0..100.0, 0.0, Line;
        p::VIBRATO_RATE, "vibrato rate", 0.5..12.0, 5.3, Log;
        p::VIBRATO_WAIT, "vibrato after", 0.0..3.0, 0.25, Line;
        p::VIBRATO_GROW, "vibrato grows over", 0.01..3.0, 0.5, Log;
        p::VIBRATO_WAY, "vibrato goes", 0.0..-1.0, 0.0, Pick(&["both ways", "up only"]);
        p::VIBRATO_MOST, "vibrato by hand", 0.0..200.0, 50.0, Line;
    }
    "Tuning" {
        p::STRING, "string 1", 0.0..108.0, 40.0, Whole;
        p::STRING + 1, "string 2", 0.0..108.0, 45.0, Whole;
        p::STRING + 2, "string 3", 0.0..108.0, 50.0, Whole;
        p::STRING + 3, "string 4", 0.0..108.0, 55.0, Whole;
        p::STRING + 4, "string 5", 0.0..108.0, 59.0, Whole;
        p::STRING + 5, "string 6", 0.0..108.0, 64.0, Whole;
        p::STRING + 6, "string 7", 0.0..108.0, 0.0, Whole;
        p::STRING + 7, "string 8", 0.0..108.0, 0.0, Whole;
        p::STRING + 8, "string 9", 0.0..108.0, 0.0, Whole;
        p::STRING + 9, "string 10", 0.0..108.0, 0.0, Whole;
        p::STRING + 10, "string 11", 0.0..108.0, 0.0, Whole;
        p::STRING + 11, "string 12", 0.0..108.0, 0.0, Whole;
        p::DRONES, "strings that only drone", 0.0..11.0, 0.0, Whole;
        p::LOWEST, "lowest key", 0.0..127.0, 21.0, Whole;
        p::HIGHEST, "highest key", 0.0..127.0, 108.0, Whole;
    }
    "Each string" {
        p::STRING_CENTS, "string 1 cents", -50.0..50.0, 0.0, Line;
        p::STRING_CENTS + 1, "string 2 cents", -50.0..50.0, 0.0, Line;
        p::STRING_CENTS + 2, "string 3 cents", -50.0..50.0, 0.0, Line;
        p::STRING_CENTS + 3, "string 4 cents", -50.0..50.0, 0.0, Line;
        p::STRING_CENTS + 4, "string 5 cents", -50.0..50.0, 0.0, Line;
        p::STRING_CENTS + 5, "string 6 cents", -50.0..50.0, 0.0, Line;
        p::STRING_CENTS + 6, "string 7 cents", -50.0..50.0, 0.0, Line;
        p::STRING_CENTS + 7, "string 8 cents", -50.0..50.0, 0.0, Line;
        p::STRING_CENTS + 8, "string 9 cents", -50.0..50.0, 0.0, Line;
        p::STRING_CENTS + 9, "string 10 cents", -50.0..50.0, 0.0, Line;
        p::STRING_CENTS + 10, "string 11 cents", -50.0..50.0, 0.0, Line;
        p::STRING_CENTS + 11, "string 12 cents", -50.0..50.0, 0.0, Line;
        p::STRING_LEVEL, "string 1 level", -24.0..12.0, 0.0, Line;
        p::STRING_LEVEL + 1, "string 2 level", -24.0..12.0, 0.0, Line;
        p::STRING_LEVEL + 2, "string 3 level", -24.0..12.0, 0.0, Line;
        p::STRING_LEVEL + 3, "string 4 level", -24.0..12.0, 0.0, Line;
        p::STRING_LEVEL + 4, "string 5 level", -24.0..12.0, 0.0, Line;
        p::STRING_LEVEL + 5, "string 6 level", -24.0..12.0, 0.0, Line;
        p::STRING_LEVEL + 6, "string 7 level", -24.0..12.0, 0.0, Line;
        p::STRING_LEVEL + 7, "string 8 level", -24.0..12.0, 0.0, Line;
        p::STRING_LEVEL + 8, "string 9 level", -24.0..12.0, 0.0, Line;
        p::STRING_LEVEL + 9, "string 10 level", -24.0..12.0, 0.0, Line;
        p::STRING_LEVEL + 10, "string 11 level", -24.0..12.0, 0.0, Line;
        p::STRING_LEVEL + 11, "string 12 level", -24.0..12.0, 0.0, Line;
        p::STRING_AGE, "string 1 age", 0.0..100.0, 0.0, Line;
        p::STRING_AGE + 1, "string 2 age", 0.0..100.0, 0.0, Line;
        p::STRING_AGE + 2, "string 3 age", 0.0..100.0, 0.0, Line;
        p::STRING_AGE + 3, "string 4 age", 0.0..100.0, 0.0, Line;
        p::STRING_AGE + 4, "string 5 age", 0.0..100.0, 0.0, Line;
        p::STRING_AGE + 5, "string 6 age", 0.0..100.0, 0.0, Line;
        p::STRING_AGE + 6, "string 7 age", 0.0..100.0, 0.0, Line;
        p::STRING_AGE + 7, "string 8 age", 0.0..100.0, 0.0, Line;
        p::STRING_AGE + 8, "string 9 age", 0.0..100.0, 0.0, Line;
        p::STRING_AGE + 9, "string 10 age", 0.0..100.0, 0.0, Line;
        p::STRING_AGE + 10, "string 11 age", 0.0..100.0, 0.0, Line;
        p::STRING_AGE + 11, "string 12 age", 0.0..100.0, 0.0, Line;
        p::STRING_PAN, "string 1 side", -100.0..100.0, 0.0, Line;
        p::STRING_PAN + 1, "string 2 side", -100.0..100.0, 0.0, Line;
        p::STRING_PAN + 2, "string 3 side", -100.0..100.0, 0.0, Line;
        p::STRING_PAN + 3, "string 4 side", -100.0..100.0, 0.0, Line;
        p::STRING_PAN + 4, "string 5 side", -100.0..100.0, 0.0, Line;
        p::STRING_PAN + 5, "string 6 side", -100.0..100.0, 0.0, Line;
        p::STRING_PAN + 6, "string 7 side", -100.0..100.0, 0.0, Line;
        p::STRING_PAN + 7, "string 8 side", -100.0..100.0, 0.0, Line;
        p::STRING_PAN + 8, "string 9 side", -100.0..100.0, 0.0, Line;
        p::STRING_PAN + 9, "string 10 side", -100.0..100.0, 0.0, Line;
        p::STRING_PAN + 10, "string 11 side", -100.0..100.0, 0.0, Line;
        p::STRING_PAN + 11, "string 12 side", -100.0..100.0, 0.0, Line;
    }
    "Stopping" {
        p::RELEASE, "rings on for", 0.01..30.0, 0.12, Log;
        p::UNDAMPED, "no dampers from", 0.0..128.0, 128.0, Whole;
        p::PALM, "palm", 0.0..100.0, 60.0, Line;
        p::CLATTER, "noise of letting go", 0.0..100.0, 15.0, Line;
        p::PEDALLING, "the pedal is", 0.0..-1.0, 0.0, Pick(PEDALLINGS);
        p::PEDAL_NOISE, "noise of the pedal", 0.0..100.0, 0.0, Line;
    }
    "Bridge" {
        p::BUZZ, "buzz", 0.0..100.0, 0.0, Line;
        p::BUZZ_PLACE, "buzzes at", 0.2..50.0, 1.0, Log;
        p::BUZZ_GAP, "buzzes within", 0.01..100.0, 1.0, Log;
        p::BOLT, "bolt", 0.0..100.0, 0.0, Line;
        p::BOLT_PLACE, "bolt at", 2.0..50.0, 14.0, Line;
    }
    "Strings that ring along" {
        p::SYMPATHY, "its own strings", 0.0..100.0, 25.0, Line;
        p::EXTRA, "others", 0.0..24.0, 0.0, Whole;
        p::EXTRA_FROM, "others from", 24.0..96.0, 60.0, Whole;
        p::EXTRA_SCALE, "others tuned to", 0.0..-1.0, 0.0, Pick(SCALE_NAMES);
        p::EXTRA_RING, "others ring", 0.1..30.0, 4.0, Log;
        p::EXTRA_LEVEL, "others' level", 0.0..100.0, 50.0, Line;
        p::EXTRA_BUZZ, "others buzz", 0.0..100.0, 0.0, Line;
    }
    "Body" {
        p::BODY, "body", 0.0..-1.0, 1.0, Pick(WOOD_NAMES);
        p::BODY_AMOUNT, "body amount", 0.0..100.0, 100.0, Line;
        p::BODY_SIZE, "body size", 30.0..300.0, 100.0, Log;
        p::BODY_RING, "body ring", 20.0..400.0, 100.0, Log;
        p::TILT, "highs", -18.0..18.0, 0.0, Line;
        p::MUTE, "mute on the bridge", 0.0..100.0, 0.0, Line;
    }
    "Electric" {
        p::PICKUP, "pickup", 0.0..-1.0, 0.0, Pick(COIL_NAMES);
        p::PICKUP_1, "pickup 1 at", 1.0..50.0, 6.0, Log;
        p::PICKUP_2, "pickup 2 at", 1.0..50.0, 24.0, Log;
        p::PICKUP_MIX, "pickups", 0.0..100.0, 0.0, Line;
        p::SLANT, "pickup 2 slanted", -100.0..100.0, 0.0, Line;
        p::MAGNET, "magnet", 0.0..200.0, 0.0, Line;
        p::TONE, "tone", 0.0..100.0, 80.0, Line;
        p::DRIVE, "drive", 0.0..100.0, 0.0, Line;
        p::CABINET, "cabinet", 0.0..-1.0, 0.0, Pick(CABINETS);
    }
    "Pedals" {
        p::GATE, "gate", 0.0..100.0, 0.0, Line;
        p::SHUTS, "gate shuts in", 1.0..500.0, 15.0, Log;
        p::BOOST, "boost", 0.0..100.0, 0.0, Line;
        p::TIGHT, "boost tightens", 0.0..100.0, 60.0, Line;
        p::DIRT, "distortion", 0.0..-1.0, 0.0, Pick(DIRT);
        p::DIRT_MUCH, "distorts by", 0.0..100.0, 60.0, Line;
        p::DIRT_TONE, "distortion tone", 0.0..100.0, 50.0, Line;
        p::UNDER, "octave below", 0.0..100.0, 0.0, Line;
        p::WAH, "wah", 0.0..-1.0, 0.0, Pick(WAHS);
        p::TREADLE, "wah at", 0.0..100.0, 50.0, Line;
    }
    "Amplifier" {
        p::AMP, "amplifier", 0.0..-1.0, 0.0, Pick(AMP_NAMES);
        p::BASS, "bass", 0.0..100.0, 50.0, Line;
        p::MIDDLE, "middle", 0.0..100.0, 50.0, Line;
        p::TREBLE, "treble", 0.0..100.0, 50.0, Line;
        p::PRESENCE, "presence", 0.0..100.0, 50.0, Line;
        p::AMP_DEPTH, "depth", 0.0..100.0, 50.0, Line;
        p::MASTER, "master", 0.0..100.0, 50.0, Line;
        p::SAG, "sag", 0.0..200.0, 100.0, Line;
        p::CLEAN, "clean below", 0.0..800.0, 0.0, Line;
        p::MIC_EDGE, "microphone off the middle", 0.0..100.0, 35.0, Line;
        p::MIC_FAR, "microphone further off", 0.0..100.0, 15.0, Line;
        p::MIC_OTHER, "ribbon microphone", 0.0..100.0, 0.0, Line;
    }
    "Riffs and leads" {
        p::CHUG, "palm mutes", 0.0..-1.0, 0.0, Pick(CHUGS);
        p::CHUG_SHORT, "short is under", 30.0..1000.0, 260.0, Log;
        p::PALM_TOUCH, "harder opens the palm", 0.0..100.0, 0.0, Line;
        p::THUMP, "thump of the palm", 0.0..100.0, 0.0, Line;
        p::ONE_KEY, "one key plays", 0.0..-1.0, 0.0, Pick(ONE_KEYS);
        p::IN_KEY, "in the key of", 0.0..-1.0, 9.0, Pick(KEYS);
        p::OTHERS, "noise of the other strings", 0.0..100.0, 0.0, Line;
        p::SQUEAL, "squeals at partial", 0.0..16.0, 0.0, Whole;
        p::FEEDBACK, "feedback", 0.0..100.0, 0.0, Line;
        p::FEEDBACK_AT, "feeds back at", 0.0..-1.0, 0.0, Pick(HOWLS);
        p::FEEDBACK_AFTER, "feeds back after", 0.1..10.0, 1.0, Log;
        p::BAR, "bar goes down by", 0.0..24.0, 0.0, Whole;
        p::BEND_BY, "bends by", 0.5..5.0, 2.0, Line;
        p::BEND_TIME, "bends in", 0.02..2.0, 0.16, Log;
        p::GAUGE, "string gauge", 0.0..-1.0, 0.0, Pick(GAUGES);
        p::SWEEP, "sweeps a string in", 20.0..300.0, 70.0, Log;
    }
    "Players" {
        p::PLAYERS, "players", 1.0..16.0, 1.0, Whole;
        p::APART, "players apart", 0.0..60.0, 12.0, Line;
        p::LOOSE, "players loose", 0.0..100.0, 50.0, Line;
        p::DIVIDE, "who plays what", 0.0..-1.0, 0.0, Pick(DIVIDES);
        p::SEATING, "players sit", 0.0..-1.0, 0.0, Pick(SEAT_NAMES);
        p::DEPTH, "front to back", 0.0..300.0, 100.0, Line;
        p::UNLIKE, "instruments unlike", 0.0..200.0, 100.0, Line;
        p::EACH, "each heard as", 1.0..3.0, 1.0, Whole;
        p::KIND, "players are", 0.0..-1.0, 0.0, Pick(KIND_NAMES);
        p::WHO, "which people", 1.0..100.0, 1.0, Whole;
    }
    "Strumming hand" {
        p::HAND, "the right hand", 0.0..-1.0, 0.0, Pick(strum::MODES);
        p::HAND_PATTERN, "pattern", 0.0..-1.0, 2.0, Pick(PATTERN_NAMES);
        p::HAND_SPEED, "pattern goes", 0.0..-1.0, 1.0, Pick(strum::SPEEDS);
        p::HAND_SWING, "swing", 0.0..100.0, 0.0, Line;
        p::HAND_VOICE, "the left hand holds", 0.0..-1.0, 1.0, Pick(strum::VOICES);
        p::HAND_FRET, "hand at fret", 0.0..15.0, 0.0, Whole;
        p::HAND_ACCENT, "accents", 0.0..100.0, 50.0, Line;
        p::HAND_QUICK, "harder is quicker", 0.0..100.0, 60.0, Line;
        p::HAND_KEYS, "stroke keys from", 0.0..127.0, 72.0, Whole;
        p::HAND_UP, "upstrokes reach", 20.0..100.0, 65.0, Line;
    }
    "Wood and room" {
        p::TOP, "top", 0.0..-1.0, 0.0, Pick(TOP_NAMES);
        p::ROOM, "room", 0.0..-1.0, 0.0, Pick(ROOM_NAMES);
        p::ROOM_AMOUNT, "room amount", 0.0..100.0, 35.0, Line;
        p::ROOM_RING, "room rings", 30.0..300.0, 100.0, Log;
        p::ROOM_FAR, "listener far off", 0.0..100.0, 10.0, Line;
        p::HELD_RING, "held keys ring along", 0.0..-1.0, 0.0, Pick(&["No, as it was", "Yes"]);
        p::VIEW, "heard from", 0.0..-1.0, 0.0, Pick(&["The player's seat", "The audience"]);
        p::VOICED, "voiced", 0.0..-1.0, 0.0, Pick(&["As it was", "Again, 2026"]);
        p::BOW_SOFT, "a softer bow is darker", 0.0..100.0, 0.0, Line;
    }
};

impl Spec {
    fn top(&self) -> f32 {
        match self.kind {
            Pick(names) => names.len() as f32 - 1.0,
            _ => self.max,
        }
    }

    fn fit(&self, value: f32) -> f32 {
        let v = value.clamp(self.min, self.top());
        match self.kind {
            Whole | Pick(_) => v.round(),
            _ => v,
        }
    }
}

fn spec(id: u32) -> Option<&'static Spec> {
    SPECS.iter().find(|s| s.id == id)
}

/// Every parameter's value, by id.
#[derive(Clone, PartialEq, Debug)]
pub struct Values([f32; param::COUNT]);

impl Default for Values {
    fn default() -> Self {
        let mut v = [0.0; param::COUNT];
        for s in SPECS {
            v[s.id as usize] = s.rest;
        }
        Values(v)
    }
}

impl Values {
    pub fn get(&self, id: u32) -> f32 {
        self.0.get(id as usize).copied().unwrap_or(0.0)
    }

    /// Whether there is such a parameter and that was news to it.
    pub fn set(&mut self, id: u32, value: f32) -> bool {
        let Some(spec) = spec(id) else {
            return false;
        };
        if !value.is_finite() {
            return false;
        }
        let value = spec.fit(value);
        std::mem::replace(&mut self.0[id as usize], value) != value
    }

    pub fn infos(&self) -> Vec<ParamInfo> {
        SPECS
            .iter()
            .map(|s| {
                let value = self.get(s.id);
                let info = match s.kind {
                    Pick(names) => ParamInfo::choice(s.id, s.name, names, value),
                    _ => ParamInfo::new(s.id, s.name, s.min, s.max, value),
                };
                let info = match s.kind {
                    Log => info.log(),
                    Whole => info.step(),
                    _ => info,
                };
                info.with_default(s.rest).in_section(s.section)
            })
            .collect()
    }

    pub fn tool(&self) -> Tool {
        match self.get(p::TOOL) as u32 {
            0 => Tool::Finger,
            1 => Tool::Nail,
            2 => Tool::Pick,
            3 => Tool::Quill,
            4 => Tool::Thumb,
            5 => Tool::Hammer,
            6 => Tool::Tangent,
            7 => Tool::Bow,
            _ => Tool::Magnet,
        }
    }

    pub fn neck(&self) -> Neck {
        match self.get(param::NECK) as u32 {
            0 => Neck::Frets,
            1 => Neck::Fretless,
            _ => Neck::Slide,
        }
    }

    pub fn hands(&self) -> Hands {
        match self.get(p::HANDS) as u32 {
            0 => Hands::Neck,
            1 => Hands::Keys,
            _ => Hands::Any,
        }
    }

    /// The strings across the neck, with the capo on.
    pub fn strings(&self) -> OpenStrings {
        let mut s = OpenStrings::default();
        for n in 0..NECK_STRINGS as u32 {
            let open = self.get(p::STRING + n);
            if open > 0.0 {
                s.open[s.n] = open + self.get(p::CAPO);
                s.each[s.n] = Each {
                    off: 0.01 * self.get(p::STRING_CENTS + n),
                    db: self.get(p::STRING_LEVEL + n),
                    age: 0.01 * self.get(p::STRING_AGE + n),
                    side: 0.01 * self.get(p::STRING_PAN + n),
                };
                s.n += 1;
            }
        }
        if s.n == 0 {
            (s.open[0], s.n) = (40.0, 1);
        }
        s.drones = (self.get(p::DRONES) as usize).min(s.n - 1);
        s
    }

    /// The strings of the lowest and the highest part there is of an ensemble
    /// that has more than one kind of instrument.
    pub fn others(&self) -> (&'static [f32], &'static [f32]) {
        let kind = &KINDS[(self.get(p::KIND) as usize).min(KINDS.len() - 1)];
        match self.get(p::PLAYERS) > 1.0 {
            true => {
                let (first, last) = (kind.parts.first(), kind.parts.last());
                let of = |p: Option<&super::parts::Part>| p.map_or(&[][..], |p| p.strings);
                (of(last), of(first))
            }
            false => (&[], &[]),
        }
    }

    /// The highest note of a neck.
    pub fn highest(&self) -> u8 {
        let s = self.strings();
        let high = s.played().iter().fold(0.0f32, |a, b| a.max(*b)) + self.get(p::FRETS);
        (high - self.get(p::TRANSPOSE)).clamp(0.0, 127.0) as u8
    }

    /// The lowest note there is a string for, which is where the key switches
    /// have to stop.
    pub fn lowest(&self) -> u8 {
        match self.hands() {
            Hands::Neck => {
                let s = self.strings();
                let own = s.played().iter().chain(self.others().0);
                let low = own.fold(127.0f32, |a, b| a.min(*b));
                (low - self.get(p::TRANSPOSE)).clamp(0.0, 127.0) as u8
            }
            _ => self.get(p::LOWEST) as u8,
        }
    }
}

/// The open strings of a neck, in the order they lie.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct OpenStrings {
    pub open: [f32; NECK_STRINGS],
    /// What each of them is that the others are not.
    pub each: [Each; NECK_STRINGS],
    pub n: usize,
    /// How many of the first only sound along.
    pub drones: usize,
}

/// One string of a neck, where it is not like the rest.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Each {
    /// Semitones it is off by.
    pub off: f32,
    /// dB louder.
    pub db: f32,
    /// From new to dead, on top of how old they all are.
    pub age: f32,
    /// Further to the right, or to the left.
    pub side: f32,
}

impl Each {
    pub fn louder(&self) -> f32 {
        10f32.powf(self.db / 20.0)
    }
}

impl OpenStrings {
    pub fn played(&self) -> &[f32] {
        &self.open[self.drones..self.n]
    }
}

/// Where each parameter rests.
pub fn rest(id: u32) -> f32 {
    spec(id).map_or(0.0, |s| s.rest)
}

/// Whether there is one of this number, and what it can be.
pub fn span(id: u32) -> Option<(f32, f32)> {
    spec(id).map(|s| (s.min, s.top()))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Neck {
    Frets,
    Fretless,
    Slide,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Overlap {
    Ring,
    Slur,
    Line,
}

/// What a controller moves.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Does {
    Nothing,
    Vibrato,
    Louder,
    Bridge,
    Mute,
    Bend,
    Bar,
    Wah,
    Howl,
    /// Louder by a long way, and with more vibrato: what a section does.
    Swell,
}

/// What there is for riffs and leads: see `player/riff.rs`.
#[derive(Clone, PartialEq, Debug)]
pub struct Riffs {
    /// Which of [`CHUGS`], and how many seconds are short.
    pub chug: usize,
    pub short: f32,
    pub palm_touch: f32,
    pub thump: f32,
    /// Which of [`ONE_KEYS`], and of [`KEYS`].
    pub one_key: usize,
    pub in_key: usize,
    pub others: f32,
    pub squeal: f32,
    pub howl: f32,
    /// Which partial, or 0 for the nearest.
    pub howl_at: usize,
    pub howl_after: f32,
    pub bar: f32,
    pub bend_by: f32,
    pub bend_time: f32,
    pub sweep: f32,
}

impl Riffs {
    fn read(v: &Values) -> Riffs {
        let percent = |id: u32| v.get(id) / 100.0;
        let whole = |id: u32| v.get(id) as usize;
        Riffs {
            chug: whole(p::CHUG),
            short: v.get(p::CHUG_SHORT) / 1000.0,
            palm_touch: percent(p::PALM_TOUCH),
            thump: percent(p::THUMP),
            one_key: whole(p::ONE_KEY),
            in_key: whole(p::IN_KEY),
            others: percent(p::OTHERS),
            squeal: v.get(p::SQUEAL),
            howl: percent(p::FEEDBACK),
            howl_at: whole(p::FEEDBACK_AT),
            howl_after: v.get(p::FEEDBACK_AFTER),
            bar: v.get(p::BAR),
            bend_by: v.get(p::BEND_BY),
            bend_time: v.get(p::BEND_TIME),
            sweep: v.get(p::SWEEP) / 1000.0,
        }
    }
}

/// How much stiffer the strings of this gauge are than the ones it was made with,
/// tuned as they are, and how much further a hard stroke pulls them sharp.
///
/// What is stiff about a string is its core, by the fourth power of how thick it
/// is against how hard it is pulled, and pulling is by its weight and by its
/// pitch, both squared (Fletcher 1964). So thicker strings are stiffer, and the
/// same ones let down are stiffer and slacker too. Against a set of ten in the
/// usual tuning, whose lowest string is E.
fn gauged(v: &Values) -> (f32, f32) {
    let gauge = v.get(p::GAUGE);
    if gauge < 0.5 {
        return (1.0, 1.0);
    }
    let s = v.strings();
    let low = s.played().iter().fold(127.0f32, |a, b| a.min(*b));
    // A string more is there so that it need not be let down.
    let usual = match (s.played().len(), low < 32.5) {
        (0..=4, true) => 28.0,
        (5, true) => 23.0,
        (0..=6, _) => 40.0,
        (7, _) => 35.0,
        _ => 30.0,
    };
    let down = usual - low;
    let thick = match gauge as usize {
        // As thick as keeps most of the pull: a hundredth of an inch heavier for
        // every two semitones or so.
        6 => (1.0 + 0.055 * down).clamp(0.9, 1.4),
        n => (n as f32 + 8.0) / 10.0,
    };
    let pull = thick * thick * 2f32.powf(-down / 6.0);
    (
        (thick.powi(4) / pull).clamp(0.3, 6.0),
        (1.0 / pull).clamp(0.3, 5.0),
    )
}

/// Everything, worked out once when any of it moves.
#[derive(Clone, PartialEq, Debug)]
pub struct Settings {
    pub volume: f32,
    pub pan: f32,
    pub width: f32,
    /// Semitones.
    pub tune: f32,
    pub transpose: f32,
    pub dynamics: f32,
    pub touch: f32,
    pub human: f32,
    /// Semitones an octave.
    pub stretch: f32,
    /// dB an octave.
    pub balance: f32,

    pub ring: f32,
    pub ring_key: f32,
    pub highs: f32,
    pub highs_key: f32,
    pub stiff: f32,
    pub stiff_key: f32,
    pub strands: usize,
    /// Semitones.
    pub split: f32,
    pub octaves: usize,
    pub join: f32,
    pub swing: f32,
    /// Semitones.
    pub give: f32,
    pub stopped: f32,
    pub single_below: f32,
    /// Which of [`STRUNG`]: 0 for what the sliders say.
    pub strung: usize,
    /// How old the strings are, from new to dead.
    pub age: f32,

    pub tool: Tool,
    pub place: f32,
    pub hard: f32,
    pub scrape: f32,
    pub weight: f32,
    pub weight_key: f32,
    pub hard_key: f32,
    pub place_key: f32,
    pub action: f32,
    pub rattle: f32,
    pub knock: f32,

    pub bow_speed: f32,
    pub bow_pressure: f32,
    pub bow_soft: f32,
    pub bite: f32,
    pub hair: f32,
    pub swell: f32,
    pub lift: f32,

    pub hands: Hands,
    pub neck: Neck,
    pub frets: f32,
    pub strings: OpenStrings,
    pub overlap: Overlap,
    /// Seconds within which keys are a chord and no line.
    pub slur_together: f32,
    /// The hardest a note may be struck and still be slurred.
    pub slur_below: f32,
    /// Semitones a slur reaches, or nothing for what is usual.
    pub slur_reach: f32,
    pub slide: f32,
    pub way: Manner,
    pub switches: bool,
    pub strum: f32,
    pub stroke: u8,
    pub repeat: f32,
    pub trill: f32,
    pub bend_range: f32,
    pub wheel: Does,
    pub pressure: Does,

    pub vibrato: f32,
    pub vibrato_rate: f32,
    pub vibrato_wait: f32,
    pub vibrato_grow: f32,
    pub vibrato_up: bool,
    pub vibrato_most: f32,

    pub lowest: u8,
    pub highest: u8,
    pub release: f32,
    pub undamped: f32,
    pub palm: f32,
    pub clatter: f32,
    /// The pedal can be half down.
    pub half_pedal: bool,
    pub pedal_noise: f32,

    pub buzz: f32,
    pub buzz_place: f32,
    pub buzz_gap: f32,
    pub bolt: f32,
    pub bolt_place: f32,

    pub sympathy: f32,
    /// Whether a key that is held down has its strings ring along.
    pub held_rings: bool,
    /// A piano's keys voiced again: see `scale::revoiced`.
    pub voiced: bool,
    /// What the keys are from left to right, beside what the player has: 1
    /// from the stool, and less and the other way round from the audience,
    /// who see the instrument from its side with the bass further off.
    pub view: f32,
    pub extra: usize,
    pub extra_from: f32,
    pub extra_scale: &'static [u8],
    pub extra_ring: f32,
    pub extra_level: f32,
    pub extra_buzz: f32,

    pub body: Shape,
    pub electric: bool,
    pub magnet: f32,
    pub slant: f32,
    pub pickups: [(f32, f32); 2],
    pub coil: Coil,
    pub rig: Rig,
    pub people: People,
    pub riffs: Riffs,
    pub hand: strum::Set,
    pub room: room::Shape,
}

/// Who plays it, if it is more than one.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct People {
    pub count: usize,
    /// Semitones out of tune, as a standard deviation.
    pub apart: f32,
    /// 0 for a machine, 0.5 for professionals, 1 for amateurs.
    pub loose: f32,
    pub divided: bool,
    pub seats: Seats,
    /// Times as far behind each other as they would sit.
    pub deep: f32,
    /// Times as different from each other as their instruments would be.
    pub unlike: f32,
    /// How many each is heard as, one of them played and the rest made of it.
    pub each: usize,
    /// Which of [`KINDS`].
    pub kind: usize,
    pub who: u32,
}

impl Settings {
    pub fn read(v: &Values) -> Settings {
        let is = |id: u32| v.get(id) > 0.5;
        let percent = |id: u32| v.get(id) / 100.0;
        let whole = |id: u32| v.get(id) as usize;
        let does = |id: u32| match whole(id) {
            1 => Does::Vibrato,
            2 => Does::Louder,
            3 => Does::Bridge,
            4 => Does::Mute,
            5 => Does::Bend,
            6 => Does::Bar,
            7 => Does::Wah,
            8 => Does::Howl,
            9 => Does::Swell,
            _ => Does::Nothing,
        };
        let coil = whole(p::PICKUP);
        let mix = percent(p::PICKUP_MIX);
        let (stiffer, slacker) = gauged(v);
        Settings {
            volume: crate::db2lin(v.get(p::VOLUME)),
            pan: percent(p::PAN),
            width: percent(p::WIDTH),
            tune: percent(p::TUNE),
            transpose: v.get(p::TRANSPOSE),
            dynamics: percent(p::DYNAMICS),
            touch: percent(p::TOUCH),
            human: percent(p::HUMAN),
            stretch: percent(p::STRETCH),
            balance: v.get(p::BALANCE),
            ring: v.get(p::RING),
            ring_key: percent(p::RING_KEY),
            highs: v.get(p::HIGHS),
            highs_key: percent(p::HIGHS_KEY),
            stiff: v.get(p::STIFF) * 1e-4 * stiffer,
            stiff_key: percent(p::STIFF_KEY),
            strands: whole(p::STRANDS),
            split: percent(p::SPLIT),
            octaves: whole(p::OCTAVES),
            join: percent(p::JOIN),
            swing: percent(p::SWING),
            give: percent(p::GIVE) * slacker,
            stopped: percent(p::STOPPED),
            single_below: v.get(p::SINGLE_BELOW),
            strung: whole(p::STRUNG),
            age: percent(p::AGE),
            tool: v.tool(),
            place: percent(p::PLACE),
            hard: percent(p::HARD),
            scrape: percent(p::SCRAPE),
            weight: v.get(p::WEIGHT),
            weight_key: percent(p::WEIGHT_KEY),
            hard_key: percent(p::HARD_KEY),
            place_key: percent(p::PLACE_KEY),
            action: percent(p::ACTION),
            rattle: percent(p::RATTLE),
            knock: percent(p::KNOCK),
            bow_speed: v.get(p::BOW_SPEED),
            bow_pressure: percent(p::BOW_PRESSURE),
            bow_soft: percent(p::BOW_SOFT),
            bite: percent(p::BITE),
            hair: percent(p::HAIR),
            swell: v.get(p::SWELL),
            lift: v.get(p::LIFT),
            hands: v.hands(),
            neck: match whole(p::NECK) {
                0 => Neck::Frets,
                1 => Neck::Fretless,
                _ => Neck::Slide,
            },
            frets: v.get(p::FRETS),
            strings: v.strings(),
            overlap: match whole(p::OVERLAP) {
                0 => Overlap::Ring,
                1 => Overlap::Slur,
                _ => Overlap::Line,
            },
            slur_together: 0.001 * v.get(p::SLUR_TOGETHER),
            slur_below: percent(p::SLUR_BELOW),
            slur_reach: v.get(p::SLUR_REACH),
            slide: v.get(p::SLIDE),
            way: Manner::of(whole(p::WAY)),
            switches: is(p::SWITCHES),
            strum: v.get(p::STRUM) / 1000.0,
            stroke: whole(p::STROKE) as u8,
            repeat: v.get(p::REPEAT),
            trill: v.get(p::TRILL),
            bend_range: v.get(p::BEND_RANGE),
            wheel: does(p::WHEEL),
            pressure: does(p::PRESSURE),
            vibrato: percent(p::VIBRATO),
            vibrato_rate: v.get(p::VIBRATO_RATE),
            vibrato_wait: v.get(p::VIBRATO_WAIT),
            vibrato_grow: v.get(p::VIBRATO_GROW),
            vibrato_up: is(p::VIBRATO_WAY),
            vibrato_most: percent(p::VIBRATO_MOST),
            lowest: whole(p::LOWEST) as u8,
            highest: whole(p::HIGHEST).max(whole(p::LOWEST)) as u8,
            release: v.get(p::RELEASE),
            undamped: v.get(p::UNDAMPED),
            palm: percent(p::PALM),
            clatter: percent(p::CLATTER),
            half_pedal: is(p::PEDALLING),
            pedal_noise: percent(p::PEDAL_NOISE),
            buzz: percent(p::BUZZ),
            buzz_place: percent(p::BUZZ_PLACE),
            buzz_gap: percent(p::BUZZ_GAP) * 0.1,
            bolt: percent(p::BOLT),
            bolt_place: percent(p::BOLT_PLACE),
            sympathy: percent(p::SYMPATHY),
            held_rings: whole(p::HELD_RING) > 0,
            voiced: whole(p::VOICED) > 0,
            view: if whole(p::VIEW) > 0 { -0.35 } else { 1.0 },
            extra: whole(p::EXTRA).min(EXTRAS),
            extra_from: v.get(p::EXTRA_FROM),
            extra_scale: SCALES[whole(p::EXTRA_SCALE)].1,
            extra_ring: v.get(p::EXTRA_RING),
            extra_level: percent(p::EXTRA_LEVEL),
            extra_buzz: percent(p::EXTRA_BUZZ),
            body: Shape {
                kind: whole(p::BODY).min(WOODS.len() - 1),
                amount: percent(p::BODY_AMOUNT),
                size: percent(p::BODY_SIZE),
                ring: percent(p::BODY_RING),
                tilt: v.get(p::TILT),
                mute: percent(p::MUTE),
                top: whole(p::TOP) > 0,
            },
            electric: coil > 0,
            magnet: percent(p::MAGNET),
            slant: percent(p::SLANT),
            pickups: [
                (percent(p::PICKUP_1), 1.0 - mix),
                (percent(p::PICKUP_2), mix),
            ],
            coil: Coil {
                kind: coil,
                tone: percent(p::TONE),
            },
            rig: Rig {
                pedals: Pedals {
                    gate: percent(p::GATE),
                    shuts: v.get(p::SHUTS) / 1000.0,
                    boost: percent(p::BOOST),
                    tight: percent(p::TIGHT),
                    dirt: whole(p::DIRT),
                    much: percent(p::DIRT_MUCH),
                    tone: percent(p::DIRT_TONE),
                    under: percent(p::UNDER),
                    wah: whole(p::WAH),
                    treadle: percent(p::TREADLE),
                },
                amp: Knobs {
                    kind: whole(p::AMP),
                    gain: percent(p::DRIVE),
                    bass: percent(p::BASS),
                    middle: percent(p::MIDDLE),
                    treble: percent(p::TREBLE),
                    presence: percent(p::PRESENCE),
                    depth: percent(p::AMP_DEPTH),
                    master: percent(p::MASTER),
                    sag: percent(p::SAG),
                },
                mic: Mic {
                    cabinet: whole(p::CABINET),
                    edge: percent(p::MIC_EDGE),
                    far: percent(p::MIC_FAR),
                    other: percent(p::MIC_OTHER),
                    loose: 0.0,
                },
                clean: v.get(p::CLEAN),
            },
            people: People {
                count: whole(p::PLAYERS).clamp(1, PLAYERS),
                apart: 0.7 * percent(p::APART),
                loose: percent(p::LOOSE),
                divided: is(p::DIVIDE),
                seats: SEATINGS[whole(p::SEATING).min(SEATINGS.len() - 1)].1,
                deep: percent(p::DEPTH),
                unlike: percent(p::UNLIKE),
                each: whole(p::EACH),
                kind: whole(p::KIND).min(KINDS.len() - 1),
                who: whole(p::WHO) as u32,
            },
            riffs: Riffs::read(v),
            room: room::Shape {
                kind: whole(p::ROOM).min(room::ROOMS.len() - 1),
                amount: percent(p::ROOM_AMOUNT),
                ring: percent(p::ROOM_RING),
                far: percent(p::ROOM_FAR),
            },
            hand: strum::Set {
                mode: match whole(p::HAND) {
                    0 => strum::Mode::Off,
                    1 => strum::Mode::Struck,
                    2 => strum::Mode::Pattern,
                    _ => strum::Mode::Keys,
                },
                pattern: whole(p::HAND_PATTERN).min(PATTERNS.len() - 1),
                speed: [0.5, 1.0, 2.0][whole(p::HAND_SPEED).min(2)],
                swing: percent(p::HAND_SWING),
                full: is(p::HAND_VOICE),
                fret: v.get(p::HAND_FRET),
                accent: percent(p::HAND_ACCENT),
                quick: percent(p::HAND_QUICK),
                keys: whole(p::HAND_KEYS) as u8,
                up: percent(p::HAND_UP),
                gap: v.get(p::STRUM) / 1000.0,
                stroke: whole(p::STROKE) as u8,
                human: percent(p::HUMAN),
                frets: v.get(p::FRETS),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::amp::AMPS;
    use super::*;

    #[test]
    fn the_names_of_the_bodies_and_the_amplifiers_are_theirs() {
        let names: Vec<_> = WOODS.iter().map(|w| w.name).collect();
        assert_eq!(names, WOOD_NAMES);
        let names: Vec<_> = AMPS.iter().map(|a| a.name).collect();
        assert_eq!(names, AMP_NAMES);
        let names: Vec<_> = room::ROOMS.iter().map(|r| r.name).collect();
        assert_eq!(names, ROOM_NAMES);
    }

    #[test]
    fn every_parameter_has_a_number_of_its_own_and_rests_where_it_may() {
        let mut seen = std::collections::BTreeSet::new();
        for s in SPECS {
            assert!(seen.insert(s.id), "{} has another's number", s.name);
            assert!((s.id as usize) < param::COUNT);
            assert!(s.rest >= s.min && s.rest <= s.top(), "{}", s.name);
        }
        let names: std::collections::BTreeSet<_> = SPECS.iter().map(|s| s.name).collect();
        assert_eq!(names.len(), SPECS.len(), "two of one name");
    }
}
