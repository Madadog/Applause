//! **The parameters**: their permanent numbers, what each spans and where it
//! rests.
//!
//! A sound is nothing but where these stand ([`super::presets`]) and what is
//! drawn ([`super::draw`]), so any of them can be moved to make one that is in
//! no list.

use applause_plugin::ParamInfo;

use super::filters::KINDS as FILTERS;
use super::modulate::{Dest, Source, LFO_SHAPES};
use super::quality::Quality;
use super::sources::{FORMULAS, KINDS, TABLES};

/// Parameter ids. **Stable**: a saved project stores them, so never renumber.
/// In blocks, with room in each to grow.
pub mod param {
    pub const LAYERS: u32 = 0;
    pub const MORPH_X: u32 = 1;
    pub const MORPH_Y: u32 = 2;
    pub const PARTIALS: u32 = 3;
    pub const QUALITY: u32 = 4;
    pub const VOLUME: u32 = 5;
    pub const PAN: u32 = 6;
    pub const WIDTH: u32 = 7;

    /// The first of a layer's: layer `n` (0 to 3) is `LAYER + n * 8 + …`.
    pub const LAYER: u32 = 16;
    pub const KIND: u32 = 0;
    pub const FORMULA: u32 = 1;
    pub const SHAPE: u32 = 2;
    pub const TABLE: u32 = 3;
    pub const POSITION: u32 = 4;
    pub const LEVEL: u32 = 5;

    /// The parameter `what` of layer `n`.
    pub const fn layer(n: usize, what: u32) -> u32 {
        LAYER + n as u32 * 8 + what
    }

    pub const STRETCH: u32 = 48;
    pub const SHIFT: u32 = 49;
    pub const ODD_EVEN: u32 = 50;
    pub const TILT: u32 = 51;
    pub const FORMANT: u32 = 52;
    pub const DECAY: u32 = 53;
    pub const DAMP: u32 = 54;
    pub const BLUR: u32 = 55;
    pub const FREEZE: u32 = 56;
    pub const PHASES: u32 = 57;

    pub const UNISON: u32 = 64;
    pub const DETUNE: u32 = 65;
    pub const UNISON_WIDTH: u32 = 66;
    pub const ODD_PAN: u32 = 67;
    pub const SPREAD: u32 = 68;

    /// The first of a filter's: filter `n` (0 or 1) is `FILTER + n * 8 + …`.
    pub const FILTER: u32 = 80;
    pub const TYPE: u32 = 0;
    pub const CUTOFF: u32 = 1;
    pub const RESONANCE: u32 = 2;
    pub const SLOPE: u32 = 3;
    pub const TRACK: u32 = 4;
    pub const DEPTH: u32 = 5;

    /// The parameter `what` of filter `n`.
    pub const fn filter(n: usize, what: u32) -> u32 {
        FILTER + n as u32 * 8 + what
    }

    pub const VOWEL: u32 = 96;

    pub const AIR: u32 = 112;
    pub const AIR_FREQ: u32 = 113;
    pub const AIR_WIDTH: u32 = 114;
    pub const AIR_FOLLOW: u32 = 115;
    pub const AIR_ATTACK: u32 = 116;
    pub const AIR_RELEASE: u32 = 117;
    pub const CHIFF: u32 = 118;
    pub const CHIFF_FREQ: u32 = 119;
    pub const CHIFF_WIDTH: u32 = 120;
    pub const CHIFF_DECAY: u32 = 121;
    pub const BREATH: u32 = 122;
    pub const BREATH_WIDTH: u32 = 123;
    pub const NOISE_WIDTH: u32 = 124;

    pub const ATTACK: u32 = 128;
    pub const AMP_DECAY: u32 = 129;
    pub const SUSTAIN: u32 = 130;
    pub const RELEASE: u32 = 131;
    pub const VELOCITY: u32 = 132;
    /// The first of envelope 2's four (attack, decay, sustain, release);
    /// envelope 3's are four on.
    pub const ENV: u32 = 136;

    /// The first of an LFO's: LFO `n` (0 or 1) is `LFO + n * 4 + …`.
    pub const LFO: u32 = 144;
    pub const LFO_SHAPE: u32 = 0;
    pub const LFO_RATE: u32 = 1;
    pub const LFO_DELAY: u32 = 2;
    pub const VIB_DEPTH: u32 = 152;
    pub const VIB_RATE: u32 = 153;
    pub const VIB_DELAY: u32 = 154;

