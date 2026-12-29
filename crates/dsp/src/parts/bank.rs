//! **A wavetable**: frames of one cycle each, kept so that they can be read at
//! any pitch without whistling, and read well.
//!
//! # What is kept
//!
//! A frame is its harmonics ([`Partials`]). From those come [`Level`]s: the same
//! frame with all of its harmonics, with half of them, with a quarter, down to
//! the first alone. A level is read while its last harmonic is under half the
//! sample rate ([`Bank::level`]), so nothing is played that would fold back.
//!
//! Each point is two numbers: the wave there, and how steeply it goes, for the
//! length of one step. Between two such points there is one cubic that has both
//! values and both slopes (Hermite's), and it is out by a four-hundredth of the
//! fourth power of how far a harmonic turns in a step. With eight points to the
//! shortest wave there is, that is 60 dB under the last harmonic and 84 under
//! the one half way up. A straight line between points would need forty times
//! as many of them for that. The two points are side by side, so reading is one
//! load of four numbers whether it is a line or a cubic. The first level, which
//! only the lowest notes use, has half as many points: its last harmonics are
//! where nobody hears.
//!
//! # Reading it
//!
//! [`Bank::frame`] hands out a frame of a level, and [`read`] eight samples of
//! it, at eight phases; [`between`] eight samples somewhere between two frames.
//! A phase is a `u32`, a turn being all of it, so that it wraps by itself.
//!
//! A wave that is not gone through evenly wants another level at every sample.
//! That is what [`Rungs`] are for: [`Frames::fit`] is told how fast each goes at
//! that sample, and reads somewhere between the two levels that go with it, so
//! that there is no edge where one gives way to the next.
//!
//! Every frame is a piece of memory of its own ([`Cut`]), shared by whoever
//! has it: a table that somebody is drawing in is a new bank at every stroke,
//! and all but one of its frames are those of the bank before.

use std::sync::Arc;

use super::wide::{Eight, EightWhole, JUST_UNDER};
use crate::fft::Fft;

/// The harmonics of a cycle, from the first: how much of a cosine and how much
/// of a sine each is.
pub type Partials = Vec<[f32; 2]>;

/// The wave at a point, and how far it would go in a step at the slope it has
/// there.
pub type Point = [f32; 2];

/// Points to a harmonic's cycle, in all levels but the first.
const FINE: usize = 8;
/// The fewest points a level has.
const LEAST: usize = 32;

/// How a level is laid out.
#[derive(Clone, Copy, Debug)]
pub struct Level {
    /// How many harmonics are in it.
    pub harmonics: usize,
    /// How many points a cycle has is two to this.
    pub bits: u32,
    /// Where it begins in what a frame keeps.
    pub(crate) at: usize,
}

impl Level {
    pub fn points(&self) -> usize {
        1 << self.bits
    }
}

/// One frame, ready to be read at every level: what a [`Bank`] is made of.
pub struct Cut {
    /// Level by level, each with its first point again at the end.
    points: Vec<Point>,
    /// What it was made from, as loud as the points are.
    partials: Partials,
}

impl Cut {
    /// Of these harmonics, laid out as `levels` are, for a bank with up to
    /// `levels[0].harmonics` of them.
    pub fn new(partials: &[[f32; 2]], loud: Loud, plan: &Plan) -> Self {
        let mut points = vec![[0.0; 2]; plan.points];
        let mut gain = 1.0;
        for (level, l) in plan.levels.iter().enumerate() {
            let n = l.points();
            let mut fft = Fft::new(n);
            let (mut re, mut im) = (vec![0.0; n], vec![0.0; n]);
            let partials = &partials[..partials.len().min(l.harmonics)];
            cycle(&mut fft, partials, &mut re, &mut im);
            if level == 0 && loud == Loud::Alike {
                let peak = re.iter().fold(0.0f32, |m, x| m.max(x.abs()));
                gain = 1.0 / peak.max(1e-6);
            }
            for (k, p) in points[l.at..l.at + n + 1].iter_mut().enumerate() {
                *p = [re[k % n] * gain, im[k % n] * gain];
            }
        }
        let most = plan.levels[0].harmonics.min(partials.len());
        let partials = partials[..most].iter().map(|p| p.map(|x| x * gain));
        Self {
            points,
            partials: partials.collect(),
        }
    }

