//! **The knobs**, by number. A number is saved in projects and never changes
//! its meaning; what is new is added at the end.
//!
//! The first eighteen are what the synth had when it was one oscillator and one
//! filter. Every knob after them rests where it does nothing, so a project
//! from then is played by the code from then (see [`super::plain`]).

use applause_plugin::ParamInfo;

use super::arp;
use super::filter::Kind;
use super::graph;
use super::matrix::{Dest, Source};
use crate::effects::lfo::{round_names, Shape as Round};
use crate::parts::pace::{ratio_names, FASTEST, ONCE};
pub use crate::parts::pace::{NOTE, SONG};

pub const WAVE: u32 = 0;
pub const ATTACK: u32 = 1;
pub const DECAY: u32 = 2;
pub const SUSTAIN: u32 = 3;
pub const RELEASE: u32 = 4;
pub const CUTOFF: u32 = 5;
pub const LEVEL: u32 = 6;
/// The filter's Q.
pub const RESONANCE: u32 = 7;
/// How far the filter's envelope opens it, in octaves.
pub const ENV_AMOUNT: u32 = 8;
pub const FENV_ATTACK: u32 = 9;
pub const FENV_DECAY: u32 = 10;
pub const FENV_SUSTAIN: u32 = 11;
pub const FENV_RELEASE: u32 = 12;
/// How far the hardest note opens it, in octaves.
pub const VEL_FILTER: u32 = 13;
/// How wide the pulse is, as a share of the turn.
pub const PWM: u32 = 14;
pub const LFO_RATE: u32 = 15;
/// How far the first LFO moves the pitch, in semitones.
pub const LFO_PITCH: u32 = 16;
/// And the filter, in octaves.
pub const LFO_CUTOFF: u32 = 17;
/// The last of those that were always there.
pub(super) const LAST_OLD: u32 = LFO_CUTOFF;

/// How far from the wave chosen to the next one on the line.
pub const MORPH: u32 = 18;
pub const OCTAVE: u32 = 19;
pub const SEMI: u32 = 20;
/// In hundredths of a semitone.
pub const FINE: u32 = 21;
pub const OSC_LEVEL: u32 = 22;
pub const WAVE_2: u32 = 23;
pub const MORPH_2: u32 = 24;
pub const PWM_2: u32 = 25;
pub const OCTAVE_2: u32 = 26;
pub const SEMI_2: u32 = 27;
pub const FINE_2: u32 = 28;
pub const OSC_LEVEL_2: u32 = 29;
pub const SUB_LEVEL: u32 = 30;
pub const SUB_WAVE: u32 = 31;
pub const SUB_OCTAVE: u32 = 32;
pub const NOISE: u32 = 33;
/// From dark, −1, to bright.
pub const NOISE_COLOUR: u32 = 34;
/// The second oscillator begins again whenever the first does.
pub const SYNC: u32 = 35;
/// How far the second oscillator pushes the first about.
pub const CROSS: u32 = 36;
/// The two multiplied.
pub const RING: u32 = 37;
pub const UNISON: u32 = 38;
/// How far apart the outermost copies are from the note, in hundredths.
pub const DETUNE: u32 = 39;
pub const SPREAD: u32 = 40;
pub const FILTER: u32 = 41;
pub const DRIVE: u32 = 42;
/// How far the filter follows the key: at 1, an octave an octave.
pub const KEY_TRACK: u32 = 43;
pub const CURVE: u32 = 44;
pub const FENV_CURVE: u32 = 45;
/// The third envelope, which moves whatever it is told to.
pub const MENV_ATTACK: u32 = 46;
pub const MENV_DECAY: u32 = 47;
pub const MENV_SUSTAIN: u32 = 48;
pub const MENV_RELEASE: u32 = 49;
pub const MENV_CURVE: u32 = 50;
pub const LFO_SHAPE: u32 = 51;
pub const LFO_SYNC: u32 = 52;
pub const LFO_DIVISION: u32 = 53;
/// How long after a note begins the LFO is all there, in seconds.
pub const LFO_FADE: u32 = 54;
/// Each note has its own, or all of them one.
pub const LFO_TOGETHER: u32 = 55;
pub const LFO_2_RATE: u32 = 56;
pub const LFO_2_SHAPE: u32 = 57;
pub const LFO_2_SYNC: u32 = 58;
pub const LFO_2_DIVISION: u32 = 59;
pub const LFO_2_FADE: u32 = 60;
pub const LFO_2_TOGETHER: u32 = 61;
pub const GLIDE: u32 = 62;
pub const PLAY: u32 = 63;
pub const VOICES: u32 = 64;
/// How far the bend wheel goes, in semitones.
pub const BEND: u32 = 65;
pub const DRIFT: u32 = 66;
pub const CHORUS: u32 = 67;
/// How much softer a soft note is.
pub const VELOCITY: u32 = 68;

