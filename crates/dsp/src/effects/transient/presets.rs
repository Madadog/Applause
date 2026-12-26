//! **What the transient shaper comes with.**
//!
//! What brings a beginning out has the rest turned down for it, so that they
//! can be compared by what they do and not by how loud they are.

use std::sync::LazyLock;

use super::Transient as T;
use crate::shelf::Preset;

fn preset(name: &'static str, family: &'static str, sets: &[(u32, f32)]) -> Preset {
    Preset {
        name,
        family,
        sets: sets.to_vec(),
        state: None,
    }
}

pub fn presets() -> &'static [Preset] {
    static ALL: LazyLock<Vec<Preset>> = LazyLock::new(|| {
        vec![
            preset(
                "More snap",
                "Drums",
                &[
                    (T::ATTACK, 6.0),
                    (T::ATTACK_MS, 8.0),
                    (T::OUTPUT, -2.0),
                    (T::CLIP, 1.0),
                ],
            ),
            preset(
                "Tight and dry",
                "Drums",
                &[
                    (T::ATTACK, 3.0),
                    (T::SUSTAIN, -12.0),
                    (T::SUSTAIN_MS, 150.0),
                    (T::CLIP, 1.0),
                ],
            ),
            preset(
                "Let the room in",
                "Drums",
                &[
                    (T::SUSTAIN, 9.0),
                    (T::SUSTAIN_MS, 400.0),
                    (T::ATTACK, -2.0),
                    (T::OUTPUT, -1.5),
                    (T::CLIP, 1.0),
                ],
            ),
            preset(
                "Kick with less boom",
                "Drums",
                &[
                    (T::WORKS_ON, 1.0),
                    (T::SPLIT, 180.0),
                    (T::ATTACK, 3.0),
                    (T::SUSTAIN, -15.0),
                    (T::SUSTAIN_MS, 180.0),
                    (T::CLIP, 1.0),
                ],
            ),
            preset(
                "Longer kick",
                "Drums",
                &[
                    (T::WORKS_ON, 1.0),
                    (T::SPLIT, 140.0),
                    (T::SUSTAIN, 9.0),
                    (T::SUSTAIN_MS, 300.0),
                    (T::OUTPUT, -2.0),
                    (T::CLIP, 1.0),
                ],
            ),
            preset(
                "Snare crack",
                "Drums",
                &[
                    (T::WORKS_ON, 1.0),
                    (T::SPLIT, 1_200.0),
                    (T::HIGH_ATTACK, 9.0),
                    (T::HIGH_SUSTAIN, -4.0),
                    (T::ATTACK_MS, 6.0),
                    (T::OUTPUT, -1.0),
                    (T::CLIP, 1.0),
                ],
            ),
            preset(
                "Hats that sit back",
                "Drums",
                &[
                    (T::WORKS_ON, 1.0),
                    (T::SPLIT, 5_000.0),
                    (T::HIGH_ATTACK, -9.0),
                    (T::HIGH_SUSTAIN, 3.0),
                    (T::ATTACK_MS, 12.0),
                    (T::SENSITIVITY, 70.0),
                ],
            ),
            preset(
                "Pluck that speaks",
                "Notes",
                &[
                    (T::ATTACK, 7.0),
                    (T::ATTACK_MS, 20.0),
                    (T::SUSTAIN, 2.0),
                    (T::OUTPUT, -2.5),
                    (T::CLIP, 1.0),
                ],
            ),
            preset(
                "Bass with a front",
                "Notes",
                &[
                    (T::WORKS_ON, 1.0),
                    (T::SPLIT, 250.0),
                    (T::HIGH_ATTACK, 8.0),
                    (T::ATTACK_MS, 25.0),
                    (T::OUTPUT, -1.0),
                    (T::CLIP, 1.0),
                ],
            ),
            preset(
                "Piano further away",
                "Notes",
                &[
                    (T::ATTACK, -9.0),
                    (T::ATTACK_MS, 35.0),
                    (T::SUSTAIN, 5.0),
                    (T::SUSTAIN_MS, 600.0),
                    (T::OUTPUT, 1.0),
                    (T::CLIP, 1.0),
                ],
            ),
            preset(
                "Chords as a bed",
                "Notes",
                &[
                    (T::ATTACK, -15.0),
                    (T::ATTACK_MS, 80.0),
                    (T::SENSITIVITY, 80.0),
                    (T::OUTPUT, 1.5),
                    (T::CLIP, 1.0),
                ],
            ),
            preset(
                "Only the beats of a loop",
                "Loops",
                &[
                    (T::ATTACK, 4.0),
                    (T::SUSTAIN, -24.0),
                    (T::SUSTAIN_MS, 90.0),
                    (T::SENSITIVITY, 80.0),
                    (T::CLIP, 1.0),
                ],
            ),
            preset(
                "The kick moves all of it",
                "Loops",
                &[
                    (T::ATTACK, 6.0),
                    (T::LISTENS_TO, 200.0),
                    (T::ATTACK_MS, 25.0),
                    (T::OUTPUT, -2.0),
                    (T::CLIP, 1.0),
                ],
            ),
            preset(
                "A little life in a mix",
                "Loops",
                &[
                    (T::ATTACK, 2.5),
                    (T::SENSITIVITY, 40.0),
                    (T::OUTPUT, -0.5),
                    (T::CLIP, 1.0),
                ],
            ),
        ]
    });
    &ALL
}
