//! What a bass player and a comping player have in common.
//!
//! Each is a [`Preset`]: a name somebody would ask for, an engine that knows
//! how that sort of part is made, and where its knobs rest. An engine deals in
//! events rather than notes: "the fifth, here, this long". Everything that is
//! a matter of time or touch is done to the events, once, for all engines; the
//! notes are only looked up afterwards, against whichever chord holds by then.
//! That order is what makes an approach note still lead to the next note after
//! the density knob has taken the one that used to be next.

use crate::dice::{pick, roll, wobble};
use crate::grooves::{self, is_compound, PartKind, Swing, SwingUnit, TRIPLET};
use crate::harmony::{Backing, Harmony};
use crate::param::{Knobs, ParamSpec, Params, OFF_ON};
use crate::pattern::{Pattern, PatternNote};
use applause_time::{MusicalTime, PPQN};

pub(crate) const STEP: i64 = PPQN / 4;

/// Which chair.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Role {
    Bass,
    Comp,
}

/// A way of making one kind of part, and the knobs it has.
pub struct Engine {
    pub id: &'static str,
    pub name: &'static str,
    pub help: &'static str,
    /// The knobs only this engine has; [`COMMON`] come after them.
    pub own: &'static [ParamSpec],
    pub(crate) run: fn(&Ctx) -> Vec<Ev>,
}

/// A named bass line or comping style.
pub struct Preset {
    /// Stable, `bass/walking` or `comp/skank`.
    pub id: &'static str,
    pub name: &'static str,
    /// A path, like a groove's: "Country/Two-step".
    pub genre: &'static str,
    /// Space between them; [`Preset::tags`] splits.
    pub(crate) tags: &'static str,
    pub role: Role,
    /// The [`Engine`]'s id.
    pub engine: &'static str,
    /// A General MIDI program that suits it, counted from 0: for a preview.
    pub program: u8,
    /// The rhythm, for engines that play a written one.
    pub(crate) cell: &'static str,
    /// Where the knobs rest, where that is not where the engine has them.
    pub(crate) settings: &'static [(&'static str, f32)],
    /// Lowest and highest note it uses.
    pub range: (u8, u8),
}

/// The knobs every engine has.
pub const COMMON: &[ParamSpec] = &[
    grooves::shape::SWING,
    ParamSpec::choice(
        "swing_unit",
        "Swings",
        &["Eighths", "Sixteenths"],
        0,
        "Which notes the swing dial moves.",
    ),
    ParamSpec::dial(
        "density",
        "Density",
        (-1.0, 1.0),
        0.0,
        "Left leaves notes out, the weakest first; right says some of them twice.",
    ),
    ParamSpec::dial(
        "syncopation",
        "Syncopation",
        (0.0, 1.0),
        0.0,
        "Pulls notes off the beat, an eighth early. The first of the bar stays.",
    ),
    ParamSpec::choice(
        "anticipate",
        "Anticipate",
        &["No", "By a sixteenth", "By an eighth"],
        0,
        "Plays each new chord a little before it comes.",
    ),
    ParamSpec::dial(
        "length",
        "Note length",
        (0.1, 1.5),
        1.0,
        "Below 1 is shorter than written, down to staccato; above runs on into the next note.",
    ),
    ParamSpec::choice(
        "time",
        "Time",
        &["Half-time", "As written", "Double-time"],
        1,
        "The same part at half or twice the pace, over the same chords.",
    ),
    ParamSpec::choice(
        "octaves",
        "Octaves",
        &["Single", "Doubled on the beat", "Doubled", "Alternating"],
        0,
        "Adds the octave to some notes or all of them, or plays every other one there.",
    ),
    ParamSpec::count("register", "Register", (-2, 2), 0, "Octaves up or down."),
    ParamSpec::dial(
        "ghosts",
        "Ghost notes",
        (0.0, 1.0),
        0.0,
        "Dead strokes in the gaps.",
    ),
    ParamSpec::choice(
        "vary",
        "Vary every",
        &["Never", "2 bars", "4 bars", "8 bars"],
        2,
        "How often a bar ends differently.",
    ),
    ParamSpec::count(
        "euclid",
        "Euclid hits",
        (0, 16),
        0,
        "Spreads this many notes evenly over the steps below in place of the rhythm; 0 leaves it.",
    ),
    ParamSpec::count(
        "euclid_steps",
        "Euclid steps",
        (2, 16),
        8,
        "How many sixteenths the hits are spread over.",
    ),
    ParamSpec::count(
        "euclid_turn",
        "Euclid turn",
        (0, 15),
        0,
        "How far round the cycle starts.",
    ),
    grooves::shape::ACCENT,
    ParamSpec::dial(
        "push",
        "Pocket",
        (-1.0, 1.0),
        0.0,
        "Left plays ahead of the beat, right behind it.",
    ),
    grooves::shape::HUMANISE,
    grooves::shape::SEED,
];

