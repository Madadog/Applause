//! **The parameters**: their permanent numbers, what each spans, and
//! [`Settings`], which is all of them worked out for the voices.

use applause_plugin::ParamInfo;
use applause_speech::{voice::OWN, Body};

use super::people::way::{Common, Way};
use super::throat::{self, Generator};

/// Parameter ids. **Stable**: a saved project stores them, so never renumber.
/// Sixteen to a block; what is unused in one is room to grow.
pub mod param {
    pub const VOLUME: u32 = 0;
    pub const GENERATOR: u32 = 1;
    pub const MODE: u32 = 2;
    pub const TUNE: u32 = 3;
    pub const TRANSPOSE: u32 = 4;
    pub const VELOCITY: u32 = 5;
    pub const VOICES: u32 = 6;
    pub const SINGERS: u32 = 7;
    pub const SCATTER: u32 = 8;
    pub const WIDTH: u32 = 9;
    pub const EFFORT: u32 = 10;

    pub const SIZE: u32 = 16;
    pub const BREATH: u32 = 17;
    pub const WHISPER: u32 = 18;
    pub const ROUGH: u32 = 19;
    pub const PRESS: u32 = 20;
    pub const OPEN: u32 = 21;
    pub const PITCH: u32 = 22;
    pub const DRIFT: u32 = 23;

    pub const SPEED: u32 = 32;
    pub const EXPRESSION: u32 = 33;
    pub const PITCH_FROM: u32 = 34;
    pub const FIT: u32 = 35;
    pub const BEATS: u32 = 36;
    pub const KEY_UP: u32 = 37;

    pub const VIBRATO: u32 = 48;
    pub const VIBRATO_RATE: u32 = 49;
    pub const VIBRATO_WAIT: u32 = 50;
    pub const GLIDE: u32 = 51;
    pub const SCOOP: u32 = 52;
    pub const EARLY: u32 = 53;
    pub const CONSONANTS: u32 = 54;
    pub const ATTACK: u32 = 55;
    pub const RELEASE: u32 = 56;
    pub const LEGATO: u32 = 57;
    pub const GLIDE_BY: u32 = 58;
    pub const GLIDE_AT: u32 = 59;
    pub const VIBRATO_FADE: u32 = 60;
    pub const SWELL: u32 = 61;
    pub const FALL: u32 = 62;
    pub const MOD_TO: u32 = 63;

    pub const STEPS: u32 = 64;
    pub const LOW_CUT: u32 = 65;
    pub const HIGH_CUT: u32 = 66;

    /// The first generator's own settings; the next one's are
    /// [`OWN_EACH`] further on.
    pub const OWN_FIRST: u32 = 256;
    pub const OWN_EACH: u32 = 16;
    /// Generators there is room for.
    pub const OWN_MOST: u32 = 40;

    /// One more than the last of them.
    pub const COUNT: usize = (OWN_FIRST + OWN_EACH * OWN_MOST) as usize;
}

/// What kind of control one is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Dial {
    Line,
    Log,
    Whole,
    Pick(&'static [&'static str]),
}

/// One parameter: its name, what it spans, and where it stands until somebody
/// turns it.
#[derive(Clone, Copy, Debug)]
pub struct Knob {
    pub name: &'static str,
    pub min: f32,
    pub max: f32,
    pub rest: f32,
    pub dial: Dial,
}

pub const fn knob(name: &'static str, min: f32, max: f32, rest: f32, dial: Dial) -> Knob {
    Knob {
        name,
        min,
        max,
        rest,
        dial,
    }
}

pub const SWITCH: Dial = Dial::Pick(&["off", "on"]);

struct Spec {
    id: u32,
    section: &'static str,
    knob: Knob,
}

const fn spec(id: u32, section: &'static str, knob: Knob) -> Spec {
    Spec { id, section, knob }
}

use param as p;
use Dial::*;

