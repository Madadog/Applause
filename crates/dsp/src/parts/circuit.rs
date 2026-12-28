//! **What a filter whose parts bend is made of**: capacitors, the curves that
//! charge them, and the straight line that stands for a curve during a sample.
//! For one voice (`f32`) or for eight at once.
//!
//! # The mean over the way
//!
//! During a sample a capacitor gains what its curve lets through, on average.
//! The usual filter takes the mean of the two ends for that average. But the
//! ends are two points of a bent wave, and points of a bent wave fold back. What
//! goes into the curve hardly turns within a sample, so the average over the
//! whole way from one end to the other can be written down, and it fades out what
//! is too fast to be shown instead of folding it. It costs no delay in the loop:
//! there was a mean there already, and this one takes its place (M. Holters,
//! "Antiderivative antialiasing for stateful systems", 2019).
//!
//! That average is a quotient of two differences, which nothing small survives.
//! Here it is made of what the solver has anyway. Let a curve leave the share
//! `s(x)` of what it is given. The mean over the way from `a` to `b` is then
//!
//! ```text
//! (a + b) / 2  ·  2 / (1/s(a) + 1/s(b))
//! ```
//!
//! This is no approximation for `x / √(1 + x²)`, whose integral `√(1 + x²)` is
//! `1/s` itself; for `tanh` it is right where the way is short and a little off
//! where it is long, which costs nothing down to 90 dB under the sound. So a
//! curve is a **line** through the origin for one sample ([`Line::over`]), and
//! with only lines the loop has an exact answer.
//!
//! # Where the end of the way is
//!
//! `b` is not known yet, and has to be guessed. Guess the **capacitors** and not
//! what goes into the curves: a capacitor cannot jump, so carrying on in a
//! straight line ([`Charge::coming`]) is close; but what goes into the first curve
//! has the sound in it, which does jump, and which is known. Work out what each
//! curve will be given from the capacitors as guessed and the sound as it is.
//!
//! # A filter
//!
//! Every sample, with `g = tan(π · cutoff / rate)`:
//!
//! 1. `coming()`: the capacitors at the end of the sample, guessed; from them and
//!    the sound, what each curve is given there; from that, each curve's share
//!    ([`Shape::share`]) and its line.
//! 2. With the lines, and the mean of the sound between the last sample and this
//!    one ([`Middle`]), solve for the capacitors **half way**: each is where it
//!    was and `g` times what comes in.
//! 3. [`Charge::settle`]: from half way to the end. What is heard is made of
//!    these, and of the sound as it is now, and so it is not late.
//!
//! Where a curve feeds another one, the second is given what the first makes of
//! what it gets, and waiting for that takes up to a fifth of a sample's time. The
//! tangent of the first at the sample before ([`Tangent`]) does as well, as long as
//! the curve has no knee: the overtones come out within 0.2 dB as true.
//!
//! If there is time for every curve twice, work out the shares again from where
//! the capacitors did end, and let the next way begin there.
//!
//! Two poles in a loop, with a curve before each, are
//!
//! ```
//! use applause_dsp::parts::circuit::{Charge, Line, Middle, Shape};
//! use applause_dsp::parts::wide::Eight;
//!
//! struct Pair<E> {
//!     sound: Middle<E>,
//!     poles: Charge<2, E>,
//!     lines: [Line<E>; 2],
//! }
//!
//! impl<E: Eight> Pair<E> {
//!     fn new() -> Self {
//!         let (sound, poles) = (Middle::silence(), Charge::empty());
//!         let lines = [Line::rest(); 2];
//!         Self { sound, poles, lines }
//!     }
//!
//!     /// `band' = g·f(x − damp·band − low)`, `low' = g·f(band)`.
//!     fn step(&mut self, x: E, g: E, damp: E) -> E {
//!         let one = E::all(1.0);
//!         let [band, low] = self.poles.coming();
//!         let first = self.lines[0].over(Shape::Tanh.share(x - damp * band - low));
//!         let second = self.lines[1].over(Shape::Tanh.share(band));
//!         let (a, b) = (g * first.0 / first.1, g * second.0 / second.1);
//!         let x = self.sound.of(x);
//!         let [band, low] = self.poles.now;
//!         let mid = (band + a * (x - low)) / (one + a * (damp + b));
//!         let [_, low] = self.poles.settle([mid, low + b * mid]);
//!         low
//!     }
//! }
//!
//! let mut one = Pair::<f32>::new();
//! let out: Vec<f32> = (0..500).map(|_| one.step(0.5, 0.1, 1.4)).collect();
//! assert!((out[499] - 0.5).abs() < 1e-3);
//! ```
//!
//! `notes/filters.md` has the numbers: how clean, how true, at what cost, and
//! what lost.

