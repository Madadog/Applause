//! **Eight operators, a tick at a time**: where nearly all of the time goes.
//!
//! A tick is a few dozen samples. Over it every level and every amount goes in a
//! straight line and every pitch stands still, so a *strand* (one copy of one
//! note) is, for each operator, a phase and a step, a level and where that is
//! going, and the same for each amount that is not nothing. What there is to do
//! with those is in [`Plan`]: some operators can be worked out one after another,
//! each for the whole tick, eight **samples** at once ([`straight`]); those in a
//! loop have to go a sample at a time, and then it is eight **strands** at once
//! ([`super::round`]), which is why strands come in groups of eight. Which of the two
//! was quickest for which was measured; see `tests/fm_realtime.rs`.
//!
//! An operator that is silent for the tick is not worked out, and neither is what
//! it would have done to the others.

use super::params::{MOST_TURNS, OPS, UNISON};
use super::plan::{each, has, Plan, Step};
use super::quick::{add_up, index_of, louder, stronger, to, Ends, Push, Quick, Room, Wires};
use super::round::{round, Led, Member};
use crate::parts::bank::{self, Bank, Wander};
use crate::parts::wide::{exp2, left_of_sine, on_path, sine, Eight, EightWhole, Loops, Path};

/// The most samples there are in a tick, at whatever multiple of the rate.
pub const LONGEST: usize = 64;
/// How many eights that is. Taking a place among them by this never does
/// anything; it is there for the compiler, which then need not look.
const EIGHTS: usize = LONGEST / 8;
/// How many strands go together.
pub const GROUP: usize = 8;

pub type Line = [f32; LONGEST];

/// What the others do to an operator.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// They push its phase, as in everything that has ever been called FM and
    /// had a keyboard: the pitch stays where it is however deep.
    #[default]
    Phase,
    /// They push its frequency, through nothing and out the other side: slow
    /// ones go deeper than quick ones, and one that is up on average bends the
    /// note.
    Frequency,
    /// They turn it up and down.
    Amplitude,
    /// They are what it is multiplied by, so without them it is silent.
    Ring,
}

