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
use super::plan::{each, Plan, Step};
use super::round::{round, Member};
use crate::parts::bank::{self, Bank};
use crate::parts::wide::{left_of_sine, on_path, sine, Eight, EightWhole, Loops, Path};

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
        }
    }
}

/// What a strand is between one tick and the next: how far round each operator
/// is, what its last two samples were, and how far it was pushed.
#[derive(Clone, Copy, Debug, Default)]
pub struct State {
    pub phase: [u32; OPS],
    pub last: [[f32; OPS]; 2],
    /// How far the phase of each was pushed at the last sample, in [`TURN`]s.
    pub pushed: [f32; OPS],
}

/// One strand: which note, which of its copies, and whose sum it goes into.
#[derive(Clone, Copy, Debug, Default)]
pub struct Strand {
    pub note: u8,
    pub copy: u8,
    pub into: u8,
}

/// Room to work in.
pub struct Desk {
    /// The phases of one operator, once they have been pushed.
    kept: Phases,
    /// How far each sample of it is pushed, after the last one of the tick before.
    pushed: [f32; LONGEST + 8],
    /// Every operator of every strand of a group.
    pub(super) out: [[Line; OPS]; GROUP],
    /// And whether there is anything in that.
    pub(super) there: [u8; GROUP],
    pub(super) members: [Member; OPS],
    pub(super) push: [[[f32; GROUP]; LONGEST]; OPS],
    pub(super) made: [[[f32; GROUP]; LONGEST]; OPS],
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
    for group in strands.chunks(GROUP) {
        on_path!(
            path,
            group_of(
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
}

#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn group_of<E: Eight>(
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
    for step in plan.steps() {
        match *step {
            Step::Straight(op) => {
                for (k, s) in group.iter().enumerate() {
                    let note = &mut notes[s.note as usize];
                    let state = &mut states[s.note as usize][s.copy as usize];
                    straight::<E>(op, plan, common, note, state, *s, n, k, desk);
                }
            }
            Step::Round(all) => round::<E>(all, plan, common, notes, states, group, n, desk),
        }
    }
    for (k, s) in group.iter().enumerate() {
        let note = &notes[s.note as usize];
        let sum = &mut sums[s.into as usize];
        for op in each(plan.heard & desk.there[k]) {
            for side in 0..1 + usize::from(common.wide) {
                let loud = note.loud[side][s.copy as usize];
                let (from, to) = (note.sides[side].from[op], note.sides[side].to[op]);
                let way = Way::<E>::new(from * loud, to * loud, note.start, n);
                let (y, to) = (&desk.out[k][op], &mut sum[side]);
                for at in eights(note.start, n) {
                    put(to, at, get::<E>(to, at) + get::<E>(y, at) * way.at(at));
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
    fn new(a: f32, b: f32, start: usize, n: usize) -> Self {
        let (a, step) = line(a, b, start, n);
        Self {
            first: E::all(a) + E::of(&ALONG) * E::all(step),
            step,
        }
    }
    #[inline(always)]
    fn at(self, k: usize) -> E {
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
    fn of(self, op: usize) -> &'a Line {
        match self.0.get(op) {
            Some(line) => line,
            None => &self.1[op - self.0.len() - 1],
        }
    }
}

/// All that pushes an operator from before it: how much, and whose samples.
pub(super) struct Pushes<'a, E> {
    /// The first `count` of them, and nothing at all in the others: to fill
    /// them would take longer than what they are for.
    each: [std::mem::MaybeUninit<(Way<E>, &'a Line)>; OPS],
    pub(super) count: usize,
}

impl<'a, E: Eight> Pushes<'a, E> {
    /// None, until they are [`fill`](Self::fill)ed in.
    #[inline(always)]
    pub(super) fn none() -> Self {
        Self {
            each: [const { std::mem::MaybeUninit::uninit() }; OPS],
            count: 0,
        }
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
            // SAFETY: `fill` has written every one before `count`.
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

/// The samples of a sine that is pushed, as [`make`] would have them made. If
/// `FREQUENCY` then that is what is pushed, and `kept` are its phases; or else its
/// phase is.
#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn swept<E: Eight, const FREQUENCY: bool>(
    run: &Run<E>,
    kept: &Phases,
    pushed: &mut [f32; LONGEST + 8],
    from: &Pushes<'_, E>,
    (step, last): (f32, &mut f32),
    level: Way<E>,
    start: usize,
    n: usize,
    out: &mut Line,
) {
    pushed[start & !7] = 0.0;
    for at in eights(start, n) {
        let to: &mut [f32; 8] = (&mut pushed[at + 1..at + 9]).try_into().expect("eight");
        from.at(at).put(to);
    }
    pushed[start] = *last;
    let turn = E::all(1.0 / TURN);
    for at in eights(start, n) {
        let push = |at: usize| E::of(pushed[at..at + 8].try_into().expect("eight"));
        let (more, now) = match FREQUENCY {
            true => (push(at + 1), get_phase::<E>(kept, at)),
            false => (push(at + 1) - push(at), run.at(at) + as_phase(push(at + 1))),
        };
        put(out, at, over::<E>(now, more * turn, E::all(step)) * level.at(at));
    }
    out[..start].fill(0.0);
    *last = if FREQUENCY { 0.0 } else { pushed[n] };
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

/// One operator that is in no loop, over a whole tick.
#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn straight<E: Eight>(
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
    let there = desk.there[k] & plan.before[op];
    let mode = match plan.before[op] {
        0 => Mode::Phase,
        _ => common.modes[op],
    };
    if note.level.silent(op) || (mode == Mode::Ring && there == 0) {
        (state.last[0][op], state.last[1][op]) = (0.0, 0.0);
        state.pushed[op] = 0.0;
        return;
    }
    let times = times_of(mode, step);
    let (others, out) = Others::and_one(&mut desk.out[k], op);
    let mut from = Pushes::<E>::none();
    from.fill(op, there, times, note, others, n);
    let run = Run::<E>::new(begins, by);
    let kept = &mut desk.kept;
    let bends = from.count > 0 && matches!(mode, Mode::Phase | Mode::Frequency);
    let bank = common.banks[op];
    let up = if bends && bank.is_none() { made_up(step) } else { 1.0 };
    let (a, b) = (note.level.from[op] * up, note.level.to[op] * up);
    let level = Way::<E>::new(a, b, start, n);
    if !bends {
        state.pushed[op] = 0.0;
    }
    if bends && mode == Mode::Frequency {
        // The one sum that is over time.
        let mut gone = 0u32;
        for at in eights(start, n) {
            let push = from.at(at).within(-120.0 * TURN, 120.0 * TURN);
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
    macro_rules! made {
        ($wave:expr, $phase:ident, $loud:ident) => {
            make::<E, _, $phase, $loud>($wave, &run, kept, &from, level, start, n, out)
        };
    }
    match bank {
        None => match mode {
            Mode::Phase if bends => {
                let steps = (step, &mut state.pushed[op]);
                swept::<E, false>(&run, kept, &mut desk.pushed, &from, steps, level, start, n, out);
            }
            Mode::Frequency if bends => {
                let steps = (step, &mut state.pushed[op]);
                swept::<E, true>(&run, kept, &mut desk.pushed, &from, steps, level, start, n, out);
            }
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
            let wave = Table {
                bank,
                level: level_of(bank, note, op),
                place: Way::new(a * last, b * last, start, n),
                still: a == b,
            };
            match mode {
                Mode::Phase | Mode::Frequency if bends => made!(&wave, KEPT, LEVEL),
                Mode::Phase | Mode::Frequency => made!(&wave, STEADY, LEVEL),
                Mode::Amplitude => made!(&wave, STEADY, MOVED),
                Mode::Ring => made!(&wave, STEADY, MADE),
            }
        }
    }
    (state.last[0][op], state.last[1][op]) = (out[n - 1], out[n - 2]);
    desk.there[k] |= 1 << op;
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