/// How many things can be moved by something at once.
pub const SLOTS: u32 = 16;
/// The first eight, and the eight there have been since.
const FIRST_SLOT: u32 = 69;
const FIRST_LATER: u32 = 103;
const fn slot(n: u32) -> u32 {
    match n < 8 {
        true => FIRST_SLOT + 3 * n,
        false => FIRST_LATER + 3 * (n - 8),
    }
}
/// What moves the thing in slot `n`.
pub const fn source(n: u32) -> u32 {
    slot(n)
}
/// What slot `n` moves.
pub const fn dest(n: u32) -> u32 {
    slot(n) + 1
}
/// How far, from −1 to 1: see [`Dest::reach`](super::matrix::Dest::reach).
pub const fn amount(n: u32) -> u32 {
    slot(n) + 2
}

/// How many copies the second oscillator has. At 0, where it rests, it is as
/// the first is, detune and spread and all, which is all it once could be.
pub const UNISON_2: u32 = 93;
pub const DETUNE_2: u32 = 94;
pub const SPREAD_2: u32 = 95;
/// What is under this is taken out after the filter. At its lowest, nothing is.
pub const LOW_CUT: u32 = 96;
/// How far the second oscillator moves the filter, as fast as it goes itself.
pub const FILTER_FM: u32 = 97;
/// How far to the left and the right one note after another is.
pub const WIDTH: u32 = 98;
/// Playing by itself ([`super::arp`]): in what order, how often, over how many
/// octaves, and how much of the time to the next one a note is held.
pub const ARP_ORDER: u32 = 99;
pub const ARP_RATE: u32 = 100;
pub const ARP_OCTAVES: u32 = 101;
pub const ARP_LENGTH: u32 = 102;

/// How many times as fast as the note an LFO goes that keeps to it.
pub const LFO_RATIO: u32 = FIRST_LATER + 3 * (SLOTS - 8);
pub const LFO_2_RATIO: u32 = LFO_RATIO + 1;
/// How often a second one goes round that is a tone of its own.
pub const LFO_HZ: u32 = LFO_2_RATIO + 1;
pub const LFO_2_HZ: u32 = LFO_HZ + 1;

/// The graph ([`super::graph`]): what each effect in it is, its three knobs and
/// how much of it there is.
const FIRST_FX: u32 = LFO_2_HZ + 1;
const FX_KNOBS: u32 = 5;
pub const fn fx_kind(n: usize) -> u32 {
    FIRST_FX + FX_KNOBS * n as u32
}
/// Knob `k` of effect `n`: its own three, and the fourth is its mix.
pub const fn fx_knob(n: usize, k: usize) -> u32 {
    fx_kind(n) + 1 + k as u32
}
/// And its wires: from where, to where, and how much, from −1 to 1.
const FIRST_WIRE: u32 = fx_kind(graph::FX);
pub const fn wire_from(n: usize) -> u32 {
    FIRST_WIRE + 3 * n as u32
}
pub const fn wire_to(n: usize) -> u32 {
    wire_from(n) + 1
}
pub const fn wire_level(n: usize) -> u32 {
    wire_from(n) + 2
}
/// All of the graph's.
pub fn graph_ids() -> std::ops::Range<u32> {
    FIRST_FX..wire_from(graph::WIRES)
}

pub const COUNT: usize = wire_from(graph::WIRES) as usize;

/// What an LFO keeps to: its rate, the song, the note, or a rate that is a tone.
/// The rate has a knob for each of the two, for a controller that is bound to the
/// first has the whole of its way for what is slow.
pub const LFO_SYNCS: [&str; 4] = ["Free", "Song", "Note", "Tone"];
pub const TONE: f32 = 3.0;

