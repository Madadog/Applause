//! **The graph inside a note**: what goes into what, once for every note there
//! is, of any instrument that says what it is made of ([`Shape`]).
//!
//! A sound is made by so many things (oscillators, operators), goes through a
//! filter or two and the amplifier, and comes out. Six effects ([`FX`]) can be put
//! anywhere between, and everything can be wired otherwise. What is here runs
//! inside each voice, so a chord that is driven is so many driven notes, and no
//! note knows of the next. [`super::boxes`] has the effects. PolySynth runs them in
//! `synth/voice/patched.rs`, and the FM and the wavetable synthesiser by
//! [`super::patch`].
//!
//! # Wires
//!
//! A wire is three knobs (from where, to where, how much), as a cable of the
//! semi-modular is and for the same reasons: a preset, undo and automation have
//! it already. There are [`WIRES`] of them, and **with none there is a graph
//! all the same**: whatever has no wire from it goes where it always went
//! ([`Plan::usual`]). The sources go to the filter, the filter and the effects to
//! the amplifier, and that out. So nothing can be left going nowhere, and putting
//! an effect after the filter is one wire.
//!
//! Where there are two filters a source goes its usual way in shares: so much to
//! each of them and so much past both, as its own knobs say. One wire from it takes
//! the place of all of those, and the window then draws the others as wires too
//! ([`Sketch`]).
//!
//! # The amplifier
//!
//! It is a box like the others, but for one thing: **nothing comes past it
//! louder than the note is**. A wire from before it to somewhere after it is
//! turned up and down with the envelope as the amplifier's own sound is, or a
//! wave wired straight out would sound for ever. What is after it rings on by
//! itself when the note is over, and the voice waits for that.
//!
//! The FM synthesiser has none: each of its operators is as loud as its own
//! envelope says before it gets here. There everything rings on by itself.
//!
//! A wire that would close a loop is not there ([`Plan::new`]).

use applause_plugin::ParamInfo;

use super::routes::{Dest, Measure};

/// How many effects there are, and wires.
pub const FX: usize = 6;
pub const WIRES: usize = 16;
/// The most boxes an instrument can have, nothing at all counted as one.
pub const MOST: usize = 18;
/// The most ways something goes by itself.
pub const PARTS: usize = 3;

/// No box.
pub const NONE: u8 = 0;

/// **What an instrument's notes are made of.** Its boxes are numbered: what makes a
/// sound from 1 on, then the filters, the amplifier if there is one, out, and the
/// effects. The numbers are saved (as the wires' knobs), so none of this ever
/// changes for an instrument.
#[derive(Debug)]
pub struct Shape {
    pub sources: u8,
    pub filters: u8,
    pub amp: bool,
    /// The names of all but the effects, nothing at all first.
    pub names: &'static [&'static str],
    /// The first of its knobs' numbers.
    pub first: u32,
    /// Whether a source goes to all the filters and past them, a share to each, and
    /// the first filter into the second by a share. Otherwise it goes to the first.
    pub shares: bool,
}

const FX_KNOBS: u32 = 5;
/// How many knobs a graph has.
pub const KNOBS: u32 = FX_KNOBS * FX as u32 + 3 * WIRES as u32;

impl Shape {
    pub const fn filter(&self, n: u8) -> u8 {
        self.sources + 1 + n
    }
    /// The amplifier; out, if there is none.
    pub const fn amp(&self) -> u8 {
        self.sources + 1 + self.filters
    }
    pub const fn out(&self) -> u8 {
        self.amp() + self.amp as u8
    }
    pub const fn fx(&self, n: usize) -> u8 {
        self.out() + 1 + n as u8
    }
    pub const fn boxes(&self) -> usize {
        self.fx(FX) as usize
    }
    /// Which effect a box is, if it is one.
    pub const fn fx_of(&self, of: u8) -> Option<usize> {
        match of > self.out() && (of as usize) < self.boxes() {
            true => Some((of - self.out() - 1) as usize),
            false => None,
        }
    }
    /// Which filter.
    pub const fn filter_of(&self, of: u8) -> Option<usize> {
        match of > self.sources && of < self.amp() {
            true => Some((of - self.sources - 1) as usize),
            false => None,
        }
    }
    pub const fn is_source(&self, of: u8) -> bool {
        of != NONE && of <= self.sources
    }
    fn all(&self) -> std::ops::Range<u8> {
        1..self.boxes() as u8
    }
    /// Every box that makes a sound.
    const fn makers(&self) -> u32 {
        (1 << (self.sources + 1)) - 2
    }

