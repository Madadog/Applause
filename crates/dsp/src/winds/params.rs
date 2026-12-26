//! **Everything that can be set**, and what it comes to.
//!
//! An instrument here is nothing but where these stand
//! ([`instruments`](super::instruments)). The numbers of the parameters are
//! saved in projects and are permanent: a new one goes into a gap or at the
//! end, and what it rests at is what everything saved without it sounded like.

use applause_plugin::ParamInfo;

use super::bell::{Hill, Shape, MUTES};
use super::parts::KINDS_ARE;
use super::tube::{Blown, Bore, Make};
use super::ways::{Manner, WAYS};
use crate::crowd::Seats;
use crate::strings::room;

/// The numbers of the parameters. Permanent.
pub mod param {
    pub const VOLUME: u32 = 0;
    pub const PAN: u32 = 1;
    pub const WIDTH: u32 = 2;
    pub const TUNE: u32 = 3;
    pub const TRANSPOSE: u32 = 4;
    pub const DYNAMICS: u32 = 5;
    pub const TOUCH: u32 = 6;
    pub const HUMAN: u32 = 7;
    pub const BALANCE: u32 = 8;
    pub const LOWEST: u32 = 9;
    pub const HIGHEST: u32 = 10;

    pub const BLOWN: u32 = 16;
    pub const OPENING: u32 = 17;
    pub const STIFF: u32 = 18;
    pub const HOLD: u32 = 19;
    pub const EDGE: u32 = 20;
    pub const BLOWS: u32 = 21;
    pub const AIR: u32 = 22;
    pub const HISS: u32 = 23;
    pub const ATTACK: u32 = 24;
    pub const TONGUE: u32 = 25;
    pub const CHIFF: u32 = 26;
    pub const BELOW: u32 = 27;
    pub const SHARP: u32 = 28;
    pub const RELEASE: u32 = 29;

    pub const BORE: u32 = 32;
    pub const CONE: u32 = 33;
    pub const KEEPS: u32 = 34;
    pub const CUTOFF: u32 = 35;
    pub const TUBE: u32 = 36;
    pub const SPAN: u32 = 37;
    pub const MOVES: u32 = 38;
    pub const SLUR: u32 = 39;
    pub const CLICKS: u32 = 40;
    pub const BRASSY: u32 = 41;

    /// Three hills: how high up and how high, two numbers each.
    pub const HILL: u32 = 48;
    pub const NARROW: u32 = 54;
    pub const TONE: u32 = 55;
    pub const BUZZ: u32 = 56;
    pub const MUTE: u32 = 57;
    pub const HAND: u32 = 58;

    pub const OVERLAP: u32 = 64;
    pub const TOGETHER: u32 = 65;
    pub const WAY: u32 = 66;
    pub const SWITCHES: u32 = 67;
    pub const SWITCH_FROM: u32 = 68;
    pub const WHEEL: u32 = 69;
    pub const PRESSURE: u32 = 70;
    pub const BEND_RANGE: u32 = 71;
    pub const SLIDE: u32 = 72;
    pub const SHORT: u32 = 73;
    pub const REPEAT: u32 = 74;
    pub const TRILL: u32 = 75;
    pub const FALL: u32 = 76;
    pub const FLUTTER: u32 = 77;
    pub const GROWL: u32 = 78;
    pub const SUBTONE: u32 = 79;

    pub const VIBRATO: u32 = 80;
    pub const VIBRATO_LOUD: u32 = 81;
    pub const VIBRATO_RATE: u32 = 82;
    pub const VIBRATO_WAIT: u32 = 83;
    pub const VIBRATO_GROW: u32 = 84;

    pub const PLAYERS: u32 = 96;
    pub const APART: u32 = 97;
    pub const LOOSE: u32 = 98;
    pub const SEATING: u32 = 99;
    pub const DEPTH: u32 = 100;
    pub const UNLIKE: u32 = 101;
    pub const EACH: u32 = 102;
    pub const KIND: u32 = 103;
    pub const WHO: u32 = 104;

    pub const ROOM: u32 = 112;
    pub const ROOM_AMOUNT: u32 = 113;
    pub const ROOM_RING: u32 = 114;
    pub const ROOM_FAR: u32 = 115;

    pub const COUNT: usize = 128;
}

/// Who can play at once.
pub const PLAYERS: usize = 16;

