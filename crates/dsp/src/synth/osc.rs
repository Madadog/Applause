//! **The waves**, sixteen samples at a time and without what a sampled edge
//! adds to them.
//!
//! One line runs through all five: sine, triangle, saw, square, and a pulse as
//! thin as its width says. A place on it is a number from 0 to 4, and anything
//! between two waves is a blend of them, with their fundamentals in step so
//! that nothing cancels on the way. A saw becomes a square by having another
//! saw taken from it, half a turn behind, which is also what a pulse is: no
//! wave here is dearer than two saws.
//!
//! # Edges
//!
//! A jump between two samples holds every frequency, and those over half the
//! sample rate come back as tones that are not in the tune. So the two samples
//! either side of every jump are bent, as if the wave had been smoothed before
//! it was sampled ([`Rest`]). The old synth does the same with one sample
//! either side; with two, what comes back under 8 kHz is 70 dB down instead of
//! 29. What the smoothing takes off the top is put back by [`Voice`], once for
//! however many copies are sounding.
//!
//! A phase is a `u32`, a whole turn being all of it: going round is free, the
//! sum is exact, and four fit in a register.
//!
//! [`Voice`]: super::voice::Voice

use std::num::Wrapping;

use super::wave::{self, Again, TURN};
use crate::parts::wide::whole;

/// Samples worked out at a time.
pub(crate) const TICK: usize = 16;
pub(crate) type Block = [f32; TICK];

/// How many samples into the block each is.
const ALONG: Block = {
    let mut t = [0.0; TICK];
    let mut k = 0;
    while k < TICK {
        t[k] = k as f32;
        k += 1;
    }
    t
};

/// How much of the way each sample is, for something that begins at sample `at`.
const EACH: Block = {
    let mut t = [0.0; TICK];
    let mut k = 0;
    while k < TICK {
        t[k] = 1.0 / (TICK - k) as f32;
        k += 1;
    }
    t
};

/// A value on its way across a block in a straight line.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Ramp {
    from: f32,
    by: f32,
}

impl Ramp {
    const ONE: Self = Self { from: 1.0, by: 0.0 };

    /// `a` at sample `at`, and `b` at the end of the block.
    #[inline]
    pub(crate) fn new(a: f32, b: f32, at: usize) -> Self {
        let by = (b - a) * EACH[at];
        Self {
            from: a - by * at as f32,
            by,
        }
    }

    #[inline]
    pub(crate) fn at(self, k: usize) -> f32 {
        self.from + self.by * ALONG[k]
    }

    /// Whether it is nothing all the way.
    #[inline]
    pub(super) fn none(self) -> bool {
        self.from == 0.0 && self.by == 0.0
    }

    /// Both together.
    #[inline]
    pub(super) fn plus(self, other: Self) -> Self {
        Self {
            from: self.from + other.from,
            by: self.by + other.by,
        }
    }

    #[inline]
    fn map(self, f: impl Fn(f32) -> f32) -> Self {
        let (a, b) = (f(self.from), f(self.from + self.by * TICK as f32));
        Self {
            from: a,
            by: (b - a) / TICK as f32,
        }
    }
}

/// Something that has a value at each of the sixteen: the same one, one on its
/// way in a straight line, or each its own.
pub(crate) trait Each: Copy {
    fn each(self, k: usize) -> f32;
    /// Whether it is nothing all the way.
    fn nothing(self) -> bool;
}

impl Each for f32 {
    #[inline(always)]
    fn each(self, _: usize) -> f32 {
        self
    }
    #[inline]
    fn nothing(self) -> bool {
        self == 0.0
    }
}

impl Each for Ramp {
    #[inline(always)]
    fn each(self, k: usize) -> f32 {
        self.at(k)
    }
    #[inline]
    fn nothing(self) -> bool {
        self.none()
    }
}

impl Each for &Block {
    #[inline(always)]
    fn each(self, k: usize) -> f32 {
        self[k]
    }
    #[inline]
    fn nothing(self) -> bool {
        // All of them without a look in between, which is four at a time.
        let mut some = false;
        for x in self {
            some |= *x != 0.0;
        }
        !some
    }
}

/// Where a wave is at each sample of the block, and how many samples a turn
/// takes there.
pub(super) struct Phases {
    at: [u32; TICK],
    per: Block,
    speed: Speed,
}

