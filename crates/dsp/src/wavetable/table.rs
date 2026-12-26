//! **The wavetable module, and the analog one**, which is the same thing with
//! four waves everybody knows for a table and a second look at the saw to make
//! a pulse of it.
//!
//! A strand reads the level of its table that has as many harmonics as fit at
//! the speed it goes, warps and pushes included ([`ready`]). Where in the table
//! it is decides how: at one frame, somewhere between two for the whole tick, or
//! going through them, in which case the two are looked for at every sample.
//! The last is also what happens when another oscillator pushes the position:
//! that is as exact as the slow way, whatever the speed.
//!
//! Between the phase and the table come the warps ([`super::warps`]). One that
//! ends its turn where it did not begin it leaves a jump and a corner; both are
//! known before they happen, so what a perfect filter would have made of them
//! is put in their place ([`mend`]), four samples long, as for the edges of the
//! PolySynth's waves.

use std::sync::LazyLock;

use super::frames::Made;
use super::kernel::{self, pushed, Group, Job, Osc, Shared};
use super::params::Module;
use super::rows::{as_phase, round, Bits, Row, Rows, Stretch, Way, GROUP};
use super::warps::{self, Kind};
use crate::parts::bank::{Bank, Frames, Loud, Partials, Wander};
use crate::parts::wide::{Eight, JUST_UNDER};

/// Turns a sample above which there is no room for a harmonic.
const ROOM: f32 = 0.5;
/// How much of what a warp does to the speed of a wave is allowed for: all of it
/// would leave a bent wave dull, since it only goes so fast for a moment.
const ALLOWED: f32 = 0.8;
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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum How {
    First,
    Between,
    Wander,
}

impl<'a> Ready<'a> {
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
        }
    }
}

/// How much faster than its phase the wave of a strand is read, for its level.
fn hurry(osc: &Osc, shared: &Shared, used: u8, l: usize) -> f32 {
    let one = |slot: usize, x: usize| {
        let kind = osc.warps[slot];
        if !kind.turns() {
            return 1.0;
        }
        let pushed = used & pushed::SECOND != 0;
        let a = if pushed { 1.0 } else { shared.x[x].furthest(l) };
        kind.faster(a)
    };
    let times = match osc.module {
        Module::Table => one(0, 1) * one(1, 2),
        _ => one(0, 2),
    };
    match times == 1.0 {
        true => 1.0,
        false => crate::synth::fast::exp2(ALLOWED * times.log2()),
    }
}

/// Find out where in its table each strand is to be read.
#[inline(always)]
pub fn ready<E: Eight>(
    osc: &Osc,
    group: &mut Group<'_>,
    shared: &Shared,
    used: u8,
    start: usize,
    n: usize,
) {
    let bank = match osc.module {
        Module::Table => group.ready.bank,
        Module::Analog => basics(),
        _ => return,
    };
    let level = |l: usize| bank.level(group.fastest.0[l] * hurry(osc, shared, used, l), ROOM);
    let ready = &mut group.ready;
    if osc.module == Module::Analog {
        ready.wander = Some(Wander::new(bank, std::array::from_fn(level)));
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
    let levels: [usize; GROUP] = std::array::from_fn(level);
    let last = (bank.frames() - 1) as f32;
    let x = &shared.x[0];
    let fan = group.off.get::<E>() * shared.fan.get();
    let ends = [
        (x.at::<E>(start) - x.by::<E>() + fan).within(0.0, 1.0) * E::all(last),
        (x.at::<E>(n - 1) + fan).within(0.0, 1.0) * E::all(last),
    ];
    let pushed = used & pushed::SHAPE != 0;
    let [a, b] = ends.map(E::each);
    let still = !pushed && a == b;
    if last == 0.0 || (still && a.iter().all(|x| x.fract() == 0.0)) {
        let frame = |l: usize| {
            let f = bank.frame(levels[l], a[l] as usize);
            (f, f)
        };
        (ready.how, ready.frames) = (How::First, Some(Frames::new(std::array::from_fn(frame))));
        return;
    }
    // Between the same two from one end to the other?
    let low: [f32; GROUP] = std::array::from_fn(|l| a[l].min(b[l]).floor());
    let same = (0..GROUP).all(|l| a[l].max(b[l]) <= low[l] + 1.0);
    if pushed || osc.stepped || !same {
        ready.how = How::Wander;
        ready.wander = Some(Wander::new(bank, levels));
        let far = E::all(last);
        let [a, b] = [x.at::<E>(start) - x.by::<E>(), x.at::<E>(n - 1)];
        ready.place = Way::new((a + fan) * far, (b + fan) * far, start, n);
        return;
    }
    let frame = |l: usize| {
        let f = low[l] as usize;
        (bank.frame(levels[l], f), bank.frame(levels[l], f + 1))
    };
    let low = E::of(&low);
    ready.along = Way::new(ends[0] - low, ends[1] - low, start, n);
    (ready.how, ready.frames) = (How::Between, Some(Frames::new(std::array::from_fn(frame))));
}

/// Something that can be read at a phase.
trait Wave<E: Eight>: Copy {
    fn at(&self, t: usize, phase: E::Whole) -> E;
    /// And how steep it is there, for a turn.
    fn steep(&self, t: usize, phase: E::Whole) -> (E, E);
}

#[derive(Clone, Copy)]
struct First<'a>(Frames<'a>);

