//! **What the noise remover comes with**: how far, and how carefully. None of them knows a
//! noise, which every recording has its own of, and each leaves the one that was learned.

use std::sync::LazyLock;

use super::NoiseRemover as N;
use crate::shelf::Preset;

pub fn presets() -> &'static [Preset] {
    static ALL: LazyLock<Vec<Preset>> = LazyLock::new(|| {
        let preset = |name, sets: &[(u32, f32)]| Preset {
            name,
            family: "How far",
            sets: sets.to_vec(),
            state: None,
        };
        vec![
            preset("A little, and nobody hears it", &[(N::AMOUNT, 8.0)]),
            preset("A voice by itself", &[(N::AMOUNT, 18.0), (N::SMOOTH, 60.0)]),
            preset("As far as it goes", &[(N::AMOUNT, 32.0), (N::OVER, 6.0), (N::SMOOTH, 75.0)]),
            preset("Plucked and struck things", &[(N::AMOUNT, 12.0), (N::SMOOTH, 15.0)]),
        ]
    });
    &ALL
}