    // Its knobs: for each effect what it is, its own three, and how much of it
    // there is; and for each wire from where, to where, and how much, from −1 to 1.
    pub const fn fx_kind(&self, n: usize) -> u32 {
        self.first + FX_KNOBS * n as u32
    }
    /// Knob `k` of effect `n`: its own three, and the fourth is its mix.
    pub const fn fx_knob(&self, n: usize, k: usize) -> u32 {
        self.fx_kind(n) + 1 + k as u32
    }
    pub const fn wire_from(&self, n: usize) -> u32 {
        self.fx_kind(FX) + 3 * n as u32
    }
    pub const fn wire_to(&self, n: usize) -> u32 {
        self.wire_from(n) + 1
    }
    pub const fn wire_level(&self, n: usize) -> u32 {
        self.wire_from(n) + 2
    }
    pub const fn ids(&self) -> std::ops::Range<u32> {
        self.first..self.first + KNOBS
    }

    /// What each box is called in a list.
    pub fn all_names(&self) -> Vec<String> {
        let fixed = self.names.iter().map(|n| n.to_string());
        fixed.chain((1..=FX).map(|n| format!("Effect {n}"))).collect()
    }

    pub fn params(&self) -> Vec<ParamInfo> {
        let mut out = Vec::new();
        for n in 0..FX {
            let name = |what: &str| format!("effect {} {what}", n + 1);
            let [a, b, c, mix] = Kind::None.fresh();
            let knob = |k: usize, what: &str, rest: f32| {
                ParamInfo::new(self.fx_knob(n, k), name(what), 0.0, 1.0, rest)
            };
            let all = [
                ParamInfo::choice(self.fx_kind(n), name("is"), &Kind::NAMES, 0.0),
                knob(0, "knob 1", a),
                knob(1, "knob 2", b),
                knob(2, "knob 3", c),
                knob(3, "mix", mix),
            ];
            out.extend(all.map(|p| p.in_section("Effects on each note")));
        }
        let names = self.all_names();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        for n in 0..WIRES {
            let name = |what: &str| format!("wire {} {what}", n + 1);
            let all = [
                ParamInfo::choice(self.wire_from(n), name("from"), &names, 0.0),
                ParamInfo::choice(self.wire_to(n), name("to"), &names, 0.0),
                ParamInfo::new(self.wire_level(n), name("level"), -1.0, 1.0, 1.0),
            ];
            out.extend(all.map(|p| p.in_section("Wires")));
        }
        out
    }
}

impl Shape {
    /// The first knob of each effect, and then the mix of each, for a list of what can
    /// be moved.
    pub fn dests(&self) -> Vec<Dest> {
        let one = |n: usize, k: usize, what: &str| {
            let name = format!("Effect {}: {what}", n + 1);
            let dest = Dest::new(name, Some(self.fx_knob(n, k)), Measure::Share, 1.0);
            dest.under("Graph").only_with(self.fx_kind(n))
        };
        let first = (0..FX).map(|n| one(n, 0, "first knob"));
        first.chain((0..FX).map(|n| one(n, 3, "mix"))).collect()
    }
}

const fn bit(of: u8) -> u32 {
    1 << of
}

/// What an effect is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    None,
    Drive,
    Fold,
    Crush,
    Ring,
    Comb,
    Filter,
    Phaser,
}

/// One of an effect's three knobs: its name, what it is for, and where a new one
/// has it.
#[derive(Clone, Copy, Debug)]
pub struct Knob {
    pub name: &'static str,
    pub about: &'static str,
    pub rest: f32,
}

const fn k(name: &'static str, rest: f32, about: &'static str) -> Knob {
    Knob { name, about, rest }
}

const TONE: Knob = k("tone", 1.0, "How bright what it makes is");

impl Kind {
    pub const COUNT: usize = 8;
    pub const ALL: [Self; Self::COUNT] = [
        Self::None,
        Self::Drive,
        Self::Fold,
        Self::Crush,
        Self::Ring,
        Self::Comb,
        Self::Filter,
        Self::Phaser,
    ];
    pub const NAMES: [&'static str; Self::COUNT] = [
        "None",
        "Drive",
        "Folder",
        "Crusher",
        "Ring mod",
        "Resonator",
        "Filter",
        "Phaser",
    ];

    pub fn at(v: f32) -> Self {
        Self::ALL[(v.max(0.0).round() as usize).min(Self::COUNT - 1)]
    }