static SPECS: &[Spec] = &[
    spec(p::VOLUME, "Voice", knob("Volume", -40.0, 12.0, 0.0, Line)),
    spec(
        p::MODE,
        "Voice",
        knob("It", 0.0, 1.0, 0.0, Pick(&["speaks", "sings"])),
    ),
    spec(
        p::TRANSPOSE,
        "Voice",
        knob("Semitones", -24.0, 24.0, 0.0, Whole),
    ),
    spec(p::TUNE, "Voice", knob("Cents", -100.0, 100.0, 0.0, Line)),
    spec(
        p::VELOCITY,
        "Voice",
        knob("Velocity", 0.0, 100.0, 50.0, Line),
    ),
    spec(p::EFFORT, "Voice", knob("Effort", 0.0, 100.0, 0.0, Line)),
    spec(
        p::VOICES,
        "Voice",
        knob("Most at once", 1.0, 32.0, 16.0, Whole),
    ),
    spec(
        p::SINGERS,
        "Voice",
        knob("Singers a note", 1.0, 8.0, 1.0, Whole),
    ),
    spec(
        p::SCATTER,
        "Voice",
        knob("Unlike each other", 0.0, 100.0, 40.0, Line),
    ),
    spec(p::WIDTH, "Voice", knob("Width", 0.0, 100.0, 60.0, Line)),
    spec(p::SIZE, "Throat", knob("Size", 50.0, 200.0, 100.0, Log)),
    spec(p::PITCH, "Throat", knob("Pitch", 40.0, 500.0, 110.0, Log)),
    spec(p::BREATH, "Throat", knob("Breath", 0.0, 100.0, 6.0, Line)),
    spec(p::WHISPER, "Throat", knob("Whisper", 0.0, 100.0, 0.0, Line)),
    spec(p::ROUGH, "Throat", knob("Roughness", 0.0, 100.0, 0.0, Line)),
    spec(
        p::PRESS,
        "Throat",
        knob("Pressed", -100.0, 100.0, 0.0, Line),
    ),
    spec(
        p::OPEN,
        "Throat",
        knob("Mouth open", -12.0, 12.0, 0.0, Line),
    ),
    spec(p::DRIFT, "Throat", knob("Unsteady", 0.0, 100.0, 25.0, Line)),
    spec(p::SPEED, "Speaking", knob("Speed", 25.0, 400.0, 100.0, Log)),
    spec(
        p::EXPRESSION,
        "Speaking",
        knob("Expression", 0.0, 250.0, 100.0, Line),
    ),
    spec(
        p::PITCH_FROM,
        "Speaking",
        knob("Pitch from", 0.0, 1.0, 0.0, Pick(&["the voice", "the key"])),
    ),
    spec(
        p::FIT,
        "Speaking",
        knob(
            "Lasts",
            0.0,
            2.0,
            0.0,
            Pick(&[
                "as long as it takes",
                "as long as the note",
                "so many beats",
            ]),
        ),
    ),
    spec(p::BEATS, "Speaking", knob("Beats", 0.25, 32.0, 4.0, Log)),
    spec(
        p::KEY_UP,
        "Speaking",
        knob("Key up", 0.0, 1.0, 0.0, Pick(&["finishes", "stops"])),
    ),
    spec(
        p::VIBRATO,
        "Singing",
        knob("Vibrato", 0.0, 200.0, 35.0, Line),
    ),
    spec(
        p::VIBRATO_RATE,
        "Singing",
        knob("Vibrato rate", 1.0, 12.0, 5.4, Line),
    ),
    spec(
        p::VIBRATO_WAIT,
        "Singing",
        knob("Vibrato after", 0.0, 3.0, 0.35, Line),
    ),
    spec(p::GLIDE, "Singing", knob("Glide", 0.001, 1.0, 0.07, Log)),
    spec(p::SCOOP, "Singing", knob("Scoop", -12.0, 12.0, 0.0, Line)),
    spec(
        p::EARLY,
        "Singing",
        knob(
            "Consonants",
            0.0,
            1.0,
            1.0,
            Pick(&["on the beat", "before the beat"]),
        ),
    ),
    spec(
        p::CONSONANTS,
        "Singing",
        knob("Their length", 25.0, 300.0, 100.0, Log),
    ),
    spec(p::ATTACK, "Singing", knob("Attack", 0.001, 2.0, 0.02, Log)),
    spec(
        p::RELEASE,
        "Singing",
        knob("Release", 0.005, 3.0, 0.08, Log),
    ),
    spec(
        p::LEGATO,
        "Singing",
        knob(
            "Legato",
            0.0,
            2.0,
            1.0,
            Pick(&["never", "notes that touch", "overlaps too"]),
        ),
    ),
    spec(
        p::GLIDE_BY,
        "Singing",
        knob(
            "A glide takes",
            0.0,
            1.0,
            0.0,
            Pick(&["the same time", "so long an octave"]),
        ),
    ),
    spec(
        p::GLIDE_AT,
        "Singing",
        knob(
            "A held vowel moves",
            0.0,
            1.0,
            0.0,
            Pick(&["from the beat", "around the beat"]),
        ),
    ),
    spec(
        p::VIBRATO_FADE,
        "Singing",
        knob("Vibrato grows over", 0.05, 3.0, 0.3, Log),
    ),
    spec(p::SWELL, "Singing", knob("Swell", -100.0, 100.0, 0.0, Line)),
    spec(p::FALL, "Singing", knob("Fall", 0.0, 12.0, 0.0, Line)),
    spec(
        p::MOD_TO,
        "Singing",
        knob(
            "Modulation is",
            0.0,
            5.0,
            0.0,
            Pick(&[
                "vibrato",
                "breath",
                "pressed",
                "roughness",
                "mouth open",
                "loudness",
            ]),
        ),
    ),
    spec(
        p::STEPS,
        "Way out",
        knob("Converter", 0.0, 1.0, 0.0, Pick(&["smooth", "steps"])),
    ),
    spec(
        p::LOW_CUT,
        "Way out",
        knob("Low cut", 10.0, 2000.0, 20.0, Log),
    ),
    spec(
        p::HIGH_CUT,
        "Way out",
        knob("High cut", 300.0, 22_000.0, 22_000.0, Log),
    ),
];

