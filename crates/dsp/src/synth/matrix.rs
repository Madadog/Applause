//! **What moves what.** Sixteen times over: a source, something it moves, and how
//! far. Everything else in the synth has one knob for one thing, and this is
//! for the rest, so it is short on purpose.

use super::graph::FX;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Source {
    #[default]
    Off,
    Lfo1,
    Lfo2,
    FilterEnv,
    FreeEnv,
    /// How hard the key was struck.
    Velocity,
    /// How high it is, middle C being nothing.
    Key,
    /// The wheel, and a note's own modulation on top of it.
    Wheel,
    /// Aftertouch.
    Pressure,
    /// The note's own bend, an octave being all of it.
    NoteBend,
    /// Somewhere new for every note.
    Chance,
    AmpEnv,
    /// What makes a sound: each at its loudest, heard or not.
    Osc1,
    Osc2,
    Sub,
    Noise,
}

impl Source {
    pub const COUNT: usize = 16;
    pub const ALL: [Self; Self::COUNT] = [
        Self::Off,
        Self::Lfo1,
        Self::Lfo2,
        Self::FilterEnv,
        Self::FreeEnv,
        Self::Velocity,
        Self::Key,
        Self::Wheel,
        Self::Pressure,
        Self::NoteBend,
        Self::Chance,
        Self::AmpEnv,
        Self::Osc1,
        Self::Osc2,
        Self::Sub,
        Self::Noise,
    ];
    pub const NAMES: [&'static str; Self::COUNT] = [
        "Off",
        "LFO 1",
        "LFO 2",
        "Filter envelope",
        "Envelope 3",
        "Velocity",
        "Key",
        "Wheel",
        "Pressure",
        "Note bend",
        "Chance",
        "Amp envelope",
        "Oscillator 1",
        "Oscillator 2",
        "Sub",
        "Noise",
    ];

    pub fn at(v: f32) -> Self {
        Self::ALL[(v.max(0.0).round() as usize).min(Self::ALL.len() - 1)]
    }

