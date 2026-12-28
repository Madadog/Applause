//! **Curves**: the ways a part of a circuit bends, and the arithmetic under
//! them that is cheap enough to do several times a sample.
//!
//! A part that bends is a [`Bend`]: one of a few [`Shape`]s, scaled to the
//! level at which that part of that circuit runs out of room, and moved off
//! centre when its transistors are not a matched pair. Every shape has a
//! slope of exactly 1 at rest, so a filter that is played quietly is the
//! linear circuit whatever its curves are, even off centre.
//!
//! The solvers ask a bend how much of a value it lets through ([`Bend::share`]);
//! [`circuit`](crate::parts::circuit) has why that is all they need to know.
//!
//! `tan` is a rational fit (a least-squares fit weighted towards the largest
//! error, in `x²`), within 6·10⁻⁶ of the true value (a hundredth of a cent of
//! cutoff) up to 1.46 radians.

use std::num::Wrapping;

use super::num::{Num, Numbers, Turn};
pub use crate::parts::circuit::Shape;
use crate::parts::circuit::{tanh_share, Charge, Line, Share, Tangent, TANH_EDGE};

/// One part that bends: `(F(s·v + b) − F(b)) / (s·F'(b))`, so that its
/// slope at rest is 1 and it runs out of room near `±1/s`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bend<T = f32> {
    pub shape: Shape,
    /// Whether it sits in the middle: `b` is 0.
    centred: bool,
    /// One over the level at which it runs out of room.
    s: T,
    /// How far off centre it sits, from an unmatched pair; 0 for a textbook one.
    b: T,
    /// `F(b)`, taken off so that nothing in gives nothing out.
    fb: T,
    /// `1 / (s·F'(b))`.
    out: T,
}

impl Bend {
    pub const LINE: Bend = Bend {
        shape: Shape::Line,
        centred: true,
        s: 1.0,
        b: 0.0,
        fb: 0.0,
        out: 1.0,
    };

    /// `shape`, running out of room near `±room`.
    pub fn new(shape: Shape, room: f32) -> Self {
        let s = 1.0 / room.max(1e-3);
        Self {
            shape,
            centred: true,
            s,
            b: 0.0,
            fb: 0.0,
            out: 1.0 / s,
        }
    }

    /// The same, `offset` off centre (as a fraction of its room).
    pub fn off_centre(mut self, offset: f32) -> Self {
        self.centred = offset == 0.0;
        self.b = offset;
        self.fb = shape(self.shape, offset);
        self.out = 1.0 / (self.s * slope(self.shape, offset));
        self
    }

    /// Whether it is worked out in the same way as `o`, with other numbers.
    pub fn is_like(&self, o: &Self) -> bool {
        self.shape == o.shape && self.centred == o.centred
    }
}

impl<T: Num> Numbers<T> for Bend<T> {
    type With<U: Num> = Bend<U>;

    #[inline(always)]
    fn turned<U: Num>(&self, by: &mut impl Turn<T, U>) -> Bend<U> {
        Bend {
            shape: self.shape,
            centred: self.centred,
            s: by.one(self.s),
            b: by.one(self.b),
            fb: by.one(self.fb),
            out: by.one(self.out),
        }
    }
}

/// [`Numbers::turned`] for all the curves of a circuit.
#[inline(always)]
pub fn turned<T: Num, U: Num, const N: usize>(
    all: &[Bend<T>; N],
    by: &mut impl Turn<T, U>,
) -> [Bend<U>; N] {
    let mut out = [all[0].turned(by); N];
    for k in 1..N {
        out[k] = all[k].turned(by);
    }
    out
}

impl<T: Num> Bend<T> {
    /// What it does to `v`.
    #[inline(always)]
    pub fn at(&self, v: T) -> T {
        match self.shape {
            Shape::Line => v,
            _ => (shape(self.shape, self.s * v + self.b) - self.fb) * self.out,
        }
    }

