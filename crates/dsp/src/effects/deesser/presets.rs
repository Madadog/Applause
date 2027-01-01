//! **What the de-esser comes with.** They differ in where a sound begins to be sharp,
//! and in how much of it may go before a voice lisps.

use std::sync::LazyLock;

use super::DeEsser as D;
use crate::shelf::Preset;

pub fn presets() -> &'static [Preset] {
    static ALL: LazyLock<Vec<Preset>> = LazyLock::new(|| {
        let preset = |name, family, sets: &[(u32, f32)]| Preset {
            name,
            family,
            sets: sets.to_vec(),
            state: None,
        };
        vec![
            preset("A touch", "Voice", &[(D::MOST, 4.0), (D::FROM, -4.0)]),
            preset("High voice", "Voice", &[(D::SPLIT, 6_500.0)]),
            preset("Low voice", "Voice", &[(D::SPLIT, 4_500.0)]),
            preset(
                "Firm, for a voice that is made loud",
                "Voice",
                &[(D::MOST, 14.0), (D::FROM, -12.0), (D::RELEASE, 60.0)],
            ),
            preset(
                "Speech, all of it turned down",
                "Voice",
                &[(D::TURNS, 1.0), (D::MOST, 6.0), (D::RELEASE, 60.0)],
            ),
            preset(
                "Strings of a guitar under fingers",
                "Other",
                &[(D::SPLIT, 3_500.0), (D::FROM, -14.0), (D::MOST, 9.0), (D::RELEASE, 25.0)],
            ),
            preset(
                "Hard cymbals",
                "Other",
                &[(D::SPLIT, 7_000.0), (D::FROM, -10.0), (D::MOST, 6.0), (D::RELEASE, 120.0)],
            ),
        ]
    });
    &ALL
}
