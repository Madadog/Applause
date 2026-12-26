//! **The oscillators, a tick at a time**: where most of the time goes.
//!
//! Every copy of every note is a *strand*, and eight strands are worked out
//! side by side. What a strand is over a tick goes in straight lines
//! ([`Way`]): its pitch, the knobs of its module, how far each of the others
//! pushes it. The work is done in passes, each over all the samples there are
//! to do: the pushes are added up ([`push`]), the phases go round ([`go`]), and
//! the module turns phases into sound. An oscillator that waits for nobody is
//! done for the whole tick at once. Those in a loop, feedback included, go
//! through the same passes for one sample at a time, all of them for the first
//! sample and then for the next: that is dearer, and there is only one way of
//! doing everything.
//!
//! What goes round in a loop is a sample late, and is the mean of the last two
//! that were made: an oscillator that is fed back too much then turns to noise,
//! and not to a whistle at half the sample rate.
//!
//! # Who pushes whom
//!
//! If both have the same number of copies each pushes its own; if there are more
//! that are pushed than push, they go round again from the first; if there are
//! fewer, the rest push nobody.

use super::params::{Module, Way as What, COPIES as C, FILTERS, OSCS, PUSHERS, X};
use super::rows::{
    as_phase, turns, Bits, Line, Row, Rows, Slope, Stretch, Way, GROUP, LONGEST, WHOLE,
};
use super::warps::Kind;
use super::{bent, harmonics, noise, pluck, stack, table};
pub use crate::fm::plan::has;
use crate::fm::plan::{each, Plan, Step};
use crate::parts::bank::Bank;
use crate::parts::wide::{Eight, EightWhole};

/// What can push: the oscillators, and after them the one underneath and the
/// noise.
pub const MAKERS: usize = OSCS + 2;
pub const SUB: usize = OSCS;
pub const NOISE: usize = OSCS + 1;
/// The first of the two filters, among all that can push.
pub const FILTER: usize = MAKERS;
/// Two filters and what goes past them, left and right of each.
pub const OUTS: usize = 6;
/// How many numbers of its own a strand has room for.
pub const KEEPS: usize = 8;
/// The most notes that go through together.
pub const TOGETHER: usize = 8;

/// An oscillator as it is set, the same for every note.
#[derive(Clone, Copy, Debug)]
pub struct Osc {
    pub module: Module,
    pub copies: usize,
    /// Each copy's place, −1 to 1, and what its pitch is times the note's.
    pub off: [f32; C],
    pub apart: [f32; C],
    /// How loud each is, left and right, and how loud it was a tick ago.
    pub loud: [[[f32; C]; 2]; 2],
    pub warps: [Kind; 2],
    pub stepped: bool,
    /// What else the module has that does not move: see each.
    pub picks: [f32; 4],
    /// What each of the others pushes.
    pub ways: [What; PUSHERS],
}

impl Default for Osc {
    fn default() -> Self {
        Self {
            module: Module::Table,
            copies: 1,
            off: [0.0; C],
            apart: [1.0; C],
            loud: [[[1.0; C]; 2]; 2],
            warps: [Kind::Off; 2],
            stepped: false,
            picks: [0.0; 4],
            ways: [What::Phase; PUSHERS],
        }
    }
}

/// What is the same for every note.
#[derive(Clone, Copy, Debug)]
pub struct Common {
    pub osc: [Osc; OSCS],
    pub plan: Plan,
    /// Which of the five are heard, and which are there only to push a filter.
    pub heard: u8,
    pub leads: u8,
    /// Those two of the five that are not in the plan and are wanted.
    pub under: [bool; 2],
    /// What sort of wave the one underneath has: its shape and its width.
    pub sub: [f32; 2],
    /// How much of a second a sample is.
    pub second: f32,
    /// How different the noise is on the two sides, 0 to 1.
    pub hiss_width: f32,
    /// Whether left and right differ.
    pub wide: bool,
    /// Whether anything is pushed by a filter's output.
    pub behind: bool,
}

