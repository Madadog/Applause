//! **The organ's parameters**: their permanent numbers, what each spans and
//! where it rests.

use std::sync::LazyLock;

use super::manuals::BARS;
use super::scanner::DEPTHS;
use crate::keys::knobs::Table;

/// Parameter ids. **Stable**: a saved project stores them, so never renumber.
/// In groups, with room in each to grow.
pub mod param {
    /// The first of nine, and of nine, and of two.
    pub const UPPER: u32 = 0;
    pub const LOWER: u32 = 16;
    pub const PEDALS: u32 = 32;

    pub const VIBRATO: u32 = 48;
    pub const VIBRATO_UPPER: u32 = 49;
    pub const VIBRATO_LOWER: u32 = 50;

    pub const PERCUSSION: u32 = 64;
    pub const HARMONIC: u32 = 65;
    pub const SOFT: u32 = 66;
    pub const FAST: u32 = 67;
    pub const TAKES: u32 = 68;

    pub const CLICK: u32 = 80;
    pub const LEAK: u32 = 81;
    pub const SHARE: u32 = 82;
    pub const DIRT: u32 = 83;

    pub const MANUAL: u32 = 96;
    pub const LOWER_BELOW: u32 = 97;
    pub const PEDALS_BELOW: u32 = 98;
    pub const LOWER_OCTAVE: u32 = 99;
    pub const PEDALS_OCTAVE: u32 = 100;

    pub const EXPRESSION: u32 = 112;
    pub const WHEEL: u32 = 113;
    pub const PEDAL: u32 = 114;

    pub const DRIVE: u32 = 128;
    pub const TONE: u32 = 129;

    pub const ROTARY: u32 = 144;
    pub const SPEED: u32 = 145;
    pub const SLOW: u32 = 146;
    pub const FASTEST: u32 = 147;
    pub const RAMP: u32 = 148;
    pub const BALANCE: u32 = 149;
    pub const ANGLE: u32 = 150;
    pub const DISTANCE: u32 = 151;
    pub const WALLS: u32 = 152;
    pub const ROTARY_DRIVE: u32 = 153;

    pub const VOLUME: u32 = 160;
    pub const TUNE: u32 = 161;
    pub const BEND: u32 = 162;
}

/// What is written on the drawbars.
pub const FEET: [&str; BARS] = ["16′", "5⅓′", "8′", "4′", "2⅔′", "2′", "1⅗′", "1⅓′", "1′"];
const UPPER: [&str; BARS] = [
    "upper 16'",
    "upper 5 1/3'",
    "upper 8'",
    "upper 4'",
    "upper 2 2/3'",
    "upper 2'",
    "upper 1 3/5'",
    "upper 1 1/3'",
    "upper 1'",
];
const LOWER: [&str; BARS] = [
    "lower 16'",
    "lower 5 1/3'",
    "lower 8'",
    "lower 4'",
    "lower 2 2/3'",
    "lower 2'",
    "lower 1 3/5'",
    "lower 1 1/3'",
    "lower 1'",
];
const PEDALS: [&str; 2] = ["pedals 16'", "pedals 8'"];

pub const OFF_ON: &[&str] = &["Off", "On"];
pub const HARMONICS: &[&str] = &["2nd", "3rd"];
pub const LOUD: &[&str] = &["Normal", "Soft"];
pub const DECAYS: &[&str] = &["Slow", "Fast"];
pub const MANUALS: &[&str] = &["Upper", "Lower", "Both", "Pedals"];
pub const SPEEDS: &[&str] = &["Stop", "Slow", "Fast"];
pub const WHEELS: &[&str] = &["Rotary speed", "Expression", "Nothing"];
pub const FEET_ON: &[&str] = &[
    "Holds the notes",
    "Rotary fast while down",
    "Rotary changes over",
];

