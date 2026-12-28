//! **Operators in a loop**, a sample at a time, for eight strands at once.
//!
//! What a loop costs is waiting: the next sample cannot be begun before this one
//! is finished, however many sums the machine can do meanwhile. So as much as
//! there is goes in at once: eight strands side by side, and every operator of
//! every loop that waits for nobody else, one after another within the sample.

use super::kernel::*;
use super::params::{OPS, UNISON};
use super::plan::{each, has, Plan};
use super::quick::{bent_rows, index_of, stronger, Bits, Push, EACH, FILTER, LFO, NOBODY, PUSHERS};
use crate::parts::bank::{Bank, Frames, Wander};
use crate::parts::wide::{exp2, sine, Eight, EightWhole};

/// An operator in a loop, for all the strands of a group.
#[derive(Clone, Copy, Debug)]
pub(super) struct Member {
    op: usize,
    mode: Mode,
    /// Whether it is a sine whose phase or frequency may be pushed: see [`over`].
    bends: bool,
    /// Whether anything pushes it from before the loop.
    pushed: bool,
    phase: [u32; GROUP],
    by: [u32; GROUP],
    level: [[f32; GROUP]; 2],
    place: [[f32; GROUP]; 2],
    last: [[f32; GROUP]; 2],
    /// How far it was pushed at the last sample.
    before: [f32; GROUP],
    /// Those in the loop that push it: which member, from how much, and how
    /// much further in a sample.
    from: [(usize, [f32; GROUP], [f32; GROUP], bool); OPS],
    count: usize,
    /// Which level of its table each strand reads, and the fastest it went.
    levels: [usize; GROUP],
    fastest: [f32; GROUP],
}

impl Default for Member {
    fn default() -> Self {
        const NONE: [f32; GROUP] = [0.0; GROUP];
        Self {
            op: 0,
            mode: Mode::Phase,
            bends: false,
            pushed: false,
            phase: [0; GROUP],
            by: [0; GROUP],
            level: [NONE; 2],
            place: [NONE; 2],
            last: [NONE; 2],
            before: NONE,
            from: [(0, NONE, NONE, false); OPS],
            count: 0,
            levels: [0; GROUP],
            fastest: [0.0; GROUP],
        }
    }
}

/// One number for each strand.
type Row = [f32; GROUP];
/// A straight line for each: where it is before the first sample, and how much
/// further it goes in each.
type Rows = [Row; 2];

/// Whose samples a wire brings: those of a member of the loop, one sample late, or
/// somebody's that are there already.
#[derive(Clone, Copy, Debug)]
enum From {
    Late(usize),
    Made(usize),
}

/// A wire to a member of a loop: see [`super::quick::Wire`].
#[derive(Clone, Copy, Debug)]
struct Wired {
    /// Which of the [`Kind`]s, or of the member's [`Cell`]s after those.
    what: usize,
    from: From,
    and: Option<From>,
    bend: f32,
    far: Rows,
}

/// What of a member can be pushed; the knobs in the matrix come after these.
const TURNS: usize = 0;
const PITCH: usize = 1;
const LEVEL: usize = 2;
const PLACE: usize = 3;
const DEPTH: usize = 4;
const KINDS: usize = 5;
/// Those kinds, and every knob.
const ALL: usize = KINDS + OPS;

/// A knob in the matrix that is pushed: whose, and where it is.
#[derive(Clone, Copy, Debug)]
struct Cell {
    by: From,
    of: u8,
    knob: Rows,
}

/// What pushes a member that is not in the matrix.
#[derive(Clone, Copy, Debug)]
struct Pushed {
    /// Those that are worked out as it goes.
    wires: [Wired; EACH],
    count: usize,
    cells: [Cell; OPS],
    moved: usize,
    /// By which wires, a bit each, each kind is pushed.
    by: [u32; ALL],
    /// The kinds there are any of, a bit each. Some have been worked out before the
    /// loop, and in which of the lines of [`Led::ahead`] they are; those `along` have
    /// to be worked out as it goes, since a member is one of those that push; and the
    /// others are what they were for the last member before this one that has any.
    there: u32,
    ahead: [(usize, usize); ALL],
    known: usize,
    along: u32,
    /// How far it goes in a sample, in turns.
    step: Row,
    /// What an amount in the matrix is times.
    times: Row,
    level: Rows,
    full: Rows,
    gain: Row,
    depth: Rows,
}

