//! **The knobs**, by number. A number is saved in projects and never changes
//! its meaning. They are in groups with room after each:
//!
//! | | |
//! |---|---|
//! | 0 – 19 | how it is played, and the whole of it |
//! | 40 – 46, 60 – 66 | the oscillator underneath, and the noise |
//! | 100 – 399 | three oscillators, a hundred apart: [`osc`] |
//! | 400 – 499 | two filters, fifty apart: [`filter`] |
//! | 500 – 579 | what pushes what, in projects from before slots did: [`cell`] |
//! | 600 – 639 | four envelopes, ten apart: [`envelope`] |
//! | 700 – 779 | four LFOs, twenty apart: [`lfo`] |
//! | 800 – 803 | the macros |
//! | 1000 – 1095 | thirty-two slots of three: see [`crate::parts::routes`] |
//! | 1100 – 1163 | and two more of each: a second source, and a bend |
//! | 1200 – 1399 | the effects, twenty apart: [`super::rack`] |
//!
//! # Modules
//!
//! An oscillator can be one of several quite different things, and each has
//! knobs of its own with numbers of their own. They could have shared four
//! numbers that change their names; then a line somebody has drawn for a
//! position would bend an FM depth as soon as the module is changed, and
//! changing it back would not bring back what was there. As it is a number
//! means one thing, a module that is put away keeps its settings, and only the
//! window has to know which to show ([`knobs_of`]).

use std::sync::LazyLock;

use applause_plugin::ParamInfo;

pub use super::filters::Kind;
use super::lfo::Wave;
use super::{board, noise, rack, tables, warps};
use crate::effects::lfo::round_names;
use crate::parts::env::params as env_params;
use crate::parts::pace::{ratio_names, FASTEST, ONCE, SYNCS};

pub const OSCS: usize = 3;
pub const FILTERS: usize = 2;
pub const ENVS: usize = 4;
pub const LFOS: usize = 4;
pub const MACROS: usize = 4;
/// The most notes at once.
pub const VOICES: usize = 32;
/// The most copies of an oscillator.
pub const COPIES: usize = 16;

/// In dB.
pub const VOLUME: u32 = 0;
/// How many times the sample rate it works at.
pub const QUALITY: u32 = 1;
pub const PLAY: u32 = 2;
pub const MOST_VOICES: u32 = 3;
/// In seconds.
pub const GLIDE: u32 = 4;
/// In semitones.
pub const BEND: u32 = 5;
pub const TRANSPOSE: u32 = 6;
/// In hundredths of a semitone.
pub const TUNE: u32 = 7;
/// How far, in semitones, and how many times a second. The wheel adds half a
/// semitone while no slot has another use for it.
pub const VIBRATO: u32 = 8;
pub const VIBRATO_RATE: u32 = 9;
/// How far each note wanders off its pitch by itself.
pub const DRIFT: u32 = 10;
/// How much softer a soft note is.
pub const VELOCITY: u32 = 11;
/// How much of the first filter goes through the second: side by side at 0,
/// one after the other at 1.
pub const SERIES: u32 = 12;

/// What the oscillator underneath has, after [`SUB`].
pub mod sub {
    pub const ON: u32 = 0;
    pub const WAVE: u32 = 1;
    pub const OCTAVE: u32 = 2;
    pub const LEVEL: u32 = 3;
    pub const PAN: u32 = 4;
    pub const TO: u32 = 5;
    pub const PAST: u32 = 6;
    pub const WAVES: [&str; 5] = ["Sine", "Triangle", "Saw", "Square", "Pulse"];
}
pub const SUB: u32 = 40;

/// And the noise, after [`NOISE`].
pub mod hiss {
    pub const ON: u32 = 0;
    /// Under nothing darker than white, over it brighter.
    pub const COLOUR: u32 = 1;
    /// How different the two sides are.
    pub const WIDTH: u32 = 2;
    pub const LEVEL: u32 = 3;
    pub const PAN: u32 = 4;
    pub const TO: u32 = 5;
    pub const PAST: u32 = 6;
}
pub const NOISE: u32 = 60;

