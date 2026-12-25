//! **How they are to sing**: the settings of the five generators that are
//! people, as the people use them.

use super::super::params::{knob, Dial, Knob, SWITCH};
use super::person::{Kind, ALTO, BASS, CHILD, DEEP, SOPRANO, TENOR};
use super::scale::{Scale, KEYS, SCALES};
use super::tune::Pull;
use super::MOST;

/// The generators' numbers. **Permanent.**
pub const PERSON: usize = 13;
pub const VOCODED: usize = 14;
pub const TUNED: usize = 15;
pub const CHOIR: usize = 16;
pub const BACKING: usize = 17;

/// How the folds are used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Register {
    /// As the note asks for.
    Any,
    Chest,
    Mix,
    Falsetto,
    Belt,
}

const REGISTERS: Dial = Dial::Pick(&["as the note has it", "chest", "mix", "falsetto", "belt"]);

fn register(v: f32) -> Register {
    use Register::*;
    [Any, Chest, Mix, Falsetto, Belt][(v.max(0.0) as usize).min(4)]
}

/// How far one line of a harmony is from the one that is played.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part {
    /// Semitones.
    By(i32),
    /// Steps of the scale.
    Steps(i32),
    /// Those, in falsetto.
    High(i32),
}

impl Part {
    /// Semitones from a note that is written.
    pub fn from(&self, note: f32, scale: &Scale) -> f32 {
        match *self {
            Part::By(n) => n as f32,
            Part::Steps(n) | Part::High(n) => scale.steps(note.round() as i32, n) as f32,
        }
    }
}

use Part::*;

/// What can be sung around a line.
pub const STACKS: [(&str, &[Part]); 12] = [
    ("the line alone", &[By(0)]),
    ("octave under", &[By(0), By(-12)]),
    ("octaves", &[By(0), By(-12), By(12)]),
    ("third over", &[By(0), Steps(2)]),
    ("third under", &[By(0), Steps(-2)]),
    ("fifth over", &[By(0), Steps(4)]),
    ("third and fifth", &[By(0), Steps(2), Steps(4)]),
    ("third and sixth under", &[By(0), Steps(-2), Steps(-5)]),
    ("fifth and octave", &[By(0), Steps(4), By(12)]),
    (
        "a chord round it",
        &[By(0), Steps(-3), Steps(2), Steps(4), By(-12)],
    ),
    ("falsetto on top", &[By(0), High(7), High(9)]),
    (
        "the whole house",
        &[By(0), By(-12), Steps(-3), Steps(2), High(4), High(7)],
    ),
];
const STACK_NAMES: [&str; 12] = {
    let mut names = [""; 12];
    let mut k = 0;
    while k < 12 {
        names[k] = STACKS[k].0;
        k += 1;
    }
    names
};

/// Who sings in a choir.
pub const WHO: [(&str, &[Kind]); 9] = [
    ("whoever can reach it", &[SOPRANO, ALTO, TENOR, BASS]),
    ("sopranos", &[SOPRANO]),
    ("altos", &[ALTO]),
    ("tenors", &[TENOR]),
    ("basses", &[BASS]),
    ("children", &[CHILD]),
    ("women", &[SOPRANO, ALTO]),
    ("men", &[TENOR, BASS]),
    ("men, very low", &[TENOR, BASS, DEEP]),
];
const WHO_NAMES: [&str; 9] = {
    let mut names = [""; 9];
    let mut k = 0;
    while k < 9 {
        names[k] = WHO[k].0;
        k += 1;
    }
    names
};

/// What a vocoder's bands are given to shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wave {
    Saw,
    Pulse,
    Saws,
    Noise,
    /// A saw and what is an octave under it.
    Deep,
}

/// The vocoder.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vocoder {
    pub wave: Wave,
    /// No bands at all: the wave goes through the throat itself, on a hose.
    pub hose: bool,
    pub bands: usize,
    /// Seconds.
    pub follow: f32,
    /// Semitones the bands that speak are over those that listen.
    pub shift: f32,
    pub hiss: f32,
    pub wide: f32,
    /// Semitones from end to end of many saws.
    pub apart: f32,
    /// Whatever it is saying now, it goes on saying.
    pub frozen: bool,
    /// One pitch, whatever is played.
    pub robot: bool,
}

