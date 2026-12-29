//! **The oscillators, a tick at a time**: where most of the time goes.
//!
//! Every copy of every note is a *strand*, and eight strands are worked out
//! side by side. What a strand is over a tick goes in straight lines
//! ([`Way`]): its pitch, the knobs of its module, how far each of the others
//! pushes it. The work is done in passes, each over all the samples there are
//! to do: the pushes are added up ([`push`]), the phases go round ([`go`]), and
//! the module turns phases into sound. An oscillator that waits for nobody is
//! done for the whole tick at once ([`run`]). Those in a loop, feedback included,
//! go through the same passes for one sample at a time, all of them for the first
//! sample and then for the next ([`circle`]): that is dearer, so whatever does not
//! go round in the loop is done for the whole tick here too.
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

use super::params::{Module, COPIES as C, OSCS, X};
use super::quick::{bent_rows, Push, Wire, LFO, NOBODY, QUICK};
use super::rows::{as_phase, turns, Bits, Row, Rows, Slope, Stretch, Way, GROUP, LONGEST, WHOLE};
use super::table::Reader;
use super::{alone, bent, cloud, edges, harmonics, noise, pluck, stack, table};
pub use crate::fm::plan::has;
use crate::fm::plan::{each, Step};
use crate::parts::wide::{apart, exp2, Eight, EightWhole};

