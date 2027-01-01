//! **The parameters**: their permanent numbers, what each spans and where it
//! rests.
//!
//! They are for the instrument as a whole. What belongs to one recording or to
//! one group of them (its keys, its loop, a drum's own decay) is in the
//! [map](super::map), of which there can be thousands.

use std::sync::LazyLock;

use applause_plugin::ParamInfo;

use super::filter::Kind as FilterKind;
use super::kernel::Care;
use super::made;
use super::matrix::{Dest, Source};
use crate::effects::lfo::{Shape as LfoShape, ROUNDS};
use crate::parts::pace;

/// Parameter ids. **Stable**: a saved project stores them, so never renumber.
/// In blocks, with room in each to grow.
pub mod param {
    pub const VOLUME: u32 = 0;
    pub const PAN: u32 = 1;
    pub const QUALITY: u32 = 2;
    /// What it plays while it has no recording of its own.
    pub const SOUND: u32 = 3;
    pub const TOUCH: u32 = 4;
    pub const START: u32 = 5;

    /// How far the recordings are moved, in semitones and cents…
    pub const PITCH: u32 = 8;
    pub const TUNE: u32 = 9;
    /// …and how far the keys are, which may play another recording.
    pub const TRANSPOSE: u32 = 10;
    pub const GLIDE: u32 = 11;
    pub const BEND: u32 = 12;
    pub const PLAY: u32 = 13;
    pub const VOICES: u32 = 14;
    /// What a key struck twice does to the first.
    pub const AGAIN: u32 = 15;

    /// Whether how fast a recording goes by is a matter of how high it is played.
    pub const LENGTH: u32 = 16;
    /// If it is not, how fast, and what tempo it was recorded at.
    pub const SPEED: u32 = 17;
    pub const RECORDED: u32 = 18;
    /// How long it is read in one go.
    pub const GRAIN: u32 = 19;

    pub const FILTER: u32 = 32;
    pub const CUTOFF: u32 = 33;
    pub const RESONANCE: u32 = 34;
    pub const KEY_CUTOFF: u32 = 35;
    pub const ENV_CUTOFF: u32 = 36;
    pub const TOUCH_CUTOFF: u32 = 37;

    pub const ATTACK: u32 = 48;
    pub const HOLD: u32 = 49;
    pub const DECAY: u32 = 50;
    pub const SUSTAIN: u32 = 51;
    pub const RELEASE: u32 = 52;

    /// The second envelope's five, in the same order.
    pub const MOD_ENV: u32 = 56;

    /// The first of an LFO's: LFO `n` (0 or 1) is `LFO + n * 8 + …`.
    pub const LFO: u32 = 64;
    pub const LFO_SHAPE: u32 = 0;
    pub const LFO_RATE: u32 = 1;
    pub const LFO_TIME: u32 = 2;
    pub const LFO_DELAY: u32 = 3;
    /// How many times the note's frequency it goes round, when it is in tune
    /// with that.
    pub const LFO_RATIO: u32 = 4;

    /// The parameter `what` of LFO `n`.
    pub const fn lfo(n: usize, what: u32) -> u32 {
        LFO + n as u32 * 8 + what
    }

    /// The first of the matrix: slot `n` (0 to 7) is `MATRIX + n * 3 + …`,
    /// its source, what it moves and how far.
    pub const MATRIX: u32 = 80;
    pub const SLOTS: usize = 8;

    pub const BITS: u32 = 112;
    pub const HOLD_RATE: u32 = 113;

    pub const COUNT: usize = 116;
}

use param as p;

/// How a parameter moves.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Line,
    Log,
    Whole,
    Pick(&'static [&'static str]),
}

/// One parameter: its number, name, heading, range and resting place.
#[derive(Clone, Copy, Debug)]
pub struct Spec {
    pub id: u32,
    pub name: &'static str,
    pub section: &'static str,
    pub min: f32,
    pub max: f32,
    pub rest: f32,
    pub kind: Kind,
}