    /// A little of one and a little of another that is laid out the same.
    pub fn mixed(a: &Self, b: &Self, part: f32) -> Self {
        assert_eq!(a.points.len(), b.points.len());
        let of = |a: &[f32; 2], b: &[f32; 2]| [0, 1].map(|k| a[k] + (b[k] - a[k]) * part);
        let none = [0.0; 2];
        let most = a.partials.len().max(b.partials.len());
        let there = |p: &Partials, k: usize| p.get(k).copied().unwrap_or(none);
        let partials = (0..most).map(|k| of(&there(&a.partials, k), &there(&b.partials, k)));
        Self {
            points: a.points.iter().zip(&b.points).map(|(a, b)| of(a, b)).collect(),
            partials: partials.collect(),
        }
    }

    pub fn partials(&self) -> &[[f32; 2]] {
        &self.partials
    }

    pub fn points(&self) -> &[Point] {
        &self.points
    }
}

/// How the levels of a frame are laid out.
#[derive(Clone, Debug)]
pub struct Plan {
    pub levels: Vec<Level>,
    /// How many points that is, all told.
    points: usize,
}

impl Plan {
    /// For up to `most` harmonics, a power of two.
    pub fn new(most: usize) -> Self {
        assert!(most.is_power_of_two());
        let mut levels = Vec::new();
        let (mut harmonics, mut at) = (most, 0);
        while harmonics > 0 {
            let fine = if harmonics == most { FINE / 2 } else { FINE };
            let points = (harmonics * fine).max(LEAST);
            let bits = points.trailing_zeros();
            levels.push(Level {
                harmonics,
                bits,
                at,
            });
            at += points + 1;
            harmonics /= 2;
        }
        Self { levels, points: at }
    }
}

/// What there is to know about every level to read one of any: how many points
/// it has and where it begins, and the same for the one after it, as numbers that
/// are looked up for eight at once.
#[derive(Clone, Copy, Debug)]
pub struct Rungs {
    each: [[f32; 4]; RUNGS],
    /// How many harmonics the first has, twice.
    twice: f32,
}

/// More than there are levels.
const RUNGS: usize = 16;

impl Rungs {
    fn new(levels: &[Level]) -> Self {
        assert!(levels.len() <= RUNGS);
        let of = |k: usize| {
            let l = levels[k.min(levels.len() - 1)];
            [l.points() as f32, l.at as f32]
        };
        Self {
            each: std::array::from_fn(|k| {
                let ([a, b], [c, d]) = (of(k), of(k + 1));
                [a, b, c, d]
            }),
            twice: 2.0 * levels[0].harmonics as f32,
        }
    }
}

/// Which level each of eight reads: how many points it has and where it begins,
/// the same for the next, and how much of the next there is.
#[derive(Clone, Copy)]
pub struct Rung<E> {
    size: E,
    at: E,
    next: (E, E),
    part: E,
}

impl<E: Eight> Rung<E> {
    /// The level for each at `turns` a sample, over how fast a harmonic may go:
    /// the last of its harmonics just fits, or only fits half the time. The next
    /// comes in by degrees, so that there is none of the first left where it
    /// would no longer fit. With no rungs there is one level, of `sizes` points.
    #[inline(always)]
    fn new(rungs: Option<&Rungs>, sizes: &[f32; 8], turns: E) -> Self {
        let none = E::all(0.0);
        let Some(rungs) = rungs else {
            let size = E::of(sizes);
            return Self {
                size,
                at: none,
                next: (size, none),
                part: none,
            };
        };
        let times = (turns.abs() * E::all(rungs.twice)).within(1.0, 65_535.0).each();
        // How many times two goes into it, and what is over, read off its bits.
        let mut part = [0.0; 8];
        let mut each = [&rungs.each[0]; 8];
        for k in 0..8 {
            let bits = times[k].to_bits();
            part[k] = f32::from_bits((bits & 0x7f_ffff) | 0x3f80_0000);
            each[k] = &rungs.each[((bits >> 23) as usize).wrapping_sub(127) % RUNGS];
        }
        let [size, at, more, there] = E::fours(each);
        Self {
            size,
            at,
            next: (more, there),
            part: E::of(&part) - E::all(1.0),
        }
    }
}