impl Mode {
    pub const ALL: [Self; 4] = [Self::Phase, Self::Frequency, Self::Amplitude, Self::Ring];
    pub const NAMES: [&'static str; 4] = ["Phase", "Frequency", "Amplitude", "Ring"];

    pub fn at(v: f32) -> Self {
        Self::ALL[(v.max(0.0) as usize).min(3)]
    }
}

/// What is the same for every strand.
#[derive(Clone, Copy)]
pub struct Common {
    pub modes: [Mode; OPS],
    /// The table each reads, for those that are not simply a sine.
    pub banks: [Option<&'static Bank>; OPS],
    /// Whether left and right are different.
    pub wide: bool,
    /// Who pushes whom in the matrix, and which of them are heard.
    pub matrix: [u8; OPS],
    pub heard: u8,
    /// How much of each goes into the matrix and is heard: all of it, or nothing of
    /// one that is switched off and only there for what it moves by itself.
    pub sent: [f32; OPS],
    /// What is pushed at the speed of sound (see [`super::quick`]); the operators
    /// that is, and those of them whose level it is; and whether it is how loud
    /// something is heard.
    pub wires: Wires,
    pub led: u8,
    pub raised: u8,
    pub louder: bool,
    /// Those by which something is pushed that is not an operator, and how much each
    /// copy counts for in that.
    pub leads: u8,
    pub one: f32,
    /// Whether what is heard of each operator goes into a sum of its own, one after
    /// another from the strand's on.
    pub apart: bool,
}

impl Common {
    /// Eight sines, and nobody pushes anybody.
    pub const NONE: Self = Self {
        modes: [Mode::Phase; OPS],
        banks: [None; OPS],
        wide: false,
        matrix: [0; OPS],
        heard: 0,
        sent: [1.0; OPS],
        wires: Wires::NONE,
        led: 0,
        raised: 0,
        louder: false,
        leads: 0,
        one: 1.0,
        apart: false,
    };
}

impl Common {
    /// Which sum operator `op` of a strand goes into.
    #[inline(always)]
    fn sum_of(&self, s: Strand, op: usize) -> usize {
        usize::from(s.into) + if self.apart { op } else { 0 }
    }
}

/// Where something is at the start of a tick and at the end.
#[derive(Clone, Copy, Debug)]
pub struct Span<const N: usize> {
    pub from: [f32; N],
    pub to: [f32; N],
}

impl<const N: usize> Default for Span<N> {
    fn default() -> Self {
        Self {
            from: [0.0; N],
            to: [0.0; N],
        }
    }
}

impl<const N: usize> Span<N> {
    /// Be on the way to `next` from where it was going.
    pub fn go(&mut self, next: [f32; N]) {
        self.from = std::mem::replace(&mut self.to, next);
    }
    pub fn stand(&mut self, at: [f32; N]) {
        (self.from, self.to) = (at, at);
    }
    pub(super) fn silent(&self, n: usize) -> bool {
        self.from[n] == 0.0 && self.to[n] == 0.0
    }
}

/// A note as this wants it, for one tick.
#[derive(Clone, Copy, Debug)]
pub struct Note {
    /// The first sample of the tick that it is there for.
    pub start: usize,
    /// How much of a turn each operator goes in a sample, and what is added to
    /// that because where it begins is being moved.
    pub step: [f32; OPS],
    pub shift: [f32; OPS],
    pub level: Span<OPS>,
    /// How much of each is heard, left and right.
    pub sides: [Span<OPS>; 2],
    /// The matrix, `8 · to + from`: turns of phase, or a share of a level.
    pub cells: Span<{ OPS * OPS }>,
    /// How far through its table each is, 0 to 1.
    pub place: Span<OPS>,
    /// The fastest each has gone round lately, all told, in turns a sample.
    pub fastest: [f32; OPS],
    /// What each copy is times the note, and how loud it is on either side.
    pub apart: [f32; UNISON],
    pub loud: [[f32; UNISON]; 2],
    pub quick: Quick,
}

impl Default for Note {
    fn default() -> Self {
        Self {
            start: 0,
            step: [0.0; OPS],
            shift: [0.0; OPS],
            level: Span::default(),
            sides: [Span::default(); 2],
            cells: Span::default(),
            place: Span::default(),
            fastest: [0.0; OPS],
            apart: [1.0; UNISON],
            loud: [[1.0; UNISON]; 2],
            quick: Quick::default(),
        }
    }
}

/// What a strand is between one tick and the next: how far round each operator
/// is, what its last two samples were, and how far it was pushed.
#[derive(Clone, Copy, Debug, Default)]
pub struct State {
    pub phase: [u32; OPS],
    pub last: [[f32; OPS]; 2],
    /// How far from there the phase of each was pushed at the last sample, in
    /// [`TURN`]s.
    pub pushed: [f32; OPS],
}

/// One strand: which note, which of its copies, and whose sum it goes into.
#[derive(Clone, Copy, Debug, Default)]
pub struct Strand {
    pub note: u8,
    pub copy: u8,
    pub into: u16,
}

/// Room to work in.
pub struct Desk {
    /// The phases of one operator, once they have been pushed.
    kept: Phases,
    /// How far each sample of it is pushed, after the last one of the tick before.
    pushed: Pushed,
    /// Every operator of every strand of a group.
    pub(super) out: [[Line; OPS]; GROUP],
    /// And whether there is anything in that.
    pub(super) there: [u8; GROUP],
    pub(super) members: [Member; OPS],
    pub(super) push: [[[f32; GROUP]; LONGEST]; OPS],
    pub(super) made: [[[f32; GROUP]; LONGEST]; OPS],
    /// What pushes an operator at the speed of sound comes to, a line for each kind;
    /// the same for those in a loop; and what there is for each note beside this.
    lines: Lines,
    bent: [Bent; GROUP],
    pub(super) led: Led,
    pub(super) room: Room,
}

/// See [`Push`].
struct Lines {
    turns: Line,
    level: Line,
    place: Line,
    cells: Line,
    /// All that the matrix and what pushes that come to.
    push: Line,
    /// How many turns further than by itself an operator goes in each sample.
    more: Line,
}

/// What comes to the same for every operator of a strand that the same wires go to,
/// which is most often all of them: it is worked out once.
#[derive(Clone, Copy)]
struct Bent {
    pitch: Shared,
    /// What the pitch is times, how much further than by itself something has gone
    /// that goes one turn in a sample, and the most that the first of the two is.
    ratio: Line,
    gone: Line,
    most: f32,
    /// What the matrix is times.
    depth: Shared,
    times: Line,
}

/// By which wires, a bit each, and whether they come to anything.
#[derive(Clone, Copy, Default)]
struct Shared {
    by: u32,
    any: bool,
}

impl Default for Desk {
    fn default() -> Self {
        Self {
            kept: [0; LONGEST + 8],
            pushed: [0.0; LONGEST + 8],
            out: [[[0.0; LONGEST]; OPS]; GROUP],
            there: [0; GROUP],
            members: [Member::default(); OPS],
            push: [[[0.0; GROUP]; LONGEST]; OPS],
            made: [[[0.0; GROUP]; LONGEST]; OPS],
            lines: Lines {
                turns: [0.0; LONGEST],
                level: [0.0; LONGEST],
                place: [0.0; LONGEST],
                cells: [0.0; LONGEST],
                push: [0.0; LONGEST],
                more: [0.0; LONGEST],
            },
            bent: [Bent {
                pitch: Shared::default(),
                ratio: [1.0; LONGEST],
                gone: [0.0; LONGEST],
                most: 1.0,
                depth: Shared::default(),
                times: [1.0; LONGEST],
            }; GROUP],
            led: Led::default(),
            room: Room::default(),
        }
    }
}

/// Turns a sample above which there is no room for a harmonic.
const ROOM: f32 = 0.5;
/// A turn, as what pushes a phase is counted in.
pub(super) const TURN: f32 = 16_777_216.0;
/// A turn as a phase counts it.
pub(super) const WHOLE: f32 = 4_294_967_296.0;
/// What pushes a frequency by as much as a phase would be pushed, for one that
/// goes as fast as what pushes it.
const FASTER: f32 = std::f32::consts::TAU;
/// The most another can turn an operator up.
pub(super) const UP: f32 = 4.0;

/// Part of a turn as a phase counts it: any part, either way.
#[inline(always)]
pub(super) fn turns(x: f32) -> u32 {
    (x * WHOLE) as i64 as u32
}

/// Work out `n` samples of every strand and add what is heard of them to
/// `sums`.
#[allow(clippy::too_many_arguments)]
pub fn work(
    path: Path,
    plan: &Plan,
    common: &Common,
    notes: &mut [Note],
    states: &mut [[State; UNISON]],
    strands: &[Strand],
    n: usize,
    desk: &mut Desk,
    sums: &mut [[Line; 2]],
) {
    macro_rules! by {
        ($group_of:ident) => {
            for group in strands.chunks(GROUP) {
                on_path!(
                    path,
                    $group_of(
                        plan: &Plan,
                        common: &Common,
                        notes: &mut [Note],
                        states: &mut [[State; UNISON]],
                        group: &[Strand],
                        n: usize,
                        desk: &mut Desk,
                        sums: &mut [[Line; 2]],
                    )
                );
            }
        };
    }
    // A copy of its own for each, so that the one pays nothing for the other.
    match common.led != 0 || common.louder || common.leads != 0 {
        false => by!(alone),
        true => by!(wired),
    }
}

/// A group that nothing pushes but the matrix.
#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn alone<E: Eight>(
    plan: &Plan,
    common: &Common,
    notes: &mut [Note],
    states: &mut [[State; UNISON]],
    group: &[Strand],
    n: usize,
    desk: &mut Desk,
    sums: &mut [[Line; 2]],
) {
    group_of::<E, false>(plan, common, notes, states, group, n, desk, sums);
}

/// One with wires to it or from it.
#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn wired<E: Eight>(
    plan: &Plan,
    common: &Common,
    notes: &mut [Note],
    states: &mut [[State; UNISON]],
    group: &[Strand],
    n: usize,
    desk: &mut Desk,
    sums: &mut [[Line; 2]],
) {
    group_of::<E, true>(plan, common, notes, states, group, n, desk, sums);
}

