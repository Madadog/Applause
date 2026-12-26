//! **The parameters**: their permanent numbers, what each spans and where it
//! rests.

use std::sync::LazyLock;

use applause_plugin::ParamInfo;

use super::grain::Window;
use crate::effects::lfo;

/// Parameter ids. **Stable**: a saved project stores them, so never renumber.
/// In blocks, with room in each to grow.
pub mod param {
    pub const SYNC: u32 = 0;
    pub const POSITION: u32 = 1;
    /// The same in time with the song.
    pub const BEHIND: u32 = 2;
    pub const SPRAY: u32 = 3;
    pub const SIZE: u32 = 4;
    pub const FREEZE: u32 = 5;

    pub const EVERY_SYNC: u32 = 8;
    pub const DENSITY: u32 = 9;
    pub const EVERY: u32 = 10;
    pub const JITTER: u32 = 11;

    pub const PITCH: u32 = 16;
    pub const SPREAD: u32 = 17;
    pub const SCALE: u32 = 18;
    pub const REVERSE: u32 = 20;

    pub const WINDOW: u32 = 24;
    pub const WIDTH: u32 = 28;
    pub const LEVELS: u32 = 29;

    pub const FEEDBACK: u32 = 32;
    pub const LOW_CUT: u32 = 33;
    pub const HIGH_CUT: u32 = 34;

    pub const SMEAR: u32 = 44;
    pub const SMEAR_SIZE: u32 = 45;

    pub const LFO_SHAPE: u32 = 48;
    pub const LFO_SYNC: u32 = 49;
    pub const LFO_RATE: u32 = 50;
    pub const LFO_ROUND: u32 = 51;
    pub const TO_POSITION: u32 = 52;
    pub const TO_PITCH: u32 = 53;
    pub const TO_SIZE: u32 = 54;
    pub const TO_DENSITY: u32 = 55;

    pub const SEED: u32 = 60;
    pub const MIX: u32 = 64;
    pub const OUTPUT: u32 = 65;
}

/// The furthest back the position goes, in seconds, and the spray beyond it.
pub const FURTHEST: f32 = 6.0;
pub const SPRAYED: f32 = 2.0;
/// The longest grain, in milliseconds.
pub const LONGEST: f32 = 500.0;

/// Lengths in time with the song: names, and quarter notes.
pub const LENGTHS: [(&str, f64); 14] = [
    ("2 bars", 8.0),
    ("1 bar", 4.0),
    ("1/2.", 3.0),
    ("1/2", 2.0),
    ("1/4.", 1.5),
    ("1/4", 1.0),
    ("1/8.", 0.75),
    ("1/4T", 2.0 / 3.0),
    ("1/8", 0.5),
    ("1/8T", 1.0 / 3.0),
    ("1/16", 0.25),
    ("1/16T", 1.0 / 6.0),
    ("1/32", 0.125),
    ("1/64", 0.0625),
];

pub fn length_beats(v: f32) -> f64 {
    LENGTHS[(v.max(0.0) as usize).min(LENGTHS.len() - 1)].1
}

/// What the spread of the pitch may land on: names, and steps in an octave.
pub const SCALES: [(&str, &[u8]); 9] = [
    ("Anywhere", &[]),
    ("Semitones", &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]),
    ("Octaves", &[0]),
    ("Octaves and fifths", &[0, 7]),
    ("Major chord", &[0, 4, 7]),
    ("Minor chord", &[0, 3, 7]),
    ("Major", &[0, 2, 4, 5, 7, 9, 11]),
    ("Minor", &[0, 2, 3, 5, 7, 8, 10]),
    ("Pentatonic", &[0, 3, 5, 7, 10]),
];

