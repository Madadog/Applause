//! **The voices that come with it.**
//!
//! Each is a generator and where its numbers stand. They are named for what they
//! are or for the machine they come from, never for a person. Taking one leaves
//! the words alone, and how the keys play it: whether it speaks or sings, where
//! the pitch comes from, how long a phrase lasts.

use super::params::{param as p, Values};
use super::people::way::{self, backing, choir, person, tuned, vocoded};

/// One voice.
pub struct Sound {
    /// What it is listed under.
    pub kind: &'static str,
    pub name: &'static str,
    /// What is not as usual.
    pub sets: &'static [(u32, f32)],
    /// What it sings until somebody writes something: nothing for a voice that
    /// may as well speak.
    pub words: &'static str,
}

/// What can be sung without writing anything, to be picked: what it is called,
/// and what that is, a syllable to a note.
pub const VOCALISES: [(&str, &str); 14] = [
    ("ah", "ah"),
    ("ooh", "ooh"),
    ("oh", "oh"),
    ("mm", "mm"),
    ("ee", "ee"),
    ("la", "la la la la"),
    ("na na", "na na na na"),
    ("doo wop", "doo wop doo wop"),
    ("sha la la", "sha la la la"),
    ("hey", "hey"),
    ("whoa-oh", "whoa- oh"),
    ("yeah", "yeah"),
    ("ba da", "bah dah bah dah"),
    ("hallelujah", "hal- le- lu- jah"),
];

/// Whether nobody has written anything: `words` are what a synth begins with,
/// or were picked.
pub fn is_picked(words: &str) -> bool {
    let words = words.trim();
    words.is_empty() || VOCALISES.iter().any(|v| v.1 == words)
}

/// What a voice is not: how it is played.
const PLAYED: [u32; 7] = [
    p::MODE,
    p::PITCH_FROM,
    p::FIT,
    p::BEATS,
    p::KEY_UP,
    p::VOLUME,
    p::TRANSPOSE,
];

impl Sound {
    /// Every parameter there is but the ones that say how it is played.
    pub fn params(&self) -> Vec<(u32, f32)> {
        let mut v = Values::default();
        for &(id, x) in self.sets {
            v.set(id, x);
        }
        (v.infos().iter())
            .filter(|i| !PLAYED.contains(&i.id))
            .map(|i| (i.id, i.value))
            .collect()
    }

    pub fn named(name: &str) -> Option<&'static Sound> {
        SOUNDS.iter().find(|s| s.name == name)
    }
}

/// [`own`](super::params::own), worked out beforehand.
const fn o(generator: u32, setting: usize) -> u32 {
    p::OWN_FIRST + generator * p::OWN_EACH + setting as u32
}

const fn sound(kind: &'static str, name: &'static str, sets: &'static [(u32, f32)]) -> Sound {
    Sound {
        kind,
        name,
        sets,
        words: "",
    }
}

/// One for a voice that sings, and what.
const fn sung(
    kind: &'static str,
    name: &'static str,
    words: &'static str,
    sets: &'static [(u32, f32)],
) -> Sound {
    Sound {
        kind,
        name,
        sets,
        words,
    }
}

const PEOPLE: &str = "People of 1980";
const BOXES: &str = "Talking boxes";
const MACHINES: &str = "Machines";
const SINGERS: &str = "Singing machines";
const NOW: &str = "Voices of now";
const LEADS: &str = "Lead singers";
const PULLED: &str = "Tuned";
const BANDED: &str = "Vocoded";
const CHOIRS: &str = "Choirs";
const BEHIND: &str = "Backing vocals";

const PERSON: (u32, f32) = (p::GENERATOR, way::PERSON as f32);
const VOCODED: (u32, f32) = (p::GENERATOR, way::VOCODED as f32);
const TUNED: (u32, f32) = (p::GENERATOR, way::TUNED as f32);
const CHOIR: (u32, f32) = (p::GENERATOR, way::CHOIR as f32);
const BACKING: (u32, f32) = (p::GENERATOR, way::BACKING as f32);