#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn group_of<E: Eight, const LED: bool>(
    plan: &Plan,
    common: &Common,
    notes: &mut [Note],
    states: &mut [[State; UNISON]],
    group: &[Strand],
    n: usize,
    desk: &mut Desk,
    sums: &mut [[Line; 2]],
) {
    desk.there = [0; GROUP];
    if LED {
        for bent in &mut desk.bent {
            (bent.pitch.by, bent.depth.by) = (0, 0);
        }
    }
    for step in plan.steps() {
        match *step {
            Step::Straight(op) => {
                let led = LED && has(common.led, op);
                for (k, s) in group.iter().enumerate() {
                    let note = &mut notes[s.note as usize];
                    let state = &mut states[s.note as usize][s.copy as usize];
                    match led {
                        false => {
                            straight::<E, false>(op, plan, common, note, state, *s, n, k, desk)
                        }
                        true => straight::<E, true>(op, plan, common, note, state, *s, n, k, desk),
                    }
                }
            }
            Step::Round(all) => round::<E, LED>(all, plan, common, notes, states, group, n, desk),
        }
    }
    for (k, s) in group.iter().enumerate().filter(|_| LED) {
        for op in each(common.leads & desk.there[k]) {
            let start = notes[s.note as usize].start;
            let (y, to) = (&desk.out[k][op], &mut desk.room.sent[s.note as usize][op]);
            for at in eights(start, n) {
                put(
                    to,
                    at,
                    get::<E>(to, at) + get::<E>(y, at) * E::all(common.one),
                );
            }
        }
    }
    if LED && common.louder {
        return pushed_out::<E>(common, notes, group, n, desk, sums);
    }
    for (k, s) in group.iter().enumerate() {
        let note = &notes[s.note as usize];
        for op in each(common.heard & desk.there[k]) {
            let sum = &mut sums[common.sum_of(*s, op)];
            add_heard::<E>(common, note, *s, op, n, &desk.out[k][op], sum);
        }
    }
}

/// What is heard of an operator of a strand, which made `y`.
#[inline(always)]
fn add_heard<E: Eight>(
    common: &Common,
    note: &Note,
    s: Strand,
    op: usize,
    n: usize,
    y: &Line,
    sum: &mut [Line; 2],
) {
    for side in 0..1 + usize::from(common.wide) {
        let loud = note.loud[side][s.copy as usize];
        let (from, to) = (note.sides[side].from[op], note.sides[side].to[op]);
        let way = Way::<E>::new(from * loud, to * loud, note.start, n);
        let to = &mut sum[side];
        for at in eights(note.start, n) {
            put(to, at, get::<E>(to, at) + get::<E>(y, at) * way.at(at));
        }
    }
}

/// What is heard of a group, where how much that is is pushed.
#[inline(always)]
fn pushed_out<E: Eight>(
    common: &Common,
    notes: &[Note],
    group: &[Strand],
    n: usize,
    desk: &mut Desk,
    sums: &mut [[Line; 2]],
) {
    for (k, s) in group.iter().enumerate() {
        let note = &notes[s.note as usize];
        let (quick, start) = (&note.quick, note.start);
        let Desk {
            out,
            there,
            lines,
            room,
            ..
        } = &mut *desk;
        let Lines { level, push, .. } = lines;
        let ends = Ends {
            ops: Others::all(&out[k]),
            there: there[k],
            filter: &quick.behind,
            waves: &room.waves,
            place: s.note.into(),
        };
        let volume = common.wires.to(to::VOLUME);
        let volume = add_up::<E>(volume, Push::Volume, quick, ends, (start, n), push);
        if volume {
            for at in eights(start, n) {
                put(push, at, louder(get::<E>(push, at)));
            }
        }
        for op in each(common.heard & there[k]) {
            let more = common.wires.to(to::OUTPUT + op);
            let sum = &mut sums[common.sum_of(*s, op)];
            if !volume && more.is_empty() {
                add_heard::<E>(common, note, *s, op, n, &out[k][op], sum);
                continue;
            }
            let more = add_up::<E>(more, Push::Output, quick, ends, (start, n), level);
            let knob = Way::<E>::new(quick.output.from[op], quick.output.to[op], start, n);
            for side in 0..1 + usize::from(common.wide) {
                let loud = note.loud[side][s.copy as usize];
                let way = |span: &Span<OPS>| (span.from[op] * loud, span.to[op] * loud);
                let ((a, b), (c, d)) = (way(&note.sides[side]), way(&quick.sides[side]));
                let way = Way::<E>::new(a, b, start, n);
                let full = Way::<E>::new(c, d, start, n);
                let (y, to) = (&out[k][op], &mut sum[side]);
                for at in eights(start, n) {
                    let mut by = way.at(at);
                    if more {
                        let more = stronger(knob.at(at), get(level, at), E::all(1.0));
                        by = by + more * full.at(at);
                    }
                    if volume {
                        by = by * get(push, at);
                    }
                    put(to, at, get::<E>(to, at) + get::<E>(y, at) * by);
                }
            }
        }
    }
}