/// What sets it going, in the order of the parameter.
pub const BLOWNS: &[&str] = &["Single reed", "Double reed", "Lips", "Breath over an edge"];

pub const BORES: &[&str] = &[
    "Shut at one end",
    "Cone",
    "Open at both ends",
    "Brass, with a bell",
    "A vessel",
];

/// How the tube is made longer and shorter.
pub const MECHANISMS: &[&str] = &["Holes", "Keys", "Valves", "Slide", "Nothing"];

pub const OVERLAPS: &[&str] = &["slur in one line", "tongued, in one line", "sound together"];

/// What a controller moves.
pub const DOES: &[&str] = &[
    "nothing",
    "vibrato",
    "louder",
    "growl",
    "flutter",
    "the hand over the bell",
    "bend down",
    "more air",
    "brassier",
];

pub const SEATINGS: &[(&str, Seats)] = &[
    ("side by side", Seats::Across),
    ("left and right", Seats::Sides),
    ("in desks", Seats::Desks),
    ("in three rows", Seats::Rows(3)),
];

const ON: &[&str] = &["off", "on"];
const ROOM_NAMES: &[&str] = &[
    "None",
    "Booth",
    "Room",
    "Chamber",
    "Hall",
    "Stage",
    "Concert Hall",
];

/// The names in a list of things that have one, for a list to pick from.
macro_rules! names {
    ($of:expr, $field:tt) => {{
        const N: usize = $of.len();
        const OUT: [&str; N] = {
            let mut out = [""; N];
            let mut k = 0;
            while k < N {
                out[k] = $of[k].$field;
                k += 1;
            }
            out
        };
        &OUT
    }};
}

const SEAT_NAMES: &[&str] = names!(SEATINGS, 0);
const KIND_NAMES: &[&str] = names!(KINDS_ARE, name);
const WAY_NAMES: &[&str] = names!(WAYS, word);
const MUTE_NAMES: &[&str] = names!(MUTES, name);

