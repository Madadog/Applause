//! **The parameters**: their permanent numbers, what each spans and where it
//! rests.

use std::sync::LazyLock;

use applause_plugin::ParamInfo;

use super::moves::{Dest, Source};
use super::treat::{Kind, KINDS};
use crate::effects::lfo;

/// Parameter ids. **Stable**: a saved project stores them, so never renumber.
/// In blocks, with room in each to grow.
pub mod param {
    pub const MODE: u32 = 0;
    pub const CLOCK: u32 = 1;
    pub const TEMPO: u32 = 2;
    /// What begins a slice: the grid, a hit, or either.
    pub const BEGINS: u32 = 3;
    pub const SEED: u32 = 4;
    /// After how many bars the same chances come again.
    pub const AGAIN: u32 = 5;
    pub const MIX: u32 = 6;
    pub const OUTPUT: u32 = 7;
    /// After how many bars the grid starts over.
    pub const ALIGN: u32 = 8;

    pub const CHOP: u32 = 16;
    pub const FEEL: u32 = 17;
    pub const SWING: u32 = 18;
    pub const SWING_OF: u32 = 19;
    pub const START: u32 = 20;
    pub const HOLD: u32 = 21;
    pub const REVERSE_ALL: u32 = 22;

    pub const DENSITY: u32 = 24;
    /// The same for the steps of a pattern.
    pub const KEPT: u32 = 25;
    pub const AMOUNT: u32 = 26;
    pub const VARY: u32 = 27;

    pub const SMOOTH: u32 = 32;
    pub const FADE_IN: u32 = 33;
    pub const FADE_OUT: u32 = 34;
    pub const CURVE: u32 = 35;
    pub const LENGTH: u32 = 36;

    pub const PITCH: u32 = 40;
    pub const TONE: u32 = 41;
    pub const PAN: u32 = 42;

    /// The first of the weights: [`Kind`](super::super::treat::Kind) `k`'s is
    /// `WEIGHT + k`.
    pub const WEIGHT: u32 = 48;

    pub const REPEATS: u32 = 72;
    pub const PACE: u32 = 73;
    pub const REPEAT_PITCH: u32 = 74;
    pub const REPEAT_FADE: u32 = 75;
    pub const TAPE_CURVE: u32 = 80;
    pub const SPIN: u32 = 81;
    pub const INTERVAL: u32 = 84;
    pub const INTERVALS: u32 = 85;
    pub const GATES: u32 = 88;
    pub const DUTY: u32 = 89;
    pub const BITS: u32 = 92;
    pub const RATE: u32 = 93;
    pub const FILTER: u32 = 96;
    pub const FILTER_FREQ: u32 = 97;
    pub const SWEEP: u32 = 98;
    pub const RESONANCE: u32 = 99;
    pub const COMB_TIME: u32 = 104;
    pub const COMB_FEEDBACK: u32 = 105;
    pub const PAN_WIDTH: u32 = 108;
    pub const REACH: u32 = 112;

    pub const STEPS: u32 = 120;
    pub const STEP: u32 = 121;

    pub const LFO_SHAPE: u32 = 128;
    pub const LFO_SYNC: u32 = 129;
    pub const LFO_RATE: u32 = 130;
    pub const LFO_ROUND: u32 = 131;
    pub const LANE_STEPS: u32 = 136;
    pub const LANE_STEP: u32 = 137;
    pub const LANE_GLIDE: u32 = 138;
    pub const FOLLOWS: u32 = 144;
    pub const FULL: u32 = 145;
    pub const RISE: u32 = 146;
    pub const FALL: u32 = 147;
    /// How loud a hit is that begins a slice.
    pub const HIT: u32 = 148;

    /// The first of the matrix: slot `n` is `MATRIX + n * 3 + …`, its source,
    /// what it moves and how far.
    pub const MATRIX: u32 = 160;
    pub const SLOTS: u32 = 6;

    pub const fn weight(kind: super::Kind) -> u32 {
        WEIGHT + kind as u32
    }
    pub const fn source(n: u32) -> u32 {
        MATRIX + n * 3
    }
    pub const fn dest(n: u32) -> u32 {
        MATRIX + n * 3 + 1
    }
    pub const fn amount(n: u32) -> u32 {
        MATRIX + n * 3 + 2
    }
}

/// How long a step of the pattern or of the lane is: names, and quarter notes.
pub const STEP_LENGTHS: [(&str, f64); 10] = [
    ("1 bar", 4.0),
    ("1/2", 2.0),
    ("1/4", 1.0),
    ("1/8.", 0.75),
    ("1/4T", 2.0 / 3.0),
    ("1/8", 0.5),
    ("1/8T", 1.0 / 3.0),
    ("1/16", 0.25),
    ("1/16T", 1.0 / 6.0),
    ("1/32", 0.125),
];