    pub fn name(self) -> &'static str {
        Self::NAMES[self as usize]
    }

    /// What it does, for somebody choosing one.
    pub fn says(self) -> &'static str {
        match self {
            Self::None => "",
            Self::Drive => "Overdrives every note by itself: a chord stays a chord",
            Self::Fold => "Folds the wave back on itself, for a bright, ringing growl",
            Self::Crush => "Fewer steps to a turn of the note and fewer bits, in tune with it",
            Self::Ring => "Multiplies the note by a tone that keeps its distance from it",
            Self::Comb => "A string or a pipe tuned to the note, which what goes in sets going",
            Self::Filter => "A second filter, as far over the note as it is set, whatever the key",
            Self::Phaser => "Notches that stand as far over every note",
        }
    }

    /// Its own three knobs, and what its mix is in a new one.
    pub fn knobs(self) -> ([Knob; 3], f32) {
        match self {
            Self::None => ([k("", 0.5, ""), k("", 0.0, ""), k("", 1.0, "")], 1.0),
            Self::Drive => (
                [
                    k("drive", 0.5, "How hard it is driven"),
                    k("bias", 0.0, "One side before the other: warmer"),
                    TONE,
                ],
                1.0,
            ),
            Self::Fold => (
                [
                    k("folds", 0.4, "How often it is folded"),
                    k("bias", 0.0, "Folded more on one side than the other"),
                    TONE,
                ],
                1.0,
            ),
            Self::Crush => (
                [
                    k("rate", 0.6, "How few steps there are to a turn"),
                    k("bits", 0.5, "How few bits"),
                    TONE,
                ],
                1.0,
            ),
            Self::Ring => (
                [
                    k("tune", 31.0 / 60.0, "The tone, in semitones from the note"),
                    k("fine", 0.5, "And hundredths, for it to beat"),
                    k("depth", 1.0, "From a tremble to nothing but the two tones"),
                ],
                1.0,
            ),
            Self::Comb => (
                [
                    k("tune", 0.5, "In semitones from the note"),
                    k("ring", 0.6, "How long it rings"),
                    k("bright", 0.8, "How long its top does"),
                ],
                0.7,
            ),
            Self::Filter => (
                [
                    k("cutoff", 0.5, "In octaves over the note"),
                    k("peak", 0.3, "How sharp it is"),
                    k("shape", 0.0, "From a low pass over a band to a high pass"),
                ],
                1.0,
            ),
            Self::Phaser => (
                [
                    k("centre", 0.45, "In octaves over the note: move this with an LFO"),
                    k("peak", 0.4, "How much goes round again"),
                    k("spread", 0.4, "How far apart the notches are"),
                ],
                0.5,
            ),
        }
    }

    /// Where a new one's knobs are: its three and the mix.
    pub fn fresh(self) -> [f32; 4] {
        let ([a, b, c], mix) = self.knobs();
        [a.rest, b.rest, c.rest, mix]
    }

    /// What knob `n` says at `v`.
    pub fn say(self, n: usize, v: f32) -> String {
        let percent = || format!("{:.0} %", v * 100.0);
        match (self, n) {
            (Self::Drive, 0) => format!("{:.0} dB", v * 36.0),
            (Self::Crush, 0) => match steps(v) {
                s if s < 10.0 => format!("{s:.1}"),
                s => format!("{s:.0}"),
            },
            (Self::Crush, 1) => format!("{:.1} bit", bits(v)),
            (Self::Ring, 0) => format!("{:+.1} st", ring_semis(v)),
            (Self::Ring, 1) => format!("{:+.0} ct", cents(v)),
            (Self::Comb, 0) => format!("{:+.1} st", comb_semis(v)),
            (Self::Comb, 1) => match rings(v) {
                s if s < 1.0 => format!("{:.0} ms", s * 1_000.0),
                s => format!("{s:.1} s"),
            },
            (Self::Filter, 0) => format!("{:+.1} oct", filter_octaves(v)),
            (Self::Phaser, 0) => format!("{:+.1} oct", phaser_octaves(v)),
            (Self::Filter, 2) => match v {
                v if v < 0.02 => "low".into(),
                v if v > 0.98 => "high".into(),
                v if (v - 0.5).abs() < 0.02 => "band".into(),
                _ => percent(),
            },
            _ => percent(),
        }
    }
}

// What the knobs come to, in their own measures.

/// Steps to a turn of the note.
pub(crate) fn steps(v: f32) -> f32 {
    (8.0 - 7.0 * v).exp2()
}
pub(crate) fn bits(v: f32) -> f32 {
    16.0 - 14.0 * v
}
pub(crate) fn ring_semis(v: f32) -> f32 {
    60.0 * v - 24.0
}
pub(crate) fn cents(v: f32) -> f32 {
    100.0 * v - 50.0
}
pub(crate) fn comb_semis(v: f32) -> f32 {
    48.0 * v - 24.0
}
/// How long a resonator rings, to a thousandth, in seconds.
pub(crate) fn rings(v: f32) -> f32 {
    0.03 * (8.0 * v).exp2()
}
pub(crate) fn filter_octaves(v: f32) -> f32 {
    8.0 * v - 1.0
}
pub(crate) fn phaser_octaves(v: f32) -> f32 {
    7.0 * v - 1.0
}

/// One wire.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Wire {
    pub from: u8,
    pub to: u8,
    pub level: f32,
}

impl Wire {
    /// Whether it joins two boxes that can be joined.
    fn joins(&self, shape: &Shape) -> bool {
        let there = |of: u8| of != NONE && (of as usize) < shape.boxes();
        let sends = self.from != shape.out() && there(self.from);
        let takes = there(self.to) && !shape.is_source(self.to);
        sends && takes && self.from != self.to
    }
}