/// Every setting as it is used.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Way {
    /// How many times the line is sung, and the lines there are.
    pub doubles: usize,
    pub lines: &'static [Part],
    /// How loud the ones beside the first are.
    pub others: f32,
    pub who: Option<&'static [Kind]>,
    pub scale: Scale,
    /// 0 for a machine to 1 for amateurs.
    pub loose: f32,
    /// How many times as far out of tune as they would be.
    pub out: f32,
    pub width: f32,
    pub register: Register,
    /// 0 for a man's folds to 1 for a woman's.
    pub thin: f32,
    pub age: f32,
    pub ring: f32,
    pub fry: f32,
    pub close: f32,
    /// How much of the hisses and the bursts is left out.
    pub soft: f32,
    /// Whether the mouth opens for a note that is higher than its vowel.
    pub opens: f32,
    pub overshoot: f32,
    /// Semitones a note may be begun under.
    pub scoops: f32,
    pub glide: f32,
    /// How loud those of the men are who sing a low note an octave lower.
    pub under: f32,
    /// Semitones the throat is moved.
    pub throat: f32,
    pub pull: Option<Pull>,
    pub vocoder: Option<Vocoder>,
    pub shout: f32,
}

impl Way {
    pub fn many(&self) -> usize {
        (self.doubles * self.lines.len()).clamp(1, MOST)
    }

    pub fn line(&self, part: usize) -> Part {
        self.lines.get(part).copied().unwrap_or(By(0))
    }
}

/// The person's own settings, by place.
pub mod person {
    pub const REGISTER: usize = 0;
    pub const FOLDS: usize = 1;
    pub const AGE: usize = 2;
    pub const RING: usize = 3;
    pub const FRY: usize = 4;
    pub const CLOSE: usize = 5;
    pub const SOFT: usize = 6;
    pub const OPENS: usize = 7;
    pub const OVERSHOOT: usize = 8;
}

/// The vocoded one's.
pub mod vocoded {
    pub const WAY: usize = 0;
    pub const WAVE: usize = 1;
    pub const BANDS: usize = 2;
    pub const FOLLOW: usize = 3;
    pub const SHIFT: usize = 4;
    pub const HISS: usize = 5;
    pub const WIDE: usize = 6;
    pub const APART: usize = 7;
    pub const FREEZE: usize = 8;
    pub const PLAYS: usize = 9;
    pub const FOLDS: usize = 10;
}

/// The tuned one's.
pub mod tuned {
    pub const SLOW: usize = 0;
    pub const TO: usize = 1;
    pub const KEY: usize = 2;
    pub const SCALE: usize = 3;
    pub const FLEX: usize = 4;
    pub const HUMANE: usize = 5;
    pub const THROAT_GOES: usize = 6;
    pub const THROAT: usize = 7;
    pub const OUT: usize = 8;
    pub const STACK: usize = 9;
    pub const OTHERS: usize = 10;
    pub const DOUBLES: usize = 11;
    pub const FOLDS: usize = 12;
    pub const CLOSE: usize = 13;
    pub const REGISTER: usize = 14;
}

/// The choir's.
pub mod choir {
    pub const SINGERS: usize = 0;
    pub const WHO: usize = 1;
    pub const REGISTER: usize = 2;
    pub const RING: usize = 3;
    pub const SOFT: usize = 4;
    pub const CLOSE: usize = 5;
    pub const OPENS: usize = 6;
    pub const UNDER: usize = 7;
    pub const SCOOPS: usize = 8;
}

/// The backing singers'.
pub mod backing {
    pub const STACK: usize = 0;
    pub const DOUBLES: usize = 1;
    pub const KEY: usize = 2;
    pub const SCALE: usize = 3;
    pub const OTHERS: usize = 4;
    pub const FOLDS: usize = 5;
    pub const REGISTER: usize = 6;
    pub const SOFT: usize = 7;
    pub const CLOSE: usize = 8;
    pub const SHOUT: usize = 9;
    pub const SCOOPS: usize = 10;
    pub const TUNED: usize = 11;
}

const FOLDS: Knob = knob("Man to woman", 0.0, 1.0, 0.0, Dial::Line);
const CLOSE: Knob = knob("Closeness", 0.0, 1.0, 0.25, Dial::Line);
const KEY: Knob = knob("Key", 0.0, 11.0, 0.0, Dial::Pick(&KEYS));
const SCALE: Knob = knob("Scale", 0.0, 8.0, 1.0, Dial::Pick(&SCALES));
const STACK: Knob = knob("Harmony", 0.0, 11.0, 0.0, Dial::Pick(&STACK_NAMES));
const REGISTER: Knob = knob("Register", 0.0, 4.0, 0.0, REGISTERS);

pub const PERSON_KNOBS: &[Knob] = &[
    REGISTER,
    FOLDS,
    knob("Years", 5.0, 95.0, 30.0, Dial::Line),
    knob("Singer's ring", 0.0, 1.0, 0.3, Dial::Line),
    knob("Creak at the ends", 0.0, 1.0, 0.35, Dial::Line),
    CLOSE,
    knob("Soft consonants", 0.0, 1.0, 0.0, Dial::Line),
    knob("Opens for high notes", 0.0, 1.0, 1.0, Dial::Line),
    knob("Overshoot", 0.0, 2.0, 1.0, Dial::Line),
];