const PLAYS: &[&str] = &["Poly", "Mono", "Legato"];
/// What `LENGTH` can be.
pub const LENGTHS: &[&str] = &["Goes with the pitch", "Kept", "In time with the song"];
const AGAINS: &[&str] = &["Both sound", "Stops the first"];

/// The shortest time a knob says. All of them mean "none" by it, so that a
/// drum begins on its first sample.
pub const NO_TIME: f32 = 0.0005;

/// The bits and the rate at which nothing is done.
pub const ALL_BITS: f32 = 24.0;
pub const FULL_RATE: f32 = 48_000.0;

/// What an LFO is in time with: nothing, one of these lengths of the song's, or
/// the note.
const TIMES: [&str; ROUNDS.len() + 2] = {
    let mut names = [pace::SYNCS[0]; ROUNDS.len() + 2];
    let mut n = 0;
    while n < ROUNDS.len() {
        names[n + 1] = ROUNDS[n].0;
        n += 1;
    }
    names[NOTE] = pace::SYNCS[pace::NOTE as usize];
    names
};

/// The last of them: in tune with the note.
pub const NOTE: usize = ROUNDS.len() + 1;

/// How many times the note's frequency an LFO can go, in words.
fn ratios() -> &'static [&'static str] {
    static NAMES: LazyLock<Vec<String>> = LazyLock::new(pace::ratio_names);
    static ALL: LazyLock<Vec<&'static str>> =
        LazyLock::new(|| NAMES.iter().map(String::as_str).collect());
    &ALL
}

/// Every parameter, in the order a list of them shows.
pub static SPECS: LazyLock<Vec<Spec>> = LazyLock::new(specs);