/// Something that goes into a box: from where, and by which wire, or by none
/// where that is its usual way.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Feed {
    pub from: u8,
    pub to: u8,
    /// One past the wire's number; 0 for none.
    wire: u8,
    /// How many samples it waits for what is later.
    pub late: u8,
    /// Whether it comes past the amplifier, and is turned down with it.
    pub past: bool,
    /// Which of the ways it has by itself this is, without a wire: how much goes by
    /// that one the instrument knows.
    pub part: u8,
}

impl Feed {
    pub fn wire(&self) -> Option<usize> {
        (self.wire as usize).checked_sub(1)
    }
}

/// The most there can be: every wire, and a usual way for everything.
const FEEDS: usize = WIRES + 2 * MOST;

/// **What goes into what, and in which order**, worked out of the knobs.
#[derive(Clone, Copy, Debug)]
pub struct Plan {
    pub shape: &'static Shape,
    /// Whether it is anything but the usual way. Nothing else here is used while
    /// it is not.
    pub used: bool,
    pub kinds: [Kind; FX],
    /// What is worked out, one after another: everything that something comes
    /// into, and last out.
    order: [u8; MOST],
    steps: usize,
    /// Grouped by where they go, in that order.
    feeds: [Feed; FEEDS],
    fed: usize,
    /// Where wires go from each box, a bit for each.
    to: [u32; MOST],
    /// The boxes the amplifier's sound goes through.
    after: u32,
    /// Those a wire goes into that is not there, for it would close a loop.
    refused: u32,
}

impl Plan {
    /// Read off the knobs. What comes out of a filter is `late` by so many samples.
    pub fn read(shape: &'static Shape, late: usize, at: impl Fn(u32) -> f32) -> Self {
        let kinds = std::array::from_fn(|n| Kind::at(at(shape.fx_kind(n))));
        let wires: [Wire; WIRES] = std::array::from_fn(|n| wire(shape, &at, n));
        Self::new(shape, late, kinds, &wires)
    }

    /// The wires are laid in their order, and one that would close a loop with
    /// those before it is left out. Allocates nothing.
    pub fn new(shape: &'static Shape, slow: usize, kinds: [Kind; FX], wires: &[Wire]) -> Self {
        let there = |of: u8| shape.fx_of(of).is_none_or(|n| kinds[n] != Kind::None);
        // Where each box goes, a bit for each, by wire.
        let mut to = [0u32; MOST];
        let mut laid = [false; WIRES];
        let mut refused = 0;
        for (n, w) in wires.iter().enumerate().take(WIRES) {
            if !w.joins(shape) || !there(w.from) || !there(w.to) {
                continue;
            }
            if reach(&to, w.to) & bit(w.from) != 0 {
                refused |= 1 << n;
                continue;
            }
            to[w.from as usize] |= bit(w.to);
            laid[n] = true;
        }
        let after = match shape.amp {
            true => reach(&to, shape.amp()) & !bit(shape.amp()),
            false => 0,
        };
        let mut plan = Self {
            shape,
            used: false,
            kinds,
            order: [NONE; MOST],
            steps: 0,
            feeds: [Feed::default(); FEEDS],
            fed: 0,
            to,
            after,
            refused,
        };

        // What has no wire goes where it always does.
        let mut usual = [[NONE; PARTS]; MOST];
        for of in shape.all().filter(|of| *of != shape.out() && there(*of)) {
            if to[of as usize] == 0 {
                usual[of as usize] = plan.usual(of);
            }
        }
        for (to, usual) in to.iter_mut().zip(&usual) {
            for u in usual.iter().filter(|u| **u != NONE) {
                *to |= bit(*u);
            }
        }
        // Only what something comes into is worked out, and only once all that
        // comes into it is.
        let sources = 1..=shape.sources;
        let mut sounds = sources.fold(0, |all, s| all | reach(&to, s));
        let mut waiting = sounds & !shape.makers();
        let mut late = [0u8; MOST];
        sounds |= bit(shape.out());
        while waiting != 0 {
            let ready = |b: &u8| {
                let needs = |a: u8| waiting & bit(a) != 0 && to[a as usize] & bit(*b) != 0;
                waiting & bit(*b) != 0 && !shape.all().any(needs)
            };
            let Some(b) = shape.all().find(ready) else {
                // There are no loops, so there always is one.
                debug_assert!(false);
                break;
            };
            waiting &= !bit(b);
            plan.order[plan.steps] = b;
            plan.steps += 1;
            let first = plan.fed;
            let past = |from: u8| {
                shape.amp && plan.is_after(b) && from != shape.amp() && after & bit(from) == 0
            };
            let mut feeds = [Feed::default(); FEEDS];
            let mut fed = 0;
            let mut feed = |from: u8, wire: u8, part: usize| {
                if sounds & bit(from) != 0 {
                    feeds[fed] = Feed {
                        from,
                        to: b,
                        wire,
                        late: 0,
                        past: past(from),
                        part: part as u8,
                    };
                    fed += 1;
                }
            };
            for (n, w) in wires.iter().enumerate().take(WIRES) {
                if laid[n] && w.to == b {
                    feed(w.from, n as u8 + 1, 0);
                }
            }
            for of in shape.all() {
                for (part, to) in usual[of as usize].iter().enumerate() {
                    if *to == b {
                        feed(of, 0, part);
                    }
                }
            }
            plan.feeds[first..first + fed].copy_from_slice(&feeds[..fed]);
            plan.fed += fed;
            // Everything waits for what comes latest.
            let here = &mut plan.feeds[first..first + fed];
            let latest = here.iter().map(|f| late[f.from as usize]).max();
            let latest = latest.unwrap_or(0);
            for f in here {
                f.late = latest - late[f.from as usize];
            }
            let own = match shape.filter_of(b) {
                Some(_) => slow as u8,
                None => 0,
            };
            late[b as usize] = latest + own;
        }
        plan.used = plan.feeds().iter().any(|f| f.wire != 0);
        plan
    }