/// Work out every oscillator of the notes in `seats`, and add up its copies.
#[inline(always)]
pub fn work<E: Eight>(s: &mut Stage<'_>, desk: &mut Desk) {
    let common = s.common;
    desk.there = [0; QUICK - OSCS];
    desk.tells = 0;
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
    // The oscillators have been, each as soon as it was there.
    for o in OSCS..MAKERS {
        if mixes(s, o) {
            mix::<E>(s, desk, o, 0);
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

/// Whether oscillator `o` is wanted in this tick as a note's own sum.
fn mixes(s: &Stage<'_>, o: usize) -> bool {
    has(s.common.heard | s.common.leads, o) && wanted(s, o)
}

/// How many groups there are of an oscillator with this many copies.
fn groups(notes: usize, copies: usize) -> usize {
    (notes * copies).div_ceil(GROUP)
}

/// The strands of group `g`: which note, and which copy. There may be more in
/// the last than there are copies; nobody listens to those.
#[inline(always)]
fn seats(g: usize, notes: usize, copies: usize) -> ([usize; GROUP], [usize; GROUP]) {
    let (mut note, mut copy) = ([0; GROUP], [0; GROUP]);
    let (mut n, mut c) = (g * GROUP % notes, g * GROUP / notes);
    for (note, copy) in note.iter_mut().zip(&mut copy) {
        (*note, *copy) = (n, c.min(copies - 1));
        n += 1;
        if n == notes {
            (n, c) = (0, c + 1);
        }
    }
    (note, copy)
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
    /// Those of the wires that come from the loop it is in, if it is in one, and
    /// the sums that they go into.
    inside: u64,
    round: u16,
    /// Who of the oscillators has as many copies.
    alike: u8,
}

impl Who {
    /// For oscillator `o`, in a loop with `all`; with nobody if it is in none.
    fn new(s: &Stage<'_>, o: usize, all: u8) -> Self {
        let mut out = Self::default();
        for (k, wire) in s.common.wires.to(o).iter().enumerate() {
            let still = |k: &u8| s.notes[*k as usize].far.of(wire.id) == [0.0; 2];
            if s.seats.iter().all(still) {
                continue;
            }
            let used = match wire.what {
                Push::Turns => pushed::TURNS,
                Push::Frequency => pushed::FASTER,
                Push::Pitch => pushed::PITCH | pushed::FASTER,
                Push::Times | Push::Ring => pushed::GAIN,
                Push::Own(k) => pushed::own(k.into()),
                _ => 0,
            };
            out.wires |= 1 << k;
            out.used |= used;
            for by in [wire.from, wire.and] {
                if by != NOBODY {
                    out.from |= 1 << by;
                }
                if by != NOBODY && u16::from(all) >> by & 1 == 1 {
                    out.inside |= 1 << k;
                    out.round |= used;
                }
            }
        }
        let copies = |o: usize| s.common.osc[o].copies;
        for by in (0..OSCS).filter(|by| alike(copies(o), copies(*by))) {
            out.alike |= 1 << by;
        }
        // Those that are worked out after it are there from the sample before.
        out.late = out.from as u8 & all & !((1 << o) - 1);
        out
    }

    /// The wires there are, and which of those that go to the same place each is.
    #[inline(always)]
    fn each<'w>(&self, wires: &'w [Wire]) -> impl Iterator<Item = (usize, &'w Wire)> {
        among(wires, self.wires)
    }
}

/// Those of `wires` that there is a bit for.
#[inline(always)]
pub fn among(wires: &[Wire], bits: u64) -> impl Iterator<Item = (usize, &Wire)> {
    let all = wires.iter().enumerate();
    all.filter(move |(k, _)| bits >> k & 1 == 1)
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
    PERIODS[notes % PERIODS.len()]
}

/// That for up to eight notes.
const PERIODS: [usize; TOGETHER + 1] = {
    let mut all = [1; TOGETHER + 1];
    let mut notes = 1;
    while notes <= TOGETHER {
        all[notes] = notes / gcd(notes, GROUP);
        notes += 1;
    }
    all
};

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
    let notes = of_each(s, &note);
    let count = super::params::moving_of(s.common.osc[o].module).len();
    // Loops, and not something for every element: see `parts::wide`.
    let mut x = [[Row::NONE; 2]; X];
    for (l, note) in notes.iter().enumerate() {
        let part = &note.parts[o];
        to.fan.0[l] = part.fan;
        for (k, x) in x[..count].iter_mut().enumerate() {
            (x[0].0[l], x[1].0[l]) = (part.x[0][k], part.x[1][k]);
        }
    }
    for (x, to) in x[..count].iter().zip(&mut to.x) {
        *to = Way::new(x[0].get::<E>(), x[1].get::<E>(), s.start, s.n);
    }
    for (k, wire) in who.each(s.common.wires.to(o)) {
        let id = usize::from(wire.id);
        let mut far = [Row::NONE; 2];
        for (l, note) in notes.iter().enumerate() {
            (far[0].0[l], far[1].0[l]) = (note.far.0[0][id], note.far.0[1][id]);
        }
        to.far[k] = Way::new(far[0].get::<E>(), far[1].get::<E>(), s.start, s.n);
    }
}

/// The notes that those numbers are in the stage's seats.
#[inline(always)]
fn of_each<'l>(s: &'l Stage<'_>, note: &[usize; GROUP]) -> [&'l Notes; GROUP] {
    let mut all = [&s.notes[0]; GROUP];
    for (to, note) in all.iter_mut().zip(note) {
        *to = &s.notes[s.seats[*note] as usize];
    }
    all
}

const fn gcd(a: usize, b: usize) -> usize {
    match b {
        0 => a,
        _ => gcd(b, a % b),
    }
}