use super::wide::Eight;

/// A share, `p / q`, not divided yet: a solver has a division coming anyway, which
/// this one can join.
pub type Share<E> = (E, E);

/// The ways a part bends. All have a slope of 1 at rest and end up at 1.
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

impl Shape {
    /// How much of `x` it leaves: 1 at rest, and less the harder it is pushed.
    #[inline(always)]
    pub fn share<E: Eight>(self, x: E) -> Share<E> {
        let one = E::all(1.0);
        match self {
            Shape::Line => (one, one),
            Shape::Tanh => tanh_share(x),
            Shape::Soft => (one, (one + x * x).sqrt()),
            Shape::Hard => (one, (one + (x * x) * (x * x)).sqrt().sqrt()),
        }
    }

    /// How steep it is at `x`, of which it leaves the part `s`.
    #[inline(always)]
    pub fn slope<E: Eight>(self, x: E, s: E) -> E {
        let one = E::all(1.0);
        match self {
            Shape::Line => one,
            Shape::Tanh => one - (x * s) * (x * s),
            Shape::Soft => s * s * s,
            Shape::Hard => (s * s) * (s * s) * s,
        }
    }
}

/// Beyond this `tanh` is 1 to within 4·10⁻⁷.
pub const TANH_EDGE: f32 = 7.8;

/// `tanh(x) / x`: a rational fit, within 4·10⁻⁷ of it everywhere.
#[inline(always)]
pub fn tanh_share<E: Eight>(x: E) -> Share<E> {
    let n = E::all;
    let a = x.abs();
    let u = a.least(n(TANH_EDGE)) * a.least(n(TANH_EDGE));
    // Estrin's order, which waits for fewer products in a row than Horner's.
    let u2 = u * u;
    let p = (n(1.0) + u * n(1.294_240_7e-1)) + u2 * (n(2.969_122_4e-3) + u * n(1.162_767_7e-5));
    let q = (n(1.0) + u * n(4.627_565_5e-1))
        + u2 * ((n(2.388_925_8e-2) + u * n(2.412_473_9e-4)) + u2 * n(2.523_731_9e-7));
    // Past the edge `tanh` is 1, and `tanh(x)/x = 1/|x|`.
    (p, q * (a * n(1.0 / TANH_EDGE)).most(n(1.0)))
}

/// What stands for a curve during a sample: it keeps the share there was at the
/// end of the last one.
#[derive(Clone, Copy, Debug)]
pub struct Line<E>(pub Share<E>);

impl<E: Eight> Line<E> {
    /// Of a curve with nothing in it.
    #[inline(always)]
    pub fn rest() -> Self {
        Self((E::all(1.0), E::all(1.0)))
    }

    /// How much is let through on the way to where the share is `end`: the mean
    /// over the way, as a share of the middle of it.
    #[inline(always)]
    pub fn over(&mut self, end: Share<E>) -> Share<E> {
        let (p0, q0) = self.0;
        let (p, q) = end;
        self.0 = end;
        let one_way = p0 * p;
        (one_way + one_way, q0 * p + q * p0)
    }
}

/// What a curve makes of what it is given, near where it was used last: its
/// tangent there. For a curve that feeds another one, which can then be worked out
/// beside it and not after it. Not for one with a knee: past the knee the curve is
/// flat, and its tangent is not.
#[derive(Clone, Copy, Debug)]
pub struct Tangent<E> {
    pub slope: E,
    pub rest: E,
}