/// An oscillator of a note over a tick: where each thing is at its beginning,
/// and where at its end.
#[derive(Clone, Copy, Debug)]
pub struct Part {
    /// Turns a sample, and how many more there are in this tick because where
    /// it begins is being moved.
    pub step: [f32; 2],
    pub shift: f32,
    pub x: [[f32; X]; 2],
    /// How far apart the copies are in the first of those.
    pub fan: f32,
    /// How far each of the others pushes it, in the unit of what it pushes.
    pub cells: [[f32; PUSHERS]; 2],
    pub loud: [[f32; OUTS]; 2],
    /// The fastest it has gone round lately, pushes and all, in turns a sample.
    pub fastest: f32,
    /// How far apart its copies are, if that is not as everybody's, and how
    /// loud each is.
    pub apart: Option<[f32; C]>,
    pub each: Option<[[[f32; C]; 2]; 2]>,
    /// What it reads instead of its table, if that is made for it.
    pub made: Option<super::frames::Made>,
}

impl Default for Part {
    fn default() -> Self {
        Self {
            step: [0.0; 2],
            shift: 0.0,
            x: [[0.0; X]; 2],
            fan: 0.0,
            cells: [[0.0; PUSHERS]; 2],
            loud: [[0.0; OUTS]; 2],
            fastest: 0.0,
            apart: None,
            each: None,
            made: None,
        }
    }
}

impl Part {
    /// Be on the way from where it was going to somewhere else.
    pub fn go_on(&mut self) {
        self.step[0] = self.step[1];
        self.x[0] = self.x[1];
        self.cells[0] = self.cells[1];
        self.loud[0] = self.loud[1];
    }
    /// Be there.
    pub fn stand(&mut self) {
        self.step[0] = self.step[1];
        self.x[0] = self.x[1];
        self.cells[0] = self.cells[1];
        self.loud[0] = self.loud[1];
        self.shift = 0.0;
    }
    fn silent(&self) -> bool {
        self.loud == [[0.0; OUTS]; 2]
    }
}

/// What the strands of an oscillator of a note are between one tick and the
/// next.
#[derive(Clone, Copy, Debug)]
pub struct Strands {
    pub phase: [u32; C],
    /// Whatever the module keeps, as bits.
    pub keeps: [[u32; C]; KEEPS],
    /// The last sample, and the one before it.
    pub last: [[f32; C]; 2],
}

impl Default for Strands {
    fn default() -> Self {
        Self {
            phase: [0; C],
            keeps: [[0; C]; KEEPS],
            last: [[0.0; C]; 2],
        }
    }
}

/// A group's samples, after the last two of the tick before.
pub type Made = [Row; LONGEST + 2];

/// What the others do to an oscillator, added up.
pub struct Pushes {
    pub turns: Rows,
    pub faster: Rows,
    /// What it is multiplied by.
    pub gain: Rows,
    pub shape: Rows,
    pub second: Rows,
}

/// Which of those there is anything in.
pub mod pushed {
    pub const TURNS: u8 = 1;
    pub const FASTER: u8 = 2;
    pub const GAIN: u8 = 4;
    pub const SHAPE: u8 = 8;
    pub const SECOND: u8 = 16;
}

/// Where a module puts things by between one pass and the next.
pub struct Bench {
    /// How far round each sample is, and then where that has been bent to.
    pub xs: Rows,
    pub bent: [Bits; LONGEST],
    pub gain: Rows,
    /// What the ends of a turn are bent to, for the samples that are near one.
    pub ends: [Rows; 4],
    pub near: [bool; LONGEST],
}

/// Room to work in.
pub struct Desk {
    pub out: [[Made; C]; MAKERS],
    /// Those who push, as many times over as there are copies they push.
    fed: [[Made; PUSHERS]; OSCS],
    push: Pushes,
    phases: [Bits; LONGEST],
    bench: Bench,
    shared: [[Shared; GROUP]; OSCS],
    levels: [harmonics::Levels; OSCS],
    /// Every maker of every note, its copies added up.
    pub mixed: [[[Line; 2]; TOGETHER]; MAKERS],
}

impl Desk {
    pub fn new() -> Box<Self> {
        // As it is, zeros in all of it, without having been on the stack first.
        // SAFETY: it is made of numbers, and nothing is a number as good as any.
        unsafe { Box::<Self>::new_zeroed().assume_init() }
    }
}

/// What is the same for all the copies of a note, in the order that a group
/// has its notes in.
#[derive(Clone, Copy)]
pub struct Shared {
    pub x: [Way; X],
    pub fan: Row,
    cells: [Way; PUSHERS],
}