    /// The first of the matrix: slot `n` (0 to 7) is `MATRIX + n * 3 + …`,
    /// its source, what it moves and how far.
    pub const MATRIX: u32 = 160;
    pub const SLOTS: usize = 8;

    pub const VOICES: u32 = 192;
    pub const PLAY: u32 = 193;
    pub const GLIDE: u32 = 194;
    pub const BEND: u32 = 195;
    pub const OCTAVE: u32 = 196;
    pub const TUNE: u32 = 197;

    pub const COUNT: usize = 200;
}

use param as p;

/// How a parameter moves.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Line,
    Log,
    Whole,
    Pick(&'static [&'static str]),
}

/// One parameter: its number, name, heading, range and resting place.
#[derive(Clone, Copy, Debug)]
pub struct Spec {
    pub id: u32,
    pub name: &'static str,
    pub section: &'static str,
    pub min: f32,
    pub max: f32,
    pub rest: f32,
    pub kind: Kind,
}

const OFF_ON: &[&str] = &["Off", "On"];
const LAYER_COUNTS: &[&str] = &["A", "A and B", "A, B, C and D"];
const PHASES: &[&str] = &["Aligned", "Random", "Dispersed"];
const SLOPES: &[&str] = &["12 dB", "24 dB", "48 dB"];
const PLAYS: &[&str] = &["Poly", "Mono", "Legato"];

/// Every parameter, in the order a list of them shows.
pub static SPECS: std::sync::LazyLock<Vec<Spec>> = std::sync::LazyLock::new(specs);

