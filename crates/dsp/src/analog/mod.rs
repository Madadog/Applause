//! **Analog parts**: filters and effects modelled on the circuits of
//! particular machines, each at three qualities.
//!
//! The semi-modular synth is built from them, but nothing in here knows about
//! it: a part is told a sample rate, a quality and its knobs, and is handed
//! sound. Two shelves:
//!
//! - [`filters`] — one voice's filter, mono, with its cutoff and resonance
//!   given per sample so that they can be swept at audio rate.
//! - [`fx`] — one effect after the voices, stereo, with its knobs set between
//!   blocks.
//!
//! Each shelf is a list of [`Model`]s and one struct that can be any of them.
//! It keeps room for all of them from the start, so it changes model on the
//! audio thread without allocating. A saved patch holds an index into the
//! list: models are added at the end and never reordered.

pub mod filters;
pub mod fx;
pub mod osc;

/// How hard a part works to sound like its circuit, against what it costs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Quality {
    /// The cheapest that still sounds like the circuit: for big chords and
    /// slow computers.
    Eco,
    /// What everything plays at unless told otherwise.
    #[default]
    Good,
    /// The circuit solved as closely as is known how: for a bounce.
    Best,
}

impl Quality {
    pub const ALL: [Self; 3] = [Self::Eco, Self::Good, Self::Best];
    pub const NAMES: [&'static str; 3] = ["Eco", "Good", "Best"];

    /// From a parameter's value: 0, 1 or 2.
    pub fn at(v: f32) -> Self {
        Self::ALL[(v.max(0.0) as usize).min(Self::ALL.len() - 1)]
    }
}

/// The most knobs of its own a model may have.
pub const MAX_KNOBS: usize = 8;

/// One control a model has of its own, beyond the ones every part on its
/// shelf has.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Knob {
    pub name: &'static str,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    /// What the number is in, for the face: "Hz", "ms", "%", "dB" or "".
    pub unit: &'static str,
    /// Swept on a logarithmic scale (frequencies, times).
    pub log: bool,
    /// The names of its positions, if it is a switch: its value is an index.
    pub steps: &'static [&'static str],
}

impl Knob {
    /// A plain knob from `min` to `max`.
    pub const fn new(name: &'static str, min: f32, max: f32, default: f32) -> Self {
        Self {
            name,
            min,
            max,
            default,
            unit: "",
            log: false,
            steps: &[],
        }
    }

    /// A switch between `steps`, starting at the first.
    pub const fn switch(name: &'static str, steps: &'static [&'static str]) -> Self {
        Self {
            name,
            min: 0.0,
            max: steps.len() as f32 - 1.0,
            default: 0.0,
            unit: "",
            log: false,
            steps,
        }
    }

    pub const fn unit(mut self, unit: &'static str) -> Self {
        self.unit = unit;
        self
    }

    pub const fn log(mut self) -> Self {
        self.log = true;
        self
    }
}

/// What a part is modelled on, for the list it is picked from.
#[derive(Clone, Copy, Debug)]
pub struct Model {
    /// Short, shown in the list.
    pub name: &'static str,
    /// The circuit or machine it follows, and what is particular about it.
    pub after: &'static str,
    /// Its own controls, set by index. At most [`MAX_KNOBS`].
    pub knobs: &'static [Knob],
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_model_has_more_knobs_than_there_is_room_for() {
        for m in filters::MODELS.iter().chain(fx::MODELS) {
            assert!(m.knobs.len() <= MAX_KNOBS, "{}", m.name);
            for k in m.knobs {
                assert!(
                    k.min <= k.default && k.default <= k.max,
                    "{} {}",
                    m.name,
                    k.name
                );
            }
        }
    }
}