/// What kind of control one is.
#[derive(Clone, Copy, PartialEq)]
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
        p::VOLUME, "volume", -48.0..24.0, 0.0, Line;
        p::PAN, "pan", -100.0..100.0, 0.0, Line;
        p::WIDTH, "width", 0.0..100.0, 60.0, Line;
        p::TUNE, "tune", -100.0..100.0, 0.0, Line;
        p::TRANSPOSE, "transpose", -36.0..36.0, 0.0, Whole;
        p::DYNAMICS, "velocity to loudness", 0.0..100.0, 60.0, Line;
        p::TOUCH, "velocity to brightness", 0.0..100.0, 80.0, Line;
        p::HUMAN, "unevenness", 0.0..100.0, 25.0, Line;
        p::BALANCE, "louder higher up", -6.0..6.0, 0.0, Line;
        p::LOWEST, "lowest key", 0.0..127.0, 50.0, Whole;
        p::HIGHEST, "highest key", 0.0..127.0, 91.0, Whole;
    }
    "Mouth" {
        p::BLOWN, "blown with", 0.0..-1.0, 0.0, Pick(BLOWNS);
        p::BLOWS, "blown harder", -50.0..50.0, 0.0, Line;
        p::OPENING, "mouth open", 0.0..100.0, 50.0, Line;
        p::STIFF, "reed sings at", 500.0..8000.0, 2500.0, Log;
        p::HOLD, "held to the note", 0.0..100.0, 100.0, Line;
        p::EDGE, "aimed past the edge", 0.0..100.0, 30.0, Line;
        p::AIR, "breath in the note", 0.0..100.0, 15.0, Line;
        p::HISS, "breath beside it", 0.0..100.0, 10.0, Line;
        p::ATTACK, "speaks in", 1.0..500.0, 14.0, Log;
        p::TONGUE, "tongue", 0.0..100.0, 35.0, Line;
        p::CHIFF, "chiff", 0.0..100.0, 0.0, Line;
        p::BELOW, "begins flat by", 0.0..200.0, 10.0, Line;
        p::SHARP, "sharper when loud", -50.0..50.0, 0.0, Line;
        p::RELEASE, "ends in", 5.0..2000.0, 45.0, Log;
    }
    "Tube" {
        p::BORE, "tube", 0.0..-1.0, 0.0, Pick(BORES);
        p::CONE, "cone sings at", 100.0..3000.0, 600.0, Log;
        p::KEEPS, "wave kept", 30.0..99.0, 95.0, Line;
        p::CUTOFF, "end lets out from", 100.0..8000.0, 1500.0, Log;
        p::TUBE, "all shut sounds", 0.0..108.0, 50.0, Whole;
        p::SPAN, "shortened by", 0.0..48.0, 18.0, Whole;
        p::MOVES, "with", 0.0..-1.0, 1.0, Pick(MECHANISMS);
        p::SLUR, "slurs in", 1.0..500.0, 12.0, Log;
        p::CLICKS, "noise of the keys", 0.0..100.0, 12.0, Line;
        p::BRASSY, "blares when loud", 0.0..200.0, 0.0, Line;
    }
    "Bell" {
        p::HILL, "hill 1 at", 100.0..8000.0, 500.0, Log;
        p::HILL + 1, "hill 1", -18.0..18.0, 0.0, Line;
        p::HILL + 2, "hill 2 at", 100.0..8000.0, 1500.0, Log;
        p::HILL + 3, "hill 2", -18.0..18.0, 0.0, Line;
        p::HILL + 4, "hill 3 at", 100.0..8000.0, 3000.0, Log;
        p::HILL + 5, "hill 3", -18.0..18.0, 0.0, Line;
        p::NARROW, "hills are narrow", 0.3..8.0, 1.4, Log;
        p::TONE, "tone", -100.0..100.0, 0.0, Line;
        p::BUZZ, "buzzes", 0.0..100.0, 0.0, Line;
        p::MUTE, "mute", 0.0..-1.0, 0.0, Pick(MUTE_NAMES);
        p::HAND, "hand open", 0.0..100.0, 60.0, Line;
    }
    "Playing" {
        p::OVERLAP, "notes that overlap", 0.0..-1.0, 0.0, Pick(OVERLAPS);
        p::TOGETHER, "a chord if within", 0.0..200.0, 30.0, Line;
        p::WAY, "played", 0.0..-1.0, 0.0, Pick(WAY_NAMES);
        p::SWITCHES, "key switches", 0.0..-1.0, 1.0, Pick(ON);
        p::SWITCH_FROM, "key switches from", 0.0..108.0, 0.0, Whole;
        p::WHEEL, "wheel", 0.0..-1.0, 1.0, Pick(DOES);
        p::PRESSURE, "pressure", 0.0..-1.0, 2.0, Pick(DOES);
        p::BEND_RANGE, "bend range", 0.0..24.0, 2.0, Whole;
        p::SLIDE, "slide time", 0.01..1.0, 0.12, Log;
        p::SHORT, "short is", 30.0..400.0, 110.0, Log;
        p::REPEAT, "double tongue rate", 3.0..25.0, 11.0, Log;
        p::TRILL, "trill rate", 2.0..20.0, 7.0, Log;
        p::FALL, "falls by", 1.0..24.0, 7.0, Whole;
        p::FLUTTER, "flutter", 0.0..100.0, 0.0, Line;
        p::GROWL, "growl", 0.0..100.0, 0.0, Line;
        p::SUBTONE, "subtone", 0.0..100.0, 0.0, Line;
    }
    "Vibrato" {
        p::VIBRATO, "vibrato", 0.0..100.0, 12.0, Line;
        p::VIBRATO_LOUD, "vibrato of the breath", 0.0..12.0, 1.0, Line;
        p::VIBRATO_RATE, "vibrato rate", 0.5..12.0, 5.2, Log;
        p::VIBRATO_WAIT, "vibrato after", 0.0..3.0, 0.3, Line;
        p::VIBRATO_GROW, "vibrato grows over", 0.01..3.0, 0.5, Log;
    }
    "Players" {
        p::PLAYERS, "players", 1.0..16.0, 1.0, Whole;
        p::APART, "players apart", 0.0..60.0, 10.0, Line;
        p::LOOSE, "players loose", 0.0..100.0, 45.0, Line;
        p::SEATING, "players sit", 0.0..-1.0, 0.0, Pick(SEAT_NAMES);
        p::DEPTH, "front to back", 0.0..300.0, 100.0, Line;
        p::UNLIKE, "instruments unlike", 0.0..200.0, 100.0, Line;
        p::EACH, "each heard as", 1.0..3.0, 1.0, Whole;
        p::KIND, "players are", 0.0..-1.0, 0.0, Pick(KIND_NAMES);
        p::WHO, "which people", 1.0..100.0, 1.0, Whole;
    }
    "Room" {
        p::ROOM, "room", 0.0..-1.0, 0.0, Pick(ROOM_NAMES);
        p::ROOM_AMOUNT, "room amount", 0.0..100.0, 35.0, Line;
        p::ROOM_RING, "room rings", 30.0..300.0, 100.0, Log;
        p::ROOM_FAR, "listener far off", 0.0..100.0, 10.0, Line;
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
    /// These, and everything else where it rests.
    pub fn of(params: &[(u32, f32)]) -> Values {
        let mut v = Values::default();
        for &(id, x) in params {
            v.set(id, x);
        }
        v
    }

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

    /// **What somebody else in the ensemble plays**: `theirs`, moved as far as
    /// this has been moved away from `first`, the instrument everybody's
    /// parameters are about. So whatever is turned is turned for all of them,
    /// and an oboe among flutes is still an oboe.
    pub fn as_played_by(&self, first: &Values, theirs: &Values) -> Values {
        let mut out = theirs.clone();
        for s in SPECS {
            let at = s.id as usize;
            if !its_own(s.id) {
                out.0[at] = self.0[at];
                continue;
            }
            let (now, was, own) = (self.0[at], first.0[at], theirs.0[at]);
            if now == was {
                continue;
            }
            out.0[at] = s.fit(match s.kind {
                Line | Whole => own + now - was,
                Log => own * now / was,
                Pick(_) => now,
            });
        }
        out
    }

    /// How many of the parameters that make it the instrument it is stand
    /// where `other` has them.
    pub fn in_common(&self, other: &Values) -> usize {
        let both = self.0.iter().zip(&other.0).enumerate();
        let same = both.filter(|(id, (a, b))| its_own(*id as u32) && a == b);
        same.count()
    }

    pub fn blown(&self) -> Blown {
        match self.get(p::BLOWN) as u32 {
            0 | 1 => Blown::Reed,
            2 => Blown::Lips,
            _ => Blown::Edge,
        }
    }

    pub fn bore(&self) -> Bore {
        match self.get(p::BORE) as u32 {
            0 => Bore::Closed,
            1 => Bore::Cone,
            2 => Bore::Open,
            3 => Bore::Flared,
            _ => Bore::Vessel,
        }
    }

    /// The first and the last key it has, whoever has it.
    pub fn range(&self) -> (u8, u8) {
        let kind = &KINDS_ARE[(self.get(p::KIND) as usize).min(KINDS_ARE.len() - 1)];
        let own = (self.get(p::LOWEST), self.get(p::HIGHEST));
        let (low, high) = match kind.parts.len() > 1 && self.get(p::PLAYERS) > 1.0 {
            false => own,
            true => {
                let low = kind.parts.iter().map(|p| p.home.0);
                let high = kind.parts.iter().map(|p| p.home.1);
                (
                    low.fold(127.0, f32::min).min(own.0),
                    high.fold(0.0, f32::max).max(own.1),
                )
            }
        };
        let over = self.get(p::TRANSPOSE);
        let key = |x: f32| (x - over).clamp(0.0, 127.0) as u8;
        (key(low), key(high.max(low)))
    }
}

