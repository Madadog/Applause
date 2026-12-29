//! **The wavetable module, and the analog one**, which is the same thing with
//! four waves everybody knows for a table and a second look at the saw to make
//! a pulse of it.
//!
//! A strand reads the level of its table that has as many harmonics as fit at
//! the speed it goes, and one that is pushed at the fastest it has gone lately
//! ([`ready`]). One that is warped goes fast here and slow there: that one finds
//! its level again at every sample, and has as many harmonics as fit just there.
//! Where in the table it is decides how: at one frame, somewhere between two for
//! the whole tick, or going through them, in which case the two are looked for at
//! every sample. The last is also what happens when another oscillator pushes the
//! position: that is as exact as the slow way, whatever the speed.
//!
//! Between the phase and the table come the warps ([`super::warps`]). Where one
//! stretch of a warp gives way to another there are jumps and corners. They are
//! known before they happen, so what a perfect filter would have made of them
//! is put in their place ([`mend`]), four samples long, as for the edges of the
//! PolySynth's waves.

use std::num::Wrapping;
use std::sync::LazyLock;

use super::frames::Made;
use super::kernel::{self, pushed, Group, Job, Osc, Pushes, Shared};
use super::params::Module;
use super::rows::{as_phase, halves, round, Bits, Row, Rows, Stretch, Way, GROUP};
use super::warps::{self, Kind};
use crate::parts::bank::{self, Bank, Frames, Loud, Partials, Rung, Wander};
use crate::parts::joins::{corner, jump, side, turned, REACH};
use crate::parts::wide::{apart, Eight, EightWhole, JUST_UNDER};

/// How far each warp went a sample ago.
pub const KEEPS: usize = 2;

/// Turns a sample above which there is no room for a harmonic.
const ROOM: f32 = 0.5;
/// The same for a harmonic that only goes so fast for a moment, times how many
/// samples a tick has, and the most it may be: what is over the song's own rate is
/// only there to be filtered out again, and is as well left out. The first is for
/// a wave that gets faster and slower by degrees, of which a little may fold back
/// to where nobody hears it, and the second for one with corners, that has more to
/// fold back.
const FOR_A_MOMENT: [(f32, f32); 2] = [(16.0, 0.65), (12.8, ROOM)];
/// One that is pushed goes fast and slow in turn. If it has come round, where it
/// goes fastest, in no more than so many samples there is no time to go from level
/// to level, and it is read throughout as if it were as fast as that. One that
/// takes longer is read as if it never went slower than that part of its fastest.
const HURRIED: f32 = 16.0;
/// How much of the way between two frames a stepped position spends on it.
const STEEP: f32 = 0.08;

/// How a group reads its table in this tick.
pub struct Ready<'a> {
    bank: &'a Bank,
    made: [Option<Made>; GROUP],
    how: How,
    frames: Option<Frames<'a>>,
    along: Way,
    wander: Option<Wander<'a>>,
    place: Way,
    /// The analog module's saw, and whether its shape is that at least throughout,
    /// and whether at most.
    only: Option<Frames<'a>>,
    saw: bool,
    plain: bool,
    /// One over how many turns a sample a harmonic may go for a moment.
    room: f32,
    /// What changes at each of the joins of the only warp there is, for a wave that
    /// goes round once in a sample, and at how many of them that is known.
    changes: [[Row; 3]; 2],
    known: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum How {
    First,
    Between,
    Wander,
}

impl<'a> Ready<'a> {
    /// The table itself.
    pub fn bank(&self) -> &'a Bank {
        self.bank
    }

    /// The analog module's saw as it is read in this tick, and whether its waves are
    /// made of nothing else.
    pub fn saw(&self) -> Option<(Frames<'a>, bool)> {
        self.only.map(|only| (only, self.saw))
    }

    /// What each strand reads throughout this tick, if that is the same from its first
    /// sample to its last: it is not for a wave that is going through its frames.
    #[inline(always)]
    pub fn held<E: Eight>(&self, osc: &Osc, shared: &Shared) -> Option<Held<'a>> {
        let still = |x: E| Way::new(x, x, 0, 1);
        let mut held = Held {
            frames: self.frames.or(self.only)?,
            along: None,
            less: None,
        };
        if osc.module == Module::Analog {
            if self.saw && self.plain {
                return Some(held);
            }
            if !shared.x[0].still() {
                return None;
            }
            let (low, high) = shared.x[0].reach(0, 0);
            if low >= SAW - HAIR && high <= SAW + HAIR {
                held.frames = self.only?;
                return Some(held);
            }
            // As `Basic` has it.
            let shape = shared.x[0].at::<E>(0) * E::all(3.0);
            if !self.saw {
                let (frames, along) = self.wander.as_ref()?.at(shape, 1.0);
                (held.frames, held.along) = (frames, Some(still(along)));
            }
            if !self.plain {
                let mut much = Row::NONE;
                much.set((shape - E::all(2.0)).within(0.0, 1.0));
                held.less = Some((self.only?, much, shared.x[1]));
            }
            return Some(held);
        }
        match self.how {
            How::First => {}
            How::Between => held.along = Some(self.along),
            How::Wander => return None,
        }
        Some(held)
    }

    pub fn new(module: Module, bank: &'a Bank, made: [Option<&Made>; GROUP]) -> Self {
        let table = module == Module::Table;
        Self {
            bank,
            made: made.map(|m| m.copied().filter(|_| table)),
            how: How::First,
            frames: None,
            along: Way::default(),
            wander: None,
            place: Way::default(),
            only: None,
            saw: false,
            plain: false,
            room: 1.0 / ROOM,
            changes: [[Row::NONE; 3]; 2],
            known: 0,
        }
    }
}