/// How far it goes in a sample.
#[derive(Clone, Copy)]
enum Speed {
    /// Evenly, so far at most.
    Even(u32),
    /// Now faster and now slower, or back, but nowhere further than this.
    Any(u32),
}

/// The most of a turn anything goes in a sample.
pub(super) const FASTEST: f32 = 0.49;

#[inline]
fn turned(x: f32) -> u32 {
    wave::turned(x).0
}

/// What all copies of a wave have in common over the block: how many times as
/// fast they go at each sample, and how far ahead they are pushed.
pub(super) struct Sway {
    times: Block,
    /// How many steady samples they have gone before each, and in all.
    gone: Block,
    whole: f32,
    /// How far ahead, and how much further than a sample ago.
    ahead: [u32; TICK],
    more: Block,
}

impl Sway {
    /// Of something that begins at sample `first` and goes `by` turns in a
    /// steady one. `was` is how far ahead it was a sample ago, if it was
    /// anywhere.
    #[inline]
    pub(super) fn new(
        times: Option<&Block>,
        ahead: Option<&Block>,
        was: &mut Option<u32>,
        first: usize,
        by: f32,
    ) -> Self {
        let mut sway = Self {
            times: [1.0; TICK],
            gone: [0.0; TICK],
            whole: 0.0,
            ahead: [0; TICK],
            more: [0.0; TICK],
        };
        if let Some(times) = times {
            let most = FASTEST / by;
            for k in 0..TICK {
                sway.times[k] = if times[k] < most { times[k] } else { most };
            }
        }
        for k in first..TICK {
            sway.gone[k] = sway.whole;
            sway.whole += sway.times[k];
        }
        if let Some(ahead) = ahead {
            sway.ahead = ahead.map(turned);
            let mut before = [was.unwrap_or(sway.ahead[first]); TICK];
            before[1..].copy_from_slice(&sway.ahead[..TICK - 1]);
            sway.more = between(&sway.ahead, &before);
            if first > 0 {
                sway.more[first] = 0.0;
            }
        }
        *was = Some(sway.ahead[TICK - 1]);
        sway
    }
}

/// `x` turns, from none up to eight, in sixteenths of the smallest step.
#[inline]
fn gone(x: f32) -> u32 {
    (whole(x * (TURN / 16.0)) as u32) << 4
}

impl Phases {
    /// A steady one.
    #[inline]
    pub(super) fn steady(from: u32, by: u32) -> Self {
        let per = TURN / (by.max(1) as f32);
        let mut at = [0; TICK];
        let mut p = from;
        for a in &mut at {
            *a = p;
            p = p.wrapping_add(by);
        }
        Self {
            at,
            per: [per; TICK],
            speed: Speed::Even(by),
        }
    }

    /// One that is at `from` before anything moves it, and goes `by` turns in a
    /// steady sample; and where it is after the last.
    #[inline]
    pub(super) fn swayed(from: u32, by: f32, sway: &Sway) -> (Self, u32) {
        let (mut at, mut each) = ([0; TICK], [0.0; TICK]);
        let step = by * TURN;
        for k in 0..TICK {
            at[k] = from
                .wrapping_add(gone(by * sway.gone[k]))
                .wrapping_add(sway.ahead[k]);
            each[k] = step * sway.times[k] + sway.more[k];
        }
        let to = from.wrapping_add(gone(by * sway.whole));
        (Self::of(at, each), to)
    }

    /// The same, and pushed ahead and held back by `push` turns of its own.
    #[inline]
    pub(super) fn swayed_and_pushed(
        from: u32,
        by: f32,
        sway: &Sway,
        push: &Block,
        was: &mut u32,
        fresh: Option<usize>,
    ) -> (Self, u32) {
        let mut at = [0; TICK];
        for k in 0..TICK {
            at[k] = from
                .wrapping_add(gone(by * sway.gone[k]))
                .wrapping_add(sway.ahead[k])
                .wrapping_add(turned(push[k]));
        }
        let to = from.wrapping_add(gone(by * sway.whole));
        let step = (by * TURN) as u32;
        (Self::after(at, was, fresh.map(|first| (first, step))), to)
    }