fn specs() -> Vec<Spec> {
    use Kind::*;
    let mut all = Vec::new();
    let mut put = |id, name, section, min, max, rest, kind| {
        all.push(Spec {
            id,
            name,
            section,
            min,
            max,
            rest,
            kind,
        })
    };
    let s = "Sound";
    put(p::LAYERS, "layers", s, 0.0, 2.0, 0.0, Pick(LAYER_COUNTS));
    put(p::MORPH_X, "morph across", s, 0.0, 1.0, 0.0, Line);
    put(p::MORPH_Y, "morph up", s, 0.0, 1.0, 0.0, Line);
    put(p::PARTIALS, "partials", s, 1.0, 512.0, 64.0, Whole);
    put(
        p::QUALITY,
        "quality",
        s,
        0.0,
        2.0,
        1.0,
        Pick(&Quality::NAMES),
    );
    put(p::VOLUME, "volume", s, -48.0, 12.0, -6.0, Line);
    put(p::PAN, "pan", s, -1.0, 1.0, 0.0, Line);
    put(p::WIDTH, "width", s, 0.0, 1.0, 1.0, Line);
    const LAYER_NAMES: [&str; 4] = ["Layer A", "Layer B", "Layer C", "Layer D"];
    const NAMES: [[&str; 6]; 4] = [
        [
            "A is",
            "A formula",
            "A shape",
            "A table",
            "A position",
            "A level",
        ],
        [
            "B is",
            "B formula",
            "B shape",
            "B table",
            "B position",
            "B level",
        ],
        [
            "C is",
            "C formula",
            "C shape",
            "C table",
            "C position",
            "C level",
        ],
        [
            "D is",
            "D formula",
            "D shape",
            "D table",
            "D position",
            "D level",
        ],
    ];
    // Each layer starts as something else, so a morph moves at once.
    const STARTS: [(f32, f32); 4] = [(1.0, 0.5), (2.0, 0.5), (5.0, 0.3), (8.0, 0.5)];
    for (n, section) in LAYER_NAMES.iter().enumerate() {
        let id = |what| p::layer(n, what);
        let names = NAMES[n];
        put(id(p::KIND), names[0], section, 0.0, 3.0, 0.0, Pick(&KINDS));
        put(
            id(p::FORMULA),
            names[1],
            section,
            0.0,
            0.0,
            STARTS[n].0,
            Pick(&FORMULAS),
        );
        put(id(p::SHAPE), names[2], section, 0.0, 1.0, STARTS[n].1, Line);
        put(
            id(p::TABLE),
            names[3],
            section,
            0.0,
            0.0,
            n as f32,
            Pick(&TABLES),
        );
        put(id(p::POSITION), names[4], section, 0.0, 1.0, 0.0, Line);
        put(id(p::LEVEL), names[5], section, -36.0, 6.0, 0.0, Line);
    }
    let s = "Partials";
    put(p::STRETCH, "stretch", s, -1.0, 1.0, 0.0, Line);
    put(p::SHIFT, "shift", s, -1.0, 1.0, 0.0, Line);
    put(p::ODD_EVEN, "odd and even", s, -1.0, 1.0, 0.0, Line);
    put(p::TILT, "tilt", s, -12.0, 12.0, 0.0, Line);
    put(p::FORMANT, "formant", s, -24.0, 24.0, 0.0, Line);
    put(p::DECAY, "partials die in", s, 0.05, 30.0, 30.0, Log);
    put(p::DAMP, "highs die faster", s, 0.0, 2.0, 0.0, Line);
    put(p::BLUR, "blur", s, 0.0, 1.0, 0.0, Line);
    put(p::FREEZE, "freeze", s, 0.0, 1.0, 0.0, Pick(OFF_ON));
    put(p::PHASES, "phases", s, 0.0, 2.0, 1.0, Pick(PHASES));
    let s = "Unison and stereo";
    put(p::UNISON, "unison", s, 1.0, 8.0, 1.0, Whole);
    put(p::DETUNE, "detune", s, 0.0, 50.0, 12.0, Line);
    put(p::UNISON_WIDTH, "unison width", s, 0.0, 1.0, 0.7, Line);
    put(p::ODD_PAN, "odd left, even right", s, -1.0, 1.0, 0.0, Line);
    put(p::SPREAD, "partials spread", s, 0.0, 1.0, 0.0, Line);
    const FILTER_NAMES: [&str; 2] = ["Filter 1", "Filter 2"];
    const FNAMES: [[&str; 6]; 2] = [
        [
            "filter 1",
            "cutoff 1",
            "resonance 1",
            "slope 1",
            "key follows 1",
            "depth 1",
        ],
        [
            "filter 2",
            "cutoff 2",
            "resonance 2",
            "slope 2",
            "key follows 2",
            "depth 2",
        ],
    ];
    for (n, section) in FILTER_NAMES.iter().enumerate() {
        let id = |what| p::filter(n, what);
        let names = FNAMES[n];
        put(
            id(p::TYPE),
            names[0],
            section,
            0.0,
            0.0,
            0.0,
            Pick(&FILTERS),
        );
        put(
            id(p::CUTOFF),
            names[1],
            section,
            20.0,
            20_000.0,
            2_000.0,
            Log,
        );
        put(id(p::RESONANCE), names[2], section, 0.0, 1.0, 0.2, Line);
        put(id(p::SLOPE), names[3], section, 0.0, 2.0, 1.0, Pick(SLOPES));
        put(id(p::TRACK), names[4], section, 0.0, 1.0, 0.0, Line);
        put(id(p::DEPTH), names[5], section, 0.0, 1.0, 1.0, Line);
    }
    put(p::VOWEL, "vowel", "Filter 2", 0.0, 4.0, 0.0, Line);
    let s = "Noise";
    put(p::AIR, "air", s, -60.0, 0.0, -60.0, Line);
    put(p::AIR_FREQ, "air at", s, 50.0, 18_000.0, 6_000.0, Log);
    put(p::AIR_WIDTH, "air width", s, 0.2, 8.0, 3.0, Line);
    put(p::AIR_FOLLOW, "air follows key", s, 0.0, 1.0, 0.0, Line);
    put(p::AIR_ATTACK, "air attack", s, 0.001, 5.0, 0.01, Log);
    put(p::AIR_RELEASE, "air release", s, 0.01, 5.0, 0.3, Log);
    put(p::CHIFF, "chiff", s, -60.0, 0.0, -60.0, Line);
    put(p::CHIFF_FREQ, "chiff at", s, 50.0, 18_000.0, 2_500.0, Log);
    put(p::CHIFF_WIDTH, "chiff width", s, 0.2, 8.0, 1.5, Line);
    put(p::CHIFF_DECAY, "chiff decay", s, 0.005, 1.0, 0.06, Log);
    put(p::BREATH, "breath", s, 0.0, 1.0, 0.0, Line);
    put(p::BREATH_WIDTH, "breath width", s, 0.0, 1.0, 0.3, Line);
    put(p::NOISE_WIDTH, "noise width", s, 0.0, 1.0, 0.8, Line);
    let s = "Amp";
    put(p::ATTACK, "attack", s, 0.0005, 10.0, 0.005, Log);
    put(p::AMP_DECAY, "decay", s, 0.005, 20.0, 0.5, Log);
    put(p::SUSTAIN, "sustain", s, 0.0, 1.0, 0.8, Line);
    put(p::RELEASE, "release", s, 0.005, 20.0, 0.4, Log);
    put(p::VELOCITY, "velocity", s, 0.0, 1.0, 0.6, Line);
    const ENVS: [[&str; 4]; 2] = [
        [
            "env 2 attack",
            "env 2 decay",
            "env 2 sustain",
            "env 2 release",
        ],
        [
            "env 3 attack",
            "env 3 decay",
            "env 3 sustain",
            "env 3 release",
        ],
    ];
    for (n, names) in ENVS.iter().enumerate() {
        let s = ["Envelope 2", "Envelope 3"][n];
        let at = p::ENV + 4 * n as u32;
        put(at, names[0], s, 0.0005, 10.0, 0.01, Log);
        put(at + 1, names[1], s, 0.005, 20.0, 0.8, Log);
        put(at + 2, names[2], s, 0.0, 1.0, 0.0, Line);
        put(at + 3, names[3], s, 0.005, 20.0, 0.5, Log);
    }
    const LFOS: [[&str; 3]; 2] = [
        ["lfo 1 shape", "lfo 1 rate", "lfo 1 delay"],
        ["lfo 2 shape", "lfo 2 rate", "lfo 2 delay"],
    ];
    for (n, names) in LFOS.iter().enumerate() {
        let s = ["LFO 1", "LFO 2"][n];
        let at = p::LFO + 4 * n as u32;
        put(
            at + p::LFO_SHAPE,
            names[0],
            s,
            0.0,
            0.0,
            0.0,
            Pick(&LFO_SHAPES),
        );
        put(
            at + p::LFO_RATE,
            names[1],
            s,
            0.01,
            30.0,
            [0.3, 4.0][n],
            Log,
        );
        put(at + p::LFO_DELAY, names[2], s, 0.0, 5.0, 0.0, Line);
    }
    let s = "Vibrato";
    put(p::VIB_DEPTH, "vibrato", s, 0.0, 100.0, 0.0, Line);
    put(p::VIB_RATE, "vibrato rate", s, 0.5, 12.0, 5.5, Log);
    put(p::VIB_DELAY, "vibrato delay", s, 0.0, 3.0, 0.3, Line);
    const SLOT_NAMES: [[&str; 3]; 8] = [
        ["mod 1 from", "mod 1 to", "mod 1 amount"],
        ["mod 2 from", "mod 2 to", "mod 2 amount"],
        ["mod 3 from", "mod 3 to", "mod 3 amount"],
        ["mod 4 from", "mod 4 to", "mod 4 amount"],
        ["mod 5 from", "mod 5 to", "mod 5 amount"],
        ["mod 6 from", "mod 6 to", "mod 6 amount"],
        ["mod 7 from", "mod 7 to", "mod 7 amount"],
        ["mod 8 from", "mod 8 to", "mod 8 amount"],
    ];
    // The wheel brings in vibrato, and a harder key is brighter, until a
    // sound says otherwise.
    let rests = |n: usize| match n {
        0 => (Source::Wheel, Dest::Vibrato, 0.4),
        1 => (Source::Velocity, Dest::Tilt, 0.15),
        _ => (Source::Off, Dest::Pitch, 0.0),
    };
    for (n, names) in SLOT_NAMES.iter().enumerate() {
        let at = p::MATRIX + 3 * n as u32;
        let s = "Matrix";
        let (from, to, amount) = rests(n);
        put(
            at,
            names[0],
            s,
            0.0,
            0.0,
            from as usize as f32,
            Pick(&Source::NAMES),
        );
        put(
            at + 1,
            names[1],
            s,
            0.0,
            0.0,
            to as usize as f32,
            Pick(&Dest::NAMES),
        );
        put(at + 2, names[2], s, -1.0, 1.0, amount, Line);
    }
    let s = "Play";
    put(p::VOICES, "voices", s, 1.0, 16.0, 16.0, Whole);
    put(p::PLAY, "play", s, 0.0, 2.0, 0.0, Pick(PLAYS));
    put(p::GLIDE, "glide", s, 0.0, 5.0, 0.0, Line);
    put(p::BEND, "bend range", s, 0.0, 24.0, 2.0, Whole);
    put(p::OCTAVE, "octave", s, -3.0, 3.0, 0.0, Whole);
    put(p::TUNE, "tune", s, -100.0, 100.0, 0.0, Line);
    all
}