    /// What it comes to `x` from where it sits.
    #[inline(always)]
    fn far(&self, x: T) -> T {
        (shape(self.shape, x + self.b) - self.fb) * self.out
    }

    /// The slope half way to `x`, which is nearly nothing.
    #[inline(always)]
    fn near(&self, x: T) -> T {
        slope(self.shape, self.b + T::all(0.5) * x) * self.out * self.s
    }

    /// How much of `v` it lets through: `at(v) / v`, undivided.
    #[inline(always)]
    pub fn share(&self, v: T) -> Share<T> {
        let one = T::all(1.0);
        let x = self.s * v;
        if self.centred || self.shape == Shape::Line {
            return self.shape.share(x);
        }
        if self.shape == Shape::Tanh {
            // tanh(x + b) − tanh(b) = tanh(x)·(1 − tanh²b) / (1 + tanh(x)·tanh(b)),
            // and `out` takes the (1 − tanh²b) away again.
            let (p, q) = tanh_share(x);
            return (p, q + x * p * self.fb);
        }
        let (small, edge) = (x.abs(), T::all(1e-3));
        if !small.any_less(edge) {
            return (self.far(x), v);
        }
        let near = self.near(x);
        match T::SEVERAL {
            true => (near.or(self.far(x), small, edge), one.or(v, small, edge)),
            false => (near, one),
        }
    }

    /// Its tangent at `v`, of which it lets `share` through, for the curve that
    /// it feeds: as steep as if it sat in the middle, which is near enough.
    #[inline(always)]
    pub fn tangent(&self, v: T, share: Share<T>) -> Tangent<T> {
        let s = share.0 / share.1;
        Tangent::at(self.shape.slope(self.s * v, s), v, s)
    }

    /// The tangent, if that is near enough to go by. A curve with a knee turns
    /// too fast for it: past the knee it is flat, and its tangent is not.
    #[inline(always)]
    pub fn goes_by(&self, tangent: Tangent<T>) -> Option<Tangent<T>> {
        (self.shape != Shape::Hard).then_some(tangent)
    }

    /// What it does to `v`, if it lets `share` of it through.
    #[inline(always)]
    pub fn through(&self, share: Share<T>, v: T) -> T {
        match self.shape {
            Shape::Line => v,
            _ => v * share.0 / share.1,
        }
    }
}

#[inline(always)]
fn shape<T: Num>(s: Shape, x: T) -> T {
    let one = T::all(1.0);
    match s {
        Shape::Line => x,
        Shape::Tanh => tanh(x),
        Shape::Soft => x / (one + x * x).sqrt(),
        Shape::Hard => x / (one + (x * x) * (x * x)).sqrt().sqrt(),
    }
}

#[inline(always)]
fn slope<T: Num>(s: Shape, x: T) -> T {
    let one = T::all(1.0);
    match s {
        Shape::Line => one,
        Shape::Tanh => {
            let t = tanh(x);
            one - t * t
        }
        Shape::Soft => {
            let r = one / (one + x * x).sqrt();
            r * r * r
        }
        Shape::Hard => {
            let q = one + (x * x) * (x * x);
            one / q.sqrt().sqrt() / q
        }
    }
}

/// `tanh`, to within 4·10⁻⁷, rising everywhere (to within a rounding).
#[inline(always)]
pub fn tanh<T: Num>(x: T) -> T {
    let c = x.most(T::all(-TANH_EDGE)).least(T::all(TANH_EDGE));
    let (p, q) = tanh_share(c);
    c * (p / q)
}

/// `tan(x)` for `0 ≤ x ≤ 1.46`, to within 6·10⁻⁶ of itself: the gain of a
/// trapezoidal integrator, `tan(π·f/rate)`.
#[inline(always)]
pub fn tan<T: Num>(x: T) -> T {
    let n = T::all;
    let u = x * x;
    x * (n(1.0) - n(9.720_9e-2) * u) / (n(1.0) + u * (n(-4.305_763e-1) + u * n(1.025_331e-2)))
}