/// The waves, as [`WAVE`] numbers them.
pub const WAVES: [&str; 5] = ["Sine", "Saw", "Square", "Triangle", "Pulse"];
/// Where on the line from sine to pulse each of them is.
pub const PLACES: [f32; 5] = [0.0, 2.0, 3.0, 1.0, 4.0];

/// Where a wave is on the line, and the other way about: which wave, and how
/// far past it.
pub fn place(wave: f32, morph: f32) -> f32 {
    (PLACES[(wave.max(0.0).round() as usize).min(4)] + morph.clamp(0.0, 1.0)).min(4.0)
}
pub fn wave_at(place: f32) -> (f32, f32) {
    let whole = place.clamp(0.0, 4.0).floor();
    let wave = PLACES.iter().position(|p| *p == whole).unwrap_or(0);
    (wave as f32, place.clamp(0.0, 4.0) - whole)
}

pub const SUB_WAVES: [&str; 3] = ["Sine", "Triangle", "Square"];
pub const PLAYS: [&str; 4] = ["Poly", "Mono", "Legato", "Arp"];
/// What [`UNISON_2`] can be.
pub const COPIES_2: [&str; 9] = ["as osc 1", "1", "2", "3", "4", "5", "6", "7", "8"];

/// How long the release of a new one is, in seconds; and of one that is told
/// nothing, which is what a project from before says of it.
pub const FRESH_RELEASE: f32 = 0.05;
pub(super) const OLD_RELEASE: f32 = 0.25;

