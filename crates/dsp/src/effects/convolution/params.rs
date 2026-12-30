//! **What it is set to**, and what each number means.

use applause_plugin::ParamInfo;

use super::super::delay::DIVISIONS;
use super::alike;
use super::shape::{Times, CENTRES};
use super::spaces::{self, FAMILIES, OWN};

/// The numbers of the parameters. For ever: a project names them by these.
pub mod param {
    // The response itself, worked out anew when one of these is moved.
    pub const SPACE: u32 = 0;
    pub const SIZE: u32 = 1;
    pub const REVERSE: u32 = 2;
    /// Leave out what is silent before a file of one's own begins.
    pub const TRIM: u32 = 3;
    // How it goes on, likewise.
    pub const DECAY: u32 = 10;
    pub const LOW: u32 = 11;
    pub const HIGH: u32 = 12;
    pub const LOW_AT: u32 = 13;
    pub const HIGH_AT: u32 = 14;
    pub const START: u32 = 15;
    pub const FADE_IN: u32 = 16;
    pub const LENGTH: u32 = 17;
    pub const EARLY: u32 = 18;
    // What goes in.
    pub const PRE_DELAY: u32 = 20;
    pub const SYNC: u32 = 21;
    pub const DIVISION: u32 = 22;
    pub const FEED: u32 = 23;
    // What comes out.
    pub const LOW_CUT: u32 = 30;
    pub const HIGH_CUT: u32 = 31;
    pub const WIDTH: u32 = 32;
    pub const SWAY: u32 = 33;
    pub const DUCK: u32 = 34;
    pub const MIX: u32 = 40;
    pub const OUTPUT: u32 = 41;
}
use param as p;

/// The longest wait before it, in seconds.
pub const PRE: f32 = 0.5;

/// A length at which nothing is cut off.
pub const ALL_OF_IT: f32 = 10.0;

/// One parameter: its number, name, heading, range and where it rests.
struct Row {
    id: u32,
    name: &'static str,
    section: &'static str,
    range: (f32, f32),
    rest: f32,
    kind: Kind,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Plain,
    Log,
    Named(&'static [&'static str]),
    Space,
    Division,
}

const OFF_ON: &[&str] = &["Off", "On"];

const fn row(
    id: u32,
    name: &'static str,
    section: &'static str,
    range: (f32, f32),
    rest: f32,
    kind: Kind,
) -> Row {
    Row {
        id,
        name,
        section,
        range,
        rest,
        kind,
    }
}

/// In the order they are listed.
static ROWS: [Row; 24] = [
    row(
        p::SPACE,
        "space",
        "Space",
        (0.0, OWN as f32),
        21.0,
        Kind::Space,
    ),
    row(p::SIZE, "size", "Space", (0.5, 2.0), 1.0, Kind::Log),
    row(
        p::REVERSE,
        "reverse",
        "Space",
        (0.0, 1.0),
        0.0,
        Kind::Named(OFF_ON),
    ),
    row(
        p::TRIM,
        "trim start",
        "Space",
        (0.0, 1.0),
        1.0,
        Kind::Named(OFF_ON),
    ),
    row(p::DECAY, "decay", "Decay", (0.1, 2.0), 1.0, Kind::Log),
    row(p::LOW, "low decay", "Decay", (0.2, 2.0), 1.0, Kind::Log),
    row(p::HIGH, "high decay", "Decay", (0.1, 2.0), 1.0, Kind::Log),
    row(
        p::LOW_AT,
        "low Hz",
        "Decay",
        (60.0, 1_000.0),
        250.0,
        Kind::Log,
    ),
    row(
        p::HIGH_AT,
        "high Hz",
        "Decay",
        (1_000.0, 14_000.0),
        4_000.0,
        Kind::Log,
    ),
    row(
        p::START,
        "start ms",
        "Decay",
        (0.0, 1_000.0),
        0.0,
        Kind::Plain,
    ),
    row(
        p::FADE_IN,
        "fade in ms",
        "Decay",
        (0.0, 2_000.0),
        0.0,
        Kind::Plain,
    ),
    row(
        p::LENGTH,
        "length s",
        "Decay",
        (0.05, ALL_OF_IT),
        ALL_OF_IT,
        Kind::Log,
    ),
    row(p::EARLY, "early", "Decay", (0.0, 1.0), 0.5, Kind::Plain),
    row(
        p::PRE_DELAY,
        "pre-delay ms",
        "Input",
        (0.0, 1_000.0 * PRE),
        0.0,
        Kind::Plain,
    ),
    row(
        p::SYNC,
        "pre-delay sync",
        "Input",
        (0.0, 1.0),
        0.0,
        Kind::Named(OFF_ON),
    ),
    row(
        p::DIVISION,
        "pre-delay length",
        "Input",
        (0.0, DIVISIONS.len() as f32 - 1.0),
        0.0,
        Kind::Division,
    ),
    row(
        p::FEED,
        "input",
        "Input",
        (0.0, 1.0),
        0.0,
        Kind::Named(&["Stereo", "Mono"]),
    ),
    row(
        p::LOW_CUT,
        "low cut",
        "Output",
        (20.0, 2_000.0),
        20.0,
        Kind::Log,
    ),
    row(
        p::HIGH_CUT,
        "high cut",
        "Output",
        (500.0, 20_000.0),
        20_000.0,
        Kind::Log,
    ),
    row(p::WIDTH, "width", "Output", (0.0, 2.0), 1.0, Kind::Plain),
    row(p::SWAY, "sway", "Output", (0.0, 1.0), 0.0, Kind::Plain),
    row(p::DUCK, "duck dB", "Output", (0.0, 30.0), 0.0, Kind::Plain),
    row(p::MIX, "mix", "Output", (0.0, 1.0), 0.3, Kind::Plain),
    row(
        p::OUTPUT,
        "output dB",
        "Output",
        (-24.0, 24.0),
        0.0,
        Kind::Plain,
    ),
];