/// Eight strands of an oscillator over a tick.
pub struct Group<'a> {
    /// Which of the notes each is of, and which of its copies.
    pub note: [usize; GROUP],
    pub copy: [usize; GROUP],
    phase: Bits,
    /// How far it goes in the next sample, and how much further in each after.
    inc: Bits,
    more: Bits,
    pub step: Way,
    pub off: Row,
    pub keeps: [Bits; KEEPS],
    /// How fast each goes round at most.
    pub fastest: Row,
    before: Bits,
    pub ready: table::Ready<'a>,
}

/// Everything a module has to go by.
pub struct Job<'j, 'a> {
    pub osc: &'j Osc,
    pub g: &'j mut Group<'a>,
    pub shared: &'j Shared,
    pub push: &'j Pushes,
    pub used: u8,
    pub phases: &'j [Bits; LONGEST],
    pub bench: &'j mut Bench,
    /// Where sample `t` is at `t + 2`.
    pub out: &'j mut Made,
    pub levels: &'j harmonics::Levels,
    pub lines: &'j mut pluck::Lines,
    pub r: Stretch,
}

impl Job<'_, '_> {
    /// Where the `k`th of the module's knobs is at sample `t`, pushes and all.
    #[inline(always)]
    pub fn x<E: Eight>(&self, k: usize, t: usize) -> E {
        let x = self.shared.x[k].at::<E>(t);
        match k {
            0 if self.used & pushed::SHAPE != 0 => x + self.push.shape[t].get(),
            1 if self.used & pushed::SECOND != 0 => x + self.push.second[t].get(),
            _ => x,
        }
    }
}

/// What the work is done on: the notes, by the places in `seats`.
pub struct Stage<'s> {
    pub common: &'s Common,
    pub banks: [&'s Bank; OSCS],
    pub notes: &'s mut [Notes],
    pub strands: &'s mut [[Strands; MAKERS]],
    pub seats: &'s [u8],
    pub lines: &'s mut pluck::Lines,
    /// The first sample of the tick that there is, and how many it has.
    pub start: usize,
    pub n: usize,
}

/// A note as this wants it, for one tick.
#[derive(Clone, Copy, Debug, Default)]
pub struct Notes {
    pub parts: [Part; MAKERS],
    /// How far a filter's cutoff is pushed by each, in octaves.
    pub leads: [[[f32; PUSHERS]; 2]; FILTERS],
    /// What the filters made in the tick before.
    pub behind: [Line; 2],
}

/// Work out every oscillator of the notes in `seats`, and add up its copies.
#[inline(always)]
pub fn work<E: Eight>(s: &mut Stage<'_>, desk: &mut Desk) {
    let common = s.common;
    if common.under[0] {
        under::<E>(s, desk, SUB);
    }
    if common.under[1] {
        under::<E>(s, desk, NOISE);
    }
    for step in common.plan.steps() {
        let (all, round) = match *step {
            Step::Straight(o) => (u8::from(wanted(s, o)) << o, false),
            Step::Round(all) => (all, true),
        };
        if all != 0 {
            some::<E>(s, desk, all, round);
        }
    }
    for o in 0..MAKERS {
        if has(common.heard | common.leads, o) && wanted(s, o) {
            mix::<E>(s, desk, o);
        }
    }
}

/// The one underneath, or the noise: they have no copies, and nothing pushes
/// them.
#[inline(always)]
fn under<E: Eight>(s: &mut Stage<'_>, desk: &mut Desk, o: usize) {
    if !wanted(s, o) {
        return;
    }
    let place = |l: usize| s.seats[l % s.seats.len()] as usize;
    let part = |l: usize| &s.notes[place(l)].parts[o];
    let line = |of: &dyn Fn(&Part, usize) -> f32| {
        [0, 1].map(|end| Row(std::array::from_fn(|l| of(part(l), end))))
    };
    let [a, b] = line(&|p, end| p.step[end]);
    let step = Way::new(a.get::<E>(), b.get::<E>(), s.start, s.n);
    let [a, b] = line(&|p, end| p.x[end][0]);
    let x = Way::new(a.get::<E>(), b.get::<E>(), s.start, s.n);
    let r = Stretch {
        from: s.start,
        to: s.n,
    };
    let mut keeps = [Bits::default(); 4];
    for right in 0..2 {
        let first = 4 * right;
        for (k, keep) in keeps.iter_mut().enumerate() {
            let one = |l: usize| s.strands[place(l)][o].keeps[0][first + k];
            *keep = Bits(std::array::from_fn(one));
        }
        let to = &mut desk.out[o][right];
        match o {
            SUB => table::under::<E>(&s.common.sub, &step, &mut keeps, r, to),
            _ => noise::under::<E>(s.common.second, &x, &mut keeps, r, to),
        }
        for (l, seat) in s.seats.iter().enumerate() {
            for (k, bits) in keeps.iter().enumerate() {
                s.strands[*seat as usize][o].keeps[0][first + k] = bits.0[l];
            }
        }
        if o == SUB || !s.common.wide || s.common.hiss_width == 0.0 {
            break;
        }
        if right == 1 {
            // As loud as either, however much of each there is.
            let w = s.common.hiss_width;
            let by = 1.0 / (w * w + (1.0 - w) * (1.0 - w)).sqrt();
            let (left, right) = desk.out[o].split_at_mut(1);
            let (w, by) = (E::all(w), E::all(by));
            for (a, b) in left[0][2 + s.start..2 + s.n]
                .iter()
                .zip(&mut right[0][2 + s.start..])
            {
                let (x, y) = (a.get::<E>(), b.get::<E>());
                b.set((x + (y - x) * w) * by);
            }
        }
    }
}