/// What an oscillator has, for [`osc`].
pub mod knob {
    pub const ON: u32 = 0;
    /// Which of [`super::Module`].
    pub const MODULE: u32 = 1;
    /// What it says is squared: half way up is 12 dB down.
    pub const LEVEL: u32 = 2;
    pub const PAN: u32 = 3;
    /// Semitones, and hundredths of one.
    pub const COARSE: u32 = 4;
    pub const FINE: u32 = 5;
    /// Whether it follows the key, or stays at middle C.
    pub const FOLLOWS: u32 = 6;
    /// Where in its cycle a note begins, in turns, and how far from there by
    /// chance.
    pub const PHASE: u32 = 7;
    pub const CHANCE: u32 = 8;
    /// To the first filter at 0, to the second at 1, and to both between.
    pub const TO: u32 = 9;
    /// How much of it goes past them.
    pub const PAST: u32 = 10;

    pub const COPIES: u32 = 12;
    /// How far the outermost copies are from the note, in hundredths of a
    /// semitone.
    pub const DETUNE: u32 = 13;
    /// How the others are placed between: see [`super::super::copies`].
    pub const APART: u32 = 14;
    pub const WIDTH: u32 = 15;
    /// How loud the outer copies are, the middle ones being at 1.
    pub const BLEND: u32 = 16;
    /// How far apart the copies are in their table.
    pub const FAN: u32 = 17;

    pub const TABLE: u32 = 20;
    pub const POSITION: u32 = 21;
    pub const STEPS: u32 = 22;
    pub const WARP_A: u32 = 23;
    pub const AMOUNT_A: u32 = 24;
    pub const WARP_B: u32 = 25;
    pub const AMOUNT_B: u32 = 26;

    pub const SHAPE: u32 = 30;
    pub const PULSE: u32 = 31;
    pub const SYNC: u32 = 32;

    pub const DEPTH_1: u32 = 40;
    pub const COARSE_1: u32 = 41;
    pub const FINE_1: u32 = 42;
    pub const DEPTH_2: u32 = 43;
    pub const COARSE_2: u32 = 44;
    pub const FINE_2: u32 = 45;
    pub const FEEDBACK: u32 = 46;
    pub const WIRING: u32 = 47;

    pub const BEND: u32 = 50;
    pub const RESONANCE: u32 = 51;
    pub const FIRST: u32 = 52;
    pub const SECOND: u32 = 53;

    pub const PEAK: u32 = 60;
    pub const TILT: u32 = 61;
    pub const ODD: u32 = 62;
    pub const STRETCH: u32 = 63;
    pub const HEIGHT: u32 = 64;
    pub const COUNT: u32 = 65;

    pub const COLOUR: u32 = 70;
    pub const SMOOTH: u32 = 71;
    pub const DENSITY: u32 = 72;
    pub const KIND: u32 = 73;

    pub const DAMPING: u32 = 80;
    pub const DECAY: u32 = 81;
    pub const BLOW: u32 = 82;
    pub const STIFF: u32 = 83;
    pub const PLUCK: u32 = 84;
    pub const PICK: u32 = 85;

    /// Where in the table the grains of a cloud are from, how far from there, how
    /// long they are, how far apart in pitch, and which notes they are.
    pub const PLACE: u32 = 90;
    pub const STRAY: u32 = 91;
    pub const LONG: u32 = 92;
    pub const SCATTER: u32 = 93;
    pub const NOTES: u32 = 94;
}

/// Knob `what` of oscillator `n`, from 0.
pub const fn osc(n: usize, what: u32) -> u32 {
    100 + 100 * n as u32 + what
}

