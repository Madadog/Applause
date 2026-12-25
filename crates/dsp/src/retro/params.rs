//! **The parameters**: their permanent numbers, what each spans, and
//! [`Settings`], which is all of them worked out for the voices.
//!
//! Everything two chips differ in is here as an ordinary parameter, so a chip
//! is nothing more than where a dozen of them stand (see [`chips`](super::chips)).

use applause_plugin::ParamInfo;

use super::envelope::{Curve, Times};
use super::noise::{Gate, Heard, Register};
use super::tone::{Link, Meeting};
use super::tuning::{Chip, Counter, Rates};

/// Parameter ids. **Stable**: a saved project stores them, so never renumber.
/// Sixteen to a block; what is unused in one is room to grow.
pub mod param {
    pub const VOLUME: u32 = 0;
    pub const PAN: u32 = 1;
    pub const HARD_PAN: u32 = 2;
    pub const STEREO: u32 = 3;
    pub const WIDTH: u32 = 4;
    pub const TUNE: u32 = 5;
    pub const TRANSPOSE: u32 = 6;
    pub const VELOCITY: u32 = 7;
    pub const UNISON: u32 = 8;
    pub const DETUNE: u32 = 9;

    pub const COUNTER: u32 = 16;
    pub const CLOCK: u32 = 17;
    pub const REGISTER: u32 = 18;
    pub const COUNTER_SIZE: u32 = 19;
    pub const STRICT: u32 = 20;
    pub const LEVELS: u32 = 21;
    pub const LEVEL_STEP: u32 = 22;
    pub const ONE_SIDED: u32 = 23;

    /// Oscillator A's block; B's is [`OSC_B`], laid out the same.
    pub const OSC_A: u32 = 32;
    pub const OSC_B: u32 = 48;
    pub const WAVE: u32 = 0;
    pub const LEVEL: u32 = 1;
    pub const COARSE: u32 = 2;
    pub const FINE: u32 = 3;
    pub const DUTY: u32 = 4;
    pub const DUTY_STEPS: u32 = 5;
    pub const HEIGHT: u32 = 6;
    pub const DRAWN: u32 = 7;
    pub const CLOCKS: u32 = 8;
    pub const SMOOTH: u32 = 9;
    /// In B's block only.
    pub const LINK: u32 = OSC_B + 10;
    pub const SYNC: u32 = OSC_B + 11;

    pub const NOISE: u32 = 64;
    pub const NOISE_LEVEL: u32 = 65;
    pub const NOISE_BITS: u32 = 66;
    pub const NOISE_TAPS: u32 = 67;
    pub const NOISE_FOLLOW: u32 = 68;
    pub const NOISE_RATE: u32 = 69;
    pub const NOISE_TUNE: u32 = 70;
    pub const NOISE_TABLE: u32 = 71;
    pub const NOISE_GATE: u32 = 72;
    pub const NOISE_FREE: u32 = 73;

    pub const ATTACK: u32 = 80;
    pub const DECAY: u32 = 81;
    pub const SUSTAIN: u32 = 82;
    pub const RELEASE: u32 = 83;
    pub const CURVE: u32 = 84;
    pub const ENV_RATE: u32 = 85;

    /// The first LFO's block; the second's is [`LFO_2`], laid out the same.
    pub const LFO_1: u32 = 96;
    pub const LFO_2: u32 = 112;
    pub const RATE: u32 = 0;
    pub const IN_TIME: u32 = 1;
    pub const DEPTH: u32 = 2;
    pub const MOVES: u32 = 3;
    pub const WAIT: u32 = 4;
    pub const FADE: u32 = 5;
    pub const ONCE: u32 = 6;
    pub const ROUNDED: u32 = 7;

    pub const TICK: u32 = 128;
    pub const TICK_RATE: u32 = 129;
    pub const MOTION: u32 = 130;
    pub const RETRIGGER: u32 = 131;
    pub const RETRIGGER_FADE: u32 = 132;
    pub const CUT: u32 = 133;
    pub const LATE: u32 = 134;
    pub const ECHO: u32 = 135;
    pub const ECHO_LEVEL: u32 = 136;
    pub const ECHOES: u32 = 137;
    pub const SWEEP: u32 = 138;
    pub const SWEEP_RATE: u32 = 139;
    pub const DROP: u32 = 140;
    pub const DROP_TIME: u32 = 141;