/// Frames of one cycle, ready to be read.
#[derive(Clone)]
pub struct Bank {
    levels: Vec<Level>,
    rungs: Rungs,
    cuts: Vec<Arc<Cut>>,
}

/// What is done about how loud a frame is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Loud {
    /// Each as high as the next: the highest point of every frame is at 1.
    Alike,
    /// As they are given.
    AsGiven,
}

impl Bank {
    /// Of `frames`, with up to `most` harmonics (a power of two): any past
    /// those are left out.
    pub fn new(frames: &[Partials], most: usize, loud: Loud) -> Self {
        let plan = Plan::new(most);
        let cuts = frames.iter().map(|f| Arc::new(Cut::new(f, loud, &plan)));
        Self::of(&plan, cuts.collect())
    }

    /// Of frames that are there already, all laid out by `plan`.
    pub fn of(plan: &Plan, cuts: Vec<Arc<Cut>>) -> Self {
        assert!(!cuts.is_empty() && cuts.iter().all(|c| c.points.len() == plan.points));
        Self {
            levels: plan.levels.clone(),
            rungs: Rungs::new(&plan.levels),
            cuts,
        }
    }

    pub fn cuts(&self) -> &[Arc<Cut>] {
        &self.cuts
    }

    /// The harmonics of a frame.
    #[inline]
    pub fn partials(&self, frame: usize) -> &[[f32; 2]] {
        &self.cuts[frame.min(self.cuts.len() - 1)].partials
    }

    pub fn frames(&self) -> usize {
        self.cuts.len()
    }

    pub fn levels(&self) -> &[Level] {
        &self.levels
    }

    /// Bytes it takes up.
    pub fn size(&self) -> usize {
        let each = |c: &Arc<Cut>| (c.points.len() + c.partials.len()) * std::mem::size_of::<Point>();
        self.cuts.iter().map(each).sum()
    }

    /// Which level to read for a wave that goes no faster than `turns` round
    /// in a sample, so that no harmonic goes faster than `room`: half, for
    /// nothing to fold back at all.
    #[inline]
    pub fn level(&self, turns: f32, room: f32) -> usize {
        let times = turns * self.levels[0].harmonics as f32 / room;
        if !(times > 1.0) {
            return 0;
        }
        // The next power of two up from it, read off its exponent.
        let bits = times.to_bits();
        let up = (bits >> 23) as usize - 127 + usize::from(bits & 0x7f_ffff != 0);
        up.min(self.levels.len() - 1)
    }

    /// One frame of a level: its points, and the first again.
    #[inline]
    pub fn frame(&self, level: usize, frame: usize) -> Frame<'_> {
        let l = self.levels[level];
        let points = &self.cuts[frame.min(self.cuts.len() - 1)].points;
        Frame {
            points: &points[l.at..l.at + l.points() + 1],
            bits: l.bits,
        }
    }

    /// The wave `turns` round, `along` from the first frame, 0, to the last,
    /// 1, with every harmonic it has: for drawing it.
    pub fn drawn(&self, along: f32, turns: f32) -> f32 {
        let place = along.clamp(0.0, 1.0) * (self.cuts.len() - 1) as f32;
        let part = place - place.floor();
        let at = |f: usize| {
            let frame = self.frame(0, f);
            let x = (turns - turns.floor()) * (frame.points.len() - 1) as f32;
            let k = (x as usize).min(frame.points.len() - 2);
            let [a, b] = [frame.points[k][0], frame.points[k + 1][0]];
            a + (b - a) * (x - k as f32)
        };
        let first = place as usize;
        at(first) * (1.0 - part) + at(first + 1) * part
    }
}

