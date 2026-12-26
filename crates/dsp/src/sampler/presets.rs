//! **What it comes with**: where the knobs stand, over one of the sounds in
//! [`super::made`].
//!
//! A preset has no map of its own. Loaded over somebody's own recordings it is
//! what it does to them that is wanted (the filter, the wobble, the old
//! machine), and the recordings stay.

use std::sync::LazyLock;

use super::filter::Kind as Filter;
use super::kernel::Care;
use super::matrix::{Dest, Source};
use super::params::{param as p, NO_TIME};
use crate::shelf::Preset;

pub const FAMILIES: [&str; 5] = ["Pads", "Keys and plucks", "Bass", "Drums", "Old machine"];

/// The sounds it is made of, as [`super::made::NAMES`] counts them.
#[derive(Clone, Copy)]
enum Sound {
    Glass = 1,
    Choir,
    Strings,
    Mallet,
    Pluck,
    Bass,
    Kit,
    Beat,
}

/// One being written down.
struct S(Vec<(u32, f32)>, u32);

impl S {
    fn of(sound: Sound) -> Self {
        Self(vec![(p::SOUND, sound as u8 as f32)], 1)
    }

    fn set(mut self, id: u32, value: f32) -> Self {
        self.0.push((id, value));
        self
    }

    fn volume(self, db: f32) -> Self {
        self.set(p::VOLUME, db)
    }

    fn amp(self, attack: f32, decay: f32, sustain: f32, release: f32) -> Self {
        self.set(p::ATTACK, attack.max(NO_TIME))
            .set(p::DECAY, decay)
            .set(p::SUSTAIN, sustain)
            .set(p::RELEASE, release)
    }

    fn second(self, attack: f32, decay: f32, sustain: f32, release: f32) -> Self {
        self.set(p::MOD_ENV, attack.max(NO_TIME))
            .set(p::MOD_ENV + 2, decay)
            .set(p::MOD_ENV + 3, sustain)
            .set(p::MOD_ENV + 4, release)
    }

    fn filter(self, kind: Filter, cutoff: f32, resonance: f32) -> Self {
        self.set(p::FILTER, kind as u8 as f32)
            .set(p::CUTOFF, cutoff)
            .set(p::RESONANCE, resonance)
    }

    /// One more slot of the matrix: the first is the wheel's.
    fn moves(mut self, from: Source, to: Dest, by: f32) -> Self {
        let id = p::MATRIX + 3 * self.1;
        self.1 += 1;
        self.set(id, from as u8 as f32)
            .set(id + 1, to as u8 as f32)
            .set(id + 2, by)
    }

    fn old(self, bits: f32, rate: f32) -> Self {
        self.set(p::BITS, bits)
            .set(p::HOLD_RATE, rate)
            .set(p::QUALITY, Care::Vintage as u8 as f32)
    }
}

pub fn all() -> &'static [Preset] {
    static ALL: LazyLock<Vec<Preset>> = LazyLock::new(written);
    &ALL
}

