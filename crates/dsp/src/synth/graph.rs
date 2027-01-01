//! **The graph inside a note**: what goes into what, once for every note there
//! is.
//!
//! A sound is made by five things ([`SOURCES`]), goes through the filter and the
//! amplifier, and comes out. Six effects ([`FX`]) can be put anywhere between,
//! and everything can be wired otherwise. What is here runs inside each voice, so
//! a chord that is driven is so many driven notes, and no note knows of the next.
//! [`super::boxes`] has the effects, and `voice/patched.rs` runs it all.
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
//! # The amplifier
//!
//! It is a box like the others, but for one thing: **nothing comes past it
//! louder than the note is**. A wire from before it to somewhere after it is
//! turned up and down with the envelope as the amplifier's own sound is, or a
//! wave wired straight out would sound for ever. What is after it rings on by
//! itself when the note is over, and the voice waits for that.
//!
//! A wire that would close a loop is not there ([`Plan::new`]).

use super::param;

/// How many effects there are, and wires.
pub const FX: usize = 6;
pub const WIRES: usize = 16;

/// The boxes, by number. What sends something is numbered as what is sent to,
/// and the numbers are saved (as the wires' knobs): new ones go at the end.
pub const NONE: u8 = 0;
pub const OSC_1: u8 = 1;
pub const OSC_2: u8 = 2;
pub const SUB: u8 = 3;
pub const NOISE: u8 = 4;
pub const RING: u8 = 5;
pub const FILTER: u8 = 6;
pub const AMP: u8 = 7;
pub const OUT: u8 = 8;
/// The first effect, and the others after it.
pub const FIRST_FX: u8 = 9;
pub const BOXES: usize = FIRST_FX as usize + FX;
/// What makes a sound, and takes none.
pub const SOURCES: [u8; 5] = [OSC_1, OSC_2, SUB, NOISE, RING];

pub const NAMES: [&str; BOXES] = [
    "None",
    "Oscillator 1",
    "Oscillator 2",
    "Sub",
    "Noise",
    "Ring",
    "Filter",
    "Amp",
    "Out",
    "Effect 1",
    "Effect 2",
    "Effect 3",
    "Effect 4",
    "Effect 5",
    "Effect 6",
];

