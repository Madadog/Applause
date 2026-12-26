//! **The settings of the pitch corrector**, their numbers, and what they come
//! to.

use applause_plugin::ParamInfo;

use super::scale::{Notes, Say, SCALES};
use super::singer::Throat;
use super::steer::Manner;
use crate::effects::common::db2lin;

/// The numbers. They are for ever, and in groups with room in each.
pub mod param {
    pub const CHARACTER: u32 = 0;
    pub const LATENCY: u32 = 1;

    pub const SPEED: u32 = 10;
    pub const HUMANISE: u32 = 11;
    pub const FLEX: u32 = 12;
    pub const GLIDE: u32 = 13;

    pub const KEY: u32 = 20;
    pub const SCALE: u32 = 21;
    pub const REFERENCE: u32 = 22;
    pub const RANGE: u32 = 23;
    pub const FROM: u32 = 24;
    pub const OCTAVES: u32 = 25;
    pub const UNPLAYED: u32 = 26;
    pub const TRANSPOSE: u32 = 27;
    pub const OCTAVE: u32 = 28;

    /// C, and the eleven above it after it.
    pub const NOTE: u32 = 30;

    pub const FORMANT: u32 = 50;
    pub const FORMANTS: u32 = 51;
    pub const THROAT: u32 = 52;
    pub const BREATH: u32 = 53;

    pub const VIBRATO: u32 = 60;
    pub const DEPTH: u32 = 61;
    pub const RATE: u32 = 62;
    pub const ONSET: u32 = 63;

    pub const CARRIER: u32 = 70;
    pub const UNISON: u32 = 71;
    pub const DETUNE: u32 = 72;
    pub const HISS: u32 = 73;
    pub const WIDTH: u32 = 74;

    /// The first harmony voice; each of the others is ten on.
    pub const HARMONY: u32 = 80;
    pub const VOICES: usize = 4;
    pub const PART: u32 = 0;
    pub const LEVEL: u32 = 1;
    pub const PAN: u32 = 2;
    pub const COLOUR: u32 = 3;
    pub const LOOSE: u32 = 4;

    pub const MIX: u32 = 120;
    pub const LEAD: u32 = 121;
    pub const OUTPUT: u32 = 122;
}

/// How the voice is made.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Character {
    Early,
    #[default]
    Modern,
    Robot,
}

pub const CHARACTERS: [&str; 3] = ["Early", "Modern", "Robot"];

/// Whose voice it is: the lowest and the highest there is to listen for, in Hz.
pub const RANGES: [(&str, [f32; 2]); 5] = [
    ("Any voice", [65.0, 1_100.0]),
    ("Low", [45.0, 420.0]),
    ("Middle", [90.0, 760.0]),
    ("High", [160.0, 1_300.0]),
    ("Instrument", [45.0, 2_000.0]),
];

/// What a harmony voice sings.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Part {
    #[default]
    None,
    /// So many notes of the scale from the lead, which is so many semitones or
    /// thereabouts.
    Along(i32, f32),
    Octave(i32),
    /// The note held, counted from the bottom.
    Played(usize),
}

pub const PARTS: [(&str, Part); 16] = [
    ("Off", Part::None),
    ("Octave down", Part::Octave(-1)),
    ("Sixth down", Part::Along(-5, -8.4)),
    ("Fifth down", Part::Along(-4, -7.0)),
    ("Fourth down", Part::Along(-3, -5.0)),
    ("Third down", Part::Along(-2, -3.6)),
    ("The same note", Part::Octave(0)),
    ("Third up", Part::Along(2, 3.6)),
    ("Fourth up", Part::Along(3, 5.0)),
    ("Fifth up", Part::Along(4, 7.0)),
    ("Sixth up", Part::Along(5, 8.6)),
    ("Octave up", Part::Octave(1)),
    ("Played, lowest", Part::Played(0)),
    ("Played, second", Part::Played(1)),
    ("Played, third", Part::Played(2)),
    ("Played, fourth", Part::Played(3)),
];

pub const NOTE_NAMES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

/// What the robot has for a voice.
pub const CARRIERS: [&str; 5] = ["Bright", "Saw", "Square", "Dark", "Whisper"];

/// What becomes of the voice when notes are to be played and none is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Unplayed {
    #[default]
    Scale,
    Leave,
    Last,
}