/// Where the eights begin, from the one that sample `start` is in to the last
/// of `n`: loops, and not something that takes a closure, because the compiler
/// does not allow a closure the registers its surroundings have.
#[inline(always)]
pub(super) fn eights(start: usize, n: usize) -> impl Iterator<Item = usize> {
    assert!(n <= LONGEST && n % 8 == 0);
    (start & !7..n).step_by(8)
}

/// A straight line over a tick, read eight samples at once.
#[derive(Clone, Copy)]
pub(super) struct Way<E> {
    /// What it is at the first eight samples, and how much further each of the
    /// next ones is.
    first: E,
    step: f32,
}

/// From one sample to eight on.
const ALONG: [f32; 8] = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0];

impl<E: Eight> Way<E> {
    /// From `a`, just before sample `start`, to `b` at the last of `n`.
    #[inline(always)]
    pub(super) fn new(a: f32, b: f32, start: usize, n: usize) -> Self {
        let (a, step) = line(a, b, start, n);
        Self {
            first: E::all(a) + E::of(&ALONG) * E::all(step),
            step,
        }
    }
    #[inline(always)]
    pub(super) fn at(self, k: usize) -> E {
        self.first + E::all(self.step * k as i32 as f32)
    }
}

/// The same as where it would have been before sample 0, and how far it goes in
/// a sample.
#[inline(always)]
pub(super) fn line(a: f32, b: f32, start: usize, n: usize) -> (f32, f32) {
    let step = (b - a) / (n - start) as i32 as f32;
    (a - step * start as i32 as f32, step)
}

#[inline(always)]
pub(super) fn get<E: Eight>(line: &Line, at: usize) -> E {
    E::of(&line.as_chunks::<8>().0[at / 8 % EIGHTS])
}

#[inline(always)]
pub(super) fn put<E: Eight>(line: &mut Line, at: usize, x: E) {
    x.put(&mut line.as_chunks_mut::<8>().0[at / 8 % EIGHTS]);
}

/// The phases of a tick, as they are once they have been pushed, and room for
/// one eight more.
type Phases = [u32; LONGEST + 8];

#[inline(always)]
fn get_phase<E: Eight>(phases: &Phases, at: usize) -> E::Whole {
    E::Whole::of(&phases.as_chunks::<8>().0[at / 8 % EIGHTS])
}

#[inline(always)]
fn put_phase<E: Eight>(phases: &mut Phases, at: usize, x: E::Whole) {
    x.put(&mut phases.as_chunks_mut::<8>().0[at / 8 % EIGHTS]);
}

/// How far each sample of a tick is pushed, in [`TURN`]s, the last of the tick before
/// it in front of them.
type Pushed = [f32; LONGEST + 8];

/// Put down how far the eight from `at` are pushed.
#[inline(always)]
fn put_pushed<E: Eight>(pushed: &mut Pushed, at: usize, x: E) {
    x.put((&mut pushed[at + 1..at + 9]).try_into().expect("eight"));
}

/// How much further than the one before it each of the eight from `at` is, in turns.
#[inline(always)]
fn between<E: Eight>(pushed: &Pushed, at: usize) -> E {
    let of = |at: usize| E::of(pushed[at..at + 8].try_into().expect("eight"));
    (of(at + 1) - of(at)) * E::all(1.0 / TURN)
}

/// The operators of a strand as they have been worked out so far: those before
/// one that is being worked out, and those after it.
#[derive(Clone, Copy)]
pub(super) struct Others<'a>(&'a [Line], &'a [Line]);

impl<'a> Others<'a> {
    pub(super) fn all(out: &'a [Line; OPS]) -> Self {
        Self(out, &[])
    }
    /// All but `op`, and that one to write to.
    fn and_one(out: &'a mut [Line; OPS], op: usize) -> (Self, &'a mut Line) {
        let (before, rest) = out.split_at_mut(op);
        let (one, after) = rest.split_first_mut().expect("an operator");
        (Self(before, after), one)
    }
    #[inline(always)]
    pub(super) fn of(self, op: usize) -> &'a Line {
        match self.0.get(op) {
            Some(line) => line,
            None => &self.1[op - self.0.len() - 1],
        }
    }
}

/// Everybody, and three that have been added up already.
const MOST_PUSHES: usize = OPS + 3;

