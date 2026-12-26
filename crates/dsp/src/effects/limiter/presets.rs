//! **What the limiter comes with**: ways to go about it more than amounts,
//! since how far a sound is pushed is up to how loud it already is.

use std::sync::LazyLock;

use super::Limiter as L;
use crate::shelf::Preset;

const CLEAN: f32 = 0.0;
const PUNCH: f32 = 1.0;
const LOUD: f32 = 2.0;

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
            // A net under a finished mix, at the ceiling most services ask for.
            preset("Safety net", "Whole mixes", &[(L::CEILING, -1.0)]),
            // Room for what making it an MP3 or an AAC puts back.
            preset(
                "Before an MP3",
                "Whole mixes",
                &[(L::CEILING, -2.0), (L::RELEASE, 150.0)],
            ),
            preset(
                "A little louder",
                "Whole mixes",
                &[(L::GAIN, 3.0), (L::CHARACTER, CLEAN), (L::RELEASE, 120.0)],
            ),
            preset(
                "Louder, drums kept",
                "Whole mixes",
                &[
                    (L::GAIN, 5.0),
                    (L::CHARACTER, PUNCH),
                    (L::RELEASE, 80.0),
                    (L::LINK, 80.0),
                ],
            ),
            preset(
                "As loud as it goes",
                "Whole mixes",
                &[
                    (L::GAIN, 7.0),
                    (L::CHARACTER, LOUD),
                    (L::RELEASE, 60.0),
                    (L::LINK, 60.0),
                    (L::CLIP, 1.0),
                    (L::CLIP_OVER, 2.0),
                ],
            ),
            preset(
                "Slow and steady",
                "Whole mixes",
                &[(L::GAIN, 2.0), (L::AUTO, 0.0), (L::RELEASE, 400.0)],
            ),
            preset(
                "Drum peaks off",
                "Drums",
                &[
                    (L::GAIN, 4.0),
                    (L::CHARACTER, LOUD),
                    (L::RELEASE, 30.0),
                    (L::CLIP, 1.0),
                    (L::CLIP_OVER, 1.0),
                ],
            ),
            preset(
                "Drums held down",
                "Drums",
                &[
                    (L::GAIN, 6.0),
                    (L::CEILING, -3.0),
                    (L::CHARACTER, PUNCH),
                    (L::AUTO, 0.0),
                    (L::RELEASE, 140.0),
                ],
            ),
            preset(
                "Bass on one level",
                "One track",
                &[
                    (L::GAIN, 5.0),
                    (L::CEILING, -4.0),
                    (L::CHARACTER, CLEAN),
                    (L::RELEASE, 250.0),
                ],
            ),
            preset(
                "Voice, never too loud",
                "One track",
                &[
                    (L::GAIN, 4.0),
                    (L::CEILING, -3.0),
                    (L::CHARACTER, CLEAN),
                    (L::RELEASE, 90.0),
                ],
            ),
            preset(
                "Two sides of their own",
                "One track",
                &[
                    (L::GAIN, 3.0),
                    (L::CEILING, -2.0),
                    (L::CHARACTER, PUNCH),
                    (L::LINK, 0.0),
                ],
            ),
            preset(
                "Louder, at the level it was",
                "To compare",
                &[(L::GAIN, 6.0), (L::CHARACTER, PUNCH), (L::MATCH, 1.0)],
            ),
            preset(
                "Hear what is taken",
                "To compare",
                &[(L::GAIN, 6.0), (L::LISTEN, 1.0)],
            ),
        ]
    });
    &ALL
}