impl Spec {
    pub fn top(&self) -> f32 {
        match self.kind {
            Kind::Pick(names) => names.len() as f32 - 1.0,
            _ => self.max,
        }
    }

    fn fit(&self, value: f32) -> f32 {
        let v = value.clamp(self.min, self.top());
        match self.kind {
            Kind::Whole | Kind::Pick(_) => v.round(),
            _ => v,
        }
    }
}

/// The parameter `id`, if there is one.
pub fn spec(id: u32) -> Option<&'static Spec> {
    static BY_ID: std::sync::LazyLock<Vec<Option<usize>>> = std::sync::LazyLock::new(|| {
        let mut by = vec![None; p::COUNT];
        for (k, s) in SPECS.iter().enumerate() {
            by[s.id as usize] = Some(k);
        }
        by
    });
    BY_ID.get(id as usize).copied().flatten().map(|k| &SPECS[k])
}

/// Where `id` rests.
pub fn rest(id: u32) -> f32 {
    spec(id).map_or(0.0, |s| s.rest)
}

/// Every parameter's value, by id.
#[derive(Clone, PartialEq, Debug)]
pub struct Values(pub [f32; p::COUNT]);

impl Default for Values {
    fn default() -> Self {
        let mut v = [0.0; p::COUNT];
        for s in SPECS.iter() {
            v[s.id as usize] = s.rest;
        }
        Values(v)
    }
}

