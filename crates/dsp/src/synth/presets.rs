//! **The sounds that come with the synth**, each as the knobs that are not
//! where they rest.
//!
//! They are as loud as one another and as the sound the synth starts with
//! (`tests/synth_presets.rs` plays every one of them and measures it), so going
//! through them is choosing a sound and not a level. A wheel does something in
//! most of them; with nothing said, it is vibrato.

use std::sync::OnceLock;

use super::arp::{self, Order};
use super::filter::Kind;
use super::graph::{self, Kind as Fx};
use super::matrix::{Dest, Source};
use super::param::{self, *};
use crate::effects::lfo::{Shape, ROUNDS};
use crate::parts::pace::{ratio_names, ONCE};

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
    Arp,
    Effect,
}

impl Family {
    pub const ALL: [Self; 10] = [
        Self::Bass,
        Self::Lead,
        Self::Keys,
        Self::Pluck,
        Self::Pad,
        Self::Strings,
        Self::Brass,
        Self::Bell,
        Self::Arp,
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
            Self::Arp => "Arpeggios",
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
    wires: usize,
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
            wires: 0,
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

    /// Copies of the second oscillator's own.
    fn many_of_it(self, copies: u32, detune: f32, spread: f32) -> Self {
        self.all(&[
            (UNISON_2, copies as f32),
            (DETUNE_2, detune),
            (SPREAD_2, spread),
        ])
    }

    /// Playing by itself: a step this long, over so many octaves, each note so
    /// much of its step.
    fn steps(self, order: Order, step: &str, octaves: u32, length: f32) -> Self {
        let at = arp::names().iter().position(|n| *n == step);
        self.all(&[
            (PLAY, 3.0),
            (ARP_ORDER, order as u8 as f32),
            (ARP_RATE, at.unwrap_or(2) as f32),
            (ARP_OCTAVES, octaves as f32),
            (ARP_LENGTH, length),
        ])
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

    /// The second LFO so many times as fast as the note.
    fn by_the_note(self, shape: Shape, times: &str) -> Self {
        let names = ratio_names();
        let at = names.iter().position(|n| n == times);
        self.all(&[
            (LFO_2_SHAPE, shape as u8 as f32),
            (LFO_2_SYNC, NOTE),
            (LFO_2_RATIO, at.map_or(ONCE, |k| k as f32)),
        ])
    }

    /// Effect `n` of the graph: what it is, its three knobs, and its mix.
    fn fx(self, n: usize, is: graph::Kind, knobs: [f32; 4]) -> Self {
        let knobs = [0, 1, 2, 3].map(|k| (param::fx_knob(n, k), knobs[k]));
        self.set(param::fx_kind(n), is as u8 as f32).all(&knobs)
    }

    /// One box of it goes to another, so much of it.
    fn wire(mut self, from: u8, to: u8, level: f32) -> Self {
        let n = self.wires;
        self.wires += 1;
        self.all(&[
            (param::wire_from(n), from.into()),
            (param::wire_to(n), to.into()),
            (param::wire_level(n), level),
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
        // One in the middle for the weight, and a crowd round it.
        Preset::new(Bass, "Wide Bass", 0.50)
            .wave(2.6)
            .and(SAW, 12, 0.0, 0.35)
            .many_of_it(5, 22.0, 1.0)
            .set(SUB_LEVEL, 0.4)
            .filter(Low24, 480.0, 1.0)
            .sweep(2.4, [0.001, 0.4, 0.25, 0.15], 0.6)
            .set(KEY_TRACK, 0.4)
            .amp([0.002, 0.8, 0.7, 0.12], 0.5)
            .set(VEL_FILTER, 1.0),
        Preset::new(Bass, "Snarl Bass", 0.94)
            .wave(SAW)
            .and(SINE, -12, 0.0, 0.0)
            .set(FILTER_FM, 0.45)
            .filter(Ladder, 700.0, 2.2)
            .all(&[(DRIVE, 0.45), (KEY_TRACK, 0.5)])
            .sweep(1.4, [0.001, 0.35, 0.3, 0.12], 0.5)
            .amp([0.002, 0.5, 0.8, 0.1], 0.4)
            .route(Wheel, Dest::FilterFm, 0.5)
            .set(VEL_FILTER, 1.0),
        // The LFO is half the note, so what it opens it opens every other turn.
        Preset::new(Bass, "Throat Bass", 0.99)
            .wave(SAW)
            .set(SUB_LEVEL, 0.3)
            .filter(Ladder, 420.0, 4.0)
            .all(&[(DRIVE, 0.3), (KEY_TRACK, 0.8), (VEL_FILTER, 0.8)])
            .sweep(1.6, [0.001, 0.4, 0.3, 0.12], 0.5)
            .amp([0.002, 0.5, 0.85, 0.1], 0.4)
            .by_the_note(Shape::Sine, "½")
            .route(Lfo2, Dest::Cutoff, 1.4)
            .route(Lfo2, Dest::Volume, 0.3)
            .route(Wheel, Dest::Cutoff, 2.0),
        // A sine that pushes itself is on its way to a saw, and past it.
        Preset::new(Bass, "Rubber Bass", 0.62)
            .wave(SINE)
            .set(SUB_LEVEL, 0.3)
            .filter(Low24, 300.0, 1.2)
            .sweep(3.6, [0.001, 0.3, 0.1, 0.12], 0.7)
            .set(KEY_TRACK, 0.5)
            .amp([0.002, 0.9, 0.5, 0.1], 0.5)
            .set(VEL_FILTER, 1.2)
            .route(Osc1, Dest::Phase, 0.16),
        // -- leads --
        // Two that push each other, a fifth apart.
        Preset::new(Lead, "Howl", 0.45)
            .wave(SINE)
            .and(SINE, 7, 4.0, 0.0)
            .filter(Low12, 4_200.0, 1.2)
            .set(KEY_TRACK, 0.6)
            .amp([0.006, 0.4, 0.85, 0.2], 0.4)
            .all(&[(PLAY, 2.0), (GLIDE, 0.05)])
            .route(Osc2, Dest::Phase, 0.18)
            .route(Osc1, Dest::Phase2, 0.12)
            .route(Wheel, Dest::Pitch2, 5.0),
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
        Preset::new(Lead, "Halo Lead", 0.44)
            .wave(2.4)
            .and(SAW, 12, 0.0, 0.5)
            .many_of_it(7, 26.0, 1.0)
            .filter(Low24, 3_200.0, 1.0)
            .all(&[(LOW_CUT, 180.0), (KEY_TRACK, 0.6)])
            .sweep(1.2, [0.001, 0.4, 0.4, 0.2], 0.4)
            .amp([0.004, 0.4, 0.85, 0.2], 0.3)
            .all(&[(PLAY, 2.0), (GLIDE, 0.05)])
            .all(&[(LFO_RATE, 5.4), (LFO_PITCH, 0.15), (LFO_FADE, 0.6)])
            .set(VEL_FILTER, 0.8),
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
        // Each key in a place of its own, as if there were a stage of them.
        Preset::new(Keys, "Stage Keys", 0.44)
            .wave(1.3)
            .and(SINE, 12, 4.0, 0.35)
            .filter(Low12, 1_100.0, 0.8)
            .all(&[(WIDTH, 0.7), (LOW_CUT, 90.0), (KEY_TRACK, 0.6)])
            .sweep(2.2, [0.001, 0.7, 0.1, 0.3], 0.6)
            .amp([0.002, 1.8, 0.25, 0.3], 0.6)
            .all(&[(VEL_FILTER, 1.5), (CHORUS, 0.2), (DRIFT, 0.3)]),
        // The hammer is the noise: as quick as it is, only while the note begins.
        Preset::new(Keys, "Felt Keys", 0.41)
            .wave(0.6)
            .and(SINE, 12, 3.0, 0.0)
            .filter(Low12, 1_500.0, 0.8)
            .sweep(1.8, [0.001, 0.35, 0.1, 0.25], 0.7)
            .all(&[(KEY_TRACK, 0.7), (VEL_FILTER, 1.4)])
            .amp([0.001, 1.8, 0.0, 0.35], 0.7)
            .free([0.001, 0.05, 0.0, 0.05], 0.6)
            .route(FreeEnv, Dest::Noise, 0.12)
            .route(Osc2, Dest::Phase, 0.05)
            .route(Osc2, Dest::Volume, 0.12)
            .set(CHORUS, 0.2),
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
        Preset::new(Pluck, "Scatter", 0.42)
            .wave(SAW)
            .and(PULSE, 12, 6.0, 0.4)
            .many_of_it(3, 18.0, 0.9)
            .filter(Low24, 500.0, 1.8)
            .all(&[(WIDTH, 0.9), (LOW_CUT, 220.0), (KEY_TRACK, 0.6)])
            .sweep(3.4, [0.001, 0.2, 0.0, 0.25], 0.7)
            .amp([0.001, 0.5, 0.0, 0.4], 0.6)
            .route(Chance, Dest::Cutoff, 0.8)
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
        // The low half close together, the high half all over the place, and
        // nothing where the bass is.
        Preset::new(Pad, "Air", 0.69)
            .wave(1.6)
            .many(3, 7.0, 0.4)
            .and(SAW, 12, 0.0, 0.45)
            .many_of_it(8, 34.0, 1.0)
            .filter(Low12, 1_900.0, 0.8)
            .all(&[(LOW_CUT, 320.0), (WIDTH, 0.4), (KEY_TRACK, 0.4)])
            .amp([0.7, 1.0, 0.85, 1.6], 0.0)
            .lfo_2(Shape::Triangle, 0.11, 0.0)
            .route(Lfo2, Dest::Cutoff, 0.7)
            .route(Lfo2, Dest::LowCut, 0.6)
            .set(CHORUS, 0.3),
        // Breath in the pitch and not over it.
        Preset::new(Pad, "Breath", 0.38)
            .wave(0.8)
            .and(SINE, 12, 5.0, 0.3)
            .many(3, 12.0, 0.8)
            .set(NOISE_COLOUR, -0.55)
            .filter(Low12, 2_400.0, 0.8)
            .set(KEY_TRACK, 0.6)
            .amp([0.35, 0.8, 0.85, 0.9], 0.2)
            .route(Noise, Dest::Phase, 0.10)
            .route(Noise, Dest::Volume, 0.25)
            .set(CHORUS, 0.35),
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
        // Struck metal: what it is pushed by is no whole number of its turns.
        Preset::new(Bell, "Tin Bells", 0.33)
            .wave(SINE)
            .and(SINE, 23, 40.0, 0.0)
            .filter(Low12, 7_000.0, 0.7)
            .sweep(1.0, [0.001, 0.6, 0.0, 0.6], 0.6)
            .amp([0.001, 1.6, 0.0, 1.4], 0.8)
            .route(Osc2, Dest::Phase, 0.14)
            .route(Osc2, Dest::Volume, 0.35)
            .set(DRIFT, 0.2)
            .set(CHORUS, 0.25),
        // -- arpeggios --
        Preset::new(Arp, "Night Drive", 0.89)
            .wave(SAW)
            .and(2.8, 0, 9.0, 0.7)
            .many_of_it(3, 14.0, 0.9)
            .steps(Order::Up, "1/16", 2, 0.45)
            .filter(Ladder, 650.0, 2.6)
            .all(&[(DRIVE, 0.2), (KEY_TRACK, 0.5)])
            .sweep(2.6, [0.001, 0.16, 0.1, 0.12], 0.6)
            .amp([0.001, 0.25, 0.5, 0.12], 0.5)
            .in_time(Shape::Triangle, "4 bars")
            .route(Lfo2, Dest::Cutoff, 1.2)
            .set(CHORUS, 0.2),
        Preset::new(Arp, "Glass Steps", 0.53)
            .wave(SINE)
            .and(SINE, 19, 5.0, 0.12)
            .set(CROSS, 0.12)
            .steps(Order::UpAndDown, "1/16T", 2, 0.6)
            .filter(Low12, 9_000.0, 0.7)
            .all(&[(WIDTH, 0.8), (LOW_CUT, 150.0)])
            .amp([0.001, 0.5, 0.0, 0.5], 0.7)
            .free([0.001, 0.25, 0.0, 0.2], 0.7)
            .route(FreeEnv, Dest::Cross, 0.3)
            .route(Chance, Dest::Cross, 0.08)
            .set(CHORUS, 0.3),
        Preset::new(Arp, "Fireflies", 0.53)
            .wave(1.5)
            .and(PULSE, 12, 3.0, 0.6)
            .set(PWM_2, 0.25)
            .steps(Order::Chance, "1/16", 3, 0.5)
            .filter(Low12, 1_100.0, 1.6)
            .all(&[(WIDTH, 1.0), (LOW_CUT, 260.0), (KEY_TRACK, 0.8)])
            .sweep(2.2, [0.001, 0.16, 0.0, 0.2], 0.5)
            .amp([0.001, 0.4, 0.0, 0.4], 0.5)
            .route(Chance, Dest::Cutoff, 1.0)
            .route(Chance, Dest::Volume, 0.1)
            .set(CHORUS, 0.35),
        // Hold two or three low keys, in the order they are to come.
        Preset::new(Arp, "Sequence", 1.00)
            .wave(2.7)
            .all(&[(OCTAVE, -1.0), (SUB_LEVEL, 0.4)])
            .steps(Order::Played, "1/16", 1, 0.55)
            .filter(Ladder, 380.0, 3.2)
            .all(&[(DRIVE, 0.35), (KEY_TRACK, 0.4), (VEL_FILTER, 1.0)])
            .sweep(2.4, [0.001, 0.14, 0.05, 0.1], 0.6)
            .amp([0.001, 0.2, 0.55, 0.06], 0.4)
            .route(Wheel, Dest::Cutoff, 2.0),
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
        // Talking through a radio that is not quite on the station.
        Preset::new(Effect, "Bad Reception", 0.81)
            .wave(2.6)
            .and(SINE, 0, 0.0, 0.0)
            .all(&[(LOW_CUT, 350.0), (NOISE, 0.06), (DRIVE, 0.4)])
            .filter(Band, 1_300.0, 2.0)
            .amp([0.01, 0.4, 1.0, 0.3], 0.2)
            .all(&[
                (LFO_2_SHAPE, Shape::Square as u8 as f32),
                (LFO_2_SYNC, TONE),
                (LFO_2_HZ, 57.0),
            ])
            .all(&[(LFO_SHAPE, 5.0), (LFO_RATE, 3.0)])
            .route(Noise, Dest::Cutoff, 1.2)
            .route(Lfo2, Dest::Volume, 0.4)
            .route(Lfo1, Dest::Pitch, 0.4),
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
        Preset::new(Effect, "Speaking Metal", 1.00)
            .wave(SAW)
            .and(TRI, 5, 20.0, 0.0)
            .all(&[(FILTER_FM, 0.7), (WIDTH, 0.5)])
            .filter(Band, 900.0, 3.5)
            .amp([0.02, 0.5, 0.9, 0.5], 0.2)
            .lfo_2(Shape::Triangle, 0.35, 0.0)
            .route(Lfo2, Dest::Pitch2, 7.0)
            .route(Lfo2, Dest::Cutoff, 1.2),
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
        // -- with a graph: effects that every note has to itself --
        //
        // A fifth and an octave through a loud amplifier, and no mud: each key is
        // driven alone.
        Preset::new(Keys, "Driven Chords", 0.243)
            .wave(2.4)
            .and(SAW, 12, 6.0, 0.4)
            .filter(Low12, 2_200.0, 0.9)
            .set(KEY_TRACK, 0.5)
            .amp([0.003, 1.5, 0.6, 0.15], 0.4)
            .fx(0, Fx::Drive, [0.62, 0.25, 0.75, 1.0])
            .wire(graph::FILTER, graph::fx(0), 1.0)
            .route(Velocity, Dest::FX[0], 0.25)
            .route(Wheel, Dest::FX[0], 0.3),
        // Folded as long as the third envelope has it, and harder by a hard hand.
        Preset::new(Pluck, "Glass Fold", 0.274)
            .wave(SINE)
            .and(SINE, 12, 3.0, 0.25)
            .filter(Low12, 9_000.0, 0.7)
            .amp([0.001, 1.6, 0.0, 0.5], 0.6)
            .free([0.001, 0.7, 0.0, 0.4], 0.6)
            .fx(0, Fx::Fold, [0.05, 0.15, 0.9, 1.0])
            .wire(graph::OSC_1, graph::fx(0), 1.0)
            .wire(graph::OSC_2, graph::fx(0), 1.0)
            .route(FreeEnv, Dest::FX[0], 0.35)
            .route(Velocity, Dest::FX[0], 0.2)
            .set(WIDTH, 0.4),
        // A breath of noise, and a string for every key that it sets going.
        Preset::new(Pluck, "Struck Wire", 0.924)
            .set(OSC_LEVEL, 0.0)
            .all(&[(NOISE, 1.0), (NOISE_COLOUR, -0.3), (DRIVE, 0.5)])
            .filter(Low12, 4_000.0, 0.7)
            .set(VEL_FILTER, 2.0)
            .amp([0.001, 0.05, 0.0, 0.03], 0.0)
            .fx(0, Fx::Comb, [0.5, 0.8, 0.85, 1.0])
            .wire(graph::AMP, graph::fx(0), 1.0)
            .set(WIDTH, 0.5),
        // Three partials that no key has, in the same place over each.
        Preset::new(Bell, "Temple", 0.741)
            .wave(SINE)
            .and(SINE, 24, 0.0, 0.3)
            .filter(Low12, 12_000.0, 0.7)
            .amp([0.001, 2.6, 0.0, 1.6], 0.6)
            .free([0.001, 1.1, 0.0, 0.8], 0.5)
            .fx(0, Fx::Ring, [0.692, 0.53, 1.0, 0.6])
            .fx(1, Fx::Ring, [0.525, 0.46, 1.0, 0.25])
            .wire(graph::FILTER, graph::fx(0), 1.0)
            .wire(graph::fx(0), graph::fx(1), 1.0)
            .route(FreeEnv, Dest::MIX[1], 0.35),
        // The saws go through the filter and the phaser, a clean sine under them
        // through neither.
        Preset::new(Pad, "Slow Glass", 0.489)
            .wave(SAW)
            .many(3, 14.0, 0.9)
            .all(&[(SUB_LEVEL, 0.45)])
            .filter(Low12, 1_800.0, 1.0)
            .set(KEY_TRACK, 0.6)
            .amp([0.5, 1.0, 0.9, 1.2], 0.1)
            .lfo_2(Shape::Triangle, 0.17, 0.0)
            .fx(0, Fx::Phaser, [0.5, 0.6, 0.5, 0.5])
            .fx(1, Fx::Crush, [0.35, 0.35, 0.8, 0.3])
            .wire(graph::FILTER, graph::fx(0), 1.0)
            .wire(graph::fx(0), graph::fx(1), 1.0)
            .wire(graph::SUB, graph::AMP, 1.0)
            .route(Lfo2, Dest::FX[0], 0.25)
            .set(WIDTH, 0.5),
    ]
}