/// What to play, before anybody has looked at a chord.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum What {
    // ---- one note, measured from the chord ----
    Root,
    Second,
    /// The chord's own third, whichever it is.
    Third,
    /// The blue one and the bright one, whatever the chord says.
    MinorThird,
    MajorThird,
    Fourth,
    FlatFifth,
    Fifth,
    Sixth,
    Seventh,
    /// The fifth under the root.
    FifthBelow,
    /// The root of the chord that comes next.
    Next,
    /// A note beside the one that follows, to lead into it.
    Lead,
    /// So many steps of the key below (or above) the next root.
    Run(i8),
    /// So many steps of the key above the root.
    Scale(i8),
    /// An exact pitch: the engine looked for itself.
    Pitch(i32),
    /// A stroke with no pitch to speak of.
    Dead,
    // ---- several, taken from a voicing ----
    /// All of it.
    Chord,
    /// The top so many notes.
    Top(u8),
    /// One note, counted from the top (0) or from the bottom.
    FromTop(u8),
    FromBottom(u8),
    /// All of it, low string first or high string first.
    Down,
    Up,
    /// Every string, damped.
    Chuck,
    /// The chord's bass note below the voicing, or its fifth.
    Bass,
    BassFifth,
}

impl What {
    pub(crate) fn is_dead(self) -> bool {
        matches!(self, What::Dead | What::Chuck)
    }
}

/// One thing to play.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Ev {
    pub at: i64,
    pub len: i64,
    pub level: f32,
    pub what: What,
    /// Octaves away from where it would be.
    pub oct: i32,
    /// When to look up the chord, for a note that comes before its chord does.
    pub heard: i64,
    /// Never dropped, moved or varied: the engine means it.
    pub fixed: bool,
    /// Held a moment into the note after it, which a mono synth plays as a
    /// glide.
    pub slide: bool,
}

impl Ev {
    pub(crate) fn new(at: i64, len: i64, level: f32, what: What) -> Self {
        Self {
            at,
            len,
            level,
            what,
            oct: 0,
            heard: at,
            fixed: false,
            slide: false,
        }
    }

    pub(crate) fn up(mut self, octaves: i32) -> Self {
        self.oct += octaves;
        self
    }

    pub(crate) fn fixed(mut self) -> Self {
        self.fixed = true;
        self
    }
}

/// What an engine is told.
pub(crate) struct Ctx<'a> {
    pub harmony: Harmony,
    pub meter: (u8, u8),
    /// Ticks in a bar, in a felt beat, and altogether.
    pub bar: i64,
    pub beat: i64,
    pub len: i64,
    /// What each bar is for.
    pub parts: Vec<PartKind>,
    pub knobs: &'a Knobs,
    pub range: (i32, i32),
    pub seed: u64,
    pub cell: &'a Cell,
}

impl Ctx<'_> {
    pub(crate) fn bars(&self) -> i64 {
        (self.len + self.bar - 1) / self.bar
    }

    /// The beats of the bar at `at`, each with its length. What is felt, not
    /// what is written: two to a bar of 6/8, and 7/8 goes two, two, three.
    pub(crate) fn pulses(&self, at: i64) -> Vec<(i64, i64)> {
        let eighth = PPQN / 2;
        let one = match self.beat {
            b if b >= PPQN => b,
            _ => PPQN,
        };
        let n = (self.bar / one).max(1);
        (0..n)
            .map(|i| {
                let last = i + 1 == n;
                let len = if last { self.bar - i * one } else { one };
                (at + i * one, len.max(eighth))
            })
            .collect()
    }

    /// The off-beat of a beat this long: half way, or the last third of a
    /// dotted one.
    pub(crate) fn off(&self, len: i64) -> i64 {
        if is_compound(self.meter) {
            len * 2 / 3
        } else {
            (len / 2 / STEP).max(1) * STEP
        }
    }

    /// The written part, read with a table from character to what it means.
    pub(crate) fn read(&self, mean: impl Fn(char) -> Option<(What, i32, f32)>) -> Vec<Ev> {
        let every = match self.knobs.count("vary") {
            1 => 2,
            2 => 4,
            3 => 8,
            _ => 0,
        };
        let mut out = Vec::new();
        // Each part counts its own bars, so that a two-bar riff starts over
        // with its section.
        let mut since = 0;
        let mut last = None;
        for (b, at, part) in self.each_bar() {
            since = if last == Some(part) { since + 1 } else { 0 };
            last = Some(part);
            let varied = part == PartKind::Main && every > 0 && (b + 1) % every == 0;
            let part = if varied { PartKind::Variation } else { part };
            let n = if varied { 0 } else { since };
            for (x, c, len) in self.cell.bar(part, n, self.meter) {
                if let Some((what, oct, level)) = mean(c) {
                    out.push(Ev::new(at + x, len, level, what).up(oct));
                }
            }
        }
        out
    }

    /// The same question at another pace: a bar of this one is `num / den` of
    /// a bar of the first.
    fn scaled(&self, num: i64, den: i64) -> Ctx<'_> {
        let bars = (self.bars() * num + den - 1) / den;
        let parts = (0..bars)
            .map(|b| {
                let was = (b * den / num) as usize;
                self.parts.get(was).copied().unwrap_or(PartKind::Main)
            })
            .collect();
        Ctx {
            harmony: self.harmony.scaled(num, den),
            len: self.len * num / den,
            parts,
            ..*self
        }
    }

    /// Which chord a note at `at` would be leading to: the next one if it is
    /// no more than two beats off, else whatever holds at the next bar line.
    /// The end of the piece leads back to its beginning.
    pub(crate) fn coming(&self, at: i64) -> usize {
        let soon = self.change_in(at + 1, at + 2 * self.beat.max(PPQN) + 1);
        let when = soon.unwrap_or((at / self.bar + 1) * self.bar);
        if when >= self.len {
            0
        } else {
            self.harmony.index_at(when)
        }
    }

    /// Whether a chord starts inside `from..to`, and where.
    pub(crate) fn change_in(&self, from: i64, to: i64) -> Option<i64> {
        let found = self
            .harmony
            .segments()
            .iter()
            .find(|s| s.at >= from && s.at < to);
        found.map(|s| s.at)
    }

    /// Bar by bar, each with its part.
    pub(crate) fn each_bar(&self) -> impl Iterator<Item = (i64, i64, PartKind)> + '_ {
        (0..self.bars()).map(|b| (b, b * self.bar, self.parts[b as usize]))
    }
}

