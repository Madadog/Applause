//! What it comes with, from a little haze to nothing but dust. All of them are
//! about as loud as what goes in, which a test keeps them to.

use std::sync::LazyLock;

use super::params::param as p;
use crate::shelf::Preset;

pub fn all() -> &'static [Preset] {
    static ALL: LazyLock<Vec<Preset>> = LazyLock::new(make);
    &ALL
}

/// Where in the lists of lengths each is.
mod length {
    pub const BAR: f32 = 1.0;
    pub const HALF: f32 = 3.0;
    pub const QUARTER: f32 = 5.0;
    pub const DOTTED: f32 = 6.0;
    pub const EIGHTH: f32 = 8.0;
    pub const SIXTEENTH: f32 = 10.0;
    pub const THIRTYSECOND: f32 = 12.0;
}

/// What the spread of the pitch lands on.
mod scale {
    pub const SEMITONES: f32 = 1.0;
    pub const OCTAVES: f32 = 2.0;
    pub const FIFTHS: f32 = 3.0;
    pub const MAJOR_CHORD: f32 = 4.0;
    pub const PENTATONIC: f32 = 8.0;
}

mod window {
    pub const FLAT: f32 = 1.0;
    pub const STRUCK: f32 = 2.0;
    pub const SWELLING: f32 = 3.0;
    pub const POINTED: f32 = 4.0;
}

