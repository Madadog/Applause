//! Drum grooves: a library of them, and what can be done to one.
//!
//! A [`Groove`] is not a loop but the handful of loops a drummer would have
//! ready for one song: the main beat, a variation, fills, a break, a bridge
//! that goes somewhere else. They are written as text ([`grid`]) and compiled
//! in, as files a person can read and correct.
//!
//! What is stored is the *written* rhythm, on its grid; swing, push and pull
//! are kept beside it ([`Swing`], [`Stroke::nudge`]) and only applied when a
//! [`Pattern`] is asked for. That is what lets the swing dial go back to
//! straight, and lets a "busier" knob know what an off-beat is.
//!
//! | | |
//! |---|---|
//! | [`library`] / [`find`] | every groove, or one by its id |
//! | [`Groove::pattern`] | one part, shaped by the knobs in [`shape`] |
//! | [`Groove::arrange`] | N bars of main with fills and crashes put in |
//! | [`generate`] | grooves nobody wrote: Euclidean, and in the style of a genre |
//! | [`split`] | one drum, one family, or everything but |

pub mod arrange;
pub mod generate;
pub mod grid;
pub mod shape;
pub mod split;

use crate::drums::Piece;
use crate::pattern::Pattern;
use applause_time::{MusicalTime, PPQN};
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

/// What a part is for. The same word means the same stretch of a song to the
/// drums, the bass and the chords.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
pub enum PartKind {
    Intro,
    Main,
    Variation,
    Fill,
    Break,
    Bridge,
    Build,
    Outro,
}

impl PartKind {
    pub const ALL: [PartKind; 8] = [
        PartKind::Intro,
        PartKind::Main,
        PartKind::Variation,
        PartKind::Fill,
        PartKind::Break,
        PartKind::Bridge,
        PartKind::Build,
        PartKind::Outro,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            PartKind::Intro => "Intro",
            PartKind::Main => "Main",
            PartKind::Variation => "Variation",
            PartKind::Fill => "Fill",
            PartKind::Break => "Break",
            PartKind::Bridge => "Bridge",
            PartKind::Build => "Build",
            PartKind::Outro => "Outro",
        }
    }
}

/// Which notes swing.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum SwingUnit {
    /// The second eighth of each beat (of each dotted beat, in 12/8).
    Eighth,
    /// The second sixteenth of each eighth.
    Sixteenth,
}

/// How a groove swings: where in its pair the second note falls, as a
/// percentage. 50 is straight, 67 a triplet, 75 a dotted eighth.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Swing {
    pub unit: SwingUnit,
    /// Where the second note stands on the written grid: 50, or 66.7 when the
    /// groove is written in triplets.
    pub written: f32,
    /// Where it is played.
    pub amount: f32,
}

/// Two thirds, as a swing percentage.
pub const TRIPLET: f32 = 200.0 / 3.0;

impl Swing {
    pub const STRAIGHT: Swing = Swing {
        unit: SwingUnit::Eighth,
        written: 50.0,
        amount: 50.0,
    };

    /// The length of the pair of notes that swings, in ticks.
    pub(crate) fn pair(self, meter: (u8, u8)) -> i64 {
        match self.unit {
            SwingUnit::Eighth if is_compound(meter) => beat(meter),
            SwingUnit::Eighth => PPQN,
            SwingUnit::Sixteenth => PPQN / 2,
        }
    }

    /// Where something written at `at` is played when the dial says `amount`.
    ///
    /// The pair is stretched like a rubber band with its ends pinned: the
    /// second note goes where the dial says and whatever lies between goes
    /// with it, so beats never move and nothing changes places.
    pub(crate) fn warp(self, at: i64, meter: (u8, u8), amount: f32) -> i64 {
        let pair = self.pair(meter);
        let (from, to) = (self.written as f64 / 100.0, amount as f64 / 100.0);
        let x = at.rem_euclid(pair) as f64 / pair as f64;
        let y = if x <= from {
            x * to / from
        } else {
            to + (x - from) * (1.0 - to) / (1.0 - from)
        };
        at.div_euclid(pair) * pair + (y * pair as f64).round() as i64
    }

    /// "Straight", "Swung sixteenths (58%)", "Shuffle".
    pub fn name(self) -> String {
        let (amount, unit) = (self.amount, self.unit);
        if amount <= 50.5 {
            "Straight".into()
        } else if unit == SwingUnit::Eighth && (amount - TRIPLET).abs() < 1.5 {
            "Triplet feel".into()
        } else {
            let unit = match unit {
                SwingUnit::Eighth => "eighths",
                SwingUnit::Sixteenth => "sixteenths",
            };
            format!("Swung {unit} ({amount:.0}%)")
        }
    }
}

/// 6/8, 9/8, 12/8: felt in dotted quarters.
pub(crate) fn is_compound(meter: (u8, u8)) -> bool {
    meter.1 == 8 && meter.0 > 3 && meter.0.is_multiple_of(3)
}

/// The felt beat, in ticks: a dotted quarter in 12/8, an eighth in 7/8.
pub(crate) fn beat(meter: (u8, u8)) -> i64 {
    let unit = 4 * PPQN / meter.1.max(1) as i64;
    if is_compound(meter) {
        unit * 3
    } else {
        unit
    }
}

