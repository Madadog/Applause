//! What it comes with, from a few reversed notes to nothing left standing.
//! Those that are drawn have their pattern with them; all of them are about as
//! loud as what goes in, which a test keeps them to.

use std::sync::LazyLock;

use super::moves::{Dest, Source};
use super::params::param as p;
use super::pattern::Pattern;
use super::treat::Kind::{self, *};
use crate::shelf::Preset;

pub fn all() -> &'static [Preset] {
    static ALL: LazyLock<Vec<Preset>> = LazyLock::new(make);
    &ALL
}

type Sets = Vec<(u32, f32)>;

/// By lot: how often, and among what.
fn lot(density: f32, among: &[(Kind, f32)], more: &[(u32, f32)]) -> Sets {
    let weight = |k: Kind| among.iter().find(|(of, _)| *of == k).map_or(0.0, |w| w.1);
    let mut sets: Sets = (Kind::ALL.iter().skip(1))
        .map(|k| (p::weight(*k), weight(*k)))
        .collect();
    sets.push((p::DENSITY, density));
    sets.extend(more);
    sets
}

/// Slot `n` of what moves what.
fn moves(n: u32, from: Source, to: Dest, by: f32) -> [(u32, f32); 3] {
    [
        (p::source(n), f32::from(from as u8)),
        (p::dest(n), f32::from(to as u8)),
        (p::amount(n), by),
    ]
}

/// A line of steps: a letter each, `-` for nothing and `=` for more of the one
/// before, with how much of it, from 0 to 9, on the line below.
fn drawn(steps: &str, amounts: &str) -> Pattern {
    let mut pattern = Pattern::empty();
    let amounts: Vec<u32> = amounts.chars().filter_map(|c| c.to_digit(10)).collect();
    let steps = steps.chars().filter(|c| !c.is_whitespace());
    for (n, c) in steps.enumerate() {
        let amount = amounts.get(n).map_or(1.0, |a| *a as f32 / 9.0);
        let kind = match c {
            'r' => Reverse,
            's' => Repeat,
            't' => TapeStop,
            'T' => TapeStart,
            'b' => SpinBack,
            'h' => HalfSpeed,
            'd' => DoubleSpeed,
            'p' => Pitch,
            'x' => Shuffle,
            'g' => Gate,
            'c' => Crush,
            'f' => Filter,
            'o' => Comb,
            'n' => Pan,
            'm' => Silence,
            _ => Nothing,
        };
        pattern.set(n, kind, amount);
        pattern.steps[n].tied = c == '=';
    }
    pattern
}

fn with_lane(mut pattern: Pattern, lane: &[f32]) -> Pattern {
    for (to, v) in pattern.lane.iter_mut().zip(lane.iter().cycle()) {
        *to = *v;
    }
    pattern
}

struct Shelf {
    family: &'static str,
    all: Vec<Preset>,
}

impl Shelf {
    fn chance(&mut self, name: &'static str, sets: Sets) {
        self.all.push(Preset {
            name,
            family: self.family,
            sets,
            state: None,
        });
    }

    fn drawn(&mut self, name: &'static str, pattern: Pattern, more: &[(u32, f32)]) {
        let mut sets = vec![(p::MODE, 1.0), (p::CHOP, 0.0)];
        sets.extend(more);
        self.all.push(Preset {
            name,
            family: self.family,
            sets,
            state: Some(pattern.to_bytes()),
        });
    }
}