/// How many of its words a module keeps from one tick to the next.
fn keeps_of(m: Module) -> usize {
    match m {
        Module::Table | Module::Analog => table::KEEPS,
        Module::Bent => bent::KEEPS,
        Module::Stack => stack::KEEPS,
        Module::Harmonics => harmonics::KEEPS,
        Module::Noise => noise::KEEPS,
        Module::Pluck => pluck::KEEPS,
        Module::Cloud => cloud::KEEPS,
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
    let kept = keeps_of(osc.module);
    let mut keeps = [Bits::default(); KEEPS];
    let (mut phase, mut was, mut known) = (Bits::default(), Bits::default(), Row::NONE);
    let (mut apart, mut shift, mut lately) = (Row::NONE, Row::NONE, Row::NONE);
    let (mut a, mut b, mut off) = (Row::NONE, Row::NONE, Row::NONE);
    let mut ready = [None; GROUP];
    // One loop over the eight, and not something for every number of theirs: see
    // `parts::wide`.
    for (l, notes) in of_each(s, &note).into_iter().enumerate() {
        let (part, c) = (&notes.parts[o], copy[l]);
        let strands = &s.strands[s.seats[note[l]] as usize][o];
        apart.0[l] = part.apart.as_ref().unwrap_or(&osc.apart)[c];
        (a.0[l], b.0[l]) = (part.step[0], part.step[1]);
        (shift.0[l], lately.0[l], off.0[l]) = (part.shift, part.fastest, osc.off[c]);
        (phase.0[l], was.0[l], known.0[l]) = (strands.phase[c], strands.was[c], strands.known[c]);
        for (to, from) in keeps[..kept].iter_mut().zip(&strands.keeps) {
            to.0[l] = from[c];
        }
        if round {
            made[s.start].0[l] = strands.last[1][c];
            made[s.start + 1].0[l] = strands.last[0][c];
        }
        ready[l] = part.made.as_ref();
    }
    let apart = apart.get::<E>();
    let (a, b) = (a.get::<E>() * apart, b.get::<E>() * apart);
    let more = (b - a) * E::all(1.0 / (s.n - s.start) as f32);
    let long = E::all(long_of(osc.module));
    let (mut first, mut on) = (Row::NONE, Row::NONE);
    first.set((a + shift.get() + more) * long);
    on.set(more * long);
    let mut fastest = Row::NONE;
    fastest.set(a.most(b).most(lately.get()));
    Group {
        note,
        copy,
        phase,
        inc: Bits(first.0.map(turns)),
        more: Bits(on.0.map(turns)),
        step: Way::new(a, b, s.start, s.n),
        off,
        keeps,
        fastest,
        was,
        known,
        ready: table::Ready::new(osc.module, s.banks[o], ready),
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
        (to.was[c], to.known[c]) = (group.was.0[l], 1.0);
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
        let at = fed_by(group, notes, copies);
        let to = &mut desk.fed[o][by];
        for (t, row) in to.iter_mut().enumerate().take(2 + s.n).skip(2 + s.start) {
            *row = Row(at.map(|(g, l)| from[g][t].0[l]));
        }
    }
}

/// Which group and which strand of an oscillator with fewer `copies` pushes each strand
/// of a group.
#[inline(always)]
fn fed_by(group: &Group<'_>, notes: usize, copies: usize) -> [(usize, usize); GROUP] {
    std::array::from_fn(|l| {
        let strand = group.copy[l] % copies * notes + group.note[l];
        (strand / GROUP, strand % GROUP)
    })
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

/// Nothing pushed yet over the samples in `r`, for the sums that are used.
#[inline(always)]
fn clear(used: u16, to: &mut Pushes, r: Stretch) {
    let none = Row::NONE;
    for (bit, rows, rest) in [
        (pushed::TURNS, &mut to.turns, none),
        (pushed::FASTER, &mut to.faster, none),
        (pushed::PITCH, &mut to.pitch, none),
        (pushed::GAIN, &mut to.gain, Row::ONES),
    ] {
        if used & bit != 0 {
            rows[r.from..r.to].fill(rest);
        }
    }
    for (k, rows) in to.own.iter_mut().enumerate() {
        if used & pushed::own(k) != 0 {
            rows[r.from..r.to].fill(none);
        }
    }
}

/// Add what comes by `wires` over the samples in `r`, `step` being how fast the
/// oscillator goes.
#[inline(always)]
fn push<'w, E: Eight>(
    wires: impl Iterator<Item = (usize, &'w Wire)>,
    from: From<'_>,
    to: &mut Pushes,
    shared: &Shared,
    step: &Way,
    r: Stretch,
) {
    let one = E::all(1.0);
    let tau = E::all(std::f32::consts::TAU);
    for (k, wire) in wires {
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
}

/// How much faster all the octaves that were added up have it go.
#[inline(always)]
fn raise<E: Eight>(to: &mut Pushes, step: &Way, r: Stretch) {
    for t in r.from..r.to {
        let up = exp2(to.pitch[t].get::<E>().within(-12.0, 12.0)) - E::all(1.0);
        add(&mut to.faster[t], up * step.at::<E>(t));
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
    let (mut was, mut known) = (group.was.get::<E>(), group.known.get::<E>());
    let mut most = E::all(0.0);
    for phase in &phases[r.from..r.to] {
        let phase = phase.get::<E>();
        most = most.most((phase - was).real().abs() * known);
        (was, known) = (phase, E::all(1.0));
    }
    let most = most * E::all(1.0 / (WHOLE * long));
    group.fastest.set(group.fastest.get::<E>().most(most));
}

/// What there is to find out once a tick, before the first sample of it.
#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn get_ready<E: Eight>(
    osc: &Osc,
    group: &mut Group<'_>,
    shared: &Shared,
    levels: &mut harmonics::Levels,
    grains: &mut cloud::Grains,
    used: u16,
    start: usize,
    n: usize,
) {
    match osc.module {
        Module::Table | Module::Analog => table::ready::<E>(osc, group, shared, used, start, n),
        Module::Harmonics => harmonics::ready::<E>(group, shared, levels, start, n),
        Module::Cloud => cloud::ready::<E>(osc, group, shared, grains, start, n),
        _ => {}
    }
}

/// Those that push group `g` of oscillator `o`.
macro_rules! from {
    ($s:expr, $desk:expr, $o:expr, $g:expr, $who:expr) => {
        From {
            out: &$desk.out,
            fed: &$desk.fed[$o],
            laid: &$desk.laid,
            alike: $who.alike,
            g: $g,
            slot: $g % period($s.seats.len()),
            late: $who.late,
        }
    };
}

/// Where the samples in `r` of a group are, once all that pushes it is added up.
#[inline(always)]
fn placed<E: Eight>(
    group: &mut Group<'_>,
    push: &Pushes,
    used: u16,
    long: f32,
    r: Stretch,
    phases: &mut [Bits; LONGEST],
) {
    match (used & pushed::TURNS != 0, used & pushed::FASTER != 0) {
        (false, false) => go::<E, false, false>(group, push, long, r, phases),
        (true, false) => go::<E, true, false>(group, push, long, r, phases),
        (false, true) => go::<E, false, true>(group, push, long, r, phases),
        (true, true) => go::<E, true, true>(group, push, long, r, phases),
    }
}

/// What the module makes of the phases there are.
#[inline(always)]
fn make<E: Eight>(job: &mut Job<'_, '_>) {
    match job.osc.module {
        Module::Table | Module::Analog => table::make::<E>(job),
        Module::Stack => {
            use stack::make;
            apart!(E, make(job: &mut Job<'_, '_>))
        }
        Module::Bent => {
            use bent::make;
            apart!(E, make(job: &mut Job<'_, '_>))
        }
        Module::Harmonics => {
            use harmonics::make;
            apart!(E, make(job: &mut Job<'_, '_>))
        }
        Module::Noise => {
            use noise::make;
            apart!(E, make(job: &mut Job<'_, '_>))
        }
        Module::Pluck => {
            use pluck::make;
            apart!(E, make(job: &mut Job<'_, '_>))
        }
        Module::Cloud => {
            use cloud::make;
            apart!(E, make(job: &mut Job<'_, '_>))
        }
    }
}

/// A group of an oscillator that is in no loop, over the whole tick: what pushes
/// it, where that puts it, what its module makes of it, and how loud. If it is by
/// itself ([`alone`]) that is added up for its notes already, and nowhere else.
#[inline(always)]
fn run<E: Eight>(
    s: &mut Stage<'_>,
    desk: &mut Desk,
    group: &mut Group<'_>,
    (o, g): (usize, usize),
    who: &Who,
    by_itself: bool,
) -> bool {
    let osc = &s.common.osc[o];
    let used = who.used;
    let shared = &desk.shared[o][g % period(s.seats.len())];
    let r = Stretch { from: s.start, to: s.n };
    if used == 0 {
        // Nothing that is to come makes a difference to it.
        get_ready::<E>(osc, group, shared, &mut desk.levels[o], &mut desk.grains[o], used, r.from, r.to);
    }
    if by_itself {
        let count = (s.seats.len() * osc.copies - g * GROUP).min(GROUP);
        let sides = 1 + usize::from(s.common.wide);
        let (loud, mixed) = (loud_of(s, o), &mut desk.mixed[o]);
        if alone::run::<E>(osc, group, shared, count, (r.from, r.to), &loud, sides, mixed) {
            return true;
        }
    }
    let wires = s.common.wires.to(o);
    // Those that say where they jump push by themselves.
    let told = edges::told(osc, wires, who.wires, desk.tells);
    for (slot, (_, wire)) in among(wires, told).enumerate() {
        let by = usize::from(wire.from);
        if !has(who.alike, by) {
            let at = fed_by(group, s.seats.len(), s.common.osc[by].copies);
            edges::lay(&desk.edges[by], &at, r, &mut desk.laid_edges[slot]);
        }
    }
    let mut tellers: edges::Tellers<'_> = [None; OSCS];
    for (slot, (k, wire)) in among(wires, told).enumerate() {
        let by = usize::from(wire.from);
        let from = match has(who.alike, by) {
            true => &desk.edges[by][g],
            false => &desk.laid_edges[slot],
        };
        tellers[slot] = Some((from, &shared.far[k]));
    }
    let to = &mut desk.push[o];
    if used != 0 {
        clear(used, to, r);
        let others = among(wires, who.wires & !told);
        push::<E>(others, from!(s, desk, o, g, who), to, shared, &group.step, r);
        edges::push::<E>(&tellers, r, &mut to.turns);
    }
    if used & pushed::PITCH != 0 {
        raise::<E>(to, &group.step, r);
    }
    let long = long_of(osc.module);
    placed::<E>(group, to, used, long, r, &mut desk.phases);
    let faster = used & pushed::FASTER != 0;
    if told != 0 {
        edges::hurry::<E>(&tellers, group, to, faster, r, &mut desk.bench.speed);
    } else if faster || used & pushed::TURNS != 0 {
        hurry::<E>(group, long, r, &desk.phases);
    }
    if used != 0 {
        get_ready::<E>(osc, group, shared, &mut desk.levels[o], &mut desk.grains[o], used, r.from, r.to);
    }
    make::<E>(&mut Job {
        osc,
        g: group,
        shared,
        push: to,
        used,
        phases: &desk.phases,
        bench: &mut desk.bench,
        out: &mut desk.out[o][g],
        levels: &desk.levels[o],
        grains: &desk.grains[o],
        lines: s.lines,
        r,
    });
    group.was = desk.phases[r.to - 1];
    group.known = Row::ONES;
    let tells = used == 0 && edges::wanted(&s.common.wires, &s.common.osc, o);
    if told != 0 || tells {
        let wave = Reader::new(osc, &group.ready, shared, &desk.push[o], used);
        let (phases, out) = (&desk.phases, &mut desk.out[o][g]);
        if let Some(wave) = wave.filter(|_| told != 0) {
            edges::mend::<E>(&tellers, &wave, phases, &desk.bench.speed, r, out);
        }
        if let Some(wave) = wave.filter(|_| tells) {
            let jumps = edges::tell::<E>(&wave, group, phases, out, r, &mut desk.edges[o][g]);
            desk.tells |= u8::from(jumps) << o;
        }
    }
    if used & pushed::GAIN != 0 {
        for t in r.from..r.to {
            louder::<E>(&desk.push[o], &mut desk.out[o][g], t);
        }
    }
    false
}

/// Make sample `t` as loud as it is pushed to be.
#[inline(always)]
fn louder<E: Eight>(push: &Pushes, out: &mut Made, t: usize) {
    times(&mut out[t + 2], push.gain[t].get::<E>().within(-4.0, 4.0));
}

/// A group of each of those that push one another in a ring, or themselves: a
/// sample of each at a time, over the whole tick. What does not go round in the
/// loop is found out for all of it beforehand.
#[inline(always)]
fn circle<E: Eight>(
    s: &mut Stage<'_>,
    desk: &mut Desk,
    all: u8,
    g: usize,
    who: &[Who; OSCS],
    members: &mut [Option<Group<'_>>; OSCS],
) {
    let whole = Stretch { from: s.start, to: s.n };
    let slot = g % period(s.seats.len());
    let osc = &s.common.osc;
    let mut plain = [false; OSCS];
    for o in each(all) {
        let Some(group) = &mut members[o] else {
            return;
        };
        let (who, shared, to) = (&who[o], &desk.shared[o][slot], &mut desk.push[o]);
        let wires = s.common.wires.to(o);
        clear(who.used, to, whole);
        let outside = among(wires, who.wires & !who.inside);
        push::<E>(outside, from!(s, desk, o, g, who), to, shared, &group.step, whole);
        if who.used & !who.round & pushed::PITCH != 0 {
            raise::<E>(to, &group.step, whole);
        }
        let (from, to) = (whole.from, whole.to);
        get_ready::<E>(&osc[o], group, shared, &mut desk.levels[o], &mut desk.grains[o], who.used, from, to);
        plain[o] = table::plain(&osc[o]);
    }
    for t in whole.from..whole.to {
        let r = Stretch { from: t, to: t + 1 };
        for o in each(all) {
            let Some(group) = &mut members[o] else {
                return;
            };
            let (who, shared, to) = (&who[o], &desk.shared[o][slot], &mut desk.push[o]);
            let inside = among(s.common.wires.to(o), who.inside);
            push::<E>(inside, from!(s, desk, o, g, who), to, shared, &group.step, r);
            if who.round & pushed::PITCH != 0 {
                raise::<E>(to, &group.step, r);
            }
            let long = long_of(osc[o].module);
            placed::<E>(group, to, who.used, long, r, &mut desk.phases);
            if who.used & (pushed::TURNS | pushed::FASTER) != 0 {
                hurry::<E>(group, long, r, &desk.phases);
            }
            let out = &mut desk.out[o][g];
            let phase = desk.phases[t];
            if plain[o] {
                let y = table::one::<E>(&osc[o], group, shared, to, who.used, t, phase.get::<E>());
                out[t + 2].set(y);
            } else {
                make::<E>(&mut Job {
                    osc: &osc[o],
                    g: group,
                    shared,
                    push: to,
                    used: who.used,
                    phases: &desk.phases,
                    bench: &mut desk.bench,
                    out,
                    levels: &desk.levels[o],
                    grains: &desk.grains[o],
                    lines: s.lines,
                    r,
                });
            }
            group.was = phase;
            group.known = Row::ONES;
            if who.used & pushed::GAIN != 0 {
                louder::<E>(&desk.push[o], &mut desk.out[o][g], t);
            }
        }
    }
}

/// The oscillators in `all`: one that is in no loop, or, if they go `round`,
/// those that push one another in a ring, or themselves. Those have as many
/// copies.
#[inline(always)]
fn some<E: Eight>(s: &mut Stage<'_>, desk: &mut Desk, all: u8, round: bool) {
    let mut who = [Who::default(); OSCS];
    let copies = s.common.osc[each(all).next().unwrap_or(0)].copies;
    for o in each(all) {
        debug_assert_eq!(s.common.osc[o].copies, copies);
        who[o] = Who::new(s, o, if round { all } else { 0 });
    }
    let who = &who;
    let first = each(all).next().unwrap_or(0);
    let mixed = !round && mixes(s, first);
    let by_itself = mixed && alone::is(s, first, who[first].used);
    for g in 0..groups(s.seats.len(), copies) {
        let mut members: [Option<Group<'_>>; OSCS] = [None, None, None];
        for o in each(all) {
            let group = take::<E>(s, o, g, round, &mut desk.out[o][g]);
            share::<E>(s, desk, o, g, &who[o]);
            let inside = if round { u16::from(all) } else { 0 };
            feed::<E>(s, desk, (o, g), who[o].from & !inside, &group);
            members[o] = Some(group);
        }
        let members = &mut members;
        if round {
            apart!(E, circle(
                s: &mut Stage<'_>,
                desk: &mut Desk,
                all: u8,
                g: usize,
                who: &[Who; OSCS],
                members: &mut [Option<Group<'_>>; OSCS],
            ));
        }
        for o in each(all) {
            if let Some(group) = &mut members[o] {
                let done = !round && run::<E>(s, desk, group, (o, g), &who[o], by_itself);
                leave(s, o, g, round, group, &desk.out[o][g]);
                if mixed && !done {
                    mix::<E>(s, desk, o, g);
                }
            }
        }
    }
    for o in each(all).filter(|o| round && mixes(s, *o)) {
        for g in 0..groups(s.seats.len(), copies) {
            mix::<E>(s, desk, o, g);
        }
    }
}

/// How loud each copy of every note is.
#[inline(always)]
fn loud_of<'l>(s: &'l Stage<'_>, o: usize) -> [&'l alone::Loud; TOGETHER] {
    const ALIKE: alone::Loud = [[[1.0; C]; 2]; 2];
    let mut loud = [if o < OSCS { &s.common.osc[o].loud } else { &ALIKE }; TOGETHER];
    for (loud, seat) in loud.iter_mut().zip(s.seats) {
        if let Some(own) = &s.notes[*seat as usize].parts[o].each {
            *loud = own;
        }
    }
    loud
}

/// Add the copies in group `g` of an oscillator to those before, for each note.
#[inline(always)]
fn mix<E: Eight>(s: &Stage<'_>, desk: &mut Desk, o: usize, g: usize) {
    let (notes, copies) = (s.seats.len(), copies_of(s.common, o));
    let sides = 1 + usize::from(s.common.wide);
    let (first, last) = (s.start / 8, s.n / 8);
    let loud = loud_of(s, o);
    let mixed = &mut desk.mixed[o];
    let made = &mut desk.out[o][g];
    made[2 + first * 8..2 + s.start].fill(Row::NONE);
    let count = (notes * copies - g * GROUP).min(GROUP);
    let mut slopes = [[Slope::<E>::new(0.0, 0.0, s.start, s.n); 2]; GROUP];
    for (l, slopes) in slopes.iter_mut().enumerate().take(count) {
        let strand = g * GROUP + l;
        for (side, slope) in slopes.iter_mut().enumerate().take(sides) {
            let [from, to] = [0, 1].map(|end| loud[strand % notes][end][side][strand / notes]);
            *slope = Slope::new(from, to, s.start, s.n);
        }
    }
    for k in first..last {
        let each = eight_of::<E>(made, k);
        for (l, x) in each.into_iter().enumerate().take(count) {
            let strand = g * GROUP + l;
            for (slope, line) in slopes[l].iter().zip(&mut mixed[strand % notes]).take(sides) {
                let x = x * slope.at(k);
                line.set(k, if strand < notes { x } else { line.get::<E>(k) + x });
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
