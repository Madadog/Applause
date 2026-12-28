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

use super::fast::sin_pi;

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
    pub(super) fn at(self, k: usize) -> f32 {
        self.from + self.by * ALONG[k]
    }

    /// Whether it is nothing all the way.
    #[inline]
    pub(super) fn none(self) -> bool {
        self.from == 0.0 && self.by == 0.0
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

/// What is left to add to a jump of one, at `d` samples from it, so that it
/// goes over four samples as a band-limited one would. The shape was fitted for
/// what comes back: least where the ear is sharpest, and paid for over 12 kHz.
struct Rest;

impl Rest {
    const C: [f32; 5] = [
        0.044_032_04,
        -0.065_390_34,
        0.121_818_31,
        -0.059_993_97,
        0.008_870_45,
    ];

    #[inline]
    fn step(d: f32) -> f32 {
        let u = 2.0 - d;
        let u = if u > 0.0 { u } else { 0.0 };
        let [a, b, c, d, e] = Self::C;
        u * u * u * (a + u * (b + u * (c + u * (d + u * e))))
    }

    /// The same for a corner: the sum of the one above.
    #[inline]
    fn corner(d: f32) -> f32 {
        let u = 2.0 - d;
        let u = if u > 0.0 { u } else { 0.0 };
        let [a, b, c, d, e] = Self::C;
        let q = u * u;
        q * q * (a / 4.0 + u * (b / 5.0 + u * (c / 6.0 + u * (d / 7.0 + u * e / 8.0))))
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
    /// The furthest it goes in a sample, if it goes evenly.
    by: Option<u32>,
}

const TURN: f32 = 4_294_967_296.0;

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
            by: Some(by),
        }
    }

    /// Whether the block is clear of a jump at `place`, two samples either
    /// side and all: most blocks of a low note are, and then there is nothing
    /// to bend.
    #[inline]
    fn clear_of(&self, place: u32) -> bool {
        // Nineteen steps are the fifteen in the block and the four round it.
        let Some(by) = self.by.filter(|by| *by < u32::MAX / 20) else {
            return false;
        };
        let past = self.at[0].wrapping_sub(place).wrapping_sub(2 * by);
        past <= u32::MAX - 19 * by
    }

    /// The same pushed ahead and held back by `push` turns. `was` is where the
    /// sample before the block was, and becomes where its last one is.
    #[inline]
    pub(super) fn pushed(mut self, push: &Block, was: &mut u32, fresh: bool) -> Self {
        self.by = None;
        for (a, x) in self.at.iter_mut().zip(push) {
            // Up to two turns either way, in quarters of the smallest step.
            *a = a.wrapping_add(((x * (TURN / 4.0)) as i32 as u32) << 2);
        }
        let mut before = [0; TICK];
        before[1..].copy_from_slice(&self.at[..TICK - 1]);
        before[0] = match fresh {
            true => self.at[0].wrapping_sub((TURN / self.per[0]) as u32),
            false => *was,
        };
        *was = self.at[TICK - 1];
        for k in 0..TICK {
            let by = (self.at[k].wrapping_sub(before[k]) as i32 as f32).abs();
            // Standing still, a jump has no samples to be spread over.
            self.per[k] = TURN / if by > 1_000.0 { by } else { 1_000.0 };
        }
        self
    }

    /// The same wave, `part` of a turn behind.
    #[inline]
    fn behind(&self, part: Ramp) -> Self {
        // Moving, it goes a little faster or slower than it did.
        let more = (part.by * TURN).abs() as u32;
        let mut at = [0; TICK];
        for (k, a) in at.iter_mut().enumerate() {
            *a = self.at[k].wrapping_sub((part.at(k) * TURN) as i32 as u32);
        }
        Self {
            at,
            per: self.per,
            by: self.by.filter(|by| more <= *by).map(|by| by + more),
        }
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

/// How far round, from −1 to 1, with the jump half way.
#[inline]
fn round(at: u32) -> f32 {
    at as i32 as f32 * (2.0 / TURN)
}

/// Add `gain` of a saw going up, with its jump half way round.
#[inline]
fn saw(out: &mut Block, p: &Phases, gain: Ramp) {
    if p.clear_of(1 << 31) {
        for k in 0..TICK {
            out[k] += gain.at(k) * round(p.at[k]);
        }
        return;
    }
    for k in 0..TICK {
        let x = round(p.at[k]);
        let rest = Rest::step((1.0 - x.abs()) * 0.5 * p.per[k]);
        out[k] += gain.at(k) * (x - (2.0 * rest).copysign(x));
    }
}

#[inline]
fn triangle(out: &mut Block, p: &Phases, gain: Ramp) {
    let from_top = |at: u32| (at.wrapping_sub(1 << 30) as i32 as f32 * (1.0 / TURN)).abs();
    if p.clear_of(1 << 30) && p.clear_of(3 << 30) {
        for k in 0..TICK {
            out[k] += gain.at(k) * (1.0 - 4.0 * from_top(p.at[k]));
        }
        return;
    }
    for k in 0..TICK {
        let (d, per) = (from_top(p.at[k]), p.per[k]);
        let bent = Rest::corner((0.5 - d) * per) - Rest::corner(d * per);
        out[k] += gain.at(k) * (1.0 - 4.0 * d + 8.0 / per * bent);
    }
}

#[inline]
fn sine(out: &mut Block, p: &Phases, gain: Ramp) {
    for k in 0..TICK {
        out[k] += gain.at(k) * sin_pi(round(p.at[k]));
    }
}

/// A wave begun again whenever `lead` is.
struct Synced<'p> {
    lead: &'p Phases,
    /// Turns of this one to a turn of that.
    ratio: f32,
}