impl<E: Eight> Wave<E> for First<'_> {
    #[inline(always)]
    fn at(&self, _: usize, phase: E::Whole) -> E {
        self.0.first(phase)
    }
    #[inline(always)]
    fn steep(&self, _: usize, phase: E::Whole) -> (E, E) {
        self.0.steep(E::all(0.0), phase)
    }
}

#[derive(Clone, Copy)]
struct Between<'a>(Frames<'a>, &'a Way);

impl<E: Eight> Wave<E> for Between<'_> {
    #[inline(always)]
    fn at(&self, t: usize, phase: E::Whole) -> E {
        self.0.read(self.1.at(t), phase)
    }
    #[inline(always)]
    fn steep(&self, t: usize, phase: E::Whole) -> (E, E) {
        self.0.steep(self.1.at(t), phase)
    }
}

#[derive(Clone, Copy)]
struct Wandering<'a> {
    wander: Wander<'a>,
    place: &'a Way,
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
    fn steep(&self, t: usize, phase: E::Whole) -> (E, E) {
        let (frames, along) = self.frames::<E>(t);
        frames.steep(along, phase)
    }
}

/// What the warps have made of the phases, for whoever reads a wave there.
#[derive(Clone, Copy)]
struct Bent {
    /// Whether they are where they were.
    not: bool,
    fades: bool,
    jumps: bool,
}

/// The wavetable module, and the analog one, whose knobs are the shape, the
/// pulse's width and how far it is synced.
#[inline(always)]
pub fn make<E: Eight>(job: &mut Job<'_, '_>) {
    let analog = job.osc.module == Module::Analog;
    // Another that pushes the width of a pulse does not push the sync as well.
    let pushed = job.used & pushed::SECOND != 0 && !analog;
    let xs = if analog { [2, 2] } else { [1, 2] };
    let bent = bend::<E>(job, xs, pushed);
    let ready = &job.g.ready;
    let (place, along) = (ready.place, ready.along);
    match (ready.how, ready.frames, ready.wander) {
        _ if analog => match ready.wander {
            Some(wander) => basic::<E>(job, wander, bent),
            None => {}
        },
        (How::Wander, _, Some(wander)) => {
            let push = job.push;
            let wave = Wandering {
                wander,
                place: &place,
                push: (job.used & pushed::SHAPE != 0).then_some(&push.shape),
                far: (ready.bank.frames() - 1) as f32,
                steps: if job.osc.stepped { STEEP } else { 1.0 },
            };
            listen::<E, _>(job, &wave, bent);
        }
        (How::Between, Some(frames), _) => listen::<E, _>(job, &Between(frames, &along), bent),
        (_, Some(frames), _) => listen::<E, _>(job, &First(frames), bent),
        _ => {}
    }
}

/// Which of the module's knobs the matrix pushes with *Second*: how far the
/// first warp there is of the way round goes.
fn pushes(warps: [Kind; 2], slot: usize) -> bool {
    warps.iter().position(|k| k.turns()) == Some(slot)
}