impl<E: Eight> Tangent<E> {
    /// Of a curve with nothing in it.
    #[inline(always)]
    pub fn rest() -> Self {
        Self {
            slope: E::all(1.0),
            rest: E::all(0.0),
        }
    }

    /// Of a curve with this `slope` at `x`, which leaves the part `s` of it.
    #[inline(always)]
    pub fn at(slope: E, x: E, s: E) -> Self {
        Self {
            slope,
            rest: x * (s - slope),
        }
    }

    /// Roughly what it makes of `x`.
    #[inline(always)]
    pub fn of(&self, x: E) -> E {
        self.slope * x + self.rest
    }
}

/// The sound a sample ago, for the mean of it over the way to now.
#[derive(Clone, Copy, Debug)]
pub struct Middle<E>(pub E);

impl<E: Eight> Middle<E> {
    /// Of a sound that has yet to begin.
    #[inline(always)]
    pub fn silence() -> Self {
        Self(E::all(0.0))
    }

    #[inline(always)]
    pub fn of(&mut self, x: E) -> E {
        let mid = E::all(0.5) * (self.0 + x);
        self.0 = x;
        mid
    }
}

/// What `N` capacitors hold, now and a sample ago.
#[derive(Clone, Copy, Debug)]
pub struct Charge<const N: usize, E> {
    pub now: [E; N],
    pub before: [E; N],
}

impl<const N: usize, E: Eight> Charge<N, E> {
    #[inline(always)]
    pub fn empty() -> Self {
        let none = [E::all(0.0); N];
        Self {
            now: none,
            before: none,
        }
    }

    /// Where they will be at the end of this sample, if they go on as they did.
    #[inline(always)]
    pub fn coming(&self) -> [E; N] {
        let mut out = self.now;
        for (out, before) in out.iter_mut().zip(self.before) {
            *out = *out + *out - before;
        }
        out
    }