    /// Where a box goes that has no wire from it, by each of its ways.
    pub fn usual(&self, of: u8) -> [u8; PARTS] {
        let shape = self.shape;
        let (amp, out) = (shape.amp(), shape.out());
        let end = match shape.amp && of != amp && !self.is_after(of) {
            true => amp,
            false => out,
        };
        // A filter that is after the amplifier is not what comes before it.
        let filter = |n: u8| match self.is_after(shape.filter(n)) {
            true => end,
            false => shape.filter(n),
        };
        match of {
            NONE => [NONE; PARTS],
            _ if of == out => [NONE; PARTS],
            _ if shape.is_source(of) && shape.shares => [filter(0), filter(1), end],
            _ if shape.is_source(of) => [filter(0), NONE, NONE],
            _ if shape.shares && of == shape.filter(0) => {
                let next = shape.filter(1);
                let side = self.is_after(of) == self.is_after(next);
                let open = side && reach(&self.to, next) & bit(of) == 0;
                [end, if open { next } else { end }, NONE]
            }
            _ => [end, NONE, NONE],
        }
    }

    /// Whether the amplifier's sound goes through it, so that it rings on when
    /// the note is over.
    pub fn is_after(&self, of: u8) -> bool {
        of == self.shape.out() || self.after & bit(of) != 0
    }

    /// Whether anything rings on.
    pub fn rings(&self) -> bool {
        match self.shape.amp {
            true => self.after & !bit(self.shape.out()) != 0,
            false => self.kinds.iter().any(|k| *k != Kind::None),
        }
    }

    /// Whether wire `n` was left out for the loop it would have closed.
    pub fn refused(&self, n: usize) -> bool {
        self.refused & 1 << n != 0
    }

    /// What is worked out, in order.
    pub fn order(&self) -> &[u8] {
        &self.order[..self.steps]
    }

    /// Everything that goes from one box into another.
    pub fn feeds(&self) -> &[Feed] {
        &self.feeds[..self.fed]
    }

    pub fn feeding(&self, to: u8) -> &[Feed] {
        let all = self.feeds();
        let first = all.iter().position(|f| f.to == to).unwrap_or(0);
        let many = all[first..].iter().take_while(|f| f.to == to).count();
        &all[first..first + many]
    }

    /// Whether a wire from one to the other would close no loop.
    pub fn can(&self, from: u8, to: u8) -> bool {
        let wire = Wire { from, to, level: 1.0 };
        if !wire.joins(self.shape) {
            return false;
        }
        reach(&self.to, to) & bit(from) == 0
    }
}

/// Everything that can be got to from `of`, itself among it.
fn reach(to: &[u32; MOST], of: u8) -> u32 {
    let mut all = bit(of);
    loop {
        let next = (1..MOST).filter(|b| all & 1 << b != 0);
        let next = next.fold(all, |sum, b| sum | to[b]);
        if next == all {
            return all;
        }
        all = next;
    }
}

/// Wire `n` as the knobs have it.
pub fn wire(shape: &Shape, at: &impl Fn(u32) -> f32, n: usize) -> Wire {
    let whole = |v: f32| (v.max(0.0).round() as usize).min(shape.boxes() - 1) as u8;
    Wire {
        from: whole(at(shape.wire_from(n))),
        to: whole(at(shape.wire_to(n))),
        level: at(shape.wire_level(n)),
    }
}

// -- what a window does to it --

/// How much of a box goes by each of its usual ways, as the instrument's knobs
/// have it.
pub type Shares = [[f32; PARTS]; MOST];
/// All of everything by the first.
pub const WHOLE: Shares = [[1.0, 0.0, 0.0]; MOST];

/// The graph as knobs that are still to be turned: what a window changes, and
/// then says to the project ([`changes`](Self::changes)).
#[derive(Clone, Debug)]
pub struct Sketch {
    shape: &'static Shape,
    shares: Shares,
    was: Vec<(u32, f32)>,
    now: Vec<(u32, f32)>,
}

