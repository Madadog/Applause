//! **What the multiband compressor comes with.**
//!
//! The lines are where they are for a sound at the level a track usually has:
//! −16 LUFS or so, with peaks in the low band about −8 dB, −14 in the middle
//! and −22 at the top.

use std::sync::LazyLock;

use super::{param, Field, Multiband as M};
use crate::shelf::Preset;

/// What one band does, in the order it is said: turned down above this level by
/// this ratio, up below that one by that, in and out in so many milliseconds,
/// and a gain.
struct Band {
    down: (f32, f32),
    up: (f32, f32),
    times: (f32, f32),
    gain: f32,
}

const fn band(down: (f32, f32), up: (f32, f32), times: (f32, f32), gain: f32) -> Band {
    Band {
        down,
        up,
        times,
        gain,
    }
}

/// Not turned up at all.
const NOT: (f32, f32) = (-60.0, 1.0);

fn preset(name: &'static str, family: &'static str, bands: &[Band], rest: &[(u32, f32)]) -> Preset {
    let mut sets = vec![(M::BANDS, f32::from(bands.len() == 4))];
    for (k, b) in bands.iter().enumerate() {
        sets.extend([
            (param(k, Field::DownFrom), b.down.0),
            (param(k, Field::DownRatio), b.down.1),
            (param(k, Field::UpFrom), b.up.0),
            (param(k, Field::UpRatio), b.up.1),
            (param(k, Field::Attack), b.times.0),
            (param(k, Field::Release), b.times.1),
            (param(k, Field::Gain), b.gain),
        ]);
    }
    sets.extend_from_slice(rest);
    Preset {
        name,
        family,
        sets,
        state: None,
    }
}

/// Every band pressed from both sides until it is all but one level, a few
/// decibels wide: what is loud comes down hard, what is quiet comes up nearly as
/// hard, and both quickly enough to be heard doing it.
fn over_the_top() -> [Band; 3] {
    [
        band((-20.0, 30.0), (-25.0, 4.0), (14.0, 180.0), 6.0),
        band((-20.0, 30.0), (-26.0, 4.0), (8.0, 140.0), 5.0),
        band((-28.0, 30.0), (-33.0, 4.0), (4.0, 90.0), 6.0),
    ]
}

const LOW: [(u32, f32); 2] = [(M::CROSS[0], 110.0), (M::CROSS[1], 2_800.0)];