/// What an oscillator can be.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Module {
    #[default]
    Table,
    Analog,
    Stack,
    Bent,
    Harmonics,
    Noise,
    Pluck,
    Cloud,
}

impl Module {
    pub const ALL: [Self; 8] = [
        Self::Table,
        Self::Analog,
        Self::Stack,
        Self::Bent,
        Self::Harmonics,
        Self::Noise,
        Self::Pluck,
        Self::Cloud,
    ];
    pub const NAMES: [&'static str; 8] = [
        "Wavetable",
        "Analog",
        "FM stack",
        "Phase bend",
        "Harmonics",
        "Noise",
        "Pluck",
        "Cloud",
    ];

    pub fn at(v: f32) -> Self {
        Self::ALL[(v.max(0.0).round() as usize).min(Self::ALL.len() - 1)]
    }
}

impl Module {
    /// Whether it plays the oscillator's table.
    pub fn has_table(self) -> bool {
        matches!(self, Self::Table | Self::Cloud)
    }
}

/// How many numbers a module may have that move: see [`moving_of`].
pub const X: usize = 6;

/// The knobs of a module that something can move, in the order the oscillators
/// themselves have them. The first is what *Shape* in the matrix pushes, and
/// the second what *Second* does.
pub const fn moving_of(m: Module) -> &'static [u32] {
    use knob::*;
    match m {
        Module::Table => &[POSITION, AMOUNT_A, AMOUNT_B],
        Module::Analog => &[SHAPE, PULSE, SYNC],
        Module::Stack => &[DEPTH_1, DEPTH_2, FEEDBACK],
        Module::Bent => &[BEND, RESONANCE],
        Module::Harmonics => &[PEAK, TILT, ODD, STRETCH, HEIGHT, COUNT],
        Module::Noise => &[COLOUR, SMOOTH, DENSITY],
        Module::Pluck => &[DAMPING, DECAY, BLOW, STIFF],
        Module::Cloud => &[PLACE, STRAY, LONG, SCATTER],
    }
}

/// And all that it has, for whoever shows them.
pub const fn knobs_of(m: Module) -> &'static [u32] {
    use knob::*;
    match m {
        Module::Table => &[TABLE, POSITION, STEPS, WARP_A, AMOUNT_A, WARP_B, AMOUNT_B],
        Module::Analog => &[SHAPE, PULSE, SYNC],
        Module::Stack => &[
            WIRING, DEPTH_1, COARSE_1, FINE_1, DEPTH_2, COARSE_2, FINE_2, FEEDBACK,
        ],
        Module::Bent => &[FIRST, SECOND, BEND, RESONANCE],
        Module::Harmonics => &[COUNT, TILT, ODD, STRETCH, PEAK, HEIGHT],
        Module::Noise => &[KIND, COLOUR, SMOOTH, DENSITY],
        Module::Pluck => &[DAMPING, DECAY, PLUCK, PICK, STIFF, BLOW],
        Module::Cloud => &[TABLE, PLACE, STRAY, LONG, SCATTER, NOTES],
    }
}

/// What a filter has, for [`filter`].
pub mod side {
    pub const KIND: u32 = 0;
    pub const CUTOFF: u32 = 1;
    pub const RESONANCE: u32 = 2;
    pub const DRIVE: u32 = 3;
    /// What it is depends on the filter: see [`super::Kind::character`].
    pub const CHARACTER: u32 = 4;
    pub const MIX: u32 = 5;
    pub const KEY_TRACK: u32 = 6;
    /// How far apart the two sides are tuned, in octaves.
    pub const SPREAD: u32 = 7;
    /// In dB.
    pub const LEVEL: u32 = 8;
}

pub const fn filter(n: usize, what: u32) -> u32 {
    400 + 50 * n as u32 + what
}