/// How many lines of what is pushed there is room for before the loop.
const AHEAD: usize = 12;

/// The same for every member, and what does the pushing.
pub(super) struct Led {
    members: [Pushed; OPS],
    /// The samples of those that are there already, a row for each.
    made: [[Row; LONGEST]; PUSHERS],
    /// What wires that bring only those come to.
    ahead: [[Row; LONGEST]; AHEAD],
}

impl Default for Led {
    fn default() -> Self {
        const NONE: Row = [0.0; GROUP];
        let wire = Wired {
            what: TURNS,
            from: From::Made(0),
            and: None,
            bend: 1.0,
            far: [NONE; 2],
        };
        let cell = Cell {
            by: From::Made(0),
            of: 0,
            knob: [NONE; 2],
        };
        let member = Pushed {
            wires: [wire; EACH],
            count: 0,
            cells: [cell; OPS],
            moved: 0,
            by: [0; ALL],
            there: 0,
            ahead: [(0, 0); ALL],
            known: 0,
            along: 0,
            step: NONE,
            times: NONE,
            level: [NONE; 2],
            full: [NONE; 2],
            gain: NONE,
            depth: [NONE; 2],
        };
        Self {
            members: [member; OPS],
            made: [[NONE; LONGEST]; PUSHERS],
            ahead: [[NONE; LONGEST]; AHEAD],
        }
    }
}

/// Those of `all`, a sample at a time. `LED` is whether there may be anything that
/// pushes them which is not in the matrix.
#[inline(always)]
#[allow(clippy::too_many_arguments)]
pub(super) fn round<E: Eight, const LED: bool>(
    all: u8,
    plan: &Plan,
    common: &Common,
    notes: &mut [Note],
    states: &mut [[State; UNISON]],
    group: &[Strand],
    n: usize,
    desk: &mut Desk,
) {
    // Those that are silent in every strand are left out.
    let sounds = |op: &usize| {
        group.iter().any(|s| {
            let note = &notes[s.note as usize];
            let raised = LED && has(common.raised, *op);
            !note.level.silent(*op) || (raised && !note.quick.full.silent(*op))
        })
    };
    let there = each(all).filter(sounds).fold(0u8, |all, op| all | 1 << op);
    for op in each(all & !there) {
        for s in group {
            let step = step_of(&notes[s.note as usize], op, *s);
            let state = &mut states[s.note as usize][s.copy as usize];
            let samples = (n - notes[s.note as usize].start) as u32;
            state.phase[op] = state.phase[op].wrapping_add(turns(step).wrapping_mul(samples));
            (state.last[0][op], state.last[1][op]) = (0.0, 0.0);
            state.pushed[op] = 0.0;
        }
    }
    let start = group.first().map_or(0, |s| notes[s.note as usize].start);
    let mut count = 0;
    let mut simple = true;
    for op in each(there) {
        gather::<E>(
            op, count, there, plan, common, notes, states, group, n, desk,
        );
        let m = &desk.members[count];
        simple &= m.mode == Mode::Phase && common.banks[op].is_none();
        count += 1;
    }
    match common.led & there {
        0 if simple => turn_round::<E, true, false>(count, common, start, n, desk),
        0 => turn_round::<E, false, false>(count, common, start, n, desk),
        _ if !LED => {}
        _ => {
            lead::<E>(there, common, notes, group, n, desk);
            turn_round::<E, false, true>(count, common, start, n, desk);
        }
    }
    for m in 0..count {
        let Desk {
            out,
            made,
            members,
            there,
            ..
        } = &mut *desk;
        let member = &members[m];
        let op = member.op;
        for at in eights(start, n) {
            let rows = on_its_side::<E>(made[m][at..at + 8].try_into().expect("eight"));
            for (row, out) in rows.into_iter().zip(out.iter_mut()) {
                put(&mut out[op], at, row);
            }
        }
        for (k, s) in group.iter().enumerate() {
            out[k][op][..start].fill(0.0);
            let fastest = &mut notes[s.note as usize].fastest[op];
            *fastest = fastest.max(member.fastest[k]);
            let state = &mut states[s.note as usize][s.copy as usize];
            state.phase[op] = member.phase[k];
            (state.last[0][op], state.last[1][op]) = (member.last[0][k], member.last[1][k]);
            state.pushed[op] = member.before[k];
            there[k] |= 1 << op;
        }
    }
}

