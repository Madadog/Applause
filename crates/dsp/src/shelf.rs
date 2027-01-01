//! **The sounds that come with a processor**, for everything that lists them:
//! its window, its presets menu, and the tests that play every one.
//!
//! A processor made since this was written says what it comes with here and
//! nowhere else. The older ones have lists of their own.

use applause_plugin::BuiltinId;

/// One of them: the parameters it sets, everything it does not name being where
/// it rests.
#[derive(Clone, Debug, Default)]
pub struct Preset {
    pub name: &'static str,
    /// The heading it is under; one list, if they are all under one.
    pub family: &'static str,
    pub sets: Vec<(u32, f32)>,
    /// What it has beyond parameters: see
    /// [`Plugin::takes_state`](applause_plugin::Plugin::takes_state).
    pub state: Option<Vec<u8>>,
}

/// What `id` comes with, in the order it is listed.
pub fn presets(id: BuiltinId) -> &'static [Preset] {
    match id {
        BuiltinId::Fm => crate::fm::presets(),
        BuiltinId::Wavetable => crate::wavetable::presets(),
        BuiltinId::Sampler => crate::sampler::presets(),
        BuiltinId::ElectricPiano => crate::keys::electric::presets(),
        BuiltinId::Organ => crate::keys::organ::presets(),
        BuiltinId::Limiter => crate::effects::limiter::presets(),
        BuiltinId::Multiband => crate::effects::multiband::presets(),
        BuiltinId::Split => crate::effects::split::presets(),
        BuiltinId::Transient => crate::effects::transient::presets(),
        BuiltinId::DeEsser => crate::effects::deesser::presets(),
        BuiltinId::NoiseRemover => crate::effects::denoise::presets(),
        BuiltinId::Convolution => crate::effects::convolution::presets(),
        BuiltinId::Granular => crate::effects::granular::presets(),
        BuiltinId::Glitch => crate::effects::glitch::presets(),
        BuiltinId::VocalTune => crate::tune::presets(),
        BuiltinId::Vocoder => crate::tune::vocoder::presets(),
        BuiltinId::Machinery => crate::machinery::presets(),
        BuiltinId::Shaper(s) => crate::shapers::presets(s),
        _ => &[],
    }
}
