//! **A sound put through a curve, without what that folds back.**
//!
//! A curve makes harmonics, and those that do not fit under half the sample
//! rate come back down as notes nobody played. What would not do that is the
//! curve applied to the smooth line that runs through the samples, and a
//! perfect filter after it. [`Through`] does nearly that:
//!
//! 1. The line is worked out at four places for each sample, evenly spaced.
//! 2. From each of those places to the next the curve is not read but
//!    *averaged* along the straight line between them, which leaves little of
//!    what is far too high however hard the curve is driven. The papers do this
//!    with the area under the curve, divided by the step (Parker, Zavalishin and
//!    Le Bivic, DAFx 2016), which falls apart when the step is small; each
//!    [`Curve`] here says its average in a way that does not.
//! 3. A filter makes one sample of the last few steps.
//!
//! Both filters are short and look more at what has just been than at what is
//! to come, so that what comes out is late by four whole samples ([`LATE`]) and
//! by nothing else: up to 16 kHz of 48 it lines up with the same sound kept
//! [waiting](Wait) as long. How they were found, what else was tried and what it
//! costs is in `notes/curves.md`.
//!
//! It feeds nothing back into itself, so whatever is put in has left it after
//! twice as many samples as its filters are long.
//!
//! ```
//! use applause_dsp::parts::curve::{Tanh, Through};
//!
//! let mut one_side = Through::new();
//! let mut x = [0.5; 100];
//! x.iter_mut().for_each(|x| *x *= 4.0);
//! one_side.run(Tanh, &mut x);
//! assert!((x[99] - 2f32.tanh()).abs() < 1e-5);
//! ```

#[cfg(any(test, not(target_arch = "x86_64")))]
use super::wide::Loops;
use super::wide::{sine, Eight, Path};
#[cfg(target_arch = "x86_64")]
use super::wide::{Avx, Sse};

// -- the curves --

/// A curve, as what it comes to on the average between two places.
///
/// It is written once over [`Eight`]: no branches, only [`Eight::or`]. A curve
/// that is driven is the sound driven before it is put through, and one that
/// leans is [`Leaning`].
pub trait Curve: Copy {
    /// Something about one place that the averages on both sides of it want.
    fn mark<E: Eight>(self, x: E) -> E;

    /// The average along the straight line from `a` to `b`, given the marks of
    /// both. It has to hold when the two are one, or next to it.
    fn mean<E: Eight>(self, a: E, mark_a: E, b: E, mark_b: E) -> E;

    /// The curve itself.
    fn at(self, x: f32) -> f32 {
        let mark = self.mark(x);
        self.mean(x, mark, x, mark)
    }
}

/// `d`, but no nearer to nothing than `least`.
#[inline(always)]
fn no_less<E: Eight>(d: E, least: E) -> E {
    d.abs().most(least).signed(d)
}

/// `tanh`.
///
/// The area under it is `x + ln(1 + e⁻²ˣ)`, and the second of those is
/// `ln 2 − ln(1 + tanh x)` as well: so the values at both ends are all it takes,
/// and the logarithm is that of a number between a half and two.
#[derive(Clone, Copy, Debug)]
pub struct Tanh;

impl Curve for Tanh {
    /// Its value.
    #[inline(always)]
    fn mark<E: Eight>(self, x: E) -> E {
        // A fraction fitted to it, to 4 parts in ten million: the one of
        // `analog::filters::curves`, sum for sum.
        const EDGE: f32 = 7.8;
        let n = E::all;
        let x = x.within(-EDGE, EDGE);
        let u = x * x;
        let u2 = u * u;
        let p = n(1.0) + u * (n(1.294_240_7e-1) + u * (n(2.969_122_4e-3) + u * n(1.162_767_7e-5)));
        let q = (n(1.0) + u * n(4.627_565_5e-1))
            + u2 * ((n(2.388_925_8e-2) + u * n(2.412_473_9e-4)) + u2 * n(2.523_731_9e-7));
        x * (p / q)
    }

