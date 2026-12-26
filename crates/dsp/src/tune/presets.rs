//! **What the pitch corrector comes with**: from help nobody is to notice to a
//! machine that has never had a throat.
//!
//! Where one names a key it is only to be somewhere: set your own, or take the
//! song's.

use std::sync::LazyLock;

use super::params::param::*;
use crate::shelf::Preset;

const EARLY: (u32, f32) = (CHARACTER, 0.0);
const ROBOT: (u32, f32) = (CHARACTER, 2.0);
const PLAYED: (u32, f32) = (FROM, 1.0);

// Where each is in `params::PARTS`.
const OCTAVE_DOWN: f32 = 1.0;
const FOURTH_DOWN: f32 = 4.0;
const THIRD_DOWN: f32 = 5.0;
const SAME: f32 = 6.0;
const THIRD_UP: f32 = 7.0;
const FIFTH_UP: f32 = 9.0;
const OCTAVE_UP: f32 = 11.0;
const LOWEST: f32 = 12.0;

/// At once, and as it is written.
const HARD: [(u32, f32); 2] = [(SPEED, 0.0), (HUMANISE, 0.0)];

/// Harmony voice `v`: what it sings, how loud, where, with what throat, and how
/// loosely.
fn voice(v: u32, part: f32, db: f32, pan: f32, formant: f32, loose: f32) -> [(u32, f32); 5] {
    let at = HARMONY + 10 * v;
    [
        (at + PART, part),
        (at + LEVEL, db),
        (at + PAN, pan),
        (at + COLOUR, formant),
        (at + LOOSE, loose),
    ]
}