/// What eight strands read all through a tick ([`Ready::held`]).
pub struct Held<'a> {
    pub frames: Frames<'a>,
    /// How far each is from the first of its two to the second, if there are two.
    pub along: Option<Way>,
    /// A pulse is a saw less another: that one, how much of it, and how far ahead it is.
    pub less: Option<(Frames<'a>, Row, Way)>,
}

/// Whether the warps have an oscillator go through its table faster here and slower
/// there.
fn uneven(osc: &Osc) -> bool {
    osc.warps.iter().any(|k| k.turns())
}

/// Find out where in its table each strand is to be read.
#[inline(always)]
pub fn ready<E: Eight>(
    osc: &Osc,
    group: &mut Group<'_>,
    shared: &Shared,
    used: u16,
    start: usize,
    n: usize,
) {
    let bank = match osc.module {
        Module::Table => group.ready.bank,
        Module::Analog => basics(),
        _ => return,
    };
    let level = |l: usize| bank.level(group.fastest.0[l], ROOM);
    let uneven = uneven(osc);
    let ready = &mut group.ready;
    let cornered = osc.warps.iter().any(|k| k.turns() && !k.smooth());
    let (room, most) = FOR_A_MOMENT[usize::from(cornered)];
    ready.room = 1.0 / (room / n as f32).min(most);
    let wander = || match uneven {
        true => Wander::whole(bank),
        false => Wander::new(bank, std::array::from_fn(level)),
    };
    if osc.module == Module::Analog {
        let wander = wander();
        (ready.wander, ready.only) = (Some(wander), Some(wander.at(E::all(2.0), 1.0).0));
        if used & pushed::own(0) == 0 {
            // A hair either way is neither.
            let (low, high) = shared.x[0].reach(start, n);
            (ready.saw, ready.plain) = (low >= SAW - 1e-4, high <= SAW + 1e-4);
        }
        return;
    }
    if ready.made.iter().all(|m| m.is_some()) {
        let each = ready.made.map(|m| m.unwrap_or_default());
        // SAFETY: what they point at is not touched before the tick is over.
        let frames = unsafe {
            Frames::at(
                each.map(|m| m.points[0]),
                each.map(|m| m.points[1]),
                each.map(|m| m.size),
            )
        };
        let [a, b] = [0, 1].map(|end| Row(each.map(|m| m.along[end])));
        ready.along = Way::new(a.get::<E>(), b.get::<E>(), start, n);
        (ready.how, ready.frames) = (How::Between, Some(frames));
        return;
    }
    let last = (bank.frames() - 1) as f32;
    let x = &shared.x[0];
    let fan = group.off.get::<E>() * shared.fan.get();
    let ends = [
        (x.at::<E>(start) - x.by::<E>() + fan).within(0.0, 1.0) * E::all(last),
        (x.at::<E>(n - 1) + fan).within(0.0, 1.0) * E::all(last),
    ];
    let pushed = used & pushed::own(0) != 0;
    let [a, b] = ends.map(E::each);
    let still = !pushed && a == b;
    if last == 0.0 || (still && a.iter().all(|x| x.fract() == 0.0)) {
        let which = a.map(|a| (a as usize, a as usize));
        (ready.how, ready.frames) = (How::First, Some(frames_of(bank, which, uneven, level)));
        return;
    }
    // Between the same two from one end to the other?
    let low: [f32; GROUP] = std::array::from_fn(|l| a[l].min(b[l]).floor());
    let same = (0..GROUP).all(|l| a[l].max(b[l]) <= low[l] + 1.0);
    if pushed || osc.stepped || !same {
        ready.how = How::Wander;
        ready.wander = Some(wander());
        let far = E::all(last);
        let [a, b] = [x.at::<E>(start) - x.by::<E>(), x.at::<E>(n - 1)];
        ready.place = Way::new((a + fan) * far, (b + fan) * far, start, n);
        return;
    }
    let which = low.map(|f| (f as usize, f as usize + 1));
    let low = E::of(&low);
    ready.along = Way::new(ends[0] - low, ends[1] - low, start, n);
    (ready.how, ready.frames) = (How::Between, Some(frames_of(bank, which, uneven, level)));
}

/// Those two frames for each: all of them, or one level.
fn frames_of<'a>(
    bank: &'a Bank,
    which: [(usize, usize); GROUP],
    whole: bool,
    level: impl Fn(usize) -> usize,
) -> Frames<'a> {
    if whole {
        return Frames::whole(bank, which);
    }
    Frames::new(std::array::from_fn(|l| {
        let (a, b) = which[l];
        (bank.frame(level(l), a), bank.frame(level(l), b))
    }))
}

/// Something that can be read at a phase.
trait Wave<E: Eight>: Copy {
    fn at(&self, t: usize, phase: E::Whole) -> E;
    /// The level to read where so much of a turn goes by in a sample, over how
    /// much of one may, for a harmonic.
    fn level(&self, speed: E) -> Rung<E>;
    /// What is `x` round at that level, or if `BLEND` between that one and the
    /// next, whichever way it is on the way to.
    fn fit<const BLEND: bool>(&self, t: usize, x: E, level: Rung<E>) -> E;
    /// And how steep it is there, and how much steeper it gets, for a turn.
    fn steep<const BLEND: bool>(&self, t: usize, x: E, level: Rung<E>) -> [E; 3];
}

#[derive(Clone, Copy)]
pub struct First<'a>(Frames<'a>);

impl<E: Eight> Wave<E> for First<'_> {
    #[inline(always)]
    fn at(&self, _: usize, phase: E::Whole) -> E {
        self.0.first(phase)
    }
    #[inline(always)]
    fn fit<const BLEND: bool>(&self, _: usize, x: E, level: Rung<E>) -> E {
        self.0.fit_first::<E, BLEND>(x, level)
    }
    #[inline(always)]
    fn level(&self, speed: E) -> Rung<E> {
        self.0.level(speed)
    }
    #[inline(always)]
    fn steep<const BLEND: bool>(&self, _: usize, x: E, level: Rung<E>) -> [E; 3] {
        self.0.fit_steep_first::<E, BLEND>(x, level)
    }
}

