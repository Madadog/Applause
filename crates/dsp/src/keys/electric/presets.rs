//! **What the electric piano comes with**, each nothing but the parameters it
//! moves from where they rest.
//!
//! All are as loud as the synth's: a chord of four in the middle of the keyboard
//! is at −17 LUFS where it is loudest, which a test holds them to; the first
//! number of each is what it takes for that, in dB.

use std::sync::LazyLock;

use super::params::param as p;
use crate::shelf::Preset;

const TINES: &str = "Tines";
const REEDS: &str = "Reeds";
const STRINGS: &str = "Strings";

fn preset(name: &'static str, family: &'static str, db: f32, more: &[(u32, f32)]) -> Preset {
    let kind = [TINES, REEDS, STRINGS].iter().position(|f| *f == family);
    let mut sets = vec![(p::KIND, kind.unwrap_or(0) as f32), (p::VOLUME, db)];
    sets.extend_from_slice(more);
    Preset {
        name,
        family,
        sets,
        state: None,
    }
}

pub static PRESETS: LazyLock<Vec<Preset>> = LazyLock::new(|| {
    vec![
        preset("Plain tines", TINES, 0.0, &[]),
        preset(
            "Tines from side to side",
            TINES,
            -0.3,
            &[
                (p::TREMOLO, 1.0),
                (p::RATE, 4.2),
                (p::DEPTH, 85.0),
                (p::SQUARE, 45.0),
                (p::BASS, 2.0),
                (p::TREBLE, 3.0),
                (p::DRIVE, 18.0),
            ],
        ),
        preset(
            "Barking tines",
            TINES,
            0.4,
            &[
                (p::DISTANCE, 0.6),
                (p::POSITION, 42.0),
                (p::HARDNESS, 62.0),
                (p::DRIVE, 38.0),
                (p::CURVE, -15.0),
                (p::BASS, 3.0),
            ],
        ),
        preset(
            "Bells",
            TINES,
            -6.9,
            &[
                (p::HARDNESS, 88.0),
                (p::BELL, 180.0),
                (p::POSITION, 60.0),
                (p::DISTANCE, 2.2),
                (p::TREBLE, 5.0),
                (p::BASS, -3.0),
                (p::DRIVE, 0.0),
                (p::EFFECT, 3.0),
                (p::AMOUNT, 60.0),
                (p::MIX, 55.0),
            ],
        ),
        preset(
            "Octaves in glass",
            TINES,
            -3.6,
            &[
                (p::POSITION, 4.0),
                (p::DISTANCE, 0.9),
                (p::HARDNESS, 45.0),
                (p::DECAY, 1.5),
                (p::DRIVE, 5.0),
                (p::EFFECT, 2.0),
                (p::SPEED, 0.4),
                (p::MIX, 60.0),
            ],
        ),
        preset(
            "Late at night",
            TINES,
            2.6,
            &[
                (p::HARDNESS, 22.0),
                (p::DISTANCE, 1.8),
                (p::POSITION, 48.0),
                (p::BASS, 3.0),
                (p::TREBLE, -4.0),
                (p::RELEASE, 0.22),
                (p::EFFECT, 2.0),
                (p::SPEED, 0.3),
                (p::MIX, 35.0),
                (p::TREMOLO, 1.0),
                (p::RATE, 3.2),
                (p::DEPTH, 40.0),
                (p::SQUARE, 0.0),
            ],
        ),
        preset(
            "Phased tines",
            TINES,
            0.7,
            &[
                (p::DISTANCE, 1.0),
                (p::DRIVE, 25.0),
                (p::EFFECT, 1.0),
                (p::SPEED, 0.35),
                (p::AMOUNT, 75.0),
                (p::MIX, 50.0),
            ],
        ),
        preset(
            "Tines through valves",
            TINES,
            4.7,
            &[
                (p::DISTANCE, 0.9),
                (p::DRIVE, 25.0),
                (p::AMP, 1.0),
                (p::GAIN, 38.0),
                (p::CABINET, 2.0),
                (p::KNOCK, 10.0),
            ],
        ),
        preset(
            "A long way on the road",
            TINES,
            1.4,
            &[
                (p::AGE, 95.0),
                (p::DISTANCE, 0.8),
                (p::DRIVE, 45.0),
                (p::KNOCK, 45.0),
                (p::DAMPER, 60.0),
                (p::TREBLE, -2.0),
                (p::TREMOLO, 1.0),
                (p::DEPTH, 50.0),
            ],
        ),
        preset(
            "Plain reeds",
            REEDS,
            0.0,
            &[(p::POSITION, 30.0), (p::DISTANCE, 1.1)],
        ),
        preset(
            "Shaking reeds",
            REEDS,
            2.0,
            &[
                (p::POSITION, 30.0),
                (p::DISTANCE, 1.0),
                (p::DRIVE, 25.0),
                (p::TREMOLO, 2.0),
                (p::RATE, 5.6),
                (p::DEPTH, 65.0),
                (p::SQUARE, 0.0),
            ],
        ),
        preset(
            "Growling reeds",
            REEDS,
            6.4,
            &[
                (p::POSITION, 45.0),
                (p::DISTANCE, 0.55),
                (p::HARDNESS, 65.0),
                (p::DRIVE, 62.0),
                (p::BASS, 2.0),
            ],
        ),
        preset(
            "Reeds in their own lid",
            REEDS,
            10.8,
            &[
                (p::POSITION, 30.0),
                (p::DRIVE, 30.0),
                (p::AMP, 8.0),
                (p::GAIN, 25.0),
                (p::CABINET, 1.0),
                (p::FAR, 35.0),
                (p::BASS, -2.0),
                (p::TREMOLO, 2.0),
                (p::RATE, 5.6),
                (p::DEPTH, 35.0),
                (p::SQUARE, 0.0),
            ],
        ),
        preset(
            "Soft reeds, many of them",
            REEDS,
            3.8,
            &[
                (p::HARDNESS, 20.0),
                (p::DISTANCE, 1.9),
                (p::POSITION, 50.0),
                (p::RELEASE, 0.3),
                (p::DECAY, 1.6),
                (p::EFFECT, 4.0),
                (p::SPEED, 0.6),
                (p::AMOUNT, 60.0),
                (p::MIX, 65.0),
            ],
        ),
        preset(
            "Reeds that were left outside",
            REEDS,
            4.2,
            &[
                (p::AGE, 100.0),
                (p::DISTANCE, 0.7),
                (p::DRIVE, 48.0),
                (p::DECAY, 0.6),
                (p::KNOCK, 60.0),
                (p::DAMPER, 70.0),
                (p::TREBLE, -5.0),
            ],
        ),
        preset(
            "Plain strings",
            STRINGS,
            0.0,
            &[(p::POSITION, 30.0), (p::RELEASE, 0.07), (p::DAMPER, 50.0)],
        ),
        preset(
            "Strings, both against each other",
            STRINGS,
            -1.4,
            &[
                (p::PICKUPS, 2.0),
                (p::POSITION, 12.0),
                (p::HARDNESS, 68.0),
                (p::RELEASE, 0.05),
                (p::DAMPER, 65.0),
                (p::TREBLE, 4.0),
                (p::BASS, -4.0),
                (p::DRIVE, 25.0),
            ],
        ),
        preset(
            "Strings under a hand",
            STRINGS,
            4.0,
            &[
                (p::PICKUPS, 1.0),
                (p::DECAY, 0.14),
                (p::HARDNESS, 45.0),
                (p::RELEASE, 0.05),
                (p::DRIVE, 20.0),
                (p::BASS, 3.0),
            ],
        ),
        preset(
            "Phased strings",
            STRINGS,
            2.7,
            &[
                (p::PICKUPS, 1.0),
                (p::POSITION, 20.0),
                (p::RELEASE, 0.06),
                (p::DAMPER, 50.0),
                (p::DRIVE, 30.0),
                (p::EFFECT, 1.0),
                (p::SPEED, 0.8),
                (p::AMOUNT, 85.0),
                (p::MIX, 50.0),
            ],
        ),
        preset(
            "Strings through a loud amplifier",
            STRINGS,
            5.3,
            &[
                (p::PICKUPS, 0.0),
                (p::POSITION, 45.0),
                (p::RELEASE, 0.06),
                (p::DRIVE, 25.0),
                (p::AMP, 2.0),
                (p::GAIN, 45.0),
                (p::CABINET, 4.0),
            ],
        ),
        preset(
            "Strings and a flanger",
            STRINGS,
            0.0,
            &[
                (p::PICKUPS, 2.0),
                (p::POSITION, 25.0),
                (p::HARDNESS, 60.0),
                (p::RELEASE, 0.08),
                (p::EFFECT, 5.0),
                (p::SPEED, 0.25),
                (p::AMOUNT, 70.0),
                (p::MIX, 50.0),
            ],
        ),
    ]
});