/// How far warp `slot` goes at sample `t`, `x` being its knob.
#[inline(always)]
fn amount<E: Eight>(job: &Job<'_, '_>, x: usize, pushed: bool, t: usize) -> E {
    let a = job.shared.x[x].at::<E>(t);
    let a = match pushed {
        true => a + job.push.second[t].get(),
        false => a,
    };
    a.within(-1.0, 1.0)
}

/// Put the phases through the warps there are. `xs` are the knobs that say how
/// far those go.
#[inline(always)]
fn bend<E: Eight>(job: &mut Job<'_, '_>, xs: [usize; 2], pushed: bool) -> Bent {
    let (warps, r) = (job.osc.warps, job.r);
    let any = |of: fn(Kind) -> bool| warps.iter().any(|k| of(*k));
    let bent = Bent {
        not: !any(Kind::turns),
        fades: any(Kind::fades),
        jumps: any(Kind::jumps),
    };
    if bent.not {
        return bent;
    }
    for t in r.from..r.to {
        let x = round::<E>(job.phases[t].get::<E>());
        job.bench.xs[t].set(x);
        if bent.jumps {
            let near = x.least(E::all(1.0) - x);
            let step = job.g.step.at::<E>(t);
            job.bench.near[t] = near.any_less(step + step);
        }
    }
    if bent.fades {
        job.bench.gain[r.from..r.to].fill(Row::ONES);
    }
    if bent.jumps {
        for (ends, at) in job.bench.ends.iter_mut().zip(ENDS) {
            ends[r.from..r.to].fill(Row([at; GROUP]));
        }
    }
    for (slot, x) in xs.into_iter().enumerate() {
        if warps[slot].turns() {
            warp::<E>(job, warps[slot], x, pushed && pushes(warps, slot), bent);
        }
    }
    for t in r.from..r.to {
        let x = job.bench.xs[t].get::<E>();
        job.bench.bent[t].set::<E>(as_phase::<E>(x));
    }
    bent
}

/// Where a wave is looked at to find out what happens between two of its turns:
/// at both ends, and a little way in.
const NEAR: f32 = 1.0 / 1024.0;
const ENDS: [f32; 4] = [0.0, NEAR, JUST_UNDER - NEAR, JUST_UNDER];

/// One warp, over all the samples there are.
#[inline(always)]
fn warp<E: Eight>(job: &mut Job<'_, '_>, kind: Kind, x: usize, pushed: bool, bent: Bent) {
    for t in job.r.from..job.r.to {
        let a = amount::<E>(job, x, pushed, t);
        let step = job.g.step.at::<E>(t);
        let at = job.bench.xs[t].get::<E>();
        if bent.fades {
            let gain = job.bench.gain[t].get::<E>() * warps::loud(kind, at, a);
            job.bench.gain[t].set(gain);
        }
        job.bench.xs[t].set(warps::one(kind, at, a, step));
        if bent.jumps && job.bench.near[t] {
            for ends in &mut job.bench.ends {
                ends[t].set(warps::one(kind, ends[t].get::<E>(), a, step));
            }
        }
    }
}

/// Read `wave` where the phases have been put.
#[inline(always)]
fn listen<E: Eight, W: Wave<E>>(job: &mut Job<'_, '_>, wave: &W, bent: Bent) {
    let r = job.r;
    let phases = if bent.not {
        job.phases
    } else {
        &job.bench.bent
    };
    for t in r.from..r.to {
        let y = wave.at(t, phases[t].get::<E>());
        job.out[t + 2].set(y);
    }
    if bent.fades {
        for t in r.from..r.to {
            let y = job.out[t + 2].get::<E>() * job.bench.gain[t].get();
            job.out[t + 2].set(y);
        }
    }
    if bent.jumps {
        mend::<E, W>(job, wave);
    }
}