/// What can push another at the speed of sound: these and the LFOs, in slots like
/// all else that moves something (see [`super::quick`]). Once each pair had a
/// knob for how far and another for what of it, the *cells*, and those are still
/// there for the projects that have them.
pub const PUSHERS: usize = 7;
pub const PUSHER_NAMES: [&str; PUSHERS] = [
    "Oscillator 1",
    "Oscillator 2",
    "Oscillator 3",
    "Sub",
    "Noise",
    "Filter 1",
    "Filter 2",
];
/// And what can be pushed: the oscillators, and then the filters' cutoffs.
pub const PUSHED: usize = OSCS + FILTERS;

/// How far `from` pushes `to`.
pub const fn cell(to: usize, from: usize) -> u32 {
    500 + 10 * to as u32 + from as u32
}
/// And what of an oscillator it pushes: see [`Way`].
pub const fn way(to: usize, from: usize) -> u32 {
    550 + 10 * to as u32 + from as u32
}

/// What of an oscillator another pushes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Way {
    /// Its phase: the pitch stays where it is however deep.
    #[default]
    Phase,
    /// Its frequency, through nothing and out the other side.
    Frequency,
    /// How loud it is.
    Level,
    /// It is multiplied by the other: at the top there is nothing else left.
    Ring,
    /// The first of its module's knobs: the position in the table, the width of
    /// a pulse…
    Shape,
    /// And the second: how far the wave is warped.
    Second,
}

impl Way {
    pub const ALL: [Self; 6] = [
        Self::Phase,
        Self::Frequency,
        Self::Level,
        Self::Ring,
        Self::Shape,
        Self::Second,
    ];
    pub const NAMES: [&'static str; 6] = ["Phase", "Frequency", "Level", "Ring", "Shape", "Warp"];

    pub fn at(v: f32) -> Self {
        Self::ALL[(v.max(0.0).round() as usize).min(5)]
    }
}

/// The most a phase is pushed: two turns either way.
pub const MOST_TURNS: f32 = 2.0;
/// And a cutoff, in octaves.
pub const MOST_OCTAVES: f32 = 5.0;

/// The first of envelope `n`'s nine: see [`crate::parts::env::knob`].
pub const fn envelope(n: usize) -> u32 {
    600 + 10 * n as u32
}

/// What an LFO has, after [`lfo`].
pub mod turns {
    pub const WAVE: u32 = 0;
    pub const RATE: u32 = 1;
    pub const SYNC: u32 = 2;
    pub const DIVISION: u32 = 3;
    pub const RUNS: u32 = 4;
    pub const PHASE: u32 = 5;
    /// In seconds, as the three after it.
    pub const SMOOTH: u32 = 6;
    pub const DELAY: u32 = 7;
    pub const FADE: u32 = 8;
    /// Whether it goes both ways from nothing, or only up.
    pub const GOES: u32 = 9;
    /// How many times the note's frequency it goes, if it keeps to that.
    pub const RATIO: u32 = 10;
}
pub const fn lfo(n: usize) -> u32 {
    700 + 20 * n as u32
}
/// Begun by each note, or one for all of them, or begun by each and over after
/// one turn.
pub const RUNS: [&str; 3] = ["Each note", "Together", "Once"];
pub const GOES: [&str; 2] = ["Both ways", "Up"];
pub const fn macro_at(n: usize) -> u32 {
    800 + n as u32
}

pub const ROUTES: u32 = 1000;
pub const MORE: u32 = 1100;
pub const SLOTS: usize = 32;
/// The graph inside a note: see [`super::graph`].
pub const GRAPH: u32 = 1400;

/// One past the highest number there is.
pub const COUNT: usize = (GRAPH + crate::parts::graph::KNOBS) as usize;

pub const PLAYS: [&str; 3] = ["Poly", "Mono", "Legato"];
pub const QUALITIES: [&str; 3] = ["Eco", "Good", "Best"];
pub const OFF_ON: [&str; 2] = ["Off", "On"];
pub const WIRINGS: [&str; 3] = ["In a row", "Side by side", "One on both"];

/// How strong a level at `x` is.
#[inline]
pub fn strength(x: f32) -> f32 {
    x * x
}

/// All of them, as they rest.
pub fn all() -> &'static [ParamInfo] {
    static ALL: LazyLock<Vec<ParamInfo>> = LazyLock::new(made);
    &ALL
}