fn make() -> Vec<Preset> {
    let mut s = Shelf {
        family: "Gentle",
        all: Vec::new(),
    };
    s.chance(
        "Now and then",
        lot(
            0.18,
            &[(Reverse, 1.0), (Repeat, 0.6), (Shuffle, 0.4)],
            &[(p::SMOOTH, 6.0), (p::AMOUNT, 0.5)],
        ),
    );
    s.chance(
        "Backwards glances",
        lot(
            0.35,
            &[(Reverse, 1.0)],
            &[
                (p::CHOP, 2.0),
                (p::SMOOTH, 12.0),
                (p::AMOUNT, 1.0),
                (p::VARY, 0.0),
                (p::FADE_IN, 0.35),
                (p::MIX, 0.8),
            ],
        ),
    );
    s.chance(
        "Side to side",
        lot(
            0.7,
            &[(Pan, 1.0), (Filter, 0.25)],
            &[
                (p::CHOP, 4.0),
                (p::SMOOTH, 8.0),
                (p::PAN_WIDTH, 0.7),
                (p::SWING, 0.2),
                (p::OUTPUT, -1.5),
            ],
        ),
    );
    s.chance(
        "Old tape",
        lot(
            0.3,
            &[(TapeStop, 0.3), (HalfSpeed, 0.6), (DoubleSpeed, 0.3)],
            &[
                (p::CHOP, 3.0),
                (p::SMOOTH, 14.0),
                (p::AMOUNT, 0.12),
                (p::VARY, 0.1),
                (p::TONE, -0.15),
            ],
        ),
    );

    s.family = "Rhythms";
    s.drawn(
        "Turnaround",
        drawn("---- ---- ---- --rs", "0000 0000 0000 0093"),
        &[],
    );
    s.drawn(
        "Four to the floor",
        drawn("-r-r -r-c -r-r -rss", "0909 0907 0909 0935"),
        &[(p::REPEATS, 6.0)],
    );
    s.drawn(
        "Dub cuts",
        drawn("---o ---m --o- m-ho", "0008 0009 0070 5098"),
        &[
            (p::COMB_TIME, 9.0),
            (p::COMB_FEEDBACK, 0.86),
            (p::SMOOTH, 5.0),
            (p::SWING, 0.3),
        ],
    );
    s.drawn(
        "Broken march",
        drawn("s--x -xs- g--x s=r-", "2004 0630 4006 5090"),
        &[(p::REPEATS, 8.0), (p::REPEAT_FADE, 1.0)],
    );
    s.drawn(
        "Triplet stutter",
        drawn("-s- --s -s- sss", "030 005 040 468"),
        &[
            (p::STEPS, 12.0),
            (p::STEP, 6.0),
            (p::REPEATS, 6.0),
            (p::REPEAT_PITCH, 0.0),
        ],
    );
    let mut sets = lot(
        0.65,
        &[(Repeat, 1.0), (Gate, 0.6), (Shuffle, 0.6)],
        &[(p::CHOP, 4.0), (p::SWING, 0.55), (p::GATES, 6.0)],
    );
    sets.extend(moves(0, Source::Chance, Dest::Length, -0.4));
    s.chance("Shuffled hats", sets);

    s.family = "Movement";
    let mut sets = lot(
        0.8,
        &[(Repeat, 1.0), (Reverse, 0.5)],
        &[
            (p::CHOP, 4.0),
            (p::LFO_SHAPE, 1.0),
            (p::LFO_ROUND, 9.0),
            (p::REPEATS, 4.0),
        ],
    );
    sets.extend(moves(0, Source::Lfo, Dest::Chop, 0.3));
    s.chance("Breathing chop", sets);
    let mut sets = lot(
        0.75,
        &[(Repeat, 1.0), (Pitch, 0.4), (Crush, 0.3)],
        &[
            (p::CHOP, 3.0),
            (p::LANE_STEPS, 8.0),
            (p::LANE_STEP, 5.0),
            (p::INTERVALS, 2.0),
            (p::OUTPUT, -1.0),
        ],
    );
    sets.extend(moves(0, Source::Lane, Dest::Chop, 0.45));
    sets.extend(moves(1, Source::Lane, Dest::Tone, 0.2));
    s.all.push(Preset {
        name: "Drawn into dust",
        family: s.family,
        sets,
        state: Some(
            with_lane(
                Pattern::default(),
                &[0.0, 0.0, 0.3, 0.0, 0.3, 0.6, 0.0, 1.0],
            )
            .to_bytes(),
        ),
    });
    let mut sets = lot(
        0.6,
        &[(Filter, 1.0), (Repeat, 0.6), (Gate, 0.4)],
        &[
            (p::CHOP, 3.0),
            (p::FILTER_FREQ, 6_000.0),
            (p::RESONANCE, 0.55),
            (p::FALL, 250.0),
        ],
    );
    sets.extend(moves(0, Source::Follower, Dest::Filter, 0.4));
    sets.extend(moves(1, Source::Follower, Dest::Repeats, 0.4));
    s.chance("Touch it harder", sets);
    s.chance(
        "Every hit thrown back",
        lot(
            1.0,
            &[(Repeat, 1.0), (Comb, 0.25)],
            &[
                (p::BEGINS, 1.0),
                (p::HIT, -20.0),
                (p::CHOP, 3.0),
                (p::REPEATS, 6.0),
                (p::REPEAT_FADE, 2.5),
                (p::PACE, 0.35),
            ],
        ),
    );

    s.family = "Tape";
    s.drawn(
        "Power cut",
        drawn("---- ---- ---- t===", "0000 0000 0000 6000"),
        &[(p::SMOOTH, 6.0)],
    );
    s.drawn(
        "Rewind",
        drawn("---- ---- ---- b=T=", "0000 0000 0000 7050"),
        &[(p::SPIN, 5.0)],
    );
    s.drawn(
        "Half time",
        drawn("h=== ---- h=== r=--", "9000 0000 9000 9000"),
        &[(p::SMOOTH, 8.0), (p::FADE_OUT, 0.1)],
    );

    s.family = "Wrecked";
    s.chance(
        "Bit rot",
        lot(
            0.75,
            &[(Crush, 1.0), (Repeat, 0.6), (Silence, 0.15)],
            &[
                (p::CHOP, 4.0),
                (p::BITS, 4.0),
                (p::RATE, 2_500.0),
                (p::AMOUNT, 0.75),
            ],
        ),
    );
    s.chance(
        "Falling downstairs",
        lot(
            0.7,
            &[(Repeat, 1.0)],
            &[
                (p::CHOP, 2.0),
                (p::REPEATS, 16.0),
                (p::PACE, 0.6),
                (p::REPEAT_PITCH, -1.0),
                (p::REPEAT_FADE, 0.6),
                (p::OUTPUT, -2.4),
            ],
        ),
    );
    s.chance(
        "Ladder",
        lot(
            0.75,
            &[(Pitch, 1.0), (Repeat, 0.5), (DoubleSpeed, 0.25)],
            &[
                (p::CHOP, 4.0),
                (p::INTERVALS, 2.0),
                (p::VARY, 0.6),
                (p::REPEAT_PITCH, 2.0),
                (p::REPEATS, 5.0),
            ],
        ),
    );
    let mut sets = lot(
        1.0,
        &[
            (Reverse, 0.6),
            (Repeat, 1.0),
            (SpinBack, 0.4),
            (Pitch, 0.5),
            (Shuffle, 0.6),
            (Crush, 0.6),
            (Gate, 0.4),
            (Comb, 0.4),
            (Silence, 0.2),
        ],
        &[
            (p::CHOP, 4.0),
            (p::FEEL, 3.0),
            (p::VARY, 1.0),
            (p::SMOOTH, 1.0),
            (p::LFO_SHAPE, 5.0),
            (p::LFO_ROUND, 5.0),
        ],
    );
    sets.extend(moves(0, Source::Lfo, Dest::Chop, 0.35));
    s.chance("Nothing left standing", sets);
    s.all
}