#[derive(Clone, Copy)]
pub struct Between<'a>(Frames<'a>, Way);

impl<E: Eight> Wave<E> for Between<'_> {
    #[inline(always)]
    fn at(&self, t: usize, phase: E::Whole) -> E {
        self.0.read(self.1.at(t), phase)
    }
    #[inline(always)]
    fn fit<const BLEND: bool>(&self, t: usize, x: E, level: Rung<E>) -> E {
        self.0.fit::<E, BLEND>(self.1.at(t), x, level)
    }
    #[inline(always)]
    fn level(&self, speed: E) -> Rung<E> {
        self.0.level(speed)
    }
    #[inline(always)]
    fn steep<const BLEND: bool>(&self, t: usize, x: E, level: Rung<E>) -> [E; 3] {
        self.0.fit_steep::<E, BLEND>(self.1.at(t), x, level)
    }
}

#[derive(Clone, Copy)]
pub struct Wandering<'a> {
    wander: Wander<'a>,
    place: Way,
    push: Option<&'a Rows>,
    far: f32,
    steps: f32,
}

impl Wandering<'_> {
    #[inline(always)]
    fn frames<E: Eight>(&self, t: usize) -> (Frames<'_>, E) {
        let place = self.place.at::<E>(t);
        let place = match self.push {
            Some(push) => place + push[t].get::<E>() * E::all(self.far),
            None => place,
        };
        self.wander.at(place, self.steps)
    }
}

impl<E: Eight> Wave<E> for Wandering<'_> {
    #[inline(always)]
    fn at(&self, t: usize, phase: E::Whole) -> E {
        let (frames, along) = self.frames::<E>(t);
        frames.read(along, phase)
    }
    #[inline(always)]
    fn fit<const BLEND: bool>(&self, t: usize, x: E, level: Rung<E>) -> E {
        let (frames, along) = self.frames::<E>(t);
        frames.fit::<E, BLEND>(along, x, level)
    }
    #[inline(always)]
    fn level(&self, speed: E) -> Rung<E> {
        self.wander.level(speed)
    }
    #[inline(always)]
    fn steep<const BLEND: bool>(&self, t: usize, x: E, level: Rung<E>) -> [E; 3] {
        let (frames, along) = self.frames::<E>(t);
        frames.fit_steep::<E, BLEND>(along, x, level)
    }
}

/// What the warps have made of the phases, for whoever reads a wave there.
#[derive(Clone, Copy)]
struct Bent {
    /// Whether they go round evenly, as they did.
    not: bool,
    /// Whether they get faster and slower by degrees.
    smooth: bool,
    fades: bool,
    joins: bool,
    /// The knobs that say how far the warps go, and whether something pushes each
    /// of those at the speed of sound.
    xs: [usize; 2],
    pushed: [bool; 2],
}

impl Bent {
    fn new(job: &Job<'_, '_>, xs: [usize; 2]) -> Self {
        let warps = job.osc.warps;
        let pushed =
            [0, 1].map(|slot| warps[slot].turns() && job.used & pushed::own(xs[slot]) != 0);
        let any = |of: fn(Kind) -> bool| warps.iter().any(|k| of(*k));
        let quick = job.used & (pushed::TURNS | pushed::FASTER) != 0;
        Self {
            not: !uneven(job.osc),
            smooth: quick || pushed.contains(&true) || any(Kind::smooth),
            fades: any(Kind::fades),
            joins: any(Kind::turns),
            xs,
            pushed,
        }
    }
}

/// The wavetable module, and the analog one, whose knobs are the shape, the
/// pulse's width and how far it is synced.
#[inline(always)]
pub fn make<E: Eight>(job: &mut Job<'_, '_>) {
    let xs = match job.osc.module {
        Module::Analog => [2, 2],
        _ => [1, 2],
    };
    let bent = Bent::new(job, xs);
    if !bent.not {
        apart!(E, bend(job: &mut Job<'_, '_>, bent: Bent));
    }
    if job.osc.module == Module::Analog {
        apart!(E, basic(job: &mut Job<'_, '_>, bent: Bent));
        return;
    }
    match job.g.ready.how {
        How::Wander => apart!(E, wandering(job: &mut Job<'_, '_>, bent: Bent)),
        How::Between => apart!(E, between(job: &mut Job<'_, '_>, bent: Bent)),
        How::First => apart!(E, first(job: &mut Job<'_, '_>, bent: Bent)),
    }
}

/// Whether there is nothing to do but to read a wave.
pub fn plain(osc: &Osc) -> bool {
    matches!(osc.module, Module::Table | Module::Analog) && !uneven(osc)
}

/// Sample `t` of one like that.
#[inline(always)]
pub fn one<E: Eight>(
    osc: &Osc,
    group: &Group<'_>,
    shared: &Shared,
    push: &Pushes,
    used: u16,
    t: usize,
    phase: E::Whole,
) -> E {
    match Reader::new(osc, &group.ready, shared, push, used) {
        Some(wave) => wave.at(t, phase),
        None => E::all(0.0),
    }
}

/// Each way there is to read a table, by itself.
#[inline(always)]
fn first<E: Eight>(job: &mut Job<'_, '_>, bent: Bent) {
    if let Some(Reader::First(wave)) = Reader::of(job) {
        listen::<E, _>(job, &wave, bent);
    }
}
#[inline(always)]
fn between<E: Eight>(job: &mut Job<'_, '_>, bent: Bent) {
    if let Some(Reader::Between(wave)) = Reader::of(job) {
        listen::<E, _>(job, &wave, bent);
    }
}
#[inline(always)]
fn wandering<E: Eight>(job: &mut Job<'_, '_>, bent: Bent) {
    if let Some(Reader::Wandering(wave)) = Reader::of(job) {
        listen::<E, _>(job, &wave, bent);
    }
}
/// The waves of the analog module.
#[inline(always)]
fn basic<E: Eight>(job: &mut Job<'_, '_>, bent: Bent) {
    match Reader::of(job) {
        Some(Reader::First(wave)) => listen::<E, _>(job, &wave, bent),
        Some(Reader::Basic(wave)) => listen::<E, _>(job, &wave, bent),
        _ => {}
    }
}

