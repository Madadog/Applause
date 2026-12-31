//! The settings that come with each of them.

use std::sync::LazyLock;

use applause_plugin::ShaperId;

use super::arpeggiator::{param as a, STEPS};
use super::each::{chord as c, echo as e, range as r, scale as s, velocity as v};
use crate::shelf::Preset;

type Sets = Vec<(u32, f32)>;

/// A rhythm as it is written: a digit for how loud, a dot for nothing.
fn rhythm(written: &str) -> Sets {
    let mut sets = vec![(a::LENGTH, written.len().min(STEPS) as f32)];
    sets.extend(written.bytes().zip(a::STEP..).map(|(b, id)| {
        let loud = match b {
            b'.' => 0.0,
            b => f32::from(b - b'0') / 9.0 * 100.0,
        };
        (id, loud.round())
    }));
    sets
}

fn arpeggios() -> Vec<(&'static str, Sets)> {
    let with = |mut sets: Sets, written: &str| {
        sets.extend(rhythm(written));
        sets
    };
    vec![
        ("Up", vec![]),
        ("Up, Two Octaves", vec![(a::OCTAVES, 2.0)]),
        (
            "Eighths, Up and Down",
            vec![(a::RATE, 6.0), (a::ORDER, 2.0), (a::GATE, 80.0)],
        ),
        (
            "Trance Gate",
            with(vec![(a::ORDER, 7.0), (a::GATE, 45.0)], "9.99.9.99.9.99.9"),
        ),
        (
            "Offbeat Bass",
            with(vec![(a::RATE, 6.0), (a::GATE, 55.0)], ".9"),
        ),
        (
            "Synthwave Bass",
            with(vec![(a::OCTAVES, 2.0), (a::GATE, 50.0)], "9666"),
        ),
        (
            "Three Against Four",
            with(vec![(a::OCTAVES, 2.0), (a::GATE, 70.0)], "955"),
        ),
        (
            "Harp",
            vec![
                (a::RATE, 11.0),
                (a::ORDER, 2.0),
                (a::OCTAVES, 3.0),
                (a::GATE, 200.0),
            ],
        ),
        (
            "Swung Sixteenths",
            with(vec![(a::ORDER, 2.0), (a::SWING, 60.0)], "9574"),
        ),
        (
            "Scattered",
            with(
                vec![(a::ORDER, 6.0), (a::OCTAVES, 3.0), (a::GATE, 40.0)],
                "9.65.7.496.5.8.3",
            ),
        ),
        ("Chip Chord", vec![(a::RATE, 13.0), (a::GATE, 100.0)]),
    ]
}

/// The chord `name` has among the ones there are buttons for.
fn shape(all: &[(&str, [i32; c::NOTES as usize])], name: &str) -> Sets {
    let (_, notes) = all.iter().find(|(n, _)| *n == name).expect("a chord");
    (c::NOTE..).zip(notes.iter().map(|n| *n as f32)).collect()
}

fn chords() -> Vec<(&'static str, Sets)> {
    let plain = |name| shape(&c::SHAPES, name);
    let keyed = |name, more: &[(u32, f32)]| {
        let mut sets = shape(&c::STEPS, name);
        sets.push((c::COUNTS, 1.0));
        sets.extend(more);
        sets
    };
    let with = |mut sets: Sets, more: &[(u32, f32)]| {
        sets.retain(|(id, _)| more.iter().all(|(m, _)| m != id));
        sets.extend(more);
        sets
    };
    vec![
        ("Major", plain("Major")),
        ("Minor", plain("Minor")),
        ("Power Chord", plain("Fifth")),
        ("House Stab", plain("Min 9")),
        ("Triads of C Major", keyed("Triad", &[])),
        (
            "Triads of A Minor",
            keyed("Triad", &[(c::KEY, 9.0), (c::SCALE, 2.0)]),
        ),
        ("Sevenths of C Major", keyed("Seventh", &[])),
        ("With Its Bass", keyed("Bass", &[])),
        (
            "Strummed",
            with(
                plain("Major"),
                &[
                    (c::NOTE + 2, 12.0),
                    (c::NOTE + 3, 16.0),
                    (c::STRUM, 60.0),
                    (c::WAY, 2.0),
                ],
            ),
        ),
        ("Sung in Thirds", keyed("Third", &[(c::LEVEL, 70.0)])),
    ]
}

