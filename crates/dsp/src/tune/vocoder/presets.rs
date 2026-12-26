//! **What the vocoder comes with.**

use std::sync::LazyLock;

use super::params::param::*;
use crate::shelf::Preset;

pub fn all() -> &'static [Preset] {
    static ALL: LazyLock<Vec<Preset>> = LazyLock::new(build);
    &ALL
}

/// `LAYOUT` with the voice on this track and the synth in here.
const ALONE: (u32, f32) = (LAYOUT, 2.0);

/// The curve: `db` at each of a few places from the bottom to the top, and
/// straight lines between.
fn curve(at: &[(f32, f32)]) -> Vec<(u32, f32)> {
    let db = |x: f32| {
        let after = at.iter().position(|p| p.0 >= x).unwrap_or(at.len() - 1);
        let (a, b) = (at[after.saturating_sub(1)], at[after]);
        match b.0 > a.0 {
            true => a.1 + (b.1 - a.1) * ((x - a.0) / (b.0 - a.0)).clamp(0.0, 1.0),
            false => b.1,
        }
    };
    (0..GAINS)
        .map(|k| (GAIN + k as u32, db(k as f32 / (GAINS - 1) as f32).round()))
        .collect()
}

fn build() -> Vec<Preset> {
    let mut all = Vec::new();
    let mut add = |family, name, sets: &[&[(u32, f32)]]| {
        all.push(Preset {
            name,
            family,
            sets: sets.concat(),
            state: None,
        });
    };

    let f = "On the synth's track";
    add(
        f,
        "Sixteen bands",
        &[&[(BANDS, 3.0), (ATTACK, 5.0), (RELEASE, 50.0)]],
    );
    add(
        f,
        "Every word",
        &[&[
            (BANDS, 7.0),
            (KIND, 1.0),
            (ATTACK, 2.0),
            (RELEASE, 25.0),
            (WHITE, 85.0),
            (EVEN, 80.0),
            (OWN, 25.0),
        ]],
    );
    add(
        f,
        "Wide pad",
        &[&[
            (BANDS, 6.0),
            (KIND, 1.0),
            (ATTACK, 25.0),
            (RELEASE, 350.0),
            (SPREAD, 85.0),
            (HISS, 40.0),
        ]],
    );
    add(
        f,
        "Eight bands and a buzz",
        &[&[
            (BANDS, 0.0),
            (WIDE, 130.0),
            (ATTACK, 1.0),
            (RELEASE, 12.0),
            (HISS, 90.0),
            (WHITE, 30.0),
            (OUTPUT, -1.0),
        ]],
    );
    add(
        f,
        "Smaller than it was",
        &[&[(BANDS, 5.0), (FORMANT, 6.0), (TILT, -1.0), (HISS, 50.0)]],
    );
    add(
        f,
        "Bigger than it was",
        &[&[(BANDS, 5.0), (FORMANT, -5.0), (TILT, 1.5), (OUTPUT, 2.5)]],
    );
    add(
        f,
        "Over the telephone",
        &[
            &[
                (BANDS, 4.0),
                (LOW, 250.0),
                (HIGH, 4_500.0),
                (RELEASE, 30.0),
                (OUTPUT, 7.0),
            ],
            &curve(&[
                (0.0, -12.0),
                (0.3, 0.0),
                (0.6, 4.0),
                (0.9, 0.0),
                (1.0, -8.0),
            ]),
        ],
    );
    add(
        f,
        "Smeared",
        &[&[
            (BANDS, 6.0),
            (KIND, 1.0),
            (ATTACK, 60.0),
            (RELEASE, 1_100.0),
            (HISS, 20.0),
            (SPREAD, 50.0),
            (OUTPUT, -2.0),
        ]],
    );
    add(
        f,
        "Every other band",
        &[
            &[(BANDS, 4.0), (KIND, 1.0), (WIDE, 60.0), (OUTPUT, 3.0)],
            &(0..GAINS as u32)
                .map(|k| (GAIN + k, if k / 2 % 2 == 0 { 4.0 } else { -36.0 }))
                .collect::<Vec<_>>(),
        ],
    );

    let f = "On the voice's track";
    add(
        f,
        "One low note",
        &[&[
            ALONE,
            (NOTE, 40.0),
            (CHORD, 0.0),
            (UNISON, 3.0),
            (DETUNE, 14.0),
        ]],
    );
    add(
        f,
        "Minor chord",
        &[&[
            ALONE,
            (NOTE, 45.0),
            (CHORD, 4.0),
            (BANDS, 5.0),
            (UNISON, 3.0),
            (SPREAD, 70.0),
            (DETUNE, 10.0),
            (OUTPUT, 4.0),
        ]],
    );
    add(
        f,
        "Choir of machines",
        &[&[
            ALONE,
            (NOTE, 45.0),
            (CHORD, 8.0),
            (BANDS, 6.0),
            (KIND, 1.0),
            (UNISON, 5.0),
            (DETUNE, 22.0),
            (SPREAD, 100.0),
            (RELEASE, 120.0),
            (OUTPUT, 2.5),
        ]],
    );
    add(
        f,
        "Hollow",
        &[&[
            ALONE,
            (WAVE, 1.0),
            (NOTE, 45.0),
            (CHORD, 1.0),
            (UNISON, 1.0),
            (BANDS, 3.0),
            (RELEASE, 60.0),
        ]],
    );
    add(
        f,
        "Whisper",
        &[&[
            ALONE,
            (WAVE, 3.0),
            (BANDS, 7.0),
            (KIND, 1.0),
            (ATTACK, 2.0),
            (RELEASE, 20.0),
            (TILT, 1.0),
            (OUTPUT, 2.5),
        ]],
    );
    add(
        f,
        "Keys from a side-chain",
        &[&[
            ALONE,
            (UNPLAYED, 2.0),
            (BANDS, 5.0),
            (UNISON, 3.0),
            (DETUNE, 12.0),
            (SPREAD, 60.0),
            (OUTPUT, 3.5),
        ]],
    );
    add(
        f,
        "Beside the voice",
        &[&[
            ALONE,
            (CHORD, 2.0),
            (BANDS, 5.0),
            (UNISON, 3.0),
            (SPREAD, 90.0),
            (VOICE, -3.0),
        ]],
    );
    let f = "The side-chain plays";
    add(
        f,
        "The other way round",
        &[&[
            (LAYOUT, 1.0),
            (BANDS, 5.0),
            (KIND, 1.0),
            (RELEASE, 35.0),
            (OUTPUT, -3.0),
        ]],
    );
    all
}