    #[inline(always)]
    fn mean<E: Eight>(self, a: E, at_a: E, b: E, at_b: E) -> E {
        let n = E::all;
        let d = b - a;
        // A short step: half way between the two, and what the slopes at both
        // ends, which are 1 − tanh², say it bends.
        let near = n(0.5) * (at_a + at_b) * (n(1.0) + n(1.0 / 6.0) * d * (at_b - at_a));
        let (u, v) = (at_a.abs(), at_b.abs());
        let s = (v - u) / (n(2.0) + u + v);
        let q = s * s;
        let log = s
            * ((n(2.0) + q * n(2.0 / 3.0))
                + (q * q) * ((n(2.0 / 5.0) + q * n(2.0 / 7.0)) + (q * q) * n(2.0 / 9.0)));
        let short = n(0.2);
        let far = ((b.abs() - a.abs()) - log) / no_less(d, short);
        far.or(near, short, d.abs())
    }
}

/// `x / √(1 + x²)`: gives way sooner than `tanh` and never quite stops. The
/// cheapest there is, because in its average the step cancels out.
#[derive(Clone, Copy, Debug)]
pub struct Root;

impl Curve for Root {
    /// The root.
    #[inline(always)]
    fn mark<E: Eight>(self, x: E) -> E {
        (E::all(1.0) + x * x).sqrt()
    }

    #[inline(always)]
    fn mean<E: Eight>(self, a: E, mark_a: E, b: E, mark_b: E) -> E {
        (a + b) / (mark_a + mark_b)
    }
}

/// `x − 4/27·x³` up to 1.5 either way, where it is level at 1, and flat from
/// there.
#[derive(Clone, Copy, Debug)]
pub struct Cubic;

impl Cubic {
    const EDGE: f32 = 1.5;
    const BY: f32 = 4.0 / 27.0;
}

impl Curve for Cubic {
    /// As far as it is not past the edge.
    #[inline(always)]
    fn mark<E: Eight>(self, x: E) -> E {
        x.within(-Self::EDGE, Self::EDGE)
    }

    #[inline(always)]
    fn mean<E: Eight>(self, a: E, held_a: E, b: E, held_b: E) -> E {
        let n = E::all;
        let d = b - a;
        let nothing = n(1e-20);
        let over = n(1.0) / no_less(d, nothing);
        // The share of the way that is between the edges. Of a cubic the average
        // is a polynomial in both ends, and past an edge it is level.
        let share = ((held_b - held_a) * over).or(n(1.0), nothing, d.abs());
        let (qa, qb) = (held_a * held_a, held_b * held_b);
        let inside = (held_a + held_b) * (n(0.5) - n(0.25 * Self::BY) * (qa + qb));
        let at_a = held_a * (n(1.0) - n(Self::BY) * qa);
        let at_b = held_b * (n(1.0) - n(Self::BY) * qb);
        // Which edge counts for how much of the rest.
        let past = (a - held_a) + (b - held_b);
        let outside = (n(1.0) - share) * (at_a + at_b) + (at_b - at_a) * past * over;
        share * inside + n(0.5) * outside
    }
}

/// The sine of `x`, for anything up to a thousand: over the top it comes back
/// down.
#[derive(Clone, Copy, Debug)]
pub struct Sine;

impl Curve for Sine {
    #[inline(always)]
    fn mark<E: Eight>(self, _: E) -> E {
        E::all(0.0)
    }

    /// The sine half way, times how much is left of a sine over so long a step.
    #[inline(always)]
    fn mean<E: Eight>(self, a: E, _: E, b: E, _: E) -> E {
        use std::f32::consts::{FRAC_1_PI, PI};
        let n = E::all;
        // In half turns, from −1 to 1.
        let wrapped = |x: E| {
            const FAR: f32 = 512.0;
            let whole = (x * n(0.5) + n(FAR + 0.5)).whole();
            x - n(2.0) * (crate::parts::wide::EightWhole::real(whole) - n(FAR))
        };
        let middle = ((a + b) * n(0.5 * FRAC_1_PI)).within(-1_000.0, 1_000.0);
        let half = ((b - a) * n(0.5 * FRAC_1_PI)).within(-1_000.0, 1_000.0);
        let q = half * half;
        let little = n(1.0) - q * (n(PI * PI / 6.0) - q * n(PI * PI * PI * PI / 120.0));
        let short = n(0.1);
        let left = sine(wrapped(half)) / (n(PI) * no_less(half, short));
        sine(wrapped(middle)) * left.or(little, short, half.abs())
    }
}