/// The wave of some harmonics into `re`, and its slope for a step into `im`:
/// both out of one transform, since both are real.
pub(crate) fn cycle(fft: &mut Fft, partials: &[[f32; 2]], re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let step = std::f32::consts::TAU / n as f32;
    re.fill(0.0);
    im.fill(0.0);
    for (k, [cos, sin]) in partials.iter().enumerate() {
        let k = k + 1;
        let turn = k as f32 * step;
        // Half of it goes round one way and half the other; the slope is the
        // same times how far it turns, a quarter ahead, and as an imaginary
        // part a quarter ahead again.
        let (a, b) = (0.5 * cos, -0.5 * sin);
        (re[k], im[k]) = (a * (1.0 - turn), b * (1.0 - turn));
        (re[n - k], im[n - k]) = (a * (1.0 + turn), -b * (1.0 + turn));
    }
    // The transform the other way is the same one with the two parts changed
    // over, before and after.
    fft.forward(im, re);
}

/// One frame of one level.
#[derive(Clone, Copy)]
pub struct Frame<'a> {
    points: &'a [Point],
    bits: u32,
}

impl<'a> Frame<'a> {
    /// Its points, and the first of them again.
    pub fn points(&self) -> &'a [Point] {
        self.points
    }
}

/// Eight samples of a frame.
#[inline(always)]
pub fn read<E: Eight>(frame: Frame<'_>, phase: E::Whole) -> E {
    let (at, x) = place::<E>(phase, frame.bits);
    let [v0, d0, v1, d1] = points::<E>([frame.points.as_ptr(); 8], &at);
    cubic(v0, d0, v1, d1, x)
}

/// Eight samples from between two frames of a level: at `along` 0 from the
/// first and at 1 from the second.
#[inline(always)]
pub fn between<E: Eight>(a: Frame<'_>, b: Frame<'_>, along: E, phase: E::Whole) -> E {
    let (at, x) = place::<E>(phase, a.bits);
    let [a, b] = [a, b].map(|f| [f.points.as_ptr(); 8]);
    mixed(a, b, along, &at, x)
}

/// Two frames, and a level, for each of eight that are read together.
#[derive(Clone, Copy)]
pub struct Frames<'a> {
    a: [*const Point; 8],
    b: [*const Point; 8],
    /// How many points each has to a cycle.
    sizes: [f32; 8],
    /// For those that are all of a frame and not a level of it.
    rungs: Option<&'a Rungs>,
    of: std::marker::PhantomData<Frame<'a>>,
}

impl<'a> Frames<'a> {
    /// The two of each are to be of the same level.
    pub fn new(each: [(Frame<'a>, Frame<'a>); 8]) -> Self {
        Self {
            a: each.map(|f| f.0.points.as_ptr()),
            b: each.map(|f| f.1.points.as_ptr()),
            sizes: each.map(|f| {
                assert_eq!(f.0.bits, f.1.bits);
                (1u32 << f.0.bits) as f32
            }),
            rungs: None,
            of: std::marker::PhantomData,
        }
    }

    /// All levels of two frames of a bank for each: read by [`fit`](Self::fit)
    /// and those like it, or else at the first level.
    pub fn whole(bank: &'a Bank, each: [(usize, usize); 8]) -> Self {
        let from = |frame: usize| bank.cuts[frame.min(bank.cuts.len() - 1)].points.as_ptr();
        Self {
            a: each.map(|f| from(f.0)),
            b: each.map(|f| from(f.1)),
            sizes: [bank.levels[0].points() as f32; 8],
            rungs: Some(&bank.rungs),
            of: std::marker::PhantomData,
        }
    }

    /// Of points that are somewhere else than in a bank: a pointer to a frame's
    /// first for each, and how many there are in a cycle.
    ///
    /// # Safety
    ///
    /// There is to be one more after those of each, for as long as this is used.
    pub unsafe fn at(a: [*const Point; 8], b: [*const Point; 8], points: [u32; 8]) -> Self {
        Self {
            a,
            b,
            sizes: points.map(|n| n as f32),
            rungs: None,
            of: std::marker::PhantomData,
        }
    }

