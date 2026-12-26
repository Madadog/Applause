//! **What the organ comes with**: registrations, as they are written, and what
//! the switches are at.
//!
//! All are as loud as the synth's: a chord of four in the middle of the keyboard
//! is at −17 LUFS where it is loudest, which a test holds them to; the number
//! after the registration is what it takes for that, in dB.

use std::sync::LazyLock;

use super::params::param as p;
use super::registration::read;
use crate::shelf::Preset;

const FULL: &str = "Loud";
const SMALL: &str = "Small combos";
const QUIET: &str = "Quiet";
const OTHER: &str = "Like something else";
const STRAIGHT: &str = "Without the rotary";

/// Percussion: 0 for the second harmonic and 1 for the third, soft or not, fast
/// or not.
fn struck(harmonic: f32, soft: f32, fast: f32) -> [(u32, f32); 4] {
    [
        (p::PERCUSSION, 1.0),
        (p::HARMONIC, harmonic),
        (p::SOFT, soft),
        (p::FAST, fast),
    ]
}

/// The vibrato on the upper manual, at so many.
fn shaken(kind: f32) -> [(u32, f32); 2] {
    [(p::VIBRATO, kind), (p::VIBRATO_UPPER, 1.0)]
}

fn preset(
    name: &'static str,
    family: &'static str,
    bars: &str,
    db: f32,
    more: &[&[(u32, f32)]],
) -> Preset {
    let bars = read(bars).unwrap_or_default().into_iter().enumerate();
    let mut sets: Vec<(u32, f32)> = bars.map(|(k, out)| (p::UPPER + k as u32, out)).collect();
    sets.push((p::VOLUME, db));
    sets.extend(more.iter().copied().flatten());
    Preset {
        name,
        family,
        sets,
        state: None,
    }
}

const C3: f32 = 5.0;
const V3: f32 = 4.0;
const C1: f32 = 1.0;
const FASTER: (u32, f32) = (p::SPEED, 2.0);