/// Eight rows of eight as eight columns.
#[inline(always)]
fn on_its_side<E: Eight>(x: &[[f32; 8]; 8]) -> [E; 8] {
    let mut rows = [std::ptr::null(); 8];
    for (row, x) in rows.iter_mut().zip(x) {
        *row = x.as_ptr();
    }
    // SAFETY: there are eight in every row, and these are its two halves.
    unsafe {
        let [a, b, c, d] = E::rows(&rows);
        for row in &mut rows {
            *row = row.add(4);
        }
        let [e, f, g, h] = E::rows(&rows);
        [a, b, c, d, e, f, g, h]
    }
}

/// Put together what member `m` of a loop needs from every strand.
#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn gather<E: Eight>(
    op: usize,
    m: usize,
    there: u8,
    plan: &Plan,
    common: &Common,
    notes: &[Note],
    states: &[[State; UNISON]],
    group: &[Strand],
    n: usize,
    desk: &mut Desk,
) {
    let mode = match (plan.before[op] | plan.around[op]) & common.matrix[op] {
        0 => Mode::Phase,
        _ => common.modes[op],
    };
    let mut wires = common.wires.to(op).iter();
    let bends = matches!(mode, Mode::Phase | Mode::Frequency)
        || wires.any(|w| matches!(w.what, Push::Turns | Push::Pitch));
    let member = &mut desk.members[m];
    let (from, count) = (member.from, member.count);
    *member = Member {
        op,
        mode,
        bends: bends && common.banks[op].is_none(),
        from,
        count,
        ..Member::default()
    };
    member.count = 0;
    let mut push = [[0.0; LONGEST]; GROUP];
    let mut times = [0.0; GROUP];
    for (k, s) in group.iter().enumerate() {
        let note = &notes[s.note as usize];
        let state = &states[s.note as usize][s.copy as usize];
        let start = note.start;
        let step = step_of(note, op, *s);
        times[k] = times_of(mode, step);
        member.phase[k] = state.phase[op];
        member.by[k] = turns(step);
        (member.last[0][k], member.last[1][k]) = (state.last[0][op], state.last[1][op]);
        member.before[k] = state.pushed[op];
        let up = if member.bends { made_up(step) } else { 1.0 };
        let (a, d) = line(note.level.from[op] * up, note.level.to[op] * up, start, n);
        (member.level[0][k], member.level[1][k]) = (a, d);
        if let Some(bank) = common.banks[op] {
            let last = (bank.frames() - 1) as f32;
            let place = &note.place;
            let (a, d) = line(place.from[op] * last, place.to[op] * last, start, n);
            (member.place[0][k], member.place[1][k]) = (a, d);
            member.levels[k] = level_of(bank, note, op);
        }
        let from = plan.before[op] & common.matrix[op] & desk.there[k];
        if from != 0 {
            let mut all = Pushes::<E>::none();
            all.fill(op, from, times[k], note, Others::all(&desk.out[k]), n);
            for at in eights(start, n) {
                put(&mut push[k], at, all.at(at));
            }
            member.pushed |= all.count > 0;
        }
    }
    if member.pushed {
        let start = group.first().map_or(0, |s| notes[s.note as usize].start);
        for at in eights(start, n) {
            let mut block = [[0.0; 8]; 8];
            for (to, line) in block.iter_mut().zip(&push) {
                to.copy_from_slice(&line[at..at + 8]);
            }
            let rows = on_its_side::<E>(&block);
            for (to, row) in desk.push[m][at..at + 8].iter_mut().zip(rows) {
                row.put(to);
            }
        }
    }
    for by in each(plan.around[op] & common.matrix[op] & there) {
        let cell = op * OPS + by;
        let which = which(there, by);
        let (mut a, mut d, mut moves) = ([0.0; GROUP], [0.0; GROUP], false);
        for (k, s) in group.iter().enumerate() {
            let note = &notes[s.note as usize];
            let (from, to) = (note.cells.from[cell], note.cells.to[cell]);
            (a[k], d[k]) = line(from * times[k], to * times[k], note.start, n);
            moves |= d[k] != 0.0;
        }
        member.from[member.count] = (which, a, d, moves);
        member.count += 1;
    }
}