    /// The same pushed ahead and held back by `push` turns. `was` is where the
    /// sample before the block was, and becomes where its last one is; one that
    /// is `fresh` was nowhere before sample `first`.
    #[inline]
    pub(super) fn pushed(self, push: &Block, was: &mut u32, fresh: Option<usize>) -> Self {
        let mut at = self.at;
        for (a, x) in at.iter_mut().zip(push) {
            *a = a.wrapping_add(turned(*x));
        }
        let step = |first: usize| (first, (TURN / self.per[first]) as u32);
        Self::after(at, was, fresh.map(step))
    }

    /// At `at`, wherever that is from where it was. What is `fresh` came as far
    /// as that to the first sample it is at.
    #[inline]
    fn after(at: [u32; TICK], was: &mut u32, fresh: Option<(usize, u32)>) -> Self {
        let mut before = [0; TICK];
        before[1..].copy_from_slice(&at[..TICK - 1]);
        before[0] = *was;
        if let Some((first, step)) = fresh {
            before[first] = at[first].wrapping_sub(step);
        }
        *was = at[TICK - 1];
        Self::of(at, between(&at, &before))
    }

    /// At `at`, going `by` smallest steps in a sample. Standing still, a jump has
    /// no samples to be spread over, so it is never slower than a thousand.
    #[inline]
    fn of(at: [u32; TICK], by: Block) -> Self {
        // The bits of numbers that are not under 0 are in the same order.
        let mut fastest = 0;
        let mut per = [0.0; TICK];
        for k in 0..TICK {
            let by = by[k].abs();
            per[k] = TURN / if by > 1_000.0 { by } else { 1_000.0 };
            fastest = fastest.max(by.to_bits() as i32);
        }
        Self {
            at,
            per,
            speed: Speed::Any(f32::from_bits(fastest as u32) as u32),
        }
    }

    /// Whether the block is clear of a jump at `place`, two samples either
    /// side and all: most blocks of a low note are, and then there is nothing
    /// to bend.
    #[inline]
    fn clear_of(&self, place: u32) -> bool {
        match self.speed {
            // Nineteen steps are the fifteen in the block and the four round it.
            Speed::Even(by) if by < u32::MAX / 20 => {
                let past = self.at[0].wrapping_sub(place).wrapping_sub(2 * by);
                past <= u32::MAX - 19 * by
            }
            // A little more than two samples, for what is lost in rounding.
            Speed::Any(by) if by < u32::MAX / 10 => {
                let near = 2 * by + by / 16 + 1_000;
                let mut clear = true;
                for at in self.at {
                    clear &= at.wrapping_sub(place).wrapping_add(near) > 2 * near;
                }
                clear
            }
            _ => false,
        }
    }

    /// The same wave, `part` of a turn behind.
    #[inline]
    fn behind(&self, part: Ramp) -> Self {
        // Moving, it goes a little faster or slower than it did.
        let more = (part.by * TURN).abs() as u32;
        let mut at = [0; TICK];
        for (k, a) in at.iter_mut().enumerate() {
            *a = self.at[k].wrapping_sub(whole(part.at(k) * TURN) as u32);
        }
        let speed = match self.speed {
            Speed::Even(by) if more <= by => Speed::Even(by + more),
            Speed::Even(by) | Speed::Any(by) => Speed::Any(by.saturating_add(more)),
        };
        Self {
            at,
            per: self.per,
            speed,
        }
    }

    /// The same where each has a part of its own, that is `by` more than it was
    /// a sample ago.
    #[inline]
    fn behind_each(&self, part: impl Each, by: impl Each) -> Self {
        let (mut at, mut each) = ([0; TICK], [0.0; TICK]);
        for k in 0..TICK {
            at[k] = self.at[k].wrapping_sub(whole(part.each(k) * TURN) as u32);
            each[k] = TURN / self.per[k] - TURN * by.each(k);
        }
        Self::of(at, each)
    }

    /// Half a turn behind.
    #[inline]
    fn opposite(&self) -> Self {
        Self {
            at: self.at.map(|a| a.wrapping_add(1 << 31)),
            ..*self
        }
    }
}

/// How far it is from each of `before` to each of `at`, whichever way is
/// shorter.
#[inline]
fn between(at: &[u32; TICK], before: &[u32; TICK]) -> Block {
    let mut by = [0.0; TICK];
    for k in 0..TICK {
        by[k] = at[k].wrapping_sub(before[k]) as i32 as f32;
    }
    by
}