/// All that pushes an operator from before it: how much, and whose samples.
pub(super) struct Pushes<'a, E> {
    /// The first `count` of them, and nothing at all in the others: to fill
    /// them would take longer than what they are for.
    each: [std::mem::MaybeUninit<(Way<E>, &'a Line)>; MOST_PUSHES],
    pub(super) count: usize,
}

impl<'a, E: Eight> Pushes<'a, E> {
    /// None, until they are [`fill`](Self::fill)ed in.
    #[inline(always)]
    pub(super) fn none() -> Self {
        Self {
            each: [const { std::mem::MaybeUninit::uninit() }; MOST_PUSHES],
            count: 0,
        }
    }

    /// And something that has been added up already, times `times`.
    #[inline(always)]
    fn and(&mut self, line: &'a Line, times: f32) {
        let way = Way {
            first: E::all(times),
            step: 0.0,
        };
        self.each[self.count].write((way, line));
        self.count += 1;
    }

    /// Those of `from` that push `op` at all, in the unit that `times` makes.
    #[inline(always)]
    pub(super) fn fill(
        &mut self,
        op: usize,
        from: u8,
        times: f32,
        note: &Note,
        out: Others<'a>,
        n: usize,
    ) {
        for by in each(from) {
            let k = op * OPS + by;
            if !note.cells.silent(k) {
                let (a, b) = (note.cells.from[k] * times, note.cells.to[k] * times);
                let one = (Way::new(a, b, note.start, n), out.of(by));
                self.each[self.count].write(one);
                self.count += 1;
            }
        }
    }

    /// The sum of them over the eight samples from `at`.
    #[inline(always)]
    pub(super) fn at(&self, at: usize) -> E {
        let mut sum = E::all(0.0);
        for one in &self.each[..self.count] {
            // SAFETY: every one before `count` has been written.
            let (way, line) = unsafe { one.assume_init_ref() };
            sum = sum + get::<E>(line, at) * way.at(at);
        }
        sum
    }
}

/// The phases of a tick with nothing to push them.
struct Run<E: Eight> {
    first: E::Whole,
    eight: u32,
}

impl<E: Eight> Run<E> {
    /// From `begins`, just before the first sample, on by `by` for each.
    #[inline(always)]
    fn new(begins: u32, by: u32) -> Self {
        let mut along = [0; 8];
        for (k, along) in along.iter_mut().enumerate() {
            *along = begins.wrapping_add(by.wrapping_mul(k as u32 + 1));
        }
        Self {
            first: E::Whole::of(&along),
            eight: by.wrapping_mul(8),
        }
    }
    #[inline(always)]
    fn at(&self, k: usize) -> E::Whole {
        self.first + E::Whole::all(self.eight.wrapping_mul((k / 8) as u32))
    }
}

/// As a phase counts it, `x` being in [`TURN`]s.
#[inline(always)]
pub(super) fn as_phase<E: Eight>(x: E) -> E::Whole {
    x.whole().up(8)
}

/// How much further than `step`, in turns, something goes in a sample whose pitch
/// is `ratio` times what it was.
#[inline(always)]
pub(super) fn further<E: Eight>(step: E, ratio: E) -> E::Whole {
    // Under half a turn either way, so that there is room for all of a phase.
    let on = (step * ratio).least(E::all(ROOM)) - step;
    (on.within(-0.499, 0.499) * E::all(WHOLE)).whole()
}

/// What a phase is in half turns, −1 to 1.
#[inline(always)]
pub(super) fn halves<E: Eight>(phase: E::Whole) -> E {
    phase.real() * E::all(2.0 / WHOLE)
}

/// Which level of its table an operator reads: by how fast it has gone round.
#[inline(always)]
pub(super) fn level_of(bank: &Bank, note: &Note, op: usize) -> usize {
    bank.level(note.fastest[op].max(note.step[op]), ROOM)
}

/// What an operator is, at eight phases.
trait Wave<E: Eight> {
    fn at(&self, at: usize, phase: E::Whole) -> E;
}

struct Sine;

impl<E: Eight> Wave<E> for Sine {
    #[inline(always)]
    fn at(&self, _: usize, phase: E::Whole) -> E {
        sine(halves::<E>(phase))
    }
}

/// A table, from between the two frames it is at.
struct Table<'a, E> {
    bank: &'a Bank,
    level: usize,
    /// Which frame, and whether it stays there.
    place: Way<E>,
    still: bool,
}

impl<E: Eight> Wave<E> for Table<'_, E> {
    #[inline(always)]
    fn at(&self, at: usize, phase: E::Whole) -> E {
        let last = (self.bank.frames() - 1) as f32;
        let place = self.place.at(at);
        let first = place.each()[0].clamp(0.0, last);
        let frame = first as usize;
        let a = self.bank.frame(self.level, frame);
        if self.still && first == frame as f32 {
            return bank::read(a, phase);
        }
        let b = self.bank.frame(self.level, frame + 1);
        bank::between(a, b, place - E::all(frame as f32), phase)
    }
}

/// A table, from between whichever two frames each of the samples is at.
struct Wandering<'a> {
    wander: Wander<'a>,
    /// In frames from the first.
    place: &'a Line,
}

impl<E: Eight> Wave<E> for Wandering<'_> {
    #[inline(always)]
    fn at(&self, at: usize, phase: E::Whole) -> E {
        let (frames, along) = self.wander.at(get::<E>(self.place, at), 1.0);
        frames.read(along, phase)
    }
}

/// What a sine comes to on the average over the last sample, in which it has been
/// pushed to `now` by `more` turns besides the `step` that it goes by itself.
/// Where it goes slowly that is as good as what it is; where it is pushed so hard
/// that there are not the samples to show it, there is less of it the faster it
/// goes, and less that comes back as another tone. By itself it is on time; how
/// far it is pushed is half a sample old.
#[inline(always)]
pub(super) fn over<E: Eight>(now: E::Whole, more: E, step: E) -> E {
    let middle = now - as_phase::<E>(more * E::all(0.5 * TURN));
    sine(halves::<E>(middle)) * left_of_sine(step + more)
}

/// What to turn a sine up by that comes from [`over`], for it to be as loud as any
/// other when nothing pushes it.
pub(super) fn made_up(step: f32) -> f32 {
    1.0 / left_of_sine(Loops::all(step.abs().min(0.5))).each()[0]
}

/// A sine that something pushes: see [`over`].
struct Averaged<'a, E> {
    more: &'a Line,
    step: E,
}

impl<E: Eight> Wave<E> for Averaged<'_, E> {
    #[inline(always)]
    fn at(&self, at: usize, phase: E::Whole) -> E {
        over::<E>(phase, get(self.more, at), self.step)
    }
}

/// The samples of a sine whose phase is pushed, as [`make`] would have them made.
/// `last` is how far it was pushed at the sample before.
#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn swept<E: Eight>(
    run: &Run<E>,
    pushed: &mut Pushed,
    from: &Pushes<'_, E>,
    (step, last): (f32, &mut f32),
    level: Way<E>,
    start: usize,
    n: usize,
    out: &mut Line,
) {
    for at in eights(start, n) {
        put_pushed(pushed, at, from.at(at));
    }
    pushed[start] = *last;
    for at in eights(start, n) {
        let push = E::of(pushed[at + 1..at + 9].try_into().expect("eight"));
        let now = run.at(at) + as_phase(push);
        let more = between(pushed, at);
        put(out, at, over::<E>(now, more, E::all(step)) * level.at(at));
    }
    out[..start].fill(0.0);
    *last = pushed[n];
}