/// Whether anybody hears oscillator `o` in this tick, or is pushed by it.
pub fn wanted(s: &Stage<'_>, o: usize) -> bool {
    let c = s.common;
    let pushes = |o: usize| (0..OSCS).any(|to| has(c.plan.before[to] | c.plan.around[to], o));
    let there = match o < OSCS {
        true => has(c.plan.used, o),
        false => c.under[o - OSCS],
    };
    let silent = |k: &u8| s.notes[*k as usize].parts[o].silent();
    there
        && (has(c.leads, o) || (o < OSCS && pushes(o)) || o >= OSCS || !s.seats.iter().all(silent))
}

/// How many groups there are of an oscillator with this many copies.
fn groups(notes: usize, copies: usize) -> usize {
    (notes * copies).div_ceil(GROUP)
}

/// The strands of group `g`: which note, and which copy. There may be more in
/// the last than there are copies; nobody listens to those.
#[inline(always)]
fn seats(g: usize, notes: usize, copies: usize) -> ([usize; GROUP], [usize; GROUP]) {
    (
        std::array::from_fn(|l| (g * GROUP + l) % notes),
        std::array::from_fn(|l| ((g * GROUP + l) / notes).min(copies - 1)),
    )
}

/// Those that push `o` at all, of its cells in this tick.
fn pushers(s: &Stage<'_>, o: usize) -> u8 {
    let plan = &s.common.plan;
    let mut from = plan.before[o] | plan.around[o];
    for by in OSCS..PUSHERS {
        from |= 1 << by;
    }
    let mut out = 0;
    for by in each(from) {
        if by >= PUSHERS {
            continue;
        }
        let part = |k: &u8| &s.notes[*k as usize].parts[o];
        let any = |p: &Part| p.cells[0][by] != 0.0 || p.cells[1][by] != 0.0;
        if s.seats.iter().any(|k| any(part(k))) {
            out |= 1 << by;
        }
    }
    out
}

/// Which sums they go into.
fn sums(osc: &Osc, from: u8) -> u8 {
    each(from).fold(0, |all, by| {
        all | match osc.ways[by] {
            What::Phase => pushed::TURNS,
            What::Frequency => pushed::FASTER,
            What::Level | What::Ring => pushed::GAIN,
            What::Shape => pushed::SHAPE,
            What::Second => pushed::SECOND,
        }
    })
}

/// What the notes of an oscillator have in common with their copies, for group
/// `g`. The notes fall in a group as they did in an earlier one as soon as so
/// many strands have gone by that eight and the number of notes both go into
/// them, so there is not much of this to work out.
#[inline(always)]
fn share<E: Eight>(s: &Stage<'_>, desk: &mut Desk, o: usize, g: usize, from: u8) -> Shared {
    let notes = s.seats.len();
    let period = notes / gcd(notes, GROUP);
    let to = &mut desk.shared[o][g % period];
    if g >= period {
        return *to;
    }
    let (note, _) = seats(g, notes, s.common.osc[o].copies);
    let part = |l: usize| &s.notes[s.seats[note[l]] as usize].parts[o];
    to.fan = Row(std::array::from_fn(|l| part(l).fan));
    let count = super::params::moving_of(s.common.osc[o].module).len();
    for (k, x) in to.x[..count].iter_mut().enumerate() {
        let [a, b] = [0, 1].map(|end| Row(std::array::from_fn(|l| part(l).x[end][k])));
        *x = Way::new(a.get::<E>(), b.get::<E>(), s.start, s.n);
    }
    for by in each(from) {
        let [a, b] = [0, 1].map(|end| Row(std::array::from_fn(|l| part(l).cells[end][by])));
        to.cells[by] = Way::new(a.get::<E>(), b.get::<E>(), s.start, s.n);
    }
    *to
}