fn specs() -> Vec<Spec> {
    use Kind::*;
    let mut all = Vec::new();
    let mut put = |id, name, section, (min, max, rest), kind| {
        all.push(Spec {
            id,
            name,
            section,
            min,
            max,
            rest,
            kind,
        })
    };
    let pick = |n: f32| (0.0, 0.0, n);
    let s = "Sound";
    put(p::VOLUME, "volume", s, (-48.0, 12.0, -6.0), Line);
    put(p::PAN, "pan", s, (-1.0, 1.0, 0.0), Line);
    put(p::QUALITY, "quality", s, pick(2.0), Pick(&Care::NAMES));
    put(p::SOUND, "built-in sound", s, pick(0.0), Pick(&made::NAMES));
    put(p::TOUCH, "velocity", s, (0.0, 1.0, 0.7), Line);
    put(p::START, "start later", s, (0.0, 1.0, 0.0), Line);
    let s = "Pitch and play";
    put(p::PITCH, "pitch", s, (-24.0, 24.0, 0.0), Whole);
    put(p::TUNE, "tune", s, (-100.0, 100.0, 0.0), Line);
    put(p::TRANSPOSE, "transpose keys", s, (-36.0, 36.0, 0.0), Whole);
    put(p::GLIDE, "glide", s, (0.0, 5.0, 0.0), Line);
    put(p::BEND, "bend range", s, (0.0, 24.0, 2.0), Whole);
    put(p::PLAY, "play", s, pick(0.0), Pick(PLAYS));
    put(p::VOICES, "voices", s, (1.0, 64.0, 64.0), Whole);
    put(p::AGAIN, "same key again", s, pick(0.0), Pick(AGAINS));
    let s = "Time";
    put(p::LENGTH, "length", s, pick(0.0), Pick(LENGTHS));
    put(p::SPEED, "speed", s, (0.0, 4.0, 1.0), Line);
    put(p::RECORDED, "recorded at", s, (20.0, 400.0, 120.0), Line);
    put(p::GRAIN, "grain", s, (0.02, 0.25, 0.07), Log);
    let s = "Filter";
    put(p::FILTER, "filter", s, pick(0.0), Pick(&FilterKind::NAMES));
    put(p::CUTOFF, "cutoff", s, (20.0, 20_000.0, 2_000.0), Log);
    put(p::RESONANCE, "resonance", s, (0.0, 30.0, 0.0), Line);
    put(p::KEY_CUTOFF, "key to cutoff", s, (0.0, 1.0, 0.0), Line);
    put(
        p::ENV_CUTOFF,
        "envelope to cutoff",
        s,
        (-8.0, 8.0, 0.0),
        Line,
    );
    put(
        p::TOUCH_CUTOFF,
        "velocity to cutoff",
        s,
        (0.0, 6.0, 0.0),
        Line,
    );
    let s = "Amp envelope";
    put(p::ATTACK, "attack", s, (NO_TIME, 10.0, NO_TIME), Log);
    put(p::HOLD, "hold", s, (NO_TIME, 10.0, NO_TIME), Log);
    put(p::DECAY, "decay", s, (0.005, 30.0, 1.0), Log);
    put(p::SUSTAIN, "sustain", s, (0.0, 1.0, 1.0), Line);
    put(p::RELEASE, "release", s, (0.005, 30.0, 0.15), Log);
    let s = "Second envelope";
    let id = |k| p::MOD_ENV + k;
    put(id(0), "attack 2", s, (NO_TIME, 10.0, NO_TIME), Log);
    put(id(1), "hold 2", s, (NO_TIME, 10.0, NO_TIME), Log);
    put(id(2), "decay 2", s, (0.005, 30.0, 0.4), Log);
    put(id(3), "sustain 2", s, (0.0, 1.0, 0.0), Line);
    put(id(4), "release 2", s, (0.005, 30.0, 0.3), Log);
    const LFOS: [[&str; 6]; 2] = [
        [
            "LFO 1",
            "LFO 1 shape",
            "LFO 1 rate",
            "LFO 1 time",
            "LFO 1 comes in",
            "LFO 1 times the note",
        ],
        [
            "LFO 2",
            "LFO 2 shape",
            "LFO 2 rate",
            "LFO 2 time",
            "LFO 2 comes in",
            "LFO 2 times the note",
        ],
    ];
    for (n, [s, shape, rate, time, delay, ratio]) in LFOS.into_iter().enumerate() {
        let id = |what| p::lfo(n, what);
        put(
            id(p::LFO_SHAPE),
            shape,
            s,
            pick(0.0),
            Pick(&LfoShape::NAMES),
        );
        let hz = [5.0, 0.4][n];
        put(id(p::LFO_RATE), rate, s, (0.02, pace::FASTEST, hz), Log);
        put(id(p::LFO_TIME), time, s, pick(0.0), Pick(&TIMES));
        put(id(p::LFO_RATIO), ratio, s, pick(pace::ONCE), Pick(ratios()));
        put(id(p::LFO_DELAY), delay, s, (0.0, 5.0, 0.0), Line);
    }
    const SLOTS: [[&str; 3]; p::SLOTS] = [
        ["source 1", "moves 1", "amount 1"],
        ["source 2", "moves 2", "amount 2"],
        ["source 3", "moves 3", "amount 3"],
        ["source 4", "moves 4", "amount 4"],
        ["source 5", "moves 5", "amount 5"],
        ["source 6", "moves 6", "amount 6"],
        ["source 7", "moves 7", "amount 7"],
        ["source 8", "moves 8", "amount 8"],
    ];
    for (n, [source, dest, amount]) in SLOTS.into_iter().enumerate() {
        let s = "Matrix";
        let id = p::MATRIX + 3 * n as u32;
        let (from, to, by) = match n {
            0 => (Source::Wheel, Dest::Vibrato, 0.5),
            _ => (Source::Off, Dest::Pitch, 0.0),
        };
        put(id, source, s, pick(from as u8 as f32), Pick(&Source::NAMES));
        put(id + 1, dest, s, pick(to as u8 as f32), Pick(&Dest::NAMES));
        put(id + 2, amount, s, (-1.0, 1.0, by), Line);
    }
    let s = "Old machine";
    put(p::BITS, "bits", s, (4.0, ALL_BITS, ALL_BITS), Whole);
    put(
        p::HOLD_RATE,
        "sample rate",
        s,
        (1_000.0, FULL_RATE, FULL_RATE),
        Log,
    );
    all
}