fn make() -> Vec<Preset> {
    let mut all = Vec::new();
    let mut add = |family: &'static str, name: &'static str, sets: &[(u32, f32)]| {
        all.push(Preset {
            name,
            family,
            sets: sets.to_vec(),
            state: None,
        });
    };

    let family = "Gentle";
    add(
        family,
        "Haze",
        &[
            (p::POSITION, 0.12),
            (p::SPRAY, 0.12),
            (p::SIZE, 120.0),
            (p::DENSITY, 40.0),
            (p::WIDTH, 0.7),
            (p::SMEAR, 0.35),
            (p::FEEDBACK, 0.25),
            (p::MIX, 0.35),
            (p::OUTPUT, 2.9),
        ],
    );
    add(
        family,
        "Two of everyone",
        &[
            (p::POSITION, 0.018),
            (p::SPRAY, 0.012),
            (p::SIZE, 70.0),
            (p::DENSITY, 60.0),
            (p::SPREAD, 0.14),
            (p::WIDTH, 1.0),
            (p::FEEDBACK, 0.0),
            (p::MIX, 0.5),
            (p::OUTPUT, 0.2),
        ],
    );
    add(
        family,
        "Breath behind",
        &[
            (p::POSITION, 0.4),
            (p::SPRAY, 0.5),
            (p::SIZE, 260.0),
            (p::DENSITY, 24.0),
            (p::SPREAD, 0.1),
            (p::WIDTH, 0.8),
            (p::LOW_CUT, 180.0),
            (p::HIGH_CUT, 5_000.0),
            (p::FEEDBACK, 0.5),
            (p::SMEAR, 0.55),
            (p::MIX, 0.4),
            (p::OUTPUT, 3.3),
        ],
    );
    add(
        family,
        "Glass octave",
        &[
            (p::POSITION, 0.2),
            (p::SPRAY, 0.15),
            (p::SIZE, 160.0),
            (p::DENSITY, 34.0),
            (p::PITCH, 12.0),
            (p::WIDTH, 0.8),
            (p::LOW_CUT, 400.0),
            (p::FEEDBACK, 0.45),
            (p::SMEAR, 0.6),
            (p::MIX, 0.35),
            (p::OUTPUT, 2.8),
        ],
    );

    let family = "In time";
    add(
        family,
        "Dotted dust",
        &[
            (p::SYNC, 1.0),
            (p::BEHIND, length::DOTTED),
            (p::SPRAY, 0.02),
            (p::SIZE, 60.0),
            (p::EVERY_SYNC, 1.0),
            (p::EVERY, length::THIRTYSECOND),
            (p::JITTER, 0.1),
            (p::FEEDBACK, 0.55),
            (p::HIGH_CUT, 7_000.0),
            (p::LOW_CUT, 150.0),
            (p::WIDTH, 0.9),
            (p::MIX, 0.4),
            (p::OUTPUT, 3.9),
        ],
    );
    add(
        family,
        "Pecking",
        &[
            (p::SYNC, 1.0),
            (p::BEHIND, length::EIGHTH),
            (p::SPRAY, 0.0),
            (p::SIZE, 85.0),
            (p::EVERY_SYNC, 1.0),
            (p::EVERY, length::SIXTEENTH),
            (p::JITTER, 0.0),
            (p::WINDOW, window::STRUCK),
            (p::SPREAD, 12.0),
            (p::SCALE, scale::FIFTHS),
            (p::LEVELS, 0.4),
            (p::WIDTH, 0.8),
            (p::FEEDBACK, 0.3),
            (p::MIX, 0.5),
            (p::OUTPUT, 5.3),
        ],
    );
    add(
        family,
        "Backwards into the bar",
        &[
            (p::SYNC, 1.0),
            (p::BEHIND, length::QUARTER),
            (p::SPRAY, 0.0),
            (p::SIZE, 450.0),
            (p::EVERY_SYNC, 1.0),
            (p::EVERY, length::EIGHTH),
            (p::JITTER, 0.0),
            (p::WINDOW, window::SWELLING),
            (p::REVERSE, 1.0),
            (p::WIDTH, 0.6),
            (p::FEEDBACK, 0.25),
            (p::SMEAR, 0.3),
            (p::MIX, 0.6),
            (p::OUTPUT, 3.2),
        ],
    );
    add(
        family,
        "Picking through the bar",
        &[
            (p::SYNC, 1.0),
            (p::BEHIND, length::HALF),
            (p::SPRAY, 0.0),
            (p::SIZE, 110.0),
            (p::EVERY_SYNC, 1.0),
            (p::EVERY, length::SIXTEENTH),
            (p::JITTER, 0.0),
            (p::WINDOW, window::FLAT),
            (p::LFO_SHAPE, 5.0),
            (p::LFO_ROUND, 5.0),
            (p::TO_POSITION, 0.75),
            (p::FEEDBACK, 0.2),
            (p::MIX, 0.7),
            (p::OUTPUT, 2.1),
        ],
    );

    let family = "Harmony";
    add(
        family,
        "Halo",
        &[
            (p::POSITION, 0.25),
            (p::SPRAY, 0.35),
            (p::SIZE, 300.0),
            (p::DENSITY, 36.0),
            (p::SPREAD, 12.0),
            (p::SCALE, scale::OCTAVES),
            (p::WIDTH, 1.0),
            (p::LOW_CUT, 250.0),
            (p::FEEDBACK, 0.55),
            (p::SMEAR, 0.8),
            (p::MIX, 0.45),
            (p::OUTPUT, 2.7),
        ],
    );
    add(
        family,
        "Out of one note",
        &[
            (p::POSITION, 0.15),
            (p::SPRAY, 0.4),
            (p::SIZE, 180.0),
            (p::DENSITY, 40.0),
            (p::SPREAD, 12.0),
            (p::SCALE, scale::MAJOR_CHORD),
            (p::WIDTH, 0.9),
            (p::LOW_CUT, 200.0),
            (p::FEEDBACK, 0.3),
            (p::SMEAR, 0.5),
            (p::MIX, 0.5),
            (p::OUTPUT, 3.4),
        ],
    );
    add(
        family,
        "Bell tree",
        &[
            (p::POSITION, 0.1),
            (p::SPRAY, 0.8),
            (p::SIZE, 90.0),
            (p::DENSITY, 14.0),
            (p::JITTER, 1.0),
            (p::PITCH, 12.0),
            (p::SPREAD, 12.0),
            (p::SCALE, scale::PENTATONIC),
            (p::WINDOW, window::STRUCK),
            (p::LEVELS, 0.7),
            (p::WIDTH, 1.0),
            (p::LOW_CUT, 500.0),
            (p::FEEDBACK, 0.45),
            (p::SMEAR, 0.45),
            (p::MIX, 0.5),
            (p::OUTPUT, 5.6),
        ],
    );
    add(
        family,
        "Under the floor",
        &[
            (p::POSITION, 0.3),
            (p::SPRAY, 0.25),
            (p::SIZE, 380.0),
            (p::DENSITY, 22.0),
            (p::PITCH, -12.0),
            (p::HIGH_CUT, 2_200.0),
            (p::FEEDBACK, 0.4),
            (p::SMEAR, 0.6),
            (p::WIDTH, 0.5),
            (p::MIX, 0.45),
            (p::OUTPUT, 3.2),
        ],
    );

    let family = "Clouds";
    add(
        family,
        "Weather",
        &[
            (p::POSITION, 0.8),
            (p::SPRAY, 1.6),
            (p::SIZE, 420.0),
            (p::DENSITY, 60.0),
            (p::JITTER, 1.0),
            (p::SPREAD, 0.3),
            (p::REVERSE, 0.5),
            (p::WIDTH, 1.0),
            (p::LFO_SYNC, 0.0),
            (p::LFO_RATE, 0.07),
            (p::TO_POSITION, 0.6),
            (p::FEEDBACK, 0.6),
            (p::LOW_CUT, 120.0),
            (p::SMEAR, 0.9),
            (p::SMEAR_SIZE, 0.8),
            (p::MIX, 0.6),
        ],
    );
    add(
        family,
        "Held for ever",
        &[
            (p::FREEZE, 1.0),
            (p::POSITION, 0.1),
            (p::SPRAY, 0.3),
            (p::SIZE, 350.0),
            (p::DENSITY, 50.0),
            (p::JITTER, 1.0),
            (p::SPREAD, 0.1),
            (p::REVERSE, 0.5),
            (p::WIDTH, 0.9),
            (p::FEEDBACK, 0.0),
            (p::SMEAR, 0.7),
            (p::MIX, 0.5),
            (p::OUTPUT, 1.7),
        ],
    );
    add(
        family,
        "Slow comb",
        &[
            (p::POSITION, 0.03),
            (p::SPRAY, 0.004),
            (p::SIZE, 200.0),
            (p::DENSITY, 80.0),
            (p::LFO_SHAPE, 0.0),
            (p::LFO_ROUND, 11.0),
            (p::TO_POSITION, 0.9),
            (p::FEEDBACK, 0.75),
            (p::WIDTH, 0.7),
            (p::SMEAR, 0.15),
            (p::MIX, 0.5),
            (p::OUTPUT, -2.2),
        ],
    );
    add(
        family,
        "Swarm",
        &[
            (p::POSITION, 0.05),
            (p::SPRAY, 0.25),
            (p::SIZE, 45.0),
            (p::DENSITY, 220.0),
            (p::JITTER, 1.0),
            (p::SPREAD, 3.0),
            (p::WIDTH, 1.0),
            (p::LFO_SHAPE, 0.0),
            (p::LFO_ROUND, 9.0),
            (p::TO_PITCH, 0.25),
            (p::FEEDBACK, 0.35),
            (p::MIX, 0.7),
            (p::OUTPUT, 2.2),
        ],
    );

    let family = "Wrecked";
    add(
        family,
        "Broken glass",
        &[
            (p::POSITION, 0.02),
            (p::SPRAY, 0.7),
            (p::SIZE, 22.0),
            (p::DENSITY, 110.0),
            (p::JITTER, 1.0),
            (p::PITCH, 7.0),
            (p::SPREAD, 17.0),
            (p::SCALE, scale::SEMITONES),
            (p::WINDOW, window::STRUCK),
            (p::LEVELS, 0.5),
            (p::WIDTH, 1.0),
            (p::FEEDBACK, 0.4),
            (p::MIX, 0.5),
            (p::OUTPUT, 3.0),
        ],
    );
    add(
        family,
        "Buzzing wire",
        &[
            (p::POSITION, 0.01),
            (p::SPRAY, 0.0),
            (p::SIZE, 14.0),
            (p::DENSITY, 110.0),
            (p::JITTER, 0.0),
            (p::WINDOW, window::POINTED),
            (p::LFO_SHAPE, 5.0),
            (p::LFO_ROUND, 3.0),
            (p::TO_PITCH, 0.6),
            (p::TO_DENSITY, 0.4),
            (p::FEEDBACK, 0.8),
            (p::WIDTH, 0.3),
            (p::MIX, 0.45),
            (p::OUTPUT, 3.8),
        ],
    );
    add(
        family,
        "Down the well",
        &[
            (p::SYNC, 1.0),
            (p::BEHIND, length::EIGHTH),
            (p::SPRAY, 0.05),
            (p::SIZE, 240.0),
            (p::DENSITY, 26.0),
            (p::PITCH, -5.0),
            (p::FEEDBACK, 0.92),
            (p::HIGH_CUT, 9_000.0),
            (p::LOW_CUT, 60.0),
            (p::WIDTH, 0.6),
            (p::MIX, 0.6),
            (p::OUTPUT, 1.4),
        ],
    );
    add(
        family,
        "Only dust",
        &[
            (p::SYNC, 1.0),
            (p::BEHIND, length::BAR),
            (p::SPRAY, 2.0),
            (p::SIZE, 16.0),
            (p::DENSITY, 300.0),
            (p::JITTER, 1.0),
            (p::SPREAD, 24.0),
            (p::REVERSE, 0.5),
            (p::LEVELS, 0.6),
            (p::WIDTH, 1.0),
            (p::FEEDBACK, 0.5),
            (p::SMEAR, 0.2),
            (p::MIX, 0.85),
            (p::OUTPUT, 5.5),
        ],
    );
    all
}
