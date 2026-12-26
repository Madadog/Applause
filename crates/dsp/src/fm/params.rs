//! **The knobs**, by number. A number is saved in projects and never changes
//! its meaning. They are in groups with room after each:
//!
//! | | |
//! |---|---|
//! | 0 – 19 | how it is played, and the whole of it |
//! | 20 – 48 | the filter and the two envelopes that are not an operator's |
//! | 50 – 76 | three LFOs, ten apart |
//! | 80 – 83 | the macros |
//! | 100 – 419 | eight operators, forty apart: [`op`] |
//! | 500 – 563 | the matrix: [`cell`] |
//! | 600 – 647 | sixteen slots of three: see [`crate::parts::routes`] |

use std::sync::LazyLock;

use applause_plugin::ParamInfo;

use super::board;
use super::kernel::Mode;
use crate::effects::lfo::{round_names, Shape as Round};
use crate::parts::tables;
use crate::synth::filter::Kind;

/// How many operators there are.
pub const OPS: usize = 8;
/// How many copies of a note there can be.
pub const UNISON: usize = 8;
pub const VOICES: usize = 16;

/// In dB.
pub const VOLUME: u32 = 0;
/// How many times the sample rate it works at: see [`QUALITIES`].
pub const QUALITY: u32 = 1;
pub const PLAY: u32 = 2;
pub const MOST_VOICES: u32 = 3;
pub const GLIDE: u32 = 4;
/// In semitones.
pub const BEND: u32 = 5;
pub const COPIES: u32 = 6;
/// How far apart the outermost copies are from the note, in hundredths of a
/// semitone.
pub const DETUNE: u32 = 7;
pub const SPREAD: u32 = 8;
/// The key at which an operator's key scaling does nothing.
pub const KEY_CENTRE: u32 = 9;
/// What every amount in the matrix is multiplied by.
pub const DEPTH: u32 = 10;
/// In semitones.
pub const TRANSPOSE: u32 = 11;
/// How far the first LFO moves the pitch, in semitones.
pub const VIBRATO: u32 = 12;

pub const FILTER: u32 = 20;
pub const CUTOFF: u32 = 21;
pub const RESONANCE: u32 = 22;
pub const DRIVE: u32 = 23;
pub const KEY_TRACK: u32 = 24;
/// How far the filter's envelope opens it, in octaves.
pub const FILTER_ENV: u32 = 25;

/// The filter's envelope, and the free one: nine each, as [`env`] has them.
pub const FILTER_ENVELOPE: u32 = 30;
pub const FREE_ENVELOPE: u32 = 40;

/// What an LFO has, after [`lfo`].
pub mod lfo {
    pub const RATE: u32 = 0;
    pub const SHAPE: u32 = 1;
    pub const SYNC: u32 = 2;
    pub const DIVISION: u32 = 3;
    pub const FADE: u32 = 4;
    pub const TOGETHER: u32 = 5;
}
/// The first knob of LFO `n`, from 0.
pub const fn lfo(n: usize) -> u32 {
    50 + 10 * n as u32
}
pub const LFOS: usize = 3;

pub const fn macro_at(n: usize) -> u32 {
    80 + n as u32
}
pub const MACROS: usize = 4;