/// One more than the highest number.
const COUNT: usize = 42;

/// All of them at once.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Values([f32; COUNT]);

impl Default for Values {
    fn default() -> Self {
        let mut v = [0.0; COUNT];
        for row in &ROWS {
            v[row.id as usize] = row.rest;
        }
        Self(v)
    }
}

impl Values {
    pub fn get(&self, id: u32) -> f32 {
        self.0[id as usize]
    }

    pub fn is(&self, id: u32) -> bool {
        self.get(id) >= 0.5
    }

    /// Whether that made a difference. What is no number, or none of ours, does
    /// not.
    pub fn set(&mut self, id: u32, value: f32) -> bool {
        let Some(row) = ROWS.iter().find(|r| r.id == id) else {
            return false;
        };
        if !value.is_finite() {
            return false;
        }
        let mut value = value.clamp(row.range.0, row.range.1);
        match row.kind {
            Kind::Space => value = spaces::at(value).map_or(OWN, |s| s.number) as f32,
            Kind::Named(_) | Kind::Division => value = value.floor(),
            Kind::Plain | Kind::Log => {}
        }
        let was = std::mem::replace(&mut self.0[id as usize], value);
        was != value
    }

    pub fn infos(&self) -> Vec<ParamInfo> {
        let info = |row: &Row| {
            let (v, (min, max)) = (self.get(row.id), row.range);
            let info = match row.kind {
                Kind::Plain => ParamInfo::new(row.id, row.name, min, max, v),
                Kind::Log => ParamInfo::new(row.id, row.name, min, max, v).log(),
                Kind::Named(names) => ParamInfo::choice(row.id, row.name, names, v),
                Kind::Division => {
                    ParamInfo::choice(row.id, row.name, &DIVISIONS.map(|(name, _)| name), v)
                }
                Kind::Space => {
                    let mut names: Vec<(f32, String)> = (spaces::all().iter())
                        .map(|s| (s.number as f32, s.name.to_string()))
                        .collect();
                    names.push((OWN as f32, "Your Own File".into()));
                    let groups = FAMILIES.map(|(from, name)| (from as f32, name.to_string()));
                    ParamInfo::stepped(row.id, row.name, min, max, v)
                        .named(names)
                        .grouped(groups.to_vec())
                }
            };
            info.with_default(row.rest).in_section(row.section)
        };
        ROWS.iter().map(info).collect()
    }
}

