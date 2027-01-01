//! **What moves what**: eight slots of a source, a destination and an amount,
//! read by each note for itself every sixteen samples; but those whose source
//! goes at the speed of sound at every sample ([`super::quick`]).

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
    /// What the note plays, before its filter.
    Sound,
    /// And after it.
    Filtered,
}

impl Source {
    pub const COUNT: usize = 13;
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
        Self::Sound,
        Self::Filtered,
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
        "The sound",
        "The filter",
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
    /// How fast it goes along, where that is not its pitch.
    Speed,
}

impl Dest {
    pub const COUNT: usize = 11;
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
        Self::Speed,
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
        "Speed",
    ];

    /// How far a whole amount moves each, in its own measure: semitones, a
    /// share of the recording, octaves, decibels, octaves of loudness, a side.
    pub const REACH: [f32; Self::COUNT] = [24.0, 1.0, 1.0, 1.0, 6.0, 30.0, 4.0, 1.0, 4.0, 4.0, 2.0];
}

/// The slots that do anything.
#[derive(Clone, Copy, Debug)]
pub struct Matrix {
    slots: [Slot; p::SLOTS],
    used: usize,
}

/// One of them.
#[derive(Clone, Copy, Debug, Default)]
pub struct Slot {
    /// Which it is, from 0.
    pub number: u8,
    /// Its places in [`Source::ALL`] and [`Dest::ALL`].
    pub from: u8,
    pub to: u8,
    /// How far it goes, as [`Dest::REACH`] is measured.
    pub reach: f32,
}

impl Matrix {
    pub fn new(values: &Values) -> Self {
        let mut m = Self {
            slots: [Slot::default(); p::SLOTS],
            used: 0,
        };
        for n in 0..p::SLOTS as u32 {
            let id = p::MATRIX + 3 * n;
            let (from, to) = (values.pick(id), values.pick(id + 1));
            let amount = values.get(id + 2);
            if from == 0 || from >= Source::COUNT || to >= Dest::COUNT || amount == 0.0 {
                continue;
            }
            m.slots[m.used] = Slot {
                number: n as u8,
                from: from as u8,
                to: to as u8,
                reach: amount * Dest::REACH[to],
            };
            m.used += 1;
        }
        m
    }

    /// How far each destination is moved, `sources` standing where they do.
    #[inline]
    pub fn moves(&self, sources: &[f32; Source::COUNT]) -> [f32; Dest::COUNT] {
        let mut to = [0.0; Dest::COUNT];
        for slot in &self.slots[..self.used] {
            to[usize::from(slot.to)] += sources[usize::from(slot.from)] * slot.reach;
        }
        to
    }

    /// Without those that `takes` says it takes.
    pub fn without(mut self, mut takes: impl FnMut(&Slot) -> bool) -> Self {
        let mut stay = 0;
        for n in 0..self.used {
            if !takes(&self.slots[n]) {
                self.slots[stay] = self.slots[n];
                stay += 1;
            }
        }
        self.used = stay;
        self
    }

    /// The furthest `dest` can be moved, either way.
    pub fn most(&self, dest: Dest) -> f32 {
        let to = self.slots[..self.used].iter();
        to.filter(|s| s.to == dest as u8)
            .map(|s| s.reach.abs())
            .sum()
    }

    /// Whether `source` moves anything.
    pub fn uses(&self, source: Source) -> bool {
        let mut all = self.slots[..self.used].iter();
        all.any(|s| s.from == source as u8)
    }

    /// Whether anything moves `dest`.
    pub fn has(&self, dest: Dest) -> bool {
        self.slots[..self.used].iter().any(|s| s.to == dest as u8)
    }
}