/// Add `gain` of `wave` at every sample: what the waves are for one is done four
/// at a time by the compiler.
#[inline(always)]
fn add(out: &mut Block, gain: impl Each, wave: impl Fn(usize) -> f32) {
    for (k, out) in out.iter_mut().enumerate() {
        *out += gain.each(k) * wave(k);
    }
}

/// Add `gain` of a saw going up, with its jump half way round.
#[inline]
fn saw(out: &mut Block, p: &Phases, gain: impl Each) {
    match p.clear_of(1 << 31) {
        true => add(out, gain, |k| wave::round(Wrapping(p.at[k]))),
        false => add(out, gain, |k| wave::saw(Wrapping(p.at[k]), p.per[k])),
    }
}

#[inline]
fn triangle(out: &mut Block, p: &Phases, gain: impl Each) {
    match p.clear_of(1 << 30) && p.clear_of(3 << 30) {
        true => add(out, gain, |k| wave::sharp(Wrapping(p.at[k]))),
        false => add(out, gain, |k| wave::triangle(Wrapping(p.at[k]), p.per[k])),
    }
}

#[inline]
fn sine(out: &mut Block, p: &Phases, gain: impl Each) {
    add(out, gain, |k| wave::sine(Wrapping(p.at[k])));
}

/// How loud the triangle is beside the others: what it always was.
pub(super) const TRIANGLE: f32 = 0.9;

/// The wave for whoever draws it: how high it is `t` of the way round (0 to 1),
/// at a place along the line and a width. With corners as sharp as they would
/// be if there were no highest frequency.
pub fn drawn(place: f32, width: f32, t: f32) -> f32 {
    let form = Form::new(place, place, Ramp::new(width, width, 0), 0, 0.0);
    let (a, b) = form.gains();
    let (a, b) = (a.at(0), b.at(0));
    let part = |t: f32| t - t.floor();
    // As the phases are: nothing at the start, and over the top half way.
    let saw = |t: f32| 2.0 * part(t + 0.5) - 1.0;
    let sine = (t * std::f32::consts::TAU).sin();
    let triangle = 1.0 - 4.0 * (part(t + 0.25) - 0.5).abs();
    match form.between {
        Between::Sine => a * sine,
        Between::SineAndTriangle => a * sine + b * triangle,
        Between::TriangleAndSaw => a * triangle + b * saw(t),
        Between::Saw => a * saw(t),
        Between::SawAndSquare => a * saw(t) + b * saw(t + 0.5),
        Between::SquareAndPulse => a * saw(t - form.width.at(0)) + b * saw(t + 0.5),
    }
}

/// What wave, over a block: a place between two on the line, and the width.
#[derive(Clone, Copy, Debug)]
pub(super) struct Form {
    pub(super) between: Between,
    /// How far from the first to the second, 0 to 1.
    pub(super) part: Ramp,
    /// Where the pulse falls, as a share of the turn.
    pub(super) width: Ramp,
    /// How much of it is only a sine, because it is so high that there is room
    /// for nothing else.
    pub(super) plain: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Between {
    Sine,
    /// Half way between two waves, or on the first of them.
    SineAndTriangle,
    TriangleAndSaw,
    Saw,
    SawAndSquare,
    SquareAndPulse,
}

impl Form {
    /// From place `a` to place `b` along the line, the first reached at sample
    /// `from`, at `by` turns a sample.
    #[inline]
    pub(super) fn new(a: f32, b: f32, width: Ramp, from: usize, by: f32) -> Self {
        // Which pair it is between is the end's to say; the waves meet where
        // one pair ends and the next begins.
        let pair = (b as i32).clamp(0, 3);
        let first = pair as f32;
        let within = |x: f32| (x - first).clamp(0.0, 1.0);
        let part = Ramp::new(within(a), within(b), from);
        let between = match pair {
            0 if part.none() => Between::Sine,
            0 => Between::SineAndTriangle,
            1 => Between::TriangleAndSaw,
            2 if part.none() => Between::Saw,
            2 => Between::SawAndSquare,
            _ => Between::SquareAndPulse,
        };
        let width = match between {
            Between::SquareAndPulse => width.map(|w| w - 0.5).times(part),
            _ => Ramp::default(),
        };
        Self {
            between,
            part,
            width,
            plain: plain(by),
        }
    }