/// How a group reads its wave throughout a tick, whichever way that is.
#[derive(Clone, Copy)]
pub enum Reader<'a> {
    First(First<'a>),
    Between(Between<'a>),
    Wandering(Wandering<'a>),
    Basic(Basic<'a>),
}

impl<'a> Reader<'a> {
    #[inline(always)]
    fn of<'j: 'a, 'b: 'a>(job: &Job<'j, 'b>) -> Option<Self> {
        Self::new(job.osc, &job.g.ready, job.shared, job.push, job.used)
    }

    /// Once that is [`ready`].
    #[inline(always)]
    pub fn new(
        osc: &Osc,
        ready: &Ready<'a>,
        shared: &Shared,
        push: &'a Pushes,
        used: u16,
    ) -> Option<Self> {
        let own = |k: usize| (used & pushed::own(k) != 0).then_some(&push.own[k]);
        if osc.module == Module::Analog {
            let only = ready.only?;
            if ready.saw && ready.plain {
                return Some(Self::First(First(only)));
            }
            return Some(Self::Basic(Basic {
                wander: ready.wander?,
                only,
                shape: shared.x[0],
                pulse: shared.x[1],
                push: [own(0), own(1)],
                saw: ready.saw,
                plain: ready.plain,
            }));
        }
        Some(match ready.how {
            How::First => Self::First(First(ready.frames?)),
            How::Between => Self::Between(Between(ready.frames?, ready.along)),
            How::Wander => Self::Wandering(Wandering {
                wander: ready.wander?,
                place: ready.place,
                push: own(0),
                far: (ready.bank.frames() - 1) as f32,
                steps: if osc.stepped { STEEP } else { 1.0 },
            }),
        })
    }

    /// The wave at sample `t`.
    #[inline(always)]
    pub fn at<E: Eight>(&self, t: usize, phase: E::Whole) -> E {
        match self {
            Self::First(wave) => wave.at(t, phase),
            Self::Between(wave) => wave.at(t, phase),
            Self::Wandering(wave) => wave.at(t, phase),
            Self::Basic(wave) => wave.at(t, phase),
        }
    }

    /// The same `x` round, how steep it is there and how much steeper it gets, for a
    /// turn: for one that reads the same level throughout.
    #[inline(always)]
    pub fn steep<E: Eight>(&self, t: usize, x: E) -> [E; 3] {
        #[inline(always)]
        fn of<E: Eight, W: Wave<E>>(wave: &W, t: usize, x: E) -> [E; 3] {
            wave.steep::<false>(t, x, wave.level(E::all(0.0)))
        }
        match self {
            Self::First(wave) => of(wave, t, x),
            Self::Between(wave) => of(wave, t, x),
            Self::Wandering(wave) => of(wave, t, x),
            Self::Basic(wave) => of(wave, t, x),
        }
    }

    /// How much there is of each of the two saws in a wave of the analog module, and how
    /// far ahead the second is.
    #[inline(always)]
    pub fn saws<E: Eight>(&self, t: usize) -> ([E; 2], E) {
        let none = E::all(0.0);
        match self {
            Self::Basic(wave) => {
                let (shape, ahead) = wave.parts::<E>(t);
                let first = (shape - E::all(1.0)).within(0.0, 1.0);
                let second = (shape - E::all(2.0)).within(0.0, 1.0);
                ([first, none - second], ahead)
            }
            _ => ([E::all(1.0), none], none),
        }
    }
}

/// How far a warp goes at sample `t`, `x` being its knob.
#[inline(always)]
fn amount<E: Eight>(job: &Job<'_, '_>, x: usize, t: usize) -> E {
    job.x::<E>(x, t).within(-1.0, 1.0)
}

/// Put the phases through the warps there are.
#[inline(always)]
fn bend<E: Eight>(job: &mut Job<'_, '_>, bent: Bent) {
    let (warps, r) = (job.osc.warps, job.r);
    let quick = job.used & (pushed::TURNS | pushed::FASTER) != 0;
    let (mut was, mut known) = (job.g.was.get::<E>(), job.g.known.get::<E>());
    for t in r.from..r.to {
        let phase = job.phases[t].get::<E>();
        let mut step = job.g.step.at::<E>(t);
        if quick {
            // What it has gone since the last sample, if there was one.
            step = step.or(halves::<E>(phase - was) * E::all(0.5), known, E::all(0.5));
            (was, known) = (phase, E::all(1.0));
        }
        job.bench.xs[t].set(round::<E>(phase));
        job.bench.steps[t].set(step);
        job.bench.speed[t].set(step);
        job.bench.near[t] = false;
    }
    if bent.fades {
        job.bench.gain[r.from..r.to].fill(Row::ONES);
    }
    for slot in 0..2 {
        if warps[slot].turns() {
            warp::<E>(job, slot, bent);
        }
    }
}

/// One warp, over all the samples there are.
#[inline(always)]
fn warp<E: Eight>(job: &mut Job<'_, '_>, slot: usize, bent: Bent) {
    let kind = job.osc.warps[slot];
    let (x, pushed) = (bent.xs[slot], bent.pushed[slot]);
    let mut was = job.g.keeps[slot].get::<E>().bits();
    for t in job.r.from..job.r.to {
        let a = amount::<E>(job, x, t);
        let (at, step) = (job.bench.xs[t].get::<E>(), job.bench.speed[t].get::<E>());
        let size = step.abs();
        let to = warps::one(kind, at, a, size);
        let mut speed = step * to.by;
        let mut reach = size;
        if pushed {
            // It also goes somewhere else because the warp does.
            let from = warps::one(kind, at, was, size);
            speed = speed + warps::past(to.x, from.x);
            reach = reach + (a - was).abs();
            was = a;
        }
        if bent.fades {
            let gain = job.bench.gain[t].get::<E>() * warps::loud(kind, at, a);
            job.bench.gain[t].set(gain);
        }
        job.bench.near[t] |= warps::near(kind, at, a, size, reach * E::all(REACH));
        job.bench.xs[t].set(to.x);
        job.bench.speed[t].set(speed);
    }
}

/// Read `wave` where the phases have been put.
#[inline(always)]
fn listen<E: Eight, W: Wave<E>>(job: &mut Job<'_, '_>, wave: &W, bent: Bent) {
    match (bent.not, bent.smooth) {
        (true, _) => {
            for t in job.r.from..job.r.to {
                let y = wave.at(t, job.phases[t].get::<E>());
                job.out[t + 2].set(y);
            }
        }
        (_, true) => unevenly::<E, W, true>(job, wave, bent),
        _ => unevenly::<E, W, false>(job, wave, bent),
    }
    // For the next time round.
    let last = job.r.to - 1;
    for slot in 0..2 {
        if bent.pushed[slot] {
            let a = amount::<E>(job, bent.xs[slot], last);
            job.g.keeps[slot].0 = a.each().map(f32::to_bits);
        }
    }
}

/// The same for one that goes faster here and slower there.
#[inline(always)]
fn unevenly<E: Eight, W: Wave<E>, const BLEND: bool>(job: &mut Job<'_, '_>, wave: &W, bent: Bent) {
    let r = job.r;
    let room = E::all(job.g.ready.room);
    // What is not over in a moment is read as at any other time.
    let (room, least) = match job.used & (pushed::TURNS | pushed::FASTER) != 0 {
        true => {
            let most = job.g.fastest.get::<E>();
            let hurry = (most * E::all(HURRIED)).within(0.0, 1.0);
            let whole = E::all(1.0 / ROOM);
            (room + hurry * (whole - room), hurry * most * whole)
        }
        false => (room, E::all(0.0)),
    };
    for t in r.from..r.to {
        let x = job.bench.xs[t].get::<E>();
        let speed = job.bench.speed[t].get::<E>().abs();
        let level = wave.level((speed * room).most(least));
        let mut y = wave.fit::<BLEND>(t, x, level);
        if bent.fades {
            y = y * job.bench.gain[t].get();
        }
        job.out[t + 2].set(y);
    }
    if !bent.joins {
        return;
    }
    if stands::<E>(job, bent) {
        climb::<E, W>(job, wave, bent);
    } else {
        mend::<E, W, BLEND>(job, wave, bent);
    }
}

/// How a wave is gone through on one side of a join: where, how much of a turn a
/// sample, how much more of one with each sample, and how loud.
#[derive(Clone, Copy)]
struct Side<E> {
    x: E,
    speed: E,
    more: E,
    loud: E,
}

impl<E: Eight> Side<E> {
    #[inline(always)]
    fn through(self, kind: Kind, a: E, step: E) -> Self {
        let to = warps::one(kind, self.x, a, step);
        Self {
            x: to.x,
            speed: self.speed * to.by,
            more: to.more * self.speed * self.speed + to.by * self.more,
            loud: self.loud * warps::loud(kind, self.x, a),
        }
    }
}

/// A join: how many samples past it this is, going up, and how long ago it was,
/// which is not the same where a wave is gone through backwards.
#[derive(Clone, Copy)]
struct Join<E> {
    from: E,
    ago: E,
    ends: [Side<E>; 2],
}

/// Further than anything is done about.
const FAR: f32 = 9.0;

/// Smooth what is left behind where one stretch of a warp gives way to another.
#[inline(always)]
fn mend<E: Eight, W: Wave<E>, const BLEND: bool>(job: &mut Job<'_, '_>, wave: &W, bent: Bent) {
    let zero = E::all(0.0);
    let warps = job.osc.warps;
    let slot = usize::from(!warps[0].turns());
    let alone = !(warps[0].turns() && warps[1].turns()) && warps[slot] != Kind::Steps;
    let still = match job.osc.module {
        Module::Analog => job.used & (pushed::own(0) | pushed::own(1)) == 0,
        _ => job.used & pushed::own(0) == 0,
    };
    if alone && still && !bent.pushed[slot] {
        again::<E, W, BLEND>(job, wave, warps[slot], bent.xs[slot]);
        return;
    }
    let mut all = [Join::nowhere(); 2 * warps::JOINS];
    let mut changes = [[zero; 3]; 2 * warps::JOINS];
    for t in job.r.from..job.r.to {
        if !job.bench.near[t] {
            continue;
        }
        let count = joints::<E>(job, bent, t, &mut all);
        for k in 0..count {
            if all[k].from.abs().any_less(E::all(REACH)) {
                changes[k] = change::<E, W, BLEND>(wave, t, all[k].ends, job.g.ready.room);
            }
        }
        let mut y = job.out[t + 2].get::<E>();
        for k in 0..count {
            let from = all[k].from;
            let d = from.abs();
            if d.any_less(E::all(REACH)) {
                let [by, steeper, more] = changes[k];
                y = y + steeper * corner(d) + side(by * jump(d) + more * turned(d), from);
            }
        }
        job.out[t + 2].set(y);
    }
}

/// The same for a single warp that nothing pushes, on a wave that nothing pushes:
/// what changes at a join is the same whenever that comes by, but for how fast it
/// is gone through, and is found out once in a tick. `x` is the warp's knob.
#[inline(always)]
fn again<E: Eight, W: Wave<E>, const BLEND: bool>(
    job: &mut Job<'_, '_>,
    wave: &W,
    kind: Kind,
    x: usize,
) {
    for t in job.r.from..job.r.to {
        if !job.bench.near[t] {
            continue;
        }
        let at = round::<E>(job.phases[t].get::<E>());
        let a = amount::<E>(job, x, t);
        let size = job.bench.steps[t].get::<E>().abs().within(1e-7, 0.5);
        if job.g.ready.known == 0 {
            let quick = job.used & (pushed::TURNS | pushed::FASTER) != 0;
            let most = if quick {
                job.g.fastest.get::<E>()
            } else {
                size
            };
            learn::<E, W, BLEND>(&mut job.g.ready, wave, t, (kind, a), most);
        }
        let per = E::all(1.0) / size;
        let mut y = job.out[t + 2].get::<E>();
        let changes = &job.g.ready.changes[..job.g.ready.known];
        for (change, place) in changes.iter().zip(warps::places(kind, at, a)) {
            let from = place * per;
            let d = from.abs();
            if d.any_less(E::all(REACH)) {
                let [by, steeper, more] = change;
                let (by, steeper, more) = (by.get::<E>(), steeper.get::<E>(), more.get::<E>());
                let bends = more * size * size * turned(d);
                y = y + steeper * size * corner(d) + side(by * jump(d) + bends, from);
            }
        }
        job.out[t + 2].set(y);
    }
}

/// Find out what changes at the joins of a warp that goes as far as `a`, on a wave
/// that goes round no faster than `most`.
#[inline(always)]
fn learn<E: Eight, W: Wave<E>, const BLEND: bool>(
    ready: &mut Ready<'_>,
    wave: &W,
    t: usize,
    (kind, a): (Kind, E),
    most: E,
) {
    let (zero, one) = (E::all(0.0), E::all(1.0));
    let mut own = [warps::Join::nowhere(); warps::JOINS];
    ready.known = warps::joins(kind, zero, a, most, &mut own).min(ready.changes.len());
    for k in 0..ready.known {
        let mut sides = [[zero; 3]; 2];
        for (side, end) in own[k].ends.iter().enumerate() {
            let level = wave.level(end.by.abs() * most * E::all(ready.room));
            let [y, slope, curve] = wave.steep::<BLEND>(t, end.x, level);
            let curve = curve * end.by * end.by + slope * end.more;
            sides[side] = [y, slope * end.by, curve];
            if kind.fades() && k == 0 {
                let loud = warps::loud(kind, if side == 0 { one } else { zero }, a);
                for x in &mut sides[side] {
                    *x = *x * loud;
                }
            }
        }
        for (n, to) in ready.changes[k].iter_mut().enumerate() {
            to.set(sides[1][n] - sides[0][n]);
        }
    }
}

/// Whether there are steps and no other warp, and the wave stands still on them
/// throughout the tick.
#[inline(always)]
fn stands<E: Eight>(job: &Job<'_, '_>, bent: Bent) -> bool {
    let mut slots = (0..2).filter(|slot| job.osc.warps[*slot].turns());
    let Some(slot) = slots.next() else {
        return false;
    };
    let quick = job.used & (pushed::TURNS | pushed::FASTER) != 0;
    if job.osc.warps[slot] != Kind::Steps || slots.next().is_some() || quick || bent.pushed[slot] {
        return false;
    }
    [job.r.from, job.r.to - 1].iter().all(|t| {
        let a = amount::<E>(job, bent.xs[slot], *t);
        warps::stands(a, job.bench.steps[*t].get::<E>().abs())
    })
}

/// The same for steps and no other warp, where a wave stands still between one
/// and the next: it only jumps, and where from and to need not be asked for as
/// often.
#[inline(always)]
fn climb<E: Eight, W: Wave<E>>(job: &mut Job<'_, '_>, wave: &W, bent: Bent) {
    let slot = usize::from(job.osc.warps[0] != Kind::Steps);
    let (zero, one, reach) = (E::all(0.0), E::all(1.0), E::all(REACH));
    let level = wave.level(zero);
    for t in job.r.from..job.r.to {
        if !job.bench.near[t] {
            continue;
        }
        let x = round::<E>(job.phases[t].get::<E>());
        let a = amount::<E>(job, bent.xs[slot], t);
        let steps = warps::Steady::at(x, a);
        let per = one / job.bench.steps[t].get::<E>().abs().within(1e-7, 0.5);
        let here = job.out[t + 2].get::<E>();
        let mut y = here;
        let (since, until) = ((x - steps.here) * per, (steps.next - x) * per);
        if since.any_less(reach) {
            let before = wave.fit::<false>(t, steps.before, level);
            y = y - (here - before) * jump(since);
        }
        if until.any_less(reach) {
            // The turn's end is the next one's beginning.
            let next = wave.fit::<false>(t, steps.next.where_less(steps.next, one), level);
            y = y + (next - here) * jump(until);
        }
        // The last step of a turn may be over so soon that both its ends are near.
        let since = (x + one - steps.last) * per;
        let until = (one - x) * per;
        if since.any_less(reach) {
            let far = E::all(FAR);
            let since = far.or(since, zero, steps.here);
            let from = wave.fit::<false>(t, steps.late, level);
            let to = wave.fit::<false>(t, steps.last, level);
            y = y - (to - from) * jump(since);
        }
        if until.any_less(reach) {
            let far = E::all(FAR);
            let until = until.or(far, steps.here, (steps.late + steps.last) * E::all(0.5));
            let from = wave.fit::<false>(t, steps.last, level);
            let to = wave.fit::<false>(t, zero, level);
            y = y + (to - from) * jump(until);
        }
        job.out[t + 2].set(y);
    }
}

/// The joins of the warps there are that sample `t` may be near, and how many
/// there are.
#[inline(always)]
fn joints<E: Eight>(
    job: &Job<'_, '_>,
    bent: Bent,
    t: usize,
    all: &mut [Join<E>; 2 * warps::JOINS],
) -> usize {
    let (zero, one) = (E::all(0.0), E::all(1.0));
    let warps = job.osc.warps;
    let mut count = 0;
    let mut x = round::<E>(job.phases[t].get::<E>());
    let (mut speed, mut loud) = (job.bench.steps[t].get::<E>(), one);
    for slot in 0..2 {
        let kind = warps[slot];
        if !kind.turns() {
            continue;
        }
        let (knob, pushed) = (bent.xs[slot], bent.pushed[slot]);
        let a = amount::<E>(job, knob, t);
        let size = speed.abs();
        // Those there are go through this one too.
        for join in &mut all[..count] {
            join.ends[0] = join.ends[0].through(kind, a, size);
            join.ends[1] = join.ends[1].through(kind, a, size);
        }
        let mut own = [warps::Join::nowhere(); warps::JOINS];
        let many = warps::joins(kind, x, a, size, &mut own);
        let mut on = [[zero; 3]; warps::JOINS];
        if pushed && kind != Kind::Steps {
            // It has gone somewhere else itself since the last sample.
            let was = match t > job.r.from {
                true => amount::<E>(job, knob, t - 1),
                false => job.g.keeps[slot].get::<E>().bits(),
            };
            let mut old = [warps::Join::nowhere(); warps::JOINS];
            warps::joins(kind, x, was, size, &mut old);
            for k in 0..many {
                on[k][0] = warps::past(old[k].from, own[k].from);
                on[k][1] = warps::past(own[k].ends[0].x, old[k].ends[0].x);
                on[k][2] = warps::past(own[k].ends[1].x, old[k].ends[1].x);
            }
        }
        let earlier = count;
        for k in 0..many {
            let (earlier, late) = all.split_at_mut(earlier);
            let join = &mut late[k];
            join.is(&own[k], speed, on[k], loud);
            if kind.fades() {
                join.ends[0].loud = loud * warps::loud(kind, one, a);
                join.ends[1].loud = loud * warps::loud(kind, zero, a);
            }
            if !earlier.is_empty() {
                hide(join, earlier, warps[0], kind, k);
            }
            count += 1;
        }
        loud = loud * warps::loud(kind, x, a);
        let to = warps::one(kind, x, a, size);
        (x, speed) = (to.x, speed * to.by);
    }
    count
}

/// How much of a wave changes at a join: by how much it jumps, how much steeper
/// it goes on, for a sample, and how much steeper that gets.
#[inline(always)]
fn change<E: Eight, W: Wave<E>, const BLEND: bool>(
    wave: &W,
    t: usize,
    ends: [Side<E>; 2],
    room: f32,
) -> [E; 3] {
    let a = across::<E, W, BLEND>(wave, t, ends[0], E::all(room));
    let b = across::<E, W, BLEND>(wave, t, ends[1], E::all(room));
    [b[0] - a[0], b[1] - a[1], b[2] - a[2]]
}

impl<E: Eight> Join<E> {
    /// None at all.
    #[inline(always)]
    fn nowhere() -> Self {
        let (zero, far) = (E::all(0.0), E::all(FAR));
        let side = Side {
            x: zero,
            speed: zero,
            more: zero,
            loud: zero,
        };
        Self {
            from: far,
            ago: far,
            ends: [side; 2],
        }
    }

    /// Be one of a warp's own, where `speed` of a turn goes by in a sample. `on` is
    /// how much of one the join does, and how far the wave gets by itself on either
    /// side.
    #[inline(always)]
    fn is(&mut self, join: &warps::Join<E>, speed: E, on: [E; 3], loud: E) {
        let zero = E::all(0.0);
        let speed = speed - on[0];
        let size = speed.abs().within(1e-7, 0.5);
        let from = join.from / size;
        let ago = from.or(zero - from, zero, speed);
        let one = E::all(1.0);
        for k in 0..2 {
            let (to, on) = (join.ends[k], on[1 + k]);
            // Where it was then, or will be; and the end of a turn is still that.
            let x = to.x - ago.within(-REACH, REACH) * on.within(-0.5, 0.5);
            let x = (x + one).or(x, x, zero);
            self.ends[k] = Side {
                x: (x - one).or(x, E::all(JUST_UNDER), x),
                speed: to.by * size + on.or(zero - on, zero, speed),
                more: to.more * size * size,
                loud,
            };
        }
        (self.from, self.ago) = (from, ago);
    }
}

/// Leave out a join of the second warp that is only there if nothing happens
/// before it. `first` and `second` are the warps, and it is the `k`th of its own.
#[inline(always)]
fn hide<E: Eight>(join: &mut Join<E>, earlier: &[Join<E>], first: Kind, second: Kind, k: usize) {
    let far = E::all(FAR);
    let begins = k == 0 || second == Kind::Steps;
    if begins && !first.wraps() && second != Kind::Steps {
        // Its turn begins when the first one's does, and that is known.
        (join.from, join.ago) = (far, far);
        return;
    }
    // What is as far off as another is the same.
    let (times, more) = match begins {
        true => (0.9, 0.0),
        false => (1.0, 0.01),
    };
    if !begins && !first.jumps() {
        return;
    }
    // One that goes on where it was has only the beginning of its turn to be
    // taken for one of the second's.
    let earlier = match first.jumps() || first == Kind::Steps {
        true => earlier,
        false => &earlier[..1],
    };
    for other in earlier {
        let past = other.ago.abs() * E::all(times) + E::all(more);
        let cut = far.or(join.ago, past, join.ago.abs());
        join.from = far.or(join.from, past, join.ago.abs()).or(
            join.from,
            E::all(0.0),
            other.ago * join.ago,
        );
        join.ago = cut.or(join.ago, E::all(0.0), other.ago * join.ago);
    }
}

/// The wave on one side of a join, how steep it is and how much steeper it gets,
/// for a sample.
#[inline(always)]
fn across<E: Eight, W: Wave<E>, const BLEND: bool>(
    wave: &W,
    t: usize,
    side: Side<E>,
    room: E,
) -> [E; 3] {
    let Side {
        x,
        speed,
        more,
        loud,
    } = side;
    let [y, slope, curve] = wave.steep::<BLEND>(t, x, wave.level(speed * room));
    [
        y * loud,
        slope * speed * loud,
        (curve * speed * speed + slope * more) * loud,
    ]
}

// -- the analog one --

/// A sine, a triangle and a saw, all of which begin at nothing and go up.
pub fn basics() -> &'static Bank {
    static BASICS: LazyLock<Bank> = LazyLock::new(|| {
        let of = |level: &dyn Fn(usize) -> f32| -> Partials {
            (1..=1024).map(|k| [0.0, level(k)]).collect()
        };
        let sine = of(&|k| if k == 1 { 1.0 } else { 0.0 });
        let triangle = of(&|k| match k % 4 {
            1 => 1.0 / (k * k) as f32,
            3 => -1.0 / (k * k) as f32,
            _ => 0.0,
        });
        let saw = of(&|k| 1.0 / k as f32);
        Bank::new(&[sine, triangle, saw], 1024, Loud::Alike)
    });
    &BASICS
}

/// By how much its saw jumps.
pub fn jumps() -> f32 {
    // A quarter of the way round it is half of the way down from there to nothing.
    4.0 * bank::read::<f32>(basics().frame(0, 2), Wrapping(1 << 30))
}

/// From a sine by way of a triangle to a saw, and from there to a pulse: the
/// saw less another that is ahead of it by the pulse's width.
#[derive(Clone, Copy)]
pub struct Basic<'a> {
    wander: Wander<'a>,
    only: Frames<'a>,
    shape: Way,
    pulse: Way,
    push: [Option<&'a Rows>; 2],
    /// Whether it is a saw at least throughout, and whether at most.
    saw: bool,
    plain: bool,
}

impl Basic<'_> {
    #[inline(always)]
    fn parts<E: Eight>(&self, t: usize) -> (E, E) {
        let (mut shape, mut wide) = (self.shape.at::<E>(t), self.pulse.at::<E>(t));
        if let Some(push) = self.push[0] {
            shape = shape + push[t].get();
        }
        if let Some(push) = self.push[1] {
            wide = wide + push[t].get();
        }
        (shape * E::all(3.0), wide.within(0.02, 0.98))
    }
}

impl<E: Eight> Wave<E> for Basic<'_> {
    #[inline(always)]
    fn level(&self, speed: E) -> Rung<E> {
        self.wander.level(speed)
    }
    #[inline(always)]
    fn at(&self, t: usize, phase: E::Whole) -> E {
        let (shape, wide) = self.parts::<E>(t);
        let y = match self.saw {
            true => self.only.first(phase),
            false => {
                let (frames, along) = self.wander.at(shape, 1.0);
                frames.read(along, phase)
            }
        };
        if self.plain {
            return y;
        }
        let much = (shape - E::all(2.0)).within(0.0, 1.0);
        y - much * self.only.first(phase + as_phase::<E>(wide))
    }
    #[inline(always)]
    fn fit<const BLEND: bool>(&self, t: usize, x: E, level: Rung<E>) -> E {
        let (shape, wide) = self.parts::<E>(t);
        let y = match self.saw {
            true => self.only.fit_first::<E, BLEND>(x, level),
            false => {
                let (frames, along) = self.wander.at(shape, 1.0);
                frames.fit::<E, BLEND>(along, x, level)
            }
        };
        if self.plain {
            return y;
        }
        let much = (shape - E::all(2.0)).within(0.0, 1.0);
        y - much * self.only.fit_first::<E, BLEND>((x + wide).part(), level)
    }
    #[inline(always)]
    fn steep<const BLEND: bool>(&self, t: usize, x: E, level: Rung<E>) -> [E; 3] {
        let (shape, wide) = self.parts::<E>(t);
        let (frames, along) = self.wander.at(shape, 1.0);
        let mut y = frames.fit_steep::<E, BLEND>(along, x, level);
        let much = (shape - E::all(2.0)).within(0.0, 1.0);
        let late = (x + wide).part();
        let less = self.only.fit_steep::<E, BLEND>(E::all(0.0), late, level);
        for (y, less) in y.iter_mut().zip(less) {
            *y = *y - much * less;
        }
        y
    }
}

