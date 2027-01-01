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
//! A synthesiser may ask for two more to a slot ([`Board::more`]): a second
//! source that turns the first up and down (*via*: the wheel lets the vibrato
//! in), and how the first is bent before it is used.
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
    /// The parameter that says whether it is heard, if it is something that can
    /// be. What moves something runs whether it is heard or not.
    pub switch: Option<u32>,
}

impl Source {
    pub fn new(name: &str, short: &str, both_ways: bool) -> Self {
        Self {
            name: name.into(),
            short: short.into(),
            both_ways,
            switch: None,
        }
    }

    /// It is heard as well, while this parameter is on.
    pub fn heard_by(self, switch: u32) -> Self {
        Self {
            switch: Some(switch),
            ..self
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
    /// Turns that a phase is ahead, or how many times faster it goes: finer near
    /// nothing as well.
    Turns,
    Octaves,
    /// Twice as quick, or half: octaves of time.
    Times,
    /// What the knob itself is, written like this: so many more of that, half an
    /// amount going half as far.
    Own(&'static str),
}

/// What has to be on for something to be there to be moved.
#[derive(Clone, Copy, Debug)]
pub struct Needs {
    pub switch: u32,
    /// What to put that at, if it is at nothing.
    pub at: f32,
    /// Whether it has to be heard, and not only run for what it moves itself.
    pub heard: bool,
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
    /// Whether it is there only for the projects that have it: nobody is offered
    /// it any more.
    pub past: bool,
    pub needs: Option<Needs>,
    /// It is only there while this parameter is at this.
    pub only: Option<(u32, f32)>,
    /// It is only there while this parameter is at anything but nothing.
    pub with: Option<u32>,
}

impl Dest {
    pub fn new(name: impl Into<String>, knob: Option<u32>, measure: Measure, most: f32) -> Self {
        let usual = match measure {
            Measure::Share => 0.35,
            Measure::Semis => 0.5,
            Measure::Turns => 0.18,
            Measure::Octaves => 2.0,
            Measure::Times => 1.0,
            Measure::Own(_) => most / 2.0,
        };
        Self {
            name: name.into(),
            under: String::new(),
            knob,
            measure,
            most,
            usual,
            past: false,
            needs: None,
            only: None,
            with: None,
        }
    }

    /// As it was once, for the projects that have it.
    pub fn no_longer(self) -> Self {
        Self { past: true, ..self }
    }

    /// It takes `switch` to be on, and `at` is what to put that at.
    pub fn needing(self, switch: u32, at: f32, heard: bool) -> Self {
        let needs = Some(Needs { switch, at, heard });
        Self { needs, ..self }
    }

    /// There only while `param` is at `value`.
    pub fn only_at(self, param: u32, value: f32) -> Self {
        let only = Some((param, value));
        Self { only, ..self }
    }

    /// There only while `param` is at anything but nothing.
    pub fn only_with(self, param: u32) -> Self {
        let with = Some(param);
        Self { with, ..self }
    }

    /// Whether it is something to offer, as the parameters `at` are now.
    pub fn offered(&self, at: impl Fn(u32) -> f32) -> bool {
        let there = self.with.is_none_or(|id| at(id) >= 0.5);
        !self.past && there && self.only.is_none_or(|(id, v)| at(id) == v)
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
            Measure::Semis | Measure::Turns => self.most * amount * amount.abs(),
            _ => self.most * amount,
        }
    }

    /// The amount that reaches `by`: [`reach`](Self::reach) backwards.
    pub fn amount(&self, by: f32) -> f32 {
        let a = by / self.most;
        let a = match self.measure {
            Measure::Semis | Measure::Turns => a.abs().sqrt().copysign(a),
            _ => a,
        };
        a.clamp(-1.0, 1.0)
    }

    /// Where on its knob, 0 to 1, something at `value` is when it has been moved
    /// `by` so much.
    pub fn moved(&self, info: &ParamInfo, value: f32, by: f32) -> f32 {
        match self.measure {
            Measure::Share => (info.travel(value) + by).clamp(0.0, 1.0),
            Measure::Turns => (value + by - (value + by).floor()).clamp(0.0, 1.0),
            Measure::Semis | Measure::Own(_) => info.travel(value + by),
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
            Measure::Turns => format!("{by:+.2} turns"),
            Measure::Own(what) if by.abs() < 9.95 => format!("{by:+.1} {what}"),
            Measure::Own(what) => format!("{by:+.0} {what}"),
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
    /// And of the two more there are to each, if there are.
    pub more: Option<u32>,
}

/// What a source at `x` (−1 to 1) comes to when it is bent by `k`: see
/// [`bend_of`]. It begins and ends where it did.
#[inline]
pub fn bent(x: f32, k: f32) -> f32 {
    let a = x.abs().min(1.0);
    (a / (a + (1.0 - a) * k)).copysign(x)
}

/// What a curve from −1 to 1 is for [`bent`]: over nothing the source does
/// little until late, under it nearly everything at once.
pub fn bend_of(curve: f32) -> f32 {
    (5.0 * curve.clamp(-1.0, 1.0)).exp2()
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

    /// The source that lets the first of slot `n` through, if there can be one.
    pub fn via(&self, n: u32) -> Option<u32> {
        self.more.map(|first| first + 2 * n)
    }
    /// And how the first is bent.
    pub fn curve(&self, n: u32) -> Option<u32> {
        self.more.map(|first| first + 2 * n + 1)
    }

    /// What leaves slot `n` empty, with nothing left of what was in it: where
    /// from, where to and how far, and then the rest.
    pub fn nothing(&self, n: u32) -> Vec<(u32, f32)> {
        let all = [Some(self.source(n)), Some(self.dest(n)), Some(self.amount(n))];
        let all = all.into_iter().chain([self.via(n), self.curve(n)]);
        all.flatten().map(|id| (id, 0.0)).collect()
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
        let more = |n: u32| {
            let name = |what: &str| format!("Mod {} {what}", n + 1);
            let via = self.via(n).map(|id| {
                let mut via = ParamInfo::choice(id, name("via"), &sources, 0.0);
                via.choices[0].1 = "Always".into();
                via
            });
            let curve = self.curve(n);
            let curve = curve.map(|id| ParamInfo::new(id, name("curve"), -1.0, 1.0, 0.0));
            via.into_iter()
                .chain(curve)
                .map(|p| p.in_section("Modulation"))
        };
        let slots = (0..self.slots).flat_map(slot);
        slots.chain((0..self.slots).flat_map(more)).collect()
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
        let mut all = self.dests.iter();
        all.position(|d| d.knob == Some(knob) && !d.past)
    }

    /// What to turn on for `to` to be there to be moved, if it is not: `runs` says
    /// whether what a switch is of moves something itself, and so is there
    /// anyway.
    pub fn wakes(
        &self,
        to: usize,
        at: impl Fn(u32) -> f32,
        runs: impl Fn(u32) -> bool,
    ) -> Option<(u32, f32)> {
        let needs = self.dests[to].needs?;
        let there = at(needs.switch) >= 0.5 || (!needs.heard && runs(needs.switch));
        (!there).then_some((needs.switch, needs.at))
    }

    /// What is in slot `n`, if it is in use, as the parameters `at` are now.
    pub fn slot(&self, n: u32, at: impl Fn(u32) -> f32) -> Option<Route> {
        let from = self.source_at(at(self.source(n)));
        let amount = at(self.amount(n));
        if from == 0 || amount == 0.0 {
            return None;
        }
        let to = self.dest_at(at(self.dest(n)));
        Some(Route {
            from,
            to,
            reach: self.dests[to].reach(amount),
            via: self.via(n).map_or(0, |id| self.source_at(at(id))),
            bend: self.curve(n).map_or(1.0, |id| match at(id) {
                0.0 => 1.0,
                curve => bend_of(curve),
            }),
        })
    }

    /// The slots in use, as the parameters `at` are now.
    pub fn read<const N: usize>(&self, at: impl Fn(u32) -> f32) -> Routes<N> {
        let mut out = Routes::default();
        for n in 0..self.slots.min(N as u32) {
            if let Some(route) = self.slot(n, &at) {
                out.push(route);
            }
        }
        out
    }
}

/// One slot in use.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Route {
    pub from: usize,
    pub to: usize,
    pub reach: f32,
    /// The source that turns it up and down; 0 for none.
    pub via: usize,
    /// As [`bent`] has it; 1 for straight.
    pub bend: f32,
}

impl Default for Route {
    fn default() -> Self {
        Self {
            from: 0,
            to: 0,
            reach: 0.0,
            via: 0,
            bend: 1.0,
        }
    }
}

impl Route {
    /// What it comes to with the sources at `from`.
    #[inline(always)]
    pub fn now(&self, from: &[f32]) -> f32 {
        let mut x = from[self.from];
        if self.bend != 1.0 {
            x = bent(x, self.bend);
        }
        if self.via != 0 {
            x *= from[self.via];
        }
        x * self.reach
    }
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
    /// One more, if there is room.
    pub fn push(&mut self, route: Route) {
        if let Some(to) = self.all.get_mut(self.count) {
            *to = route;
            self.count += 1;
        }
    }

    pub fn each(&self) -> &[Route] {
        &self.all[..self.count]
    }

    /// Whether anything is moved by `source`.
    pub fn uses(&self, source: usize) -> bool {
        self.each().iter().any(|r| r.from == source || r.via == source)
    }

    /// Add what the sources, being at `from`, make of each destination.
    #[inline(always)]
    pub fn add(&self, from: &[f32], to: &mut [f32]) {
        for r in self.each() {
            to[r.to] += r.now(from);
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
                Dest::new("Peak", Some(6), Measure::Own("dB"), 30.0),
            ],
            first: 100,
            slots: 4,
            more: None,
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

    #[test]
    fn a_second_source_lets_the_first_through_and_a_curve_bends_it() {
        let board = Board {
            more: Some(200),
            ..board()
        };
        let ids: Vec<u32> = board.params().iter().map(|p| p.id).collect();
        assert_eq!(ids, (100..112).chain(200..208).collect::<Vec<_>>());
        let at = |id: u32| match id {
            100 | 101 | 102 => 1.0, // the LFO to the level, all the way
            200 => 2.0,             // as far as the velocity lets it
            201 => 0.6,
            _ => 0.0,
        };
        let routes: Routes<4> = board.read(at);
        assert!(routes.uses(1) && routes.uses(2));
        let after = |lfo: f32, velocity: f32| {
            let mut to = [0.0; 4];
            routes.add(&[0.0, lfo, velocity], &mut to);
            to[1]
        };
        assert_eq!((after(1.0, 0.5), after(1.0, 0.0)), (0.5, 0.0));
        assert_eq!((after(-1.0, 1.0), after(0.0, 1.0)), (-1.0, 0.0));
        assert!((after(0.5, 1.0) - 1.0 / 9.0).abs() < 1e-6);
        assert_eq!(after(-0.5, 1.0), -after(0.5, 1.0));
    }
}