pub static TABLE: LazyLock<Table> = LazyLock::new(|| {
    use param as p;
    let mut t = Table::default();
    let share = |rest: f32| [0.0, 100.0, rest];
    let first = [8.0, 8.0, 8.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    t.section("Upper");
    for (k, name) in UPPER.into_iter().enumerate() {
        t.line(p::UPPER + k as u32, name, [0.0, 8.0, first[k]]);
    }
    let first = [0.0, 0.0, 8.0, 4.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    t.section("Lower");
    for (k, name) in LOWER.into_iter().enumerate() {
        t.line(p::LOWER + k as u32, name, [0.0, 8.0, first[k]]);
    }
    t.section("Pedals");
    for (k, name) in PEDALS.into_iter().enumerate() {
        t.line(p::PEDALS + k as u32, name, [0.0, 8.0, [8.0, 4.0][k]]);
    }
    t.section("Vibrato");
    t.pick(p::VIBRATO, "vibrato", DEPTHS, 5.0);
    t.pick(p::VIBRATO_UPPER, "vibrato upper", OFF_ON, 0.0);
    t.pick(p::VIBRATO_LOWER, "vibrato lower", OFF_ON, 0.0);
    t.section("Percussion");
    t.pick(p::PERCUSSION, "percussion", OFF_ON, 0.0);
    t.pick(p::HARMONIC, "percussion harmonic", HARMONICS, 1.0);
    t.pick(p::SOFT, "percussion volume", LOUD, 0.0);
    t.pick(p::FAST, "percussion decay", DECAYS, 1.0);
    t.pick(p::TAKES, "percussion takes 1'", OFF_ON, 1.0);
    t.section("Wheels");
    t.line(p::CLICK, "key click %", share(45.0));
    t.line(p::LEAK, "leakage %", share(25.0));
    t.line(p::SHARE, "shared wheels %", share(50.0));
    t.line(p::DIRT, "wheel dirt %", [0.0, 300.0, 100.0]);
    t.section("Keys");
    t.pick(p::MANUAL, "manual", MANUALS, 0.0);
    t.whole(p::LOWER_BELOW, "lower below key", [0.0, 127.0, 0.0]);
    t.whole(p::PEDALS_BELOW, "pedals below key", [0.0, 127.0, 0.0]);
    t.whole(p::LOWER_OCTAVE, "lower octave", [-2.0, 2.0, 0.0]);
    t.whole(p::PEDALS_OCTAVE, "pedals octave", [-2.0, 2.0, 0.0]);
    t.pick(p::WHEEL, "wheel does", WHEELS, 0.0);
    t.pick(p::PEDAL, "pedal does", FEET_ON, 0.0);
    t.section("Preamp");
    t.line(p::EXPRESSION, "expression %", share(80.0));
    t.line(p::DRIVE, "drive %", share(20.0));
    t.line(p::TONE, "tone dB", [-15.0, 15.0, 0.0]);
    t.section("Rotary");
    t.pick(p::ROTARY, "rotary", OFF_ON, 1.0);
    t.pick(p::SPEED, "rotary speed", SPEEDS, 1.0);
    t.log(p::SLOW, "slow times", [0.25, 4.0, 1.0]);
    t.log(p::FASTEST, "fast times", [0.5, 2.0, 1.0]);
    t.log(p::RAMP, "ramp times", [0.25, 4.0, 1.0]);
    t.line(p::BALANCE, "drum to horn", [-100.0, 100.0, 0.0]);
    t.line(p::ROTARY_DRIVE, "rotary drive %", share(30.0));
    t.section("Microphones");
    t.line(p::ANGLE, "microphone angle °", [0.0, 180.0, 60.0]);
    t.log(p::DISTANCE, "microphone distance m", [0.3, 4.0, 0.6]);
    t.line(p::WALLS, "cabinet %", share(100.0));
    t.section("Out");
    t.line(p::VOLUME, "volume dB", [-24.0, 24.0, 0.0]);
    t.line(p::TUNE, "tune ct", [-100.0, 100.0, 0.0]);
    t.whole(p::BEND, "bend range", [0.0, 24.0, 2.0]);
    t
});

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_parameters_hold_together() {
        crate::keys::knobs::hold_together(&TABLE);
    }
}