fn written() -> Vec<Preset> {
    let mut all = Vec::new();
    let mut add = |family: usize, name: &'static str, s: S| {
        all.push(Preset {
            name,
            family: FAMILIES[family],
            sets: s.0,
            state: None,
        });
    };
    let lfo = p::lfo;

    let pads = 0;
    add(
        pads,
        "Glass Bowls",
        S::of(Sound::Glass)
            .amp(0.35, 4.0, 0.7, 2.2)
            .moves(Source::Random, Dest::Start, 0.9)
            .volume(0.0),
    );
    add(
        pads,
        "Choir, Slowly",
        S::of(Sound::Choir)
            .amp(0.6, 2.0, 0.9, 1.4)
            .set(lfo(0, p::LFO_RATE), 5.2)
            .set(lfo(0, p::LFO_DELAY), 1.2)
            .moves(Source::Lfo1, Dest::Fine, 0.12)
            .moves(Source::Random, Dest::Start, 0.9)
            .volume(0.0),
    );
    add(
        pads,
        "String Section",
        S::of(Sound::Strings)
            .amp(0.16, 1.0, 0.95, 0.5)
            .filter(Filter::Low12, 5_000.0, 0.0)
            .set(p::TOUCH_CUTOFF, 1.6)
            .set(lfo(0, p::LFO_RATE), 5.6)
            .set(lfo(0, p::LFO_DELAY), 0.6)
            .moves(Source::Lfo1, Dest::Fine, 0.09)
            .moves(Source::Random, Dest::Start, 0.9)
            .volume(-1.5),
    );
    add(
        pads,
        "Strings Through a Door",
        S::of(Sound::Strings)
            .amp(0.9, 2.0, 0.9, 2.0)
            .filter(Filter::Low24, 480.0, 5.0)
            .second(2.2, 5.0, 0.3, 2.0)
            .set(p::ENV_CUTOFF, 2.4)
            .set(lfo(1, p::LFO_RATE), 0.13)
            .moves(Source::Lfo2, Dest::Cutoff, 0.12)
            .moves(Source::Random, Dest::Start, 0.9)
            .volume(-1.0),
    );
    add(
        pads,
        "Breathing in Time",
        S::of(Sound::Glass)
            .set(p::PITCH, -12.0)
            .amp(0.05, 1.0, 1.0, 1.0)
            .filter(Filter::Low24, 900.0, 3.0)
            .set(lfo(0, p::LFO_TIME), 7.0)
            .set(lfo(0, p::LFO_SHAPE), 3.0)
            .moves(Source::Lfo1, Dest::Cutoff, 0.35)
            .moves(Source::Lfo1, Dest::Volume, 0.4)
            .volume(-6.5),
    );

    let keys = 1;
    add(
        keys,
        "Wooden Bars",
        S::of(Sound::Mallet)
            .amp(0.0, 30.0, 1.0, 0.5)
            .set(p::TOUCH, 0.6)
            .volume(-5.0),
    );
    add(
        keys,
        "Bars and Water",
        S::of(Sound::Mallet)
            .amp(0.0, 30.0, 1.0, 1.4)
            .set(p::PITCH, 12.0)
            .filter(Filter::Band, 1_400.0, 0.0)
            .set(p::KEY_CUTOFF, 0.8)
            .set(lfo(1, p::LFO_RATE), 3.1)
            .moves(Source::Lfo2, Dest::Pan, 0.5)
            .moves(Source::Lfo2, Dest::Cutoff, 0.1)
            .volume(-1.0),
    );
    add(
        keys,
        "Plain Strings",
        S::of(Sound::Pluck).amp(0.0, 30.0, 1.0, 0.18).volume(-1.0),
    );
    add(
        keys,
        "Muted Strings",
        S::of(Sound::Pluck)
            .amp(0.0, 0.35, 0.0, 0.1)
            .filter(Filter::Low12, 900.0, 0.0)
            .set(p::KEY_CUTOFF, 0.6)
            .set(p::TOUCH_CUTOFF, 1.5)
            .volume(2.0),
    );
    add(
        keys,
        "Backwards Glass",
        S::of(Sound::Glass)
            .amp(1.2, 0.05, 0.0, 0.05)
            .set(p::PITCH, 12.0)
            .filter(Filter::Low12, 600.0, 0.0)
            .second(1.2, 0.1, 0.0, 0.1)
            .set(p::ENV_CUTOFF, 4.0)
            .volume(2.0),
    );

    let bass = 2;
    add(
        bass,
        "Round Bass",
        S::of(Sound::Bass)
            .amp(0.0, 1.0, 1.0, 0.09)
            .set(p::PLAY, 1.0)
            .volume(-5.0),
    );
    add(
        bass,
        "Bass That Slides",
        S::of(Sound::Bass)
            .amp(0.0, 1.0, 0.9, 0.12)
            .set(p::PLAY, 2.0)
            .set(p::GLIDE, 0.09)
            .filter(Filter::Low24, 220.0, 9.0)
            .second(0.0, 0.5, 0.15, 0.2)
            .set(p::ENV_CUTOFF, 3.0)
            .set(p::KEY_CUTOFF, 0.5)
            .volume(-4.5),
    );

    let drums = 3;
    add(
        drums,
        "Sampled Kit",
        S::of(Sound::Kit).set(p::TOUCH, 0.9).volume(-6.5),
    );
    add(
        drums,
        "Kit at Half Speed",
        S::of(Sound::Kit)
            .set(p::PITCH, -12.0)
            .set(p::TOUCH, 0.9)
            .filter(Filter::Low12, 7_000.0, 0.0)
            .volume(-7.0),
    );
    add(
        drums,
        "Sliced Beat",
        S::of(Sound::Beat).set(p::TOUCH, 0.5).volume(-5.0),
    );
    add(
        drums,
        "Beat Through a Sieve",
        S::of(Sound::Beat)
            .set(p::TOUCH, 0.5)
            .filter(Filter::Band, 900.0, 5.0)
            .set(lfo(1, p::LFO_SHAPE), 5.0)
            .set(lfo(1, p::LFO_RATE), 9.0)
            .moves(Source::Random, Dest::Cutoff, 0.35)
            .volume(10.0),
    );

    let old = 4;
    add(
        old,
        "Twelve-Bit Kit",
        S::of(Sound::Kit)
            .old(12.0, 26_000.0)
            .set(p::PITCH, -3.0)
            .set(p::TOUCH, 0.9)
            .filter(Filter::Low24, 9_000.0, 0.0)
            .volume(-6.5),
    );
    add(
        old,
        "Eight-Bit Beat",
        S::of(Sound::Beat)
            .old(8.0, 16_000.0)
            .set(p::PITCH, -2.0)
            .set(p::TOUCH, 0.5)
            .volume(-5.0),
    );
    add(
        old,
        "Choir From a Floppy",
        S::of(Sound::Choir)
            .old(8.0, 15_000.0)
            .amp(0.03, 1.0, 1.0, 0.25)
            .filter(Filter::Low24, 4_500.0, 2.0)
            .volume(-1.0),
    );
    add(
        old,
        "Worn Strings",
        S::of(Sound::Strings)
            .old(12.0, 22_000.0)
            .amp(0.08, 1.0, 0.9, 0.5)
            .filter(Filter::Low12, 3_200.0, 2.0)
            .set(lfo(1, p::LFO_RATE), 0.6)
            .moves(Source::Lfo2, Dest::Fine, 0.14)
            .volume(-1.0),
    );
    all
}

#[cfg(test)]
mod tests {
    use super::super::params::spec;
    use super::*;

    #[test]
    fn every_family_has_some_and_every_name_is_its_own() {
        let mut names = std::collections::HashSet::new();
        for preset in all() {
            assert!(names.insert(preset.name), "{} twice", preset.name);
            assert!(preset.state.is_none(), "it would take the recordings away");
            for &(id, value) in &preset.sets {
                let spec = spec(id).unwrap_or_else(|| panic!("{}: no {id}", preset.name));
                let within = value >= spec.min || value == 0.0;
                assert!(
                    within && value <= spec.top(),
                    "{}: {}",
                    preset.name,
                    spec.name
                );
            }
        }
        for family in FAMILIES {
            assert!(all().iter().any(|p| p.family == family), "{family}");
        }
    }
}