/// `log2(x)` for `x > 0`, to within 10⁻³: the octaves a cutoff is from
/// somewhere, for a tracking error of a percent or so.
#[inline(always)]
pub fn log2(x: f32) -> f32 {
    let bits = x.to_bits();
    let e = ((bits >> 23) & 0xff) as f32 - 127.0;
    let m = f32::from_bits((bits & 0x007f_ffff) | 0x3f80_0000) - 1.0;
    // log2(1 + m) on [0, 1), a least-squares cubic through both ends.
    e + m * (1.420_864_5 + m * (-0.577_250_7 + m * 0.156_386_1))
}

/// `2^y` for `|y| < 0.1`, to within 10⁻⁷.
#[inline(always)]
pub fn exp2_small<T: Num>(y: T) -> T {
    let n = T::all;
    let z = y * n(std::f32::consts::LN_2);
    n(1.0) + z * (n(1.0) + z * (n(0.5) + z * (n(1.0 / 6.0) + z * n(1.0 / 24.0))))
}

/// [`Numbers::turned`] for what a circuit remembers of its curves.
#[inline(always)]
pub fn line<T: Num, U: Num, const N: usize>(
    all: &[Line<T>; N],
    by: &mut impl Turn<T, U>,
) -> [Line<U>; N] {
    let first = Line((by.one(all[0].0 .0), by.one(all[0].0 .1)));
    let mut out = [first; N];
    for k in 1..N {
        out[k] = Line((by.one(all[k].0 .0), by.one(all[k].0 .1)));
    }
    out
}

/// The same in place, with how far each is from what it is at rest: nothing at
/// all, for one that nothing has happened to.
#[inline(always)]
pub fn rest_of<T: Num, const N: usize>(all: &mut [Line<T>; N], by: &mut impl Turn<T, T>) {
    let one = T::all(1.0);
    for Line((p, q)) in all {
        *p = by.one(*p - one) + one;
        *q = by.one(*q - one) + one;
    }
}

/// And for the tangent of one that feeds another.
#[inline(always)]
pub fn tangent<T: Num, U: Num>(t: &Tangent<T>, by: &mut impl Turn<T, U>) -> Tangent<U> {
    let slope = by.one(t.slope);
    let rest = by.one(t.rest);
    Tangent { slope, rest }
}

/// [`rest_of`] for that.
#[inline(always)]
pub fn rest_tangent<T: Num>(t: &mut Tangent<T>, by: &mut impl Turn<T, T>) {
    let one = T::all(1.0);
    t.slope = by.one(t.slope - one) + one;
    t.rest = by.one(t.rest);
}

/// And for its capacitors.
#[inline(always)]
pub fn charge<T: Num, U: Num, const N: usize>(
    all: &Charge<N, T>,
    by: &mut impl Turn<T, U>,
) -> Charge<N, U> {
    Charge {
        now: by.each(&all.now),
        before: by.each(&all.before),
    }
}

/// The next way of every curve begins where it lets `shares` through.
#[inline(always)]
pub fn begin<T: Num, const N: usize>(all: &mut [Line<T>; N], shares: &[Share<T>; N]) {
    for (line, share) in all.iter_mut().zip(shares) {
        *line = Line(*share);
    }
}

/// Every curve's line for a sample at whose end they let `shares` through.
#[inline(always)]
pub fn lines<T: Num, const N: usize>(
    all: &mut [Line<T>; N],
    shares: &[Share<T>; N],
) -> [Share<T>; N] {
    let mut out = *shares;
    for (out, line) in out.iter_mut().zip(all) {
        *out = line.over(*out);
    }
    out
}