// ---- written rhythms ----

/// A rhythm written as text, one for each part that has its own.
///
/// `R--r--5-|R---5-8- / fill R-5-8-a- / bridge R-------`. A bar is as many
/// characters as divide it, as in a drum grid; what the characters mean is up
/// to who reads it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Cell {
    /// Each section's bars, each a list of characters.
    sections: Vec<(PartKind, Vec<Vec<char>>)>,
    /// The meter it was written in.
    meter: (u8, u8),
}

impl Cell {
    pub(crate) fn parse(text: &str, meter: (u8, u8)) -> Cell {
        let mut sections = Vec::new();
        for section in text.split('/').map(str::trim).filter(|s| !s.is_empty()) {
            let (kind, bars) = match section.split_once(' ') {
                Some(("var", r)) => (PartKind::Variation, r),
                Some(("fill", r)) => (PartKind::Fill, r),
                Some(("bridge", r)) => (PartKind::Bridge, r),
                Some(("break", r)) => (PartKind::Break, r),
                _ => (PartKind::Main, section),
            };
            let bars = bars
                .split('|')
                .map(|b| b.chars().filter(|c| !c.is_whitespace()).collect())
                .collect();
            sections.push((kind, bars));
        }
        Cell { sections, meter }
    }

    pub(crate) fn has(&self, kind: PartKind) -> bool {
        self.sections.iter().any(|(k, _)| *k == kind)
    }

    fn section(&self, kind: PartKind) -> &[Vec<char>] {
        let find = |k| self.sections.iter().find(|(s, _)| *s == k);
        find(kind)
            .or_else(|| find(PartKind::Main))
            .map_or(&[], |(_, bars)| bars)
    }

    /// Whether it is written in triplets.
    fn is_triplet(&self) -> bool {
        let beats = self.meter.0 as usize;
        !is_compound(self.meter)
            && self
                .section(PartKind::Main)
                .iter()
                .any(|b| b.len() % beats == 0 && (b.len() / beats).is_multiple_of(3) && b.len() > 1)
    }