/// Which member operator `op` is, of those that are `there`.
fn which(there: u8, op: usize) -> usize {
    (there & ((1u16 << op) - 1) as u8).count_ones() as usize
}

/// A line for each strand from what it is at both ends of the tick.
#[inline(always)]
fn rows(group: &[Strand], notes: &[Note], n: usize, ends: impl Fn(&Note) -> [f32; 2]) -> Rows {
    let mut out = [[0.0; GROUP]; 2];
    for (k, s) in group.iter().enumerate() {
        let note = &notes[s.note as usize];
        let [a, b] = ends(note);
        (out[0][k], out[1][k]) = line(a, b, note.start, n);
    }
    out
}

/// Put together what pushes the members that is not in the matrix, once they have
/// been [`gather`]ed.
#[inline(always)]
fn lead<E: Eight>(
    there: u8,
    common: &Common,
    notes: &[Note],
    group: &[Strand],
    n: usize,
    desk: &mut Desk,
) {
    let start = group.first().map_or(0, |s| notes[s.note as usize].start);
    let mut wanted = 0u16;
    // Those of the loop that are silent push nothing, and are not `there`.
    let mut from = |by: usize| match by < OPS && has(there, by) {
        true => From::Late(which(there, by)),
        false => {
            wanted |= 1 << by;
            From::Made(by)
        }
    };
    for (m, op) in each(there).enumerate() {
        let Member { mode, bends, .. } = desk.members[m];
        let to = &mut desk.led.members[m];
        (to.count, to.moved, to.by) = (0, 0, [0; ALL]);
        for wire in common.wires.to(op) {
            let far = rows(group, notes, n, |note| note.quick.of(wire.id));
            if far == [[0.0; GROUP]; 2] {
                continue;
            }
            let what = match wire.what {
                Push::Turns => TURNS,
                Push::Pitch => PITCH,
                Push::Level => LEVEL,
                Push::Place => PLACE,
                Push::Depth => DEPTH,
                Push::Cell(by) if has(common.matrix[op], by.into()) => {
                    let known = to.cells[..to.moved].iter().position(|c| c.of == by);
                    let cell = known.unwrap_or_else(|| {
                        let id = usize::from(wire.id);
                        to.cells[to.moved] = Cell {
                            by: from(by.into()),
                            of: by,
                            knob: rows(group, notes, n, |note| {
                                [0, 1].map(|end| note.quick.cells[end][id])
                            }),
                        };
                        to.moved += 1;
                        to.moved - 1
                    });
                    KINDS + cell
                }
                _ => continue,
            };
            to.by[what] |= 1 << wire.id;
            to.wires[to.count] = Wired {
                what,
                from: from(wire.from.into()),
                and: (wire.and != NOBODY).then(|| from(wire.and.into())),
                bend: wire.bend,
                far,
            };
            to.count += 1;
        }
        let of = |span: fn(&Note) -> &Span<OPS>| {
            rows(group, notes, n, move |note| {
                let span = span(note);
                [span.from[op], span.to[op]]
            })
        };
        if to.by[LEVEL] != 0 {
            to.level = of(|note| &note.quick.level);
            to.full = of(|note| &note.quick.full);
            for (k, s) in group.iter().enumerate() {
                let note = &notes[s.note as usize];
                to.gain[k] = note.quick.gain[op];
                if bends {
                    let up = made_up(step_of(note, op, *s));
                    to.full.iter_mut().for_each(|full| full[k] *= up);
                }
            }
        }
        if to.by[DEPTH] != 0 || to.moved > 0 {
            to.depth = rows(group, notes, n, |note| note.quick.depth);
        }
        for (k, s) in group.iter().enumerate() {
            to.step[k] = step_of(&notes[s.note as usize], op, *s);
            to.times[k] = times_of(mode, to.step[k]);
        }
    }
    for by in Bits::<PUSHERS>(wanted.into()) {
        for at in eights(start, n) {
            let mut lines = [E::all(0.0); GROUP];
            for ((k, s), x) in group.iter().enumerate().zip(&mut lines) {
                let place = s.note as usize;
                *x = match by {
                    op if op < OPS && !has(desk.there[k], op) => continue,
                    op if op < OPS => get(&desk.out[k][op], at),
                    FILTER => get(&notes[place].quick.behind, at),
                    by => get(&desk.room.waves[by - LFO][place], at),
                };
            }
            let to = &mut desk.led.made[by][at..at + 8];
            for (to, x) in to.iter_mut().zip(E::turned(lines)) {
                x.put(to);
            }
        }
    }
    // What can be worked out before the loop: what brings no member's samples.
    let Led {
        members,
        made,
        ahead,
    } = &mut desk.led;
    let mut lines = ahead.iter_mut().enumerate();
    // Most often it is the same wires for all of them.
    let mut last = [0u32; ALL];
    for member in &mut members[..there.count_ones() as usize] {
        (member.there, member.known, member.along) = (0, 0, 0);
        for what in 0..KINDS + member.moved {
            let by = member.by[what];
            if by == 0 {
                continue;
            }
            member.there |= 1 << what;
            if by == last[what] {
                continue;
            }
            // The others depend on where the member's own knob is.
            if what == PITCH || what == DEPTH {
                last[what] = by;
            }
            let late = |w: &Wired| {
                let late = |from: From| matches!(from, From::Late(_));
                w.what == what && (late(w.from) || w.and.is_some_and(late))
            };
            let late = member.wires[..member.count].iter().any(late);
            match if late { None } else { lines.next() } {
                Some((k, line)) => {
                    before_the_loop::<E>(member, what, made, (start, n), line, common);
                    member.ahead[member.known] = (what, k);
                    member.known += 1;
                }
                None => member.along |= 1 << what,
            }
        }
        let mut left = 0;
        for k in 0..member.count {
            if member.along >> member.wires[k].what & 1 == 1 {
                member.wires[left] = member.wires[k];
                left += 1;
            }
        }
        member.count = left;
    }
}