/// The same where only the curve `main` bends.
#[inline(always)]
pub fn only<T: Num, const N: usize>(
    main: usize,
    all: &mut [Line<T>; N],
    shares: &[Share<T>; N],
) -> [Share<T>; N] {
    let one = T::all(1.0);
    let mut out = [(one, one); N];
    out[main] = all[main].over(shares[main]);
    out
}

/// A cheap source of hiss, uniform in ±1.
#[derive(Clone, Copy, Debug)]
pub struct Hiss<T: Num = f32>(pub <T as Num>::Seed);

impl Hiss {
    pub fn new(seed: u32) -> Self {
        Self(Wrapping(seed | 1))
    }
}

impl<T: Num> Hiss<T> {
    #[inline(always)]
    pub fn next(&mut self) -> T {
        T::hiss(&mut self.0)
    }
}

/// A number in ±1 that only `seed` and `what` decide: the same unit always
/// has the same parts.
pub fn part(seed: u32, what: u32) -> f32 {
    // SplitMix32-style finaliser over the pair.
    let mut z = seed
        .wrapping_mul(0x9e37_79b9)
        .wrapping_add(what.wrapping_mul(0x85eb_ca6b))
        .wrapping_add(0x6a09_e667);
    z = (z ^ (z >> 16)).wrapping_mul(0x7feb_352d);
    z = (z ^ (z >> 15)).wrapping_mul(0x846c_a68b);
    z ^= z >> 16;
    (z as f64 / u32::MAX as f64 * 2.0 - 1.0) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tanh_is_close_and_rises() {
        let mut last = -2.0;
        for i in -20_000..=20_000 {
            let x = i as f32 * 0.0006;
            let t = tanh(x);
            assert!((t - x.tanh()).abs() < 1e-6, "{x}");
            assert!(t >= last - 5e-7, "{x}");
            last = t;
        }
    }

    #[test]
    fn tan_is_close_up_to_where_the_cutoff_stops() {
        for i in 1..=1460 {
            let x = i as f32 * 0.001;
            assert!((tan(x) / x.tan() - 1.0).abs() < 1e-5, "{x}");
        }
    }

    #[test]
    fn every_shape_has_a_slope_of_one_at_rest_and_its_share_is_what_it_lets_through() {
        for shape in [Shape::Line, Shape::Tanh, Shape::Soft, Shape::Hard] {
            for off in [0.0, 0.2] {
                let b = Bend::new(shape, 0.7).off_centre(off);
                let of = |v: f32| {
                    let (p, q) = b.share(v);
                    p / q
                };
                assert!(b.at(0.0).abs() < 1e-6);
                assert!((of(0.0) - 1.0).abs() < 1e-6, "{shape:?} {off}");
                assert!((of(1e-5) - 1.0).abs() < 1e-4, "{shape:?} {off}");
                for v in [-2.0f32, -0.3, 0.4, 1.5] {
                    assert!((of(v) * v - b.at(v)).abs() < 1e-5, "{shape:?} {v}");
                    assert!((b.through(b.share(v), v) - b.at(v)).abs() < 1e-5);
                }
            }
        }
    }

    #[test]
    fn the_cheap_logarithm_and_power_are_close_enough_for_a_tracking_error() {
        for i in 1..2000 {
            let x = i as f32 * 13.7;
            assert!((log2(x) - x.log2()).abs() < 1.1e-3, "{x}");
        }
        for i in -100..=100 {
            let y = i as f32 * 0.001;
            assert!((exp2_small(y) - y.exp2()).abs() < 1e-6, "{y}");
        }
    }

    #[test]
    fn parts_are_spread_over_both_sides_and_fixed_by_their_seed() {
        let xs: Vec<f32> = (0..1000).map(|i| part(7, i)).collect();
        let mean = xs.iter().sum::<f32>() / 1000.0;
        assert!(mean.abs() < 0.1);
        assert!(xs.iter().all(|x| x.abs() <= 1.0));
        assert_eq!(part(7, 3), part(7, 3));
        assert_ne!(part(7, 3), part(8, 3));
    }
}