/// Where the phases of [`make`] come from: nothing pushes them, or they have
/// been worked out already.
const STEADY: u8 = 0;
const KEPT: u8 = 1;
/// And what is done to the level: nothing, or it is moved, or made.
const LEVEL: u8 = 0;
const MOVED: u8 = 1;
const MADE: u8 = 2;

/// The samples of an operator over a tick.
#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn make<E: Eight, W: Wave<E>, const PHASE: u8, const LOUD: u8>(
    wave: &W,
    run: &Run<E>,
    kept: &Phases,
    from: &Pushes<'_, E>,
    level: Way<E>,
    start: usize,
    n: usize,
    out: &mut Line,
) {
    for at in eights(start, n) {
        let phase = match PHASE {
            STEADY => run.at(at),
            _ => get_phase::<E>(kept, at),
        };
        let y = wave.at(at, phase) * level.at(at);
        let y = match LOUD {
            LEVEL => y,
            MOVED => y * (from.at(at).within(-UP, UP) + E::all(1.0)),
            _ => y * from.at(at).within(-UP, UP),
        };
        put(out, at, y);
    }
    out[..start].fill(0.0);
}

/// One operator that is in no loop, over a whole tick. `LED` is whether anything
/// pushes it that is not in the matrix.
#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn straight<E: Eight, const LED: bool>(
    op: usize,
    plan: &Plan,
    common: &Common,
    note: &mut Note,
    state: &mut State,
    s: Strand,
    n: usize,
    k: usize,
    desk: &mut Desk,
) {
    let start = note.start;
    let step = step_of(note, op, s);
    let by = turns(step);
    let begins = state.phase[op].wrapping_sub(by.wrapping_mul(start as u32));
    state.phase[op] = begins.wrapping_add(by.wrapping_mul(n as u32));
    let pushers = plan.before[op] & common.matrix[op];
    let there = desk.there[k] & pushers;
    let mode = match pushers {
        0 => Mode::Phase,
        _ => common.modes[op],
    };
    let raised = LED && has(common.raised, op) && !note.quick.full.silent(op);
    if (note.level.silent(op) && !raised) || (mode == Mode::Ring && there == 0) {
        (state.last[0][op], state.last[1][op]) = (0.0, 0.0);
        state.pushed[op] = 0.0;
        return;
    }
    let (mut soft, mut loud) = (note.level.from[op], note.level.to[op]);
    let times = times_of(mode, step);
    let (others, out) = Others::and_one(&mut desk.out[k], op);
    let mut from = Pushes::<E>::none();
    from.fill(op, there, times, note, others, n);
    let mut led = Kinds::default();
    // How far on the pitch has pushed it by the end of the tick, which is in `from`
    // until then and in its phase after it.
    let mut on = 0.0;
    if LED {
        let ends = Ends {
            ops: others,
            there: desk.there[k],
            filter: &note.quick.behind,
            waves: &desk.room.waves,
            place: s.note.into(),
        };
        let bent = &mut desk.bent[k];
        led = gather::<E>(op, there, common, note, ends, n, &mut desk.lines, bent);
        if led.cells {
            from.and(&desk.lines.cells, times);
        }
        if led.depth {
            let push = &mut desk.lines.push;
            for at in eights(start, n) {
                put(push, at, from.at(at) * get(&bent.times, at));
            }
            from.count = 0;
            from.and(&desk.lines.push, 1.0);
        }
        if mode == Mode::Phase {
            // Then these are only one push more.
            if led.turns {
                from.and(&desk.lines.turns, TURN);
                led.turns = false;
            }
            let Bent { gone, most, .. } = &desk.bent[k];
            if led.pitch && step * most <= ROOM {
                from.and(gone, step * TURN);
                on = gone[n - 1] * (step * TURN);
                let gone = as_phase(E::all(on));
                state.phase[op] = state.phase[op].wrapping_add(gone.each()[0]);
                led.pitch = false;
            }
        }
        if raised {
            let (gain, full) = (E::all(note.quick.gain[op]), &note.quick.full);
            let full = Way::<E>::new(full.from[op], full.to[op], start, n);
            let knob = &note.quick.level;
            let knob = Way::<E>::new(knob.from[op], knob.to[op], start, n);
            let level = Way::<E>::new(soft, loud, start, n);
            let to = &mut desk.lines.level;
            for at in eights(start, n) {
                let more = match led.level {
                    true => stronger(knob.at(at), get(to, at), gain) * full.at(at),
                    false => E::all(0.0),
                };
                put(to, at, level.at(at) + more);
            }
            (soft, loud) = (1.0, 1.0);
        }
    }
    let run = Run::<E>::new(begins, by);
    let kept = &mut desk.kept;
    let pushed = from.count > 0 && matches!(mode, Mode::Phase | Mode::Frequency);
    let bends = pushed || led.turns || led.pitch;
    let bank = common.banks[op];
    let up = match bends && bank.is_none() {
        true => made_up(step),
        false => 1.0,
    };
    let level = Way::<E>::new(soft * up, loud * up, start, n);
    if LED && (led.turns || led.pitch) {
        let (bent, own) = (&desk.bent[k], E::all(step));
        // Where that would be quicker than there is room for, it is sample by sample
        // that it goes no further; and so it is with what pushes a frequency.
        let beyond = led.pitch && step * bent.most > ROOM;
        let sums = beyond || (pushed && mode == Mode::Frequency);
        let mut gone = 0u32;
        for at in eights(start, n) {
            let mut phase = run.at(at);
            let mut more = E::all(0.0);
            let mut push = match pushed {
                true => from.at(at),
                false => E::all(0.0),
            };
            if led.pitch && !beyond {
                phase = phase + as_phase(get::<E>(&bent.gone, at) * own * E::all(TURN));
                more = (get::<E>(&bent.ratio, at) - E::all(1.0)) * own;
            }
            if sums {
                let mut on = E::Whole::all(0);
                let ratio = match led.pitch {
                    true => get(&bent.ratio, at),
                    false => E::all(1.0),
                };
                if beyond {
                    on = further(own, ratio);
                    more = on.real() * E::all(1.0 / WHOLE);
                }
                if mode == Mode::Frequency {
                    let push = (push * ratio).within(-120.0 * TURN, 120.0 * TURN);
                    on = on + as_phase(push);
                    more = more + push * E::all(1.0 / TURN);
                }
                let mut so_far = on.each();
                // Nothing goes anywhere before the note begins.
                so_far[..start.saturating_sub(at)].fill(0);
                for x in &mut so_far {
                    gone = gone.wrapping_add(*x);
                    *x = gone;
                }
                phase = phase + E::Whole::of(&so_far);
            }
            if mode == Mode::Frequency {
                push = E::all(0.0);
            }
            if led.turns {
                push = push + get::<E>(&desk.lines.turns, at) * E::all(TURN);
            }
            let push = push.within(-120.0 * TURN, 120.0 * TURN);
            put_phase::<E>(kept, at, phase + as_phase(push));
            put_pushed(&mut desk.pushed, at, push);
            put(&mut desk.lines.more, at, more);
        }
        desk.pushed[start] = state.pushed[op];
        for at in eights(start, n) {
            let more = &mut desk.lines.more;
            put(more, at, get::<E>(more, at) + between(&desk.pushed, at));
        }
        state.pushed[op] = desk.pushed[n];
        if led.pitch && !beyond {
            // As it was rounded for the last sample.
            let last = E::all(bent.gone[n - 1]) * own * E::all(TURN);
            gone = gone.wrapping_add(as_phase(last).each()[0]);
        }
        state.phase[op] = state.phase[op].wrapping_add(gone);
    } else if bends && mode == Mode::Frequency {
        // The one sum that is over time.
        let mut gone = 0u32;
        for at in eights(start, n) {
            let push = from.at(at).within(-120.0 * TURN, 120.0 * TURN);
            put(&mut desk.lines.more, at, push * E::all(1.0 / TURN));
            let mut so_far = as_phase(push).each();
            for x in &mut so_far {
                gone = gone.wrapping_add(*x);
                *x = gone;
            }
            put_phase::<E>(kept, at, run.at(at) + E::Whole::of(&so_far));
        }
        state.phase[op] = state.phase[op].wrapping_add(gone);
    } else if bends && bank.is_some() {
        for at in eights(start, n) {
            put_phase::<E>(kept, at, run.at(at) + as_phase(from.at(at)));
        }
    }
    if !(LED && (led.turns || led.pitch) || pushed && mode == Mode::Phase) {
        state.pushed[op] = 0.0;
    }
    let sine = Averaged {
        more: &desk.lines.more,
        step: E::all(step),
    };
    macro_rules! made {
        ($wave:expr, $phase:ident, $loud:ident) => {
            make::<E, _, $phase, $loud>($wave, &run, kept, &from, level, start, n, out)
        };
    }
    match bank {
        None if LED && (led.turns || led.pitch) => match mode {
            Mode::Phase | Mode::Frequency => made!(&sine, KEPT, LEVEL),
            Mode::Amplitude => made!(&sine, KEPT, MOVED),
            Mode::Ring => made!(&sine, KEPT, MADE),
        },
        None => match mode {
            Mode::Phase if bends => {
                let steps = (step, &mut state.pushed[op]);
                swept::<E>(&run, &mut desk.pushed, &from, steps, level, start, n, out);
                state.pushed[op] -= on;
            }
            Mode::Frequency if bends => made!(&sine, KEPT, LEVEL),
            Mode::Phase | Mode::Frequency => made!(&Sine, STEADY, LEVEL),
            Mode::Amplitude => made!(&Sine, STEADY, MOVED),
            Mode::Ring => made!(&Sine, STEADY, MADE),
        },
        Some(bank) => {
            let fastest = match bends {
                true => speed::<E>(kept, start, n),
                false => step.abs(),
            };
            note.fastest[op] = note.fastest[op].max(fastest);
            let last = (bank.frames() - 1) as f32;
            let (a, b) = (note.place.from[op], note.place.to[op]);
            let level_of = level_of(bank, note, op);
            // These are not kept where nothing moves them.
            if LED && !bends && led.place {
                for at in eights(start, n) {
                    put_phase::<E>(kept, at, run.at(at));
                }
            }
            if LED && led.place {
                let place = &mut desk.lines.place;
                let way = Way::<E>::new(a, b, start, n);
                for at in eights(start, n) {
                    let x = (way.at(at) + get(place, at)).within(0.0, 1.0);
                    put(place, at, x * E::all(last));
                }
                let wave = Wandering {
                    wander: Wander::new(bank, [level_of; 8]),
                    place: &desk.lines.place,
                };
                match mode {
                    Mode::Phase | Mode::Frequency => made!(&wave, KEPT, LEVEL),
                    Mode::Amplitude => made!(&wave, KEPT, MOVED),
                    Mode::Ring => made!(&wave, KEPT, MADE),
                }
            } else {
                let wave = Table {
                    bank,
                    level: level_of,
                    place: Way::new(a * last, b * last, start, n),
                    still: a == b,
                };
                match mode {
                    Mode::Phase | Mode::Frequency if bends => made!(&wave, KEPT, LEVEL),
                    Mode::Amplitude if LED && bends => made!(&wave, KEPT, MOVED),
                    Mode::Ring if LED && bends => made!(&wave, KEPT, MADE),
                    Mode::Phase | Mode::Frequency => made!(&wave, STEADY, LEVEL),
                    Mode::Amplitude => made!(&wave, STEADY, MOVED),
                    Mode::Ring => made!(&wave, STEADY, MADE),
                }
            }
        }
    }
    if raised {
        for at in eights(start, n) {
            put(out, at, get::<E>(out, at) * get(&desk.lines.level, at));
        }
    }
    (state.last[0][op], state.last[1][op]) = (out[n - 1], out[n - 2]);
    desk.there[k] |= 1 << op;
}