pub fn step_beats(v: f32) -> f64 {
    STEP_LENGTHS[(v.max(0.0) as usize).min(STEP_LENGTHS.len() - 1)].1
}

/// Bars after which the grid starts over, and after which chance does.
pub const ALIGNS: [i64; 3] = [1, 2, 4];
pub const AGAINS: [i64; 5] = [0, 1, 2, 4, 8];

/// The most a chop can be: 1/128.
pub const CHOPS: f32 = 7.0;

pub fn infos() -> &'static [ParamInfo] {
    static INFOS: LazyLock<Vec<ParamInfo>> = LazyLock::new(make);
    &INFOS
}

fn make() -> Vec<ParamInfo> {
    use param as p;
    let mut out = Vec::new();
    let mut section = "";
    let mut add = |head: &'static str, info: ParamInfo| {
        if !head.is_empty() {
            section = head;
        }
        out.push(info.in_section(section));
    };
    let num = |id: u32, name: &str, min: f32, max: f32, rest: f32| {
        ParamInfo::new(id, name, min, max, rest)
    };
    let list =
        |id: u32, name: &str, names: &[&str], rest: f32| ParamInfo::choice(id, name, names, rest);
    let switch = |id: u32, name: &str| ParamInfo::choice(id, name, &["Off", "On"], 0.0);
    let whole = ParamInfo::stepped;
    let steps = STEP_LENGTHS.map(|(name, _)| name);

    add("Slices", list(p::MODE, "mode", &["Chance", "Pattern"], 0.0));
    add("", num(p::CHOP, "chop", 0.0, CHOPS, 3.0));
    let feels = ["Straight", "Triplets", "Dotted", "All"];
    add("", list(p::FEEL, "feel", &feels, 0.0));
    let aligns = ["1 bar", "2 bars", "4 bars"];
    add("", list(p::ALIGN, "starts over every", &aligns, 0.0));
    add("", num(p::SWING, "swing", 0.0, 1.0, 0.0));
    add("", list(p::SWING_OF, "swing of", &["1/16", "1/8"], 0.0));
    add("", num(p::START, "start", 0.0, 1.0, 0.0));
    add("", switch(p::HOLD, "hold"));
    add("", switch(p::REVERSE_ALL, "reverse all"));
    let begins = ["The grid", "A hit", "Either"];
    add("", list(p::BEGINS, "a slice begins on", &begins, 0.0));
    add("", num(p::HIT, "hit dB", -60.0, 0.0, -24.0));
    let clocks = ["The song", "Itself"];
    add("", list(p::CLOCK, "keeps time with", &clocks, 0.0));
    add("", num(p::TEMPO, "own tempo", 30.0, 300.0, 120.0));

    add("Chance", num(p::DENSITY, "how many", 0.0, 1.0, 0.5));
    add("", num(p::KEPT, "steps kept", 0.0, 1.0, 1.0));
    add("", num(p::AMOUNT, "amount", 0.0, 1.0, 0.6));
    add("", num(p::VARY, "vary", 0.0, 1.0, 0.4));
    add("", whole(p::SEED, "seed", 0.0, 999.0, 1.0));
    let again = ["never", "1 bar", "2 bars", "4 bars", "8 bars"];
    add("", list(p::AGAIN, "chance comes round", &again, 0.0));
    for kind in Kind::ALL.into_iter().skip(1) {
        let rest = match kind {
            Kind::Reverse | Kind::Repeat => 1.0,
            Kind::Shuffle => 0.5,
            _ => 0.0,
        };
        let name = kind.name().to_lowercase();
        add("", num(p::weight(kind), &name, 0.0, 1.0, rest));
    }

    add("Pattern", whole(p::STEPS, "steps", 1.0, 32.0, 16.0));
    add("", list(p::STEP, "step length", &steps, 7.0));

    let smooth = num(p::SMOOTH, "smooth ms", 0.0, 20.0, 3.0);
    add("Each slice", smooth);
    add("", num(p::FADE_IN, "fade in", 0.0, 1.0, 0.0));
    add("", num(p::FADE_OUT, "fade out", 0.0, 1.0, 0.0));
    add("", num(p::CURVE, "curve", -1.0, 1.0, 0.0));
    add("", num(p::LENGTH, "length", 0.05, 1.0, 1.0));
    add("", num(p::PITCH, "pitch", -24.0, 24.0, 0.0));
    add("", num(p::TONE, "tone", -1.0, 1.0, 0.0));
    add("", num(p::PAN, "pan", -1.0, 1.0, 0.0));

    add("Repeat", whole(p::REPEATS, "repeats", 2.0, 32.0, 8.0));
    add("", num(p::PACE, "pace", -1.0, 1.0, 0.0));
    let each = num(p::REPEAT_PITCH, "pitch each time", -12.0, 12.0, 0.0);
    add("", each);
    let fade = num(p::REPEAT_FADE, "fade each time dB", 0.0, 12.0, 0.0);
    add("", fade);
    add("Tape", num(p::TAPE_CURVE, "tape curve", -1.0, 1.0, 0.0));
    add("", num(p::SPIN, "spin speed", 1.0, 8.0, 4.0));
    let range = num(p::INTERVAL, "pitch range", 1.0, 24.0, 12.0);
    add("Pitch jump", range);
    let intervals = ["Any", "Semitones", "Fourths and fifths", "Octaves"];
    add("", list(p::INTERVALS, "intervals", &intervals, 2.0));
    add("Shuffle", whole(p::REACH, "slices back", 1.0, 8.0, 4.0));
    add("Gate", whole(p::GATES, "gates", 2.0, 32.0, 8.0));
    add("", num(p::DUTY, "open", 0.05, 0.95, 0.5));
    add("Crush", num(p::BITS, "bits", 2.0, 16.0, 6.0));
    let rate = num(p::RATE, "sample rate Hz", 400.0, 24_000.0, 4_000.0);
    add("", rate.log());
    let types = ["Low pass", "High pass", "Band pass"];
    add("Filter", list(p::FILTER, "filter", &types, 0.0));
    let top = num(p::FILTER_FREQ, "filter Hz", 40.0, 16_000.0, 8_000.0);
    add("", top.log());
    add("", num(p::SWEEP, "sweep octaves", 0.0, 8.0, 5.0));
    add("", num(p::RESONANCE, "resonance", 0.0, 1.0, 0.4));
    let comb = num(p::COMB_TIME, "comb ms", 0.5, 50.0, 6.0);
    add("Comb", comb.log());
    add("", num(p::COMB_FEEDBACK, "comb feedback", 0.0, 0.95, 0.8));
    add("Pan", num(p::PAN_WIDTH, "how far", 0.0, 1.0, 0.8));

    let shapes = lfo::Shape::NAMES;
    add("LFO", list(p::LFO_SHAPE, "LFO shape", &shapes, 0.0));
    let sync = list(p::LFO_SYNC, "LFO sync", &["Off", "On"], 1.0);
    add("", sync);
    add("", num(p::LFO_RATE, "LFO rate Hz", 0.02, 20.0, 1.0).log());
    let rounds = lfo::round_names();
    add("", list(p::LFO_ROUND, "LFO length", &rounds, 8.0));
    add("Lane", whole(p::LANE_STEPS, "lane steps", 1.0, 32.0, 16.0));
    add("", list(p::LANE_STEP, "lane step length", &steps, 7.0));
    add("", num(p::LANE_GLIDE, "lane glide", 0.0, 1.0, 0.0));
    let from = ["The sound", "The side-chain"];
    add("Follower", list(p::FOLLOWS, "follows", &from, 0.0));
    add("", num(p::FULL, "full at dB", -48.0, 0.0, -12.0));
    add("", num(p::RISE, "rise ms", 0.1, 200.0, 3.0).log());
    add("", num(p::FALL, "fall ms", 5.0, 2_000.0, 120.0).log());

    let (sources, dests) = (Source::NAMES, Dest::ALL.map(Dest::name));
    for n in 0..p::SLOTS {
        let name = |what: &str| format!("move {} {what}", n + 1);
        let head = if n == 0 { "What moves what" } else { "" };
        add(head, list(p::source(n), &name("from"), &sources, 0.0));
        add("", list(p::dest(n), &name("to"), &dests, 0.0));
        add("", num(p::amount(n), &name("amount"), -1.0, 1.0, 0.0));
    }
    add("Output", num(p::MIX, "mix", 0.0, 1.0, 1.0));
    add("", num(p::OUTPUT, "output dB", -24.0, 24.0, 0.0));
    debug_assert!(KINDS as u32 <= p::REPEATS - p::WEIGHT);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_number_is_somebodys_once() {
        let mut ids: Vec<u32> = infos().iter().map(|p| p.id).collect();
        let count = ids.len();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), count);
        assert!(ids.contains(&param::MIX) && ids.contains(&param::OUTPUT));
        for p in infos() {
            assert!((p.min..=p.max).contains(&p.default), "{}", p.name);
        }
    }
}