pub const VOCODED_KNOBS: &[Knob] = &[
    knob(
        "Through",
        0.0,
        1.0,
        0.0,
        Dial::Pick(&["bands", "a hose in the mouth"]),
    ),
    knob(
        "Carrier",
        0.0,
        4.0,
        2.0,
        Dial::Pick(&["saw", "pulse", "many saws", "noise", "saw and sub"]),
    ),
    knob("Bands", 8.0, 40.0, 24.0, Dial::Whole),
    knob("Follow", 0.001, 1.0, 0.008, Dial::Log),
    knob("Moved", -24.0, 24.0, 0.0, Dial::Line),
    knob("Sibilants", 0.0, 2.0, 1.0, Dial::Line),
    knob("Width", 0.3, 3.0, 1.0, Dial::Log),
    knob("Apart", 0.0, 2.0, 0.3, Dial::Line),
    knob("Freeze", 0.0, 1.0, 0.0, SWITCH),
    knob(
        "Carrier plays",
        0.0,
        1.0,
        0.0,
        Dial::Pick(&["the keys", "one pitch"]),
    ),
    FOLDS,
];

pub const TUNED_KNOBS: &[Knob] = &[
    knob("Retune", 0.0, 0.4, 0.0, Dial::Line),
    knob(
        "Pulled to",
        0.0,
        1.0,
        0.0,
        Dial::Pick(&["the notes", "the scale"]),
    ),
    KEY,
    SCALE,
    knob("Flex", 0.0, 1.0, 0.0, Dial::Line),
    knob("Humanise", 0.0, 1.0, 0.0, Dial::Line),
    knob("Throat goes along", 0.0, 1.0, 0.3, Dial::Line),
    knob("Throat", -12.0, 12.0, 0.0, Dial::Line),
    knob("Out of tune", 0.0, 4.0, 1.5, Dial::Line),
    STACK,
    knob("Harmony's level", 0.0, 1.0, 0.6, Dial::Line),
    knob("Doubles", 1.0, 4.0, 1.0, Dial::Whole),
    FOLDS,
    CLOSE,
    REGISTER,
];

pub const CHOIR_KNOBS: &[Knob] = &[
    knob("Singers a note", 1.0, MOST as f32, 8.0, Dial::Whole),
    knob("Who", 0.0, 8.0, 0.0, Dial::Pick(&WHO_NAMES)),
    REGISTER,
    knob("Singer's ring", 0.0, 1.0, 0.3, Dial::Line),
    knob("Soft consonants", 0.0, 1.0, 0.3, Dial::Line),
    knob("Closeness", 0.0, 1.0, 0.0, Dial::Line),
    knob("Opens for high notes", 0.0, 1.0, 1.0, Dial::Line),
    knob("Octave under", 0.0, 1.0, 0.0, Dial::Line),
    knob("Scoops", 0.0, 3.0, 0.0, Dial::Line),
];

pub const BACKING_KNOBS: &[Knob] = &[
    knob("Harmony", 0.0, 11.0, 6.0, Dial::Pick(&STACK_NAMES)),
    knob("Times each is sung", 1.0, 6.0, 2.0, Dial::Whole),
    KEY,
    SCALE,
    knob("Harmony's level", 0.0, 1.0, 0.85, Dial::Line),
    knob("Man to woman", 0.0, 1.0, 1.0, Dial::Line),
    REGISTER,
    knob("Soft consonants", 0.0, 1.0, 0.6, Dial::Line),
    knob("Closeness", 0.0, 1.0, 0.5, Dial::Line),
    knob("Shout", 0.0, 1.0, 0.0, Dial::Line),
    knob("Scoops", 0.0, 3.0, 0.15, Dial::Line),
    knob("Tuned", 0.0, 1.0, 0.0, Dial::Line),
];

/// Whether a generator is people, who come in their own numbers.
pub fn is_people(number: usize) -> bool {
    (PERSON..=BACKING).contains(&number)
}

/// How many sing one note, of a generator with these settings of its own.
pub fn many(number: usize, own: &[f32]) -> usize {
    let common = Common {
        glide: 0.0,
        scatter: 0.0,
        drift: 0.0,
        width: 0.0,
    };
    Way::read(number, own, common).map_or(1, |w| w.many())
}

/// What all of them have in common.
#[derive(Clone, Copy, Debug)]
pub struct Common {
    pub glide: f32,
    /// 0 to 1: how unlike each other several are, and how unsteady one is.
    pub scatter: f32,
    pub drift: f32,
    pub width: f32,
}