impl Sketch {
    pub fn read(shape: &'static Shape, shares: Shares, at: impl Fn(u32) -> f32) -> Self {
        let was: Vec<(u32, f32)> = shape.ids().map(|id| (id, at(id))).collect();
        Self {
            shape,
            shares,
            now: was.clone(),
            was,
        }
    }

    /// Nothing drawn.
    pub fn empty(shape: &'static Shape) -> Self {
        let rest = shape.params();
        let at = |id| rest.iter().find(|p| p.id == id).map_or(0.0, |p| p.default);
        Self::read(shape, WHOLE, at)
    }

    /// Where a knob of the graph is now.
    pub fn at(&self, id: u32) -> f32 {
        let of = self.now.iter().find(|(k, _)| *k == id);
        of.map_or(0.0, |(_, v)| *v)
    }

    fn set(&mut self, id: u32, to: f32) {
        if let Some((_, v)) = self.now.iter_mut().find(|(k, _)| *k == id) {
            *v = to;
        }
    }

    pub fn plan(&self) -> Plan {
        Plan::read(self.shape, 0, |id| self.at(id))
    }

    /// How much goes by a wire, or by a usual way.
    pub fn level(&self, feed: &Feed) -> f32 {
        match feed.wire() {
            Some(n) => self.wire(n).level,
            None => self.shares[feed.from as usize][feed.part as usize],
        }
    }

    /// Everything that goes from one box into another, but for the usual ways by
    /// which nothing goes.
    pub fn ways(&self) -> Vec<Feed> {
        let plan = self.plan();
        let there = |f: &&Feed| f.wire != 0 || self.level(f) != 0.0;
        plan.feeds().iter().filter(there).copied().collect()
    }

    /// The knobs that are somewhere else now.
    pub fn changes(&self) -> Vec<(u32, f32)> {
        let both = self.now.iter().zip(&self.was);
        both.filter(|(a, b)| a != b).map(|(a, _)| *a).collect()
    }

    fn put(&mut self, n: usize, w: Wire) {
        self.set(self.shape.wire_from(n), w.from.into());
        self.set(self.shape.wire_to(n), w.to.into());
        self.set(self.shape.wire_level(n), w.level);
    }

    fn wire(&self, n: usize) -> Wire {
        wire(self.shape, &|id| self.at(id), n)
    }

    /// The first wire that is not in use.
    fn free(&self) -> Option<usize> {
        (0..WIRES).find(|n| !self.wire(*n).joins(self.shape))
    }

    /// Put a wire between two. What went its usual way from there goes only by
    /// the wire from now on. Whether there was one left, and no loop.
    pub fn join(&mut self, from: u8, to: u8) -> bool {
        self.join_at(from, to, 1.0)
    }

    fn join_at(&mut self, from: u8, to: u8, level: f32) -> bool {
        let plan = self.plan();
        if plan.feeding(to).iter().any(|f| f.from == from && f.wire != 0) {
            return true;
        }
        if !plan.can(from, to) {
            return false;
        }
        let Some(n) = self.free() else { return false };
        self.put(n, Wire { from, to, level });
        true
    }

    /// Draw the usual ways of `from` as wires, but for the one to `but`.
    fn lay(&mut self, from: u8, but: u8) -> bool {
        let usual = self.ways();
        let usual = usual.iter().filter(|f| f.from == from && f.wire == 0 && f.to != but);
        let all: Vec<(u8, f32)> = usual.map(|f| (f.to, self.level(f))).collect();
        all.into_iter().all(|(to, level)| self.join_at(from, to, level))
    }

    /// Put a wire between two and leave what `from` went to before as well.
    pub fn also(&mut self, from: u8, to: u8) -> bool {
        let goes = |f: &Feed| (f.from, f.to) == (from, to);
        if self.ways().iter().any(goes) {
            return true;
        }
        let before = self.now.clone();
        let done = self.lay(from, NONE) && self.join(from, to);
        if !done {
            self.now = before;
        }
        done
    }

    /// Take wire `n` out.
    pub fn cut(&mut self, n: usize) {
        self.put(n, Wire { level: 1.0, ..Wire::default() });
    }

    /// Send all of `from` to one place and nowhere else.
    pub fn send(&mut self, from: u8, to: u8) -> bool {
        let before = self.now.clone();
        for n in 0..WIRES {
            if self.wire(n).from == from {
                self.cut(n);
            }
        }
        let all = self.ways();
        let mut all = all.iter().filter(|f| f.from == from);
        if all.all(|f| f.to == to) || self.join(from, to) {
            return true;
        }
        self.now = before;
        false
    }

    /// The end of a wire, or of a usual way, goes to another box.
    pub fn turn(&mut self, feed: Feed, to: u8) -> bool {
        let before = self.now.clone();
        let done = match feed.wire().or_else(|| self.way(feed.from, feed.to)) {
            Some(n) => {
                let was = self.wire(n);
                self.cut(n);
                self.join_at(was.from, to, was.level)
            }
            None => {
                let level = self.level(&feed);
                // First of all whether it can be: what is laid may take up the room.
                self.lay(feed.from, feed.to) && self.join_at(feed.from, to, level)
            }
        };
        if !done {
            self.now = before;
        }
        done
    }

