//! **The sounds that come with the synth**, each as the knobs that are not
//! where they rest.
//!
//! They are as loud as one another and as the sound the synth starts with
//! (`tests/synth_presets.rs` plays every one of them and measures it), so going
//! through them is choosing a sound and not a level. A wheel does something in
//! most of them; with nothing said, it is vibrato.

use std::sync::OnceLock;

use super::filter::Kind;
use super::matrix::{Dest, Source};
use super::param::{self, *};
use crate::effects::lfo::{Shape, ROUNDS};

/// What a preset is for. They are listed in this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    Bass,
    Lead,
    Keys,
    Pluck,
    Pad,
    Strings,
    Brass,
    Bell,
    Effect,
}

impl Family {
    pub const ALL: [Self; 9] = [
        Self::Bass,
        Self::Lead,
        Self::Keys,
        Self::Pluck,
        Self::Pad,
        Self::Strings,
        Self::Brass,
        Self::Bell,
        Self::Effect,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Bass => "Bass",
            Self::Lead => "Lead",
            Self::Keys => "Keys",
            Self::Pluck => "Pluck",
            Self::Pad => "Pad",
            Self::Strings => "Strings",
            Self::Brass => "Brass",
            Self::Bell => "Bells",
            Self::Effect => "Effects",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Preset {
    pub name: &'static str,
    pub family: Family,
    pub sets: Vec<(u32, f32)>,
    slots: u32,
}

/// Places along the line of waves.
const SINE: f32 = 0.0;
const TRI: f32 = 1.0;
const SAW: f32 = 2.0;
const SQUARE: f32 = 3.0;
const PULSE: f32 = 4.0;

impl Preset {
    fn new(family: Family, name: &'static str, level: f32) -> Self {
        Self {
            name,
            family,
            sets: vec![(LEVEL, level)],
            slots: 0,
        }
    }

    fn set(mut self, id: u32, v: f32) -> Self {
        self.sets.push((id, v));
        self
    }

    fn all(mut self, sets: &[(u32, f32)]) -> Self {
        self.sets.extend_from_slice(sets);
        self
    }

    /// The first oscillator, at a place along the line.
    fn wave(self, place: f32) -> Self {
        let (wave, morph) = param::wave_at(place);
        self.all(&[(WAVE, wave), (MORPH, morph)])
    }

    /// The second: where on the line, how many semitones up, how many
    /// hundredths, and how loud.
    fn and(self, place: f32, semis: i32, fine: f32, level: f32) -> Self {
        let (wave, morph) = param::wave_at(place);
        let octave = semis.div_euclid(12);
        self.all(&[
            (WAVE_2, wave),
            (MORPH_2, morph),
            (OCTAVE_2, octave as f32),
            (SEMI_2, (semis - 12 * octave) as f32),
            (FINE_2, fine),
            (OSC_LEVEL_2, level),
        ])
    }

    fn many(self, copies: u32, detune: f32, spread: f32) -> Self {
        self.all(&[(UNISON, copies as f32), (DETUNE, detune), (SPREAD, spread)])
    }

    fn filter(self, kind: Kind, hz: f32, q: f32) -> Self {
        self.all(&[(FILTER, kind as u8 as f32), (CUTOFF, hz), (RESONANCE, q)])
    }

    /// The filter's envelope: how many octaves, and its stretches.
    fn sweep(self, octaves: f32, [a, d, s, r]: [f32; 4], curve: f32) -> Self {
        self.all(&[
            (ENV_AMOUNT, octaves),
            (FENV_ATTACK, a),
            (FENV_DECAY, d),
            (FENV_SUSTAIN, s),
            (FENV_RELEASE, r),
            (FENV_CURVE, curve),
        ])
    }

    fn amp(self, [a, d, s, r]: [f32; 4], curve: f32) -> Self {
        self.all(&[
            (ATTACK, a),
            (DECAY, d),
            (SUSTAIN, s),
            (RELEASE, r),
            (CURVE, curve),
        ])
    }

    fn free(self, [a, d, s, r]: [f32; 4], curve: f32) -> Self {
        self.all(&[
            (MENV_ATTACK, a),
            (MENV_DECAY, d),
            (MENV_SUSTAIN, s),
            (MENV_RELEASE, r),
            (MENV_CURVE, curve),
        ])
    }

    fn lfo_2(self, shape: Shape, hz: f32, fade: f32) -> Self {
        self.all(&[
            (LFO_2_SHAPE, shape as u8 as f32),
            (LFO_2_RATE, hz),
            (LFO_2_FADE, fade),
        ])
    }

    /// The second LFO in time with the song, one for every note.
    fn in_time(self, shape: Shape, round: &str) -> Self {
        let at = ROUNDS.iter().position(|(n, _)| *n == round);
        self.all(&[
            (LFO_2_SHAPE, shape as u8 as f32),
            (LFO_2_SYNC, 1.0),
            (LFO_2_DIVISION, at.unwrap_or(5) as f32),
            (LFO_2_TOGETHER, 1.0),
        ])
    }

    /// Something moves something, `by` so many of whatever it is measured in.
    fn route(mut self, from: Source, to: Dest, by: f32) -> Self {
        let n = self.slots;
        self.slots += 1;
        self.all(&[
            (param::source(n), from as u8 as f32),
            (param::dest(n), to as u8 as f32),
            (param::amount(n), to.amount(by)),
        ])
    }
}

/// All of them, in the order they are listed.
pub fn all() -> &'static [Preset] {
    static ALL: OnceLock<Vec<Preset>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut all = make();
        all.sort_by_key(|p| p.family as u8);
        all
    })
}