/// Whether a parameter is about one instrument, and not about everybody or
/// about how it is played: the mouth, the tube, the bell and the vibrato, where
/// it is at home and how loud it is up there.
fn its_own(id: u32) -> bool {
    matches!(id, p::BALANCE..=p::HIGHEST | p::BLOWN..=p::HAND | p::VIBRATO..=p::VIBRATO_GROW)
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
pub enum Overlap {
    /// One line, slurred.
    Slur,
    /// One line, and the tongue between.
    Tongue,
    /// Somebody for every note.
    Together,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Does {
    Nothing,
    Vibrato,
    Louder,
    Growl,
    Flutter,
    Hand,
    Bend,
    Air,
    Brassy,
}

/// What the tube is made longer and shorter with.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Moves {
    Holes,
    Keys,
    Valves,
    Slide,
    Nothing,
}

/// Those who play.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct People {
    pub count: usize,
    /// Cents they are apart, and how good they are.
    pub apart: f32,
    pub loose: f32,
    pub seats: Seats,
    pub deep: f32,
    pub unlike: f32,
    pub each: usize,
    /// Which of [`KINDS`](super::parts::KINDS).
    pub kind: usize,
    pub who: u32,
}

/// What it all comes to, in the units the sound is worked out in.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Settings {
    pub volume: f32,
    pub pan: f32,
    pub width: f32,
    /// Semitones, tuning and all.
    pub transpose: f32,
    /// How many dB lie between the softest and the loudest, and how much of
    /// the difference in how hard it is blown there is.
    pub dynamics: f32,
    pub touch: f32,
    pub human: f32,
    /// dB an octave.
    pub balance: f32,
    pub lowest: f32,
    pub highest: f32,

    pub make: Make,
    pub blows: f32,
    pub air: f32,
    pub hiss: f32,
    /// Seconds.
    pub attack: f32,
    pub release: f32,
    pub tongue: f32,
    pub chiff: f32,
    /// Semitones.
    pub below: f32,
    pub sharp: f32,

    /// The lowest note there is with the whole tube, and how far up holes or
    /// valves bring it.
    pub tube: f32,
    pub span: f32,
    pub moves: Moves,
    pub slur: f32,
    pub clicks: f32,
    pub bell: Shape,

    pub overlap: Overlap,
    pub together: f32,
    pub way: Manner,
    pub wheel: Does,
    pub pressure: Does,
    pub bend_range: f32,
    pub slide: f32,
    pub short: f32,
    pub repeat: f32,
    pub trill: f32,
    pub fall: f32,
    pub flutter: f32,
    pub growl: f32,
    pub subtone: f32,

    /// Semitones, dB, turns a second and seconds.
    pub vibrato: f32,
    pub vibrato_loud: f32,
    pub vibrato_rate: f32,
    pub vibrato_wait: f32,
    pub vibrato_grow: f32,

    pub people: People,
    pub room: room::Shape,
}