/// What those wires of a member come to that push `what`, for all of a tick.
#[inline(always)]
fn before_the_loop<E: Eight>(
    member: &Pushed,
    what: usize,
    made: &[[Row; LONGEST]; PUSHERS],
    (start, n): (usize, usize),
    to: &mut [Row; LONGEST],
    common: &Common,
) {
    let mut first = true;
    for wire in member.wires[..member.count]
        .iter()
        .filter(|w| w.what == what)
    {
        for (t, to) in to.iter_mut().enumerate().take(n).skip(start) {
            let along = E::all((t + 1) as f32);
            let mut x = brought::<E>(wire, made, &[E::all(0.0); OPS], t, along);
            if !first {
                x = x + E::of(to);
            }
            x.put(to);
        }
        first = false;
    }
    for (t, to) in to.iter_mut().enumerate().take(n).skip(start) {
        let along = E::all((t + 1) as f32);
        comes_to::<E>(member, what, E::of(to), along, common).put(to);
    }
}

/// What one wire brings.
#[inline(always)]
fn brought<E: Eight>(
    wire: &Wired,
    made: &[[Row; LONGEST]; PUSHERS],
    mean: &[E; OPS],
    t: usize,
    along: E,
) -> E {
    let mut x = sample(made, wire.from, mean, t);
    if wire.bend != 1.0 {
        x = bent_rows(x, wire.bend);
    }
    if let Some(and) = wire.and {
        x = x * sample(made, and, mean, t);
    }
    x * at(&wire.far, along)
}