/// Every one of them, as an editor lists them.
pub fn infos() -> Vec<ParamInfo> {
    use param::*;
    let scales: Vec<&str> = SCALES.iter().map(|s| s.0).collect();
    let ranges: Vec<&str> = RANGES.iter().map(|r| r.0).collect();
    let parts: Vec<&str> = PARTS.iter().map(|p| p.0).collect();
    let mut all = Vec::new();
    let mut add = |section: &str, info: ParamInfo| all.push(info.in_section(section));
    let plain = ParamInfo::new;
    let choice = ParamInfo::choice;

    add("Voice", choice(CHARACTER, "character", &CHARACTERS, 1.0));
    add(
        "Voice",
        choice(LATENCY, "latency", &["Mixing", "Playing live"], 0.0),
    );
    add("Voice", choice(RANGE, "singer", &ranges, 0.0));

    add("Retune", plain(SPEED, "retune speed ms", 0.0, 400.0, 25.0));
    add("Retune", plain(HUMANISE, "humanise %", 0.0, 100.0, 20.0));
    add("Retune", plain(FLEX, "flex cents", 0.0, 50.0, 0.0));
    add("Retune", plain(GLIDE, "note glide ms", 0.0, 250.0, 0.0));

    add("Notes", choice(KEY, "key", &NOTE_NAMES, 0.0));
    add("Notes", choice(SCALE, "scale", &scales, 0.0));
    add(
        "Notes",
        choice(FROM, "notes from", &["The scale", "Side-chain"], 0.0),
    );
    add(
        "Notes",
        choice(
            OCTAVES,
            "played notes",
            &["As played", "In any octave"],
            1.0,
        ),
    );
    add(
        "Notes",
        choice(
            UNPLAYED,
            "with none played",
            &["The scale", "Leave alone", "The last one"],
            0.0,
        ),
    );
    add(
        "Notes",
        plain(REFERENCE, "reference Hz", 400.0, 480.0, 440.0),
    );
    add(
        "Notes",
        ParamInfo::stepped(OCTAVE, "octave", -2.0, 2.0, 0.0),
    );
    add("Notes", plain(TRANSPOSE, "transpose", -12.0, 12.0, 0.0));
    let says = ["As the scale", "Tune to it", "Pass over", "Leave alone"];
    for (k, name) in NOTE_NAMES.iter().enumerate() {
        add("Keys", choice(NOTE + k as u32, name, &says, 0.0));
    }

    add("Throat", plain(FORMANT, "formant", -12.0, 12.0, 0.0));
    add(
        "Throat",
        choice(FORMANTS, "formants", &["Stay", "Go with the pitch"], 0.0),
    );
    add("Throat", plain(THROAT, "throat %", -100.0, 100.0, 0.0));
    add("Throat", plain(BREATH, "breath %", 0.0, 100.0, 0.0));

    add(
        "Vibrato",
        plain(VIBRATO, "own vibrato %", -100.0, 200.0, 0.0),
    );
    add(
        "Vibrato",
        plain(DEPTH, "vibrato depth cents", 0.0, 100.0, 0.0),
    );
    add("Vibrato", plain(RATE, "vibrato rate Hz", 3.0, 9.0, 5.5));
    add(
        "Vibrato",
        plain(ONSET, "vibrato after ms", 0.0, 1_500.0, 350.0),
    );

    add("Robot", choice(CARRIER, "carrier", &CARRIERS, 0.0));
    add("Robot", ParamInfo::stepped(UNISON, "unison", 1.0, 5.0, 1.0));
    add("Robot", plain(DETUNE, "detune cents", 0.0, 60.0, 15.0));
    add("Robot", plain(HISS, "hiss %", 0.0, 100.0, 70.0));
    add("Robot", plain(WIDTH, "width %", 0.0, 100.0, 50.0));

    for v in 0..VOICES as u32 {
        let at = HARMONY + 10 * v;
        let section = format!("Harmony {}", v + 1);
        let pan = [-0.5, 0.5, -0.9, 0.9][v as usize];
        add(&section, choice(at + PART, "sings", &parts, 0.0));
        add(&section, plain(at + LEVEL, "level dB", -40.0, 6.0, -6.0));
        add(&section, plain(at + PAN, "pan", -1.0, 1.0, pan));
        add(&section, plain(at + COLOUR, "formant", -12.0, 12.0, 0.0));
        add(&section, plain(at + LOOSE, "humanise %", 0.0, 100.0, 40.0));
    }

    add("Output", plain(MIX, "mix", 0.0, 1.0, 1.0));
    add("Output", plain(LEAD, "lead dB", -60.0, 6.0, 0.0));
    add("Output", plain(OUTPUT, "output dB", -24.0, 24.0, 0.0));
    all
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Harmony {
    pub part: Part,
    pub gain: [f32; 2],
    pub formant: f32,
    pub loose: f32,
}

/// What they come to, in the units they are used in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub character: Character,
    pub manner: Manner,
    pub notes: Notes,
    /// How many notes the scale has.
    pub steps: u32,
    pub reference: f32,
    pub range: [f32; 2],
    pub played: bool,
    pub any_octave: bool,
    pub unplayed: Unplayed,
    /// Semitones, the octaves among them.
    pub transpose: f32,
    pub throat: Throat,
    pub breath: f32,
    pub carrier: usize,
    pub unison: usize,
    pub detune: f32,
    pub hiss: f32,
    pub width: f32,
    pub harmony: [Harmony; param::VOICES],
    pub mix: f32,
    pub lead: f32,
    pub output: f32,
}