fn gcd(a: usize, b: usize) -> usize {
    match b {
        0 => a,
        _ => gcd(b, a % b),
    }
}

/// How many of its words a module keeps from one tick to the next.
fn keeps_of(m: Module) -> usize {
    match m {
        Module::Table | Module::Analog | Module::Bent => 0,
        Module::Stack => stack::KEEPS,
        Module::Harmonics => harmonics::KEEPS,
        Module::Noise => noise::KEEPS,
        Module::Pluck => pluck::KEEPS,
    }
}

/// How much longer than a turn one of its phase's is: twice, for the one that
/// does something else every other time round.
fn long_of(m: Module) -> f32 {
    match m {
        Module::Bent => 0.5,
        _ => 1.0,
    }
}

/// Take up eight strands where they were left. `round` is whether they are in a
/// loop, and need the last of what they made.
#[inline(always)]
fn take<'a, E: Eight>(
    s: &Stage<'a>,
    o: usize,
    g: usize,
    round: bool,
    made: &mut Made,
) -> Group<'a> {
    let osc = &s.common.osc[o];
    let (note, copy) = seats(g, s.seats.len(), osc.copies);
    let place = |l: usize| s.seats[note[l]] as usize;
    let part = |l: usize| &s.notes[place(l)].parts[o];
    let strands = |l: usize| &s.strands[place(l)][o];
    let apart = Row(std::array::from_fn(|l| match &part(l).apart {
        Some(own) => own[copy[l]],
        None => osc.apart[copy[l]],
    }));
    let [a, b] = [0, 1].map(|end| Row(std::array::from_fn(|l| part(l).step[end])));
    let apart = apart.get::<E>();
    let (a, b) = (a.get::<E>() * apart, b.get::<E>() * apart);
    let shift = Row(std::array::from_fn(|l| part(l).shift)).get::<E>();
    let more = (b - a) * E::all(1.0 / (s.n - s.start) as f32);
    let long = E::all(long_of(osc.module));
    let (mut first, mut on) = (Row::NONE, Row::NONE);
    first.set((a + shift + more) * long);
    on.set(more * long);
    let phase = Bits(std::array::from_fn(|l| strands(l).phase[copy[l]]));
    if round {
        for (k, row) in made[s.start..s.start + 2].iter_mut().enumerate() {
            *row = Row(std::array::from_fn(|l| strands(l).last[1 - k][copy[l]]));
        }
    }
    let mut keeps = [Bits::default(); KEEPS];
    for (k, bits) in keeps[..keeps_of(osc.module)].iter_mut().enumerate() {
        *bits = Bits(std::array::from_fn(|l| strands(l).keeps[k][copy[l]]));
    }
    let lately = Row(std::array::from_fn(|l| part(l).fastest)).get::<E>();
    let mut fastest = Row::NONE;
    fastest.set(a.most(b).most(lately));
    let made = std::array::from_fn(|l| part(l).made.as_ref());
    Group {
        note,
        copy,
        phase,
        inc: Bits(first.0.map(turns)),
        more: Bits(on.0.map(turns)),
        step: Way::new(a, b, s.start, s.n),
        off: Row(copy.map(|c| osc.off[c])),
        keeps,
        fastest,
        before: phase,
        ready: table::Ready::new(osc.module, s.banks[o], made),
    }
}

/// And leave them.
#[inline(always)]
fn leave(s: &mut Stage<'_>, o: usize, g: usize, round: bool, group: &Group<'_>, made: &Made) {
    let osc = &s.common.osc[o];
    let count = (s.seats.len() * osc.copies - g * GROUP).min(GROUP);
    for l in 0..count {
        let (place, c) = (s.seats[group.note[l]] as usize, group.copy[l]);
        let to = &mut s.strands[place][o];
        to.phase[c] = group.phase.0[l];
        if round {
            (to.last[0][c], to.last[1][c]) = (made[s.n + 1].0[l], made[s.n].0[l]);
        }
        for (k, bits) in group.keeps[..keeps_of(osc.module)].iter().enumerate() {
            to.keeps[k][c] = bits.0[l];
        }
        let part = &mut s.notes[place].parts[o];
        part.fastest = part.fastest.max(group.fastest.0[l]);
    }
}