/// The parameter a generator's own setting is.
pub fn own(generator: usize, setting: usize) -> u32 {
    p::OWN_FIRST + generator as u32 * p::OWN_EACH + setting as u32
}

/// What parameter `id` is like.
pub fn about(id: u32) -> Option<Knob> {
    if let Some(s) = SPECS.iter().find(|s| s.id == id) {
        return Some(s.knob);
    }
    if id == p::GENERATOR {
        let most = throat::all().map(|g| g.number).max().unwrap_or(0);
        return Some(knob("Generator", 0.0, most as f32, 0.0, Whole));
    }
    let k = id.checked_sub(p::OWN_FIRST)?;
    let g = throat::all().find(|g| g.number == (k / p::OWN_EACH) as usize)?;
    g.knobs.get((k % p::OWN_EACH) as usize).copied()
}

/// Where every parameter stands.
#[derive(Clone)]
pub struct Values(Box<[f32; p::COUNT]>);

impl Default for Values {
    fn default() -> Self {
        let mut v = Box::new([0.0; p::COUNT]);
        for (id, v) in v.iter_mut().enumerate() {
            *v = about(id as u32).map_or(0.0, |k| k.rest);
        }
        Self(v)
    }
}

impl Values {
    pub fn get(&self, id: u32) -> f32 {
        self.0.get(id as usize).copied().unwrap_or(0.0)
    }

    /// Whether anything is different for it.
    pub fn set(&mut self, id: u32, value: f32) -> bool {
        let Some(k) = about(id).filter(|_| value.is_finite()) else {
            return false;
        };
        let value = match k.dial {
            Whole | Pick(_) => value.round(),
            _ => value,
        }
        .clamp(k.min, k.max);
        let slot = &mut self.0[id as usize];
        std::mem::replace(slot, value) != value
    }

    pub fn infos(&self) -> Vec<ParamInfo> {
        let info = |id: u32, section: &str, k: Knob| {
            let p = ParamInfo::new(id, k.name, k.min, k.max, self.get(id)).with_default(k.rest);
            let p = match k.dial {
                Line => p,
                Log => p.log(),
                Whole => p.step(),
                Pick(names) => {
                    ParamInfo::choice(id, k.name, names, self.get(id)).with_default(k.rest)
                }
            };
            p.in_section(section)
        };
        let mut out = Vec::new();
        for s in SPECS {
            out.push(info(s.id, s.section, s.knob));
            if s.id == p::VOLUME {
                let k = about(p::GENERATOR).expect("there are some");
                let names = throat::all().map(|g| (g.number as f32, g.name.into()));
                out.push(info(p::GENERATOR, s.section, k).named(names.collect()));
            }
        }
        for g in throat::all() {
            for (k, knob) in g.knobs.iter().enumerate() {
                out.push(info(own(g.number, k), g.name, *knob));
            }
        }
        out
    }
}

/// How long a phrase is to last.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Fit {
    Itself,
    Note,
    /// Seconds.
    Beats(f32),
}

/// Which notes one voice sings on through.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Legato {
    Never,
    Touching,
    /// Those that overlap as well.
    Over,
}

/// What the wheel, and modulation drawn on a note, do.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ModTo {
    Vibrato,
    Breath,
    Press,
    Rough,
    Open,
    Loudness,
}