pub static PRESETS: LazyLock<Vec<Preset>> = LazyLock::new(|| {
    vec![
        preset("The first three", SMALL, "88 8000 000", 0.0, &[]),
        preset(
            "The first three, struck",
            SMALL,
            "88 8000 000",
            0.0,
            &[&struck(1.0, 1.0, 1.0), &shaken(C3)],
        ),
        preset(
            "Trio, with a left hand and feet",
            SMALL,
            "88 8000 000",
            1.4,
            &[
                &struck(1.0, 1.0, 1.0),
                &shaken(C3),
                &[
                    (p::LOWER_BELOW, 60.0),
                    (p::PEDALS_BELOW, 41.0),
                    (p::LOWER, 0.0),
                    (p::LOWER + 1, 0.0),
                    (p::LOWER + 2, 8.0),
                    (p::LOWER + 3, 4.0),
                    (p::LOWER + 4, 2.0),
                    (p::PEDALS, 8.0),
                    (p::PEDALS + 1, 5.0),
                ],
            ],
        ),
        preset(
            "Bright trio",
            SMALL,
            "88 8000 008",
            -0.1,
            &[&struck(0.0, 0.0, 1.0), &shaken(C3), &[(p::TAKES, 0.0)]],
        ),
        preset(
            "Everything out",
            FULL,
            "88 8888 888",
            -4.4,
            &[&shaken(C3), &[FASTER, (p::DRIVE, 35.0)]],
        ),
        preset(
            "Shout",
            FULL,
            "88 8800 008",
            -2.1,
            &[
                &shaken(C3),
                &[FASTER, (p::DRIVE, 40.0), (p::ROTARY_DRIVE, 45.0)],
            ],
        ),
        preset(
            "Into the valves",
            FULL,
            "88 8600 000",
            -4.2,
            &[&[
                (p::DRIVE, 78.0),
                (p::ROTARY_DRIVE, 65.0),
                (p::TONE, 3.0),
                (p::CLICK, 60.0),
            ]],
        ),
        preset(
            "Roaring",
            FULL,
            "88 8767 054",
            -5.7,
            &[&[
                FASTER,
                (p::DRIVE, 90.0),
                (p::ROTARY_DRIVE, 80.0),
                (p::DISTANCE, 0.4),
            ]],
        ),
        preset(
            "Ballad",
            QUIET,
            "84 6000 003",
            2.4,
            &[&shaken(C1), &[(p::CLICK, 25.0), (p::DRIVE, 10.0)]],
        ),
        preset(
            "Flutes",
            QUIET,
            "00 8400 000",
            3.7,
            &[&shaken(C1), &[(p::CLICK, 12.0), (p::DRIVE, 5.0)]],
        ),
        preset(
            "Hymn",
            QUIET,
            "40 7654 321",
            3.0,
            &[&[(p::CLICK, 15.0), (p::DRIVE, 5.0), (p::DISTANCE, 2.0)]],
        ),
        preset(
            "Low and high",
            QUIET,
            "80 0000 008",
            0.6,
            &[&shaken(C3), &[(p::CLICK, 30.0)]],
        ),
        preset(
            "Whistling",
            QUIET,
            "80 0000 888",
            -3.4,
            &[&shaken(V3), &[FASTER, (p::CLICK, 20.0)]],
        ),
        preset(
            "Something like a clarinet",
            OTHER,
            "00 8080 840",
            -1.8,
            &[&shaken(C1), &[(p::CLICK, 15.0)]],
        ),
        preset(
            "Something like brass",
            OTHER,
            "00 6876 540",
            0.3,
            &[&[FASTER, (p::DRIVE, 45.0), (p::CLICK, 20.0)]],
        ),
        preset(
            "Something like strings",
            OTHER,
            "00 4567 765",
            -1.7,
            &[&shaken(V3), &[(p::CLICK, 8.0), (p::DISTANCE, 1.5)]],
        ),
        preset(
            "Nothing but the percussion",
            OTHER,
            "00 0000 000",
            4.6,
            &[&struck(0.0, 0.0, 0.0), &[(p::CLICK, 60.0)]],
        ),
        preset(
            "Dance bass",
            STRAIGHT,
            "80 8000 000",
            1.4,
            &[
                &struck(1.0, 0.0, 1.0),
                &[(p::ROTARY, 0.0), (p::DRIVE, 45.0), (p::CLICK, 70.0)],
            ],
        ),
        preset(
            "Dance chords",
            STRAIGHT,
            "88 8000 808",
            -1.3,
            &[
                &struck(0.0, 0.0, 1.0),
                &[(p::TAKES, 0.0)],
                &[(p::ROTARY, 0.0), (p::DRIVE, 35.0), (p::CLICK, 65.0)],
            ],
        ),
        preset(
            "Chorus and nothing else",
            STRAIGHT,
            "88 8400 000",
            -0.8,
            &[&shaken(C3), &[(p::ROTARY, 0.0)]],
        ),
        preset(
            "Old, and it leaks",
            FULL,
            "88 8000 003",
            -0.7,
            &[
                &shaken(C3),
                &[
                    (p::LEAK, 100.0),
                    (p::DIRT, 250.0),
                    (p::CLICK, 90.0),
                    (p::DRIVE, 50.0),
                ],
            ],
        ),
    ]
});

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::organ::params::TABLE;

    #[test]
    fn every_registration_is_one() {
        for p in PRESETS.iter() {
            let bars = p.sets.iter().filter(|s| s.0 < 9).count();
            assert_eq!(bars, 9, "{}", p.name);
        }
    }

    #[test]
    fn no_drawbar_is_out_for_nothing() {
        for preset in PRESETS.iter() {
            let is = |id: u32| {
                let set = preset.sets.iter().rev().find(|s| s.0 == id);
                set.map_or_else(|| TABLE.spec(id).unwrap().rest, |s| s.1)
            };
            let taken = is(p::PERCUSSION) > 0.5 && is(p::TAKES) > 0.5;
            assert!(!taken || is(p::UPPER + 8) == 0.0, "{}", preset.name);
        }
    }
}