/// Whether the strands of a group with `copies` each are those of a source with
/// `from` in the same places.
fn alike(copies: usize, from: usize) -> bool {
    copies <= from
}

/// What pushes `o` from outside, laid out as the strands it pushes.
#[inline(always)]
fn feed(s: &Stage<'_>, desk: &mut Desk, o: usize, from: u8, group: &Group<'_>) {
    let notes = s.seats.len();
    for by in each(from) {
        let to = &mut desk.fed[o][by];
        if by >= MAKERS {
            for (t, row) in to[2 + s.start..2 + s.n].iter_mut().enumerate() {
                let line = |l: usize| {
                    let place = s.seats[group.note[l]] as usize;
                    s.notes[place].behind[by - MAKERS].0[s.start + t]
                };
                *row = Row(std::array::from_fn(line));
            }
            continue;
        }
        let copies = copies_of(s.common, by);
        if alike(s.common.osc[o].copies, copies) {
            continue;
        }
        let from = &desk.out[by];
        let at: [(usize, usize); GROUP] = std::array::from_fn(|l| {
            let strand = group.copy[l] % copies * notes + group.note[l];
            (strand / GROUP, strand % GROUP)
        });
        for (t, row) in to.iter_mut().enumerate().take(2 + s.n).skip(2 + s.start) {
            *row = Row(at.map(|(g, l)| from[g][t].0[l]));
        }
    }
}

fn copies_of(common: &Common, o: usize) -> usize {
    if o < OSCS {
        common.osc[o].copies
    } else {
        1
    }
}

/// Add up what pushes `o` over the samples in `r`. `late` are those that are
/// not there yet for this sample.
#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn push<E: Eight>(
    common: &Common,
    out: &[[Made; C]; MAKERS],
    fed: &[Made; PUSHERS],
    to: &mut Pushes,
    shared: &Shared,
    (o, g): (usize, usize),
    (from, late, used): (u8, u8, u8),
    step: &Way,
    r: Stretch,
) {
    for (bit, rows, rest) in [
        (pushed::TURNS, &mut to.turns, Row::NONE),
        (pushed::FASTER, &mut to.faster, Row::NONE),
        (pushed::GAIN, &mut to.gain, Row::ONES),
        (pushed::SHAPE, &mut to.shape, Row::NONE),
        (pushed::SECOND, &mut to.second, Row::NONE),
    ] {
        if used & bit != 0 {
            rows[r.from..r.to].fill(rest);
        }
    }
    let osc = &common.osc[o];
    for by in each(from) {
        let same = by < MAKERS && alike(osc.copies, copies_of(common, by));
        let rows: &Made = if same { &out[by][g] } else { &fed[by] };
        let way = &shared.cells[by];
        let one = E::all(1.0);
        for t in r.from..r.to {
            let x = match has(late, by) {
                false => rows[t + 2].get::<E>(),
                true => (rows[t + 1].get::<E>() + rows[t].get()) * E::all(0.5),
            };
            let a = way.at::<E>(t);
            match osc.ways[by] {
                What::Phase => add(&mut to.turns[t], a * x),
                What::Frequency => {
                    let faster = E::all(std::f32::consts::TAU) * step.at::<E>(t);
                    add(&mut to.faster[t], a * x * faster);
                }
                What::Level => times(&mut to.gain[t], one + a * x),
                What::Ring => times(&mut to.gain[t], (one - a.abs()) + a * x),
                What::Shape => add(&mut to.shape[t], a * x),
                What::Second => add(&mut to.second[t], a * x),
            }
        }
    }
}

#[inline(always)]
fn add<E: Eight>(to: &mut Row, x: E) {
    to.set(to.get::<E>() + x);
}
#[inline(always)]
fn times<E: Eight>(to: &mut Row, x: E) {
    to.set(to.get::<E>() * x);
}