/// What a member's sum is that is pushed by `x` in all: turns as they are, places
/// too; what the pitch is times, and the matrix; how much louder it is; and for a
/// knob in the matrix, how much more of that operator it is.
#[inline(always)]
fn comes_to<E: Eight>(member: &Pushed, what: usize, x: E, along: E, common: &Common) -> E {
    match what {
        TURNS => x.within(-120.0, 120.0) * E::all(TURN),
        PITCH => exp2(x.within(-10.0, 10.0)),
        LEVEL => {
            let more = stronger(at(&member.level, along), x, E::of(&member.gain));
            more * at(&member.full, along)
        }
        PLACE => x,
        DEPTH => {
            let is = at::<E>(&member.depth, along);
            (is + x).within(0.0, 2.0) / is
        }
        cell => {
            let cell = &member.cells[(cell - KINDS) % OPS];
            let is = at::<E>(&cell.knob, along);
            let to = (is + x).within(-1.0, 1.0);
            let times = E::of(&member.times) * E::all(common.sent[usize::from(cell.of) % OPS]);
            (index_of(to) - index_of(is)) * at(&member.depth, along) * times
        }
    }
}

/// All that at sample `t`. `now` is what it was for the member before this one.
#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn all_now<E: Eight>(
    led: &Led,
    member: &Pushed,
    mean: &[E; OPS],
    t: usize,
    along: E,
    common: &Common,
    now: &mut [E; ALL],
) {
    for (what, line) in &member.ahead[..member.known] {
        now[what % ALL] = E::of(&led.ahead[line % AHEAD][t]);
    }
    if member.count > 0 {
        let mut sums = [E::all(0.0); ALL];
        for wire in &member.wires[..member.count] {
            let sum = &mut sums[wire.what % ALL];
            *sum = *sum + brought(wire, &led.made, mean, t, along);
        }
        for what in Bits::<ALL>(member.along) {
            now[what] = comes_to(member, what, sums[what], along, common);
        }
    }
}

#[inline(always)]
fn at<E: Eight>(rows: &Rows, along: E) -> E {
    E::of(&rows[0]) + E::of(&rows[1]) * along
}

#[inline(always)]
fn sample<E: Eight>(made: &[[Row; LONGEST]; PUSHERS], from: From, mean: &[E; OPS], t: usize) -> E {
    match from {
        From::Late(m) => mean[m % OPS],
        From::Made(by) => E::of(&made[by % PUSHERS][t]),
    }
}