/// What is left of a jump of 1 that a perfect filter has been over, `d` samples
/// from it, and of a corner where a wave gets steeper by 1 a sample: the
/// smoothed one less the sharp one. It is the sum of a four-point filter of the
/// fifth degree, as in [`crate::synth::osc`].
#[inline(always)]
fn rest<E: Eight>(d: E) -> (E, E) {
    const C: [f32; 5] = [
        0.044_032_04,
        -0.065_390_34,
        0.121_818_31,
        -0.059_993_97,
        0.008_870_45,
    ];
    let u = (E::all(2.0) - d).most(E::all(0.0));
    let c = |k: usize, by: f32| E::all(C[k] / by);
    let step = c(0, 1.0) + u * (c(1, 1.0) + u * (c(2, 1.0) + u * (c(3, 1.0) + u * c(4, 1.0))));
    let corner = c(0, 4.0) + u * (c(1, 5.0) + u * (c(2, 6.0) + u * (c(3, 7.0) + u * c(4, 8.0))));
    let cube = u * u * u;
    (cube * step, cube * u * corner)
}

/// Smooth what a turn that ends somewhere else than it began leaves behind.
#[inline(always)]
fn mend<E: Eight, W: Wave<E>>(job: &mut Job<'_, '_>, wave: &W) {
    let one = E::all(1.0);
    for t in job.r.from..job.r.to {
        if !job.bench.near[t] {
            continue;
        }
        let x = round::<E>(job.phases[t].get::<E>());
        let step = job.g.step.at::<E>(t).most(E::all(1e-7));
        let [y0, y1, y2, y3] = &job.bench.ends;
        let y = [
            y0[t].get::<E>(),
            y1[t].get::<E>(),
            y2[t].get::<E>(),
            y3[t].get::<E>(),
        ];
        let (v0, d0) = wave.steep(t, as_phase::<E>(y[0]));
        let (v1, d1) = wave.steep(t, as_phase::<E>(y[3]));
        let speed = step * E::all(1.0 / NEAR);
        let corner = d0 * (y[1] - y[0]) * speed - d1 * (y[3] - y[2]) * speed;
        let jump = v0 - v1;
        let (after, bent) = rest(x / step);
        let (before, bends) = rest((one - x) / step);
        let out = job.out[t + 2].get::<E>();
        job.out[t + 2].set(out + jump * (before - after) + corner * (bent + bends));
    }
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

/// From a sine by way of a triangle to a saw, and from there to a pulse: the
/// saw less another that is ahead of it by the pulse's width.
#[derive(Clone, Copy)]
struct Basic<'a> {
    wander: Wander<'a>,
    only: Frames<'a>,
    shape: &'a Way,
    pulse: &'a Way,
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
            wide = wide + push[t].get::<E>() * E::all(0.5);
        }
        (shape * E::all(3.0), wide.within(0.02, 0.98))
    }
}

impl<E: Eight> Wave<E> for Basic<'_> {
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
    fn steep(&self, t: usize, phase: E::Whole) -> (E, E) {
        let (shape, wide) = self.parts::<E>(t);
        let (frames, along) = self.wander.at(shape, 1.0);
        let (y, d) = frames.steep(along, phase);
        let much = (shape - E::all(2.0)).within(0.0, 1.0);
        let (y2, d2) = self.only.steep(E::all(0.0), phase + as_phase::<E>(wide));
        (y - much * y2, d - much * d2)
    }
}

/// The waves of the analog module.
#[inline(always)]
fn basic<E: Eight>(job: &mut Job<'_, '_>, wander: Wander<'_>, bent: Bent) {
    let (shape, pulse) = (job.shared.x[0], job.shared.x[1]);
    let pushed = [pushed::SHAPE, pushed::SECOND].map(|p| job.used & p != 0);
    let (low, high) = shape.reach(job.r.from, job.r.to);
    let push = job.push;
    let push = [
        pushed[0].then_some(&push.shape),
        pushed[1].then_some(&push.second),
    ];
    let (saw, plain) = match pushed[0] {
        true => (false, false),
        // A hair either way is neither.
        false => (low >= SAW - 1e-4, high <= SAW + 1e-4),
    };
    let (only, _) = wander.at(E::all(2.0), 1.0);
    if saw && plain {
        listen::<E, _>(job, &First(only), bent);
        return;
    }
    let wave = Basic {
        wander,
        only,
        shape: &shape,
        pulse: &pulse,
        push,
        saw,
        plain,
    };
    listen::<E, _>(job, &wave, bent);
}

/// Where the shape is a saw.
pub const SAW: f32 = 2.0 / 3.0;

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
        shape: &shape,
        pulse: &pulse,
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