/// The one numbered `id`.
pub fn info(id: u32) -> Option<&'static ParamInfo> {
    static AT: LazyLock<Vec<Option<usize>>> = LazyLock::new(|| {
        let mut at = vec![None; COUNT];
        for (k, p) in all().iter().enumerate() {
            at[p.id as usize] = Some(k);
        }
        at
    });
    AT.get(id as usize)?.map(|k| &all()[k])
}

fn line(id: u32, name: impl Into<String>, min: f32, max: f32, rest: f32) -> ParamInfo {
    ParamInfo::new(id, name, min, max, rest)
}
fn step(id: u32, name: impl Into<String>, min: f32, max: f32, rest: f32) -> ParamInfo {
    ParamInfo::stepped(id, name, min, max, rest)
}
fn pick(id: u32, name: impl Into<String>, names: &[&str], rest: f32) -> ParamInfo {
    ParamInfo::choice(id, name, names, rest)
}

fn made() -> Vec<ParamInfo> {
    let mut out = Vec::new();
    let mut add = |section: &str, all: Vec<ParamInfo>| {
        out.extend(all.into_iter().map(|p| p.in_section(section)));
    };
    add(
        "Playing",
        vec![
            line(VOLUME, "Volume", -48.0, 12.0, 0.0),
            pick(QUALITY, "Quality", &QUALITIES, 1.0),
            pick(PLAY, "Play", &PLAYS, 0.0),
            step(MOST_VOICES, "Voices", 1.0, VOICES as f32, 16.0),
            line(GLIDE, "Glide", 0.0, 2.0, 0.0),
            step(BEND, "Bend range", 0.0, 48.0, 2.0),
            step(TRANSPOSE, "Transpose", -36.0, 36.0, 0.0),
            line(TUNE, "Tune", -100.0, 100.0, 0.0),
            line(VIBRATO, "Vibrato", 0.0, 2.0, 0.0),
            line(VIBRATO_RATE, "Vibrato rate", 0.1, 12.0, 5.5).log(),
            line(DRIFT, "Drift", 0.0, 1.0, 0.0),
            line(VELOCITY, "Velocity", 0.0, 1.0, 0.5),
            line(SERIES, "Filter 1 into 2", 0.0, 1.0, 0.0),
        ],
    );
    for n in 0..OSCS {
        add(&format!("Oscillator {}", n + 1), oscillator(n));
    }
    add("Sub", under(SUB, "Sub"));
    add("Noise", under(NOISE, "Noise"));
    for n in 0..FILTERS {
        add(&format!("Filter {}", n + 1), a_filter(n));
    }
    add("Pushes", matrix());
    for n in 0..ENVS {
        // The first is how loud the note is; the others are for whatever they
        // are led to, and fall to nothing.
        let rest = match n {
            0 => [0.0, 0.002, 0.3, 0.9, 1.0, 0.8, 0.12, 0.0, 0.5],
            _ => [0.0, 0.001, 0.4, 0.3, 1.0, 0.0, 0.25, 0.0, 0.6],
        };
        let name = format!("Envelope {}", n + 1);
        add(&name, env_params(envelope(n), &name, rest));
    }
    for n in 0..LFOS {
        add(&format!("LFO {}", n + 1), an_lfo(n));
    }
    let one = |n| line(macro_at(n), format!("Macro {}", n + 1), 0.0, 1.0, 0.0);
    add("Macros", (0..MACROS).map(one).collect());
    out.extend(board::board().params());
    out.extend(rack::params());
    out.extend(super::graph::SHAPE.params());
    out
}