impl Way {
    /// `None` for a generator that is not people.
    pub fn read(number: usize, own: &[f32], c: Common) -> Option<Way> {
        let at = |k: usize| own.get(k).copied().unwrap_or(0.0);
        let plain = Way {
            doubles: 1,
            lines: STACKS[0].1,
            others: 1.0,
            who: None,
            scale: Scale::EVERY,
            // One alone is as steady as they are asked to be; several as much
            // alike.
            loose: (2.0 * c.drift).min(1.0),
            out: 1.0,
            width: c.width,
            register: Register::Any,
            thin: 0.0,
            age: 30.0,
            ring: 0.0,
            fry: 0.0,
            close: 0.25,
            soft: 0.0,
            opens: 1.0,
            overshoot: 1.0,
            scoops: 0.0,
            glide: c.glide,
            under: 0.0,
            throat: 0.0,
            pull: None,
            vocoder: None,
            shout: 0.0,
        };
        let stack = |v: f32| STACKS[(v.max(0.0) as usize).min(STACKS.len() - 1)].1;
        Some(match number {
            PERSON => Way {
                register: register(at(person::REGISTER)),
                thin: at(person::FOLDS),
                age: at(person::AGE),
                ring: at(person::RING),
                fry: at(person::FRY),
                close: at(person::CLOSE),
                soft: at(person::SOFT),
                opens: at(person::OPENS),
                overshoot: at(person::OVERSHOOT),
                ..plain
            },
            VOCODED => {
                use vocoded as v;
                let waves = [Wave::Saw, Wave::Pulse, Wave::Saws, Wave::Noise, Wave::Deep];
                Way {
                    thin: at(v::FOLDS),
                    // The microphone hears a synthesiser.
                    close: 0.0,
                    vocoder: Some(Vocoder {
                        hose: at(v::WAY) > 0.5,
                        wave: waves[(at(v::WAVE).max(0.0) as usize).min(4)],
                        bands: (at(v::BANDS) as usize).clamp(4, 40),
                        follow: at(v::FOLLOW),
                        shift: at(v::SHIFT),
                        hiss: at(v::HISS),
                        wide: at(v::WIDE).max(0.1),
                        apart: at(v::APART),
                        frozen: at(v::FREEZE) > 0.5,
                        robot: at(v::PLAYS) > 0.5,
                    }),
                    ..plain
                }
            }
            TUNED => {
                use tuned as t;
                let lines = stack(at(t::STACK));
                let scale = Scale::new(at(t::KEY), at(t::SCALE));
                Way {
                    doubles: (at(t::DOUBLES) as usize).max(1),
                    lines,
                    others: at(t::OTHERS),
                    scale,
                    // It is for singers who need it.
                    loose: (0.35 + c.drift).min(1.0),
                    out: at(t::OUT),
                    scoops: 0.5 * at(t::OUT),
                    thin: at(t::FOLDS),
                    close: at(t::CLOSE),
                    register: register(at(t::REGISTER)),
                    ring: 0.15,
                    throat: at(t::THROAT),
                    pull: Some(Pull {
                        slow: at(t::SLOW),
                        to: (at(t::TO) > 0.5).then_some(scale),
                        flex: at(t::FLEX),
                        humane: at(t::HUMANE),
                        throat: at(t::THROAT_GOES),
                    }),
                    ..plain
                }
            }
            CHOIR => Way {
                doubles: (at(choir::SINGERS) as usize).clamp(1, MOST),
                who: Some(WHO[(at(choir::WHO).max(0.0) as usize).min(WHO.len() - 1)].1),
                loose: c.scatter,
                register: register(at(choir::REGISTER)),
                ring: at(choir::RING),
                soft: at(choir::SOFT),
                close: at(choir::CLOSE),
                opens: at(choir::OPENS),
                under: at(choir::UNDER),
                scoops: at(choir::SCOOPS),
                ..plain
            },
            BACKING => {
                use backing as b;
                let lines = stack(at(b::STACK));
                let tuned = at(b::TUNED);
                Way {
                    doubles: (at(b::DOUBLES) as usize).clamp(1, MOST / lines.len()),
                    lines,
                    others: at(b::OTHERS),
                    scale: Scale::new(at(b::KEY), at(b::SCALE)),
                    loose: c.scatter,
                    thin: at(b::FOLDS),
                    register: register(at(b::REGISTER)),
                    soft: at(b::SOFT),
                    close: at(b::CLOSE),
                    shout: at(b::SHOUT),
                    scoops: at(b::SCOOPS),
                    pull: (tuned > 0.0).then_some(Pull {
                        slow: 0.25 * (1.0 - tuned) * (1.0 - tuned),
                        to: None,
                        flex: 0.0,
                        humane: 0.0,
                        throat: 0.0,
                    }),
                    ..plain
                }
            }
            _ => return None,
        })
    }
}