/// What an operator has, for [`op`].
pub mod knob {
    pub const ON: u32 = 0;
    /// Whether it follows the key or stays where it is.
    pub const FIXED: u32 = 1;
    /// How many times the note: a half at 0, and then as it says.
    pub const COARSE: u32 = 2;
    /// And how much of one more.
    pub const FINE: u32 = 3;
    /// In hundredths of a semitone.
    pub const DETUNE: u32 = 4;
    /// Where it stays, in Hz.
    pub const HZ: u32 = 5;
    /// How strong it is, for those it modulates and for the ear. What it says
    /// is squared, so half way up is a quarter: 12 dB down.
    pub const LEVEL: u32 = 6;
    /// How much of that is heard, likewise.
    pub const OUTPUT: u32 = 7;
    pub const PAN: u32 = 8;
    /// Where in its cycle a note begins, in turns.
    pub const PHASE: u32 = 9;
    /// Or anywhere at all.
    pub const FREE: u32 = 10;
    /// How much softer a soft note is; under nothing, a hard one.
    pub const VELOCITY: u32 = 11;
    /// How much louder or softer an octave below the centre is, and one above,
    /// in dB.
    pub const KEY_BELOW: u32 = 12;
    pub const KEY_ABOVE: u32 = 13;
    /// How much quicker its envelope is an octave up: at 1, twice as quick.
    pub const KEY_TIME: u32 = 14;
    /// Which of [`crate::parts::tables`].
    pub const WAVE: u32 = 15;
    /// How far through it.
    pub const PLACE: u32 = 16;
    /// How far its own envelope takes it through, and the first LFO.
    pub const PLACE_ENV: u32 = 17;
    pub const PLACE_LFO: u32 = 18;
    /// What the others do to it: see [`super::Mode`].
    pub const MODE: u32 = 19;
    /// Nine, as [`super::env`] has them.
    pub const ENVELOPE: u32 = 20;
    pub const COUNT: u32 = 29;
}

/// Knob `what` of operator `n`, from 0.
pub const fn op(n: usize, what: u32) -> u32 {
    100 + 40 * n as u32 + what
}

/// What an envelope has, after its first knob.
pub mod env {
    pub const DELAY: u32 = 0;
    pub const ATTACK: u32 = 1;
    pub const DECAY: u32 = 2;
    pub const MIDDLE: u32 = 3;
    pub const FALL: u32 = 4;
    pub const SUSTAIN: u32 = 5;
    pub const RELEASE: u32 = 6;
    pub const RISES: u32 = 7;
    pub const FALLS: u32 = 8;
    pub const COUNT: u32 = 9;
}

/// How far operator `from` moves operator `to`, both from 0; itself is its
/// feedback.
pub const fn cell(to: usize, from: usize) -> u32 {
    500 + 8 * to as u32 + from as u32
}

pub const ROUTES: u32 = 600;
pub const SLOTS: usize = 16;

/// One past the highest number there is.
pub const COUNT: usize = ROUTES as usize + 3 * SLOTS;

pub const PLAYS: [&str; 3] = ["Poly", "Mono", "Legato"];
pub const QUALITIES: [&str; 3] = ["Eco", "Good", "Best"];

/// An operator's ratio, from its two knobs.
pub fn ratio(coarse: f32, fine: f32) -> f32 {
    match coarse < 0.5 {
        true => 0.5 + 0.5 * fine,
        false => coarse + fine,
    }
}

/// The two knobs for a ratio.
pub fn coarse_and_fine(ratio: f32) -> (f32, f32) {
    match ratio < 1.0 {
        true => (0.0, (ratio - 0.5).max(0.0) * 2.0),
        false => (ratio.floor(), ratio.fract()),
    }
}

/// How strong a level or an output at `x` is.
#[inline]
pub fn strength(x: f32) -> f32 {
    x * x
}

/// How far, in turns, an amount in the matrix pushes a phase.
#[inline]
pub fn index(amount: f32) -> f32 {
    MOST_TURNS * amount * amount.abs()
}
/// The most it can be: four times pi, in radians.
pub const MOST_TURNS: f32 = 2.0;

/// All of them, as they rest.
pub fn all() -> &'static [ParamInfo] {
    static ALL: LazyLock<Vec<ParamInfo>> = LazyLock::new(made);
    &ALL
}