pub(super) fn oscillator(n: usize) -> Vec<ParamInfo> {
    use knob::*;
    const MOST: f32 = super::params::COPIES as f32;
    let name = format!("Oscillator {}", n + 1);
    let called = |what: &str| format!("{name}: {what}");
    let line =
        |what: u32, name: &str, min, max, rest| line(osc(n, what), called(name), min, max, rest);
    let step =
        |what: u32, name: &str, min, max, rest| step(osc(n, what), called(name), min, max, rest);
    let pick =
        |what: u32, name: &str, names: &[&str], rest| pick(osc(n, what), called(name), names, rest);
    let on = if n == 0 { 1.0 } else { 0.0 };
    let ratios = || {
        let each = (0..=32).map(|k| match k {
            0 => (0.0, "½".to_owned()),
            k => (k as f32, k.to_string()),
        });
        each.collect::<Vec<_>>()
    };
    vec![
        pick(ON, "On", &OFF_ON, on),
        pick(MODULE, "Module", &Module::NAMES, 0.0),
        line(LEVEL, "Level", 0.0, 1.0, 0.8),
        line(PAN, "Pan", -1.0, 1.0, 0.0),
        step(COARSE, "Semitones", -48.0, 48.0, 0.0),
        line(FINE, "Fine", -100.0, 100.0, 0.0),
        pick(FOLLOWS, "Follows the key", &OFF_ON, 1.0),
        line(PHASE, "Start phase", 0.0, 1.0, 0.0),
        line(CHANCE, "Chance phase", 0.0, 1.0, 1.0),
        line(TO, "Filter balance", 0.0, 1.0, 0.0),
        line(PAST, "Past the filters", 0.0, 1.0, 0.0),
        step(COPIES, "Unison", 1.0, MOST, 1.0),
        line(DETUNE, "Detune", 0.0, 100.0, 18.0),
        pick(APART, "Detune shape", &super::copies::NAMES, 0.0).grouped(super::copies::groups()),
        line(WIDTH, "Width", 0.0, 1.0, 0.7),
        line(BLEND, "Blend", 0.0, 1.0, 0.7),
        line(FAN, "Position spread", 0.0, 1.0, 0.0),
        pick(TABLE, "Table", &tables::names(), tables::FIRST as f32).grouped(tables::groups()),
        line(POSITION, "Position", 0.0, 1.0, 0.0),
        pick(STEPS, "Between frames", &["Smooth", "Steps"], 0.0),
        pick(WARP_A, "Warp", &warps::names(), 0.0).grouped(warps::groups()),
        line(AMOUNT_A, "Warp amount", -1.0, 1.0, 0.0),
        pick(WARP_B, "Second warp", &warps::names(), 0.0).grouped(warps::groups()),
        line(AMOUNT_B, "Second warp amount", -1.0, 1.0, 0.0),
        line(SHAPE, "Shape", 0.0, 1.0, 0.667),
        line(PULSE, "Pulse width", 0.02, 0.98, 0.5),
        line(SYNC, "Sync", 0.0, 1.0, 0.0),
        line(DEPTH_1, "FM depth", 0.0, 1.0, 0.35),
        step(COARSE_1, "FM ratio", 0.0, 32.0, 1.0).named(ratios()),
        line(FINE_1, "FM ratio fine", 0.0, 1.0, 0.0),
        line(DEPTH_2, "Second FM depth", 0.0, 1.0, 0.0),
        step(COARSE_2, "Second FM ratio", 0.0, 32.0, 2.0).named(ratios()),
        line(FINE_2, "Second FM ratio fine", 0.0, 1.0, 0.0),
        line(FEEDBACK, "FM feedback", 0.0, 1.0, 0.0),
        pick(WIRING, "FM wiring", &WIRINGS, 0.0),
        line(BEND, "Bend", 0.0, 1.0, 0.5),
        line(RESONANCE, "Peak", 0.0, 1.0, 0.3),
        pick(FIRST, "Bent wave", &super::bent::NAMES, 0.0),
        pick(SECOND, "Every other wave", &super::bent::OTHERS, 0.0),
        line(PEAK, "Formant", 0.0, 1.0, 0.3),
        line(TILT, "Tilt", 0.0, 1.0, 0.5),
        line(ODD, "Odd and even", -1.0, 1.0, 0.0),
        line(STRETCH, "Stretch", -1.0, 1.0, 0.0),
        line(HEIGHT, "Formant height", 0.0, 1.0, 0.0),
        line(COUNT, "Partials", 1.0, super::harmonics::MOST as f32, 32.0).log(),
        line(COLOUR, "Colour", 0.0, 1.0, 0.5),
        line(SMOOTH, "Focus", 0.0, 1.0, 0.0),
        line(DENSITY, "Density", 0.0, 1.0, 0.5),
        pick(KIND, "Noise kind", &noise::NAMES, 0.0),
        line(DAMPING, "Brightness", 0.0, 1.0, 0.6),
        line(DECAY, "Ring", 0.0, 1.0, 0.6),
        line(BLOW, "Blow", 0.0, 1.0, 0.0),
        line(STIFF, "Stiffness", 0.0, 1.0, 0.0),
        line(PLUCK, "Pluck colour", 0.0, 1.0, 0.7),
        line(PICK, "Pluck place", 0.02, 0.5, 0.2),
        line(PLACE, "Grain position", 0.0, 1.0, 0.3),
        line(STRAY, "Grain spread", 0.0, 1.0, 0.25),
        line(LONG, "Grain length", 0.0, 1.0, 0.6),
        line(SCATTER, "Grain scatter", 0.0, 1.0, 0.25),
        pick(NOTES, "Grain notes", &super::cloud::NAMES, 0.0),
    ]
}