/// What every knob is, under the headings the plain editor has them.
pub(super) fn infos(now: impl Fn(u32) -> f32) -> Vec<ParamInfo> {
    let ratios = ratio_names();
    let ratios: Vec<&str> = ratios.iter().map(String::as_str).collect();
    let mut out: Vec<ParamInfo> = Vec::with_capacity(COUNT);
    let mut add = |section: &str, all: Vec<ParamInfo>| {
        out.extend(all.into_iter().map(|mut p| {
            p.value = now(p.id);
            p.in_section(section)
        }));
    };
    let line = |id, name: &str, min, max, rest| ParamInfo::new(id, name, min, max, rest);
    let long = |id, name: &str, max, rest| ParamInfo::new(id, name, 0.001, max, rest).log();
    let step = |id, name: &str, min, max, rest| ParamInfo::stepped(id, name, min, max, rest);
    let pick = |id, name: &str, names: &[&str], rest| ParamInfo::choice(id, name, names, rest);
    let switch = |id, name: &str| ParamInfo::choice(id, name, &["Off", "On"], 0.0);
    add(
        "Oscillator 1",
        vec![
            pick(WAVE, "wave", &WAVES, 1.0),
            line(MORPH, "morph", 0.0, 1.0, 0.0),
            line(PWM, "pulse width", 0.05, 0.95, 0.5),
            step(OCTAVE, "octave", -3.0, 3.0, 0.0),
            step(SEMI, "semitones", -12.0, 12.0, 0.0),
            line(FINE, "fine", -100.0, 100.0, 0.0),
            line(OSC_LEVEL, "osc 1 level", 0.0, 1.0, 1.0),
            step(UNISON, "unison", 1.0, super::UNISON as f32, 1.0),
            line(DETUNE, "detune", 0.0, 100.0, 15.0),
            line(SPREAD, "spread", 0.0, 1.0, 0.5),
        ],
    );
    add(
        "Oscillator 2",
        vec![
            pick(WAVE_2, "osc 2 wave", &WAVES, 1.0),
            line(MORPH_2, "osc 2 morph", 0.0, 1.0, 0.0),
            line(PWM_2, "osc 2 pulse width", 0.05, 0.95, 0.5),
            step(OCTAVE_2, "osc 2 octave", -3.0, 3.0, 0.0),
            step(SEMI_2, "osc 2 semitones", -12.0, 12.0, 0.0),
            line(FINE_2, "osc 2 fine", -100.0, 100.0, 0.0),
            line(OSC_LEVEL_2, "osc 2 level", 0.0, 1.0, 0.0),
            pick(UNISON_2, "osc 2 unison", &COPIES_2, 0.0),
            line(DETUNE_2, "osc 2 detune", 0.0, 100.0, 15.0),
            line(SPREAD_2, "osc 2 spread", 0.0, 1.0, 0.5),
            switch(SYNC, "sync"),
            line(CROSS, "fm", 0.0, 1.0, 0.0),
            line(RING, "ring", 0.0, 1.0, 0.0),
        ],
    );
    add(
        "Sub and noise",
        vec![
            line(SUB_LEVEL, "sub", 0.0, 1.0, 0.0),
            pick(SUB_WAVE, "sub wave", &SUB_WAVES, 0.0),
            step(SUB_OCTAVE, "sub octave", -2.0, -1.0, -1.0),
            line(NOISE, "noise", 0.0, 1.0, 0.0),
            line(NOISE_COLOUR, "noise colour", -1.0, 1.0, 0.0),
        ],
    );
    add(
        "Filter",
        vec![
            pick(FILTER, "filter", &Kind::NAMES, 0.0),
            line(CUTOFF, "cutoff", 50.0, 18_000.0, 6_000.0).log(),
            line(RESONANCE, "resonance", 0.5, 18.0, 0.8).log(),
            line(DRIVE, "drive", 0.0, 1.0, 0.0),
            line(LOW_CUT, "low cut", 20.0, 2_000.0, 20.0).log(),
            line(FILTER_FM, "filter fm", 0.0, 1.0, 0.0),
            line(KEY_TRACK, "key tracking", 0.0, 1.0, 0.0),
            line(ENV_AMOUNT, "filter env amt", 0.0, 6.0, 0.0),
            line(VEL_FILTER, "vel->cutoff", 0.0, 4.0, 0.0),
        ],
    );
    add(
        "Amp envelope",
        vec![
            long(ATTACK, "attack", 10.0, 0.005),
            long(DECAY, "decay", 20.0, 0.15),
            line(SUSTAIN, "sustain", 0.0, 1.0, 0.7),
            long(RELEASE, "release", 20.0, FRESH_RELEASE),
            line(CURVE, "curve", -1.0, 1.0, 0.0),
            line(VELOCITY, "velocity", 0.0, 1.0, 1.0),
        ],
    );
    add(
        "Filter envelope",
        vec![
            long(FENV_ATTACK, "filter attack", 10.0, 0.005),
            long(FENV_DECAY, "filter decay", 20.0, 0.2),
            line(FENV_SUSTAIN, "filter sustain", 0.0, 1.0, 0.0),
            long(FENV_RELEASE, "filter release", 20.0, 0.25),
            line(FENV_CURVE, "filter curve", -1.0, 1.0, 0.0),
        ],
    );
    add(
        "Envelope 3",
        vec![
            long(MENV_ATTACK, "env 3 attack", 10.0, 0.005),
            long(MENV_DECAY, "env 3 decay", 20.0, 0.3),
            line(MENV_SUSTAIN, "env 3 sustain", 0.0, 1.0, 0.0),
            long(MENV_RELEASE, "env 3 release", 20.0, 0.3),
            line(MENV_CURVE, "env 3 curve", -1.0, 1.0, 0.0),
        ],
    );
    add(
        "LFO 1",
        vec![
            line(LFO_RATE, "lfo rate", 0.05, 20.0, 5.0).log(),
            pick(LFO_SHAPE, "lfo shape", &Round::NAMES, 0.0),
            pick(LFO_SYNC, "lfo sync", &LFO_SYNCS, 0.0),
            pick(LFO_DIVISION, "lfo division", &round_names(), 5.0),
            line(LFO_FADE, "lfo fade in", 0.0, 5.0, 0.0),
            pick(LFO_TOGETHER, "lfo runs", &RUNS, 0.0),
            line(LFO_PITCH, "lfo->pitch", 0.0, 1.0, 0.0),
            line(LFO_CUTOFF, "lfo->cutoff", 0.0, 2.0, 0.0),
            pick(LFO_RATIO, "lfo times the note", &ratios, ONCE),
            line(LFO_HZ, "lfo tone", 20.0, FASTEST, 110.0).log(),
        ],
    );
    add(
        "LFO 2",
        vec![
            line(LFO_2_RATE, "lfo 2 rate", 0.05, 20.0, 1.0).log(),
            pick(LFO_2_SHAPE, "lfo 2 shape", &Round::NAMES, 0.0),
            pick(LFO_2_SYNC, "lfo 2 sync", &LFO_SYNCS, 0.0),
            pick(LFO_2_DIVISION, "lfo 2 division", &round_names(), 5.0),
            line(LFO_2_FADE, "lfo 2 fade in", 0.0, 5.0, 0.0),
            pick(LFO_2_TOGETHER, "lfo 2 runs", &RUNS, 0.0),
            pick(LFO_2_RATIO, "lfo 2 times the note", &ratios, ONCE),
            line(LFO_2_HZ, "lfo 2 tone", 20.0, FASTEST, 110.0).log(),
        ],
    );
    add(
        "Playing",
        vec![
            pick(PLAY, "play", &PLAYS, 0.0),
            line(GLIDE, "glide", 0.0, 2.0, 0.0),
            step(VOICES, "voices", 1.0, super::N_VOICES as f32, 16.0),
            step(BEND, "bend range", 0.0, 24.0, 2.0),
            line(DRIFT, "drift", 0.0, 1.0, 0.0),
            line(WIDTH, "width", 0.0, 1.0, 0.0),
        ],
    );
    add(
        "Arpeggio",
        vec![
            pick(ARP_ORDER, "arp order", &arp::Order::NAMES, 0.0),
            pick(ARP_RATE, "arp rate", &arp::names(), 2.0),
            step(ARP_OCTAVES, "arp octaves", 1.0, 4.0, 1.0),
            line(ARP_LENGTH, "arp length", 0.05, 1.0, 0.5),
        ],
    );
    add(
        "Output",
        vec![
            line(LEVEL, "level", 0.0, 1.0, 0.5),
            line(CHORUS, "chorus", 0.0, 1.0, 0.0),
        ],
    );
    for n in 0..SLOTS {
        let name = |what: &str| format!("mod {} {what}", n + 1);
        let all = vec![
            pick(source(n), &name("source"), &Source::NAMES, 0.0),
            pick(dest(n), &name("to"), &Dest::NAMES, 0.0),
            ParamInfo::new(amount(n), name("amount"), -1.0, 1.0, 0.0),
        ];
        add("Modulation", all);
    }
    for n in 0..graph::FX {
        let name = |what: &str| format!("effect {} {what}", n + 1);
        let [a, b, c, mix] = graph::Kind::None.fresh();
        let knob = |k, what: &str, rest| ParamInfo::new(fx_knob(n, k), name(what), 0.0, 1.0, rest);
        let all = vec![
            pick(fx_kind(n), &name("is"), &graph::Kind::NAMES, 0.0),
            knob(0, "knob 1", a),
            knob(1, "knob 2", b),
            knob(2, "knob 3", c),
            knob(3, "mix", mix),
        ];
        add("Effects on each note", all);
    }
    for n in 0..graph::WIRES {
        let name = |what: &str| format!("wire {} {what}", n + 1);
        let all = vec![
            pick(wire_from(n), &name("from"), &graph::NAMES, 0.0),
            pick(wire_to(n), &name("to"), &graph::NAMES, 0.0),
            ParamInfo::new(wire_level(n), name("level"), -1.0, 1.0, 1.0),
        ];
        add("Wires", all);
    }
    out
}