    /// Half way through the sample they are at `middle`: on to the end of it.
    #[inline(always)]
    pub fn settle(&mut self, middle: [E; N]) -> [E; N] {
        self.before = self.now;
        for (now, middle) in self.now.iter_mut().zip(middle) {
            *now = middle + middle - *now;
        }
        self.now
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parts::wide::{on_path, Path};

    /// The mean over the way from `a` to `b`, by adding up.
    fn truly(bend: impl Fn(f64) -> f64, a: f64, b: f64) -> f64 {
        const N: usize = 2000;
        let at = |i: usize| a + (b - a) * (i as f64 + 0.5) / N as f64;
        (0..N).map(|i| bend(at(i))).sum::<f64>() / N as f64
    }

    /// The same, by the line.
    fn by_line(shape: Shape, a: f32, b: f32) -> f64 {
        let mut line = Line(shape.share(a));
        let (p, q) = line.over(shape.share(b));
        f64::from(p / q) * f64::from(a + b) / 2.0
    }

    #[test]
    fn tanh_is_what_it_should_be_near_and_far() {
        for i in -4000..4000 {
            let x = i as f32 * 0.005;
            let (p, q) = tanh_share(x);
            let (is, right) = (f64::from(x * p / q), f64::from(x).tanh());
            assert!((is - right).abs() < 6e-7, "tanh({x}) is {is}, not {right}");
        }
        let (p, q) = tanh_share(1e6f32);
        assert!((p / q * 1e6 - 1.0).abs() < 1e-5);
    }

    #[test]
    fn the_line_of_a_soft_curve_is_exactly_the_mean_over_the_way() {
        let soft = |x: f64| x / (1.0 + x * x).sqrt();
        for (a, b) in [(0.0, 0.1), (-0.3, 0.8), (2.0, 5.0), (-4.0, 3.0), (1.0, 1.0)] {
            let (is, right) = (by_line(Shape::Soft, a, b), truly(soft, a.into(), b.into()));
            assert!((is - right).abs() < 1e-6, "{a} to {b}: {is}, not {right}");
        }
    }

    #[test]
    fn the_line_of_tanh_is_close_to_the_mean_and_closer_the_shorter_the_way() {
        let off = |from: f32, way: f32| {
            let (a, b) = (from - way / 2.0, from + way / 2.0);
            (by_line(Shape::Tanh, a, b) - truly(f64::tanh, a.into(), b.into())).abs()
        };
        for from in [0.0, 0.4, 1.0, 2.0] {
            assert!(off(from, 0.5) < 3e-3, "{from}: {}", off(from, 0.5));
            assert!(off(from, 2.0) < 4e-2, "{from}: {}", off(from, 2.0));
            // Twice as short is four times as close.
            assert!(off(from, 0.5) < off(from, 1.0) / 3.0 + 1e-6, "{from}");
        }
    }

    #[test]
    fn a_curve_that_stands_still_does_what_it_does() {
        for shape in [Shape::Line, Shape::Tanh, Shape::Soft, Shape::Hard] {
            for x in [-3.0f32, -0.2, 0.0, 0.7, 9.0] {
                let (p, q) = shape.share(x);
                let still = f64::from(x * p / q);
                assert!((by_line(shape, x, x) - still).abs() < 1e-6, "{shape:?} {x}");
            }
        }
    }

    #[test]
    fn a_tangent_touches_its_curve_and_leaves_it_slowly() {
        let of = |shape: Shape, x: f32| {
            let (p, q) = shape.share(x);
            p / q
        };
        for shape in [Shape::Line, Shape::Tanh, Shape::Soft, Shape::Hard] {
            for x in [-3.0f32, -0.8, 0.0, 0.3, 1.1, 6.0] {
                let s = of(shape, x);
                let near = Tangent::at(shape.slope(x, s), x, s);
                let on = |x: f32| x * of(shape, x);
                let off = |way: f32| (near.of(x + way) - on(x + way)).abs();
                assert!(off(0.0) < 1e-6, "{shape:?} at {x}: {}", off(0.0));
                assert!(off(0.1) < 0.012, "{shape:?} near {x}: {}", off(0.1));
            }
        }
    }

    #[test]
    fn capacitors_end_as_far_past_the_middle_as_they_began_before_it() {
        let mut held = Charge::empty();
        assert_eq!(held.settle([0.25f32, -1.0]), [0.5, -2.0]);
        // And on they go.
        assert_eq!(held.coming(), [1.0, -4.0]);
        let mut sound = Middle::<f32>::silence();
        assert_eq!((sound.of(1.0), sound.of(3.0)), (0.5, 2.0));
    }

    /// Eight filters of two poles with a curve before each.
    #[inline(always)]
    fn pairs<E: Eight>(sound: &mut [[f32; 8]]) {
        let one = E::all(1.0);
        let mut lines = [Line::rest(); 2];
        let (mut last, mut poles) = (Middle::silence(), Charge::empty());
        let (g, damp) = (E::all(0.3), E::all(0.2));
        for x in sound {
            let now = E::of(x);
            let [band, low] = poles.coming();
            let a = lines[0].over(Shape::Tanh.share(now - damp * band - low));
            let b = lines[1].over(Shape::Hard.share(band));
            let (a, b) = (g * a.0 / a.1, g * b.0 / b.1);
            let mid = last.of(now);
            let [band, low] = poles.now;
            let v = (band + a * (mid - low)) / (one + a * (damp + b));
            poles.settle([v, low + b * v])[1].put(x);
        }
    }

    #[test]
    fn every_path_gives_the_same_bits() {
        let sound: Vec<[f32; 8]> = (0..400)
            .map(|t| std::array::from_fn(|k| ((t * (k + 3)) as f32 * 0.07).sin() * (k + 1) as f32))
            .collect();
        let runs: Vec<Vec<[f32; 8]>> = Path::all()
            .into_iter()
            .map(|path| {
                let mut all = sound.clone();
                let sound = &mut all[..];
                on_path!(path, pairs(sound: &mut [[f32; 8]]));
                all
            })
            .collect();
        assert!(runs[0].iter().flatten().all(|x| x.is_finite()));
        assert!(runs.windows(2).all(|w| w[0] == w[1]));
    }
}