/// The phases of the samples in `r`, pushed and all.
#[inline(always)]
fn go<E: Eight, const TURNS: bool, const FASTER: bool>(
    group: &mut Group<'_>,
    push: &Pushes,
    long: f32,
    r: Stretch,
    phases: &mut [Bits; LONGEST],
) {
    let (mut phase, mut inc) = (group.phase.get::<E>(), group.inc.get::<E>());
    let more = group.more.get::<E>();
    for t in r.from..r.to {
        phase = phase + inc;
        inc = inc + more;
        if FASTER {
            let by = push.faster[t].get::<E>().within(-50.0, 50.0);
            phase = phase + as_phase(by * E::all(long));
        }
        phases[t].set::<E>(match TURNS {
            true => {
                let by = push.turns[t].get::<E>().within(-60.0, 60.0);
                phase + as_phase(by * E::all(long))
            }
            false => phase,
        });
    }
    group.phase.set::<E>(phase);
    group.inc.set::<E>(inc);
}

/// How fast they go, if that is not simply how fast they are told to.
#[inline(always)]
fn hurry<E: Eight>(group: &mut Group<'_>, long: f32, r: Stretch, phases: &[Bits; LONGEST]) {
    let mut before = group.before.get::<E>();
    let mut most = E::all(0.0);
    for phase in &phases[r.from..r.to] {
        let phase = phase.get::<E>();
        most = most.most((phase - before).real().abs());
        before = phase;
    }
    group.before.set::<E>(before);
    let most = most * E::all(1.0 / (WHOLE * long));
    group.fastest.set(group.fastest.get::<E>().most(most));
}

/// Who pushes an oscillator in this tick, who of them is not there yet for the
/// same sample, and which sums that comes to.
#[derive(Clone, Copy)]
struct Who {
    from: u8,
    late: u8,
    used: u8,
}

/// What there is to find out once a tick, before the first sample of it.
#[inline(always)]
fn get_ready<E: Eight>(
    osc: &Osc,
    group: &mut Group<'_>,
    shared: &Shared,
    levels: &mut harmonics::Levels,
    used: u8,
    start: usize,
    n: usize,
) {
    match osc.module {
        Module::Table | Module::Analog => table::ready::<E>(osc, group, shared, used, start, n),
        Module::Harmonics => harmonics::ready::<E>(group, shared, levels, start, n),
        _ => {}
    }
}

/// The samples in `r` of a group: what pushes it, where that puts it, and what
/// its module makes of it.
#[inline(always)]
fn run<E: Eight>(
    s: &mut Stage<'_>,
    desk: &mut Desk,
    group: &mut Group<'_>,
    shared: &Shared,
    (o, g): (usize, usize),
    who: Who,
    r: Stretch,
) {
    let osc = &s.common.osc[o];
    let Who { from, late, used } = who;
    if used != 0 {
        let (out, fed) = (&desk.out, &desk.fed[o]);
        let to = &mut desk.push;
        push::<E>(
            s.common,
            out,
            fed,
            to,
            shared,
            (o, g),
            (from, late, used),
            &group.step,
            r,
        );
    }
    let long = long_of(osc.module);
    let phases = &mut desk.phases;
    let moved = used & (pushed::TURNS | pushed::FASTER);
    match (moved & pushed::TURNS != 0, moved & pushed::FASTER != 0) {
        (false, false) => go::<E, false, false>(group, &desk.push, long, r, phases),
        (true, false) => go::<E, true, false>(group, &desk.push, long, r, phases),
        (false, true) => go::<E, false, true>(group, &desk.push, long, r, phases),
        (true, true) => go::<E, true, true>(group, &desk.push, long, r, phases),
    }
    if moved != 0 {
        hurry::<E>(group, long, r, phases);
    }
    if r.from == s.start {
        get_ready::<E>(osc, group, shared, &mut desk.levels[o], used, s.start, s.n);
    }
    let mut job = Job {
        osc,
        g: group,
        shared,
        push: &desk.push,
        used,
        phases: &desk.phases,
        bench: &mut desk.bench,
        out: &mut desk.out[o][g],
        levels: &desk.levels[o],
        lines: s.lines,
        r,
    };
    match osc.module {
        Module::Table | Module::Analog => table::make::<E>(&mut job),
        Module::Stack => stack::make::<E>(&mut job),
        Module::Bent => bent::make::<E>(&mut job),
        Module::Harmonics => harmonics::make::<E>(&mut job),
        Module::Noise => noise::make::<E>(&mut job),
        Module::Pluck => pluck::make::<E>(&mut job),
    }
    if used & pushed::GAIN != 0 {
        for t in r.from..r.to {
            let by = desk.push.gain[t].get::<E>().within(-4.0, 4.0);
            times(&mut desk.out[o][g][t + 2], by);
        }
    }
}