/// `x` less the whole numbers in it, for an `x` that is not under 0.
#[inline]
fn part(x: f32) -> f32 {
    x - x as i32 as f32
}

impl Synced<'_> {
    /// Bend the jump back to the beginning, for a wave that is at `end` when it
    /// comes and at `start` after it.
    #[inline]
    fn begin_again(&self, out: &mut Block, start: f32, end: f32, gain: Ramp) {
        let height = start - end;
        for k in 0..TICK {
            let turn = self.lead.at[k] as f32 * (1.0 / TURN);
            let (after, d) = match turn < 0.5 {
                true => (-1.0, turn),
                false => (1.0, 1.0 - turn),
            };
            out[k] += gain.at(k) * after * height * Rest::step(d * self.lead.per[k]);
        }
    }

    /// A saw that jumps at `at`.
    fn saw(&self, out: &mut Block, at: f32, gain: Ramp) {
        let ratio = self.ratio;
        let naive = |x: f32| 2.0 * part(x - at + 1.0) - 1.0;
        // Its own jumps come as often as there is room for between two
        // beginnings. The last of them, and the first after a beginning.
        let last = (63 - (64.0 + at - ratio) as i32) as f32 + at;
        let first = if at > 0.0 { at } else { 1.0 };
        let last_on = if last > 0.0 { 2.0 } else { 0.0 };
        let first_on = if first < ratio { 2.0 } else { 0.0 };
        for k in 0..TICK {
            let turn = self.lead.at[k] as f32 * (1.0 / TURN);
            let (per, per_own) = (self.lead.per[k], self.lead.per[k] / ratio);
            let own = turn * ratio;
            let here = ((own - at + 1.5) as i32 - 1) as f32 + at;
            let comes = if here > 0.0 && here < ratio { 2.0 } else { 0.0 };
            let d = (own - here) * per_own;
            let y = naive(own) + (comes * Rest::step(d.abs())).copysign(d)
                // A beginning ago, and a beginning ahead.
                + last_on * Rest::step((ratio - last) * per_own + turn * per)
                - first_on * Rest::step(first * per_own + (1.0 - turn) * per);
            out[k] += gain.at(k) * y;
        }
        self.begin_again(out, naive(0.0), naive(ratio * 0.999_99), gain);
    }

    /// A triangle. Its corners are left as they are: what they bring back is
    /// far under the jumps'.
    fn triangle(&self, out: &mut Block, gain: Ramp) {
        let naive = |x: f32| 1.0 - 4.0 * (part(x + 0.25) - 0.5).abs();
        for k in 0..TICK {
            out[k] += gain.at(k) * naive(self.lead.at[k] as f32 * (1.0 / TURN) * self.ratio);
        }
        self.begin_again(out, naive(0.0), naive(self.ratio), gain);
    }

    fn sine(&self, out: &mut Block, gain: Ramp) {
        let naive = |x: f32| {
            let x = 2.0 * part(x);
            sin_pi(if x < 1.0 { x } else { x - 2.0 })
        };
        for k in 0..TICK {
            out[k] += gain.at(k) * naive(self.lead.at[k] as f32 * (1.0 / TURN) * self.ratio);
        }
        self.begin_again(out, 0.0, naive(self.ratio), gain);
    }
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
            plain: ((by - 0.2) * 20.0).clamp(0.0, 1.0),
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
        if self.plain > 0.0 {
            let mut plain = [0.0; TICK];
            sine(&mut plain, p, Ramp::ONE);
            for k in 0..TICK {
                out[k] += (0.64 * plain[k] - out[k]) * self.plain;
            }
        }
        out
    }

    /// The wave begun again every time another goes round: `lead` is the other,
    /// and this one turns `ratio` times while it turns once.
    pub(super) fn synced(&self, lead: &Phases, ratio: f32) -> Block {
        let mut out = [0.0; TICK];
        let (a, b) = self.gains();
        let w = Synced { lead, ratio };
        match self.between {
            Between::Sine => w.sine(&mut out, a),
            Between::SineAndTriangle => {
                w.sine(&mut out, a);
                w.triangle(&mut out, b);
            }
            Between::TriangleAndSaw => {
                w.triangle(&mut out, a);
                w.saw(&mut out, 0.5, b);
            }
            Between::Saw => w.saw(&mut out, 0.5, a),
            Between::SawAndSquare | Between::SquareAndPulse => {
                w.saw(&mut out, 0.5 + self.width.at(TICK / 2), a);
                w.saw(&mut out, 0.0, b);
            }
        }
        out
    }
}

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
