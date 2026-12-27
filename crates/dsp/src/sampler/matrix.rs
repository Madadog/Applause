//! **What moves what**: eight slots of a source, a destination and an amount,
//! read by each note for itself every sixteen samples.

use super::params::{param as p, Values};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Source {
    Off,
    Lfo1,
    Lfo2,
    Envelope,
    Amp,
    Velocity,
    Key,
    Wheel,
    Pressure,
    Random,
    Note,
}

impl Source {
    pub const COUNT: usize = 11;
    pub const ALL: [Self; Self::COUNT] = [
        Self::Off,
        Self::Lfo1,
        Self::Lfo2,
        Self::Envelope,
        Self::Amp,
        Self::Velocity,
        Self::Key,
        Self::Wheel,
        Self::Pressure,
        Self::Random,
        Self::Note,
    ];
    pub const NAMES: [&'static str; Self::COUNT] = [
        "Off",
        "LFO 1",
        "LFO 2",
        "Envelope 2",
        "Amp envelope",
        "Velocity",
        "Key",
        "Wheel",
        "Pressure",
        "Random",
        "Note modulation",
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Dest {
    Pitch,
    Fine,
    /// How much of LFO 1 is in the pitch.
    Vibrato,
    Start,
    Cutoff,
    Resonance,
    Volume,
    Pan,
    Lfo1,
    Lfo2,
}

impl Dest {
    pub const COUNT: usize = 10;
    pub const ALL: [Self; Self::COUNT] = [
        Self::Pitch,
        Self::Fine,
        Self::Vibrato,
        Self::Start,
        Self::Cutoff,
        Self::Resonance,
        Self::Volume,
        Self::Pan,
        Self::Lfo1,
        Self::Lfo2,
    ];
    pub const NAMES: [&'static str; Self::COUNT] = [
        "Pitch",
        "Fine pitch",
        "Vibrato",
        "Start",
        "Cutoff",
        "Resonance",
        "Volume",
        "Pan",
        "LFO 1 rate",
        "LFO 2 rate",
    ];

    /// How far a whole amount moves each, in its own measure: semitones, a
    /// share of the recording, octaves, decibels, octaves of loudness, a side.
    pub const REACH: [f32; Self::COUNT] = [24.0, 1.0, 1.0, 1.0, 6.0, 30.0, 4.0, 1.0, 4.0, 4.0];
}

/// The slots that do anything.
#[derive(Clone, Copy, Debug)]
pub struct Matrix {
    slots: [(u8, u8, f32); p::SLOTS],
    used: usize,
}

impl Matrix {
    pub fn new(values: &Values) -> Self {
        let mut m = Self {
            slots: [(0, 0, 0.0); p::SLOTS],
            used: 0,
        };
        for n in 0..p::SLOTS as u32 {
            let id = p::MATRIX + 3 * n;
            let (from, to) = (values.pick(id), values.pick(id + 1));
            let amount = values.get(id + 2);
            if from == 0 || from >= Source::COUNT || to >= Dest::COUNT || amount == 0.0 {
                continue;
            }
            m.slots[m.used] = (from as u8, to as u8, amount * Dest::REACH[to]);
            m.used += 1;
        }
        m
    }

    /// How far each destination is moved, `sources` standing where they do.
    #[inline]
    pub fn moves(&self, sources: &[f32; Source::COUNT]) -> [f32; Dest::COUNT] {
        let mut to = [0.0; Dest::COUNT];
        for &(source, dest, amount) in &self.slots[..self.used] {
            to[usize::from(dest)] += sources[usize::from(source)] * amount;
        }
        to
    }

    /// Whether `source` moves anything.
    pub fn uses(&self, source: Source) -> bool {
        self.slots[..self.used].iter().any(|s| s.0 == source as u8)
    }

    /// Whether anything moves `dest`.
    pub fn has(&self, dest: Dest) -> bool {
        self.slots[..self.used].iter().any(|s| s.1 == dest as u8)
    }
}