    fn make(&mut self, kind: Kind) -> Option<usize> {
        let of = |n: &usize| Kind::at(self.at(self.shape.fx_kind(*n))) == Kind::None;
        let n = (0..FX).find(of)?;
        // Whatever still hangs there from before.
        let here = self.shape.fx(n);
        for w in 0..WIRES {
            let wire = self.wire(w);
            if wire.from == here || wire.to == here {
                self.cut(w);
            }
        }
        self.pick(n, kind);
        Some(n)
    }

    /// Make effect `n` another, with its knobs where a new one has them.
    pub fn pick(&mut self, n: usize, kind: Kind) {
        self.set(self.shape.fx_kind(n), kind as u8 as f32);
        for (k, v) in kind.fresh().into_iter().enumerate() {
            self.set(self.shape.fx_knob(n, k), v);
        }
    }

    /// Put a new effect into the way from one box to another. Which it is.
    pub fn insert(&mut self, feed: Feed, kind: Kind) -> Option<usize> {
        let before = self.now.clone();
        let n = self.make(kind)?;
        // The new one goes on first, so that what follows is after the amplifier
        // if it is to be.
        let level = self.level(&feed);
        let here = self.shape.fx(n);
        match feed.wire() {
            Some(w) => self.cut(w),
            None => {
                if !self.lay(feed.from, feed.to) {
                    self.now = before;
                    return None;
                }
            }
        }
        if !(self.join_at(feed.from, here, level) && self.join(here, feed.to)) {
            self.now = before;
            return None;
        }
        self.tidy();
        Some(n)
    }

    /// Put a new effect into everything that goes into `to`.
    pub fn insert_before(&mut self, to: u8, kind: Kind) -> Option<usize> {
        let before = self.now.clone();
        let mut feeds = self.ways();
        feeds.retain(|f| f.to == to);
        let n = self.make(kind)?;
        let here = self.shape.fx(n);
        let mut done = !feeds.is_empty();
        for f in feeds {
            done &= self.turn(f, here);
        }
        if !(done && self.join(here, to)) {
            self.now = before;
            return None;
        }
        self.tidy();
        Some(n)
    }

    /// Which wire goes from one to the other.
    fn way(&self, from: u8, to: u8) -> Option<usize> {
        (0..WIRES).find(|n| {
            let w = self.wire(*n);
            (w.from, w.to) == (from, to)
        })
    }

    /// Take effect `n` away, and join what went into it to what it went to.
    pub fn remove(&mut self, n: usize) {
        let here = self.shape.fx(n);
        let ways = self.ways();
        let level = |f: &Feed| self.level(f);
        let into = ways.iter().filter(|f| f.to == here);
        let into: Vec<(u8, f32)> = into.map(|f| (f.from, level(f))).collect();
        let out = ways.iter().filter(|f| f.from == here);
        let out: Vec<(u8, f32)> = out.map(|f| (f.to, level(f))).collect();
        for w in 0..WIRES {
            let wire = self.wire(w);
            if wire.from == here || wire.to == here {
                self.cut(w);
            }
        }
        for (from, a) in into {
            for (to, b) in &out {
                if self.way(from, *to).is_none() {
                    self.join_at(from, *to, a * b);
                }
            }
        }
        self.set(self.shape.fx_kind(n), 0.0);
        for (k, v) in Kind::None.fresh().into_iter().enumerate() {
            self.set(self.shape.fx_knob(n, k), v);
        }
        self.tidy();
    }

    /// Everything as it always was.
    pub fn clear(&mut self) {
        (0..WIRES).for_each(|n| self.cut(n));
        (0..FX).for_each(|n| self.pick(n, Kind::None));
    }

    /// Take out every wire that is only the usual way, all of it: with none left
    /// the synth is the one it was.
    pub fn tidy(&mut self) {
        for from in self.shape.all() {
            let own: Vec<usize> = (0..WIRES).filter(|n| self.wire(*n).from == from).collect();
            if own.is_empty() {
                continue;
            }
            let before = self.now.clone();
            let had = self.what_goes();
            own.into_iter().for_each(|n| self.cut(n));
            if self.what_goes() != had {
                self.now = before;
            }
        }
    }

