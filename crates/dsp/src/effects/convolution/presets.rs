//! **What it comes with**: for each, where it is, and how it is used there.
//! Turned up or down so that none is louder than what it is put on.

use std::sync::LazyLock;

use super::params::param as p;
use super::spaces;
use crate::shelf::Preset;

pub fn presets() -> &'static [Preset] {
    static ALL: LazyLock<Vec<Preset>> = LazyLock::new(all);
    &ALL
}

fn all() -> Vec<Preset> {
    let mut out = Vec::new();
    let mut family = "";
    let mut put = |name: &'static str, space: &str, sets: &[(u32, f32)]| {
        if space.is_empty() {
            family = name;
            return;
        }
        let space = spaces::called(space).expect("there is one of that name");
        let mut all = vec![(p::SPACE, space.number as f32)];
        all.extend(sets);
        out.push(Preset {
            name,
            family,
            sets: all,
            state: None,
        });
    };

    put("Rooms", "", &[]);
    put(
        "Room Around It",
        "Wooden Room",
        &[(p::MIX, 0.25), (p::OUTPUT, 3.0)],
    );
    put(
        "Close Walls",
        "Small Room",
        &[(p::MIX, 0.3), (p::EARLY, 0.6), (p::OUTPUT, 3.5)],
    );
    put("Live Room", "Live Room", &[(p::MIX, 0.3), (p::OUTPUT, 2.0)]);
    put(
        "Drums in Stone",
        "Drum Room",
        &[
            (p::MIX, 0.33),
            (p::DECAY, 0.8),
            (p::LOW_CUT, 70.0),
            (p::OUTPUT, 2.5),
        ],
    );
    put(
        "Vocal Chamber",
        "Echo Chamber",
        &[
            (p::MIX, 0.24),
            (p::PRE_DELAY, 28.0),
            (p::LOW, 0.7),
            (p::LOW_CUT, 190.0),
            (p::HIGH_CUT, 9_000.0),
            (p::DUCK, 4.0),
            (p::OUTPUT, 2.5),
        ],
    );

    put("Halls and Churches", "", &[]);
    put(
        "Chamber Music",
        "Small Hall",
        &[(p::MIX, 0.3), (p::OUTPUT, 1.0)],
    );
    put(
        "Concert Hall",
        "Large Hall",
        &[(p::MIX, 0.32), (p::OUTPUT, 2.5)],
    );
    put(
        "Wide Strings",
        "Medium Hall",
        &[
            (p::MIX, 0.38),
            (p::SIZE, 1.25),
            (p::DECAY, 1.2),
            (p::PRE_DELAY, 18.0),
            (p::WIDTH, 1.35),
            (p::SWAY, 0.3),
            (p::OUTPUT, 1.0),
        ],
    );
    put(
        "Back Row",
        "Large Hall",
        &[
            (p::MIX, 0.8),
            (p::EARLY, 0.25),
            (p::HIGH_CUT, 5_500.0),
            (p::OUTPUT, 1.0),
        ],
    );
    put(
        "Choir Loft",
        "Church",
        &[(p::MIX, 0.33), (p::PRE_DELAY, 12.0), (p::OUTPUT, 3.0)],
    );
    put(
        "Cathedral",
        "Cathedral",
        &[(p::MIX, 0.36), (p::LOW, 0.8), (p::OUTPUT, 2.5)],
    );

    put("Plates and Springs", "", &[]);
    put(
        "Vocal Plate",
        "Bright Plate",
        &[
            (p::MIX, 0.22),
            (p::PRE_DELAY, 35.0),
            (p::LOW_CUT, 220.0),
            (p::DECAY, 0.8),
            (p::OUTPUT, 2.0),
        ],
    );
    put(
        "Snare Plate",
        "Short Plate",
        &[
            (p::MIX, 0.3),
            (p::LOW_CUT, 260.0),
            (p::WIDTH, 1.2),
            (p::OUTPUT, 2.5),
        ],
    );
    put(
        "Slow Plate",
        "Dark Plate",
        &[
            (p::MIX, 0.32),
            (p::PRE_DELAY, 20.0),
            (p::SWAY, 0.4),
            (p::OUTPUT, 2.5),
        ],
    );
    put(
        "Foil",
        "Gold Foil",
        &[(p::MIX, 0.28), (p::LOW_CUT, 120.0), (p::OUTPUT, 2.5)],
    );
    put(
        "Guitar Spring",
        "Spring Tank",
        &[
            (p::MIX, 0.3),
            (p::FEED, 1.0),
            (p::WIDTH, 0.6),
            (p::OUTPUT, 2.5),
        ],
    );
    put(
        "Drip",
        "Short Spring",
        &[
            (p::MIX, 0.55),
            (p::FEED, 1.0),
            (p::LOW_CUT, 250.0),
            (p::OUTPUT, 5.5),
        ],
    );

    put("Speakers", "", &[]);
    put(
        "Four Twelves",
        "Guitar 4x12, Centre",
        &[(p::MIX, 1.0), (p::OUTPUT, 5.0)],
    );
    put(
        "Four Twelves, Edge",
        "Guitar 4x12, Edge",
        &[(p::MIX, 1.0), (p::OUTPUT, 2.5)],
    );
    put(
        "One Twelve",
        "Guitar 1x12, Centre",
        &[(p::MIX, 1.0), (p::OUTPUT, 4.0)],
    );
    put(
        "Bass Stack",
        "Bass 8x10",
        &[(p::MIX, 1.0), (p::OUTPUT, -2.0)],
    );
    put(
        "Kitchen Radio",
        "Kitchen Radio",
        &[(p::MIX, 1.0), (p::OUTPUT, 5.5), (p::FEED, 1.0)],
    );
    put(
        "On the Telephone",
        "Telephone",
        &[(p::MIX, 1.0), (p::OUTPUT, 6.0), (p::FEED, 1.0)],
    );
    put(
        "Megaphone",
        "Megaphone",
        &[(p::MIX, 1.0), (p::OUTPUT, 6.5), (p::FEED, 1.0)],
    );

    put("Odd Places and Effects", "", &[]);
    put(
        "Tiled Bathroom",
        "Tiled Bathroom",
        &[(p::MIX, 0.35), (p::LOW_CUT, 130.0), (p::OUTPUT, 4.0)],
    );
    put(
        "Bottom of the Stairs",
        "Stairwell",
        &[(p::MIX, 0.36), (p::OUTPUT, 3.0)],
    );
    put("Woods", "Forest", &[(p::MIX, 0.4), (p::OUTPUT, 4.0)]);
    put(
        "Slap off the Wall",
        "Slapback",
        &[(p::MIX, 0.36), (p::OUTPUT, 3.5)],
    );
    put(
        "Gated Drums",
        "Gated",
        &[(p::MIX, 0.42), (p::LOW_CUT, 90.0), (p::OUTPUT, 4.0)],
    );
    put("Backwards", "Reverse", &[(p::MIX, 0.5), (p::OUTPUT, 3.0)]);
    put(
        "Cloud Behind",
        "Cloud",
        &[
            (p::MIX, 0.5),
            (p::DUCK, 16.0),
            (p::SWAY, 0.6),
            (p::LOW_CUT, 160.0),
            (p::OUTPUT, 6.0),
        ],
    );
    put(
        "Glass",
        "Glass",
        &[(p::MIX, 0.4), (p::SWAY, 0.3), (p::OUTPUT, 1.5)],
    );
    put(
        "Pedal Down",
        "Open Strings",
        &[(p::MIX, 0.2), (p::OUTPUT, -1.5)],
    );
    out
}