    /// The two of the `l`th.
    #[inline(always)]
    pub fn one(&self, l: usize) -> One<'a> {
        One {
            a: self.a[l],
            b: self.b[l],
            size: self.sizes[l],
            of: std::marker::PhantomData,
        }
    }

    /// The level for each: see [`Rung::new`].
    #[inline(always)]
    pub fn level<E: Eight>(&self, turns: E) -> Rung<E> {
        Rung::new(self.rungs, &self.sizes, turns)
    }

    /// Which point comes before each `x`, 0 to just under 1, in the level that
    /// has `size` points and begins `at`, and how far on it is.
    #[inline(always)]
    fn along<E: Eight>(x: E, size: E, at: E) -> ([u32; 8], E) {
        let x = x.within(0.0, JUST_UNDER) * size;
        let first = x.whole();
        ((first + at.whole()).each(), x - first.real())
    }

    /// What is `x` round. `BLEND` is whether to go from level to level by
    /// degrees; for what changes its speed all at once there is no need to.
    #[inline(always)]
    pub fn fit<E: Eight, const BLEND: bool>(&self, along: E, x: E, rung: Rung<E>) -> E {
        let (at, far) = Self::along(x, rung.size, rung.at);
        let y = mixed(self.a, self.b, along, &at, far);
        if !BLEND {
            return y;
        }
        let (at, far) = Self::along(x, rung.next.0, rung.next.1);
        y + rung.part * (mixed(self.a, self.b, along, &at, far) - y)
    }

    /// The same of the first frame of each.
    #[inline(always)]
    pub fn fit_first<E: Eight, const BLEND: bool>(&self, x: E, rung: Rung<E>) -> E {
        let (at, far) = Self::along(x, rung.size, rung.at);
        let [v0, d0, v1, d1] = points::<E>(self.a, &at);
        let y = cubic(v0, d0, v1, d1, far);
        if !BLEND {
            return y;
        }
        let (at, far) = Self::along(x, rung.next.0, rung.next.1);
        let [v0, d0, v1, d1] = points::<E>(self.a, &at);
        y + rung.part * (cubic(v0, d0, v1, d1, far) - y)
    }

    /// The same as [`fit`](Self::fit), and how steep it is there, and how much
    /// steeper it gets, for a turn.
    #[inline(always)]
    pub fn fit_steep<E: Eight, const BLEND: bool>(&self, along: E, x: E, rung: Rung<E>) -> [E; 3] {
        self.shaped::<E, BLEND, false>(along, x, rung)
    }

    /// The same of the first frame of each.
    #[inline(always)]
    pub fn fit_steep_first<E: Eight, const BLEND: bool>(&self, x: E, rung: Rung<E>) -> [E; 3] {
        self.shaped::<E, BLEND, true>(E::all(0.0), x, rung)
    }

    #[inline(always)]
    fn shaped<E: Eight, const BLEND: bool, const ONE: bool>(
        &self,
        along: E,
        x: E,
        rung: Rung<E>,
    ) -> [E; 3] {
        let first = self.shape::<E, ONE>(along, x, rung.size, rung.at);
        if !BLEND {
            return first;
        }
        let next = self.shape::<E, ONE>(along, x, rung.next.0, rung.next.1);
        let mut out = first;
        for k in 0..3 {
            out[k] = first[k] + rung.part * (next[k] - first[k]);
        }
        out
    }

    #[inline(always)]
    fn shape<E: Eight, const ONE: bool>(&self, along: E, x: E, size: E, at: E) -> [E; 3] {
        let (at, x) = Self::along(x, size, at);
        let [mut v0, mut d0, mut v1, mut d1] = points::<E>(self.a, &at);
        if !ONE {
            let [w0, e0, w1, e1] = points::<E>(self.b, &at);
            (v0, v1) = (v0 + along * (w0 - v0), v1 + along * (w1 - v1));
            (d0, d1) = (d0 + along * (e0 - d0), d1 + along * (e1 - d1));
        }
        let up = v1 - v0;
        let cube = (d0 + d1) - (up + up);
        let square = (up - d0) - cube;
        let more = square + E::all(3.0) * x * cube;
        let slope = d0 + x * (square + more);
        [cubic(v0, d0, v1, d1, x), slope * size, (more + more) * size * size]
    }

    /// Which point of its frame each phase comes after, and how far on it is.
    #[inline(always)]
    fn place<E: Eight>(&self, phase: E::Whole) -> ([u32; 8], E) {
        // How many points a frame has differs, and SSE2 cannot shift each of
        // four by its own number of bits; a multiplication can. It loses the
        // last eight bits of the phase, which leaves thirteen between two
        // points.
        let turns = phase.down(8).real() * E::all(1.0 / 16_777_216.0);
        let x = turns * E::of(&self.sizes);
        let at = x.whole();
        (at.each(), x - at.real())
    }

    /// A sample from between the two frames of each, as [`between`] does it.
    #[inline(always)]
    pub fn read<E: Eight>(&self, along: E, phase: E::Whole) -> E {
        let (at, x) = self.place::<E>(phase);
        mixed(self.a, self.b, along, &at, x)
    }

    /// A sample of the first frame of each.
    #[inline(always)]
    pub fn first<E: Eight>(&self, phase: E::Whole) -> E {
        let (at, x) = self.place::<E>(phase);
        let [v0, d0, v1, d1] = points::<E>(self.a, &at);
        cubic(v0, d0, v1, d1, x)
    }
}