/// The oscillator underneath, and the noise: alike in all but the first few.
fn under(first: u32, name: &str) -> Vec<ParamInfo> {
    let called = |what: &str| format!("{name}: {what}");
    let mut out = vec![pick(first + sub::ON, called("On"), &OFF_ON, 0.0)];
    match first {
        SUB => {
            let octaves = ["−3", "−2", "−1", "0"];
            let named = octaves
                .iter()
                .zip(-3..)
                .map(|(n, v)| (v as f32, n.to_string()));
            let octave = step(first + sub::OCTAVE, called("Octave"), -3.0, 0.0, -1.0);
            out.push(pick(first + sub::WAVE, called("Wave"), &sub::WAVES, 0.0));
            out.push(octave.named(named.collect()));
        }
        _ => {
            out.push(line(first + hiss::COLOUR, called("Colour"), -1.0, 1.0, 0.0));
            out.push(line(first + hiss::WIDTH, called("Width"), 0.0, 1.0, 0.0));
        }
    }
    out.extend([
        line(first + sub::LEVEL, called("Level"), 0.0, 1.0, 0.6),
        line(first + sub::PAN, called("Pan"), -1.0, 1.0, 0.0),
        line(first + sub::TO, called("Filter balance"), 0.0, 1.0, 0.0),
        line(first + sub::PAST, called("Past the filters"), 0.0, 1.0, 0.0),
    ]);
    out
}

fn a_filter(n: usize) -> Vec<ParamInfo> {
    use side::*;
    let name = format!("Filter {}", n + 1);
    let called = |what: &str| format!("{name}: {what}");
    let line =
        |what: u32, name: &str, min, max, rest| line(filter(n, what), called(name), min, max, rest);
    let kinds = pick(filter(n, KIND), called("Kind"), &Kind::names(), 0.0);
    vec![
        kinds.grouped(Kind::groups()),
        line(CUTOFF, "Cutoff", 20.0, 20_000.0, 2_000.0).log(),
        line(RESONANCE, "Resonance", 0.0, 1.0, 0.1),
        line(DRIVE, "Drive", 0.0, 1.0, 0.0),
        line(CHARACTER, "Character", 0.0, 1.0, 0.5),
        line(MIX, "Mix", 0.0, 1.0, 1.0),
        line(KEY_TRACK, "Key tracking", -1.0, 1.0, 0.0),
        line(SPREAD, "Spread", -2.0, 2.0, 0.0),
        line(LEVEL, "Level", -24.0, 12.0, 0.0),
    ]
}

