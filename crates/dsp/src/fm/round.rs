//! **Operators in a loop**, a sample at a time, for eight strands at once.
//!
//! What a loop costs is waiting: the next sample cannot be begun before this one
//! is finished, however many sums the machine can do meanwhile. So as much as
//! there is goes in at once: eight strands side by side, and every operator of
//! every loop that waits for nobody else, one after another within the sample.

use super::kernel::*;
use super::params::{OPS, UNISON};
use super::plan::{each, Plan};
use crate::parts::bank::{Bank, Frames};
use crate::parts::wide::{sine, Eight, EightWhole};

/// An operator in a loop, for all the strands of a group.
#[derive(Clone, Copy, Debug)]
pub(super) struct Member {
    op: usize,
    mode: Mode,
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

/// Those of `all`, a sample at a time.
#[inline(always)]
#[allow(clippy::too_many_arguments)]
pub(super) fn round<E: Eight>(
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
        group
            .iter()
            .any(|s| !notes[s.note as usize].level.silent(*op))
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
    match simple {
        true => turn_round::<E, true>(count, common, start, n, desk),
        false => turn_round::<E, false>(count, common, start, n, desk),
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
    let mode = common.modes[op];
    let member = &mut desk.members[m];
    let (from, count) = (member.from, member.count);
    *member = Member {
        op,
        mode,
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
        let bends = matches!(mode, Mode::Phase | Mode::Frequency) && common.banks[op].is_none();
        let up = if bends { made_up(step) } else { 1.0 };
        let (a, d) = line(note.level.from[op] * up, note.level.to[op] * up, start, n);
        (member.level[0][k], member.level[1][k]) = (a, d);
        if let Some(bank) = common.banks[op] {
            let last = (bank.frames() - 1) as f32;
            let place = &note.place;
            let (a, d) = line(place.from[op] * last, place.to[op] * last, start, n);
            (member.place[0][k], member.place[1][k]) = (a, d);
            member.levels[k] = level_of(bank, note, op);
        }
        let from = plan.before[op] & desk.there[k];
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
    for by in each(plan.around[op] & there) {
        let cell = op * OPS + by;
        let which = (there & ((1u16 << by) - 1) as u8).count_ones() as usize;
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

/// The samples of the first `count` members, one after another. `SIMPLE` is that
/// they are sines and it is their phases that are pushed.
#[inline(always)]
fn turn_round<E: Eight, const SIMPLE: bool>(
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
    let mut bends = [false; OPS];
    let mut fastest = [none; OPS];
    let mut before = [zero; OPS];
    let mut frames = [None; OPS];
    let mut first = [none; OPS];
    for (k, m) in members.iter().enumerate() {
        (phase[k], by[k]) = (E::Whole::of(&m.phase), E::Whole::of(&m.by));
        level[k] = (E::of(&m.level[0]), E::of(&m.level[1]));
        last[k] = [E::of(&m.last[0]), E::of(&m.last[1])];
        pushed[k] = E::of(&m.before);
        bends[k] = matches!(m.mode, Mode::Phase | Mode::Frequency);
    }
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
            let loud = level[k].0 + level[k].1 * along;
            let step = by[k].real() * E::all(1.0 / WHOLE);
            let y = if SIMPLE {
                let more = (push - pushed[k]) * turn;
                pushed[k] = push;
                over::<E>(phase[k] + as_phase(push), more, step) * loud
            } else {
                let mut at = phase[k];
                let mut more = none;
                match m.mode {
                    Mode::Phase => {
                        at = at + as_phase(push);
                        more = (push - pushed[k]) * turn;
                        pushed[k] = push;
                    }
                    Mode::Frequency => {
                        at = at + as_phase(push.within(-120.0 * TURN, 120.0 * TURN));
                        more = push * turn;
                        phase[k] = at;
                    }
                    Mode::Amplitude | Mode::Ring => {}
                }
                let wave = match common.banks[m.op] {
                    None if bends[k] => over::<E>(at, more, step),
                    None => sine(halves::<E>(at)),
                    Some(bank) => {
                        if t > start {
                            fastest[k] = fastest[k].most((at - before[k]).real().abs());
                        }
                        before[k] = at;
                        if t % 8 == 0 || t == start {
                            (frames[k], first[k]) = where_at::<E>(bank, m, t);
                        }
                        let place = E::of(&m.place[0]) + E::of(&m.place[1]) * along;
                        match &frames[k] {
                            Some(frames) => frames.read(place - first[k], at),
                            None => none,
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