fn make() -> Vec<Preset> {
    use Family::*;
    use Kind::*;
    use Source::*;
    vec![
        // -- bass --
        Preset::new(Bass, "Round Bass", 0.80)
            .wave(TRI)
            .set(SUB_LEVEL, 0.5)
            .filter(Low24, 420.0, 0.8)
            .sweep(1.6, [0.001, 0.25, 0.2, 0.15], 0.5)
            .set(KEY_TRACK, 0.4)
            .amp([0.002, 0.6, 0.75, 0.12], 0.4)
            .set(VEL_FILTER, 1.0),
        Preset::new(Bass, "Finger Bass", 0.63)
            .wave(2.35)
            .set(SUB_LEVEL, 0.35)
            .filter(Low24, 260.0, 1.1)
            .sweep(2.6, [0.001, 0.32, 0.1, 0.12], 0.7)
            .set(KEY_TRACK, 0.5)
            .amp([0.002, 1.2, 0.35, 0.1], 0.6)
            .set(VEL_FILTER, 1.4),
        Preset::new(Bass, "Ladder Bass", 0.74)
            .wave(SAW)
            .and(PULSE, 0, -7.0, 0.7)
            .set(PWM_2, 0.35)
            .set(SUB_LEVEL, 0.3)
            .filter(Ladder, 180.0, 3.2)
            .set(DRIVE, 0.22)
            .sweep(3.2, [0.001, 0.35, 0.15, 0.15], 0.6)
            .set(KEY_TRACK, 0.5)
            .amp([0.002, 0.8, 0.8, 0.12], 0.4)
            .set(VEL_FILTER, 0.8),
        Preset::new(Bass, "Acid", 0.90)
            .wave(SAW)
            .filter(Ladder, 210.0, 9.0)
            .set(DRIVE, 0.35)
            .sweep(3.6, [0.001, 0.22, 0.0, 0.1], 0.7)
            .amp([0.001, 0.5, 0.7, 0.05], 0.3)
            .set(VEL_FILTER, 1.2)
            .all(&[(PLAY, 2.0), (GLIDE, 0.06)])
            .route(Wheel, Dest::Cutoff, 2.5),
        Preset::new(Bass, "Sub", 0.60)
            .wave(SINE)
            .set(SUB_LEVEL, 0.25)
            .filter(Low12, 900.0, 0.7)
            .amp([0.004, 0.5, 0.95, 0.1], 0.3)
            .free([0.001, 0.05, 0.0, 0.05], 0.7)
            .route(FreeEnv, Dest::Pitch, 5.0),
        Preset::new(Bass, "Reese", 0.58)
            .wave(SAW)
            .and(SAW, 0, 18.0, 1.0)
            .set(SUB_LEVEL, 0.4)
            .many(3, 22.0, 0.35)
            .filter(Low24, 620.0, 1.3)
            .set(DRIVE, 0.25)
            .amp([0.005, 0.5, 1.0, 0.15], 0.3)
            .lfo_2(Shape::Sine, 0.17, 0.0)
            .set(LFO_2_TOGETHER, 1.0)
            .route(Lfo2, Dest::Cutoff, 0.8)
            .route(Wheel, Dest::Cutoff, 2.5),
        Preset::new(Bass, "Wobble", 0.63)
            .wave(2.6)
            .and(SAW, -12, 6.0, 0.8)
            .filter(Ladder, 190.0, 5.0)
            .set(DRIVE, 0.4)
            .amp([0.003, 0.4, 1.0, 0.1], 0.3)
            .in_time(Shape::Sine, "1/8")
            .route(Lfo2, Dest::Cutoff, 2.0)
            .route(Wheel, Dest::Cutoff, 1.8)
            .set(SUB_LEVEL, 0.3),
        Preset::new(Bass, "FM Bass", 0.68)
            .wave(SINE)
            .and(SINE, 0, 0.0, 0.0)
            .set(CROSS, 0.12)
            .set(SUB_LEVEL, 0.25)
            .filter(Low12, 5_000.0, 0.7)
            .amp([0.001, 0.9, 0.4, 0.1], 0.6)
            .free([0.001, 0.3, 0.0, 0.2], 0.8)
            .route(FreeEnv, Dest::Cross, 0.55)
            .route(Velocity, Dest::Cross, 0.15),
        // -- leads --
        Preset::new(Lead, "Saw Lead", 0.35)
            .wave(SAW)
            .and(SAW, 0, 9.0, 0.8)
            .filter(Low24, 2_600.0, 1.4)
            .sweep(1.2, [0.005, 0.4, 0.5, 0.3], 0.4)
            .set(KEY_TRACK, 0.5)
            .amp([0.004, 0.3, 0.85, 0.18], 0.4)
            .all(&[(PLAY, 2.0), (GLIDE, 0.05)])
            .all(&[(LFO_RATE, 5.4), (LFO_PITCH, 0.12), (LFO_FADE, 0.7)]),
        Preset::new(Lead, "Wide Lead", 0.45)
            .wave(SAW)
            .and(SAW, 12, 5.0, 0.45)
            .many(7, 17.0, 0.85)
            .filter(Low12, 7_500.0, 0.8)
            .set(KEY_TRACK, 0.3)
            .amp([0.005, 0.4, 0.85, 0.25], 0.4)
            .all(&[(VEL_FILTER, 0.5)]),
        Preset::new(Lead, "Sync Lead", 0.47)
            .wave(SAW)
            .set(OSC_LEVEL, 0.25)
            .and(SAW, 5, 0.0, 1.0)
            .set(SYNC, 1.0)
            .filter(Low12, 8_000.0, 0.9)
            .amp([0.003, 0.4, 0.85, 0.15], 0.4)
            .free([0.002, 0.7, 0.15, 0.3], 0.5)
            .route(FreeEnv, Dest::Pitch2, 14.0)
            .route(Wheel, Dest::Pitch2, 10.0)
            .all(&[(PLAY, 1.0), (GLIDE, 0.03)]),
        Preset::new(Lead, "Square Lead", 0.33)
            .wave(SQUARE)
            .filter(Low12, 3_800.0, 1.0)
            .set(KEY_TRACK, 0.6)
            .amp([0.003, 0.3, 0.8, 0.1], 0.4)
            .all(&[(PLAY, 2.0), (GLIDE, 0.045)])
            .all(&[(LFO_RATE, 5.8), (LFO_PITCH, 0.15), (LFO_FADE, 0.5)]),
        Preset::new(Lead, "Whistle", 0.51)
            .wave(0.15)
            .set(NOISE, 0.05)
            .set(NOISE_COLOUR, 0.6)
            .filter(Low12, 6_000.0, 0.7)
            .set(OCTAVE, 1.0)
            .amp([0.03, 0.2, 0.9, 0.12], 0.3)
            .free([0.001, 0.12, 0.0, 0.1], 0.5)
            .route(FreeEnv, Dest::Noise, 0.25)
            .all(&[(PLAY, 2.0), (GLIDE, 0.08)])
            .all(&[(LFO_RATE, 5.2), (LFO_PITCH, 0.22), (LFO_FADE, 0.6)]),
        Preset::new(Lead, "Dirty Lead", 0.65)
            .wave(2.5)
            .and(SAW, -12, -6.0, 0.7)
            .filter(Ladder, 1_500.0, 2.6)
            .set(DRIVE, 0.6)
            .sweep(1.5, [0.002, 0.5, 0.4, 0.2], 0.5)
            .set(KEY_TRACK, 0.5)
            .amp([0.002, 0.3, 0.9, 0.12], 0.3)
            .all(&[(PLAY, 1.0), (GLIDE, 0.04)])
            .route(Pressure, Dest::Cutoff, 2.0),
        // -- keys --
        Preset::new(Keys, "Electric Piano", 0.48)
            .wave(SINE)
            .and(SINE, 0, 0.0, 0.0)
            .filter(Low12, 5_200.0, 0.7)
            .set(CROSS, 0.1)
            .amp([0.002, 1.9, 0.12, 0.3], 0.55)
            .free([0.001, 0.9, 0.0, 0.2], 0.8)
            .route(FreeEnv, Dest::Cross, 0.32)
            .route(Velocity, Dest::Cross, 0.2)
            .route(Key, Dest::Cross, -0.25)
            .lfo_2(Shape::Sine, 4.6, 0.0)
            .set(LFO_2_TOGETHER, 1.0)
            .route(Lfo2, Dest::Pan, 0.35)
            .set(CHORUS, 0.25),
        Preset::new(Keys, "Tine Piano", 0.38)
            .wave(SINE)
            .and(SINE, 36, 0.0, 0.0)
            .filter(Low12, 7_000.0, 0.7)
            .amp([0.001, 2.0, 0.0, 0.35], 0.6)
            .free([0.001, 0.35, 0.0, 0.1], 0.9)
            .route(FreeEnv, Dest::Cross, 0.28)
            .route(Velocity, Dest::Cross, 0.1)
            .route(Key, Dest::Cross, -0.2)
            .set(SUB_LEVEL, 0.12)
            .set(CHORUS, 0.35),
        Preset::new(Keys, "Clav", 0.78)
            .wave(PULSE)
            .set(PWM, 0.24)
            .and(SAW, 0, 4.0, 0.5)
            .filter(Band, 1_200.0, 0.8)
            .set(KEY_TRACK, 0.6)
            .sweep(1.0, [0.001, 0.3, 0.3, 0.08], 0.4)
            .set(VEL_FILTER, 1.0)
            .amp([0.002, 1.6, 0.1, 0.05], 0.35),
        Preset::new(Keys, "Organ", 0.22)
            .wave(0.2)
            .and(SINE, 12, 0.0, 0.7)
            .all(&[(SUB_LEVEL, 0.7), (RING, 0.25)])
            .filter(Low12, 6_500.0, 0.7)
            .amp([0.003, 0.1, 1.0, 0.05], 0.0)
            .set(VELOCITY, 0.2)
            .lfo_2(Shape::Sine, 6.4, 0.0)
            .set(LFO_2_TOGETHER, 1.0)
            .route(Lfo2, Dest::Pitch, 0.07)
            .set(CHORUS, 0.6),
        Preset::new(Keys, "Synth Keys", 0.25)
            .wave(2.4)
            .and(SAW, 0, 8.0, 0.7)
            .filter(Low24, 1_300.0, 1.0)
            .sweep(2.4, [0.001, 0.5, 0.2, 0.3], 0.6)
            .set(KEY_TRACK, 0.5)
            .set(VEL_FILTER, 1.0)
            .amp([0.002, 1.4, 0.4, 0.3], 0.5)
            .set(CHORUS, 0.4),
        // -- plucks --
        Preset::new(Pluck, "Glass Pluck", 0.47)
            .wave(0.6)
            .and(SINE, 24, 0.0, 0.35)
            .filter(Low12, 3_500.0, 1.2)
            .sweep(2.0, [0.001, 0.2, 0.0, 0.2], 0.7)
            .set(KEY_TRACK, 0.5)
            .amp([0.001, 0.7, 0.0, 0.5], 0.7)
            .set(CHORUS, 0.3),
        Preset::new(Pluck, "Saw Pluck", 0.52)
            .wave(SAW)
            .many(5, 14.0, 0.7)
            .filter(Low24, 500.0, 1.2)
            .sweep(4.2, [0.001, 0.28, 0.0, 0.25], 0.7)
            .set(KEY_TRACK, 0.5)
            .amp([0.001, 0.6, 0.0, 0.35], 0.6)
            .set(VEL_FILTER, 1.0),
        Preset::new(Pluck, "Harp", 0.51)
            .wave(1.15)
            .filter(Low12, 1_400.0, 0.8)
            .sweep(2.4, [0.001, 0.5, 0.0, 0.5], 0.8)
            .set(KEY_TRACK, 0.7)
            .amp([0.001, 1.9, 0.0, 1.1], 0.8)
            .set(VEL_FILTER, 1.2)
            .set(NOISE_COLOUR, 0.3)
            .free([0.001, 0.02, 0.0, 0.02], 0.6)
            .route(FreeEnv, Dest::Noise, 0.3),
        Preset::new(Pluck, "Muted Pluck", 0.38)
            .wave(2.7)
            .set(SUB_LEVEL, 0.2)
            .filter(Low24, 380.0, 1.6)
            .sweep(2.6, [0.001, 0.12, 0.0, 0.1], 0.6)
            .set(KEY_TRACK, 0.6)
            .amp([0.001, 0.28, 0.0, 0.12], 0.5)
            .set(VEL_FILTER, 1.5),
        Preset::new(Pluck, "Koto", 0.33)
            .wave(PULSE)
            .set(PWM, 0.12)
            .filter(Low12, 2_200.0, 1.1)
            .sweep(2.2, [0.001, 0.35, 0.0, 0.3], 0.8)
            .set(KEY_TRACK, 0.7)
            .amp([0.001, 1.3, 0.0, 0.6], 0.8)
            .free([0.001, 0.06, 0.0, 0.05], 0.4)
            .route(FreeEnv, Dest::Pitch, 0.7)
            .route(Velocity, Dest::Width, 0.1)
            .set(VEL_FILTER, 1.0),
        // -- pads --
        Preset::new(Pad, "Warm Pad", 0.31)
            .wave(SAW)
            .and(SAW, 0, 10.0, 0.9)
            .set(SUB_LEVEL, 0.2)
            .filter(Low24, 900.0, 0.8)
            .sweep(0.9, [1.2, 1.5, 0.6, 1.5], 0.2)
            .set(KEY_TRACK, 0.4)
            .amp([0.7, 1.0, 0.85, 1.6], 0.2)
            .all(&[(DRIFT, 0.6), (CHORUS, 0.7)])
            .route(Wheel, Dest::Cutoff, 2.0),
        Preset::new(Pad, "Wide Pad", 0.33)
            .wave(SAW)
            .many(7, 24.0, 1.0)
            .and(2.5, -12, 0.0, 0.5)
            .filter(Low12, 2_400.0, 0.7)
            .amp([0.5, 1.0, 0.9, 1.8], 0.2)
            .lfo_2(Shape::Sine, 0.11, 0.0)
            .set(LFO_2_TOGETHER, 1.0)
            .route(Lfo2, Dest::Cutoff, 0.7)
            .set(DRIFT, 0.4),
        Preset::new(Pad, "Glass Pad", 0.31)
            .wave(0.5)
            .and(SINE, 19, 4.0, 0.35)
            .many(3, 10.0, 0.9)
            .filter(Low12, 5_000.0, 0.7)
            .amp([0.9, 1.0, 0.9, 2.2], 0.2)
            .free([1.6, 1.0, 0.7, 2.0], 0.0)
            .route(FreeEnv, Dest::Level2, 0.4)
            .set(CHORUS, 0.8)
            .set(DRIFT, 0.4),
        Preset::new(Pad, "Pulse Pad", 0.18)
            .wave(PULSE)
            .and(PULSE, 0, -9.0, 0.9)
            .filter(Low24, 1_500.0, 0.9)
            .set(KEY_TRACK, 0.3)
            .amp([0.6, 1.0, 0.9, 1.4], 0.2)
            .lfo_2(Shape::Triangle, 0.35, 0.0)
            .route(Lfo2, Dest::Width, 0.3)
            .route(Lfo2, Dest::Width2, -0.28)
            .all(&[(CHORUS, 0.5), (DRIFT, 0.4)]),
        Preset::new(Pad, "Choir", 0.97)
            .wave(2.3)
            .many(5, 16.0, 0.8)
            .filter(Band, 780.0, 1.7)
            .set(KEY_TRACK, 0.25)
            .set(NOISE, 0.05)
            .amp([0.35, 1.0, 0.9, 0.9], 0.2)
            .all(&[(LFO_RATE, 4.9), (LFO_PITCH, 0.1), (LFO_FADE, 1.0)])
            .all(&[(DRIFT, 0.8), (CHORUS, 0.6)])
            .route(Wheel, Dest::Cutoff, 1.0),
        Preset::new(Pad, "Dark Drone", 0.48)
            .wave(2.2)
            .and(SAW, -12, 7.0, 0.9)
            .set(SUB_LEVEL, 0.4)
            .many(4, 19.0, 0.8)
            .filter(Ladder, 320.0, 2.5)
            .set(DRIVE, 0.25)
            .amp([1.4, 1.5, 1.0, 2.6], 0.2)
            .lfo_2(Shape::Chance, 0.35, 0.0)
            .free([2.6, 2.0, 0.6, 2.0], 0.0)
            .route(FreeEnv, Dest::Cutoff, 1.6)
            .route(Lfo2, Dest::Resonance, 0.1)
            .set(DRIFT, 1.0),
        // -- strings --
        Preset::new(Strings, "String Machine", 0.29)
            .wave(SAW)
            .and(SAW, 12, 4.0, 0.6)
            .filter(Low12, 3_200.0, 0.7)
            .amp([0.25, 0.6, 0.95, 0.7], 0.2)
            .set(VELOCITY, 0.3)
            .all(&[(CHORUS, 1.0), (DRIFT, 0.3)]),
        Preset::new(Strings, "Slow Strings", 0.44)
            .wave(SAW)
            .many(6, 15.0, 0.8)
            .filter(Low24, 1_900.0, 0.8)
            .sweep(0.8, [0.7, 1.0, 0.6, 0.9], 0.1)
            .set(KEY_TRACK, 0.5)
            .amp([0.45, 0.8, 0.9, 0.9], 0.2)
            .set(NOISE, 0.02)
            .all(&[(LFO_RATE, 5.1), (LFO_PITCH, 0.1), (LFO_FADE, 1.2)])
            .all(&[(DRIFT, 0.7), (CHORUS, 0.3)]),
        Preset::new(Strings, "Short Strings", 0.54)
            .wave(SAW)
            .many(5, 13.0, 0.7)
            .filter(Low24, 2_000.0, 0.9)
            .sweep(1.2, [0.01, 0.2, 0.1, 0.15], 0.4)
            .set(KEY_TRACK, 0.5)
            .amp([0.015, 0.35, 0.25, 0.18], 0.5)
            .set(NOISE_COLOUR, 0.4)
            .free([0.001, 0.05, 0.0, 0.05], 0.4)
            .route(FreeEnv, Dest::Noise, 0.2)
            .set(VEL_FILTER, 1.0),
        Preset::new(Strings, "Solo String", 0.59)
            .wave(2.15)
            .filter(Low24, 2_300.0, 1.2)
            .set(KEY_TRACK, 0.7)
            .amp([0.09, 0.4, 0.85, 0.25], 0.3)
            .set(NOISE, 0.025)
            .all(&[(PLAY, 2.0), (GLIDE, 0.07)])
            .all(&[(LFO_RATE, 5.6), (LFO_PITCH, 0.2), (LFO_FADE, 0.8)])
            .route(Pressure, Dest::Cutoff, 1.5)
            .set(VEL_FILTER, 0.8),
        // -- brass --
        Preset::new(Brass, "Synth Brass", 0.29)
            .wave(SAW)
            .and(SAW, 0, 8.0, 0.9)
            .filter(Low24, 520.0, 0.9)
            .sweep(3.0, [0.06, 0.5, 0.55, 0.25], 0.3)
            .set(KEY_TRACK, 0.5)
            .amp([0.03, 0.3, 0.9, 0.22], 0.3)
            .set(VEL_FILTER, 1.0)
            .set(CHORUS, 0.25),
        Preset::new(Brass, "Soft Horn", 0.47)
            .wave(1.7)
            .filter(Low24, 480.0, 0.8)
            .sweep(1.7, [0.09, 0.6, 0.6, 0.25], 0.2)
            .set(KEY_TRACK, 0.6)
            .amp([0.06, 0.4, 0.9, 0.25], 0.2)
            .free([0.001, 0.08, 0.0, 0.05], 0.3)
            .route(FreeEnv, Dest::Pitch, -0.6)
            .set(VEL_FILTER, 1.0)
            .set(DRIFT, 0.3),
        Preset::new(Brass, "Brass Stab", 0.51)
            .wave(SAW)
            .and(2.6, 0, -8.0, 0.9)
            .many(3, 12.0, 0.6)
            .filter(Ladder, 600.0, 1.6)
            .set(DRIVE, 0.2)
            .sweep(3.4, [0.012, 0.22, 0.1, 0.15], 0.5)
            .set(KEY_TRACK, 0.5)
            .amp([0.004, 0.45, 0.3, 0.15], 0.5)
            .set(VEL_FILTER, 1.0),
        // -- bells --
        Preset::new(Bell, "Bell", 0.35)
            .wave(SINE)
            .and(SINE, 19, 12.0, 0.15)
            .set(CROSS, 0.1)
            .filter(Low12, 12_000.0, 0.7)
            .amp([0.001, 2.0, 0.0, 2.0], 0.8)
            .free([0.001, 1.6, 0.0, 1.5], 0.7)
            .route(FreeEnv, Dest::Cross, 0.35)
            .route(Velocity, Dest::Cross, 0.1),
        Preset::new(Bell, "Music Box", 0.30)
            .wave(SINE)
            .and(SINE, 36, 0.0, 0.3)
            .set(OCTAVE, 1.0)
            .filter(Low12, 9_000.0, 0.7)
            .amp([0.001, 1.1, 0.0, 0.9], 0.8)
            .free([0.001, 0.12, 0.0, 0.1], 0.8)
            .route(FreeEnv, Dest::Level2, 0.6)
            .route(FreeEnv, Dest::Cross, 0.2)
            .set(DRIFT, 0.2),
        Preset::new(Bell, "Ring Bells", 0.65)
            .wave(TRI)
            .set(OSC_LEVEL, 0.3)
            .and(SINE, 18, 30.0, 0.0)
            .set(RING, 0.9)
            .filter(Low12, 9_000.0, 0.7)
            .amp([0.001, 1.8, 0.0, 1.6], 0.8)
            .set(CHORUS, 0.4),
        // -- effects --
        Preset::new(Effect, "Riser", 0.27)
            .wave(SAW)
            .many(7, 30.0, 1.0)
            .set(NOISE, 0.35)
            .filter(Low24, 300.0, 2.0)
            .amp([1.6, 0.5, 1.0, 0.4], -0.2)
            .free([4.0, 1.0, 1.0, 0.5], 0.0)
            .route(FreeEnv, Dest::Pitch, 12.0)
            .route(FreeEnv, Dest::Cutoff, 5.0),
        Preset::new(Effect, "Wind", 0.91)
            .set(OSC_LEVEL, 0.0)
            .all(&[(NOISE, 1.0), (NOISE_COLOUR, -0.2)])
            .filter(Band, 700.0, 2.8)
            .all(&[(KEY_TRACK, 1.0), (DRIVE, 0.7)])
            .amp([0.8, 1.0, 1.0, 1.5], 0.0)
            .lfo_2(Shape::Chance, 0.9, 0.0)
            .all(&[(LFO_RATE, 0.23), (LFO_CUTOFF, 0.9)])
            .route(Lfo2, Dest::Cutoff, 0.25)
            .route(Lfo1, Dest::Pan, 0.5),
        Preset::new(Effect, "Sample and Hold", 0.23)
            .wave(2.5)
            .filter(Ladder, 900.0, 6.0)
            .set(KEY_TRACK, 0.4)
            .amp([0.002, 0.3, 0.8, 0.2], 0.3)
            .in_time(Shape::Chance, "1/16")
            .route(Lfo2, Dest::Cutoff, 1.8)
            .route(Lfo2, Dest::Pan, 0.4),
        Preset::new(Effect, "Laser", 0.39)
            .wave(0.8)
            .filter(Low12, 12_000.0, 0.7)
            .amp([0.001, 0.35, 0.0, 0.2], 0.4)
            .free([0.001, 0.28, 0.0, 0.2], 0.7)
            .route(FreeEnv, Dest::Pitch, 24.0)
            .route(Velocity, Dest::Pitch, 3.0),
        Preset::new(Effect, "Robot", 0.88)
            .wave(SQUARE)
            .set(OSC_LEVEL, 0.2)
            .and(PULSE, 7, 35.0, 0.0)
            .set(RING, 0.9)
            .filter(Band, 1_300.0, 1.4)
            .amp([0.004, 0.3, 0.9, 0.1], 0.2)
            .in_time(Shape::Square, "1/8")
            .route(Lfo2, Dest::Pitch2, 4.0)
            .set(PLAY, 1.0),
    ]
}
