//! **The machinery's parameters**: their permanent numbers, what each spans and
//! where it rests.

use std::sync::LazyLock;

use super::housing::HOUSINGS;
use super::works::Kind;
use crate::keys::knobs::Table;

/// Parameter ids. **Stable**: a saved project stores them, so never renumber.
/// In groups, with room in each to grow.
pub mod param {
    pub const VOLUME: u32 = 0;
    pub const TUNE: u32 = 1;
    pub const BEND: u32 = 2;
    pub const KEYS: u32 = 3;
    pub const CHANGE: u32 = 4;

    pub const TURNS: u32 = 16;
    pub const SPEED: u32 = 17;
    pub const BEATS: u32 = 18;
    pub const RUN_UP: u32 = 19;
    pub const RUN_DOWN: u32 = 20;
    pub const FLYWHEEL: u32 = 21;
    pub const SURGE: u32 = 22;
    pub const SURGE_RATE: u32 = 23;
    pub const LOAD: u32 = 24;
    pub const WEAR: u32 = 25;

    /// The two works, each with the numbers below after its first.
    pub const FIRST: u32 = 32;
    pub const SECOND: u32 = 48;
    pub const KIND: u32 = 0;
    pub const LEVEL: u32 = 1;
    pub const GEAR: u32 = 2;
    pub const PAN: u32 = 3;
    /// Four knobs, which are another four for every kind:
    /// [`Kind::knobs`](super::Kind::knobs).
    pub const KNOB: u32 = 4;

    pub const HOUSING: u32 = 64;
    pub const MIX: u32 = 65;
    pub const HOUSING_TUNE: u32 = 66;
    pub const FOLLOW: u32 = 67;
    pub const RING: u32 = 68;
    pub const DULL: u32 = 69;
    pub const PLACE: u32 = 70;
    pub const RATTLE: u32 = 71;
    pub const WIDTH: u32 = 72;

    pub const DRIVE: u32 = 80;
    pub const TONE: u32 = 81;

    pub const TOUCH: u32 = 96;
    pub const TOUCH_LOAD: u32 = 97;
    pub const WHEEL: u32 = 98;
}

/// What turns the shaft.
pub const TURNS: &[&str] = &["The key", "Its own speed", "The song", "Once a note"];
pub const BY_KEY: usize = 0;
pub const BY_ITSELF: usize = 1;
pub const BY_SONG: usize = 2;
pub const ONCE: usize = 3;

pub const KEYS: &[&str] = &["A machine each", "One machine"];
pub const WHEELS: &[&str] = &["Load", "Speed", "Surge", "Rattle"];

/// How long a turn is in the song, in quarter notes.
pub const BEATS: [(&str, f32); 14] = [
    ("4 bars", 16.0),
    ("2 bars", 8.0),
    ("1/1", 4.0),
    ("1/2.", 3.0),
    ("1/2", 2.0),
    ("1/4.", 1.5),
    ("1/4", 1.0),
    ("1/4T", 2.0 / 3.0),
    ("1/8.", 0.75),
    ("1/8", 0.5),
    ("1/8T", 1.0 / 3.0),
    ("1/16", 0.25),
    ("1/16T", 1.0 / 6.0),
    ("1/32", 0.125),
];

/// Its place in [`BEATS`] by its name.
pub fn beats(name: &str) -> f32 {
    let at = BEATS.iter().position(|(n, _)| *n == name);
    at.expect("a length there is") as f32
}

static BEAT_NAMES: LazyLock<Vec<&'static str>> =
    LazyLock::new(|| BEATS.iter().map(|b| b.0).collect());
static KIND_NAMES: LazyLock<Vec<&'static str>> =
    LazyLock::new(|| Kind::ALL.iter().map(|k| k.name()).collect());
static HOUSING_NAMES: LazyLock<Vec<&'static str>> =
    LazyLock::new(|| HOUSINGS.iter().map(|h| h.name).collect());

/// What the parameters of each of the two are called: a lane says only this.
const NAMES: [[&str; 8]; 2] = [
    [
        "first works",
        "first level",
        "first gear",
        "first place",
        "first knob 1",
        "first knob 2",
        "first knob 3",
        "first knob 4",
    ],
    [
        "second works",
        "second level",
        "second gear",
        "second place",
        "second knob 1",
        "second knob 2",
        "second knob 3",
        "second knob 4",
    ],
];

pub static TABLE: LazyLock<Table> = LazyLock::new(|| {
    use param as p;
    let mut t = Table::default();
    let share = |rest: f32| [0.0, 100.0, rest];
    t.section("Machine");
    t.line(p::VOLUME, "volume", [-36.0, 12.0, 0.0]);
    t.line(p::TUNE, "tune", [-100.0, 100.0, 0.0]);
    t.whole(p::BEND, "bend", [0.0, 24.0, 2.0]);
    t.pick(p::KEYS, "keys", KEYS, 0.0);
    t.log(p::CHANGE, "change of speed", [0.001, 8.0, 0.08]);
    t.section("Shaft");
    t.pick(p::TURNS, "turned by", TURNS, 0.0);
    t.log(p::SPEED, "turns a second", [0.1, 60.0, 4.0]);
    t.pick(p::BEATS, "a turn is", &BEAT_NAMES, beats("1/4"));
    t.log(p::RUN_UP, "run up", [0.001, 12.0, 0.12]);
    t.log(p::RUN_DOWN, "run down", [0.005, 12.0, 0.35]);
    t.line(p::FLYWHEEL, "flywheel", share(45.0));
    t.line(p::SURGE, "surge", share(0.0));
    t.log(p::SURGE_RATE, "surge rate", [0.02, 12.0, 0.25]);
    t.line(p::LOAD, "load", share(35.0));
    t.line(p::WEAR, "wear", share(25.0));
    for (n, base, heading, kind, level) in [
        (0, p::FIRST, "First works", Kind::Motor, 80.0),
        (1, p::SECOND, "Second works", Kind::Gears, 35.0),
    ] {
        let name = NAMES[n];
        t.section(heading);
        t.pick(base + p::KIND, name[0], &KIND_NAMES, kind as u8 as f32);
        t.line(base + p::LEVEL, name[1], share(level));
        t.log(base + p::GEAR, name[2], [0.062_5, 16.0, 1.0]);
        t.line(base + p::PAN, name[3], [-100.0, 100.0, 0.0]);
        for k in 0..4 {
            t.line(base + p::KNOB + k, name[4 + k as usize], share(50.0));
        }
    }
    t.section("Housing");
    t.pick(p::HOUSING, "housing", &HOUSING_NAMES, 2.0);
    t.line(p::MIX, "housing or bare", share(45.0));
    t.line(p::HOUSING_TUNE, "housing tune", [-48.0, 48.0, 0.0]);
    t.line(p::FOLLOW, "housing by key", share(100.0));
    t.log(p::RING, "ring", [0.02, 16.0, 0.8]);
    t.line(p::DULL, "dullness", share(22.0));
    t.line(p::PLACE, "struck at", share(35.0));
    t.line(p::RATTLE, "rattle", share(0.0));
    t.line(p::WIDTH, "width", share(60.0));
    t.section("Out");
    t.line(p::DRIVE, "drive", share(10.0));
    t.line(p::TONE, "tone", [-12.0, 12.0, 0.0]);
    t.section("Hands");
    t.line(p::TOUCH, "touch to level", share(60.0));
    t.line(p::TOUCH_LOAD, "touch to load", share(40.0));
    t.pick(p::WHEEL, "the wheel does", WHEELS, 0.0);
    t
});

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_holds_together() {
        crate::keys::knobs::hold_together(&TABLE);
    }
}
