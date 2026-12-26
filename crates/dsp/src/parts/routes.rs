//! **What moves what**, for any synthesiser: a list of things that can move
//! others ([`Source`]), a list of things that can be moved ([`Dest`]), and so
//! many slots, each of which is a source, a destination and an amount.
//!
//! A slot is three parameters like any others, numbered from
//! [`Board::first`], so it is saved, undone, automated and learnt from a
//! controller by what already does that for a knob. The lists are the
//! synthesiser's own; a place in either is saved, so what is new goes at the
//! end.
//!
//! On the audio thread a [`Board`] is not needed: [`Board::read`] makes the
//! slots into [`Routes`] whenever a parameter has moved, and
//! [`Routes::add`] is a multiplication and an addition for each in use.

use applause_plugin::ParamInfo;

/// Something that can move something else.
#[derive(Clone, Debug)]
pub struct Source {
    pub name: String,
    /// The same in a word or two, to stand on a chip.
    pub short: String,
    /// Whether it goes both ways from nothing, −1 to 1, and not only up.
    pub both_ways: bool,
}

impl Source {
    pub fn new(name: &str, short: &str, both_ways: bool) -> Self {
        Self {
            name: name.into(),
            short: short.into(),
            both_ways,
        }
    }
}

/// What the reach of an amount is measured in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Measure {
    /// A share of the knob's travel.
    Share,
    /// Semitones. An amount is finer near nothing, where vibrato is.
    Semis,
    Octaves,
    /// Twice as quick, or half: octaves of time.
    Times,
}

/// Something that can be moved.
#[derive(Clone, Debug)]
pub struct Dest {
    pub name: String,
    /// The heading it is under in a long list; nothing for what is first in it.
    pub under: String,
    /// The parameter it moves, if there is one for it: whose knob wears an arc.
    pub knob: Option<u32>,
    pub measure: Measure,
    /// How far an amount of 1 takes it.
    pub most: f32,
    /// How far a new one goes, before anybody has said.
    pub usual: f32,
}

impl Dest {
    pub fn new(name: impl Into<String>, knob: Option<u32>, measure: Measure, most: f32) -> Self {
        let usual = match measure {
            Measure::Share => 0.35,
            Measure::Semis => 0.5,
            Measure::Octaves => 2.0,
            Measure::Times => 1.0,
        };
        Self {
            name: name.into(),
            under: String::new(),
            knob,
            measure,
            most,
            usual,
        }
    }

    /// With another idea of how far a new one goes.
    pub fn usually(self, usual: f32) -> Self {
        Self { usual, ..self }
    }

    /// In a list, under this heading.
    pub fn under(self, heading: &str) -> Self {
        Self {
            under: heading.into(),
            ..self
        }
    }

    /// How far `amount` (−1 to 1) takes it when the source is all the way up, in
    /// its own measure.
    pub fn reach(&self, amount: f32) -> f32 {
        match self.measure {
            Measure::Semis => self.most * amount * amount.abs(),
            _ => self.most * amount,
        }
    }

    /// The amount that reaches `by`: [`reach`](Self::reach) backwards.
    pub fn amount(&self, by: f32) -> f32 {
        let a = by / self.most;
        let a = match self.measure {
            Measure::Semis => a.abs().sqrt().copysign(a),
            _ => a,
        };
        a.clamp(-1.0, 1.0)
    }

    /// Where on its knob, 0 to 1, something at `value` is when it has been moved
    /// `by` so much.
    pub fn moved(&self, info: &ParamInfo, value: f32, by: f32) -> f32 {
        match self.measure {
            Measure::Share => (info.travel(value) + by).clamp(0.0, 1.0),
            Measure::Semis => info.travel(value + by),
            Measure::Octaves => info.travel(value * by.exp2()),
            Measure::Times => info.travel(value * by.exp2()),
        }
    }

    /// How far it reaches, in words.
    pub fn say(&self, by: f32) -> String {
        match self.measure {
            Measure::Semis if by.abs() < 0.995 => format!("{:+.0} ct", by * 100.0),
            Measure::Semis => format!("{by:+.1} st"),
            Measure::Octaves => format!("{by:+.1} oct"),
            Measure::Times => format!("× {:.2}", by.exp2()),
            Measure::Share => format!("{:+.0} %", by * 100.0),
        }
    }
}

/// The lists, and where the slots' parameters are.
#[derive(Debug)]
pub struct Board {
    /// The first of them is nothing at all.
    pub sources: Vec<Source>,
    pub dests: Vec<Dest>,
    /// The number of the first slot's first parameter; three to a slot.
    pub first: u32,
    pub slots: u32,
}

impl Board {
    /// The parameter that says what moves the thing in slot `n`.
    pub const fn source(&self, n: u32) -> u32 {
        self.first + 3 * n
    }
    /// What slot `n` moves.
    pub const fn dest(&self, n: u32) -> u32 {
        self.first + 3 * n + 1
    }
    /// How far, from −1 to 1: see [`Dest::reach`].
    pub const fn amount(&self, n: u32) -> u32 {
        self.first + 3 * n + 2
    }