/// One strike, as written: before swing, push, pull or human error.
///
/// The library holds some twenty-five thousand of these, which is why the
/// small numbers are small.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Stroke {
    /// Ticks from the start of the part, on the written grid.
    pub at: i64,
    pub len: i32,
    pub piece: Piece,
    /// `0.0..=1.0`.
    pub velocity: f32,
    /// A swing of its own, as a percentage, for a lane that swings more or
    /// less than the rest.
    pub swing: Option<u8>,
    /// Ticks late (or early, negative) that this drum is always played.
    pub nudge: i16,
}

/// Softer than this is a ghost note: felt, not counted.
pub(crate) const GHOST: f32 = 0.4;

impl Stroke {
    pub(crate) fn is_ghost(&self) -> bool {
        self.velocity < GHOST
    }
}

/// One of the loops in a groove.
#[derive(Clone, PartialEq, Debug)]
pub struct Part {
    pub kind: PartKind,
    /// "Fill", or what the library calls it: "Down the toms".
    pub name: String,
    pub bars: u32,
    /// In order of time.
    pub strokes: Vec<Stroke>,
}

/// A beat, with everything a drummer would do around it.
#[derive(Clone, PartialEq, Debug)]
pub struct Groove {
    /// Stable, `family/name`: what a project or a script stores.
    pub id: String,
    pub name: String,
    /// A path, broad to narrow: "Rock/Punk".
    pub genre: String,
    pub tags: Vec<String>,
    /// The tempos it makes sense at, in the meter's quarter notes.
    pub tempo: (u16, u16),
    pub meter: (u8, u8),
    pub swing: Swing,
    /// Always has a [`PartKind::Main`].
    pub parts: Vec<Part>,
}

impl Groove {
    /// The broad end of the genre: "Rock".
    pub fn family(&self) -> &str {
        self.genre.split('/').next().unwrap_or(&self.genre)
    }

    /// The parts of one kind: most grooves have several fills.
    pub fn parts_of(&self, kind: PartKind) -> impl Iterator<Item = &Part> {
        self.parts.iter().filter(move |p| p.kind == kind)
    }

    /// Which kinds of part it has, in the order a song would meet them.
    pub fn kinds(&self) -> Vec<PartKind> {
        PartKind::ALL
            .into_iter()
            .filter(|k| self.parts_of(*k).next().is_some())
            .collect()
    }

    /// The part to play for `kind`: the `nth` of them (counting round), or the
    /// main beat where the groove has none.
    pub fn part(&self, kind: PartKind, nth: usize) -> &Part {
        let found: Vec<&Part> = self.parts_of(kind).collect();
        match found.len() {
            0 => self
                .parts_of(PartKind::Main)
                .next()
                .unwrap_or(&self.parts[0]),
            n => found[nth % n],
        }
    }

    /// The distance between neighbouring places a note could go: a sixteenth,
    /// or a triplet eighth in a groove written in triplets.
    pub(crate) fn step(&self) -> i64 {
        if self.swing.written > 60.0 && !is_compound(self.meter) {
            PPQN / 3
        } else {
            PPQN / 4
        }
    }

    pub(crate) fn bar(&self) -> i64 {
        Pattern::bar(self.meter).0
    }

    /// A groove from somebody's own drum pattern, so that the same knobs work
    /// on it. Notes that General MIDI has no drum for are left out.
    pub fn from_pattern(pattern: &Pattern, swing: Swing) -> Groove {
        let strokes = pattern
            .notes
            .iter()
            .filter_map(|n| {
                Some(Stroke {
                    at: n.at.0,
                    len: n.len.0 as i32,
                    piece: Piece::from_gm(n.pitch)?,
                    velocity: n.velocity,
                    swing: None,
                    nudge: 0,
                })
            })
            .collect();
        Groove {
            id: "own/pattern".into(),
            name: pattern.name.clone(),
            genre: "Own".into(),
            tags: vec![],
            tempo: (60, 200),
            meter: pattern.meter,
            swing,
            parts: vec![Part {
                kind: PartKind::Main,
                name: "Main".into(),
                bars: pattern.bars().max(1),
                strokes,
            }],
        }
    }

    pub(crate) fn pattern_named(&self, what: &str, bars: u32) -> (String, MusicalTime) {
        let name = if what == PartKind::Main.name() {
            self.name.clone()
        } else {
            format!("{} - {what}", self.name)
        };
        (name, MusicalTime(self.bar() * bars as i64))
    }
}

/// The library's files. One per family of genres, so that a drummer who knows
/// one of them can read it through.
pub(crate) const FILES: &[(&str, &str)] = &[
    ("rock.txt", include_str!("data/rock.txt")),
    ("soul.txt", include_str!("data/soul.txt")),
    ("hiphop.txt", include_str!("data/hiphop.txt")),
    ("jazz.txt", include_str!("data/jazz.txt")),
    ("roots.txt", include_str!("data/roots.txt")),
    ("latin.txt", include_str!("data/latin.txt")),
    ("world.txt", include_str!("data/world.txt")),
    ("electronic.txt", include_str!("data/electronic.txt")),
    ("ceremony.txt", include_str!("data/ceremony.txt")),
];

/// Every groove, in the order the files have them.
///
/// Parsed once, the first time anybody asks. A mistake in a file is caught by
/// this crate's tests; here the rest of the library would still be served.
pub fn library() -> &'static [Groove] {
    static LIBRARY: OnceLock<Vec<Groove>> = OnceLock::new();
    LIBRARY.get_or_init(|| {
        FILES
            .iter()
            .filter_map(|(file, text)| grid::parse(file, text).ok())
            .flatten()
            .collect()
    })
}

/// The groove with this id.
pub fn find(id: &str) -> Option<&'static Groove> {
    library().iter().find(|g| g.id == id)
}