/// The settings as they were put, by number.
pub struct Panel {
    pub infos: Vec<ParamInfo>,
    values: Vec<f32>,
    /// Where each number is in the list.
    at: [u8; 128],
}

impl Default for Panel {
    fn default() -> Self {
        let infos = infos();
        let mut at = [u8::MAX; 128];
        for (k, info) in infos.iter().enumerate() {
            at[info.id as usize] = k as u8;
        }
        Self {
            values: infos.iter().map(|i| i.value).collect(),
            infos,
            at,
        }
    }
}

impl Panel {
    /// As an editor is to be told them.
    pub fn told(&self) -> Vec<ParamInfo> {
        let all = self.infos.iter().zip(&self.values);
        all.map(|(i, v)| ParamInfo {
            value: *v,
            ..i.clone()
        })
        .collect()
    }

    /// Put one somewhere. Whether that is somewhere else than it was.
    pub fn put(&mut self, id: u32, value: f32) -> bool {
        let Some(k) = self.at.get(id as usize).copied().filter(|k| *k != u8::MAX) else {
            return false;
        };
        if !value.is_finite() {
            return false;
        }
        let info = &self.infos[k as usize];
        let value = value.clamp(info.min, info.max);
        let value = if info.stepped { value.round() } else { value };
        std::mem::replace(&mut self.values[k as usize], value) != value
    }

    pub fn get(&self, id: u32) -> f32 {
        self.values[self.at[id as usize] as usize]
    }

    pub fn read(&self) -> Settings {
        use param::*;
        let v = |id| self.get(id);
        let says = std::array::from_fn(|k| Say::from(v(NOTE + k as u32)));
        let semis = |x: f32| 2f32.powf(x / 12.0);
        let off = |db: f32, floor: f32| if db <= floor { 0.0 } else { db2lin(db) };
        let harmony = std::array::from_fn(|k| {
            let at = HARMONY + 10 * k as u32;
            let pan = v(at + PAN);
            let loud = off(v(at + LEVEL), -40.0);
            Harmony {
                part: PARTS[v(at + PART) as usize].1,
                gain: [loud * (1.0 - pan).min(1.0), loud * (1.0 + pan).min(1.0)],
                formant: semis(v(at + COLOUR)),
                loose: v(at + LOOSE) * 0.01,
            }
        });
        Settings {
            character: match v(CHARACTER) as u32 {
                0 => Character::Early,
                1 => Character::Modern,
                _ => Character::Robot,
            },
            manner: Manner {
                speed: v(SPEED) * 1e-3,
                humanise: v(HUMANISE) * 0.01,
                flex: v(FLEX) * 0.01,
                glide: v(GLIDE) * 1e-3,
                vibrato: v(VIBRATO) * 0.01,
                shake: v(DEPTH) * 0.01,
                rate: v(RATE),
                onset: v(ONSET) * 1e-3,
            },
            notes: Notes::new(v(KEY) as u8, v(SCALE) as usize, &says),
            steps: SCALES[v(SCALE) as usize].1.len() as u32,
            reference: v(REFERENCE),
            range: RANGES[v(RANGE) as usize].1,
            played: v(FROM) >= 0.5,
            any_octave: v(OCTAVES) >= 0.5,
            unplayed: match v(UNPLAYED) as u32 {
                0 => Unplayed::Scale,
                1 => Unplayed::Leave,
                _ => Unplayed::Last,
            },
            transpose: v(TRANSPOSE) + 12.0 * v(OCTAVE),
            throat: Throat {
                formant: semis(v(FORMANT)),
                // A long throat is a low one.
                low: semis(-0.04 * v(THROAT)),
                follows: v(FORMANTS) >= 0.5,
            },
            breath: v(BREATH) * 0.01,
            carrier: v(CARRIER) as usize,
            unison: v(UNISON) as usize,
            detune: v(DETUNE) * 0.01,
            hiss: v(HISS) * 0.01,
            width: v(WIDTH) * 0.01,
            harmony,
            mix: v(MIX),
            lead: off(v(LEAD), -60.0),
            output: db2lin(v(OUTPUT)),
        }
    }
}