    /// The slots' parameters.
    pub fn params(&self) -> Vec<ParamInfo> {
        let sources: Vec<&str> = self.sources.iter().map(|s| s.name.as_str()).collect();
        let dests: Vec<&str> = self.dests.iter().map(|d| d.name.as_str()).collect();
        let slot = |n: u32| {
            let name = |what: &str| format!("Mod {} {what}", n + 1);
            [
                ParamInfo::choice(self.source(n), name("source"), &sources, 0.0),
                ParamInfo::choice(self.dest(n), name("to"), &dests, 0.0),
                ParamInfo::new(self.amount(n), name("amount"), -1.0, 1.0, 0.0),
            ]
            .map(|p| p.in_section("Modulation"))
        };
        (0..self.slots).flat_map(slot).collect()
    }

    /// Which source, or which destination, a parameter at `v` means.
    pub fn source_at(&self, v: f32) -> usize {
        (v.max(0.0).round() as usize).min(self.sources.len() - 1)
    }
    pub fn dest_at(&self, v: f32) -> usize {
        (v.max(0.0).round() as usize).min(self.dests.len() - 1)
    }

    /// What can be moved that has this parameter for a knob.
    pub fn moves(&self, knob: u32) -> Option<usize> {
        self.dests.iter().position(|d| d.knob == Some(knob))
    }

    /// The slots in use, as the parameters `at` are now.
    pub fn read<const N: usize>(&self, at: impl Fn(u32) -> f32) -> Routes<N> {
        let mut out = Routes::default();
        for n in 0..self.slots.min(N as u32) {
            let from = self.source_at(at(self.source(n)));
            let amount = at(self.amount(n));
            if from == 0 || amount == 0.0 {
                continue;
            }
            let to = self.dest_at(at(self.dest(n)));
            let reach = self.dests[to].reach(amount);
            out.all[out.count] = Route { from, to, reach };
            out.count += 1;
        }
        out
    }
}

/// One slot in use.
#[derive(Clone, Copy, Debug, Default)]
pub struct Route {
    pub from: usize,
    pub to: usize,
    pub reach: f32,
}

/// Those in use, up to `N`.
#[derive(Clone, Copy, Debug)]
pub struct Routes<const N: usize> {
    all: [Route; N],
    count: usize,
}

impl<const N: usize> Default for Routes<N> {
    fn default() -> Self {
        Self {
            all: [Route::default(); N],
            count: 0,
        }
    }
}

impl<const N: usize> Routes<N> {
    pub fn each(&self) -> &[Route] {
        &self.all[..self.count]
    }

    /// Whether anything is moved by `source`.
    pub fn uses(&self, source: usize) -> bool {
        self.each().iter().any(|r| r.from == source)
    }

    /// Add what the sources, being at `from`, make of each destination.
    #[inline(always)]
    pub fn add(&self, from: &[f32], to: &mut [f32]) {
        for r in self.each() {
            to[r.to] += from[r.from] * r.reach;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn board() -> Board {
        Board {
            sources: vec![
                Source::new("Off", "Off", false),
                Source::new("LFO", "LFO", true),
                Source::new("Velocity", "Vel", false),
            ],
            dests: vec![
                Dest::new("Pitch", None, Measure::Semis, 24.0),
                Dest::new("Level", Some(3), Measure::Share, 1.0),
                Dest::new("Cutoff", Some(4), Measure::Octaves, 8.0),
                Dest::new("Decay", Some(5), Measure::Times, 4.0),
            ],
            first: 100,
            slots: 4,
        }
    }

    #[test]
    fn a_reach_is_an_amount_and_back() {
        for dest in &board().dests {
            for a in [-1.0, -0.3, 0.0, 0.05, 0.7] {
                let back = dest.amount(dest.reach(a));
                assert!((back - a).abs() < 1e-5, "{} {a}", dest.name);
            }
        }
    }

    #[test]
    fn the_slots_in_use_are_added_up() {
        let board = board();
        let ids: Vec<u32> = board.params().iter().map(|p| p.id).collect();
        assert_eq!(ids, (100..112).collect::<Vec<_>>());
        let at = |id: u32| match id {
            100 => 1.0, // the LFO to the level, half
            101 => 1.0,
            102 => 0.5,
            103 => 0.0, // nothing to the pitch
            105 => 1.0,
            106 => 2.0, // the velocity to the level too
            107 => 1.0,
            108 => -0.25,
            109 => 2.0, // and by nothing at all to the cutoff
            110 => 2.0,
            _ => 0.0,
        };
        let routes: Routes<4> = board.read(at);
        assert_eq!(routes.each().len(), 2);
        assert!(routes.uses(1) && routes.uses(2));
        let mut to = [0.0; 4];
        routes.add(&[9.0, -1.0, 1.0], &mut to);
        assert_eq!(to, [0.0, -0.75, 0.0, 0.0]);
    }
}