    /// Reads bar `n` of a part as `(position, character, ticks held)`, for a
    /// bar of `meter`.
    ///
    /// Between meters of one kind a bar is cut short, or says its second half
    /// again. Between quarters and dotted quarters it is read beat for beat,
    /// so that four of 4/4 are four of 12/8 and two bars of 6/8.
    pub(crate) fn bar(&self, kind: PartKind, n: i64, meter: (u8, u8)) -> Vec<(i64, char, i64)> {
        let bars = self.section(kind);
        if bars.is_empty() || bars.iter().any(Vec::is_empty) {
            return vec![];
        }
        let (own, bar) = (Pattern::bar(self.meter).0, Pattern::bar(meter).0);
        let (from, to) = (is_compound(self.meter), is_compound(meter));
        // The span of the cell this bar covers, in the cell's own ticks.
        let (start, span) = match (from, to) {
            (false, true) => (n * (bar * 2 / 3), bar * 2 / 3),
            (true, false) if meter.1 == 4 => (n * (bar * 3 / 2), bar * 3 / 2),
            _ => (n * own, bar),
        };
        let place = |x: i64| match (from, to) {
            (false, true) => {
                let (b, x) = (x.div_euclid(PPQN), x.rem_euclid(PPQN));
                let x = if self.is_triplet() {
                    x * 3 / 2
                } else if x <= PPQN / 2 {
                    x * 2
                } else {
                    PPQN + (x - PPQN / 2)
                };
                b * PPQN * 3 / 2 + x
            }
            (true, false) if meter.1 == 4 => x * 2 / 3,
            _ => x,
        };
        let mut out: Vec<(i64, char, i64)> = Vec::new();
        let mut x = 0;
        while x < span {
            let at = start + x;
            // A bar longer than its cell goes on from the cell's middle.
            let at = if from == to && x >= own {
                start + own / 2 + (x - own) % (own - own / 2)
            } else {
                at
            };
            let steps = &bars[at.div_euclid(own).rem_euclid(bars.len() as i64) as usize];
            let step = own / steps.len() as i64;
            match steps[(at.rem_euclid(own) / step) as usize % steps.len()] {
                '-' | '.' => {}
                '=' => {
                    if let Some(last) = out.last_mut() {
                        last.2 = place(x + step) - last.0;
                    }
                }
                c => {
                    let here = place(x);
                    out.push((here, c, place(x + step) - here));
                }
            }
            x += step;
        }
        out.retain(|e| e.0 < bar);
        out
    }
}

// ---- presets ----

impl Preset {
    /// The broad end of the genre.
    pub fn family(&self) -> &'static str {
        self.genre.split('/').next().unwrap_or(self.genre)
    }

    pub fn tags(&self) -> impl Iterator<Item = &'static str> {
        self.tags.split_whitespace()
    }

    /// Where the preset puts the engine's knobs, for those it moves.
    pub fn settings(&self) -> impl Iterator<Item = (&'static str, f32)> {
        self.settings.iter().copied()
    }

    /// The engine that plays it.
    pub fn engine(&self) -> &'static Engine {
        let all = match self.role {
            Role::Bass => crate::bass::ENGINES,
            Role::Comp => crate::comp::ENGINES,
        };
        all.iter().find(|e| e.id == self.engine).unwrap_or(&all[0])
    }

    /// The meter its rhythm is written in: most are in 4/4, and play in
    /// anything by being cut or continued.
    fn meter(&self) -> (u8, u8) {
        match self.set("meter").unwrap_or(4.0) as u8 {
            2 => (2, 4),
            3 => (3, 4),
            6 => (6, 8),
            12 => (12, 8),
            _ => (4, 4),
        }
    }

    fn set(&self, id: &str) -> Option<f32> {
        let found = self.settings.iter().find(|(k, _)| *k == id);
        found.map(|(_, v)| *v)
    }

    fn cell(&self) -> Cell {
        Cell::parse(self.cell, self.meter())
    }

    /// Whether its rhythm is written in triplets, so that only eighths can
    /// swing in it.
    pub(crate) fn in_triplets(&self) -> bool {
        self.cell().is_triplet()
    }

    /// Every knob this preset has, resting where the preset puts it: first
    /// what is particular to the engine, then what they all share.
    pub fn knobs(&self) -> Vec<ParamSpec> {
        let triplets = self.cell().is_triplet();
        self.engine()
            .own
            .iter()
            .chain(COMMON)
            .map(|s| match self.set(s.id) {
                Some(v) => s.with_default(v),
                None if s.id == "swing" && triplets => s.with_default(TRIPLET),
                None => *s,
            })
            .collect()
    }

    /// The part, over these chords. Always the same for the same question.
    pub fn play(&self, backing: &Backing, params: &Params) -> Pattern {
        let knobs = Knobs::new(&self.knobs(), params);
        let cell = self.cell();
        let bar = Pattern::bar(backing.meter).0;
        let range = backing.range.unwrap_or(self.range);
        let shift = 12 * knobs.count("register") as i32;
        let fold = |p: u8| (p as i32 + shift).clamp(0, 127);
        let ctx = Ctx {
            harmony: Harmony::new(backing.key, &backing.chords, backing.len),
            meter: backing.meter,
            bar,
            beat: grooves::beat(backing.meter),
            len: backing.len.0,
            parts: (0..backing.bars()).map(|b| backing.part(b)).collect(),
            range: (
                fold(range.0),
                fold(range.1).max(fold(range.0) + 12).min(127),
            ),
            seed: knobs.seed(),
            knobs: &knobs,
            cell: &cell,
        };
        let events = compose(self.engine(), &ctx, &cell, &backing.hits);
        let events = in_time(events, &ctx);
        let mut notes = match self.role {
            Role::Bass => crate::bass::resolve(&events, &ctx),
            Role::Comp => crate::comp::resolve(&events, &ctx),
        };
        double(&mut notes, &ctx);
        let written = if cell.is_triplet() || is_compound(backing.meter) {
            TRIPLET
        } else {
            50.0
        };
        touch(&mut notes, &ctx, written);
        grooves::shape::tidy(Pattern::new(self.name, backing.meter, backing.len, notes))
    }
}