/// Which kinds of push there is anything of.
#[derive(Clone, Copy, Default)]
struct Kinds {
    turns: bool,
    pitch: bool,
    level: bool,
    place: bool,
    depth: bool,
    cells: bool,
}

/// What pushes `op` that is not in the matrix, for one strand: a line of each kind.
/// `there` is who does push it in the matrix.
#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn gather<E: Eight>(
    op: usize,
    there: u8,
    common: &Common,
    note: &Note,
    ends: Ends<'_>,
    n: usize,
    lines: &mut Lines,
    bent: &mut Bent,
) -> Kinds {
    let (wires, quick) = (common.wires.to(op), &note.quick);
    let when = (note.start, n);
    let by = |what: Push| {
        let wires = wires.iter().filter(|w| w.what == what);
        wires.fold(0, |all, w| all | 1u32 << w.id)
    };
    let mut any = Kinds {
        turns: add_up::<E>(wires, Push::Turns, quick, ends, when, &mut lines.turns),
        level: add_up::<E>(wires, Push::Level, quick, ends, when, &mut lines.level),
        place: add_up::<E>(wires, Push::Place, quick, ends, when, &mut lines.place),
        ..Kinds::default()
    };
    let pitch = by(Push::Pitch);
    if pitch != 0 {
        if bent.pitch.by != pitch {
            let any = add_up::<E>(wires, Push::Pitch, quick, ends, when, &mut bent.ratio);
            bent.pitch = Shared { by: pitch, any };
            if any {
                further_and_further::<E>(when, bent);
            }
        }
        any.pitch = bent.pitch.any;
    }
    if there == 0 {
        return any;
    }
    let depth = Way::<E>::new(quick.depth[0], quick.depth[1], when.0, n);
    let push = by(Push::Depth);
    if push != 0 {
        if bent.depth.by != push {
            let any = add_up::<E>(wires, Push::Depth, quick, ends, when, &mut bent.times);
            bent.depth = Shared { by: push, any };
            for at in eights(when.0, n).filter(|_| any) {
                let is = depth.at(at);
                let to = (is + get(&bent.times, at)).within(0.0, 2.0);
                put(&mut bent.times, at, to / is);
            }
        }
        any.depth = bent.depth.any;
    }
    for (k, wire) in wires.iter().enumerate() {
        // The first that goes to a knob sees to all that do.
        let first = !wires[..k].iter().any(|w| w.what == wire.what);
        let Push::Cell(by) = wire.what else {
            continue;
        };
        let to = &mut lines.push;
        if !first || !has(there, by.into()) || !add_up::<E>(wires, wire.what, quick, ends, when, to)
        {
            continue;
        }
        let id = usize::from(wire.id);
        let knob = Way::<E>::new(quick.cells[0][id], quick.cells[1][id], when.0, n);
        let y = ends.ops.of(by.into());
        let sent = E::all(common.sent[usize::from(by)]);
        for at in eights(when.0, n) {
            let is = knob.at(at);
            let to = (is + get(&lines.push, at)).within(-1.0, 1.0);
            let more = (index_of(to) - index_of(is)) * depth.at(at) * get(y, at) * sent;
            let so_far = match any.cells {
                true => get(&lines.cells, at),
                false => E::all(0.0),
            };
            put(&mut lines.cells, at, so_far + more);
        }
        any.cells = true;
    }
    any
}