/// Another curve about a point up its slope, set back so that nothing stays
/// nothing, to the bit: it gives way sooner on one side than on the other.
#[derive(Clone, Copy, Debug)]
pub struct Leaning<C>(pub C, pub f32);

impl<C: Curve> Curve for Leaning<C> {
    #[inline(always)]
    fn mark<E: Eight>(self, x: E) -> E {
        self.0.mark(x + E::all(self.1))
    }

    #[inline(always)]
    fn mean<E: Eight>(self, a: E, mark_a: E, b: E, mark_b: E) -> E {
        let rest = E::all(self.1);
        let mark = self.0.mark(rest);
        let up = self.0.mean(rest, mark, rest, mark);
        self.0.mean(a + rest, mark_a, b + rest, mark_b) - up
    }
}

/// What a soft clip at 1 *takes away*: nothing up to `1 − ROUND`, from there the
/// parabola that is level where it gets to 1, and past `1 + ROUND` everything
/// over 1. It is what `clipped` in `effects/level.rs` adds to a sound.
#[derive(Clone, Copy, Debug)]
pub struct Shaved;

/// How round [`Shaved`] is.
pub const ROUND: f32 = 0.3;

impl Curve for Shaved {
    /// How far it is past where it begins to give way.
    #[inline(always)]
    fn mark<E: Eight>(self, x: E) -> E {
        (x.abs() - E::all(1.0 - ROUND)).most(E::all(0.0))
    }

    #[inline(always)]
    fn mean<E: Eight>(self, a: E, over_a: E, b: E, over_b: E) -> E {
        const WIDE: f32 = 2.0 * ROUND;
        let n = E::all;
        let wide = n(WIDE);
        // On the parabola, and past it.
        let (pa, pb) = (over_a.least(wide), over_b.least(wide));
        let (qa, qb) = (over_a - pa, over_b - pb);
        let at = |p: E, q: E| p * p * n(0.5 / WIDE) + q;
        let (at_a, at_b) = (at(pa, qa).signed(a), at(pb, qb).signed(b));
        let near = n(-0.5) * (at_a + at_b);
        let d = b - a;
        let short = n(0.01);
        let bent = (pb - pa) * ((pa * pa + pa * pb) + pb * pb) * n(1.0 / (6.0 * WIDE));
        let flat = (qb - qa) * n(0.5) * (wide + qa + qb);
        let far = (n(0.0) - (bent + flat)) / no_less(d, short);
        far.or(near, short, d.abs())
    }
}

// -- through one of them --

/// How many times as many places as samples.
const TIMES: usize = 4;
/// Samples at once.
const CHUNK: usize = 32;
/// More of the past than any of the filters wants.
const PAST: usize = 16;
/// Room for eight to be put down from the last place on.
const PAD: usize = 8;

/// How many samples each filter is long.
const TAPS: usize = 12;
/// How many samples late a sound is that went [`Through`] a curve.
pub const LATE: usize = 4;

/// What each of the last samples, the newest first, counts for at each place. The
/// places are 2.18 samples late, and each row's a quarter of a sample later than
/// that of the row before.
const UP: [[f32; TAPS]; TIMES] = [
    [
        0.005_989_433,
        -0.049_881_4,
        0.834_229_9,
        0.333_370_12,
        -0.220_974_48,
        0.173_316_72,
        -0.130_562,
        0.088_718_27,
        -0.052_205_67,
        0.025_297_912,
        -0.009_220_296,
        0.001_921_537_8,
    ],
    [
        0.008_404_508,
        -0.064_262_66,
        0.540_612_76,
        0.745_027_4,
        -0.397_575_68,
        0.294_691_86,
        -0.216_128_81,
        0.144_518_36,
        -0.084_101_53,
        0.040_410_18,
        -0.014_623_691,
        0.003_027_296_2,
    ],
    [
        0.005_743_185,
        -0.041_148_856,
        0.256_212_6,
        0.991_686_2,
        -0.353_615_05,
        0.243_748_11,
        -0.173_251_94,
        0.113_784_835,
        -0.065_423_06,
        0.031_153_563,
        -0.011_190_405,
        0.002_300_812,
    ],
    [
        0.001_224_334_7,
        -0.008_331_353,
        0.043_445_28,
        1.027_263,
        -0.100_820_2,
        0.063_043_38,
        -0.043_166_25,
        0.027_778_516,
        -0.015_761_549,
        0.007_432_933,
        -0.002_648_946,
        0.000_540_809_76,
    ],
];