/// Runs the engine, at whatever pace, and gives each kind of part its due.
fn compose(engine: &Engine, ctx: &Ctx, cell: &Cell, hits: &[MusicalTime]) -> Vec<Ev> {
    let paced = |ctx: &Ctx, num: i64, den: i64| -> Vec<Ev> {
        let mut out = (engine.run)(&ctx.scaled(num, den));
        for e in &mut out {
            e.at = e.at * den / num;
            e.len = (e.len * den / num).max(1);
            e.heard = e.heard * den / num;
        }
        out
    };
    let time = ctx.knobs.count("time");
    let mut out = match time {
        0 => paced(ctx, 1, 2),
        2 => paced(ctx, 2, 1),
        _ => (engine.run)(ctx),
    };
    // A bridge that nobody wrote is the same part at half the pace: longer
    // notes, fewer of them, over the same changes.
    let bridged = ctx.parts.contains(&PartKind::Bridge) && !cell.has(PartKind::Bridge);
    if bridged {
        let slow = match time {
            2 => (engine.run)(ctx),
            0 => paced(ctx, 1, 4),
            _ => paced(ctx, 1, 2),
        };
        let is_bridge = |e: &Ev| part_at(ctx, e.at) == PartKind::Bridge;
        out.retain(|e| !is_bridge(e));
        out.extend(slow.into_iter().filter(is_bridge));
    }
    for (b, at, part) in ctx.each_bar().collect::<Vec<_>>() {
        let end = at + ctx.bar;
        match part {
            PartKind::Break if !cell.has(PartKind::Break) => {
                stop_time(&mut out, ctx, at, hits);
            }
            PartKind::Fill if !cell.has(PartKind::Fill) => fill(&mut out, ctx, at),
            PartKind::Build => {
                // Louder to the end of the stretch.
                let of = ctx.parts.iter().filter(|p| **p == PartKind::Build).count();
                let before = ctx.parts[..b as usize].iter();
                let n = before.filter(|p| **p == PartKind::Build).count();
                for e in out.iter_mut().filter(|e| e.at >= at && e.at < end) {
                    let through = n as f32 + (e.at - at) as f32 / ctx.bar as f32;
                    e.level *= 0.55 + 0.45 * through / of as f32;
                }
            }
            PartKind::Outro if b + 1 == ctx.bars() => {
                // The last bar is one note, left to ring.
                out.retain(|e| e.at < at + ctx.beat / 2 || e.at >= end);
                for e in out.iter_mut().filter(|e| e.at >= at && e.at < end) {
                    e.len = end - e.at;
                }
            }
            _ => {}
        }
    }
    out.retain(|e| e.at >= 0 && e.at < ctx.len);
    out.sort_by_key(|e| e.at);
    follow(&mut out, ctx);
    out
}

/// Where a chord changes under a held note, the new one is struck instead:
/// nobody sits on the old root through the new chord.
fn follow(out: &mut Vec<Ev>, ctx: &Ctx) {
    let starts: Vec<i64> = ctx.harmony.segments().iter().map(|s| s.at).collect();
    let mut more = Vec::new();
    for e in out.iter_mut().filter(|e| e.what != What::Next) {
        let Some(&change) = starts.iter().find(|s| **s > e.at && **s < e.at + e.len) else {
            continue;
        };
        let mut again = Ev {
            at: change,
            heard: change,
            len: e.at + e.len - change,
            ..*e
        };
        e.len = change - e.at;
        use What::*;
        again.what = match e.what {
            Chord | Top(_) | FromTop(_) | FromBottom(_) | Down | Up | Bass => e.what,
            _ => Root,
        };
        if again.len >= STEP && !matches!(e.what, Dead | Chuck) {
            more.push(again);
        }
    }
    let taken: Vec<i64> = out.iter().map(|e| e.at).collect();
    more.retain(|m| !taken.iter().any(|t| (t - m.at).abs() < STEP / 2));
    out.extend(more);
    out.sort_by_key(|e| e.at);
}

pub(crate) fn part_at(ctx: &Ctx, at: i64) -> PartKind {
    let b = (at.max(0) / ctx.bar) as usize;
    ctx.parts.get(b).copied().unwrap_or(PartKind::Main)
}

