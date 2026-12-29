//! **What the machinery comes with**, each nothing but the parameters it moves
//! from where they rest.
//!
//! All are as loud as the synth's: a chord of four in the middle of the keyboard
//! is at −17 LUFS where it is loudest, which a test holds them to; the first
//! number of each is what it takes for that, in dB.

use std::sync::LazyLock;

use super::housing::HOUSINGS;
use super::params::{beats, param as p, BY_ITSELF, BY_KEY, BY_SONG, ONCE};
use super::works::Kind;
use crate::shelf::Preset;

type Sets = Vec<(u32, f32)>;

/// Under the fingers, at the pitch of the keys.
const KEYS: &str = "Played by the key";
const RUNNING: &str = "Running by themselves";
const RHYTHM: &str = "In time with the song";
const STRUCK: &str = "To be struck";
const ALARMS: &str = "Alarms and horns";
const PLACES: &str = "Places";

/// In the order they are listed.
pub const FAMILIES: &[&str] = &[KEYS, RUNNING, RHYTHM, STRUCK, ALARMS, PLACES];

/// One of the two works: which, how loud, in what gear, and its four knobs.
fn works(base: u32, kind: Kind, level: f32, gear: f32, knobs: [f32; 4]) -> Sets {
    let mut out = vec![
        (base + p::KIND, kind as u8 as f32),
        (base + p::LEVEL, level),
        (base + p::GEAR, gear),
    ];
    out.extend((0..4).map(|k| (base + p::KNOB + k as u32, knobs[k])));
    out
}

fn first(kind: Kind, level: f32, gear: f32, knobs: [f32; 4]) -> Sets {
    works(p::FIRST, kind, level, gear, knobs)
}

fn second(kind: Kind, level: f32, gear: f32, knobs: [f32; 4]) -> Sets {
    works(p::SECOND, kind, level, gear, knobs)
}

fn alone() -> Sets {
    vec![(p::SECOND + p::KIND, 0.0)]
}

/// The housing: which, how much of it, how many semitones off, and how long it
/// rings.
fn housing(name: &str, mix: f32, tune: f32, ring: f32) -> Sets {
    let which = HOUSINGS.iter().position(|h| h.name == name);
    vec![
        (p::HOUSING, which.expect("a housing there is") as f32),
        (p::MIX, mix),
        (p::HOUSING_TUNE, tune),
        (p::RING, ring),
    ]
}

/// What turns it, how long it takes to get there and to stop, and how much its
/// speed does so too.
fn shaft(by: usize, up: f32, down: f32, flywheel: f32) -> Sets {
    vec![
        (p::TURNS, by as f32),
        (p::RUN_UP, up),
        (p::RUN_DOWN, down),
        (p::FLYWHEEL, flywheel),
    ]
}

fn preset(name: &'static str, family: &'static str, db: f32, parts: &[Sets]) -> Preset {
    let mut sets = vec![(p::VOLUME, db)];
    sets.extend(parts.iter().flatten().copied());
    Preset {
        name,
        family,
        sets,
        state: None,
    }
}