/// Where the shape is a saw.
pub const SAW: f32 = 2.0 / 3.0;
/// So near to that either way it is one, if it is only heard and pushes nobody. The knob
/// begins at 0.667, and what is over there of a second saw is sixty decibels down, and
/// costs as much as the first.
const HAIR: f32 = 5e-4;

/// The one underneath: `sort` says which wave ([`Basic`]'s shape, times three,
/// and its width).
#[inline(always)]
pub fn under<E: Eight>(
    sort: &[f32; 2],
    step: &Way,
    keeps: &mut [Bits],
    r: Stretch,
    out: &mut kernel::Made,
) {
    let level = |l: usize| basics().level(step.furthest(l), ROOM);
    let wander = Wander::new(basics(), std::array::from_fn(level));
    let same = |x: f32| {
        let x = E::all(x);
        Way::new::<E>(x, x, 0, 1)
    };
    let (shape, pulse) = (same(sort[0]), same(sort[1]));
    let (only, _) = wander.at(E::all(2.0), 1.0);
    let wave = Basic {
        wander,
        only,
        shape,
        pulse,
        push: [None; 2],
        saw: sort[0] >= SAW,
        plain: sort[0] <= SAW,
    };
    let mut phase = keeps[0].get::<E>();
    for t in r.from..r.to {
        phase = phase + as_phase::<E>(step.at(t));
        out[t + 2].set::<E>(wave.at(t, phase));
    }
    keeps[0].set::<E>(phase);
}