/// One of a person's own, and the others'.
const fn one(setting: usize, v: f32) -> (u32, f32) {
    (o(way::PERSON as u32, setting), v)
}
const fn voc(setting: usize, v: f32) -> (u32, f32) {
    (o(way::VOCODED as u32, setting), v)
}
const fn tun(setting: usize, v: f32) -> (u32, f32) {
    (o(way::TUNED as u32, setting), v)
}
const fn cho(setting: usize, v: f32) -> (u32, f32) {
    (o(way::CHOIR as u32, setting), v)
}
const fn bac(setting: usize, v: f32) -> (u32, f32) {
    (o(way::BACKING as u32, setting), v)
}

/// Ten thousand samples and a hundred and fifty-six frames a second.
const BOX_RATE: (u32, f32) = (o(0, 0), 10_000.0);
const BOX_FRAMES: (u32, f32) = (o(0, 1), 156.0);

pub static SOUNDS: &[Sound] = &[
    sound(NOW, "Natural man", &[PERSON]),
    sound(
        NOW,
        "Natural woman",
        &[
            PERSON,
            one(person::FOLDS, 1.0),
            (p::SIZE, 86.0),
            (p::PITCH, 200.0),
            (p::BREATH, 8.0),
        ],
    ),
    sound(
        NOW,
        "Natural child",
        &[
            PERSON,
            one(person::FOLDS, 1.0),
            one(person::AGE, 8.0),
            one(person::FRY, 0.0),
            (p::SIZE, 73.0),
            (p::PITCH, 270.0),
            (p::SPEED, 92.0),
            (p::EXPRESSION, 125.0),
        ],
    ),
    sound(
        NOW,
        "Old woman",
        &[
            PERSON,
            one(person::FOLDS, 0.8),
            one(person::AGE, 84.0),
            (p::SIZE, 89.0),
            (p::PITCH, 178.0),
            (p::ROUGH, 18.0),
            (p::DRIFT, 45.0),
            (p::SPEED, 82.0),
        ],
    ),
    sound(
        NOW,
        "Late-night radio",
        &[
            PERSON,
            one(person::FRY, 0.8),
            one(person::CLOSE, 0.9),
            (p::SIZE, 106.0),
            (p::PITCH, 84.0),
            (p::BREATH, 12.0),
            (p::SPEED, 90.0),
            (p::EXPRESSION, 80.0),
        ],
    ),
    sound(
        NOW,
        "Close whisper",
        &[
            PERSON,
            one(person::FOLDS, 1.0),
            one(person::CLOSE, 1.0),
            (p::SIZE, 88.0),
            (p::WHISPER, 100.0),
            (p::SPEED, 88.0),
        ],
    ),
    sung(
        LEADS,
        "Ballad singer",
        "ooh",
        &[
            PERSON,
            one(person::FOLDS, 1.0),
            one(person::CLOSE, 0.7),
            one(person::RING, 0.1),
            (p::SIZE, 87.0),
            (p::PITCH, 200.0),
            (p::BREATH, 16.0),
            (p::VIBRATO, 28.0),
            (p::VIBRATO_WAIT, 0.5),
            (p::SCOOP, -0.6),
            (p::RELEASE, 0.2),
        ],
    ),
    sung(
        LEADS,
        "Rock belter",
        "yeah",
        &[
            PERSON,
            one(person::REGISTER, 4.0),
            one(person::RING, 0.5),
            (p::SIZE, 97.0),
            (p::PITCH, 140.0),
            (p::PRESS, 30.0),
            (p::ROUGH, 22.0),
            (p::VIBRATO, 40.0),
            (p::VIBRATO_WAIT, 0.45),
            (p::SCOOP, -1.2),
            (p::GLIDE, 0.06),
        ],
    ),
    sung(
        LEADS,
        "Opera tenor",
        "ah",
        &[
            PERSON,
            one(person::RING, 1.0),
            one(person::CLOSE, 0.0),
            (p::PITCH, 140.0),
            (p::PRESS, 12.0),
            (p::VIBRATO, 75.0),
            (p::VIBRATO_RATE, 5.7),
            (p::VIBRATO_WAIT, 0.15),
            (p::ATTACK, 0.04),
            (p::RELEASE, 0.15),
        ],
    ),
    sung(
        LEADS,
        "High soprano",
        "ah",
        &[
            PERSON,
            one(person::FOLDS, 1.0),
            one(person::RING, 0.6),
            one(person::CLOSE, 0.0),
            (p::SIZE, 83.0),
            (p::PITCH, 260.0),
            (p::VIBRATO, 70.0),
            (p::VIBRATO_RATE, 6.1),
            (p::VIBRATO_WAIT, 0.15),
            (p::ATTACK, 0.04),
            (p::RELEASE, 0.15),
        ],
    ),
    sung(
        LEADS,
        "Falsetto",
        "ooh",
        &[
            PERSON,
            one(person::REGISTER, 3.0),
            one(person::CLOSE, 0.6),
            (p::SIZE, 96.0),
            (p::PITCH, 220.0),
            (p::VIBRATO, 35.0),
            (p::RELEASE, 0.15),
        ],
    ),
    sung(
        PULLED,
        "Hard tuned",
        "oh",
        &[
            TUNED,
            tun(tuned::SLOW, 0.0),
            tun(tuned::OUT, 2.5),
            (p::VIBRATO, 45.0),
            (p::VIBRATO_WAIT, 0.25),
            (p::GLIDE, 0.12),
        ],
    ),
    sung(
        PULLED,
        "Radio pop",
        "ooh",
        &[
            TUNED,
            tun(tuned::SLOW, 0.035),
            tun(tuned::HUMANE, 0.5),
            tun(tuned::OUT, 1.0),
            tun(tuned::THROAT_GOES, 0.0),
            tun(tuned::FOLDS, 1.0),
            tun(tuned::CLOSE, 0.7),
            tun(tuned::DOUBLES, 2.0),
            (p::SIZE, 87.0),
            (p::PITCH, 200.0),
            (p::BREATH, 10.0),
            (p::WIDTH, 35.0),
        ],
    ),
    sung(
        PULLED,
        "Octave under",
        "oh",
        &[
            TUNED,
            tun(tuned::STACK, 1.0),
            tun(tuned::OTHERS, 0.75),
            tun(tuned::THROAT, -1.0),
            tun(tuned::CLOSE, 0.5),
            (p::WIDTH, 20.0),
        ],
    ),
    sung(
        PULLED,
        "Tuned harmony",
        "ah",
        &[
            TUNED,
            tun(tuned::STACK, 6.0),
            tun(tuned::OTHERS, 0.65),
            tun(tuned::FOLDS, 1.0),
            tun(tuned::SLOW, 0.01),
            (p::SIZE, 88.0),
            (p::PITCH, 200.0),
            (p::WIDTH, 80.0),
        ],
    ),
    sung(
        PULLED,
        "Trills of its own",
        "ah",
        &[
            TUNED,
            tun(tuned::TO, 1.0),
            tun(tuned::SCALE, 6.0),
            tun(tuned::OUT, 2.0),
            tun(tuned::THROAT_GOES, 0.6),
            (p::VIBRATO, 130.0),
            (p::VIBRATO_RATE, 5.0),
            (p::VIBRATO_WAIT, 0.2),
            (p::GLIDE, 0.3),
        ],
    ),
    sung(
        BANDED,
        "Robot pop",
        "oh",
        &[
            VOCODED,
            voc(vocoded::WAVE, 0.0),
            voc(vocoded::BANDS, 18.0),
            voc(vocoded::FOLLOW, 0.006),
            (p::GLIDE, 0.01),
            (p::VIBRATO, 0.0),
        ],
    ),
    sung(
        BANDED,
        "Choir of wires",
        "ah",
        &[
            VOCODED,
            voc(vocoded::BANDS, 32.0),
            voc(vocoded::FOLLOW, 0.09),
            voc(vocoded::APART, 0.5),
            voc(vocoded::HISS, 0.4),
            voc(vocoded::WIDE, 1.5),
            (p::ATTACK, 0.25),
            (p::RELEASE, 0.6),
            (p::VIBRATO, 10.0),
            (p::WIDTH, 100.0),
        ],
    ),
    sung(
        BANDED,
        "Talk box",
        "whoa- oh",
        &[
            VOCODED,
            voc(vocoded::WAY, 1.0),
            voc(vocoded::WAVE, 4.0),
            voc(vocoded::APART, 0.1),
            voc(vocoded::HISS, 0.3),
            (p::VIBRATO, 25.0),
            (p::VIBRATO_WAIT, 0.4),
            (p::GLIDE, 0.09),
            (p::SCOOP, -0.8),
        ],
    ),
    sound(
        BANDED,
        "One-note robot",
        &[
            VOCODED,
            voc(vocoded::WAVE, 1.0),
            voc(vocoded::BANDS, 12.0),
            voc(vocoded::PLAYS, 1.0),
            (p::PITCH, 92.0),
            (p::EXPRESSION, 0.0),
            (p::DRIFT, 0.0),
        ],
    ),
    sung(
        BANDED,
        "Wind with words",
        "ah",
        &[
            VOCODED,
            voc(vocoded::WAVE, 3.0),
            voc(vocoded::BANDS, 40.0),
            voc(vocoded::FOLLOW, 0.03),
            (p::WIDTH, 100.0),
            (p::RELEASE, 0.4),
        ],
    ),
    sung(
        CHOIRS,
        "Mixed choir",
        "ah",
        &[
            CHOIR,
            cho(choir::SINGERS, 12.0),
            (p::SCATTER, 45.0),
            (p::WIDTH, 90.0),
            (p::VIBRATO, 30.0),
            (p::ATTACK, 0.09),
            (p::RELEASE, 0.3),
        ],
    ),
    sung(
        CHOIRS,
        "Chamber choir",
        "oh",
        &[
            CHOIR,
            cho(choir::SINGERS, 4.0),
            cho(choir::CLOSE, 0.2),
            (p::SCATTER, 28.0),
            (p::WIDTH, 75.0),
            (p::VIBRATO, 10.0),
            (p::ATTACK, 0.06),
            (p::RELEASE, 0.2),
        ],
    ),
    sung(
        CHOIRS,
        "Trebles",
        "ah",
        &[
            CHOIR,
            cho(choir::SINGERS, 10.0),
            cho(choir::WHO, 5.0),
            (p::SCATTER, 50.0),
            (p::WIDTH, 90.0),
            (p::VIBRATO, 5.0),
            (p::ATTACK, 0.08),
            (p::RELEASE, 0.35),
        ],
    ),
    sung(
        CHOIRS,
        "Gospel choir",
        "yeah",
        &[
            CHOIR,
            cho(choir::SINGERS, 14.0),
            cho(choir::REGISTER, 4.0),
            cho(choir::RING, 0.35),
            cho(choir::SCOOPS, 0.9),
            cho(choir::SOFT, 0.1),
            (p::SCATTER, 55.0),
            (p::WIDTH, 100.0),
            (p::VIBRATO, 50.0),
            (p::VIBRATO_WAIT, 0.4),
            (p::ATTACK, 0.03),
            (p::RELEASE, 0.2),
        ],
    ),
    sung(
        CHOIRS,
        "Low men's choir",
        "oh",
        &[
            CHOIR,
            cho(choir::SINGERS, 12.0),
            cho(choir::WHO, 8.0),
            cho(choir::UNDER, 0.6),
            cho(choir::RING, 0.5),
            (p::SCATTER, 45.0),
            (p::WIDTH, 90.0),
            (p::VIBRATO, 22.0),
            (p::ATTACK, 0.12),
            (p::RELEASE, 0.4),
        ],
    ),
    sung(
        CHOIRS,
        "Women, humming",
        "mm",
        &[
            CHOIR,
            cho(choir::SINGERS, 10.0),
            cho(choir::WHO, 6.0),
            (p::SCATTER, 40.0),
            (p::WIDTH, 100.0),
            (p::VIBRATO, 15.0),
            (p::ATTACK, 0.15),
            (p::RELEASE, 0.5),
        ],
    ),
    sung(
        BEHIND,
        "Soft oohs",
        "ooh",
        &[
            BACKING,
            bac(backing::STACK, 6.0),
            bac(backing::DOUBLES, 2.0),
            bac(backing::CLOSE, 0.8),
            (p::SIZE, 88.0),
            (p::PITCH, 200.0),
            (p::BREATH, 22.0),
            (p::PRESS, -15.0),
            (p::SCATTER, 35.0),
            (p::WIDTH, 100.0),
            (p::VIBRATO, 8.0),
            (p::ATTACK, 0.1),
            (p::RELEASE, 0.3),
        ],
    ),
    sung(
        BEHIND,
        "Girl group",
        "sha la la la",
        &[
            BACKING,
            bac(backing::STACK, 6.0),
            bac(backing::DOUBLES, 1.0),
            bac(backing::SOFT, 0.3),
            bac(backing::CLOSE, 0.3),
            (p::SIZE, 86.0),
            (p::PITCH, 210.0),
            (p::SCATTER, 45.0),
            (p::WIDTH, 45.0),
            (p::VIBRATO, 40.0),
            (p::VIBRATO_WAIT, 0.25),
            (p::LOW_CUT, 160.0),
            (p::HIGH_CUT, 7500.0),
        ],
    ),
    sung(
        BEHIND,
        "Rock opera stack",
        "ah",
        &[
            BACKING,
            bac(backing::STACK, 11.0),
            bac(backing::DOUBLES, 3.0),
            bac(backing::FOLDS, 0.2),
            bac(backing::SOFT, 0.4),
            (p::SIZE, 94.0),
            (p::PITCH, 150.0),
            (p::PRESS, 12.0),
            (p::SCATTER, 35.0),
            (p::WIDTH, 100.0),
            (p::VIBRATO, 18.0),
        ],
    ),
    sung(
        BEHIND,
        "Big hair",
        "whoa- oh",
        &[
            BACKING,
            bac(backing::STACK, 8.0),
            bac(backing::DOUBLES, 4.0),
            bac(backing::FOLDS, 0.25),
            bac(backing::REGISTER, 4.0),
            bac(backing::SHOUT, 0.2),
            (p::SIZE, 95.0),
            (p::PITCH, 160.0),
            (p::SCATTER, 45.0),
            (p::WIDTH, 100.0),
            (p::VIBRATO, 15.0),
            (p::RELEASE, 0.2),
        ],
    ),
    sung(
        BEHIND,
        "Indie doubles",
        "oh",
        &[
            BACKING,
            bac(backing::STACK, 0.0),
            bac(backing::DOUBLES, 4.0),
            bac(backing::FOLDS, 0.4),
            bac(backing::CLOSE, 0.9),
            bac(backing::SOFT, 0.5),
            (p::SIZE, 94.0),
            (p::PITCH, 150.0),
            (p::BREATH, 20.0),
            (p::PRESS, -12.0),
            (p::SCATTER, 50.0),
            (p::WIDTH, 100.0),
            (p::VIBRATO, 5.0),
        ],
    ),
    sung(
        BEHIND,
        "Gang shout",
        "hey",
        &[
            BACKING,
            bac(backing::STACK, 0.0),
            bac(backing::DOUBLES, 6.0),
            bac(backing::FOLDS, 0.1),
            bac(backing::REGISTER, 4.0),
            bac(backing::SHOUT, 1.0),
            bac(backing::SOFT, 0.0),
            (p::SCATTER, 90.0),
            (p::WIDTH, 100.0),
            (p::VIBRATO, 0.0),
            (p::ROUGH, 30.0),
            (p::PRESS, 30.0),
            (p::RELEASE, 0.12),
        ],
    ),
    sung(
        BEHIND,
        "Falsetto stack",
        "ooh",
        &[
            BACKING,
            bac(backing::STACK, 10.0),
            bac(backing::DOUBLES, 3.0),
            bac(backing::FOLDS, 0.3),
            bac(backing::REGISTER, 3.0),
            bac(backing::CLOSE, 0.7),
            (p::SIZE, 95.0),
            (p::PITCH, 200.0),
            (p::SCATTER, 35.0),
            (p::WIDTH, 100.0),
            (p::VIBRATO, 20.0),
            (p::ATTACK, 0.06),
            (p::RELEASE, 0.25),
        ],
    ),
    sound(PEOPLE, "Man", &[]),
    sound(
        PEOPLE,
        "Woman",
        &[(p::SIZE, 86.0), (p::PITCH, 195.0), (p::BREATH, 16.0)],
    ),
    sound(
        PEOPLE,
        "Child",
        &[
            (p::SIZE, 73.0),
            (p::PITCH, 275.0),
            (p::BREATH, 12.0),
            (p::SPEED, 92.0),
            (p::EXPRESSION, 130.0),
        ],
    ),
    sound(
        PEOPLE,
        "Old man",
        &[
            (p::SIZE, 104.0),
            (p::PITCH, 98.0),
            (p::ROUGH, 42.0),
            (p::BREATH, 22.0),
            (p::DRIFT, 80.0),
            (p::SPEED, 82.0),
        ],
    ),
    sound(PEOPLE, "Whisper", &[(p::WHISPER, 100.0), (p::SPEED, 92.0)]),
    sound(
        PEOPLE,
        "Giant",
        &[
            (p::SIZE, 145.0),
            (p::PITCH, 56.0),
            (p::SPEED, 78.0),
            (p::PRESS, 20.0),
            (p::ROUGH, 18.0),
        ],
    ),
    sound(
        PEOPLE,
        "Mouse",
        &[
            (p::SIZE, 56.0),
            (p::PITCH, 410.0),
            (p::SPEED, 125.0),
            (p::EXPRESSION, 150.0),
        ],
    ),
    sound(
        BOXES,
        "Plain reader",
        &[BOX_RATE, BOX_FRAMES, (p::PITCH, 120.0), (p::BREATH, 0.0)],
    ),
    sound(
        BOXES,
        "Deep reader",
        &[
            BOX_RATE,
            BOX_FRAMES,
            (p::SIZE, 115.0),
            (p::PITCH, 80.0),
            (p::EXPRESSION, 80.0),
        ],
    ),
    sound(
        BOXES,
        "Bright reader",
        &[
            BOX_RATE,
            BOX_FRAMES,
            (p::SIZE, 87.0),
            (p::PITCH, 205.0),
            (p::EXPRESSION, 130.0),
            (p::PRESS, 15.0),
        ],
    ),
    sound(
        BOXES,
        "Small reader",
        &[
            BOX_RATE,
            BOX_FRAMES,
            (p::SIZE, 74.0),
            (p::PITCH, 300.0),
            (p::EXPRESSION, 120.0),
            (p::BREATH, 10.0),
        ],
    ),
    sound(
        BOXES,
        "Hoarse reader",
        &[
            BOX_RATE,
            BOX_FRAMES,
            (p::PITCH, 105.0),
            (p::ROUGH, 60.0),
            (p::BREATH, 35.0),
        ],
    ),
    sound(
        BOXES,
        "Weather service",
        &[
            BOX_RATE,
            BOX_FRAMES,
            (p::PITCH, 100.0),
            (p::PRESS, 35.0),
            (p::EXPRESSION, 55.0),
            (p::SPEED, 95.0),
            (p::DRIFT, 0.0),
        ],
    ),
    sound(
        BOXES,
        "Robot",
        &[
            (o(0, 0), 8000.0),
            (o(0, 1), 50.0),
            (o(0, 2), 1.0),
            (p::EXPRESSION, 0.0),
            (p::DRIFT, 0.0),
            (p::BREATH, 0.0),
            (p::STEPS, 1.0),
        ],
    ),
    sound(
        MACHINES,
        "World's Fair",
        &[
            (p::GENERATOR, 1.0),
            (p::EXPRESSION, 130.0),
            (p::SPEED, 88.0),
        ],
    ),
    sound(
        MACHINES,
        "Heavy fingers",
        &[
            (p::GENERATOR, 1.0),
            (o(1, 0), 0.035),
            (o(1, 1), 4.0),
            (p::EXPRESSION, 60.0),
            (p::SPEED, 75.0),
        ],
    ),
    sound(MACHINES, "Photographed light", &[(p::GENERATOR, 2.0)]),
    sound(
        MACHINES,
        "Painted light",
        &[
            (p::GENERATOR, 2.0),
            (o(2, 3), 1.0),
            (o(2, 5), 60.0),
            (p::SPEED, 85.0),
        ],
    ),
    sound(
        MACHINES,
        "Pipe",
        &[
            (p::GENERATOR, 3.0),
            (p::PITCH, 105.0),
            (p::EXPRESSION, 60.0),
            (p::BREATH, 0.0),
            (p::DRIFT, 0.0),
        ],
    ),
    sound(
        MACHINES,
        "Rubber pipe",
        &[
            (p::GENERATOR, 3.0),
            (o(3, 0), 12.0),
            (o(3, 1), 0.5),
            (o(3, 2), 0.8),
            (o(3, 3), 0.05),
            (p::SPEED, 72.0),
        ],
    ),
    sound(
        MACHINES,
        "Calculator",
        &[
            (p::GENERATOR, 8.0),
            (p::EXPRESSION, 25.0),
            (p::DRIFT, 0.0),
            (p::SPEED, 85.0),
            (p::STEPS, 1.0),
        ],
    ),
    sound(
        MACHINES,
        "Spelling toy",
        &[
            (p::GENERATOR, 4.0),
            (o(4, 2), 0.0),
            (o(4, 4), 0.0),
            (o(4, 5), 1.0),
            (p::PITCH, 125.0),
            (p::SPEED, 85.0),
            (p::STEPS, 1.0),
        ],
    ),
    sound(
        MACHINES,
        "Cartridge",
        &[
            (p::GENERATOR, 4.0),
            (o(4, 5), 1.0),
            (p::SIZE, 88.0),
            (p::PITCH, 180.0),
            (p::BREATH, 10.0),
        ],
    ),
    sound(
        MACHINES,
        "Arcade",
        &[
            (p::GENERATOR, 4.0),
            (o(4, 0), 6800.0),
            (o(4, 5), 1.0),
            (p::SIZE, 118.0),
            (p::PITCH, 78.0),
            (p::SPEED, 80.0),
            (p::PRESS, 40.0),
            (p::STEPS, 1.0),
        ],
    ),
    sound(
        MACHINES,
        "Phoneme board",
        &[
            (p::GENERATOR, 6.0),
            (o(6, 3), 1.0),
            (p::PITCH, 100.0),
            (p::DRIFT, 0.0),
            (p::SPEED, 88.0),
            (p::BREATH, 0.0),
        ],
    ),
    sound(
        MACHINES,
        "Slow phonemes",
        &[
            (p::GENERATOR, 6.0),
            (o(6, 1), 0.4),
            (p::PITCH, 85.0),
            (p::SPEED, 70.0),
            (p::EXPRESSION, 40.0),
        ],
    ),
    sound(
        MACHINES,
        "Fifty-nine pieces",
        &[
            (p::GENERATOR, 5.0),
            (o(5, 1), 0.3),
            (p::EXPRESSION, 0.0),
            (p::DRIFT, 0.0),
            (p::PITCH, 112.0),
            (p::SPEED, 85.0),
        ],
    ),
    sound(
        MACHINES,
        "School computer",
        &[
            (p::GENERATOR, 7.0),
            (o(7, 1), 1.0),
            (o(7, 4), 0.0),
            (p::PITCH, 118.0),
            (p::EXPRESSION, 70.0),
            (p::SPEED, 90.0),
        ],
    ),
    sound(
        MACHINES,
        "No chip at all",
        &[
            (p::GENERATOR, 9.0),
            (p::EXPRESSION, 60.0),
            (p::DRIFT, 0.0),
            (p::PITCH, 122.0),
            (p::STEPS, 1.0),
        ],
    ),
    sound(
        MACHINES,
        "Tiny memory",
        &[
            (p::GENERATOR, 9.0),
            (o(9, 0), 8000.0),
            (o(9, 1), 30.0),
            (o(9, 2), 3.0),
            (p::EXPRESSION, 0.0),
            (p::STEPS, 1.0),
        ],
    ),
    sound(
        MACHINES,
        "Three whistles",
        &[(p::GENERATOR, 12.0), (p::BREATH, 0.0)],
    ),
    sound(
        SINGERS,
        "Tenor",
        &[
            (p::GENERATOR, 11.0),
            (p::VIBRATO, 60.0),
            (p::PITCH, 150.0),
            (p::BREATH, 3.0),
            (o(11, 5), 0.9),
        ],
    ),
    sound(
        SINGERS,
        "Soprano",
        &[
            (p::GENERATOR, 11.0),
            (p::SIZE, 84.0),
            (p::PITCH, 260.0),
            (p::VIBRATO, 70.0),
            (p::VIBRATO_RATE, 5.9),
            (p::OPEN, 2.0),
            (p::BREATH, 8.0),
        ],
    ),
    sound(
        SINGERS,
        "Deep bass",
        &[
            (p::SIZE, 112.0),
            (p::PITCH, 75.0),
            (o(0, 3), 0.5),
            (p::VIBRATO, 30.0),
            (p::PRESS, 15.0),
        ],
    ),
    sound(
        SINGERS,
        "Folk singer",
        &[
            (p::VIBRATO, 15.0),
            (p::VIBRATO_WAIT, 0.6),
            (p::GLIDE, 0.1),
            (p::SCOOP, -0.7),
            (p::BREATH, 18.0),
        ],
    ),
    sound(
        SINGERS,
        "Choir",
        &[
            (p::SINGERS, 6.0),
            (p::VOICES, 32.0),
            (p::SCATTER, 70.0),
            (p::WIDTH, 90.0),
            (p::BREATH, 25.0),
            (p::ATTACK, 0.08),
            (p::RELEASE, 0.25),
            (o(0, 0), 16_000.0),
        ],
    ),
    sound(
        SINGERS,
        "Boys' choir",
        &[
            (p::GENERATOR, 11.0),
            (p::SINGERS, 5.0),
            (p::VOICES, 32.0),
            (p::SCATTER, 60.0),
            (p::WIDTH, 90.0),
            (p::SIZE, 80.0),
            (p::BREATH, 20.0),
            (p::VIBRATO, 12.0),
            (p::ATTACK, 0.07),
            (p::RELEASE, 0.3),
            (o(11, 5), 0.3),
        ],
    ),
    sound(
        SINGERS,
        "Robots in harmony",
        &[
            (p::GENERATOR, 10.0),
            (p::VIBRATO, 0.0),
            (p::DRIFT, 0.0),
            (p::GLIDE, 0.02),
            (o(10, 0), 18.0),
        ],
    ),
    sound(
        SINGERS,
        "Glass bands",
        &[
            (p::GENERATOR, 10.0),
            (o(10, 0), 32.0),
            (o(10, 1), 2.0),
            (o(10, 2), 0.06),
            (o(10, 3), 0.5),
            (p::VIBRATO, 20.0),
            (p::RELEASE, 0.5),
        ],
    ),
    sound(
        SINGERS,
        "Daisy",
        &[
            (p::GENERATOR, 3.0),
            (p::VIBRATO, 0.0),
            (p::DRIFT, 0.0),
            (p::GLIDE, 0.004),
            (p::BREATH, 0.0),
        ],
    ),
    sound(
        SINGERS,
        "Toy that sings",
        &[
            (p::GENERATOR, 4.0),
            (p::VIBRATO, 10.0),
            (p::DRIFT, 0.0),
            (p::GLIDE, 0.03),
            (p::STEPS, 1.0),
        ],
    ),
];