fn scales() -> Vec<(&'static str, Sets)> {
    let of = |key: f32, scale: f32| vec![(s::KEY, key), (s::SCALE, scale)];
    vec![
        ("C Major", of(0.0, 1.0)),
        ("A Minor", of(9.0, 2.0)),
        ("No Wrong Notes", of(9.0, 11.0)),
        ("Blues in E", of(4.0, 12.0)),
        ("D Dorian", of(2.0, 3.0)),
        ("Whole Tones", of(0.0, 14.0)),
        ("A Third Above", vec![(s::STEPS, 2.0)]),
    ]
}

fn echoes() -> Vec<(&'static str, Sets)> {
    let of = |rate: f32, times: f32, fade: f32, by: f32| {
        vec![
            (e::RATE, rate),
            (e::TIMES, times),
            (e::FADE, fade),
            (e::STEP, by),
        ]
    };
    vec![
        ("Eighths", of(6.0, 3.0, 30.0, 0.0)),
        ("Dotted Eighths", of(5.0, 4.0, 30.0, 0.0)),
        ("Roll", of(11.0, 7.0, 10.0, 0.0)),
        ("Up in Octaves", of(6.0, 3.0, 25.0, 12.0)),
        ("Falling Fifths", of(9.0, 5.0, 15.0, -7.0)),
        ("Canon a Bar Behind", of(0.0, 1.0, 20.0, 0.0)),
    ]
}

fn velocities() -> Vec<(&'static str, Sets)> {
    vec![
        (
            "All as Hard",
            vec![(v::SOFTEST, 100.0), (v::HARDEST, 100.0)],
        ),
        ("Softer Touch", vec![(v::CURVE, -50.0)]),
        ("Harder Touch", vec![(v::CURVE, 50.0)]),
        (
            "Less Difference",
            vec![(v::SOFTEST, 60.0), (v::HARDEST, 110.0)],
        ),
        ("A Person", vec![(v::SPREAD, 18.0), (v::LATE, 12.0)]),
        ("Half of Them", vec![(v::CHANCE, 50.0)]),
        (
            "The Other Way Round",
            vec![(v::SOFTEST, 127.0), (v::HARDEST, 1.0)],
        ),
    ]
}

fn ranges() -> Vec<(&'static str, Sets)> {
    vec![
        ("Left Hand", vec![(r::HIGHEST, 59.0)]),
        ("Right Hand", vec![(r::LOWEST, 60.0)]),
        ("An Octave Up", vec![(r::TRANSPOSE, 12.0)]),
        ("An Octave Down", vec![(r::TRANSPOSE, -12.0)]),
        ("Only Hard Ones", vec![(r::SOFTEST, 100.0)]),
        (
            "All in One Octave",
            vec![(r::LOWEST, 60.0), (r::HIGHEST, 71.0), (r::OTHERS, 1.0)],
        ),
    ]
}

/// What `id` comes with.
pub fn presets(id: ShaperId) -> &'static [Preset] {
    static ALL: LazyLock<[Vec<Preset>; 6]> = LazyLock::new(|| {
        let of = |all: Vec<(&'static str, Sets)>| {
            all.into_iter()
                .map(|(name, sets)| Preset {
                    name,
                    sets,
                    ..Preset::default()
                })
                .collect()
        };
        ShaperId::ALL.map(|id| {
            of(match id {
                ShaperId::Arpeggiator => arpeggios(),
                ShaperId::Chord => chords(),
                ShaperId::Scale => scales(),
                ShaperId::NoteEcho => echoes(),
                ShaperId::Velocity => velocities(),
                ShaperId::KeyRange => ranges(),
            })
        })
    });
    let at = ShaperId::ALL.iter().position(|s| *s == id);
    &ALL[at.expect("all of them are there")]
}