fn made() -> Vec<ParamInfo> {
    let mut out = Vec::new();
    let mut add = |section: &str, all: Vec<ParamInfo>| {
        out.extend(all.into_iter().map(|p| p.in_section(section)));
    };
    let line = |id, name: &str, min, max, rest| ParamInfo::new(id, name, min, max, rest);
    let step = |id, name: &str, min, max, rest| ParamInfo::stepped(id, name, min, max, rest);
    let pick = |id, name: &str, names: &[&str], rest| ParamInfo::choice(id, name, names, rest);
    let mut kinds = vec!["Off"];
    kinds.extend(Kind::NAMES);
    add(
        "Playing",
        vec![
            line(VOLUME, "Volume", -48.0, 12.0, 0.0),
            pick(QUALITY, "Quality", &QUALITIES, 1.0),
            pick(PLAY, "Play", &PLAYS, 0.0),
            step(MOST_VOICES, "Voices", 1.0, VOICES as f32, 16.0),
            line(GLIDE, "Glide", 0.0, 2.0, 0.0),
            step(BEND, "Bend range", 0.0, 24.0, 2.0),
            step(COPIES, "Unison", 1.0, UNISON as f32, 1.0),
            line(DETUNE, "Detune", 0.0, 100.0, 12.0),
            line(SPREAD, "Spread", 0.0, 1.0, 0.6),
            step(KEY_CENTRE, "Key centre", 0.0, 127.0, 60.0),
            line(DEPTH, "Modulation depth", 0.0, 2.0, 1.0),
            step(TRANSPOSE, "Transpose", -36.0, 36.0, 0.0),
            line(VIBRATO, "Vibrato", 0.0, 2.0, 0.0),
        ],
    );
    add(
        "Filter",
        vec![
            pick(FILTER, "Filter", &kinds, 0.0),
            line(CUTOFF, "Cutoff", 20.0, 20_000.0, 4_000.0).log(),
            line(RESONANCE, "Resonance", 0.5, 18.0, 0.8).log(),
            line(DRIVE, "Drive", 0.0, 1.0, 0.0),
            line(KEY_TRACK, "Key tracking", 0.0, 1.0, 0.0),
            line(FILTER_ENV, "Filter envelope amount", -8.0, 8.0, 0.0),
        ],
    );
    let rest = [0.0, 0.001, 0.5, 0.5, 1.5, 0.0, 0.3, 0.0, 0.6];
    for (first, name) in [
        (FILTER_ENVELOPE, "Filter envelope"),
        (FREE_ENVELOPE, "Free envelope"),
    ] {
        add(name, envelope(first, name, rest));
    }
    for n in 0..LFOS {
        let name = format!("LFO {}", n + 1);
        let called = |what: &str| format!("{name}: {what}");
        let id = |what: u32| lfo(n) + what;
        let rate = [5.0, 1.0, 0.3][n];
        let all = vec![
            ParamInfo::new(id(lfo::RATE), called("Rate"), 0.02, 40.0, rate).log(),
            ParamInfo::choice(id(lfo::SHAPE), called("Shape"), &Round::NAMES, 0.0),
            ParamInfo::choice(id(lfo::SYNC), called("Sync"), &OFF_ON, 0.0),
            ParamInfo::choice(id(lfo::DIVISION), called("Division"), &round_names(), 5.0),
            ParamInfo::new(id(lfo::FADE), called("Fade in"), 0.0, 5.0, 0.0),
            ParamInfo::choice(id(lfo::TOGETHER), called("Runs"), &RUNS, 0.0),
        ];
        add(&name, all);
    }
    let one = |n| ParamInfo::new(macro_at(n), format!("Macro {}", n + 1), 0.0, 1.0, 0.0);
    add("Macros", (0..MACROS).map(one).collect());
    for n in 0..OPS {
        add(&format!("Operator {}", n + 1), operator(n));
    }
    let cells = (0..OPS * OPS).map(|k| {
        let (to, from) = (k / OPS, k % OPS);
        let name = match to == from {
            true => format!("{} feedback", to + 1),
            false => format!("{} → {}", from + 1, to + 1),
        };
        // One pushes another, so that it is FM from the start.
        let rest = if (to, from) == (0, 1) { 0.4 } else { 0.0 };
        ParamInfo::new(cell(to, from), name, -1.0, 1.0, rest)
    });
    add("Matrix", cells.collect());
    out.extend(board().params());
    out
}