pub const fn fx(n: usize) -> u8 {
    FIRST_FX + n as u8
}
/// Which effect a box is, if it is one.
pub const fn fx_of(of: u8) -> Option<usize> {
    match of >= FIRST_FX && (of as usize) < BOXES {
        true => Some((of - FIRST_FX) as usize),
        false => None,
    }
}
pub const fn is_source(of: u8) -> bool {
    of >= OSC_1 && of <= RING
}
const fn bit(of: u8) -> u16 {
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
pub(super) fn steps(v: f32) -> f32 {
    (8.0 - 7.0 * v).exp2()
}
pub(super) fn bits(v: f32) -> f32 {
    16.0 - 14.0 * v
}
pub(super) fn ring_semis(v: f32) -> f32 {
    60.0 * v - 24.0
}
pub(super) fn cents(v: f32) -> f32 {
    100.0 * v - 50.0
}
pub(super) fn comb_semis(v: f32) -> f32 {
    48.0 * v - 24.0
}
/// How long a resonator rings, to a thousandth, in seconds.
pub(super) fn rings(v: f32) -> f32 {
    0.03 * (8.0 * v).exp2()
}
pub(super) fn filter_octaves(v: f32) -> f32 {
    8.0 * v - 1.0
}
pub(super) fn phaser_octaves(v: f32) -> f32 {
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
    fn joins(&self) -> bool {
        let sends = self.from != NONE && self.from != OUT && (self.from as usize) < BOXES;
        let takes = self.to >= FILTER && (self.to as usize) < BOXES;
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
    pub(super) late: u8,
    /// Whether it comes past the amplifier, and is turned down with it.
    pub past: bool,
}

impl Feed {
    pub fn wire(&self) -> Option<usize> {
        (self.wire as usize).checked_sub(1)
    }
}

/// The most there can be: every wire, and a usual way for everything.
const FEEDS: usize = WIRES + BOXES;

/// **What goes into what, and in which order**, worked out of the knobs.
#[derive(Clone, Copy, Debug)]
pub struct Plan {
    /// Whether it is anything but the usual way. Nothing else here is used while
    /// it is not.
    pub used: bool,
    pub kinds: [Kind; FX],
    /// What is worked out, one after another: everything that something comes
    /// into, and last [`OUT`].
    order: [u8; BOXES],
    steps: usize,
    /// Grouped by where they go, in that order.
    feeds: [Feed; FEEDS],
    fed: usize,
    /// Where wires go from each box, a bit for each.
    to: [u16; BOXES],
    /// The boxes the amplifier's sound goes through.
    after: u16,
    /// Those a wire goes into that is not there, for it would close a loop.
    refused: u16,
}

impl Default for Plan {
    fn default() -> Self {
        Self::new([Kind::None; FX], &[])
    }
}

impl Plan {
    /// Read off the knobs.
    pub fn read(at: impl Fn(u32) -> f32) -> Self {
        let kinds = std::array::from_fn(|n| Kind::at(at(param::fx_kind(n))));
        let wires: [Wire; WIRES] = std::array::from_fn(|n| wire(&at, n));
        Self::new(kinds, &wires)
    }

    /// The wires are laid in their order, and one that would close a loop with
    /// those before it is left out. Allocates nothing.
    pub fn new(kinds: [Kind; FX], wires: &[Wire]) -> Self {
        let there = |of: u8| fx_of(of).is_none_or(|n| kinds[n] != Kind::None);
        // Where each box goes, a bit for each, by wire.
        let mut to = [0u16; BOXES];
        let mut laid = [false; WIRES];
        let mut refused = 0;
        for (n, w) in wires.iter().enumerate().take(WIRES) {
            if !w.joins() || !there(w.from) || !there(w.to) {
                continue;
            }
            if reach(&to, w.to) & bit(w.from) != 0 {
                refused |= 1 << n;
                continue;
            }
            to[w.from as usize] |= bit(w.to);
            laid[n] = true;
        }
        let after = reach(&to, AMP) & !bit(AMP);
        let mut plan = Self {
            used: false,
            kinds,
            order: [NONE; BOXES],
            steps: 0,
            feeds: [Feed::default(); FEEDS],
            fed: 0,
            to,
            after,
            refused,
        };

        // What has no wire goes where it always does.
        let mut usual = [NONE; BOXES];
        for of in (1..BOXES as u8).filter(|of| *of != OUT && there(*of)) {
            if to[of as usize] == 0 {
                usual[of as usize] = plan.usual(of);
            }
        }
        for of in 1..BOXES {
            to[of] |= match usual[of] {
                NONE => 0,
                u => bit(u),
            };
        }
        // Only what something comes into is worked out, and only once all that
        // comes into it is.
        let mut sounds = SOURCES.iter().fold(0, |all, s| all | reach(&to, *s));
        let mut waiting = sounds & !SOURCES.iter().fold(0, |all, s| all | bit(*s));
        let mut late = [0u8; BOXES];
        sounds |= bit(OUT);
        while waiting != 0 {
            let ready = |b: &u8| {
                let needs = |a: u8| waiting & bit(a) != 0 && to[a as usize] & bit(*b) != 0;
                waiting & bit(*b) != 0 && !(1..BOXES as u8).any(needs)
            };
            let Some(b) = (1..BOXES as u8).find(ready) else {
                // There are no loops, so there always is one.
                debug_assert!(false);
                break;
            };
            waiting &= !bit(b);
            plan.order[plan.steps] = b;
            plan.steps += 1;
            let first = plan.fed;
            let past = |from: u8| plan.is_after(b) && from != AMP && after & bit(from) == 0;
            let mut feeds = [Feed::default(); FEEDS];
            let mut fed = 0;
            let mut feed = |from: u8, wire: u8| {
                if sounds & bit(from) != 0 {
                    feeds[fed] = Feed {
                        from,
                        to: b,
                        wire,
                        late: 0,
                        past: past(from),
                    };
                    fed += 1;
                }
            };
            for (n, w) in wires.iter().enumerate().take(WIRES) {
                if laid[n] && w.to == b {
                    feed(w.from, n as u8 + 1);
                }
            }
            for of in 1..BOXES as u8 {
                if usual[of as usize] == b {
                    feed(of, 0);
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
            let own = if b == FILTER { LATE as u8 } else { 0 };
            late[b as usize] = latest + own;
        }
        let wired = plan.feeds().iter().any(|f| f.wire != 0);
        plan.used = wired;
        plan
    }

    /// Where a box goes that has no wire from it.
    pub fn usual(&self, of: u8) -> u8 {
        match of {
            NONE | OUT => NONE,
            AMP => OUT,
            _ if self.is_after(of) => OUT,
            // A filter that is after the amplifier is not what comes before it.
            _ if is_source(of) && !self.is_after(FILTER) => FILTER,
            _ => AMP,
        }
    }

    /// Whether the amplifier's sound goes through it, so that it rings on when
    /// the note is over.
    pub fn is_after(&self, of: u8) -> bool {
        of == OUT || self.after & bit(of) != 0
    }

    /// Whether anything rings on.
    pub(super) fn rings(&self) -> bool {
        self.after & !bit(OUT) != 0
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
        if !wire.joins() {
            return false;
        }
        reach(&self.to, to) & bit(from) == 0
    }
}

/// How late what comes out of the filter is.
const LATE: usize = super::filter::LATE;

/// Everything that can be got to from `of`, itself among it.
fn reach(to: &[u16; BOXES], of: u8) -> u16 {
    let mut all = bit(of);
    loop {
        let next = (1..BOXES).filter(|b| all & 1 << b != 0);
        let next = next.fold(all, |sum, b| sum | to[b]);
        if next == all {
            return all;
        }
        all = next;
    }
}

/// Wire `n` as the knobs have it.
pub fn wire(at: &impl Fn(u32) -> f32, n: usize) -> Wire {
    let whole = |v: f32| (v.max(0.0).round() as usize).min(BOXES - 1) as u8;
    Wire {
        from: whole(at(param::wire_from(n))),
        to: whole(at(param::wire_to(n))),
        level: at(param::wire_level(n)),
    }
}

// -- what a window does to it --

/// The graph as knobs that are still to be turned: what a window changes, and
/// then says to the project ([`changes`](Self::changes)).
#[derive(Clone, Debug)]
pub struct Sketch {
    was: Vec<(u32, f32)>,
    now: Vec<(u32, f32)>,
}

/// Nothing drawn.
impl Default for Sketch {
    fn default() -> Self {
        let mut rest = [0.0; param::COUNT];
        for info in param::infos(|_| 0.0) {
            rest[info.id as usize] = info.default;
        }
        Self::read(|id| rest[id as usize])
    }
}

impl Sketch {
    pub fn read(at: impl Fn(u32) -> f32) -> Self {
        let was: Vec<(u32, f32)> = param::graph_ids().map(|id| (id, at(id))).collect();
        Self {
            now: was.clone(),
            was,
        }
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
        Plan::read(|id| self.at(id))
    }

    /// The knobs that are somewhere else now.
    pub fn changes(&self) -> Vec<(u32, f32)> {
        let both = self.now.iter().zip(&self.was);
        both.filter(|(a, b)| a != b).map(|(a, _)| *a).collect()
    }

    fn put(&mut self, n: usize, w: Wire) {
        self.set(param::wire_from(n), w.from.into());
        self.set(param::wire_to(n), w.to.into());
        self.set(param::wire_level(n), w.level);
    }

    fn wire(&self, n: usize) -> Wire {
        wire(&|id| self.at(id), n)
    }

    /// The first wire that is not in use.
    fn free(&self) -> Option<usize> {
        (0..WIRES).find(|n| !self.wire(*n).joins())
    }

    /// Put a wire between two. What went its usual way from there goes only by
    /// the wire from now on. Whether there was one left, and no loop.
    pub fn join(&mut self, from: u8, to: u8) -> bool {
        let plan = self.plan();
        let has = |f: &&Feed| f.from == from && f.wire != 0;
        if plan.feeding(to).iter().any(|f| has(&f)) {
            return true;
        }
        if !plan.can(from, to) {
            return false;
        }
        let Some(n) = self.free() else { return false };
        self.put(n, Wire { from, to, level: 1.0 });
        true
    }

    /// Put a wire between two and leave what `from` went to before as well.
    pub fn also(&mut self, from: u8, to: u8) -> bool {
        let plan = self.plan();
        let usual = plan.feeds().iter().find(|f| f.from == from && f.wire == 0);
        let usual = usual.map(|f| f.to);
        if usual == Some(to) {
            return true;
        }
        let before = self.now.clone();
        let done = usual.is_none_or(|u| self.join(from, u)) && self.join(from, to);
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
        if self.plan().usual(from) == to || self.join(from, to) {
            return true;
        }
        self.now = before;
        false
    }

    /// The end of a wire, or of a usual way, goes to another box.
    pub fn turn(&mut self, feed: Feed, to: u8) -> bool {
        let before = self.now.clone();
        let done = match feed.wire() {
            Some(n) => {
                let was = self.wire(n);
                self.cut(n);
                let done = self.join(was.from, to);
                if let Some(now) = (0..WIRES).find(|n| {
                    let w = self.wire(*n);
                    (w.from, w.to) == (was.from, to)
                }) {
                    self.set(param::wire_level(now), was.level);
                }
                done
            }
            None => self.join(feed.from, to),
        };
        if !done {
            self.now = before;
        }
        done
    }

    fn make(&mut self, kind: Kind) -> Option<usize> {
        let of = |n: &usize| Kind::at(self.at(param::fx_kind(*n))) == Kind::None;
        let n = (0..FX).find(of)?;
        // Whatever still hangs there from before.
        for w in 0..WIRES {
            let wire = self.wire(w);
            if wire.from == fx(n) || wire.to == fx(n) {
                self.cut(w);
            }
        }
        self.pick(n, kind);
        Some(n)
    }

    /// Make effect `n` another, with its knobs where a new one has them.
    pub fn pick(&mut self, n: usize, kind: Kind) {
        self.set(param::fx_kind(n), kind as u8 as f32);
        for (k, v) in kind.fresh().into_iter().enumerate() {
            self.set(param::fx_knob(n, k), v);
        }
    }

    /// Put a new effect into the way from one box to another. Which it is.
    pub fn insert(&mut self, feed: Feed, kind: Kind) -> Option<usize> {
        let before = self.now.clone();
        let n = self.make(kind)?;
        // The new one goes on first, so that what follows is after the amplifier
        // if it is to be.
        let level = feed.wire().map(|w| self.wire(w).level);
        if let Some(w) = feed.wire() {
            self.cut(w);
        }
        if !(self.join(feed.from, fx(n)) && self.join(fx(n), feed.to)) {
            self.now = before;
            return None;
        }
        if let (Some(level), Some(f)) = (level, self.way(feed.from, fx(n))) {
            self.set(param::wire_level(f), level);
        }
        self.tidy();
        Some(n)
    }

    /// Put a new effect into everything that goes into `to`.
    pub fn insert_before(&mut self, to: u8, kind: Kind) -> Option<usize> {
        let before = self.now.clone();
        let feeds = self.plan().feeding(to).to_vec();
        let n = self.make(kind)?;
        let mut done = !feeds.is_empty();
        for f in feeds {
            done &= self.turn(f, fx(n));
        }
        if !(done && self.join(fx(n), to)) {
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
        let plan = self.plan();
        let here = fx(n);
        let into: Vec<(u8, f32)> = plan
            .feeding(here)
            .iter()
            .map(|f| (f.from, f.wire().map_or(1.0, |w| self.wire(w).level)))
            .collect();
        let out: Vec<(u8, f32)> = plan
            .feeds()
            .iter()
            .filter(|f| f.from == here)
            .map(|f| (f.to, f.wire().map_or(1.0, |w| self.wire(w).level)))
            .collect();
        for w in 0..WIRES {
            let wire = self.wire(w);
            if wire.from == here || wire.to == here {
                self.cut(w);
            }
        }
        for (from, a) in into {
            for (to, b) in &out {
                let had = self.way(from, *to).is_some();
                if !had && self.join(from, *to) {
                    if let Some(w) = self.way(from, *to) {
                        self.set(param::wire_level(w), a * b);
                    }
                }
            }
        }
        self.set(param::fx_kind(n), 0.0);
        for (k, v) in Kind::None.fresh().into_iter().enumerate() {
            self.set(param::fx_knob(n, k), v);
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
        for n in 0..WIRES {
            let w = self.wire(n);
            if !w.joins() || w.level != 1.0 {
                continue;
            }
            let others = (0..WIRES).any(|m| m != n && self.wire(m).from == w.from);
            if others {
                continue;
            }
            let before = self.now.clone();
            let had = self.ways();
            self.cut(n);
            if self.ways() != had {
                self.now = before;
            }
        }
    }

    /// What goes where and how loud, by whichever wire.
    fn ways(&self) -> Vec<(u8, u8, u32, bool)> {
        let plan = self.plan();
        let level = |f: &Feed| f.wire().map_or(1.0, |w| self.wire(w).level);
        let ways = plan.feeds().iter();
        let mut ways: Vec<_> = ways
            .map(|f| (f.from, f.to, level(f).to_bits(), f.past))
            .collect();
        ways.sort_unstable();
        ways
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rest() -> Sketch {
        Sketch::default()
    }

    fn ways(s: &Sketch) -> Vec<(u8, u8)> {
        let plan = s.plan();
        let mut all: Vec<_> = plan.feeds().iter().map(|f| (f.from, f.to)).collect();
        all.sort_unstable();
        all
    }

    const ALWAYS: [(u8, u8); 7] = [
        (OSC_1, FILTER),
        (OSC_2, FILTER),
        (SUB, FILTER),
        (NOISE, FILTER),
        (RING, FILTER),
        (FILTER, AMP),
        (AMP, OUT),
    ];

    #[test]
    fn with_no_wires_it_is_the_synth_it_always_was() {
        let s = rest();
        assert!(!s.plan().used);
        assert_eq!(ways(&s), ALWAYS);
        assert_eq!(s.plan().order(), [FILTER, AMP, OUT]);
    }

    #[test]
    fn an_effect_put_in_and_taken_out_leaves_nothing_behind() {
        for feed in rest().plan().feeds() {
            let mut s = rest();
            let n = s.insert(*feed, Kind::Fold).expect("there is room");
            let mut want: Vec<_> = ALWAYS.into_iter().collect();
            want.retain(|w| *w != (feed.from, feed.to));
            want.extend([(feed.from, fx(n)), (fx(n), feed.to)]);
            want.sort_unstable();
            assert_eq!(ways(&s), want);
            assert_eq!(s.plan().is_after(fx(n)), feed.from == AMP);
            assert!(!s.plan().feeds().iter().any(|f| f.past));
            s.remove(n);
            assert_eq!(s.changes(), [], "{feed:?}");
        }
        for to in [FILTER, AMP, OUT] {
            let mut s = rest();
            let n = s.insert_before(to, Kind::Drive).unwrap();
            assert_eq!(s.plan().feeding(to).len(), 1);
            s.remove(n);
            assert_eq!(ways(&s), ALWAYS);
            assert_eq!(s.changes(), []);
        }
    }

    #[test]
    fn a_wire_that_closes_a_loop_is_not_laid() {
        let mut s = rest();
        let a = s.insert_before(AMP, Kind::Drive).unwrap();
        assert!(!s.join(fx(a), FILTER));
        assert!(!s.plan().can(AMP, FILTER) || s.plan().usual(FILTER) == AMP);
        // Not even where the knobs say so.
        let wires = [
            Wire { from: fx(0), to: fx(1), level: 1.0 },
            Wire { from: fx(1), to: fx(0), level: 1.0 },
            Wire { from: OSC_1, to: fx(0), level: 1.0 },
        ];
        let plan = Plan::new([Kind::Drive; FX], &wires);
        assert!(plan.refused(1) && !plan.refused(0));
        assert_eq!(plan.order().last(), Some(&OUT));
        assert_eq!(plan.usual(fx(1)), AMP);
    }

    #[test]
    fn what_goes_round_the_amplifier_is_turned_down_with_it() {
        let mut s = rest();
        assert!(s.send(OSC_2, OUT));
        let plan = s.plan();
        let feed = plan.feeding(OUT).iter().find(|f| f.from == OSC_2).unwrap();
        assert!(feed.past);
        // And waits for what came through the filter.
        assert_eq!(usize::from(feed.late), LATE);
        assert!(s.send(OSC_2, FILTER));
        assert_eq!(s.changes(), []);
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
        for _ in 0..20_000 {
            let kinds = std::array::from_fn(|_| Kind::ALL[any(3)]);
            let wires: [Wire; WIRES] = std::array::from_fn(|_| Wire {
                from: any(BOXES) as u8,
                to: any(BOXES) as u8,
                level: 1.0,
            });
            let plan = Plan::new(kinds, &wires);
            let mut done = SOURCES.to_vec();
            for b in plan.order() {
                assert!(!plan.feeding(*b).is_empty(), "{plan:?}");
                for f in plan.feeding(*b) {
                    assert!(done.contains(&f.from), "{f:?} of {plan:?}");
                }
                done.push(*b);
            }
            assert_eq!(plan.order().last(), Some(&OUT));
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
        for _ in 0..300 {
            let mut s = rest();
            for _ in 0..20 {
                let plan = s.plan();
                let feed = plan.feeds()[any(plan.feeds().len())];
                match any(6) {
                    0 | 1 => drop(s.insert(feed, Kind::ALL[1 + any(7)])),
                    2 => drop(s.also(any(BOXES) as u8, any(BOXES) as u8)),
                    3 => drop(s.turn(feed, any(BOXES) as u8)),
                    4 => s.remove(any(FX)),
                    _ => drop(s.insert_before([FILTER, AMP, OUT][any(3)], Kind::Comb)),
                }
                let plan = s.plan();
                assert!((0..WIRES).all(|n| !plan.refused(n)), "{plan:?}");
                for from in SOURCES {
                    assert!(plan.feeds().iter().any(|f| f.from == from), "{plan:?}");
                }
            }
            s.clear();
            assert_eq!(s.changes(), []);
        }
    }
}