/// A break: everybody stops, and hits only when the drums do. With nothing to
/// go by, that is the first beat of the bar.
fn stop_time(out: &mut Vec<Ev>, ctx: &Ctx, at: i64, hits: &[MusicalTime]) {
    let end = at + ctx.bar;
    let sample = out
        .iter()
        .find(|e| e.at >= at && e.at < end && !e.what.is_dead())
        .copied();
    out.retain(|e| e.at < at || e.at >= end);
    let what = match sample.map(|e| e.what) {
        Some(What::Chord | What::Top(_) | What::FromTop(_) | What::FromBottom(_)) => What::Chord,
        Some(What::Bass | What::BassFifth) => What::Chord,
        Some(What::Down | What::Up | What::Chuck) => What::Down,
        _ => What::Root,
    };
    let mut here: Vec<i64> = if hits.is_empty() {
        vec![at]
    } else {
        hits.iter()
            .map(|h| h.0)
            .filter(|h| *h >= at && *h < end)
            .collect()
    };
    here.dedup_by(|b, a| *b - *a < STEP / 2);
    // A kick on every beat, or more, is a beat going on and not a stop.
    let pulse = here.iter().filter(|h| (**h - at) % ctx.beat == 0).count() as i64;
    if here.len() > 5 || pulse >= (ctx.bar / ctx.beat).max(3) {
        here.truncate(1);
    }
    for (i, &h) in here.iter().enumerate() {
        let next = here.get(i + 1).copied().unwrap_or(end);
        let len = (next - h).min(ctx.beat);
        out.push(Ev::new(h, len, 0.95, what).fixed());
    }
}

/// A fill nobody wrote: the bass runs up to the next bar's chord, and whoever
/// is playing chords gets out of the drummer's way.
fn fill(out: &mut Vec<Ev>, ctx: &Ctx, at: i64) {
    let end = at + ctx.bar;
    let chords = out.iter().any(|e| {
        use What::*;
        matches!(
            e.what,
            Chord | Top(_) | FromTop(_) | FromBottom(_) | Down | Up | Chuck
        )
    });
    let half = at + ctx.bar / 2 / ctx.beat * ctx.beat;
    if chords {
        out.retain(|e| e.at < half || e.at >= end);
        out.push(Ev::new(half, ctx.beat, 0.9, What::Chord));
        return;
    }
    let from = end - 2 * ctx.beat.min(ctx.bar / 2);
    out.retain(|e| e.at < from || e.at >= end);
    let step = if is_compound(ctx.meter) {
        ctx.beat / 3
    } else {
        ctx.beat.max(PPQN / 2) / 2
    };
    let n = (end - from) / step;
    for i in 0..n {
        let below = (n - i) as i8;
        let what = if below <= 4 {
            What::Run(-below)
        } else {
            What::Root
        };
        out.push(Ev::new(from + i * step, step, 0.78, what));
    }
}

/// Everything that is a matter of when, done to the events.
fn in_time(mut out: Vec<Ev>, ctx: &Ctx) -> Vec<Ev> {
    let k = ctx.knobs;
    let seed = ctx.seed;
    vary(&mut out, ctx);
    euclid(&mut out, ctx);

    let density = k.get("density");
    if density < 0.0 {
        // The last thing left in a bar is whatever was loudest in it.
        let mut kept = vec![(-1.0, -1); ctx.parts.len()];
        for e in out.iter().filter(|e| !e.what.is_dead()) {
            let best = &mut kept[((e.at / ctx.bar) as usize).min(ctx.parts.len() - 1)];
            if e.level > best.0 {
                *best = (e.level, e.at);
            }
        }
        out.retain(|e| {
            if kept.iter().any(|k| k.1 == e.at) {
                return true;
            }
            let off = e.at.rem_euclid(ctx.beat);
            let first = e.at.rem_euclid(ctx.bar) == 0;
            let new = ctx.harmony.segments().iter().any(|s| s.at == e.heard);
            if e.fixed || first || new {
                return true;
            }
            let weak = match off {
                _ if e.what.is_dead() => 0.05,
                0 => 0.75,
                _ if off == ctx.beat / 2 => 0.5,
                _ => 0.25,
            };
            weak + 0.2 * roll(seed, "thin", e.at, 0) > -density
        });
    } else if density > 0.0 {
        let gap = STEP * 2;
        let twice: Vec<Ev> = after(&out)
            .into_iter()
            .filter(|(e, next)| {
                next.unwrap_or(ctx.len) - e.at >= 2 * gap
                    && !e.fixed
                    && !e.what.is_dead()
                    && roll(seed, "again", e.at, 0) < density * 0.9
            })
            .map(|(e, next)| {
                let room = next.unwrap_or(ctx.len) - e.at;
                let at = e.at + (room / 2 / gap).max(1) * gap;
                let mut again = Ev {
                    at,
                    heard: at,
                    len: (room / 2).min(e.len),
                    level: e.level * 0.82,
                    ..*e
                };
                if matches!(e.what, What::Next | What::Lead) {
                    again.what = What::Root;
                }
                again
            })
            .collect();
        out.extend(twice);
        out.sort_by_key(|e| e.at);
    }

    let sync = k.get("syncopation");
    let early = match k.count("anticipate") {
        1 => STEP,
        2 => 2 * STEP,
        _ => 0,
    };
    if sync > 0.0 || early > 0 {
        let starts: Vec<i64> = ctx.harmony.segments().iter().map(|s| s.at).collect();
        let taken: Vec<i64> = out.iter().map(|e| e.at).collect();
        for e in out.iter_mut().filter(|e| !e.fixed && e.at > 0) {
            let changes = starts.contains(&e.at);
            let by = if changes && early > 0 {
                early
            } else if e.at % ctx.beat == 0
                && e.at % ctx.bar != 0
                && roll(seed, "sync", e.at / ctx.beat, 0) < sync * 0.9
            {
                2 * STEP
            } else {
                continue;
            };
            // Not on top of somebody, and not across them.
            if taken.iter().any(|t| *t >= e.at - by && *t < e.at) && !changes {
                continue;
            }
            e.at -= by;
            e.len += by;
        }
        if early > 0 {
            // Whoever was there gives way to the chord that came early.
            let pushed: Vec<i64> = out
                .iter()
                .filter(|e| e.heard > e.at)
                .map(|e| e.at)
                .collect();
            out.retain(|e| {
                e.heard > e.at || e.fixed || !pushed.iter().any(|p| e.at >= *p && e.at < p + early)
            });
        }
        out.sort_by_key(|e| e.at);
    }

    let ghosts = k.get("ghosts");
    if ghosts > 0.0 {
        let dead = if out.iter().any(|e| matches!(e.what, What::Down | What::Up)) {
            What::Chuck
        } else {
            What::Dead
        };
        let taken: Vec<i64> = out.iter().map(|e| e.at).collect();
        let mut more = Vec::new();
        for at in (STEP..ctx.len).step_by(STEP as usize) {
            let free = !taken.iter().any(|t| (t - at).abs() < STEP);
            let chance = if at % (2 * STEP) == 0 { 0.35 } else { 0.7 };
            let part = part_at(ctx, at);
            if free && part != PartKind::Break && roll(seed, "dead", at, 0) < ghosts * chance {
                more.push(Ev::new(at, STEP / 2, 0.3, dead));
            }
        }
        out.extend(more);
        out.sort_by_key(|e| e.at);
    }
    out
}