pub fn all() -> &'static [Preset] {
    static ALL: LazyLock<Vec<Preset>> = LazyLock::new(build);
    &ALL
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

    let f = "Correction";
    add(
        f,
        "Nobody will know",
        &[&[(SPEED, 70.0), (HUMANISE, 60.0), (FLEX, 18.0), (GLIDE, 30.0)]],
    );
    add(
        f,
        "Slow song",
        &[&[
            (SPEED, 140.0),
            (HUMANISE, 80.0),
            (FLEX, 25.0),
            (GLIDE, 60.0),
        ]],
    );
    add(
        f,
        "Lead vocal",
        &[&[(SPEED, 20.0), (HUMANISE, 30.0), (FLEX, 6.0)]],
    );
    add(f, "Tight for doubling", &[&[(SPEED, 8.0), (HUMANISE, 0.0)]]);
    add(
        f,
        "Calmer vibrato",
        &[&[(SPEED, 40.0), (HUMANISE, 40.0), (VIBRATO, -65.0)]],
    );
    add(
        f,
        "For singing along to",
        &[&[(LATENCY, 1.0), (SPEED, 25.0), (HUMANISE, 30.0)]],
    );

    let f = "Hard";
    add(
        f,
        "As it was in the nineties",
        &[&[EARLY, (FORMANTS, 1.0)], &HARD],
    );
    add(f, "Steps with the throat kept", &[&[EARLY], &HARD]);
    add(f, "Glossy", &[&HARD, &[(BREATH, 14.0), (FORMANT, 0.6)]]);
    add(
        f,
        "Low and hard",
        &[&HARD, &[(FORMANT, -2.0), (THROAT, 25.0), (OUTPUT, 2.0)]],
    );
    add(f, "Melting from note to note", &[&HARD, &[(GLIDE, 150.0)]]);
    add(
        f,
        "Five notes only",
        &[&HARD, &[EARLY, (FORMANTS, 1.0), (KEY, 9.0), (SCALE, 11.0)]],
    );

    let f = "Another voice";
    add(
        f,
        "An octave down",
        &[&[
            (SPEED, 12.0),
            (OCTAVE, -1.0),
            (FORMANT, -1.0),
            (OUTPUT, 1.0),
        ]],
    );
    add(
        f,
        "Giant",
        &[&[
            (SPEED, 20.0),
            (FORMANT, -5.0),
            (THROAT, 60.0),
            (OUTPUT, 3.0),
        ]],
    );
    add(
        f,
        "Small creature",
        &[&HARD, &[(OCTAVE, 1.0), (FORMANT, 5.0), (OUTPUT, -1.0)]],
    );
    add(
        f,
        "Mostly air",
        &[&[(SPEED, 40.0), (BREATH, 100.0), (LEAD, -12.0), (OUTPUT, 6.0)]],
    );
    add(
        f,
        "A vibrato of its own",
        &[&[
            (SPEED, 20.0),
            (VIBRATO, -90.0),
            (DEPTH, 38.0),
            (RATE, 5.7),
            (ONSET, 280.0),
        ]],
    );

    let f = "Robot";
    add(f, "Robot", &[&HARD, &[ROBOT]]);
    add(
        f,
        "One-note robot",
        &[&HARD, &[ROBOT, (KEY, 9.0), (SCALE, 25.0), (OUTPUT, 0.5)]],
    );
    add(
        f,
        "Tube in the mouth",
        &[&[
            ROBOT,
            (SPEED, 0.0),
            (HUMANISE, 0.0),
            (GLIDE, 70.0),
            (CARRIER, 1.0),
            (HISS, 12.0),
            (OUTPUT, -1.0),
        ]],
    );
    add(
        f,
        "Many machines",
        &[
            &HARD,
            &[
                ROBOT,
                (KEY, 9.0),
                (SCALE, 2.0),
                (UNISON, 5.0),
                (DETUNE, 24.0),
                (WIDTH, 90.0),
                (OUTPUT, 1.0),
            ],
            &voice(0, THIRD_UP, -5.0, -0.7, 0.0, 0.0),
            &voice(1, FIFTH_UP, -7.0, 0.7, 0.0, 0.0),
        ],
    );
    add(f, "Whisper", &[&[ROBOT, (CARRIER, 4.0)]]);
    add(
        f,
        "Deep and dark",
        &[
            &HARD,
            &[ROBOT, (OCTAVE, -1.0), (CARRIER, 3.0), (UNISON, 2.0)],
        ],
    );
    add(
        f,
        "Chords from a side-chain",
        &[
            &HARD,
            &[ROBOT, PLAYED, (OCTAVES, 0.0), (UNPLAYED, 2.0)],
            &[
                (CARRIER, 1.0),
                (UNISON, 3.0),
                (DETUNE, 14.0),
                (WIDTH, 80.0),
                (OUTPUT, 1.0),
            ],
        ],
    );

    let f = "Harmony";
    let lead = [(SPEED, 20.0), (HUMANISE, 25.0), (KEY, 9.0), (SCALE, 2.0)];
    add(
        f,
        "A third above",
        &[&lead, &voice(0, THIRD_UP, -7.0, 0.35, 0.3, 45.0)],
    );
    add(
        f,
        "A voice either side",
        &[
            &lead,
            &voice(0, THIRD_UP, -8.0, -0.8, 0.4, 50.0),
            &voice(1, FOURTH_DOWN, -8.0, 0.8, -0.4, 60.0),
        ],
    );
    add(
        f,
        "Choir of yourself",
        &[
            &lead,
            &voice(0, THIRD_UP, -6.0, -0.7, 0.8, 85.0),
            &voice(1, FIFTH_UP, -8.0, 0.7, 1.2, 100.0),
            &voice(2, THIRD_DOWN, -7.0, -0.95, -0.7, 90.0),
            &voice(3, OCTAVE_DOWN, -7.0, 0.95, -1.5, 95.0),
        ],
    );
    add(
        f,
        "Sung twice more",
        &[
            &lead[..2],
            &voice(0, SAME, -5.0, -0.9, -0.5, 100.0),
            &voice(1, SAME, -5.0, 0.9, 0.5, 100.0),
        ],
    );
    add(
        f,
        "Octaves",
        &[
            &lead[..2],
            &voice(0, OCTAVE_DOWN, -5.0, 0.0, -0.8, 20.0),
            &voice(1, OCTAVE_UP, -13.0, 0.0, 0.8, 30.0),
        ],
    );
    add(
        f,
        "Harmony from a side-chain",
        &[
            &lead[..2],
            &[(OUTPUT, -1.5)],
            &voice(0, LOWEST, -6.0, -0.6, -0.5, 40.0),
            &voice(1, LOWEST + 1.0, -7.0, 0.6, 0.0, 50.0),
            &voice(2, LOWEST + 2.0, -7.0, -0.9, 0.4, 60.0),
            &voice(3, LOWEST + 3.0, -8.0, 0.9, 0.7, 70.0),
        ],
    );
    all
}