impl Values {
    #[inline]
    pub fn get(&self, id: u32) -> f32 {
        self.0.get(id as usize).copied().unwrap_or(0.0)
    }

    /// Whether there is such a parameter and that was news to it.
    pub fn set(&mut self, id: u32, value: f32) -> bool {
        let Some(spec) = spec(id) else {
            return false;
        };
        if !value.is_finite() {
            return false;
        }
        let value = spec.fit(value);
        std::mem::replace(&mut self.0[id as usize], value) != value
    }

    /// These, with everything else where it rests.
    pub fn of(sets: &[(u32, f32)]) -> Values {
        let mut v = Values::default();
        for &(id, x) in sets {
            v.set(id, x);
        }
        v
    }

    pub fn infos(&self) -> Vec<ParamInfo> {
        SPECS
            .iter()
            .map(|s| {
                let value = self.get(s.id);
                let info = match s.kind {
                    Kind::Pick(names) => ParamInfo::choice(s.id, s.name, names, value),
                    _ => ParamInfo::new(s.id, s.name, s.min, s.max, value),
                };
                let info = match s.kind {
                    Kind::Log => info.log(),
                    Kind::Whole => info.step(),
                    _ => info,
                };
                info.with_default(s.rest).in_section(s.section)
            })
            .collect()
    }

    /// A choice, as its number.
    pub fn pick(&self, id: u32) -> usize {
        self.get(id).max(0.0) as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_parameter_has_a_number_of_its_own_and_rests_in_its_range() {
        let mut seen = std::collections::HashSet::new();
        for s in SPECS.iter() {
            assert!(seen.insert(s.id), "{} twice", s.id);
            assert!((s.id as usize) < p::COUNT);
            assert!(s.rest >= s.min && s.rest <= s.top(), "{}", s.name);
        }
        let names: std::collections::HashSet<_> = SPECS.iter().map(|s| s.name).collect();
        assert_eq!(names.len(), SPECS.len(), "two parameters of one name");
        let v = Values::default();
        for info in v.infos() {
            assert!(
                info.default >= info.min && info.default <= info.max,
                "{}",
                info.name
            );
        }
    }
}