/// Every event with the start of the next one that is not at the same moment.
pub(crate) fn after(out: &[Ev]) -> Vec<(&Ev, Option<i64>)> {
    out.iter()
        .enumerate()
        .map(|(i, e)| {
            let next = out[i..].iter().find(|n| n.at > e.at);
            (e, next.map(|n| n.at))
        })
        .collect()
}

/// Every few bars the second half of one is not what it was.
fn vary(out: &mut Vec<Ev>, ctx: &Ctx) {
    let every = match ctx.knobs.count("vary") {
        1 => 2,
        2 => 4,
        3 => 8,
        _ => return,
    };
    for (b, at, part) in ctx.each_bar() {
        // A written variation has already been played by the engine.
        if (b + 1) % every != 0
            || part != PartKind::Main
            || ctx.cell.has(PartKind::Variation)
            || ctx.bars() < 2
        {
            continue;
        }
        let half = at + ctx.bar / 2;
        let end = at + ctx.bar;
        let inside = |e: &Ev| e.at >= half && e.at < end && !e.fixed;
        // A line that was worked out note by note has nowhere to jump to and no
        // beat to spare; it can only skip.
        let worked_out = |e: &Ev| inside(e) && matches!(e.what, What::Pitch(_));
        let which = if out.iter().any(worked_out) {
            1
        } else {
            pick(ctx.seed, "which", b, 0, 3)
        };
        match which {
            0 => {
                for e in out.iter_mut().filter(|e| inside(e)) {
                    if !matches!(e.what, What::Lead | What::Next | What::Run(_)) {
                        e.oct += 1;
                    }
                }
            }
            1 => {
                // Said twice, quicker.
                let more: Vec<Ev> = out
                    .iter()
                    .filter(|e| inside(e) && e.len >= 2 * STEP && e.at + STEP * 2 < end)
                    .map(|e| Ev {
                        at: e.at + STEP * 2,
                        heard: e.heard + STEP * 2,
                        len: STEP * 2,
                        level: e.level * 0.85,
                        ..*e
                    })
                    .filter(|m| !out.iter().any(|e| (e.at - m.at).abs() < STEP))
                    .collect();
                out.extend(more);
            }
            _ => {
                // A breath before the bar line.
                let last = end - ctx.beat;
                let before = out.len();
                out.retain(|e| !(inside(e) && e.at > last));
                if out.len() == before {
                    out.retain(|e| !(inside(e) && e.at == last));
                }
            }
        }
    }
    out.sort_by_key(|e| e.at);
}

