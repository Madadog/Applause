//! Knobs as data.
//!
//! A drum groove, a bass line and a comping style are all shaped by dials, and
//! a frontend should not need to know which. Each thing that can be shaped
//! publishes a list of [`ParamSpec`]; a panel is a loop over it, and what the
//! person turned is a [`Params`]: only the knobs they touched, by id. A knob
//! nobody touched keeps the default of whatever preset it is asked of, so one
//! set of `Params` can be carried from preset to preset.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// One knob: what it is called, how far it goes, and where it rests.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParamSpec {
    /// Stable: what [`Params`] stores.
    pub id: &'static str,
    pub name: &'static str,
    pub min: f32,
    pub max: f32,
    /// Where it rests — a preset moves this, see [`with_default`](Self::with_default).
    pub default: f32,
    /// The distance between detents; 0 for a smooth dial.
    pub step: f32,
    /// For a choice: the names of 0, 1, 2 … Empty for a dial.
    pub choices: &'static [&'static str],
    /// One sentence for a tooltip.
    pub help: &'static str,
}

impl ParamSpec {
    /// A smooth dial.
    pub const fn dial(
        id: &'static str,
        name: &'static str,
        range: (f32, f32),
        default: f32,
        help: &'static str,
    ) -> Self {
        Self {
            id,
            name,
            min: range.0,
            max: range.1,
            default,
            step: 0.0,
            choices: &[],
            help,
        }
    }

    /// A dial that only stops on whole numbers.
    pub const fn count(
        id: &'static str,
        name: &'static str,
        range: (i32, i32),
        default: i32,
        help: &'static str,
    ) -> Self {
        Self {
            id,
            name,
            min: range.0 as f32,
            max: range.1 as f32,
            default: default as f32,
            step: 1.0,
            choices: &[],
            help,
        }
    }

    /// One of several named things; the value is its index.
    pub const fn choice(
        id: &'static str,
        name: &'static str,
        choices: &'static [&'static str],
        default: usize,
        help: &'static str,
    ) -> Self {
        Self {
            id,
            name,
            min: 0.0,
            max: (choices.len() - 1) as f32,
            default: default as f32,
            step: 1.0,
            choices,
            help,
        }
    }

    /// The same knob resting somewhere else.
    pub fn with_default(mut self, value: f32) -> Self {
        self.default = self.fit(value);
        self
    }

    /// Whether it is an on/off switch.
    pub fn is_switch(&self) -> bool {
        self.choices == OFF_ON
    }

    /// The nearest value the knob can actually stand at.
    pub fn fit(&self, value: f32) -> f32 {
        let value = if value.is_finite() {
            value
        } else {
            self.default
        };
        let snapped = if self.step > 0.0 {
            self.min + ((value - self.min) / self.step).round() * self.step
        } else {
            value
        };
        snapped.clamp(self.min, self.max)
    }

    /// How a value reads: "Ride", "62", "0.35".
    pub fn show(&self, value: f32) -> String {
        let v = self.fit(value);
        if let Some(name) = self.choices.get(v as usize).filter(|_| v >= 0.0) {
            (*name).to_string()
        } else if self.step >= 1.0 || self.max - self.min >= 20.0 {
            format!("{v:.0}")
        } else {
            format!("{v:.2}")
        }
    }
}

/// The choices of a switch.
pub const OFF_ON: &[&str] = &["Off", "On"];

/// Knob positions by id. Holds only what somebody set.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Params(BTreeMap<String, f32>);

impl Params {
    pub fn new() -> Self {
        Self::default()
    }

    /// For presets and tests: `Params::of(&[("swing", 60.0)])`.
    pub fn of(values: &[(&str, f32)]) -> Self {
        Self(values.iter().map(|(k, v)| (k.to_string(), *v)).collect())
    }

    /// What was set, if anything.
    pub fn get(&self, id: &str) -> Option<f32> {
        self.0.get(id).copied()
    }

    /// What the knob stands at: what was set, or where it rests.
    pub fn value(&self, spec: &ParamSpec) -> f32 {
        spec.fit(self.get(spec.id).unwrap_or(spec.default))
    }

    pub fn set(&mut self, id: &str, value: f32) {
        self.0.insert(id.to_string(), value);
    }

    /// A copy with one knob moved, for trying something out.
    pub fn with(mut self, id: &str, value: f32) -> Self {
        self.set(id, value);
        self
    }

    /// Back to where the preset has it.
    pub fn reset(&mut self, id: &str) {
        self.0.remove(id);
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// `own` over these: what one player's knobs are, given everybody's.
    pub fn with_own(&self, own: &Params) -> Params {
        let mut out = self.clone();
        for (id, value) in own.iter() {
            out.set(id, value);
        }
        out
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, f32)> {
        self.0.iter().map(|(k, v)| (k.as_str(), *v))
    }
}

/// A [`Params`] read through the specs it is for: what an engine is handed, so
/// that asking for a knob by name always answers.
#[derive(Clone, Debug)]
pub(crate) struct Knobs(Vec<(&'static str, f32)>);

impl Knobs {
    pub(crate) fn new(specs: &[ParamSpec], params: &Params) -> Self {
        Self(specs.iter().map(|s| (s.id, params.value(s))).collect())
    }

    /// A knob that was not published is a mistake in this crate, and reads as 0.
    pub(crate) fn get(&self, id: &str) -> f32 {
        let found = self.0.iter().find(|(k, _)| *k == id);
        debug_assert!(found.is_some(), "no knob called {id}");
        found.map_or(0.0, |(_, v)| *v)
    }

    /// A knob that only some engines have.
    pub(crate) fn or(&self, id: &str, otherwise: f32) -> f32 {
        let found = self.0.iter().find(|(k, _)| *k == id);
        found.map_or(otherwise, |(_, v)| *v)
    }

    pub(crate) fn count(&self, id: &str) -> i64 {
        self.get(id).round() as i64
    }

    pub(crate) fn on(&self, id: &str) -> bool {
        self.get(id) >= 0.5
    }

    pub(crate) fn seed(&self) -> u64 {
        self.get("seed") as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SWING: ParamSpec = ParamSpec::dial("swing", "Swing", (50.0, 75.0), 50.0, "");
    const HATS: ParamSpec = ParamSpec::choice("hats", "Hats", &["Written", "Ride"], 0, "");

    #[test]
    fn a_knob_nobody_touched_stands_where_the_preset_put_it() {
        let mut p = Params::new();
        assert_eq!(p.value(&SWING.with_default(62.0)), 62.0);
        p.set("swing", 58.0);
        assert_eq!(p.value(&SWING.with_default(62.0)), 58.0);
        p.reset("swing");
        assert!(p.is_empty());
    }

    #[test]
    fn a_knob_cannot_be_turned_past_its_ends_or_between_its_detents() {
        assert_eq!(SWING.fit(90.0), 75.0);
        assert_eq!(SWING.fit(f32::NAN), 50.0);
        assert_eq!(HATS.fit(0.7), 1.0);
        assert_eq!(HATS.show(1.0), "Ride");
        assert_eq!(SWING.show(61.6), "62");
    }
}