/// The oscillators in `all`: one that is in no loop, over a whole tick at once;
/// or, if they go `round`, those that push one another in a ring, or
/// themselves, a sample of each at a time. Those have as many copies.
#[inline(always)]
fn some<E: Eight>(s: &mut Stage<'_>, desk: &mut Desk, all: u8, round: bool) {
    let mut who = [Who {
        from: 0,
        late: 0,
        used: 0,
    }; OSCS];
    let copies = s.common.osc[each(all).next().unwrap_or(0)].copies;
    for o in each(all) {
        debug_assert_eq!(s.common.osc[o].copies, copies);
        let from = pushers(s, o);
        who[o] = Who {
            from,
            late: if round {
                from & all & !((1 << o) - 1)
            } else {
                0
            },
            used: sums(&s.common.osc[o], from),
        };
    }
    for g in 0..groups(s.seats.len(), copies) {
        let mut members: [Option<(Group<'_>, Shared)>; OSCS] = [None, None, None];
        for o in each(all) {
            let group = take::<E>(s, o, g, round, &mut desk.out[o][g]);
            let shared = share::<E>(s, desk, o, g, who[o].from);
            let outside = if round {
                who[o].from & !all
            } else {
                who[o].from
            };
            feed(s, desk, o, outside, &group);
            members[o] = Some((group, shared));
        }
        let mut from = s.start;
        while from < s.n {
            let to = if round { from + 1 } else { s.n };
            for o in each(all) {
                if let Some((group, shared)) = &mut members[o] {
                    run::<E>(s, desk, group, shared, (o, g), who[o], Stretch { from, to });
                }
            }
            from = to;
        }
        for o in each(all) {
            if let Some((group, _)) = &members[o] {
                leave(s, o, g, round, group, &desk.out[o][g]);
            }
        }
    }
}

/// Add up the copies of an oscillator, for each note.
#[inline(always)]
fn mix<E: Eight>(s: &mut Stage<'_>, desk: &mut Desk, o: usize) {
    let (notes, copies) = (s.seats.len(), copies_of(s.common, o));
    let sides = 1 + usize::from(s.common.wide);
    let (first, last) = (s.start / 8, s.n / 8);
    const ALIKE: [[[f32; C]; 2]; 2] = [[[1.0; C]; 2]; 2];
    let common = if o < OSCS {
        &s.common.osc[o].loud
    } else {
        &ALIKE
    };
    let mut loud = [common; TOGETHER];
    for (loud, seat) in loud.iter_mut().zip(s.seats) {
        if let Some(own) = &s.notes[*seat as usize].parts[o].each {
            *loud = own;
        }
    }
    let mixed = &mut desk.mixed[o];
    for g in 0..groups(notes, copies) {
        let made = &mut desk.out[o][g];
        made[2 + first * 8..2 + s.start].fill(Row::NONE);
        let count = (notes * copies - g * GROUP).min(GROUP);
        for k in first..last {
            let each = eight_of::<E>(made, k);
            for (l, x) in each.into_iter().enumerate().take(count) {
                let strand = g * GROUP + l;
                let (note, copy) = (strand % notes, strand / notes);
                for side in 0..sides {
                    let loud = loud[note];
                    let (from, to) = (loud[0][side][copy], loud[1][side][copy]);
                    let line = &mut mixed[note][side];
                    let x = x * Slope::<E>::new(from, to, s.start, s.n).at(k);
                    let sum = if copy == 0 { x } else { line.get::<E>(k) + x };
                    line.set(k, sum);
                }
            }
        }
    }
    if o == NOISE && sides == 2 && s.common.hiss_width > 0.0 {
        // The right is another noise, or partly.
        let made = &mut desk.out[o][1];
        made[2 + first * 8..2 + s.start].fill(Row::NONE);
        for k in first..last {
            let each = eight_of::<E>(made, k);
            for (note, x) in each.into_iter().enumerate().take(notes) {
                mixed[note][1].set(k, x);
            }
        }
    }
}

/// The `k`th eight samples of a group, a strand after another.
#[inline(always)]
fn eight_of<E: Eight>(made: &Made, k: usize) -> [E; 8] {
    let rows: &[Row; 8] = made[2 + 8 * k..10 + 8 * k].try_into().expect("eight");
    let [a, b, c, d, e, f, g, h] = rows;
    E::turned([
        a.get(),
        b.get(),
        c.get(),
        d.get(),
        e.get(),
        f.get(),
        g.get(),
        h.get(),
    ])
}