    pub const PLAY: u32 = 144;
    pub const CHANNELS: u32 = 145;
    pub const PRIORITY: u32 = 146;
    pub const LEGATO: u32 = 147;
    pub const GLIDE: u32 = 148;
    pub const GLIDE_ALWAYS: u32 = 149;
    pub const ARP_TICKS: u32 = 150;
    pub const ARP_ORDER: u32 = 151;
    pub const ARP_OCTAVES: u32 = 152;
    pub const RESTART: u32 = 153;

    pub const FILTER: u32 = 160;
    pub const CUTOFF: u32 = 161;
    pub const RESONANCE: u32 = 162;
    pub const FILTER_ENV: u32 = 163;
    pub const FILTER_KEY: u32 = 164;

    pub const LOW_CUT: u32 = 176;
    pub const HIGH_CUT: u32 = 177;

    /// One more than the last of them.
    pub const COUNT: usize = 192;
}

/// What kind of control one is.
#[derive(Clone, Copy)]
enum Kind {
    Line,
    Log,
    Whole,
    Pick(&'static [&'static str]),
}

struct Spec {
    id: u32,
    name: &'static str,
    section: &'static str,
    min: f32,
    max: f32,
    rest: f32,
    kind: Kind,
}

const ON: &[&str] = &["off", "on"];

/// What an oscillator plays. A wave's number is **permanent**: add at the end.
pub const WAVES: &[&str] = &[
    "Off",
    "Pulse",
    "Triangle",
    "Saw",
    "Saw by adding (VRC6)",
    "Drawn",
    "Triangle + saw (SID)",
    "Pulse + triangle (SID)",
    "Pulse + saw (SID)",
    "All three (SID)",
    "Envelope ramp (AY)",
    "Envelope triangle (AY)",
];
pub mod wave {
    pub const OFF: u8 = 0;
    pub const PULSE: u8 = 1;
    pub const TRIANGLE: u8 = 2;
    pub const SAW: u8 = 3;
    pub const ADDED: u8 = 4;
    pub const DRAWN: u8 = 5;
    pub const TRI_SAW: u8 = 6;
    pub const PULSE_TRI: u8 = 7;
    pub const PULSE_SAW: u8 = 8;
    pub const ALL_THREE: u8 = 9;
    pub const RAMP: u8 = 10;
    pub const PEAK: u8 = 11;
}

/// What an LFO can move.
pub const MOVES: &[&str] = &[
    "Nothing",
    "Pitch",
    "Duty / wave",
    "Volume",
    "Cutoff",
    "Noise rate",
    "Pitch of A",
];

/// Lengths a thing in time with the song can have, in beats.
pub const IN_TIME: &[(&str, f64)] = &[
    ("free", 0.0),
    ("4 bars", 16.0),
    ("2 bars", 8.0),
    ("1 bar", 4.0),
    ("1/2", 2.0),
    ("1/4 dotted", 1.5),
    ("1/4", 1.0),
    ("1/4 triplet", 2.0 / 3.0),
    ("1/8 dotted", 0.75),
    ("1/8", 0.5),
    ("1/8 triplet", 1.0 / 3.0),
    ("1/16", 0.25),
    ("1/16 triplet", 1.0 / 6.0),
    ("1/32", 0.125),
];
const IN_TIME_NAMES: &[&str] = &{
    let mut names = [""; IN_TIME.len()];
    let mut n = 0;
    while n < names.len() {
        names[n] = IN_TIME[n].0;
        n += 1;
    }
    names
};

/// How often the player's clock ticks: a number of hertz, or of ticks a beat.
pub const TICKS: &[&str] = &[
    "50 Hz (PAL)",
    "60 Hz (NTSC)",
    "Set by hand",
    "24 to a beat",
    "16 to a beat",
    "12 to a beat",
    "8 to a beat",
    "4 to a beat",
];