/// How long before it begins, in seconds, at this tempo. One that is too long
/// is halved until it fits.
pub fn wait(value: impl Fn(u32) -> f32, tempo: f64) -> f32 {
    if value(p::SYNC) < 0.5 {
        return 0.001 * value(p::PRE_DELAY);
    }
    let last = DIVISIONS.len() - 1;
    let (_, beats) = DIVISIONS[(value(p::DIVISION).max(0.0) as usize).min(last)];
    let mut seconds = beats * 60.0 / tempo.clamp(10.0, 1_000.0);
    while seconds > f64::from(PRE) {
        seconds /= 2.0;
    }
    seconds as f32
}

/// Those of them that the response is made by.
pub const SHAPES: [u32; 13] = [
    p::SPACE,
    p::SIZE,
    p::REVERSE,
    p::TRIM,
    p::DECAY,
    p::LOW,
    p::HIGH,
    p::LOW_AT,
    p::HIGH_AT,
    p::START,
    p::FADE_IN,
    p::LENGTH,
    p::EARLY,
];

/// What the response is to be like.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub space: u32,
    pub size: f32,
    pub reverse: bool,
    pub trim: bool,
    pub bands: Bands,
    /// These in seconds.
    pub start: f32,
    pub fade_in: f32,
    pub length: f32,
    pub early: f32,
}

impl Shape {
    pub fn read(value: impl Fn(u32) -> f32) -> Self {
        Self {
            space: spaces::at(value(p::SPACE)).map_or(OWN, |s| s.number),
            size: value(p::SIZE),
            reverse: value(p::REVERSE) >= 0.5,
            trim: value(p::TRIM) >= 0.5,
            bands: Bands::read(&value),
            start: 0.001 * value(p::START),
            fade_in: 0.001 * value(p::FADE_IN),
            length: value(p::LENGTH),
            early: value(p::EARLY),
        }
    }
}

/// How much longer or shorter than it was each frequency is to ring.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bands {
    pub decay: f32,
    pub low: f32,
    pub high: f32,
    pub low_at: f32,
    pub high_at: f32,
}

impl Bands {
    pub fn read(value: impl Fn(u32) -> f32) -> Self {
        Self {
            decay: value(p::DECAY),
            low: value(p::LOW),
            high: value(p::HIGH),
            low_at: value(p::LOW_AT),
            high_at: value(p::HIGH_AT),
        }
    }

    /// As it was?
    pub fn is_flat(&self) -> bool {
        [self.decay, self.low, self.high]
            .iter()
            .all(|x| (x - 1.0).abs() < 1e-4)
    }

    /// How many times as long `hz` rings.
    pub fn at(&self, hz: f32) -> f32 {
        let low = 1.0 / (1.0 + (hz / self.low_at).powi(2));
        let high = 1.0 / (1.0 + (self.high_at / hz.max(1.0)).powi(2));
        self.decay * alike::powf(self.low, low) * alike::powf(self.high, high)
    }

    /// The decays `was` become these.
    pub fn of(&self, was: &Times) -> Times {
        std::array::from_fn(|b| was[b] * self.at(CENTRES[b]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_number_is_one_parameters_and_every_rest_is_in_its_range() {
        let v = Values::default();
        for (k, row) in ROWS.iter().enumerate() {
            assert!(ROWS[..k].iter().all(|r| r.id != row.id), "{}", row.id);
            assert!((row.id as usize) < COUNT, "{}", row.id);
            assert!(row.range.0 <= row.rest && row.rest <= row.range.1);
            assert_eq!(v.get(row.id), row.rest);
        }
        let mut same = v;
        for id in SHAPES {
            assert!(!same.set(id, v.get(id)), "{id} rests where it is put");
        }
    }

    #[test]
    fn a_value_that_makes_no_sense_is_let_be() {
        let mut v = Values::default();
        for x in [f32::NAN, f32::INFINITY] {
            assert!(!v.set(p::MIX, x));
        }
        assert!(!v.set(7, 1.0) && !v.set(9_999, 1.0));
        assert!(v.set(p::MIX, 40.0) && v.get(p::MIX) == 1.0);
        // Between two spaces is the one below.
        assert!(v.set(p::SPACE, 39.0) && v.get(p::SPACE) == 24.0);
        assert!(v.set(p::SPACE, 1e9) && v.get(p::SPACE) == OWN as f32);
    }
}
