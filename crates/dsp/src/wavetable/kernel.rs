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

mod desk;

pub use desk::*;

use super::params::{Module, COPIES as C, OSCS};
use super::quick::{bent_rows, Push, Wire, LFO, NOBODY, QUICK};
use super::rows::{as_phase, turns, Bits, Row, Rows, Slope, Stretch, Way, GROUP, LONGEST, WHOLE};
use super::{bent, harmonics, noise, pluck, stack, table};
pub use crate::fm::plan::has;
use crate::fm::plan::{each, Step};
use crate::parts::wide::{exp2, Eight, EightWhole};

/// Work out every oscillator of the notes in `seats`, and add up its copies.
#[inline(always)]
pub fn work<E: Eight>(s: &mut Stage<'_>, desk: &mut Desk) {
    let common = s.common;
    desk.there = [0; QUICK - OSCS];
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

/// What pushes an oscillator in this tick: a bit for each of the wires that go
/// to it, who is at the other end of those, who of them is not there yet for the
/// same sample, and which sums it all goes into.
#[derive(Clone, Copy, Default)]
struct Who {
    wires: u64,
    from: u16,
    late: u8,
    used: u16,
}

impl Who {
    fn new(s: &Stage<'_>, o: usize) -> Self {
        let mut out = Self::default();
        for (k, wire) in s.common.wires.to(o).iter().enumerate() {
            let still = |k: &u8| s.notes[*k as usize].far.of(wire.id) == [0.0; 2];
            if s.seats.iter().all(still) {
                continue;
            }
            out.wires |= 1 << k;
            for by in [wire.from, wire.and] {
                if by != NOBODY {
                    out.from |= 1 << by;
                }
            }
            out.used |= match wire.what {
                Push::Turns => pushed::TURNS,
                Push::Frequency => pushed::FASTER,
                Push::Pitch => pushed::PITCH | pushed::FASTER,
                Push::Times | Push::Ring => pushed::GAIN,
                Push::Own(k) => pushed::own(k.into()),
                _ => 0,
            };
        }
        out
    }

    /// The wires there are, and which of those that go to the same place each is.
    #[inline(always)]
    fn each<'w>(&self, wires: &'w [Wire]) -> impl Iterator<Item = (usize, &'w Wire)> {
        let there = self.wires;
        let all = wires.iter().enumerate();
        all.filter(move |(k, _)| there >> k & 1 == 1)
    }
}

/// Those of a set of all that push, one after another.
fn members(set: u16) -> impl Iterator<Item = usize> {
    (0..QUICK).filter(move |by| set >> by & 1 == 1)
}

/// After how many groups the notes fall in one as they did in an earlier one:
/// when so many strands have gone by that eight and the number of notes both go
/// into them.
#[inline(always)]
fn period(notes: usize) -> usize {
    notes / gcd(notes, GROUP)
}

