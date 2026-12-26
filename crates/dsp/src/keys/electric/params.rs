//! **The electric piano's parameters**: their permanent numbers, what each
//! spans and where it rests.

use std::sync::LazyLock;

use crate::keys::knobs::Table;
use crate::strings::cab::CABINETS;

/// Parameter ids. **Stable**: a saved project stores them, so never renumber.
/// In groups, with room in each to grow.
pub mod param {
    pub const KIND: u32 = 0;
    pub const VOLUME: u32 = 1;
    pub const TUNE: u32 = 2;
    pub const STRETCH: u32 = 3;
    pub const BEND: u32 = 4;
    pub const AGE: u32 = 5;

    pub const HARDNESS: u32 = 16;
    pub const CURVE: u32 = 17;
    pub const DYNAMICS: u32 = 18;
    pub const STRIKE: u32 = 19;

    pub const POSITION: u32 = 32;
    pub const DISTANCE: u32 = 33;
    pub const PICKUPS: u32 = 34;

    pub const DECAY: u32 = 48;
    pub const BELL: u32 = 49;
    pub const BAR: u32 = 50;
    pub const RELEASE: u32 = 51;
    pub const KNOCK: u32 = 52;
    pub const DAMPER: u32 = 53;

    pub const BASS: u32 = 64;
    pub const TREBLE: u32 = 65;
    pub const DRIVE: u32 = 66;

    pub const TREMOLO: u32 = 80;
    pub const RATE: u32 = 81;
    pub const DEPTH: u32 = 82;
    pub const SQUARE: u32 = 83;

    pub const EFFECT: u32 = 96;
    pub const SPEED: u32 = 97;
    pub const AMOUNT: u32 = 98;
    pub const MIX: u32 = 99;

    pub const AMP: u32 = 112;
    pub const GAIN: u32 = 113;
    pub const CABINET: u32 = 114;
    pub const EDGE: u32 = 115;
    pub const FAR: u32 = 116;
}

pub const KINDS: &[&str] = &["Tine", "Reed", "String"];
pub const PICKUPS: &[&str] = &["One", "Two together", "Two against"];
pub const TREMOLOS: &[&str] = &["Off", "Side to side", "Up and down"];
pub const EFFECTS: &[&str] = &["Off", "Phaser", "Chorus", "Wide", "Ensemble", "Flanger"];
/// Those of [`AMPS`](crate::strings::amp::AMPS), by their places in it, with
/// nothing instead of the first; a test holds them to it.
pub const AMPLIFIERS: &[&str] = &[
    "None",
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

pub static TABLE: LazyLock<Table> = LazyLock::new(|| {
    use param as p;
    let mut t = Table::default();
    let share = |rest: f32| [0.0, 100.0, rest];
    t.section("Piano");
    t.pick(p::KIND, "kind", KINDS, 0.0);
    t.line(p::AGE, "age %", share(25.0));
    t.section("Hammer");
    t.line(p::HARDNESS, "hammer hardness %", share(50.0));
    t.line(p::STRIKE, "strike point %", share(30.0));
    t.line(p::CURVE, "velocity curve", [-100.0, 100.0, 0.0]);
    t.line(p::DYNAMICS, "dynamics %", share(100.0));
    t.section("Pickup");
    t.line(p::POSITION, "pickup position %", share(35.0));
    t.log(p::DISTANCE, "pickup distance mm", [0.4, 4.0, 1.3]);
    t.pick(p::PICKUPS, "pickups", PICKUPS, 0.0);
    t.section("Ring");
    t.log(p::DECAY, "decay times", [0.1, 4.0, 1.0]);
    t.line(p::BELL, "bell %", [0.0, 200.0, 100.0]);
    t.line(p::BAR, "tone bar %", share(50.0));
    t.log(p::RELEASE, "release s", [0.02, 2.0, 0.12]);
    t.section("Noises");
    t.line(p::KNOCK, "key noise %", share(20.0));
    t.line(p::DAMPER, "damper noise %", share(25.0));
    t.section("Preamp");
    t.line(p::BASS, "bass dB", [-15.0, 15.0, 0.0]);
    t.line(p::TREBLE, "treble dB", [-15.0, 15.0, 0.0]);
    t.line(p::DRIVE, "drive %", share(10.0));
    t.section("Tremolo");
    t.pick(p::TREMOLO, "tremolo", TREMOLOS, 0.0);
    t.log(p::RATE, "tremolo rate Hz", [0.3, 12.0, 4.5]);
    t.line(p::DEPTH, "tremolo depth %", share(60.0));
    t.line(p::SQUARE, "tremolo square %", share(30.0));
    t.section("Effect");
    t.pick(p::EFFECT, "effect", EFFECTS, 0.0);
    t.log(p::SPEED, "effect rate Hz", [0.05, 10.0, 0.5]);
    t.line(p::AMOUNT, "effect depth %", share(60.0));
    t.line(p::MIX, "effect mix %", share(50.0));
    t.section("Amplifier");
    t.pick(p::AMP, "amplifier", AMPLIFIERS, 0.0);
    t.line(p::GAIN, "amplifier gain %", share(20.0));
    t.pick(p::CABINET, "loudspeaker", CABINETS, 0.0);
    t.line(p::EDGE, "microphone edge %", share(35.0));
    t.line(p::FAR, "microphone distance %", share(15.0));
    t.section("Out");
    t.line(p::VOLUME, "volume dB", [-24.0, 24.0, 0.0]);
    t.line(p::TUNE, "tune ct", [-100.0, 100.0, 0.0]);
    t.line(p::STRETCH, "stretch %", share(50.0));
    t.whole(p::BEND, "bend range", [0.0, 24.0, 2.0]);
    t
});

#[cfg(test)]
mod tests {
    use super::*;
    use crate::strings::amp::AMPS;

    #[test]
    fn the_parameters_hold_together() {
        crate::keys::knobs::hold_together(&TABLE);
    }

    #[test]
    fn the_amplifiers_are_the_guitars() {
        assert_eq!(AMPLIFIERS.len(), AMPS.len());
        for (name, amp) in AMPLIFIERS.iter().zip(AMPS).skip(1) {
            assert_eq!(*name, amp.name);
        }
    }
}