/// And what the steps up to those places, of the last samples, count for in what
/// comes out.
const DOWN: [[f32; TAPS]; TIMES] = [
    [
        -0.006_985_999,
        0.055_628_847,
        0.255_002_7,
        -0.089_330_61,
        0.061_732_08,
        -0.044_948_88,
        0.031_340_227,
        -0.020_329_142,
        0.012_065_877,
        -0.006_359_233,
        0.002_796_623,
        -0.000_829_232_5,
    ],
    [
        -0.010_751_06,
        0.121_316_336,
        0.203_288_38,
        -0.110_944_82,
        0.081_753_8,
        -0.058_557_145,
        0.037_802_417,
        -0.021_221_634,
        0.010_093_308,
        -0.003_967_843_5,
        0.001_287_414_8,
        -0.000_307_89,
    ],
    [
        -0.008_908_939,
        0.196_482_67,
        0.101_144_38,
        -0.068_890_63,
        0.052_608_382,
        -0.037_237_093,
        0.023_014_85,
        -0.011_964_572,
        0.005_094_557,
        -0.001_799_847_9,
        0.000_656_776_5,
        -0.000_293_822_32,
    ],
    [
        0.001_585_871_4,
        0.273_134_7,
        -0.054_516_986,
        0.070_124_835,
        -0.088_197_23,
        0.097_968_22,
        -0.094_387_88,
        0.077_980_5,
        -0.054_228_01,
        0.030_658_97,
        -0.013_063_799,
        0.003_459_585_4,
    ],
];

/// One side of a sound on its way through a curve.
#[derive(Clone, Debug)]
pub struct Through {
    path: Path,
    past: [f32; PAST],
    /// The last place there was.
    last: f32,
    steps: [[f32; PAST]; TIMES],
}

impl Default for Through {
    fn default() -> Self {
        Self::new()
    }
}

impl Through {
    pub fn new() -> Self {
        Self {
            path: Path::best(),
            past: [0.0; PAST],
            last: 0.0,
            steps: [[0.0; PAST]; TIMES],
        }
    }

    /// As if there had only been silence.
    pub fn clear(&mut self) {
        (self.past, self.last) = ([0.0; PAST], 0.0);
        self.steps = [[0.0; PAST]; TIMES];
    }

    /// `x` through `curve`, in place: any number of samples, and it is the same
    /// however they are divided. The curve may be another one every time, and
    /// goes over into it within a filter's length.
    pub fn run<C: Curve>(&mut self, curve: C, x: &mut [f32]) {
        for x in x.chunks_mut(CHUNK) {
            // One or two are not worth getting eight ready for.
            if x.len() < 3 {
                self.work::<f32, C>(curve, x);
                continue;
            }
            match self.path {
                #[cfg(target_arch = "x86_64")]
                // SAFETY: only where the machine says it has AVX2.
                Path::Avx2 => unsafe { self.avx2(curve, x) },
                #[cfg(target_arch = "x86_64")]
                Path::Sse2 => self.work::<Sse, C>(curve, x),
                // There is always something better on such a machine, and this is
                // for the tests.
                #[cfg(all(target_arch = "x86_64", not(test)))]
                Path::Plain => self.work::<Sse, C>(curve, x),
                #[cfg(not(all(target_arch = "x86_64", not(test))))]
                _ => self.work::<Loops, C>(curve, x),
            }
        }
    }

    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2")]
    fn avx2<C: Curve>(&mut self, curve: C, x: &mut [f32]) {
        self.work::<Avx, C>(curve, x);
    }