    pub fn name(self) -> &'static str {
        Self::NAMES[self as usize]
    }

    /// Whether it goes both ways from nothing, and not only up.
    pub fn both_ways(self) -> bool {
        matches!(
            self,
            Self::Lfo1 | Self::Lfo2 | Self::Key | Self::NoteBend | Self::Chance
        ) || self.sounds()
    }

    /// Whether it is one of those that make a sound.
    pub fn sounds(self) -> bool {
        matches!(self, Self::Osc1 | Self::Osc2 | Self::Sub | Self::Noise)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Dest {
    /// Of everything that has one.
    #[default]
    Pitch,
    Pitch2,
    Wave,
    Wave2,
    Width,
    Width2,
    Level,
    Level2,
    Sub,
    Noise,
    Cross,
    Ring,
    Detune,
    Cutoff,
    Resonance,
    Drive,
    Volume,
    Pan,
    /// Of the second oscillator's own copies.
    Detune2,
    LowCut,
    /// How far the second oscillator moves the filter.
    FilterFm,
    /// Of the first oscillator and of the second: its pitch stays where it is.
    Phase,
    Phase2,
    /// The first knob of each effect in the graph ([`super::graph`]), and how
    /// much of it there is.
    Fx1,
    Fx2,
    Fx3,
    Fx4,
    Fx5,
    Fx6,
    Mix1,
    Mix2,
    Mix3,
    Mix4,
    Mix5,
    Mix6,
}

impl Dest {
    /// The first knob of every effect, and the mix of each.
    pub const FX: [Self; FX] = [
        Self::Fx1,
        Self::Fx2,
        Self::Fx3,
        Self::Fx4,
        Self::Fx5,
        Self::Fx6,
    ];
    pub const MIX: [Self; FX] = [
        Self::Mix1,
        Self::Mix2,
        Self::Mix3,
        Self::Mix4,
        Self::Mix5,
        Self::Mix6,
    ];

    pub const COUNT: usize = 35;
    pub const ALL: [Self; Self::COUNT] = [
        Self::Pitch,
        Self::Pitch2,
        Self::Wave,
        Self::Wave2,
        Self::Width,
        Self::Width2,
        Self::Level,
        Self::Level2,
        Self::Sub,
        Self::Noise,
        Self::Cross,
        Self::Ring,
        Self::Detune,
        Self::Cutoff,
        Self::Resonance,
        Self::Drive,
        Self::Volume,
        Self::Pan,
        Self::Detune2,
        Self::LowCut,
        Self::FilterFm,
        Self::Phase,
        Self::Phase2,
        Self::Fx1,
        Self::Fx2,
        Self::Fx3,
        Self::Fx4,
        Self::Fx5,
        Self::Fx6,
        Self::Mix1,
        Self::Mix2,
        Self::Mix3,
        Self::Mix4,
        Self::Mix5,
        Self::Mix6,
    ];
    pub const NAMES: [&'static str; Self::COUNT] = [
        "Pitch",
        "Osc 2 pitch",
        "Wave",
        "Osc 2 wave",
        "Width",
        "Osc 2 width",
        "Osc 1 level",
        "Osc 2 level",
        "Sub",
        "Noise",
        "FM",
        "Ring",
        "Detune",
        "Cutoff",
        "Resonance",
        "Drive",
        "Volume",
        "Pan",
        "Osc 2 detune",
        "Low cut",
        "Filter FM",
        "Phase",
        "Osc 2 phase",
        "Effect 1",
        "Effect 2",
        "Effect 3",
        "Effect 4",
        "Effect 5",
        "Effect 6",
        "Effect 1 mix",
        "Effect 2 mix",
        "Effect 3 mix",
        "Effect 4 mix",
        "Effect 5 mix",
        "Effect 6 mix",
    ];

    pub fn at(v: f32) -> Self {
        Self::ALL[(v.max(0.0).round() as usize).min(Self::COUNT - 1)]
    }

    pub fn name(self) -> &'static str {
        Self::NAMES[self as usize]
    }

    /// How far `amount` (−1 to 1) takes it when the source is all the way up,
    /// in its own measure: semitones for a pitch, octaves for a frequency,
    /// places along the line for a wave, turns for a phase, and for the rest a
    /// share of the knob's travel. A pitch is finer near nothing, where vibrato
    /// is, and so is a phase.
    pub fn reach(self, amount: f32) -> f32 {
        match self {
            Self::Pitch | Self::Pitch2 => 24.0 * amount * amount.abs(),
            Self::Wave | Self::Wave2 => 4.0 * amount,
            Self::Width | Self::Width2 => 0.45 * amount,
            Self::Cutoff | Self::LowCut => 8.0 * amount,
            Self::Phase | Self::Phase2 => 2.0 * amount * amount.abs(),
            _ => amount,
        }
    }

    /// The amount that reaches `by`: [`reach`](Self::reach) backwards.
    pub fn amount(self, by: f32) -> f32 {
        let a = match self {
            Self::Pitch | Self::Pitch2 => (by.abs() / 24.0).sqrt().copysign(by),
            Self::Wave | Self::Wave2 => by / 4.0,
            Self::Width | Self::Width2 => by / 0.45,
            Self::Cutoff | Self::LowCut => by / 8.0,
            Self::Phase | Self::Phase2 => (by.abs() / 2.0).sqrt().copysign(by),
            _ => by,
        };
        a.clamp(-1.0, 1.0)
    }
}

/// One slot in use.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Route {
    pub(super) from: Source,
    pub(super) to: Dest,
    pub(super) reach: f32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reach_is_an_amount_and_back() {
        for dest in Dest::ALL {
            assert_eq!(Dest::at(dest as u8 as f32), dest);
            for a in [-1.0, -0.3, 0.0, 0.05, 0.7] {
                assert!(
                    (dest.amount(dest.reach(a)) - a).abs() < 1e-5,
                    "{dest:?} {a}"
                );
            }
        }
        for source in Source::ALL {
            assert_eq!(Source::at(source as u8 as f32), source);
        }
    }
}