macro_rules! specs {
    ($( $section:literal { $( $id:expr, $name:literal, $min:literal .. $max:literal, $rest:literal, $kind:expr; )* } )*) => {
        &[$($(Spec {
            id: $id, name: $name, section: $section,
            min: $min, max: $max, rest: $rest, kind: $kind,
        },)*)*]
    };
}

use param as p;
use Kind::{Line, Log, Pick, Whole};

/// The top of a list to pick from is worked out from the names.
static SPECS: &[Spec] = specs! {
    "Main" {
        p::VOLUME, "volume", -48.0..12.0, 0.0, Line;
        p::PAN, "pan", -100.0..100.0, 0.0, Line;
        p::HARD_PAN, "hard left, both or right", 0.0..-1.0, 0.0, Pick(ON);
        p::STEREO, "channels sit", 0.0..-1.0, 0.0,
            Pick(&["together", "left right right left", "left middle right", "left right"]);
        p::WIDTH, "width", 0.0..100.0, 50.0, Line;
        p::TUNE, "tune", -100.0..100.0, 0.0, Line;
        p::TRANSPOSE, "transpose", -36.0..36.0, 0.0, Whole;
        p::VELOCITY, "velocity", 0.0..100.0, 60.0, Line;
        p::UNISON, "unison", 1.0..8.0, 1.0, Whole;
        p::DETUNE, "detune", 0.0..100.0, 12.0, Line;
    }
    "Chip" {
        p::COUNTER, "pitch register", 0.0..-1.0, 1.0,
            Pick(&["none: any pitch", "divides the clock", "adds each clock"]);
        p::CLOCK, "clock", 15000.0..8000000.0, 1789773.0, Log;
        p::REGISTER, "register bits", 3.0..20.0, 11.0, Whole;
        p::COUNTER_SIZE, "counter bits", 16.0..28.0, 24.0, Whole;
        p::STRICT, "chip tuning", 0.0..100.0, 100.0, Line;
        p::LEVELS, "volume levels", 0.0..256.0, 16.0, Whole;
        p::LEVEL_STEP, "volume step", 0.0..6.0, 0.0, Line;
        p::ONE_SIDED, "levels start at nothing", 0.0..-1.0, 1.0, Pick(ON);
    }
    "Oscillator A" {
        p::OSC_A + p::WAVE, "A wave", 0.0..-1.0, 1.0, Pick(WAVES);
        p::OSC_A + p::LEVEL, "A level", 0.0..100.0, 70.0, Line;
        p::OSC_A + p::COARSE, "A coarse", -48.0..48.0, 0.0, Whole;
        p::OSC_A + p::FINE, "A fine", -100.0..100.0, 0.0, Line;
        p::OSC_A + p::DUTY, "A duty", 0.0..100.0, 50.0, Line;
        p::OSC_A + p::DUTY_STEPS, "A duty steps", 0.0..64.0, 8.0, Whole;
        p::OSC_A + p::HEIGHT, "A levels high", 0.0..256.0, 16.0, Whole;
        p::OSC_A + p::DRAWN, "A drawn wave", 1.0..32.0, 1.0, Whole;
        p::OSC_A + p::CLOCKS, "A clocks a cycle", 1.0..512.0, 16.0, Whole;
        p::OSC_A + p::SMOOTH, "A drawn smooth", 0.0..-1.0, 0.0, Pick(ON);
    }
    "Oscillator B" {
        p::OSC_B + p::WAVE, "B wave", 0.0..-1.0, 0.0, Pick(WAVES);
        p::OSC_B + p::LEVEL, "B level", 0.0..100.0, 50.0, Line;
        p::OSC_B + p::COARSE, "B coarse", -48.0..48.0, 0.0, Whole;
        p::OSC_B + p::FINE, "B fine", -100.0..100.0, 0.0, Line;
        p::OSC_B + p::DUTY, "B duty", 0.0..100.0, 50.0, Line;
        p::OSC_B + p::DUTY_STEPS, "B duty steps", 0.0..64.0, 8.0, Whole;
        p::OSC_B + p::HEIGHT, "B levels high", 0.0..256.0, 16.0, Whole;
        p::OSC_B + p::DRAWN, "B drawn wave", 1.0..32.0, 1.0, Whole;
        p::OSC_B + p::CLOCKS, "B clocks a cycle", 1.0..512.0, 16.0, Whole;
        p::OSC_B + p::SMOOTH, "B drawn smooth", 0.0..-1.0, 0.0, Pick(ON);
        p::LINK, "B on A", 0.0..-1.0, 0.0,
            Pick(&["side by side", "turns it over (ring)", "lets it through (AM)"]);
        p::SYNC, "B restarts A", 0.0..-1.0, 0.0, Pick(ON);
    }
    "Noise" {
        p::NOISE, "noise", 0.0..-1.0, 0.0,
            Pick(&["Off", "One bit", "Eight bits (SID)", "Sample and hold"]);
        p::NOISE_LEVEL, "noise level", 0.0..100.0, 50.0, Line;
        p::NOISE_BITS, "noise bits", 2.0..24.0, 15.0, Whole;
        p::NOISE_TAPS, "noise taps", 1.0..16777215.0, 3.0, Whole;
        p::NOISE_FOLLOW, "noise clock", 0.0..-1.0, 0.0,
            Pick(&["by itself", "the note, 16 a cycle", "the note, in tune"]);
        p::NOISE_RATE, "noise rate", 4.0..1000000.0, 14000.0, Log;
        p::NOISE_TUNE, "noise tune", -72.0..72.0, 0.0, Whole;
        p::NOISE_TABLE, "noise rates", 0.0..-1.0, 0.0, Pick(&[
            "any", "2A03 NTSC", "2A03 PAL", "Game Boy", "AY", "SN76489", "PC Engine",
            "the tone's register",
        ]);
        p::NOISE_GATE, "noise gate", 0.0..-1.0, 0.0,
            Pick(&["none", "5-bit register", "2 in 31"]);
        p::NOISE_FREE, "noise runs free", 0.0..-1.0, 0.0, Pick(ON);
    }
    "Envelope" {
        p::ATTACK, "attack", 0.001..8.0, 0.001, Log;
        p::DECAY, "decay", 0.001..24.0, 0.5, Log;
        p::SUSTAIN, "sustain", 0.0..100.0, 100.0, Line;
        p::RELEASE, "release", 0.001..24.0, 0.001, Log;
        p::CURVE, "curve", 0.0..-1.0, 0.0, Pick(&["straight", "falling", "SID"]);
        p::ENV_RATE, "envelope steps", 0.0..1000.0, 0.0, Line;
    }
    "LFO 1" {
        p::LFO_1 + p::RATE, "LFO 1 rate", 0.02..60.0, 6.0, Log;
        p::LFO_1 + p::IN_TIME, "LFO 1 in time", 0.0..-1.0, 0.0, Pick(IN_TIME_NAMES);
        p::LFO_1 + p::DEPTH, "LFO 1 depth", 0.0..100.0, 0.0, Line;
        p::LFO_1 + p::MOVES, "LFO 1 moves", 0.0..-1.0, 1.0, Pick(MOVES);
        p::LFO_1 + p::WAIT, "LFO 1 delay", 0.0..4.0, 0.0, Line;
        p::LFO_1 + p::FADE, "LFO 1 fade in", 0.0..4.0, 0.0, Line;
        p::LFO_1 + p::ONCE, "LFO 1 once", 0.0..-1.0, 0.0, Pick(ON);
        p::LFO_1 + p::ROUNDED, "LFO 1 smooth", 0.0..-1.0, 1.0, Pick(ON);
    }
    "LFO 2" {
        p::LFO_2 + p::RATE, "LFO 2 rate", 0.02..60.0, 1.0, Log;
        p::LFO_2 + p::IN_TIME, "LFO 2 in time", 0.0..-1.0, 0.0, Pick(IN_TIME_NAMES);
        p::LFO_2 + p::DEPTH, "LFO 2 depth", 0.0..100.0, 0.0, Line;
        p::LFO_2 + p::MOVES, "LFO 2 moves", 0.0..-1.0, 2.0, Pick(MOVES);
        p::LFO_2 + p::WAIT, "LFO 2 delay", 0.0..4.0, 0.0, Line;
        p::LFO_2 + p::FADE, "LFO 2 fade in", 0.0..4.0, 0.0, Line;
        p::LFO_2 + p::ONCE, "LFO 2 once", 0.0..-1.0, 0.0, Pick(ON);
        p::LFO_2 + p::ROUNDED, "LFO 2 smooth", 0.0..-1.0, 1.0, Pick(ON);
    }
    "Ticks" {
        p::TICK, "tick", 0.0..-1.0, 1.0, Pick(TICKS);
        p::TICK_RATE, "tick rate", 10.0..1000.0, 100.0, Log;
        p::MOTION, "movement", 0.0..-1.0, 0.0, Pick(&["on the tick", "smooth"]);
        p::RETRIGGER, "retrigger", 0.0..48.0, 0.0, Whole;
        p::RETRIGGER_FADE, "retrigger fade", 0.0..100.0, 0.0, Line;
        p::CUT, "note cut", 0.0..96.0, 0.0, Whole;
        p::LATE, "note delay", 0.0..48.0, 0.0, Whole;
        p::ECHO, "echo after", 0.0..96.0, 0.0, Whole;
        p::ECHO_LEVEL, "echo level", 0.0..100.0, 40.0, Line;
        p::ECHOES, "echoes", 1.0..8.0, 1.0, Whole;
        p::SWEEP, "sweep", -7.0..7.0, 0.0, Whole;
        p::SWEEP_RATE, "sweep rate", 8.0..128.0, 60.0, Log;
        p::DROP, "starts off by", -60.0..60.0, 0.0, Line;
        p::DROP_TIME, "gets there in", 0.002..4.0, 0.1, Log;
    }
    "Playing" {
        p::PLAY, "keys", 0.0..-1.0, 0.0, Pick(&["chords", "one at a time", "arpeggio"]);
        p::CHANNELS, "channels", 1.0..16.0, 16.0, Whole;
        p::PRIORITY, "which key", 0.0..-1.0, 0.0, Pick(&["last", "highest", "lowest"]);
        p::LEGATO, "legato", 0.0..-1.0, 0.0, Pick(ON);
        p::GLIDE, "glide", 0.001..4.0, 0.001, Log;
        p::GLIDE_ALWAYS, "glide when", 0.0..-1.0, 0.0, Pick(&["keys overlap", "always"]);
        p::ARP_TICKS, "arpeggio ticks", 1.0..48.0, 1.0, Whole;
        p::ARP_ORDER, "arpeggio order", 0.0..-1.0, 0.0,
            Pick(&["up", "down", "up and down", "as played", "random"]);
        p::ARP_OCTAVES, "arpeggio octaves", 1.0..4.0, 1.0, Whole;
        p::RESTART, "notes restart the wave", 0.0..-1.0, 1.0, Pick(ON);
    }
    "Filter" {
        p::FILTER, "filter", 0.0..-1.0, 0.0,
            Pick(&["off", "low pass", "band pass", "high pass", "notch"]);
        p::CUTOFF, "cutoff", 30.0..18000.0, 1200.0, Log;
        p::RESONANCE, "resonance", 0.0..100.0, 20.0, Line;
        p::FILTER_ENV, "envelope to cutoff", -100.0..100.0, 0.0, Line;
        p::FILTER_KEY, "keys to cutoff", 0.0..100.0, 0.0, Line;
    }
    "Output" {
        p::LOW_CUT, "low cut", 5.0..2000.0, 20.0, Log;
        p::HIGH_CUT, "high cut", 500.0..22000.0, 22000.0, Log;
    }
};