/// The samples of the first `count` members, one after another. `SIMPLE` is that
/// they are sines and it is their phases that are pushed, and `LED` that there is
/// something that pushes them which is not in the matrix.
#[inline(always)]
fn turn_round<E: Eight, const SIMPLE: bool, const LED: bool>(
    count: usize,
    common: &Common,
    start: usize,
    n: usize,
    desk: &mut Desk,
) {
    let none = E::all(0.0);
    let zero = E::Whole::all(0);
    let members = &mut desk.members[..count];
    let mut phase = [zero; OPS];
    let mut by = [zero; OPS];
    let mut level = [(none, none); OPS];
    let mut last = [[none; 2]; OPS];
    let mut pushed = [none; OPS];
    let turn = E::all(1.0 / TURN);
    let mut fastest = [none; OPS];
    let mut before = [zero; OPS];
    let mut frames = [None; OPS];
    let mut first = [none; OPS];
    let mut wander = [None; OPS];
    for (k, m) in members.iter().enumerate() {
        (phase[k], by[k]) = (E::Whole::of(&m.phase), E::Whole::of(&m.by));
        level[k] = (E::of(&m.level[0]), E::of(&m.level[1]));
        last[k] = [E::of(&m.last[0]), E::of(&m.last[1])];
        pushed[k] = E::of(&m.before);
        if LED && has(common.led, m.op) {
            wander[k] = common.banks[m.op].map(|bank| Wander::new(bank, m.levels));
        }
    }
    let mut now = [none; ALL];
    for t in start..n {
        let along = E::all((t + 1) as f32);
        let mut mean = [none; OPS];
        for (mean, last) in mean.iter_mut().zip(&last[..count]) {
            *mean = (last[0] + last[1]) * E::all(0.5);
        }
        for (k, m) in members.iter().enumerate() {
            let mut push = match m.pushed {
                true => E::of(&desk.push[k][t]),
                false => none,
            };
            for (which, a, d, moves) in &m.from[..m.count] {
                let amount = match moves {
                    true => E::of(a) + E::of(d) * along,
                    false => E::of(a),
                };
                push = push + mean[*which] * amount;
            }
            phase[k] = phase[k] + by[k];
            let step = by[k].real() * E::all(1.0 / WHOLE);
            // How many turns further than that it goes.
            let mut more = none;
            let mut loud = level[k].0 + level[k].1 * along;
            let mut led = None;
            if LED && has(common.led, m.op) {
                let member = &desk.led.members[k];
                all_now(&desk.led, member, &mean, t, along, common, &mut now);
                let there = |what: usize| member.there >> what & 1 == 1;
                for (cell, more) in member.cells[..member.moved].iter().zip(&now[KINDS..]) {
                    push = push + *more * sample(&desk.led.made, cell.by, &mean, t);
                }
                if there(DEPTH) {
                    push = push * now[DEPTH];
                }
                if there(PITCH) {
                    let on = further(E::of(&member.step), now[PITCH]);
                    phase[k] = phase[k] + on;
                    more = on.real() * E::all(1.0 / WHOLE);
                    if m.mode == Mode::Frequency {
                        push = push * now[PITCH];
                    }
                }
                if there(LEVEL) {
                    loud = loud + now[LEVEL];
                }
                led = Some(member);
            }
            let y = if SIMPLE {
                let more = (push - pushed[k]) * turn;
                pushed[k] = push;
                over::<E>(phase[k] + as_phase(push), more, step) * loud
            } else {
                // How far it is pushed from where it goes on from.
                let mut away = none;
                match m.mode {
                    Mode::Phase => away = push,
                    Mode::Frequency => {
                        let push = push.within(-120.0 * TURN, 120.0 * TURN);
                        phase[k] = phase[k] + as_phase(push);
                        more = more + push * turn;
                    }
                    Mode::Amplitude | Mode::Ring => {}
                }
                if led.is_some_and(|led| led.there >> TURNS & 1 == 1) {
                    away = away + now[TURNS];
                }
                let at = phase[k] + as_phase(away);
                more = more + (away - pushed[k]) * turn;
                pushed[k] = away;
                let wave = match common.banks[m.op] {
                    None if m.bends => over::<E>(at, more, step),
                    None => sine(halves::<E>(at)),
                    Some(bank) => {
                        if t > start {
                            fastest[k] = fastest[k].most((at - before[k]).real().abs());
                        }
                        before[k] = at;
                        let place = E::of(&m.place[0]) + E::of(&m.place[1]) * along;
                        if let (Some(led), Some(wander)) = (&led, &wander[k]) {
                            let mut place = place;
                            if led.there >> PLACE & 1 == 1 {
                                place = place + now[PLACE] * E::all((bank.frames() - 1) as f32);
                            }
                            let (frames, along) = wander.at(place, 1.0);
                            frames.read(along, at)
                        } else {
                            if t % 8 == 0 || t == start {
                                (frames[k], first[k]) = where_at::<E>(bank, m, t);
                            }
                            match &frames[k] {
                                Some(frames) => frames.read(place - first[k], at),
                                None => none,
                            }
                        }
                    }
                };
                match m.mode {
                    Mode::Amplitude => wave * (push.within(-UP, UP) + E::all(1.0)) * loud,
                    Mode::Ring => wave * push.within(-UP, UP) * loud,
                    _ => wave * loud,
                }
            };
            y.put(&mut desk.made[k][t]);
            last[k] = [y, last[k][0]];
        }
    }
    for (k, m) in members.iter_mut().enumerate() {
        phase[k].put(&mut m.phase);
        last[k][0].put(&mut m.last[0]);
        last[k][1].put(&mut m.last[1]);
        pushed[k].put(&mut m.before);
        (fastest[k] * E::all(1.0 / WHOLE)).put(&mut m.fastest);
    }
}

/// Which frames of its table each strand of an operator is between, and which
/// the first of them is.
fn where_at<E: Eight>(bank: &'static Bank, m: &Member, t: usize) -> (Option<Frames<'static>>, E) {
    let last = bank.frames() - 1;
    let mut first = [0.0; GROUP];
    let each = std::array::from_fn(|k| {
        let place = m.place[0][k] + m.place[1][k] * (t + 1) as f32;
        let frame = (place.max(0.0) as usize).min(last);
        first[k] = frame as f32;
        let level = m.levels[k];
        (bank.frame(level, frame), bank.frame(level, frame + 1))
    });
    (Some(Frames::new(each)), E::of(&first))
}