pub fn presets() -> &'static [Preset] {
    static ALL: LazyLock<Vec<Preset>> = LazyLock::new(|| {
        let with = |more: &[(u32, f32)]| [&LOW[..], more].concat();
        vec![
            preset(
                "Over the top",
                "Up and down",
                &over_the_top(),
                &with(&[(M::MOST, 30.0), (M::QUIET, -70.0), (M::KNEE, 3.0)]),
            ),
            preset(
                "A third of over the top",
                "Up and down",
                &over_the_top(),
                &with(&[
                    (M::DEPTH, 33.0),
                    (M::OUTPUT, -3.0),
                    (M::MOST, 30.0),
                    (M::QUIET, -70.0),
                    (M::KNEE, 3.0),
                ]),
            ),
            preset(
                "Slow squeeze",
                "Up and down",
                &over_the_top(),
                &with(&[
                    (M::DEPTH, 60.0),
                    (M::TIME, 4.0),
                    (M::OUTPUT, -3.0),
                    (M::READS, 1.0),
                    (M::KNEE, 12.0),
                ]),
            ),
            preset(
                "Bring up what is quiet",
                "Up and down",
                &[
                    band((-6.0, 1.0), (-22.0, 2.0), (40.0, 250.0), -1.0),
                    band((-6.0, 1.0), (-24.0, 2.5), (25.0, 200.0), -1.0),
                    band((-6.0, 1.0), (-32.0, 2.5), (12.0, 150.0), 0.0),
                ],
                &with(&[(M::MOST, 14.0), (M::KNEE, 10.0)]),
            ),
            preset(
                "Master glue",
                "Whole mixes",
                &[
                    band((-20.0, 1.6), NOT, (40.0, 250.0), 1.0),
                    band((-22.0, 1.5), NOT, (30.0, 200.0), 1.0),
                    band((-28.0, 1.5), NOT, (20.0, 150.0), 1.0),
                    band((-34.0, 1.5), NOT, (10.0, 100.0), 1.0),
                ],
                &[
                    (M::CROSS[0], 120.0),
                    (M::CROSS[1], 1_200.0),
                    (M::CROSS[2], 6_500.0),
                    (M::KNEE, 12.0),
                    (M::READS, 1.0),
                ],
            ),
            preset(
                "Dense master",
                "Whole mixes",
                &[
                    band((-18.0, 3.0), (-32.0, 1.6), (20.0, 200.0), 3.0),
                    band((-20.0, 2.5), (-34.0, 1.8), (12.0, 160.0), 3.0),
                    band((-27.0, 2.5), (-40.0, 1.8), (8.0, 120.0), 3.5),
                    band((-33.0, 2.5), (-46.0, 1.8), (4.0, 80.0), 3.5),
                ],
                &[
                    (M::CROSS[0], 120.0),
                    (M::CROSS[1], 1_200.0),
                    (M::CROSS[2], 6_500.0),
                    (M::KNEE, 8.0),
                    (M::MOST, 10.0),
                ],
            ),
            preset(
                "Hold the low end",
                "Whole mixes",
                &[
                    band((-20.0, 4.0), NOT, (15.0, 180.0), 3.0),
                    band((0.0, 1.0), NOT, (15.0, 160.0), 0.0),
                    band((0.0, 1.0), NOT, (8.0, 110.0), 0.0),
                ],
                &[(M::CROSS[0], 130.0), (M::CROSS[1], 2_500.0)],
            ),
            preset(
                "Drums forward",
                "Drums",
                &[
                    band((-15.0, 3.0), (-30.0, 2.0), (25.0, 120.0), 2.0),
                    band((-18.0, 3.0), (-32.0, 3.0), (15.0, 100.0), 2.5),
                    band((-26.0, 3.0), (-38.0, 3.0), (6.0, 70.0), 3.0),
                ],
                &with(&[(M::MOST, 18.0), (M::KNEE, 6.0)]),
            ),
            preset(
                "The room behind the drums",
                "Drums",
                &[
                    band((-30.0, 6.0), (-36.0, 3.0), (3.0, 90.0), 4.0),
                    band((-34.0, 8.0), (-40.0, 4.0), (1.0, 80.0), 8.0),
                    band((-40.0, 8.0), (-46.0, 4.0), (0.5, 60.0), 6.0),
                ],
                &with(&[(M::MIX, 45.0), (M::OUTPUT, 7.5), (M::MOST, 24.0)]),
            ),
            preset(
                "Steady bass",
                "Bass",
                &[
                    band((-20.0, 5.0), (-28.0, 2.0), (12.0, 160.0), 5.0),
                    band((-20.0, 3.0), (-34.0, 1.5), (10.0, 140.0), 4.0),
                    band((-26.0, 3.0), NOT, (6.0, 90.0), 2.0),
                ],
                &[(M::CROSS[0], 90.0), (M::CROSS[1], 700.0), (M::MOST, 10.0)],
            ),
            preset(
                "Even voice",
                "Voice",
                &[
                    band((-22.0, 2.5), NOT, (15.0, 180.0), 2.0),
                    band((-22.0, 3.0), (-36.0, 1.6), (8.0, 140.0), 5.0),
                    band((-30.0, 3.0), (-46.0, 1.5), (3.0, 90.0), 4.0),
                ],
                &[
                    (M::CROSS[0], 180.0),
                    (M::CROSS[1], 3_500.0),
                    (M::OUTPUT, 1.0),
                    (M::MOST, 8.0),
                    (M::KNEE, 10.0),
                ],
            ),
            preset(
                "Fewer esses",
                "Voice",
                &[
                    band((0.0, 1.0), NOT, (15.0, 160.0), 0.0),
                    band((0.0, 1.0), NOT, (15.0, 160.0), 0.0),
                    band((-36.0, 6.0), NOT, (0.5, 50.0), 0.0),
                    band((-42.0, 4.0), NOT, (0.5, 50.0), 0.0),
                ],
                &[
                    (M::CROSS[0], 180.0),
                    (M::CROSS[1], 4_500.0),
                    (M::CROSS[2], 9_000.0),
                    (M::KNEE, 4.0),
                ],
            ),
            preset(
                "Softer top",
                "Whole mixes",
                &[
                    band((0.0, 1.0), NOT, (25.0, 220.0), 0.0),
                    band((0.0, 1.0), NOT, (15.0, 160.0), 0.0),
                    band((-36.0, 3.0), NOT, (3.0, 80.0), 0.0),
                ],
                &[
                    (M::CROSS[0], 150.0),
                    (M::CROSS[1], 3_500.0),
                    (M::KNEE, 10.0),
                ],
            ),
        ]
    });
    &ALL
}