/// What a cell is called.
pub fn cell_name(to: usize, from: usize) -> String {
    let to_name = match to {
        t if t < OSCS => PUSHER_NAMES[t].to_owned(),
        t => format!("Filter {} cutoff", t - OSCS + 1),
    };
    match to == from {
        true => format!("{} feedback", PUSHER_NAMES[from]),
        false => format!("{} → {to_name}", PUSHER_NAMES[from]),
    }
}

fn matrix() -> Vec<ParamInfo> {
    let mut out = Vec::new();
    for to in 0..PUSHED {
        for from in 0..PUSHERS {
            let name = cell_name(to, from);
            out.push(line(cell(to, from), name.clone(), -1.0, 1.0, 0.0));
            if to < OSCS {
                let ways = format!("{name}: pushes");
                out.push(pick(way(to, from), ways, &Way::NAMES, 0.0));
            }
        }
    }
    out
}

fn an_lfo(n: usize) -> Vec<ParamInfo> {
    use turns::{DELAY, DIVISION, FADE, PHASE, RATE, RATIO, SMOOTH, SYNC, WAVE};
    let id = |what: u32| lfo(n) + what;
    let called = |what: &str| format!("LFO {}: {what}", n + 1);
    let ratios = ratio_names();
    let ratios: Vec<&str> = ratios.iter().map(String::as_str).collect();
    vec![
        pick(id(WAVE), called("Wave"), &Wave::NAMES, 1.0),
        line(
            id(RATE),
            called("Rate"),
            0.02,
            FASTEST,
            [2.0, 1.0, 0.3, 5.0][n],
        )
        .log(),
        pick(id(SYNC), called("Sync"), &SYNCS, 0.0),
        pick(id(DIVISION), called("Division"), &round_names(), 5.0),
        pick(id(turns::RUNS), called("Runs"), &RUNS, 0.0),
        line(id(PHASE), called("Phase"), 0.0, 1.0, 0.0),
        line(id(SMOOTH), called("Smooth"), 0.0, 0.5, 0.0),
        line(id(DELAY), called("Delay"), 0.0, 5.0, 0.0),
        line(id(FADE), called("Fade in"), 0.0, 5.0, 0.0),
        pick(id(turns::GOES), called("Goes"), &GOES, 0.0),
        pick(id(RATIO), called("Times the note"), &ratios, ONCE),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_knob_has_its_own_number_and_name() {
        let mut ids: Vec<u32> = all().iter().map(|p| p.id).collect();
        let mut names: Vec<&str> = all().iter().map(|p| p.name.as_str()).collect();
        println!("{} knobs", ids.len());
        let count = ids.len();
        ids.sort_unstable();
        ids.dedup();
        names.sort_unstable();
        names.dedup();
        assert_eq!((ids.len(), names.len()), (count, count));
        assert!(ids.iter().all(|id| (*id as usize) < COUNT));
        assert!(all().iter().all(|p| p.section.is_some()));
        assert!(all()
            .iter()
            .all(|p| p.min < p.max && p.default >= p.min && p.default <= p.max));
    }

    #[test]
    fn what_a_module_has_is_there() {
        for m in Module::ALL {
            let has = knobs_of(m);
            assert!(moving_of(m).iter().all(|k| has.contains(k)), "{m:?}");
            assert!(has.iter().all(|k| info(osc(2, *k)).is_some()), "{m:?}");
            assert!(moving_of(m).len() <= X);
        }
    }
}