    /// The two waves it is between, and how much there is of each.
    #[inline]
    fn gains(&self) -> (Ramp, Ramp) {
        let rest = self.part.map(|x| 1.0 - x);
        match self.between {
            Between::Sine | Between::Saw => (Ramp::ONE, Ramp::default()),
            Between::SineAndTriangle => (rest, self.part.map(|x| x * TRIANGLE)),
            Between::TriangleAndSaw => (rest.map(|x| x * TRIANGLE), self.part),
            Between::SawAndSquare => (Ramp::ONE, self.part.map(|x| -x)),
            Between::SquareAndPulse => (Ramp::ONE, Ramp::ONE.map(|x| -x)),
        }
    }

    /// The wave.
    #[inline]
    pub(super) fn wave(&self, p: &Phases) -> Block {
        let mut out = [0.0; TICK];
        let (a, b) = self.gains();
        match self.between {
            Between::Sine => sine(&mut out, p, a),
            Between::SineAndTriangle => {
                sine(&mut out, p, a);
                triangle(&mut out, p, b);
            }
            Between::TriangleAndSaw => {
                triangle(&mut out, p, a);
                saw(&mut out, p, b);
            }
            Between::Saw => saw(&mut out, p, a),
            Between::SawAndSquare => {
                saw(&mut out, p, a);
                saw(&mut out, &p.opposite(), b);
            }
            Between::SquareAndPulse => {
                // The edge that falls is where the width is; the one that rises
                // stays.
                match self.width.none() {
                    true => saw(&mut out, p, a),
                    false => saw(&mut out, &p.behind(self.width), a),
                }
                saw(&mut out, &p.opposite(), b);
            }
        }
        thinned(&mut out, p, self.plain);
        out
    }

    /// The wave begun again every time another goes round: `lead` is the other,
    /// and this one turns `ratio` times while it turns once.
    pub(super) fn synced(&self, lead: &Phases, ratio: f32) -> Block {
        let mut out = [0.0; TICK];
        let (a, b) = self.gains();
        let w = |k: usize| Again::new(Wrapping(lead.at[k]), lead.per[k], ratio, 0.0);
        match self.between {
            Between::Sine => add(&mut out, a, |k| w(k).sine()),
            Between::SineAndTriangle => {
                add(&mut out, a, |k| w(k).sine());
                add(&mut out, b, |k| w(k).triangle());
            }
            Between::TriangleAndSaw => {
                add(&mut out, a, |k| w(k).triangle());
                add(&mut out, b, |k| w(k).saw(0.5));
            }
            Between::Saw => add(&mut out, a, |k| w(k).saw(0.5)),
            Between::SawAndSquare | Between::SquareAndPulse => {
                add(&mut out, a, |k| w(k).saw(0.5 + self.width.at(TICK / 2)));
                add(&mut out, b, |k| w(k).saw(0.0));
            }
        }
        out
    }
}

/// How much there is of the sine, the triangle, the saw and the one half a turn
/// behind it, at `place` along the line; and how far behind the first saw is, for
/// this width.
#[inline(always)]
pub(super) fn mixed(place: f32, width: f32) -> ([f32; 4], f32) {
    let part = |from: f32| (place - from).clamp(0.0, 1.0);
    let gains = [
        1.0 - part(0.0),
        TRIANGLE * (part(0.0) - part(1.0)),
        part(1.0),
        -part(2.0),
    ];
    (gains, (width - 0.5) * part(3.0))
}

/// What wave, where each sample of the block is something else.
#[derive(Clone, Copy, Debug)]
pub(super) struct Forms {
    /// See [`mixed`]; and whether there is any.
    gains: [Block; 4],
    any: [bool; 4],
    /// How far behind the first of the two saws is, and how much more than a
    /// sample ago.
    behind: [Block; 2],
    moves: bool,
    plain: f32,
}

impl Forms {
    /// Of waves at `place` along the line and with these widths, at `by` turns a
    /// sample. `was` is how far behind the first of the saws was a sample ago.
    #[inline]
    pub(super) fn new(place: &Block, width: &Block, by: f32, was: &mut f32) -> Self {
        let mut gains = [[0.0; TICK]; 4];
        let mut behind = [[0.0; TICK]; 2];
        for k in 0..TICK {
            let ([a, b, c, d], e) = mixed(place[k], width[k]);
            (gains[0][k], gains[1][k]) = (a, b);
            (gains[2][k], gains[3][k]) = (c, d);
            behind[0][k] = e;
        }
        behind[1][0] = behind[0][0] - *was;
        for k in 1..TICK {
            behind[1][k] = behind[0][k] - behind[0][k - 1];
        }
        *was = behind[0][TICK - 1];
        Self {
            any: [0, 1, 2, 3].map(|n| !(&gains[n]).nothing()),
            moves: !(&behind[0]).nothing() || !(&behind[1]).nothing(),
            gains,
            behind,
            plain: plain(by),
        }
    }