/// Those a hand turning them moves smoothly.
pub const SMOOTH: [u32; 12] = [
    p::VOLUME,
    p::PAN,
    p::TOUCH,
    p::PITCH,
    p::TUNE,
    p::CUTOFF,
    p::RESONANCE,
    p::KEY_CUTOFF,
    p::ENV_CUTOFF,
    p::TOUCH_CUTOFF,
    p::SUSTAIN,
    p::MOD_ENV + 3,
];

impl Spec {
    pub fn top(&self) -> f32 {
        match self.kind {
            Kind::Pick(names) => names.len() as f32 - 1.0,
            _ => self.max,
        }
    }

    pub fn fit(&self, value: f32) -> f32 {
        let v = value.clamp(self.min, self.top());
        match self.kind {
            Kind::Whole | Kind::Pick(_) => v.round(),
            _ => v,
        }
    }
}

/// The parameter `id`, if there is one.
pub fn spec(id: u32) -> Option<&'static Spec> {
    static BY_ID: LazyLock<Vec<Option<usize>>> = LazyLock::new(|| {
        let mut by = vec![None; p::COUNT];
        for (k, s) in SPECS.iter().enumerate() {
            by[s.id as usize] = Some(k);
        }
        by
    });
    BY_ID.get(id as usize).copied().flatten().map(|k| &SPECS[k])
}

/// Where `id` rests.
pub fn rest(id: u32) -> f32 {
    spec(id).map_or(0.0, |s| s.rest)
}

/// Every parameter's value, by id.
#[derive(Clone, PartialEq, Debug)]
pub struct Values(pub [f32; p::COUNT]);

impl Default for Values {
    fn default() -> Self {
        let mut v = [0.0; p::COUNT];
        for s in SPECS.iter() {
            v[s.id as usize] = s.rest;
        }
        Values(v)
    }
}

impl Values {
    #[inline]
    pub fn get(&self, id: u32) -> f32 {
        self.0.get(id as usize).copied().unwrap_or(0.0)
    }

    /// A choice, as its number.
    pub fn pick(&self, id: u32) -> usize {
        self.get(id).max(0.0) as usize
    }

    /// Whether there is such a parameter and that was news to it.
    pub fn set(&mut self, id: u32, value: f32) -> bool {
        let Some(spec) = spec(id).filter(|_| value.is_finite()) else {
            return false;
        };
        let value = spec.fit(value);
        std::mem::replace(&mut self.0[id as usize], value) != value
    }

    pub fn infos(&self) -> Vec<ParamInfo> {
        SPECS
            .iter()
            .map(|s| {
                let value = self.get(s.id);
                let info = match s.kind {
                    Kind::Pick(names) => ParamInfo::choice(s.id, s.name, names, value),
                    _ => ParamInfo::new(s.id, s.name, s.min, s.max, value),
                };
                let info = match s.kind {
                    Kind::Log => info.log(),
                    Kind::Whole => info.step(),
                    _ => info,
                };
                let info = match s.id {
                    p::QUALITY => info.saying(&Care::SAID),
                    _ => info,
                };
                info.with_default(s.rest).in_section(s.section)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_parameter_has_a_number_of_its_own_and_rests_in_its_range() {
        let mut seen = std::collections::HashSet::new();
        for s in SPECS.iter() {
            assert!(seen.insert(s.id), "{} twice", s.id);
            assert!((s.id as usize) < p::COUNT);
            assert!(s.rest >= s.min && s.rest <= s.top(), "{}", s.name);
        }
        let names: std::collections::HashSet<_> = SPECS.iter().map(|s| s.name).collect();
        assert_eq!(names.len(), SPECS.len(), "two parameters of one name");
        for id in SMOOTH {
            assert!(!matches!(spec(id).unwrap().kind, Kind::Pick(_)));
        }
    }

    #[test]
    fn anything_finite_is_taken_and_kept_in_range() {
        let mut v = Values::default();
        for id in 0..200 {
            for x in [f32::MIN, -1.0, 0.3, 1e9, f32::NAN, f32::INFINITY] {
                v.set(id, x);
                if let Some(s) = spec(id) {
                    assert!(v.get(id) >= s.min && v.get(id) <= s.top());
                }
            }
        }
    }
}