impl Spec {
    fn top(&self) -> f32 {
        match self.kind {
            Pick(names) => names.len() as f32 - 1.0,
            _ => self.max,
        }
    }

    fn fit(&self, value: f32) -> f32 {
        let v = value.clamp(self.min, self.top());
        match self.kind {
            Whole | Pick(_) => v.round(),
            _ => v,
        }
    }
}

/// Every parameter's value, by id.
#[derive(Clone, PartialEq, Debug)]
pub struct Values([f32; param::COUNT]);

impl Default for Values {
    fn default() -> Self {
        let mut v = [0.0; param::COUNT];
        for s in SPECS {
            v[s.id as usize] = s.rest;
        }
        Values(v)
    }
}

impl Values {
    pub fn get(&self, id: u32) -> f32 {
        self.0.get(id as usize).copied().unwrap_or(0.0)
    }

    /// Whether there is such a parameter and that was news to it.
    pub fn set(&mut self, id: u32, value: f32) -> bool {
        let Some(spec) = SPECS.iter().find(|s| s.id == id) else {
            return false;
        };
        if !value.is_finite() {
            return false;
        }
        let value = spec.fit(value);
        std::mem::replace(&mut self.0[id as usize], value) != value
    }

    pub fn infos(&self) -> Vec<ParamInfo> {
        SPECS
            .iter()
            .map(|s| {
                let value = self.get(s.id);
                let info = match s.kind {
                    Pick(names) => ParamInfo::choice(s.id, s.name, names, value),
                    _ => ParamInfo::new(s.id, s.name, s.min, s.max, value),
                };
                let info = match s.kind {
                    Log => info.log(),
                    Whole => info.step(),
                    _ => info,
                };
                info.with_default(s.rest).in_section(s.section)
            })
            .collect()
    }
}