    #[inline]
    pub(super) fn wave(&self, p: &Phases) -> Block {
        let mut out = [0.0; TICK];
        let [a, b, c, d] = &self.gains;
        if self.any[0] {
            sine(&mut out, p, a);
        }
        if self.any[1] {
            triangle(&mut out, p, b);
        }
        if self.any[2] {
            match self.moves {
                false => saw(&mut out, p, c),
                true => {
                    let [part, more] = &self.behind;
                    saw(&mut out, &p.behind_each(part, more), c);
                }
            }
        }
        if self.any[3] {
            saw(&mut out, &p.opposite(), d);
        }
        thinned(&mut out, p, self.plain);
        out
    }

    /// The same begun again every time another goes round: see [`Form::synced`].
    /// It is pushed `ahead` by so many turns.
    pub(super) fn synced(&self, lead: &Phases, ratio: &Block, ahead: &Block) -> Block {
        let mut out = [0.0; TICK];
        let [a, b, c, d] = &self.gains;
        let w = |k: usize| Again::new(Wrapping(lead.at[k]), lead.per[k], ratio[k], ahead[k]);
        if self.any[0] {
            add(&mut out, a, |k| w(k).sine());
        }
        if self.any[1] {
            add(&mut out, b, |k| w(k).triangle());
        }
        if self.any[2] {
            add(&mut out, c, |k| w(k).saw(0.5 + self.behind[0][k]));
        }
        if self.any[3] {
            add(&mut out, d, |k| w(k).saw(0.0));
        }
        out
    }
}

/// How much of a wave at `by` turns a sample is only a sine.
#[inline]
pub(super) fn plain(by: f32) -> f32 {
    ((by - 0.2) * 20.0).clamp(0.0, 1.0)
}

/// `part` of `out` made a sine.
#[inline]
fn thinned(out: &mut Block, p: &Phases, part: f32) {
    if part > 0.0 {
        let mut plain = [0.0; TICK];
        sine(&mut plain, p, Ramp::ONE);
        for k in 0..TICK {
            out[k] += (PLAIN * plain[k] - out[k]) * part;
        }
    }
}
/// How loud that sine is.
pub(super) const PLAIN: f32 = 0.64;

impl Ramp {
    /// Two of them multiplied, near enough in a straight line for a block.
    #[inline]
    fn times(self, other: Self) -> Self {
        let end = |r: Self| r.from + r.by * TICK as f32;
        let (a, b) = (self.from * other.from, end(self) * end(other));
        Self {
            from: a,
            by: (b - a) / TICK as f32,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wave_that_is_drawn_is_the_one_that_is_made() {
        for step in 0..=16 {
            let place = step as f32 / 4.0;
            for width in [0.5, 0.2, 0.8] {
                let still = Ramp::new(width, width, 0);
                let by = 1.0 / 1024.0;
                let form = Form::new(place, place, still, 0, by);
                for n in 0..64u32 {
                    let from = n << 26;
                    let made = form.wave(&Phases::steady(from, (by * TURN) as u32));
                    for (k, made) in made.iter().enumerate() {
                        let t = from as f32 / TURN + k as f32 * by;
                        let drawn = |t: f32| drawn(place, width, t);
                        // Not within a few samples of a jump.
                        let jumps = (drawn(t - 4.0 * by) - drawn(t + 4.0 * by)).abs() > 0.2;
                        assert!(
                            jumps || (made - drawn(t)).abs() < 0.01,
                            "{place} {width} at {t}: {made} and {}",
                            drawn(t)
                        );
                    }
                }
            }
        }
    }
}