/// The notes it would have played, on a rhythm as even as it can be.
fn euclid(out: &mut Vec<Ev>, ctx: &Ctx) {
    let hits = ctx.knobs.count("euclid") as usize;
    if hits == 0 || out.is_empty() {
        return;
    }
    let steps = ctx.knobs.count("euclid_steps") as usize;
    let ring = grooves::generate::euclid(hits, steps, ctx.knobs.count("euclid_turn"));
    let mut at_steps = Vec::new();
    for (_, at, part) in ctx.each_bar() {
        if matches!(part, PartKind::Break | PartKind::Fill) {
            continue;
        }
        let step = if part == PartKind::Bridge {
            2 * STEP
        } else {
            STEP
        };
        // The cycle starts over with the bar, so the downbeat is kept.
        for i in 0..ctx.bar / step {
            if ring[i as usize % steps] {
                at_steps.push(at + i * step);
            }
        }
    }
    let mut now = Vec::new();
    for (i, &at) in at_steps.iter().enumerate() {
        let next = at_steps.get(i + 1).copied().unwrap_or(ctx.len);
        // Whatever was sounding there: all of it, if it was a chord.
        let Some(last) = out.iter().rev().find(|e| e.at <= at).map(|e| e.at) else {
            continue;
        };
        let same_chord =
            ctx.harmony.index_at(last) == ctx.harmony.index_at(at) && last >= at - ctx.bar;
        for e in out.iter().filter(|e| e.at == last) {
            now.push(Ev {
                at,
                heard: at,
                len: (next - at).min(ctx.beat * 2),
                level: if i % 3 == 0 { 0.9 } else { 0.74 },
                what: match e.what {
                    _ if same_chord => e.what,
                    What::Chord | What::Top(_) | What::Down | What::Up | What::Chuck => e.what,
                    _ => What::Root,
                },
                ..*e
            });
        }
    }
    out.retain(|e| matches!(part_at(ctx, e.at), PartKind::Break | PartKind::Fill));
    out.extend(now);
    out.sort_by_key(|e| e.at);
}

/// Octave doubling, done to the notes so that it is the same for everybody.
fn double(notes: &mut Vec<PatternNote>, ctx: &Ctx) {
    let choice = ctx.knobs.count("octaves");
    if choice == 0 {
        return;
    }
    // Up where there is room for it, else down.
    let other = |p: u8| if p <= 103 { p + 12 } else { p - 12 };
    if choice == 3 {
        let mut starts: Vec<i64> = notes.iter().map(|n| n.at.0).collect();
        starts.dedup();
        for n in notes {
            let i = starts.binary_search(&n.at.0).unwrap_or(0);
            if i % 2 == 1 {
                n.pitch = other(n.pitch);
            }
        }
        return;
    }
    let more: Vec<PatternNote> = notes
        .iter()
        .filter(|n| n.velocity >= 0.35 && (choice == 2 || n.at.0 % ctx.beat == 0))
        .map(|n| PatternNote {
            pitch: other(n.pitch),
            velocity: n.velocity * 0.9,
            ..*n
        })
        .filter(|m| !notes.iter().any(|n| n.pitch == m.pitch && n.at == m.at))
        .collect();
    notes.extend(more);
}

/// Length, accents, swing, pocket and error: the last things, in that order.
fn touch(notes: &mut [PatternNote], ctx: &Ctx, written: f32) {
    let k = ctx.knobs;
    let swing = Swing {
        unit: if k.on("swing_unit") {
            SwingUnit::Sixteenth
        } else {
            SwingUnit::Eighth
        },
        written: if k.on("swing_unit") { 50.0 } else { written },
        amount: 0.0,
    };
    let (amount, accent) = (k.get("swing"), k.get("accent"));
    let (push, human) = (k.get("push"), k.get("humanise"));
    for n in notes.iter_mut() {
        let end = swing.warp(n.at.0 + n.len.0, ctx.meter, amount);
        let at = swing.warp(n.at.0, ctx.meter, amount);
        let long = ((end - at) as f32 * k.get("length")) as i64;
        let late = push * 50.0
            + wobble(ctx.seed, "late", n.at.0, 0) * human * 40.0
            + wobble(ctx.seed, "finger", n.at.0, n.pitch as i64) * human * 12.0;
        let v = 0.7 + (n.velocity - 0.7) * accent;
        let soft = wobble(ctx.seed, "touch", n.at.0, n.pitch as i64) * human * 0.16;
        n.velocity = (v + soft).clamp(0.08, 1.0);
        n.at = MusicalTime((at + late as i64).clamp(0, ctx.len - 1));
        n.len = MusicalTime(long.max(40));
    }
}

/// A knob for things that are either on or off.
pub(crate) const fn switch(
    id: &'static str,
    name: &'static str,
    on: bool,
    help: &'static str,
) -> ParamSpec {
    ParamSpec::choice(id, name, OFF_ON, on as usize, help)
}