    /// No more than [`CHUNK`]: the places, the averages between them, and what the
    /// filter makes of those.
    #[inline(always)]
    fn work<E: Eight, C: Curve>(&mut self, curve: C, x: &mut [f32]) {
        let n = x.len();
        let mut line = [0.0; PAST + CHUNK];
        line[..PAST].copy_from_slice(&self.past);
        line[PAST..PAST + n].copy_from_slice(x);
        self.past.copy_from_slice(&line[n..n + PAST]);

        // The places, one further on than the samples are, so that the last one
        // there was fits in front.
        let mut places = [[0.0; 1 + CHUNK + PAD]; TIMES];
        let mut marks = [[0.0; 1 + CHUNK + PAD]; TIMES];
        for i in (0..n).step_by(E::MANY) {
            let mut sums = [E::all(0.0); TIMES];
            for j in 0..TAPS {
                let x = read::<E>(&line, PAST + i - j);
                for (sum, up) in sums.iter_mut().zip(&UP) {
                    *sum = *sum + E::all(up[j]) * x;
                }
            }
            for (k, sum) in sums.into_iter().enumerate() {
                write(sum, &mut places[k], 1 + i);
                write(curve.mark(sum), &mut marks[k], 1 + i);
            }
        }
        places[0][0] = self.last;
        marks[0][0] = curve.mark(self.last);
        self.last = places[0][n];

        let mut steps = [[0.0; PAST + CHUNK + PAD]; TIMES];
        for (k, (steps, past)) in steps.iter_mut().zip(&mut self.steps).enumerate() {
            steps[..PAST].copy_from_slice(past);
            // The place before the earliest of a sample is the sample before.
            let (was, back) = if k + 1 < TIMES { (k + 1, 0) } else { (0, 1) };
            for i in (0..n).step_by(E::MANY) {
                let (from, to) = (1 + i - back, 1 + i);
                let mean = curve.mean(
                    read::<E>(&places[was], from),
                    read::<E>(&marks[was], from),
                    read::<E>(&places[k], to),
                    read::<E>(&marks[k], to),
                );
                write(mean, steps, PAST + i);
            }
            past.copy_from_slice(&steps[n..n + PAST]);
        }

        let mut out = [0.0; CHUNK + PAD];
        for i in (0..n).step_by(E::MANY) {
            let mut sums = [E::all(0.0); TIMES];
            for j in 0..TAPS {
                for ((sum, down), steps) in sums.iter_mut().zip(&DOWN).zip(&steps) {
                    *sum = *sum + E::all(down[j]) * read::<E>(steps, PAST + i - j);
                }
            }
            let [a, b, c, d] = sums;
            write((a + b) + (c + d), &mut out, i);
        }
        x.copy_from_slice(&out[..n]);
    }
}

#[inline(always)]
fn read<E: Eight>(x: &[f32], at: usize) -> E {
    E::of(x[at..].first_chunk().expect("eight to read"))
}

#[inline(always)]
fn write<E: Eight>(y: E, x: &mut [f32], at: usize) {
    y.put(x[at..].first_chunk_mut().expect("room for eight"));
}

/// A sound kept back by [`LATE`], to go with what went [`Through`] a curve.
#[derive(Clone, Copy, Debug, Default)]
pub struct Wait {
    past: [f32; LATE],
}

impl Wait {
    pub fn clear(&mut self) {
        self.past = [0.0; LATE];
    }