    /// What goes where and how loud, by whichever wire.
    fn what_goes(&self) -> Vec<(u8, u8, u32, bool)> {
        let ways = self.ways();
        let ways = ways.iter();
        let mut ways: Vec<_> = ways
            .map(|f| (f.from, f.to, self.level(f).to_bits(), f.past))
            .collect();
        ways.sort_unstable();
        ways
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// PolySynth, the wavetable and the FM synthesiser.
    static SHAPES: [&Shape; 3] = [
        &crate::synth::graph::SHAPE,
        &crate::wavetable::graph::SHAPE,
        &crate::fm::graph::SHAPE,
    ];

    /// Nothing drawn, and every source in some shares where there are shares.
    fn drawn_on(shape: &'static Shape, any: &mut impl FnMut(usize) -> usize) -> Sketch {
        let mut shares = WHOLE;
        if shape.shares {
            for (of, to) in shares.iter_mut().enumerate() {
                let first = [0.0, 0.25, 1.0][any(3)];
                *to = match shape.is_source(of as u8) {
                    true => [first, 0.75 * (1.0 - first), 0.25 * (1.0 - first)],
                    false if of as u8 == shape.filter(0) => [first, 1.0 - first, 0.0],
                    false => *to,
                };
            }
        }
        let rest = shape.params();
        let at = |id| rest.iter().find(|p| p.id == id).map_or(0.0, |p| p.default);
        Sketch::read(shape, shares, at)
    }

    #[test]
    fn the_numbers_are_in_a_row() {
        for shape in SHAPES {
            assert!(shape.boxes() <= MOST);
            assert_eq!(shape.names.len(), shape.fx(0) as usize);
            let ids: Vec<u32> = shape.params().iter().map(|p| p.id).collect();
            assert_eq!(ids, shape.ids().collect::<Vec<_>>());
        }
    }

    /// An effect in one of the ways of a source leaves its others alone, and is gone
    /// without a trace.
    #[test]
    fn a_share_keeps_its_size_through_an_effect() {
        let shape = SHAPES[1];
        let mut shares = WHOLE;
        shares[1] = [0.25, 0.5, 0.25];
        let rest = drawn_on(shape, &mut |_| 2);
        let mut s = Sketch::read(shape, shares, |id| rest.at(id));
        let all = s.ways();
        for feed in all.iter().filter(|f| f.from == 1) {
            let n = s.insert(*feed, Kind::Drive).unwrap();
            let level = |from, to| {
                let ways = s.ways();
                let way = ways.iter().find(|f| (f.from, f.to) == (from, to));
                way.map(|f| s.level(f))
            };
            assert_eq!(level(1, shape.fx(n)), Some(shares[1][feed.part as usize]));
            assert_eq!(level(shape.fx(n), feed.to), Some(1.0));
            for other in all.iter().filter(|f| f.from == 1 && f.to != feed.to) {
                assert_eq!(level(1, other.to), Some(shares[1][other.part as usize]));
            }
            s.remove(n);
            assert_eq!(s.changes(), []);
        }
    }

    /// Any knobs at all: everything that is worked out comes after what goes
    /// into it, and out is last.
    #[test]
    fn whatever_the_knobs_say_there_is_an_order() {
        let mut seed = 1u32;
        let mut any = |n: usize| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) as usize % n
        };
        for n in 0..30_000 {
            let shape = SHAPES[n % 3];
            let kinds = std::array::from_fn(|_| Kind::ALL[any(3)]);
            let wires: [Wire; WIRES] = std::array::from_fn(|_| Wire {
                from: any(shape.boxes()) as u8,
                to: any(shape.boxes()) as u8,
                level: 1.0,
            });
            let plan = Plan::new(shape, 3, kinds, &wires);
            let mut done = (1..=shape.sources).collect::<Vec<_>>();
            for b in plan.order() {
                assert!(!plan.feeding(*b).is_empty(), "{plan:?}");
                for f in plan.feeding(*b) {
                    assert!(done.contains(&f.from), "{f:?} of {plan:?}");
                }
                done.push(*b);
            }
            assert_eq!(plan.order().last(), Some(&shape.out()));
            assert_eq!(plan.feeds().iter().filter(|f| f.to == NONE).count(), 0);
        }
    }

    /// What the window does, in any order, never goes round in a loop or loses a
    /// source, and taking everything out again leaves nothing.
    #[test]
    fn a_sketch_drawn_at_random_holds_together() {
        let mut seed = 7u32;
        let mut any = |n: usize| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) as usize % n
        };
        for n in 0..450 {
            let shape = SHAPES[n % 3];
            let mut s = drawn_on(shape, &mut any);
            for _ in 0..20 {
                let ways = s.ways();
                let feed = ways[any(ways.len())];
                match any(6) {
                    0 | 1 => drop(s.insert(feed, Kind::ALL[1 + any(7)])),
                    2 => drop(s.also(any(shape.boxes()) as u8, any(shape.boxes()) as u8)),
                    3 => drop(s.turn(feed, any(shape.boxes()) as u8)),
                    4 => s.remove(any(FX)),
                    _ => drop(s.insert_before([shape.filter(0), shape.amp(), shape.out()][any(3)], Kind::Comb)),
                }
                let plan = s.plan();
                assert!((0..WIRES).all(|n| !plan.refused(n)), "{plan:?}");
                for from in 1..=shape.sources {
                    assert!(s.ways().iter().any(|f| f.from == from), "{plan:?}");
                }
            }
            s.clear();
            assert_eq!(s.changes(), []);
        }
    }
}