/// From where to where a knob goes, and whether in steps. The first of them
/// took numbers from a little outside what they show, and take them still.
pub(super) fn range(info: &ParamInfo) -> (f32, f32, bool) {
    let (least, most) = match info.id {
        CUTOFF => (20.0, 20_000.0),
        LFO_RATE => (0.0, 20.0),
        ATTACK | DECAY | RELEASE | FENV_ATTACK | FENV_DECAY | FENV_RELEASE => (0.001, f32::MAX),
        _ => (info.min, info.max),
    };
    (least, most, info.stepped)
}

const RUNS: [&str; 2] = ["Each note", "Together"];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_number_has_one_knob_and_every_name_is_its_own() {
        let mut all = infos(|_| 0.0);
        all.sort_by_key(|p| p.id);
        let ids: Vec<u32> = all.iter().map(|p| p.id).collect();
        assert_eq!(ids, (0..COUNT as u32).collect::<Vec<_>>());
        let mut names: Vec<_> = all.iter().map(|p| &p.name).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), COUNT);
    }

    #[test]
    fn a_place_on_the_line_is_a_wave_and_how_far_past_it() {
        for k in 0..=40 {
            let at = k as f32 / 10.0;
            let (wave, morph) = wave_at(at);
            assert!((place(wave, morph) - at).abs() < 1e-5, "{at}");
        }
        assert_eq!(WAVES[wave_at(2.0).0 as usize], "Saw");
    }
}