    /// `x` as it was that long ago, in place.
    pub fn run(&mut self, x: &mut [f32]) {
        for x in x.chunks_mut(CHUNK) {
            let n = x.len();
            let mut line = [0.0; LATE + CHUNK];
            line[..LATE].copy_from_slice(&self.past);
            line[LATE..LATE + n].copy_from_slice(x);
            x.copy_from_slice(&line[..n]);
            self.past.copy_from_slice(&line[n..n + LATE]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    const RATE: f64 = 48_000.0;

    /// The same with every curve there is.
    macro_rules! with_each {
        ($f:ident($($more:expr),*)) => {
            $f("tanh", Tanh, f64::tanh $(, $more)*);
            $f("root", Root, |x| x / (1.0 + x * x).sqrt() $(, $more)*);
            $f("cubic", Cubic, cubic $(, $more)*);
            $f("sine", Sine, f64::sin $(, $more)*);
            $f("shaved", Shaved, shaved $(, $more)*);
            $f("leaning", Leaning(Tanh, 0.4), leaning $(, $more)*);
        };
    }

    fn cubic(x: f64) -> f64 {
        let x = x.clamp(-1.5, 1.5);
        x - 4.0 / 27.0 * x * x * x
    }

    fn leaning(x: f64) -> f64 {
        let at = f64::from(0.4f32);
        (x + at).tanh() - at.tanh()
    }

    fn shaved(x: f64) -> f64 {
        let over = (x.abs() - 0.7).max(0.0);
        let part = over.min(0.6);
        -(part * part / 1.2 + over - part).copysign(x)
    }

    fn noise(n: usize) -> Vec<f32> {
        let mut seed = 1u32;
        let mut next = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            f64::from(seed >> 8) / f64::from(1 << 23) - 1.0
        };
        (0..n).map(|_| next() as f32).collect()
    }

    #[test]
    fn an_average_is_right_however_long_or_short_the_step() {
        fn try_it(name: &str, curve: impl Curve, f: fn(f64) -> f64) {
            let mut worst = (0.0f64, 0.0, 0.0);
            for from in (-60..=60).map(|k| k as f32 * 0.083) {
                for step in (-28..=16).map(|k| 1.5f32.powi(k)).chain([0.0]) {
                    for to in [from + step, from - step] {
                        // By many small steps, each halfway.
                        let (a, b) = (f64::from(from), f64::from(to));
                        let n = 4_000;
                        let at = |k: i32| a + (b - a) * (f64::from(k) + 0.5) / f64::from(n);
                        let want = (0..n).map(|k| f(at(k))).sum::<f64>() / f64::from(n);
                        let is = curve.mean(from, curve.mark(from), to, curve.mark(to));
                        let off = (f64::from(is) - want).abs() / (1.0 + b.abs());
                        if off.is_nan() || off > worst.0 {
                            worst = (off, a, b);
                        }
                    }
                }
            }
            println!(
                "{name}: off by {:.1e} from {} to {}",
                worst.0, worst.1, worst.2
            );
            assert!(worst.0 < 3e-5, "{name}: {worst:?}");
        }
        with_each!(try_it());
    }

    #[test]
    fn every_machine_and_every_block_gives_the_same_bits() {
        fn try_it(name: &str, curve: impl Curve, _: fn(f64) -> f64, x: &[f32]) {
            let run = |path: Path, sizes: &[usize]| {
                let mut one = Through::new();
                one.path = path;
                let (mut y, mut from) = (x.to_vec(), 0);
                for size in sizes.iter().cycle() {
                    let to = (from + size).min(y.len());
                    one.run(curve, &mut y[from..to]);
                    from = to;
                    if from == y.len() {
                        break;
                    }
                }
                y.iter().map(|y| y.to_bits()).collect::<Vec<_>>()
            };
            let want = run(Path::Plain, &[x.len()]);
            for path in Path::all() {
                for sizes in [&[512][..], &[1], &[2, 3, 5, 8, 31, 33], &[40, 1, 7]] {
                    assert!(run(path, sizes) == want, "{name}, {path:?}, {sizes:?}");
                }
            }
        }
        let x: Vec<f32> = noise(5_000).iter().map(|x| x * 6.0).collect();
        with_each!(try_it(&x));
    }

    /// How much of `hz` there is in whole turns of it, and where in its turn.
    fn find(x: &[f32], hz: f64) -> (f64, f64) {
        let (mut re, mut im) = (0.0, 0.0);
        for (k, x) in x.iter().enumerate() {
            let (sin, cos) = (TAU * hz * k as f64 / RATE).sin_cos();
            (re, im) = (re + f64::from(*x) * cos, im - f64::from(*x) * sin);
        }
        let by = 2.0 / x.len() as f64;
        ((re * re + im * im).sqrt() * by, im.atan2(re))
    }

    fn tone(hz: f64, level: f64) -> Vec<f32> {
        let at = |k: i32| level * (TAU * hz * f64::from(k) / RATE).cos();
        (-200..4_800).map(|k| at(k) as f32).collect()
    }

    fn db(x: f64) -> f64 {
        20.0 * x.log10()
    }

    #[test]
    fn what_is_not_bent_is_late_and_nothing_else() {
        for khz in 1..=20 {
            let hz = 1e3 * f64::from(khz);
            let mut x = tone(hz, 1e-3);
            Through::new().run(Tanh, &mut x);
            let (level, turn) = find(&x[200..], hz);
            let level = db(level / 1e-3);
            let late = (turn + TAU * hz * LATE as f64 / RATE + 0.5 * TAU).rem_euclid(TAU);
            let late = (late - 0.5 * TAU).to_degrees();
            println!("{khz} kHz: {level:+.2} dB, {late:+.1} degrees");
            let (most, off) = if khz <= 16 { (0.3, 2.0) } else { (1.2, 30.0) };
            assert!(
                level.abs() < most && late.abs() < off,
                "{khz}: {level}, {late}"
            );
        }
        let mut one = noise(1_000);
        let want = one.clone();
        let mut wait = Wait::default();
        let (a, b) = one.split_at_mut(333);
        wait.run(a);
        wait.run(b);
        assert_eq!(one[LATE..], want[..1_000 - LATE]);
        assert_eq!(one[..LATE], [0.0; LATE]);
    }

    #[test]
    fn what_folds_back_is_far_down() {
        /// The worst under 16 kHz of what does not belong to the tone, against it.
        fn folded(y: &[f32], hz: f64) -> f64 {
            let body = find(y, hz).0;
            let own = |f: f64| (f / hz - (f / hz).round()).abs() < 1e-6;
            let back = (2..60).map(|k| f64::from(k) * hz);
            let back = back.map(|f| (f - RATE * (f / RATE).round()).abs());
            let back = back.filter(|f| *f < 16_000.0 && !own(*f) && *f > 1.0);
            db(back.map(|f| find(y, f).0).fold(1e-9, f64::max) / body)
        }
        fn try_it(name: &str, curve: impl Curve, f: fn(f64) -> f64, drive: f64) {
            // A sine folds over again and again, and goes much higher up.
            let most = if name == "sine" { -50.0 } else { -75.0 };
            let mut line = String::new();
            for hz in [1_010.0, 2_510.0, 5_010.0, 7_010.0, 10_010.0] {
                let x = tone(hz, drive);
                let mut bare: Vec<f32> = x.iter().map(|x| f(f64::from(*x)) as f32).collect();
                let mut y = x;
                Through::new().run(curve, &mut y);
                let (bare, is) = (folded(&bare.split_off(200), hz), folded(&y[200..], hz));
                line += &format!(" {bare:.0} -> {is:.0}");
                assert!(is < most, "{name}: {hz} Hz: {is}");
            }
            println!("{name} at {drive}:{line} dB");
        }
        with_each!(try_it(4.0));
    }

    #[test]
    fn what_goes_in_leaves_again() {
        fn try_it(name: &str, curve: impl Curve, _: fn(f64) -> f64) {
            for bad in [1.0, 1e30, f32::INFINITY, f32::NAN, 1e-42] {
                let mut x = vec![0.0; 100];
                x[10..20].fill(bad);
                Through::new().run(curve, &mut x);
                let last = x[20 + 2 * TAPS..].iter();
                assert!(last.clone().all(|x| *x == 0.0), "{name}: {bad} stays");
            }
            let mut one = Through::new();
            one.run(curve, &mut [3.0; 50]);
            one.clear();
            let mut x = [0.0; 50];
            one.run(curve, &mut x);
            assert!(x == [0.0; 50], "{name} is not cleared");
        }
        with_each!(try_it());
    }

    #[test]
    fn a_curve_goes_over_into_another() {
        let mut one = Through::new();
        let mut x = [2.0; 100];
        one.run(Tanh, &mut x[..50]);
        one.run(Root, &mut x[50..]);
        assert!((x[49] - Tanh.at(2.0)).abs() < 1e-5);
        assert!((x[99] - Root.at(2.0)).abs() < 1e-5);
        assert!((Tanh.at(2.0) - 2f32.tanh()).abs() < 1e-6);
    }
}