pub static PRESETS: LazyLock<Vec<Preset>> = LazyLock::new(|| {
    use Kind::*;
    let song = |up: f32, down: f32| shaft(BY_SONG, up, down, 0.0);
    let turn = |name: &str| vec![(p::BEATS, beats(name))];
    let speed = |turns: f32| vec![(p::SPEED, turns)];
    let one = |change: f32| vec![(p::KEYS, 1.0), (p::CHANGE, change)];
    let set = |all: &[(u32, f32)]| all.to_vec();
    vec![
        // -- played by the key --
        preset(
            "Workshop motor",
            KEYS,
            -12.1,
            &[
                first(Motor, 80.0, 1.0, [40.0, 35.0, 45.0, 25.0]),
                second(Gears, 35.0, 0.5, [30.0, 30.0, 25.0, 40.0]),
                housing("Steel plate", 35.0, 0.0, 0.6),
                shaft(BY_KEY, 0.12, 0.35, 45.0),
            ],
        ),
        preset(
            "Gearbox bass",
            KEYS,
            -12.8,
            &[
                first(Gears, 85.0, 0.5, [20.0, 45.0, 40.0, 15.0]),
                second(Motor, 60.0, 0.25, [20.0, 20.0, 60.0, 20.0]),
                housing("Cast block", 40.0, -12.0, 0.4),
                shaft(BY_KEY, 0.02, 0.12, 15.0),
                set(&[(p::DRIVE, 45.0), (p::LOAD, 55.0), (p::WEAR, 20.0)]),
            ],
        ),
        preset(
            "Six in a row",
            KEYS,
            -11.1,
            &[
                first(Engine, 90.0, 0.5, [45.0, 30.0, 62.0, 60.0]),
                second(Gears, 25.0, 2.0, [40.0, 20.0, 0.0, 70.0]),
                housing("Cast block", 20.0, 0.0, 0.4),
                shaft(BY_KEY, 0.06, 0.25, 35.0),
                set(&[(p::DRIVE, 35.0), (p::LOAD, 50.0)]),
            ],
        ),
        preset(
            "Bent exhaust lead",
            KEYS,
            -9.6,
            &[
                first(Engine, 90.0, 1.0, [8.0, 15.0, 75.0, 90.0]),
                second(Siren, 30.0, 1.0, [40.0, 0.0, 60.0, 15.0]),
                housing("Pipe", 25.0, 0.0, 0.5),
                shaft(BY_KEY, 0.03, 0.15, 10.0),
                one(0.09),
                set(&[(p::DRIVE, 50.0), (p::LOAD, 45.0), (p::WEAR, 10.0)]),
            ],
        ),
        preset(
            "Dynamo pad",
            KEYS,
            -5.4,
            &[
                first(Motor, 70.0, 1.0, [60.0, 10.0, 20.0, 60.0]),
                second(Current, 45.0, 0.5, [25.0, 0.0, 0.0, 0.0]),
                housing("Tank", 55.0, 0.0, 3.5),
                shaft(BY_KEY, 1.4, 2.2, 12.0),
                set(&[(p::WIDTH, 100.0), (p::DRIVE, 0.0), (p::TONE, -2.0)]),
            ],
        ),
        preset(
            "Turbine choir",
            KEYS,
            -6.3,
            &[
                first(Turbine, 85.0, 1.0, [30.0, 35.0, 30.0, 35.0]),
                second(Siren, 45.0, 1.0, [10.0, 0.0, 70.0, 50.0]),
                housing("Tank", 45.0, 12.0, 2.5),
                shaft(BY_KEY, 0.9, 1.6, 20.0),
                set(&[(p::WIDTH, 100.0), (p::WEAR, 15.0)]),
            ],
        ),
        preset(
            "Bowed girder",
            KEYS,
            -12.9,
            &[
                first(Squeal, 85.0, 1.0, [55.0, 20.0, 5.0, 6.0]),
                alone(),
                housing("Girder", 60.0, 0.0, 2.5),
                shaft(BY_KEY, 0.35, 0.6, 5.0),
                set(&[(p::SPEED, 4.5), (p::WEAR, 15.0), (p::TOUCH_LOAD, 70.0)]),
            ],
        ),
        preset(
            "Rusty hinge",
            KEYS,
            -6.1,
            &[
                first(Squeal, 90.0, 2.0, [80.0, 55.0, 65.0, 60.0]),
                second(Squeal, 55.0, 3.02, [60.0, 45.0, 80.0, 30.0]),
                housing("Sheet iron", 35.0, 0.0, 0.5),
                shaft(BY_KEY, 0.12, 0.2, 60.0),
                one(0.25),
                set(&[(p::SPEED, 1.3), (p::WEAR, 55.0)]),
            ],
        ),
        preset(
            "Steam organ",
            KEYS,
            -7.7,
            &[
                first(Steam, 90.0, 0.5, [30.0, 85.0, 0.0, 6.0]),
                second(Siren, 60.0, 1.0, [12.0, 0.0, 30.0, 55.0]),
                housing("Pipe", 30.0, 0.0, 0.5),
                shaft(BY_KEY, 0.05, 0.16, 10.0),
            ],
        ),
        preset(
            "Transformer bass",
            KEYS,
            -13.2,
            &[
                first(Current, 90.0, 0.5, [70.0, 12.0, 20.0, 0.0]),
                second(Current, 60.0, 0.25, [35.0, 0.0, 0.0, 0.0]),
                housing("Cast block", 25.0, -12.0, 0.5),
                shaft(BY_KEY, 0.008, 0.1, 0.0),
                set(&[(p::DRIVE, 45.0), (p::LOAD, 50.0)]),
            ],
        ),
        preset(
            "Welder's lead",
            KEYS,
            -12.5,
            &[
                first(Current, 85.0, 1.0, [60.0, 70.0, 0.0, 8.0]),
                second(Current, 50.0, 1.006, [80.0, 30.0, 0.0, 0.0]),
                housing("Cable", 30.0, 0.0, 1.0),
                shaft(BY_KEY, 0.01, 0.12, 0.0),
                one(0.05),
                set(&[(p::DRIVE, 55.0), (p::LOAD, 60.0)]),
            ],
        ),
        preset(
            "Circular saw",
            KEYS,
            -12.6,
            &[
                first(Saw, 85.0, 1.0, [40.0, 55.0, 25.0, 55.0]),
                second(Motor, 45.0, 0.25, [30.0, 30.0, 50.0, 20.0]),
                housing("Sheet iron", 25.0, 12.0, 0.6),
                shaft(BY_KEY, 0.25, 0.7, 50.0),
                set(&[(p::DRIVE, 25.0), (p::LOAD, 45.0)]),
            ],
        ),
        preset(
            "Hammered cable",
            KEYS,
            -5.6,
            &[
                first(Press, 80.0, 1.0, [12.0, 0.0, 0.0, 0.0]),
                alone(),
                housing("Cable", 95.0, 0.0, 4.0),
                shaft(ONCE, 0.001, 0.4, 0.0),
                speed(4.0),
                set(&[(p::DULL, 35.0), (p::PLACE, 18.0), (p::TOUCH, 80.0)]),
            ],
        ),
        preset(
            "Pipe marimba",
            KEYS,
            -15.4,
            &[
                first(Press, 80.0, 1.0, [40.0, 0.0, 0.0, 0.0]),
                alone(),
                housing("Pipe", 92.0, 0.0, 1.1),
                shaft(ONCE, 0.001, 0.4, 0.0),
                speed(4.0),
                set(&[(p::DULL, 55.0), (p::TOUCH, 80.0)]),
            ],
        ),
        // -- running by themselves --
        preset(
            "Idling diesel",
            RUNNING,
            -8.4,
            &[
                first(Engine, 90.0, 1.0, [27.0, 45.0, 25.0, 45.0]),
                second(Ratchet, 40.0, 2.0, [20.0, 40.0, 60.0, 50.0]),
                housing("Cast block", 40.0, 0.0, 0.5),
                shaft(BY_ITSELF, 0.5, 0.8, 80.0),
                speed(3.6),
                set(&[(p::LOAD, 35.0), (p::WEAR, 45.0), (p::FOLLOW, 60.0)]),
            ],
        ),
        preset(
            "Single cylinder",
            RUNNING,
            -0.3,
            &[
                first(Engine, 95.0, 1.0, [0.0, 70.0, 45.0, 70.0]),
                second(Gears, 25.0, 1.0, [40.0, 60.0, 30.0, 25.0]),
                housing("Oil drum", 30.0, 0.0, 0.5),
                shaft(BY_ITSELF, 0.7, 1.2, 90.0),
                speed(6.5),
                set(&[(p::LOAD, 55.0), (p::WEAR, 50.0)]),
            ],
        ),
        preset(
            "Up through the gears",
            RUNNING,
            -2.2,
            &[
                first(Engine, 90.0, 1.0, [27.0, 20.0, 40.0, 75.0]),
                second(Turbine, 35.0, 4.0, [30.0, 25.0, 40.0, 60.0]),
                housing("Cast block", 20.0, 0.0, 0.4),
                shaft(BY_ITSELF, 3.5, 2.5, 95.0),
                speed(42.0),
                one(0.6),
                set(&[(p::DRIVE, 35.0), (p::WHEEL, 1.0), (p::LOAD, 50.0)]),
            ],
        ),
        preset(
            "Cooling tower fan",
            RUNNING,
            -9.2,
            &[
                first(Turbine, 90.0, 1.0, [9.0, 80.0, 60.0, 0.0]),
                second(Motor, 40.0, 4.0, [40.0, 10.0, 20.0, 60.0]),
                housing("Tank", 35.0, -12.0, 2.0),
                shaft(BY_ITSELF, 2.0, 3.0, 85.0),
                speed(1.8),
                set(&[(p::WIDTH, 100.0)]),
            ],
        ),
        preset(
            "Jet on the apron",
            RUNNING,
            -10.4,
            &[
                first(Turbine, 90.0, 1.0, [85.0, 65.0, 10.0, 80.0]),
                second(Turbine, 60.0, 1.37, [70.0, 60.0, 0.0, 70.0]),
                housing("Pipe", 25.0, 0.0, 0.8),
                shaft(BY_ITSELF, 5.0, 5.0, 90.0),
                speed(28.0),
                set(&[(p::LOAD, 60.0), (p::WEAR, 10.0), (p::WHEEL, 1.0)]),
            ],
        ),
        preset(
            "Old clockwork",
            RUNNING,
            -5.7,
            &[
                first(Ratchet, 85.0, 1.0, [0.0, 80.0, 20.0, 10.0]),
                second(Gears, 45.0, 4.0, [20.0, 70.0, 30.0, 0.0]),
                housing("Anvil", 45.0, 24.0, 0.35),
                shaft(BY_ITSELF, 0.02, 0.5, 40.0),
                speed(1.67),
            ],
        ),
        preset(
            "Chain hoist",
            RUNNING,
            -10.5,
            &[
                first(Ratchet, 85.0, 1.0, [25.0, 55.0, 35.0, 85.0]),
                second(Motor, 50.0, 8.0, [30.0, 30.0, 45.0, 30.0]),
                housing("Girder", 45.0, 0.0, 0.7),
                shaft(BY_ITSELF, 0.3, 0.5, 70.0),
                speed(1.4),
                set(&[(p::RATTLE, 25.0), (p::WEAR, 45.0)]),
            ],
        ),
        preset(
            "Angle grinder",
            RUNNING,
            -14.1,
            &[
                first(Saw, 90.0, 1.0, [80.0, 80.0, 85.0, 40.0]),
                second(Motor, 55.0, 4.0, [30.0, 60.0, 60.0, 15.0]),
                housing("Sheet iron", 30.0, 12.0, 0.7),
                shaft(BY_ITSELF, 0.4, 1.2, 80.0),
                speed(22.0),
                set(&[(p::DRIVE, 35.0), (p::LOAD, 45.0), (p::TONE, 1.0)]),
            ],
        ),
        preset(
            "Bilge pump",
            RUNNING,
            -8.1,
            &[
                first(Pump, 90.0, 1.0, [40.0, 45.0, 30.0, 80.0]),
                second(Motor, 35.0, 8.0, [30.0, 10.0, 15.0, 50.0]),
                housing("Tank", 40.0, 0.0, 0.8),
                shaft(BY_ITSELF, 0.1, 0.4, 50.0),
                speed(1.3),
            ],
        ),
        preset(
            "Loose fan belt",
            RUNNING,
            -12.3,
            &[
                first(Squeal, 80.0, 1.0, [70.0, 40.0, 75.0, 45.0]),
                second(Engine, 70.0, 0.8, [27.0, 40.0, 15.0, 30.0]),
                housing("Cast block", 30.0, 0.0, 0.4),
                shaft(BY_ITSELF, 0.4, 0.6, 60.0),
                speed(7.0),
                set(&[(p::WEAR, 60.0)]),
            ],
        ),
        // -- in time --
        preset(
            "Stamping press",
            RHYTHM,
            -14.2,
            &[
                first(Press, 90.0, 1.0, [75.0, 25.0, 55.0, 45.0]),
                second(Motor, 25.0, 4.0, [20.0, 10.0, 30.0, 40.0]),
                housing("Steel plate", 45.0, -5.0, 0.9),
                song(0.01, 0.4),
                turn("1/4"),
                set(&[(p::DRIVE, 40.0), (p::WEAR, 20.0)]),
            ],
        ),
        preset(
            "Press and vent",
            RHYTHM,
            -12.8,
            &[
                first(Press, 85.0, 1.0, [50.0, 0.0, 85.0, 15.0]),
                second(Steam, 55.0, 0.5, [60.0, 10.0, 100.0, 20.0]),
                housing("Oil drum", 45.0, -7.0, 0.7),
                song(0.01, 0.3),
                turn("1/2"),
                set(&[(p::DRIVE, 35.0), (p::WEAR, 15.0)]),
            ],
        ),
        preset(
            "Assembly line",
            RHYTHM,
            -12.7,
            &[
                first(Relays, 85.0, 1.0, [100.0, 45.0, 45.0, 10.0]),
                second(Press, 75.0, 2.0, [35.0, 15.0, 30.0, 40.0]),
                housing("Grating", 45.0, 0.0, 0.5),
                song(0.01, 0.2),
                turn("1/1"),
                set(&[(p::DRIVE, 30.0), (p::WEAR, 20.0)]),
            ],
        ),
        preset(
            "Telephone exchange",
            RHYTHM,
            -4.4,
            &[
                first(Relays, 90.0, 1.0, [100.0, 60.0, 60.0, 0.0]),
                second(Relays, 65.0, 2.0, [70.0, 35.0, 30.0, 0.0]),
                housing("Sheet iron", 30.0, 12.0, 0.15),
                song(0.005, 0.1),
                turn("1/1"),
                set(&[(p::WEAR, 12.0), (p::DRIVE, 62.0)]),
            ],
        ),
        preset(
            "Relay arpeggio",
            RHYTHM,
            -9.7,
            &[
                first(Relays, 90.0, 1.0, [100.0, 65.0, 0.0, 35.0]),
                alone(),
                housing("Cable", 80.0, 0.0, 0.6),
                song(0.005, 0.3),
                turn("1/1"),
                set(&[(p::WEAR, 15.0), (p::PLACE, 20.0), (p::DRIVE, 25.0)]),
            ],
        ),
        preset(
            "Locomotive",
            RHYTHM,
            -7.3,
            &[
                first(Steam, 95.0, 1.0, [70.0, 8.0, 100.0, 15.0]),
                second(Ratchet, 45.0, 1.0, [4.0, 20.0, 20.0, 25.0]),
                housing("Tank", 30.0, -7.0, 0.7),
                song(0.8, 0.6),
                turn("1/2"),
                set(&[(p::LOAD, 45.0), (p::WEAR, 35.0)]),
            ],
        ),
        preset(
            "Weaving shed",
            RHYTHM,
            -12.7,
            &[
                first(Ratchet, 75.0, 1.0, [17.0, 45.0, 25.0, 35.0]),
                second(Press, 80.0, 2.0, [20.0, 30.0, 15.0, 55.0]),
                housing("Grating", 35.0, -5.0, 0.35),
                song(0.02, 0.25),
                turn("1/2"),
                set(&[(p::WEAR, 35.0), (p::DRIVE, 30.0)]),
            ],
        ),
        preset(
            "Hydraulic breath",
            RHYTHM,
            -10.3,
            &[
                first(Pump, 90.0, 1.0, [60.0, 60.0, 35.0, 10.0]),
                second(Steam, 40.0, 0.5, [40.0, 60.0, 90.0, 0.0]),
                housing("Pipe", 45.0, 0.0, 1.0),
                song(0.05, 0.4),
                turn("1/2"),
            ],
        ),
        preset(
            "Rivet gun",
            RHYTHM,
            -13.1,
            &[
                first(Press, 90.0, 1.0, [30.0, 0.0, 10.0, 20.0]),
                second(Steam, 40.0, 1.0, [70.0, 0.0, 20.0, 10.0]),
                housing("Steel plate", 60.0, 0.0, 0.5),
                song(0.003, 0.12),
                turn("1/16"),
                set(&[(p::DRIVE, 40.0), (p::WEAR, 30.0)]),
            ],
        ),
        // -- struck --
        preset(
            "Anvil",
            STRUCK,
            -8.4,
            &[
                first(Press, 85.0, 1.0, [5.0, 22.0, 0.0, 0.0]),
                alone(),
                housing("Anvil", 88.0, 24.0, 2.2),
                shaft(ONCE, 0.001, 0.6, 0.0),
                speed(1.0),
                set(&[(p::DULL, 15.0), (p::TOUCH, 85.0), (p::DRIVE, 20.0)]),
            ],
        ),
        preset(
            "Oil drum",
            STRUCK,
            -14.0,
            &[
                first(Press, 90.0, 1.0, [60.0, 0.0, 0.0, 15.0]),
                alone(),
                housing("Oil drum", 72.0, -5.0, 1.6),
                shaft(ONCE, 0.001, 0.6, 0.0),
                speed(1.0),
                set(&[(p::RATTLE, 25.0), (p::TOUCH, 85.0), (p::DRIVE, 25.0)]),
            ],
        ),
        preset(
            "Dropped girder",
            STRUCK,
            -16.7,
            &[
                first(Press, 90.0, 1.0, [70.0, 75.0, 0.0, 35.0]),
                alone(),
                housing("Girder", 75.0, -12.0, 3.0),
                shaft(ONCE, 0.001, 2.0, 0.0),
                speed(0.5),
                set(&[(p::RATTLE, 20.0), (p::WIDTH, 90.0), (p::DRIVE, 30.0)]),
            ],
        ),
        preset(
            "Sheet of iron",
            STRUCK,
            -18.6,
            &[
                first(Press, 85.0, 1.0, [25.0, 0.0, 0.0, 30.0]),
                alone(),
                housing("Sheet iron", 85.0, 0.0, 2.4),
                shaft(ONCE, 0.001, 1.0, 0.0),
                speed(1.0),
                set(&[(p::RATTLE, 65.0), (p::DULL, 15.0), (p::WIDTH, 100.0)]),
            ],
        ),
        preset(
            "Tank from inside",
            STRUCK,
            -17.8,
            &[
                first(Press, 90.0, 1.0, [65.0, 10.0, 0.0, 20.0]),
                alone(),
                housing("Tank", 85.0, -12.0, 5.0),
                shaft(ONCE, 0.001, 2.0, 0.0),
                speed(1.0),
                set(&[(p::WIDTH, 100.0), (p::DULL, 45.0)]),
            ],
        ),
        preset(
            "Pneumatic kick",
            STRUCK,
            -12.0,
            &[
                first(Press, 95.0, 1.0, [90.0, 0.0, 45.0, 0.0]),
                alone(),
                housing("Cast block", 25.0, -12.0, 0.5),
                shaft(ONCE, 0.001, 0.5, 0.0),
                speed(3.0),
                set(&[(p::DRIVE, 55.0), (p::WEAR, 5.0), (p::TOUCH, 70.0)]),
            ],
        ),
        preset(
            "Relay snare",
            STRUCK,
            -11.3,
            &[
                first(Press, 80.0, 1.0, [22.0, 0.0, 70.0, 60.0]),
                second(Steam, 60.0, 1.0, [90.0, 0.0, 100.0, 0.0]),
                housing("Grating", 40.0, 0.0, 0.25),
                shaft(ONCE, 0.001, 0.3, 0.0),
                speed(3.0),
                set(&[(p::DRIVE, 45.0), (p::TOUCH, 75.0)]),
            ],
        ),
        preset(
            "Big switch",
            STRUCK,
            -6.0,
            &[
                first(Relays, 95.0, 1.0, [0.0, 100.0, 70.0, 0.0]),
                second(Press, 50.0, 1.0, [35.0, 0.0, 0.0, 10.0]),
                housing("Cast block", 45.0, 0.0, 0.6),
                shaft(ONCE, 0.001, 0.3, 0.0),
                speed(3.0),
                set(&[(p::DRIVE, 40.0)]),
            ],
        ),
        // -- alarms --
        preset(
            "Air raid",
            ALARMS,
            -4.5,
            &[
                first(Siren, 90.0, 1.0, [60.0, 35.0, 65.0, 30.0]),
                second(Motor, 20.0, 0.5, [20.0, 20.0, 30.0, 30.0]),
                housing("Pipe", 15.0, 0.0, 0.5),
                shaft(BY_KEY, 5.0, 7.0, 95.0),
                one(1.5),
                set(&[(p::DRIVE, 25.0), (p::WEAR, 15.0)]),
            ],
        ),
        preset(
            "Factory whistle",
            ALARMS,
            -6.6,
            &[
                first(Steam, 90.0, 1.0, [45.0, 90.0, 0.0, 12.0]),
                second(Steam, 75.0, 1.26, [30.0, 88.0, 0.0, 8.0]),
                housing("Pipe", 25.0, 12.0, 0.6),
                shaft(BY_KEY, 0.25, 0.4, 25.0),
                set(&[(p::DRIVE, 20.0), (p::WEAR, 20.0)]),
            ],
        ),
        preset(
            "Klaxon",
            ALARMS,
            -13.9,
            &[
                first(Siren, 90.0, 1.0, [95.0, 0.0, 100.0, 10.0]),
                second(Ratchet, 60.0, 1.0, [30.0, 70.0, 10.0, 0.0]),
                housing("Sheet iron", 30.0, 12.0, 0.25),
                shaft(BY_KEY, 0.25, 0.3, 75.0),
                set(&[(p::DRIVE, 60.0), (p::LOAD, 60.0)]),
            ],
        ),
        preset(
            "Reactor warning",
            ALARMS,
            -13.6,
            &[
                first(Siren, 90.0, 1.0, [75.0, 0.0, 75.0, 10.0]),
                second(Current, 35.0, 0.5, [40.0, 10.0, 0.0, 0.0]),
                housing("Tank", 35.0, 0.0, 2.5),
                shaft(BY_KEY, 0.05, 0.4, 20.0),
                set(&[
                    (p::SURGE, 45.0),
                    (p::SURGE_RATE, 1.0),
                    (p::DRIVE, 35.0),
                    (p::WIDTH, 100.0),
                ]),
            ],
        ),
        preset(
            "Ship leaving",
            ALARMS,
            -10.5,
            &[
                first(Siren, 90.0, 0.25, [70.0, 40.0, 90.0, 35.0]),
                second(Engine, 50.0, 0.25, [8.0, 10.0, 70.0, 60.0]),
                housing("Tank", 35.0, -12.0, 2.5),
                shaft(BY_KEY, 0.35, 0.9, 20.0),
                set(&[(p::DRIVE, 40.0), (p::WIDTH, 90.0), (p::TONE, -2.0)]),
            ],
        ),
        // -- places --
        preset(
            "Substation at night",
            PLACES,
            -8.5,
            &[
                first(Current, 85.0, 0.5, [40.0, 25.0, 25.0, 15.0]),
                second(Turbine, 40.0, 0.25, [10.0, 60.0, 30.0, 0.0]),
                housing("Tank", 45.0, -12.0, 4.0),
                shaft(BY_KEY, 2.0, 3.0, 5.0),
                set(&[(p::WIDTH, 100.0), (p::TONE, -2.0)]),
            ],
        ),
        preset(
            "Engine room",
            PLACES,
            -14.0,
            &[
                first(Engine, 85.0, 1.0, [55.0, 25.0, 20.0, 20.0]),
                second(Pump, 65.0, 0.25, [50.0, 55.0, 50.0, 30.0]),
                housing("Tank", 60.0, -12.0, 3.0),
                shaft(BY_ITSELF, 1.5, 2.5, 60.0),
                speed(2.6),
                set(&[(p::WIDTH, 100.0), (p::TONE, -3.0), (p::WEAR, 35.0)]),
            ],
        ),
        preset(
            "Leaking pipes",
            PLACES,
            -4.0,
            &[
                first(Steam, 75.0, 0.5, [35.0, 55.0, 35.0, 80.0]),
                second(Pump, 65.0, 0.4, [45.0, 25.0, 60.0, 90.0]),
                housing("Pipe", 55.0, 0.0, 2.5),
                shaft(BY_ITSELF, 1.0, 1.8, 10.0),
                speed(0.6),
                set(&[(p::WIDTH, 100.0)]),
            ],
        ),
        preset(
            "Scrapyard wind",
            PLACES,
            -6.2,
            &[
                first(Turbine, 80.0, 1.0, [0.0, 90.0, 35.0, 0.0]),
                second(Squeal, 45.0, 1.0, [35.0, 60.0, 95.0, 90.0]),
                housing("Sheet iron", 55.0, 0.0, 3.0),
                shaft(BY_ITSELF, 2.0, 3.0, 40.0),
                speed(0.25),
                set(&[(p::WIDTH, 100.0), (p::WEAR, 80.0), (p::RATTLE, 40.0)]),
            ],
        ),
    ]
});