impl Settings {
    pub fn read(v: &Values) -> Settings {
        let percent = |id: u32| v.get(id) / 100.0;
        let whole = |id: u32| v.get(id) as usize;
        let does = |id: u32| match v.get(id) as u32 {
            0 => Does::Nothing,
            1 => Does::Vibrato,
            2 => Does::Louder,
            3 => Does::Growl,
            4 => Does::Flutter,
            5 => Does::Hand,
            6 => Does::Bend,
            7 => Does::Air,
            _ => Does::Brassy,
        };
        let narrow = v.get(p::NARROW);
        let hills: [Hill; 3] = std::array::from_fn(|k| {
            let at = p::HILL + 2 * k as u32;
            (v.get(at), narrow, v.get(at + 1))
        });
        Settings {
            volume: crate::db2lin(v.get(p::VOLUME)),
            pan: percent(p::PAN),
            width: percent(p::WIDTH),
            transpose: v.get(p::TRANSPOSE) + percent(p::TUNE),
            dynamics: 0.42 * v.get(p::DYNAMICS),
            touch: percent(p::TOUCH),
            human: percent(p::HUMAN),
            balance: v.get(p::BALANCE),
            lowest: v.get(p::LOWEST),
            highest: v.get(p::HIGHEST).max(v.get(p::LOWEST)),
            make: Make {
                blown: v.blown(),
                bore: v.bore(),
                opening: percent(p::OPENING),
                stiff: v.get(p::STIFF),
                hold: percent(p::HOLD),
                edge: 2.0 * percent(p::EDGE),
                cone: v.get(p::CONE),
                keeps: percent(p::KEEPS),
                cutoff: v.get(p::CUTOFF),
                brassy: percent(p::BRASSY),
            },
            blows: percent(p::BLOWS),
            air: percent(p::AIR),
            hiss: percent(p::HISS),
            attack: v.get(p::ATTACK) / 1000.0,
            release: v.get(p::RELEASE) / 1000.0,
            tongue: percent(p::TONGUE),
            chiff: percent(p::CHIFF),
            below: percent(p::BELOW),
            sharp: percent(p::SHARP),
            tube: v.get(p::TUBE),
            span: v.get(p::SPAN),
            moves: match v.get(p::MOVES) as u32 {
                0 => Moves::Holes,
                1 => Moves::Keys,
                2 => Moves::Valves,
                3 => Moves::Slide,
                _ => Moves::Nothing,
            },
            slur: v.get(p::SLUR) / 1000.0,
            clicks: percent(p::CLICKS),
            bell: Shape {
                hills,
                tone: 0.15 * v.get(p::TONE),
                buzz: percent(p::BUZZ),
                mute: whole(p::MUTE),
                hand: percent(p::HAND),
            },
            overlap: match v.get(p::OVERLAP) as u32 {
                0 => Overlap::Slur,
                1 => Overlap::Tongue,
                _ => Overlap::Together,
            },
            together: v.get(p::TOGETHER) / 1000.0,
            way: Manner::of(whole(p::WAY)),
            wheel: does(p::WHEEL),
            pressure: does(p::PRESSURE),
            bend_range: v.get(p::BEND_RANGE),
            slide: v.get(p::SLIDE),
            short: v.get(p::SHORT) / 1000.0,
            repeat: v.get(p::REPEAT),
            trill: v.get(p::TRILL),
            fall: v.get(p::FALL),
            flutter: percent(p::FLUTTER),
            growl: percent(p::GROWL),
            subtone: percent(p::SUBTONE),
            vibrato: percent(p::VIBRATO),
            vibrato_loud: v.get(p::VIBRATO_LOUD),
            vibrato_rate: v.get(p::VIBRATO_RATE),
            vibrato_wait: v.get(p::VIBRATO_WAIT),
            vibrato_grow: v.get(p::VIBRATO_GROW),
            people: People {
                count: whole(p::PLAYERS).clamp(1, PLAYERS),
                apart: percent(p::APART),
                loose: percent(p::LOOSE),
                seats: SEATINGS[whole(p::SEATING).min(SEATINGS.len() - 1)].1,
                deep: percent(p::DEPTH),
                unlike: percent(p::UNLIKE),
                each: whole(p::EACH).clamp(1, 3),
                kind: whole(p::KIND).min(KINDS_ARE.len() - 1),
                who: v.get(p::WHO) as u32,
            },
            room: room::Shape {
                kind: whole(p::ROOM),
                amount: percent(p::ROOM_AMOUNT),
                ring: percent(p::ROOM_RING),
                far: percent(p::ROOM_FAR),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_parameter_has_a_number_and_a_name_of_its_own() {
        for (n, s) in SPECS.iter().enumerate() {
            assert!((s.id as usize) < param::COUNT, "{}", s.name);
            for other in &SPECS[..n] {
                assert_ne!(s.id, other.id, "{} and {}", s.name, other.name);
                assert_ne!(s.name, other.name);
            }
            assert!((s.min..=s.top()).contains(&s.rest), "{}", s.name);
        }
        assert_eq!(ROOM_NAMES.len(), room::ROOMS.len());
        for (name, room) in ROOM_NAMES.iter().zip(room::ROOMS) {
            assert_eq!(*name, room.name);
        }
    }

    #[test]
    fn what_makes_no_sense_changes_nothing() {
        let mut v = Values::default();
        for x in [f32::NAN, f32::INFINITY] {
            assert!(!v.set(p::AIR, x));
        }
        assert!(!v.set(9999, 1.0));
        assert_eq!(v, Values::default());
        assert!(v.set(p::AIR, 1e9));
        assert_eq!(v.get(p::AIR), 100.0);
    }

    #[test]
    fn what_is_turned_is_turned_for_everybody_and_an_oboe_stays_one() {
        let first = Values::of(&[(p::AIR, 20.0), (p::STIFF, 2000.0), (p::BORE, 2.0)]);
        let oboe = Values::of(&[(p::AIR, 5.0), (p::STIFF, 4000.0), (p::BORE, 1.0)]);
        assert_eq!(first.as_played_by(&first, &oboe), oboe);
        let mut turned = first.clone();
        turned.set(p::AIR, 30.0);
        turned.set(p::STIFF, 1000.0);
        turned.set(p::WAY, 3.0);
        let hers = turned.as_played_by(&first, &oboe);
        assert_eq!(hers.get(p::AIR), 15.0);
        assert_eq!(hers.get(p::STIFF), 2000.0);
        assert_eq!((hers.get(p::BORE), hers.get(p::WAY)), (1.0, 3.0));
    }
}