/// The rest of what there is to know of a pitch, once `ratio` has how many octaves
/// higher it is at each sample.
#[inline(always)]
fn further_and_further<E: Eight>((start, n): (usize, usize), bent: &mut Bent) {
    let (mut most, mut gone) = (E::all(0.0), 0.0);
    for at in eights(start, n) {
        let ratio = exp2(get::<E>(&bent.ratio, at).within(-10.0, 10.0));
        put(&mut bent.ratio, at, ratio);
        most = most.most(ratio);
        let mut so_far = (ratio - E::all(1.0)).each();
        so_far[..start.saturating_sub(at)].fill(0.0);
        for x in &mut so_far {
            gone += *x;
            *x = gone;
        }
        put(&mut bent.gone, at, E::of(&so_far));
    }
    bent.most = most.each().iter().fold(0.0, |a, b| b.max(a));
}

/// How much of a turn an operator of a strand goes in a sample.
#[inline(always)]
pub(super) fn step_of(note: &Note, op: usize, s: Strand) -> f32 {
    note.step[op] * note.apart[s.copy as usize] + note.shift[op]
}

/// What an amount in the matrix, in turns, is times, for what it does.
#[inline(always)]
pub(super) fn times_of(mode: Mode, step: f32) -> f32 {
    match mode {
        Mode::Phase => TURN,
        Mode::Frequency => TURN * FASTER * step,
        Mode::Amplitude | Mode::Ring => 1.0 / MOST_TURNS,
    }
}

/// The fastest a phase goes from one sample to the next, in turns.
#[inline(always)]
fn speed<E: Eight>(phases: &mut Phases, start: usize, n: usize) -> f32 {
    phases[n] = phases[n - 1];
    let mut most = E::all(0.0);
    for at in eights(start, n) {
        let next = E::Whole::of(phases[at + 1..at + 9].try_into().expect("eight"));
        let gone = next - get_phase::<E>(phases, at);
        most = most.most(gone.real().abs());
    }
    most.top() / WHOLE
}