fn envelope(first: u32, name: &str, rest: [f32; env::COUNT as usize]) -> Vec<ParamInfo> {
    let line = |what: u32, called: &str, min, max| {
        let name = format!("{name}: {called}");
        ParamInfo::new(first + what, name, min, max, rest[what as usize])
    };
    vec![
        line(env::DELAY, "Delay", 0.0, 5.0),
        line(env::ATTACK, "Attack", 0.0001, 10.0).log(),
        line(env::DECAY, "Decay", 0.001, 20.0).log(),
        line(env::MIDDLE, "Middle", 0.0, 1.0),
        line(env::FALL, "Second decay", 0.001, 30.0).log(),
        line(env::SUSTAIN, "Sustain", 0.0, 1.0),
        line(env::RELEASE, "Release", 0.001, 20.0).log(),
        line(env::RISES, "Attack curve", -1.0, 1.0),
        line(env::FALLS, "Decay curve", -1.0, 1.0),
    ]
}

fn operator(n: usize) -> Vec<ParamInfo> {
    let name = format!("Operator {}", n + 1);
    let called = |what: &str| format!("{name}: {what}");
    let line = |what: u32, name: &str, min, max, rest| {
        ParamInfo::new(op(n, what), called(name), min, max, rest)
    };
    let pick = |what: u32, name: &str, names: &[&str], rest| {
        ParamInfo::choice(op(n, what), called(name), names, rest)
    };
    let ratios = (0..=32).map(|k| match k {
        0 => (0.0, "½".to_owned()),
        k => (k as f32, k.to_string()),
    });
    let coarse = ParamInfo::stepped(op(n, knob::COARSE), called("Coarse"), 0.0, 32.0, 1.0);
    let heard = if n == 0 { 0.8 } else { 0.0 };
    let mut out = vec![
        pick(knob::ON, "On", &OFF_ON, 1.0),
        pick(knob::FIXED, "Tuned by", &["Ratio", "Hz"], 0.0),
        coarse.named(ratios.collect()),
        line(knob::FINE, "Fine", 0.0, 1.0, 0.0),
        line(knob::DETUNE, "Detune", -100.0, 100.0, 0.0),
        line(knob::HZ, "Frequency", 0.1, 12_000.0, 440.0).log(),
        line(knob::LEVEL, "Level", 0.0, 1.0, 1.0),
        line(knob::OUTPUT, "Output", 0.0, 1.0, heard),
        line(knob::PAN, "Pan", -1.0, 1.0, 0.0),
        line(knob::PHASE, "Start phase", 0.0, 1.0, 0.0),
        pick(knob::FREE, "Free running", &OFF_ON, 0.0),
        line(knob::VELOCITY, "Velocity", -1.0, 1.0, 0.3),
        line(knob::KEY_BELOW, "Level per octave below", -18.0, 18.0, 0.0),
        line(knob::KEY_ABOVE, "Level per octave above", -18.0, 18.0, 0.0),
        line(knob::KEY_TIME, "Quicker per octave", 0.0, 1.0, 0.0),
        pick(knob::WAVE, "Wave", &tables::names(), 0.0).grouped(tables::groups()),
        line(knob::PLACE, "Position", 0.0, 1.0, 0.0),
        line(knob::PLACE_ENV, "Position from envelope", -1.0, 1.0, 0.0),
        line(knob::PLACE_LFO, "Position from LFO 1", -1.0, 1.0, 0.0),
        pick(knob::MODE, "Modulated in", &Mode::NAMES, 0.0),
    ];
    let rest = [0.0, 0.001, 0.4, 0.8, 1.5, 0.7, 0.25, 0.0, 0.6];
    out.extend(envelope(op(n, knob::ENVELOPE), &name, rest));
    out
}

const OFF_ON: [&str; 2] = ["Off", "On"];
const RUNS: [&str; 2] = ["Each note", "Together"];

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
        assert_eq!(knob::ENVELOPE + env::COUNT, knob::COUNT);
    }

    #[test]
    fn a_ratio_is_two_knobs_and_back() {
        for r in [0.5, 0.75, 1.0, 1.41, 2.0, 3.5, 14.0, 32.9] {
            let (coarse, fine) = coarse_and_fine(r);
            assert!((ratio(coarse, fine) - r).abs() < 1e-5, "{r}");
        }
    }
}