/// Where each parameter rests.
pub fn rest(id: u32) -> f32 {
    SPECS.iter().find(|s| s.id == id).map_or(0.0, |s| s.rest)
}

/// Whether there is one of this number, and what it can be.
pub fn span(id: u32) -> Option<(f32, f32)> {
    SPECS.iter().find(|s| s.id == id).map(|s| (s.min, s.top()))
}

// ---------------------------------------------------------------------------

/// One oscillator's settings.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Osc {
    pub wave: u8,
    pub level: f32,
    /// Semitones.
    pub tune: f32,
    /// 0 to 1.
    pub duty: f32,
    /// 0 for any duty at all.
    pub duty_steps: f32,
    /// Levels in a triangle or a saw; 0 for a smooth one.
    pub height: u32,
    pub drawn: usize,
    pub clocks: f64,
    pub smooth: bool,
}

/// One LFO's settings.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Lfo {
    pub hz: f64,
    /// 0 to 1.
    pub depth: f32,
    pub moves: u8,
    pub wait: f64,
    pub fade: f64,
    pub once: bool,
    pub rounded: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Play {
    Chords,
    One,
    Arpeggio,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Follow {
    Itself,
    /// Sixteen clocks to a cycle of the note, as the SID's.
    Note,
    /// As many as the register takes to come round.
    Tune,
}

/// Everything, worked out once when any of it moves.
#[derive(Clone, PartialEq, Debug)]
pub struct Settings {
    pub volume: f32,
    pub pan: f32,
    pub hard_pan: bool,
    pub stereo: u8,
    pub width: f32,
    /// Semitones, fractions and all.
    pub tune: f32,
    pub velocity: f32,
    pub unison: usize,
    /// Semitones from the middle to the edge.
    pub detune: f32,

    pub chip: Chip,
    /// 0 for a smooth volume.
    pub levels: f32,
    /// Decibels a level, or 0 for even ones.
    pub level_step: f32,
    pub lift: f32,

    pub osc: [Osc; 2],
    pub link: Link,

    pub noise: bool,
    pub noise_level: f32,
    pub register: Register,
    pub noise_follow: Follow,
    pub noise_rate: f64,
    pub noise_tune: i32,
    pub noise_rates: Rates,
    pub noise_free: bool,
    /// Clocks before the register comes round, if that is soon.
    pub noise_cycle: f64,

    pub times: Times,
    /// Seconds between the envelope's steps, or 0.
    pub env_step: f64,
    pub lfo: [Lfo; 2],

    /// Ticks a second.
    pub tick: f64,
    pub smooth: bool,
    pub retrigger: u32,
    pub retrigger_fade: f32,
    pub cut: u32,
    pub late: u32,
    pub echo: u32,
    pub echo_level: f32,
    pub echoes: u32,
    pub sweep: i32,
    /// Seconds between sweeps.
    pub sweep_step: f64,
    pub drop: f32,
    pub drop_time: f32,

    pub play: Play,
    pub channels: usize,
    pub priority: u8,
    pub legato: bool,
    pub glide: f32,
    pub glide_always: bool,
    pub arp_ticks: u32,
    pub arp_order: u8,
    pub arp_octaves: u32,
    pub restart: bool,

    pub filter: u8,
    pub cutoff: f32,
    pub resonance: f32,
    /// Octaves at full.
    pub filter_env: f32,
    pub filter_key: f32,
    pub low_cut: f32,
    pub high_cut: f32,
}

/// A register longer than this is not asked how long it is: it is noise.
const LONGEST: u32 = 4096;

impl Settings {
    /// `tempo` is in quarter notes a minute. `was` saves working out again how
    /// long the noise's register is.
    pub fn read(v: &Values, tempo: f64, was: Option<&Settings>) -> Settings {
        let is = |id: u32| v.get(id) > 0.5;
        let percent = |id: u32| v.get(id) / 100.0;
        // The bottom of a time is no time at all.
        let seconds = |id: u32| match v.get(id) {
            t if t <= 0.0011 => 0.0,
            t => t,
        };
        let whole = |id: u32| v.get(id) as u32;
        let beat = 60.0 / tempo.clamp(10.0, 1000.0);
        let osc = |at: u32| Osc {
            wave: v.get(at + p::WAVE) as u8,
            level: percent(at + p::LEVEL),
            tune: v.get(at + p::COARSE) + v.get(at + p::FINE) / 100.0,
            duty: percent(at + p::DUTY),
            duty_steps: v.get(at + p::DUTY_STEPS),
            height: whole(at + p::HEIGHT),
            drawn: whole(at + p::DRAWN) as usize - 1,
            clocks: f64::from(v.get(at + p::CLOCKS)),
            smooth: is(at + p::SMOOTH),
        };
        let lfo = |at: u32| Lfo {
            hz: match IN_TIME[whole(at + p::IN_TIME) as usize].1 {
                beats if beats > 0.0 => 1.0 / (beats * beat),
                _ => f64::from(v.get(at + p::RATE)),
            },
            depth: percent(at + p::DEPTH),
            moves: v.get(at + p::MOVES) as u8,
            wait: f64::from(v.get(at + p::WAIT)),
            fade: f64::from(v.get(at + p::FADE)),
            once: is(at + p::ONCE),
            rounded: is(at + p::ROUNDED),
        };
        let register = Register {
            bits: whole(p::NOISE_BITS),
            taps: whole(p::NOISE_TAPS),
            heard: match whole(p::NOISE) {
                2 => Heard::Eight,
                3 => Heard::Levels,
                _ => Heard::Bit,
            },
            gate: match whole(p::NOISE_GATE) {
                1 => Gate::Five,
                2 => Gate::Thirty,
                _ => Gate::Open,
            },
            stride: 1,
        };
        let follow = match whole(p::NOISE_FOLLOW) {
            1 => Follow::Note,
            2 => Follow::Tune,
            _ => Follow::Itself,
        };
        Settings {
            volume: crate::db2lin(v.get(p::VOLUME)),
            pan: percent(p::PAN),
            hard_pan: is(p::HARD_PAN),
            stereo: v.get(p::STEREO) as u8,
            width: percent(p::WIDTH),
            tune: v.get(p::TRANSPOSE) + percent(p::TUNE),
            velocity: percent(p::VELOCITY),
            unison: whole(p::UNISON) as usize,
            detune: percent(p::DETUNE),
            chip: Chip {
                counter: match whole(p::COUNTER) {
                    1 => Counter::Divides,
                    2 => Counter::Adds,
                    _ => Counter::Free,
                },
                clock: f64::from(v.get(p::CLOCK)),
                bits: whole(p::REGISTER),
                size: whole(p::COUNTER_SIZE),
                strict: f64::from(percent(p::STRICT)),
            },
            levels: v.get(p::LEVELS),
            level_step: v.get(p::LEVEL_STEP),
            lift: v.get(p::ONE_SIDED),
            osc: [osc(p::OSC_A), osc(p::OSC_B)],
            link: Link {
                sync: is(p::SYNC),
                kind: match whole(p::LINK) {
                    1 => Meeting::Ring,
                    2 => Meeting::Through,
                    _ => Meeting::Apart,
                },
            },
            noise: is(p::NOISE),
            noise_level: percent(p::NOISE_LEVEL),
            register,
            noise_follow: follow,
            noise_rate: f64::from(v.get(p::NOISE_RATE)),
            noise_tune: v.get(p::NOISE_TUNE) as i32,
            noise_rates: match whole(p::NOISE_TABLE) {
                1 => Rates::Nes,
                2 => Rates::NesPal,
                3 => Rates::GameBoy,
                4 => Rates::Ay,
                5 => Rates::Sn,
                6 => Rates::Engine,
                7 => Rates::Tone,
                _ => Rates::Any,
            },
            noise_free: is(p::NOISE_FREE),
            noise_cycle: match was {
                _ if follow != Follow::Tune => 16.0,
                Some(w) if w.register == register && w.noise_follow == follow => w.noise_cycle,
                _ => register.repeats(LONGEST).map_or(16.0, f64::from),
            },
            times: Times {
                attack: seconds(p::ATTACK),
                decay: v.get(p::DECAY),
                sustain: percent(p::SUSTAIN),
                release: seconds(p::RELEASE),
                curve: match whole(p::CURVE) {
                    1 => Curve::Falling,
                    2 => Curve::Sid,
                    _ => Curve::Line,
                },
            },
            env_step: match v.get(p::ENV_RATE) {
                hz if hz >= 1.0 => 1.0 / f64::from(hz),
                _ => 0.0,
            },
            lfo: [lfo(p::LFO_1), lfo(p::LFO_2)],
            tick: match whole(p::TICK) {
                0 => 50.0,
                1 => 60.0,
                2 => f64::from(v.get(p::TICK_RATE)),
                n => [24.0, 16.0, 12.0, 8.0, 4.0][n as usize - 3] / beat,
            },
            smooth: is(p::MOTION),
            retrigger: whole(p::RETRIGGER),
            retrigger_fade: percent(p::RETRIGGER_FADE),
            cut: whole(p::CUT),
            late: whole(p::LATE),
            echo: whole(p::ECHO),
            echo_level: percent(p::ECHO_LEVEL),
            echoes: whole(p::ECHOES),
            sweep: v.get(p::SWEEP) as i32,
            sweep_step: 1.0 / f64::from(v.get(p::SWEEP_RATE)),
            drop: v.get(p::DROP),
            drop_time: v.get(p::DROP_TIME),
            play: match whole(p::PLAY) {
                1 => Play::One,
                2 => Play::Arpeggio,
                _ => Play::Chords,
            },
            channels: whole(p::CHANNELS) as usize,
            priority: v.get(p::PRIORITY) as u8,
            legato: is(p::LEGATO),
            glide: seconds(p::GLIDE),
            glide_always: is(p::GLIDE_ALWAYS),
            arp_ticks: whole(p::ARP_TICKS).max(1),
            arp_order: v.get(p::ARP_ORDER) as u8,
            arp_octaves: whole(p::ARP_OCTAVES).max(1),
            restart: is(p::RESTART),
            filter: v.get(p::FILTER) as u8,
            cutoff: v.get(p::CUTOFF),
            resonance: percent(p::RESONANCE),
            filter_env: percent(p::FILTER_ENV) * 8.0,
            filter_key: percent(p::FILTER_KEY),
            low_cut: v.get(p::LOW_CUT),
            high_cut: v.get(p::HIGH_CUT),
        }
    }
}