/// What the notes of an oscillator have in common with their copies, for group
/// `g`, if that is not there from an earlier one.
#[inline(always)]
fn share<E: Eight>(s: &Stage<'_>, desk: &mut Desk, o: usize, g: usize, who: &Who) {
    let notes = s.seats.len();
    if g >= period(notes) {
        return;
    }
    let to = &mut desk.shared[o][g];
    let (note, _) = seats(g, notes, s.common.osc[o].copies);
    let part = |l: usize| &s.notes[s.seats[note[l]] as usize].parts[o];
    to.fan = Row(std::array::from_fn(|l| part(l).fan));
    let count = super::params::moving_of(s.common.osc[o].module).len();
    for (k, x) in to.x[..count].iter_mut().enumerate() {
        let [a, b] = [0, 1].map(|end| Row(std::array::from_fn(|l| part(l).x[end][k])));
        *x = Way::new(a.get::<E>(), b.get::<E>(), s.start, s.n);
    }
    let far = |l: usize| &s.notes[s.seats[note[l]] as usize].far.0;
    for (k, wire) in who.each(s.common.wires.to(o)) {
        let id = usize::from(wire.id);
        let [a, b] = [0, 1].map(|end| Row(std::array::from_fn(|l| far(l)[end][id])));
        to.far[k] = Way::new(a.get::<E>(), b.get::<E>(), s.start, s.n);
    }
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
fn feed<E: Eight>(
    s: &Stage<'_>,
    desk: &mut Desk,
    (o, g): (usize, usize),
    from: u16,
    group: &Group<'_>,
) {
    let notes = s.seats.len();
    for by in members(from) {
        if by >= OSCS {
            lay::<E>(s, desk, by, g % period(notes), group);
            continue;
        }
        let copies = s.common.osc[by].copies;
        if alike(s.common.osc[o].copies, copies) {
            continue;
        }
        let from = &desk.out[by];
        let at: [(usize, usize); GROUP] = std::array::from_fn(|l| {
            let strand = group.copy[l] % copies * notes + group.note[l];
            (strand / GROUP, strand % GROUP)
        });
        let to = &mut desk.fed[o][by];
        for (t, row) in to.iter_mut().enumerate().take(2 + s.n).skip(2 + s.start) {
            *row = Row(at.map(|(g, l)| from[g][t].0[l]));
        }
    }
}

/// Something without copies, in the order that `group` has its notes in, unless
/// it is there already: `slot` is which of those orders that is.
#[inline(always)]
fn lay<E: Eight>(s: &Stage<'_>, desk: &mut Desk, by: usize, slot: usize, group: &Group<'_>) {
    let there = &mut desk.there[by - OSCS];
    if *there >> slot & 1 == 1 {
        return;
    }
    *there |= 1 << slot;
    let to = &mut desk.laid[by - OSCS][slot];
    if by < MAKERS {
        let from = &desk.out[by][0];
        for (row, from) in to[2 + s.start..2 + s.n].iter_mut().zip(&from[2 + s.start..]) {
            *row = Row(group.note.map(|l| from.0[l]));
        }
        return;
    }
    let line = |l: usize| match by {
        by if by >= LFO => &desk.waves[by - LFO][group.note[l]],
        _ => &s.notes[s.seats[group.note[l]] as usize].behind[by - FILTER],
    };
    for k in s.start / 8..s.n / 8 {
        let lines: [E; 8] = std::array::from_fn(|l| line(l).get(k));
        for (row, x) in to[2 + 8 * k..][..8].iter_mut().zip(E::turned(lines)) {
            row.set(x);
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

/// The samples of those that push, as an oscillator's strands want them.
#[derive(Clone, Copy)]
struct From<'d> {
    out: &'d [[Made; C]; MAKERS],
    fed: &'d [Made; OSCS],
    laid: &'d [[Made; GROUP]; QUICK - OSCS],
    /// Who of the oscillators has as many copies, which group this is, and in
    /// which order that has its notes.
    alike: u8,
    g: usize,
    slot: usize,
    late: u8,
}

impl<'d> From<'d> {
    /// The rows of `by`, and whether they are a sample late.
    #[inline(always)]
    fn rows(&self, by: u8) -> (&'d Made, bool) {
        let by = usize::from(by);
        match by {
            by if by >= OSCS => (&self.laid[by - OSCS][self.slot], false),
            by if has(self.alike, by) => (&self.out[by][self.g], has(self.late, by)),
            _ => (&self.fed[by], false),
        }
    }

    /// What is at the other end of `wire`, bent and multiplied and as late as it
    /// is.
    #[inline(always)]
    fn make<E: Eight>(&self, wire: &Wire, r: Stretch, to: &mut Rows) {
        self.read::<E, false>(wire.from, wire.bend, r, to);
        if wire.and != NOBODY {
            self.read::<E, true>(wire.and, 1.0, r, to);
        }
    }

    #[inline(always)]
    fn read<E: Eight, const TIMES: bool>(&self, by: u8, bend: f32, r: Stretch, to: &mut Rows) {
        let (rows, late) = self.rows(by);
        for t in r.from..r.to {
            let mut x = match late {
                false => rows[t + 2].get::<E>(),
                true => (rows[t + 1].get::<E>() + rows[t].get()) * E::all(0.5),
            };
            if bend != 1.0 {
                x = bent_rows(x, bend);
            }
            if TIMES {
                x = x * to[t].get();
            }
            to[t].set(x);
        }
    }
}

/// Add up what pushes `o` over the samples in `r`, `step` being how fast it goes.
#[inline(always)]
fn push<E: Eight>(
    wires: &[Wire],
    who: &Who,
    from: From<'_>,
    to: &mut Pushes,
    shared: &Shared,
    step: &Way,
    r: Stretch,
) {
    let none = Row::NONE;
    for (bit, rows, rest) in [
        (pushed::TURNS, &mut to.turns, none),
        (pushed::FASTER, &mut to.faster, none),
        (pushed::PITCH, &mut to.pitch, none),
        (pushed::GAIN, &mut to.gain, Row::ONES),
    ] {
        if who.used & bit != 0 {
            rows[r.from..r.to].fill(rest);
        }
    }
    for (k, rows) in to.own.iter_mut().enumerate() {
        if who.used & pushed::own(k) != 0 {
            rows[r.from..r.to].fill(none);
        }
    }
    let one = E::all(1.0);
    let tau = E::all(std::f32::consts::TAU);
    for (k, wire) in who.each(wires) {
        let far = &shared.far[k];
        let (rows, late) = from.rows(wire.from);
        let mut rows = &rows[2 + r.from..2 + r.to];
        if late || wire.and != NOBODY || wire.bend != 1.0 {
            from.make::<E>(wire, r, &mut to.made);
            rows = &to.made[r.from..r.to];
        }
        // Each a loop of its own, since which it is is the same for all of them.
        match wire.what {
            Push::Turns => sum::<E>(&mut to.turns, r, rows, far),
            Push::Pitch => sum::<E>(&mut to.pitch, r, rows, far),
            Push::Own(k) => sum::<E>(&mut to.own[usize::from(k)], r, rows, far),
            Push::Frequency => {
                for (t, x) in (r.from..r.to).zip(rows) {
                    let faster = tau * step.at::<E>(t);
                    add(&mut to.faster[t], far.at::<E>(t) * x.get() * faster);
                }
            }
            Push::Times => {
                for (t, x) in (r.from..r.to).zip(rows) {
                    times(&mut to.gain[t], one + far.at::<E>(t) * x.get());
                }
            }
            Push::Ring => {
                for (t, x) in (r.from..r.to).zip(rows) {
                    let a = far.at::<E>(t);
                    times(&mut to.gain[t], (one - a.abs()) + a * x.get());
                }
            }
            _ => {}
        }
    }
    if who.used & pushed::PITCH != 0 {
        for t in r.from..r.to {
            let up = exp2(to.pitch[t].get::<E>().within(-12.0, 12.0)) - one;
            add(&mut to.faster[t], up * step.at::<E>(t));
        }
    }
}

/// Add `rows` to those in `r`, each as many times as `far` says there.
#[inline(always)]
fn sum<E: Eight>(to: &mut Rows, r: Stretch, rows: &[Row], far: &Way) {
    for ((t, x), to) in (r.from..r.to).zip(rows).zip(&mut to[r.from..r.to]) {
        add(to, far.at::<E>(t) * x.get());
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

/// What there is to find out once a tick, before the first sample of it.
#[inline(always)]
fn get_ready<E: Eight>(
    osc: &Osc,
    group: &mut Group<'_>,
    shared: &Shared,
    levels: &mut harmonics::Levels,
    used: u16,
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
    (o, g): (usize, usize),
    who: &Who,
    r: Stretch,
) {
    let osc = &s.common.osc[o];
    let used = who.used;
    let slot = g % period(s.seats.len());
    let shared = &desk.shared[o][slot];
    if used != 0 {
        let from = From {
            out: &desk.out,
            fed: &desk.fed[o],
            laid: &desk.laid,
            alike: (0..OSCS)
                .filter(|by| alike(osc.copies, s.common.osc[*by].copies))
                .fold(0, |all, by| all | 1 << by),
            g,
            slot,
            late: who.late,
        };
        let wires = s.common.wires.to(o);
        push::<E>(wires, who, from, &mut desk.push, shared, &group.step, r);
    }
    let long = long_of(osc.module);
    let phases = &mut desk.phases;
    match (used & pushed::TURNS != 0, used & pushed::FASTER != 0) {
        (false, false) => go::<E, false, false>(group, &desk.push, long, r, phases),
        (true, false) => go::<E, true, false>(group, &desk.push, long, r, phases),
        (false, true) => go::<E, false, true>(group, &desk.push, long, r, phases),
        (true, true) => go::<E, true, true>(group, &desk.push, long, r, phases),
    }
    if used & (pushed::TURNS | pushed::FASTER) != 0 {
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
    let mut who = [Who::default(); OSCS];
    let copies = s.common.osc[each(all).next().unwrap_or(0)].copies;
    for o in each(all) {
        debug_assert_eq!(s.common.osc[o].copies, copies);
        who[o] = Who::new(s, o);
        if round {
            who[o].late = who[o].from as u8 & all & !((1 << o) - 1);
        }
    }
    for g in 0..groups(s.seats.len(), copies) {
        let mut members: [Option<Group<'_>>; OSCS] = [None, None, None];
        for o in each(all) {
            let group = take::<E>(s, o, g, round, &mut desk.out[o][g]);
            share::<E>(s, desk, o, g, &who[o]);
            let inside = if round { u16::from(all) } else { 0 };
            feed::<E>(s, desk, (o, g), who[o].from & !inside, &group);
            members[o] = Some(group);
        }
        let mut from = s.start;
        while from < s.n {
            let to = if round { from + 1 } else { s.n };
            for o in each(all) {
                if let Some(group) = &mut members[o] {
                    run::<E>(s, desk, group, (o, g), &who[o], Stretch { from, to });
                }
            }
            from = to;
        }
        for o in each(all) {
            if let Some(group) = &members[o] {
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