/// The nearest to `semitones` that a scale has.
pub fn on_scale(semitones: f32, scale: f32) -> f32 {
    let steps = SCALES[(scale.max(0.0) as usize).min(SCALES.len() - 1)].1;
    if steps.is_empty() {
        return semitones;
    }
    let octave = (semitones / 12.0).floor();
    let rest = semitones - 12.0 * octave;
    let mut best = 12.0;
    for step in steps {
        let step = f32::from(*step);
        if (step - rest).abs() < (best - rest).abs() {
            best = step;
        }
    }
    12.0 * octave + best
}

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
    let lengths = LENGTHS.map(|(name, _)| name);

    add("Where", switch(p::SYNC, "position sync"));
    add(
        "",
        num(p::POSITION, "position s", 0.002, FURTHEST, 0.25).log(),
    );
    add("", list(p::BEHIND, "position", &lengths, 8.0));
    add("", num(p::SPRAY, "spray s", 0.0, SPRAYED, 0.08));
    add("", switch(p::FREEZE, "freeze"));
    let size = num(p::SIZE, "size ms", 5.0, LONGEST, 90.0);
    add("Grains", size.log());
    add("", switch(p::EVERY_SYNC, "density sync"));
    let density = num(p::DENSITY, "density a second", 0.5, 400.0, 30.0);
    add("", density.log());
    add("", list(p::EVERY, "a grain every", &lengths, 10.0));
    add("", num(p::JITTER, "jitter", 0.0, 1.0, 0.3));
    add("", list(p::WINDOW, "window", &Window::NAMES, 0.0));
    add("", num(p::REVERSE, "reverse", 0.0, 1.0, 0.0));
    add("", num(p::WIDTH, "width", 0.0, 1.0, 0.5));
    add("", num(p::LEVELS, "uneven", 0.0, 1.0, 0.0));
    add("", ParamInfo::stepped(p::SEED, "seed", 0.0, 999.0, 1.0));
    add("Pitch", num(p::PITCH, "pitch", -24.0, 24.0, 0.0));
    add("", num(p::SPREAD, "pitch spread", 0.0, 24.0, 0.0));
    let scales = SCALES.map(|(name, _)| name);
    add("", list(p::SCALE, "spread over", &scales, 0.0));
    add("Feedback", num(p::FEEDBACK, "feedback", 0.0, 1.0, 0.2));
    add("", num(p::LOW_CUT, "low cut Hz", 20.0, 2_000.0, 20.0).log());
    let high = num(p::HIGH_CUT, "high cut Hz", 200.0, 20_000.0, 20_000.0);
    add("", high.log());
    add("Smear", num(p::SMEAR, "smear", 0.0, 1.0, 0.0));
    add("", num(p::SMEAR_SIZE, "smear size", 0.0, 1.0, 0.5));
    add(
        "LFO",
        list(p::LFO_SHAPE, "LFO shape", &lfo::Shape::NAMES, 0.0),
    );
    let sync = list(p::LFO_SYNC, "LFO sync", &["Off", "On"], 1.0);
    add("", sync);
    add("", num(p::LFO_RATE, "LFO rate Hz", 0.02, 20.0, 0.3).log());
    let rounds = lfo::round_names();
    add("", list(p::LFO_ROUND, "LFO length", &rounds, 8.0));
    add("", num(p::TO_POSITION, "to position", -1.0, 1.0, 0.0));
    add("", num(p::TO_PITCH, "to pitch", -1.0, 1.0, 0.0));
    add("", num(p::TO_SIZE, "to size", -1.0, 1.0, 0.0));
    add("", num(p::TO_DENSITY, "to density", -1.0, 1.0, 0.0));
    add("Output", num(p::MIX, "mix", 0.0, 1.0, 0.5));
    add("", num(p::OUTPUT, "output dB", -24.0, 24.0, 0.0));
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
        for p in infos() {
            assert!((p.min..=p.max).contains(&p.default), "{}", p.name);
        }
    }

    #[test]
    fn a_pitch_goes_to_the_nearest_there_is() {
        for (from, scale, to) in [
            (3.3, 0.0, 3.3),
            (3.3, 1.0, 3.0),
            (5.0, 2.0, 0.0),
            (7.0, 2.0, 12.0),
            (-5.2, 3.0, -5.0),
            (10.0, 4.0, 12.0),
            (-9.4, 5.0, -9.0),
            (18.2, 8.0, 19.0),
        ] {
            assert_eq!(on_scale(from, scale), to, "{from} on {scale}");
        }
    }
}