/// The two frames of one of those eight, for reading it at eight phases.
#[derive(Clone, Copy)]
pub struct One<'a> {
    a: *const Point,
    b: *const Point,
    size: f32,
    of: std::marker::PhantomData<Frame<'a>>,
}

impl One<'_> {
    /// As [`Frames::place`].
    #[inline(always)]
    fn place<E: Eight>(&self, phase: E::Whole) -> ([u32; 8], E) {
        let turns = phase.down(8).real() * E::all(1.0 / 16_777_216.0);
        let x = turns * E::all(self.size);
        let at = x.whole();
        (at.each(), x - at.real())
    }

    /// Samples from between the two, as [`Frames::read`] reads them.
    #[inline(always)]
    pub fn between<E: Eight>(&self, along: E, phase: E::Whole) -> E {
        let (at, x) = self.place::<E>(phase);
        mixed([self.a; 8], [self.b; 8], along, &at, x)
    }

    /// Samples of the first, as [`Frames::first`] reads them.
    #[inline(always)]
    pub fn first<E: Eight>(&self, phase: E::Whole) -> E {
        let (at, x) = self.place::<E>(phase);
        let [v0, d0, v1, d1] = points::<E>([self.a; 8], &at);
        cubic(v0, d0, v1, d1, x)
    }
}

/// A level of a bank for each of eight that go through its frames by
/// themselves: which two they are between is found again for every sample.
#[derive(Clone, Copy)]
pub struct Wander<'a> {
    cuts: &'a [Arc<Cut>],
    at: [usize; 8],
    sizes: [u32; 8],
    rungs: Option<&'a Rungs>,
}

impl<'a> Wander<'a> {
    /// All levels of it, for [`Frames::fit`].
    pub fn whole(bank: &'a Bank) -> Self {
        Self {
            rungs: Some(&bank.rungs),
            ..Self::new(bank, [0; 8])
        }
    }

    pub fn new(bank: &'a Bank, levels: [usize; 8]) -> Self {
        Self {
            cuts: &bank.cuts,
            at: levels.map(|l| bank.levels[l].at),
            sizes: levels.map(|l| 1 << bank.levels[l].bits),
            rungs: None,
        }
    }

    /// The level for each: see [`Rung::new`].
    #[inline(always)]
    pub fn level<E: Eight>(&self, turns: E) -> Rung<E> {
        Rung::new(self.rungs, &self.sizes.map(|n| n as f32), turns)
    }

