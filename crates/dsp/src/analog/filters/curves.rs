//! **Curves**: the ways a part of a circuit bends, and the arithmetic under
//! them that is cheap enough to do several times a sample.
//!
//! A part that bends is a [`Bend`]: one of a few [`Shape`]s, scaled to the
//! level at which that part of that circuit runs out of room, and moved off
//! centre when its transistors are not a matched pair. Every shape has a
//! slope of exactly 1 at rest, so a filter that is played quietly is the
//! linear circuit whatever its curves are, even off centre.
//!
//! The solvers ask a bend three things: what it does to a value ([`Bend::at`]),
//! the straight line through zero that meets it there ([`Bend::ratio`], for
//! the cheap one-pass solve that linearises each curve where it was the
//! sample before), and the tangent there ([`Bend::tangent`], for Newton's
//! method).
//!
//! `tanh` and `tan` are rational fits made for this file (a least-squares fit
//! weighted towards the largest error, in `x²`): `tanh` is within 4·10⁻⁷ of the
//! true curve everywhere and `tan` within 6·10⁻⁶ of the true value (a hundredth
//! of a cent of cutoff) up to 1.46 radians.

use std::num::Wrapping;

use super::num::{Num, Numbers, Turn};

/// The curve of a part, before it is scaled to its level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// Does not bend.
    Line,
    /// A differential pair of bipolar transistors: the current it steers is
    /// the hyperbolic tangent of the voltage across it.
    Tanh,
    /// `x / √(1 + x²)`: reaches its limit more slowly than `tanh`, as a cell
    /// with linearising diodes does.
    Soft,
    /// `x / ⁴√(1 + x⁴)`: straight, then a short knee, then flat: an amplifier
    /// that runs out of current.
    Hard,
}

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

    /// One over the level at which it runs out of room, and what is taken off
    /// because it sits off centre: for whoever works out several at once.
    pub fn numbers(&self) -> (f32, f32) {
        (self.s, self.fb)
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

    /// `at(v) / v`: the gain of the straight line through zero that meets
    /// the curve at `v`.
    #[inline(always)]
    pub fn ratio(&self, v: T) -> T {
        let one = T::all(1.0);
        if self.shape == Shape::Line {
            return one;
        }
        let x = self.s * v;
        if self.centred {
            return ratio(self.shape, x);
        }
        if self.shape == Shape::Tanh {
            // tanh(x + b) − tanh(b) = tanh(x)·(1 − tanh²b) / (1 + tanh(x)·tanh(b)),
            // and `out` takes the (1 − tanh²b) away again.
            let r = tanh_ratio(x);
            return r / (one + x * r * self.fb);
        }
        let (small, edge) = (x.abs(), T::all(1e-3));
        if !small.any_less(edge) {
            return self.far(x) / v;
        }
        let near = self.near(x);
        match T::SEVERAL {
            true => near.or(self.far(x) / v, small, edge),
            false => near,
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

    /// [`Bend::ratio`] as a fraction `(p, q)`, `ratio = p / q`, for a solver
    /// that can fold the division into one it makes anyway.
    #[inline(always)]
    pub fn secant(&self, v: T) -> (T, T) {
        let one = T::all(1.0);
        if self.shape == Shape::Line {
            return (one, one);
        }
        let x = self.s * v;
        if self.centred {
            return match self.shape {
                Shape::Tanh => tanh_ratio_parts(x),
                Shape::Soft => (one, (one + x * x).sqrt()),
                _ => (one, (one + (x * x) * (x * x)).sqrt().sqrt()),
            };
        }
        if self.shape == Shape::Tanh {
            let (p, q) = tanh_ratio_parts(x);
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

    /// The tangent at `v`: `(slope, offset)` with `at(u) ≈ slope·u + offset`
    /// near `v`.
    #[inline(always)]
    pub fn tangent(&self, v: T) -> (T, T) {
        match self.shape {
            Shape::Line => (T::all(1.0), T::all(0.0)),
            _ => {
                let x = self.s * v + self.b;
                let (y, d) = shape_and_slope(self.shape, x);
                let at = (y - self.fb) * self.out;
                let d = d * self.out * self.s;
                (d, at - d * v)
            }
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
fn ratio<T: Num>(s: Shape, x: T) -> T {
    let one = T::all(1.0);
    match s {
        Shape::Line => one,
        Shape::Tanh => tanh_ratio(x),
        Shape::Soft => one / (one + x * x).sqrt(),
        Shape::Hard => one / (one + (x * x) * (x * x)).sqrt().sqrt(),
    }
}

#[inline(always)]
fn slope<T: Num>(s: Shape, x: T) -> T {
    shape_and_slope(s, x).1
}

#[inline(always)]
fn shape_and_slope<T: Num>(s: Shape, x: T) -> (T, T) {
    let one = T::all(1.0);
    match s {
        Shape::Line => (x, one),
        Shape::Tanh => {
            let t = tanh(x);
            (t, one - t * t)
        }
        Shape::Soft => {
            let r = one / (one + x * x).sqrt();
            (x * r, r * r * r)
        }
        Shape::Hard => {
            let q = one + (x * x) * (x * x);
            let r = one / q.sqrt().sqrt();
            (x * r, r / q)
        }
    }
}

/// Beyond this `tanh` is 1 to within 4·10⁻⁷.
const TANH_EDGE: f32 = 7.8;

/// [`tanh_ratio`] as `(p, q)`, `tanh(x)/x = p/q`.
#[inline(always)]
pub fn tanh_ratio_parts<T: Num>(x: T) -> (T, T) {
    let n = T::all;
    let a = x.abs();
    let u = a.least(n(TANH_EDGE)) * a.least(n(TANH_EDGE));
    let p = n(1.0) + u * (n(1.294_240_7e-1) + u * (n(2.969_122_4e-3) + u * n(1.162_767_7e-5)));
    // Estrin's order, which waits for fewer products in a row than Horner's.
    let u2 = u * u;
    let q = (n(1.0) + u * n(4.627_565_5e-1))
        + u2 * ((n(2.388_925_8e-2) + u * n(2.412_473_9e-4)) + u2 * n(2.523_731_9e-7));
    // Past the edge `tanh` is 1, and `tanh(x)/x = 1/|x|`.
    (p, q * (a * n(1.0 / TANH_EDGE)).most(n(1.0)))
}

/// `tanh(x) / x`, from the fit; 1 at 0.
#[inline(always)]
pub fn tanh_ratio<T: Num>(x: T) -> T {
    let (p, q) = tanh_ratio_parts(x);
    p / q
}

/// `tanh`, to within 4·10⁻⁷, rising everywhere (to within a rounding).
#[inline(always)]
pub fn tanh<T: Num>(x: T) -> T {
    let c = x.most(T::all(-TANH_EDGE)).least(T::all(TANH_EDGE));
    c * tanh_ratio(c)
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

/// Where each curve of a circuit was the last two samples, to guess where it
/// is now: the one-pass solve lines each curve up with its secant there, and
/// a guess a sample old makes a loop that sings run flat.
#[derive(Clone, Copy, Debug)]
pub struct Past<const N: usize, T = f32> {
    now: [T; N],
    before: [T; N],
}

impl<const N: usize> Past<N> {
    pub const fn new() -> Self {
        Self {
            now: [0.0; N],
            before: [0.0; N],
        }
    }

    pub fn clear(&mut self) {
        *self = Self::new();
    }
}

impl<const N: usize, T: Num> Past<N, T> {
    /// Curve `j`'s argument, carried on in a straight line.
    #[inline(always)]
    pub fn guess(&self, j: usize) -> T {
        T::all(2.0) * self.now[j] - self.before[j]
    }

    #[inline(always)]
    pub fn push(&mut self, args: [T; N]) {
        self.before = self.now;
        self.now = args;
    }
}

impl<const N: usize, T: Num> Numbers<T> for Past<N, T> {
    type With<U: Num> = Past<N, U>;

    #[inline(always)]
    fn turned<U: Num>(&self, by: &mut impl Turn<T, U>) -> Past<N, U> {
        Past {
            now: by.each(&self.now),
            before: by.each(&self.before),
        }
    }
}

/// The most Newton steps Best takes in a sample, and the step in any
/// curve's argument below which it stops: what is left after a step of
/// Newton's method is about the square of that step, here a ten-millionth
/// of the level at which a curve bends.
pub const NEWTON: usize = 3;
pub const CLOSE: f32 = 3e-4;

/// How far apart two sets of arguments are, at most.
#[inline(always)]
pub fn moved<const N: usize, T: Num>(a: &[T; N], b: &[T; N]) -> T {
    let mut m = T::all(0.0);
    for i in 0..N {
        m = m.most((a[i] - b[i]).abs());
    }
    m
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
    fn every_shape_has_a_slope_of_one_at_rest_and_its_tangent_is_its_slope() {
        for shape in [Shape::Line, Shape::Tanh, Shape::Soft, Shape::Hard] {
            for off in [0.0, 0.2] {
                let b = Bend::new(shape, 0.7).off_centre(off);
                assert!(b.at(0.0).abs() < 1e-6);
                assert!((b.ratio(1e-5) - 1.0).abs() < 1e-4, "{shape:?} {off}");
                assert!((b.tangent(0.0).0 - 1.0).abs() < 1e-4, "{shape:?} {off}");
                for v in [-2.0f32, -0.3, 0.0, 0.4, 1.5] {
                    let h = 1e-3;
                    let numeric = (b.at(v + h) - b.at(v - h)) / (2.0 * h);
                    let (d, c) = b.tangent(v);
                    assert!((d - numeric).abs() < 2e-3, "{shape:?} {v} {d} {numeric}");
                    assert!((d * v + c - b.at(v)).abs() < 1e-5);
                    if v != 0.0 {
                        assert!((b.ratio(v) * v - b.at(v)).abs() < 1e-5, "{shape:?} {v}");
                    }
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