/// Every parameter as the voices use it.
#[derive(Clone, Debug)]
pub struct Settings {
    pub volume: f32,
    pub generator: &'static Generator,
    pub sings: bool,
    /// Semitones.
    pub tune: f32,
    pub velocity: f32,
    pub voices: usize,
    pub singers: usize,
    pub scatter: f32,
    pub width: f32,
    pub body: Body,
    /// The note number of the speaker's own pitch.
    pub pitch: f32,
    pub drift: f32,
    pub speed: f32,
    pub expression: f32,
    pub by_key: bool,
    pub fit: Fit,
    pub stops: bool,
    /// Semitones.
    pub vibrato: f32,
    pub vibrato_rate: f32,
    pub vibrato_wait: f32,
    pub glide: f32,
    pub scoop: f32,
    pub legato: Legato,
    /// The glide is for an octave, and as much shorter as a step is smaller.
    pub glide_by_size: bool,
    /// A vowel that is held through a note moves before its beat.
    pub glide_ahead: bool,
    pub vibrato_fade: f32,
    /// -1 dies away to 1 grows.
    pub swell: f32,
    pub fall: f32,
    pub mod_to: ModTo,
    /// How much the velocity is how hard it is sung.
    pub effort: f32,
    pub early: bool,
    pub consonants: f32,
    pub attack: f32,
    pub release: f32,
    pub steps: bool,
    pub low_cut: f32,
    pub high_cut: f32,
    pub own: [f32; OWN],
    /// How people are to sing, if it is people.
    pub way: Option<Way>,
}

impl Settings {
    /// `tempo` is in quarter notes a minute.
    pub fn read(v: &Values, tempo: f64) -> Settings {
        let percent = |id: u32| v.get(id) / 100.0;
        let number = v.get(p::GENERATOR) as usize;
        let generator = throat::generator(number);
        let own: [f32; OWN] = std::array::from_fn(|k| v.get(own(generator.number, k)));
        let common = Common {
            glide: v.get(p::GLIDE),
            scatter: percent(p::SCATTER),
            drift: percent(p::DRIFT),
            width: percent(p::WIDTH),
        };
        Settings {
            volume: crate::db2lin(v.get(p::VOLUME)),
            generator,
            sings: v.get(p::MODE) > 0.5,
            tune: v.get(p::TRANSPOSE) + percent(p::TUNE),
            velocity: percent(p::VELOCITY),
            voices: v.get(p::VOICES) as usize,
            singers: v.get(p::SINGERS) as usize,
            scatter: percent(p::SCATTER),
            width: percent(p::WIDTH),
            body: Body {
                size: percent(p::SIZE),
                breath: percent(p::BREATH),
                whisper: percent(p::WHISPER),
                // A little of it is what tells a voice from an organ.
                rough: (percent(p::ROUGH) + 0.08 * (4.0 * percent(p::DRIFT)).min(1.0)).min(1.0),
                press: percent(p::PRESS),
                open: v.get(p::OPEN),
            },
            pitch: 69.0 + 12.0 * (v.get(p::PITCH) / 440.0).log2(),
            drift: percent(p::DRIFT),
            speed: percent(p::SPEED),
            expression: percent(p::EXPRESSION),
            by_key: v.get(p::PITCH_FROM) > 0.5,
            fit: match v.get(p::FIT) as u32 {
                1 => Fit::Note,
                2 => Fit::Beats(v.get(p::BEATS) * 60.0 / tempo.clamp(10.0, 1000.0) as f32),
                _ => Fit::Itself,
            },
            stops: v.get(p::KEY_UP) > 0.5,
            vibrato: percent(p::VIBRATO),
            vibrato_rate: v.get(p::VIBRATO_RATE),
            vibrato_wait: v.get(p::VIBRATO_WAIT),
            glide: v.get(p::GLIDE),
            scoop: v.get(p::SCOOP),
            legato: match v.get(p::LEGATO) as u32 {
                0 => Legato::Never,
                1 => Legato::Touching,
                _ => Legato::Over,
            },
            glide_by_size: v.get(p::GLIDE_BY) > 0.5,
            glide_ahead: v.get(p::GLIDE_AT) > 0.5,
            vibrato_fade: v.get(p::VIBRATO_FADE),
            swell: percent(p::SWELL),
            fall: v.get(p::FALL),
            mod_to: match v.get(p::MOD_TO) as u32 {
                0 => ModTo::Vibrato,
                1 => ModTo::Breath,
                2 => ModTo::Press,
                3 => ModTo::Rough,
                4 => ModTo::Open,
                _ => ModTo::Loudness,
            },
            effort: percent(p::EFFORT),
            early: v.get(p::EARLY) > 0.5,
            consonants: percent(p::CONSONANTS),
            attack: v.get(p::ATTACK),
            release: v.get(p::RELEASE),
            steps: v.get(p::STEPS) > 0.5,
            low_cut: v.get(p::LOW_CUT),
            high_cut: v.get(p::HIGH_CUT),
            way: Way::read(generator.number, &own, common),
            own,
        }
    }
}