    /// The two frames each is between at `place`, in frames from the first, and
    /// how far it is from the one to the other. `steps` is how much of the way
    /// is spent at neither: 1 for a smooth one.
    #[inline(always)]
    pub fn at<E: Eight>(&self, place: E, steps: f32) -> (Frames<'a>, E) {
        let last = (self.cuts.len() - 1) as f32;
        let place = place.within(0.0, last);
        let first = place.whole();
        let along = place - first.real();
        let along = match steps < 1.0 {
            true => ((along - E::all(0.5)) * E::all(1.0 / steps) + E::all(0.5)).within(0.0, 1.0),
            false => along,
        };
        let which = first.each();
        let (mut a, mut b) = ([std::ptr::null(); 8], [std::ptr::null(); 8]);
        for k in 0..8 {
            let f = which[k] as usize;
            let next = (f + 1).min(self.cuts.len() - 1);
            a[k] = self.cuts[f].points[self.at[k]..].as_ptr();
            b[k] = self.cuts[next].points[self.at[k]..].as_ptr();
        }
        // SAFETY: a level's points begin there, and end with one more than
        // there are in a cycle.
        let mut frames = unsafe { Frames::at(a, b, self.sizes) };
        frames.rungs = self.rungs;
        (frames, along)
    }
}

#[inline(always)]
fn mixed<E: Eight>(a: [*const Point; 8], b: [*const Point; 8], along: E, at: &[u32; 8], x: E) -> E {
    let (a, b) = (places(a, at), places(b, at));
    // SAFETY: a point and the next, two numbers each.
    let [v0, d0, v1, d1] = unsafe { E::between(&a, &b, along) };
    cubic(v0, d0, v1, d1, x)
}

/// Which point each phase comes after, and how far on it is to the next, 0 to
/// 1.
#[inline(always)]
fn place<E: Eight>(phase: E::Whole, bits: u32) -> ([u32; 8], E) {
    let part = phase.up(bits).down(8).real() * E::all(1.0 / 16_777_216.0);
    (phase.down(32 - bits).each(), part)
}

/// The points on either side of each of those places, in frames that begin at
/// `frames` and have more points than any of the places.
#[inline(always)]
fn points<E: Eight>(frames: [*const Point; 8], at: &[u32; 8]) -> [E; 4] {
    // SAFETY: a point and the next, two numbers each.
    unsafe { E::rows(&places(frames, at)) }
}

/// Where those are.
#[inline(always)]
fn places(frames: [*const Point; 8], at: &[u32; 8]) -> [*const f32; 8] {
    let mut from = [std::ptr::null::<f32>(); 8];
    for ((from, frame), at) in from.iter_mut().zip(frames).zip(at) {
        // SAFETY: a phase's top `bits` bits are less than the points in a
        // cycle, and there is one more after those.
        *from = unsafe { frame.add(*at as usize).cast() };
    }
    from
}

/// The cubic with these values and slopes at its ends.
#[inline(always)]
fn cubic<E: Eight>(v0: E, d0: E, v1: E, d1: E, x: E) -> E {
    let up = v1 - v0;
    let cube = (d0 + d1) - (up + up);
    let square = (up - d0) - cube;
    v0 + x * (d0 + x * (square + x * cube))
}

/// The harmonics of a cycle that is given as a function of how far round it is,
/// 0 to 1, up to `most` of them. What it is on average is left out.
pub fn harmonics(most: usize, wave: impl Fn(f64) -> f64) -> Partials {
    // Read so finely that what an edge folds back is far below what it makes.
    let n = (most * 32).next_power_of_two();
    let mut fft = Fft::new(n);
    let at = |k: usize| wave((k as f64 + 0.5) / n as f64) as f32;
    let mut re: Vec<f32> = (0..n).map(at).collect();
    let mut im = vec![0.0; n];
    fft.forward(&mut re, &mut im);
    let scale = 2.0 / n as f32;
    (1..=most)
        .map(|k| {
            // The samples were taken half a step late.
            let late = std::f32::consts::PI * k as f32 / n as f32;
            let (c, s) = (late.cos(), late.sin());
            let (a, b) = (re[k] * scale, -im[k] * scale);
            [a * c - b * s, b * c + a * s]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::wide::{on_path, Loops, Path};
    use super::*;

    fn saw() -> Bank {
        let partials: Partials = (1..=512).map(|k| [0.0, 1.0 / k as f32]).collect();
        let square = (1..=512).map(|k| [0.0, (k % 2) as f32 / k as f32]);
        Bank::new(&[partials, square.collect()], 512, Loud::AsGiven)
    }

    /// A level read anywhere is the sum of its harmonics.
    #[test]
    fn what_is_read_is_the_sum_of_the_harmonics() {
        let bank = saw();
        for (level, most) in [(0, 8e-4), (1, 3e-4), (4, 3e-4), (9, 1e-5)] {
            let l = bank.levels()[level];
            let mut worst = 0.0f64;
            for k in 0..400u32 {
                let phase = k.wrapping_mul(2_654_435_761);
                let whole = <Loops as Eight>::Whole::all(phase);
                let is = read::<Loops>(bank.frame(level, 0), whole).each()[0];
                let x = f64::from(phase) / 4_294_967_296.0 * std::f64::consts::TAU;
                let to_be: f64 = (1..=l.harmonics)
                    .map(|h| (x * h as f64).sin() / h as f64)
                    .sum();
                worst = worst.max((f64::from(is) - to_be).abs());
            }
            assert!(worst < most, "level {level}: out by {worst:.2e}");
        }
    }

    #[test]
    fn half_way_between_two_frames_is_half_of_each_and_every_path_agrees() {
        let bank = saw();
        let phases: [u32; 8] = std::array::from_fn(|k| (k as u32).wrapping_mul(987_654_321));
        #[inline(always)]
        fn work<E: Eight>(bank: &Bank, phases: &[u32; 8], out: &mut Vec<[u32; 8]>) {
            let phase = E::Whole::of(phases);
            let [a, b] = [0, 1].map(|f| bank.frame(2, f));
            let half = between::<E>(a, b, E::all(0.5), phase);
            let each = Frames::new([(a, b); 8]).read::<E>(E::all(0.5), phase);
            for x in [read::<E>(a, phase), read::<E>(b, phase), half, each] {
                out.push(x.each().map(f32::to_bits));
            }
        }
        let mut runs = Vec::new();
        for path in Path::all() {
            let mut out = Vec::new();
            let (bank, phases, to) = (&bank, &phases, &mut out);
            on_path!(
                path,
                work(bank: &Bank, phases: &[u32; 8], to: &mut Vec<[u32; 8]>)
            );
            runs.push(out);
        }
        assert!(runs.windows(2).all(|w| w[0] == w[1]));
        for k in 0..8 {
            let [a, b, half, each] = [0, 1, 2, 3].map(|n| f32::from_bits(runs[0][n][k]));
            assert!((half - 0.5 * (a + b)).abs() < 1e-6);
            assert!((half - each).abs() < 1e-4);
        }
    }

    #[test]
    fn a_level_is_chosen_with_room_for_all_of_it() {
        let bank = saw();
        for (turns, harmonics) in [(1e-5, 512), (0.5 / 512.0, 512), (0.501 / 512.0, 256)] {
            let level = bank.level(turns, 0.5);
            assert_eq!(bank.levels()[level].harmonics, harmonics, "{turns}");
        }
        for k in 1..2_000 {
            let turns = k as f32 / 4_000.0;
            let l = bank.levels()[bank.level(turns, 0.5)];
            assert!(l.harmonics as f32 * turns <= 0.5, "{turns}: {l:?}");
        }
        assert_eq!(bank.levels()[bank.level(7.0, 0.5)].harmonics, 1);
        assert_eq!(bank.level(f32::NAN, 0.5), 0);
    }

    #[test]
    fn a_wave_is_taken_apart_and_put_together_again() {
        let partials = harmonics(64, |x| 2.0 * x - 1.0);
        for (k, [cos, sin]) in partials.iter().enumerate() {
            let to_be = -2.0 / (std::f32::consts::PI * (k + 1) as f32);
            assert!(
                (sin - to_be).abs() < 2e-4 && cos.abs() < 2e-4,
                "{k}: {cos} {sin}"
            );
        }
        let bank = Bank::new(&[harmonics(256, |x| (x * 9.0).fract())], 256, Loud::Alike);
        let top = (0..1000).map(|k| bank.drawn(0.0, k as f32 / 1000.0).abs());
        assert!((top.fold(0.0f32, f32::max) - 1.0).abs() < 0.02);
    }
}
