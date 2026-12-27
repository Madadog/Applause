//! **Oversampling**: up to eight times the rate a filter is given, and back.
//!
//! Each step doubles the rate with a half-band filter made of two chains of
//! first-order all-passes, one sample of the lower rate in each chain per
//! step (Valenzuela and Constantinides, 1983; the coefficients are the
//! elliptic design de Soras's HIIR library computes, worked out once for this
//! file). It is cheap: the step nearest the given rate costs ten multiplies a
//! sample, the others four or five.
//!
//! Every step passes up to 20 kHz and stops what would fold back under it by
//! 97 dB or more. How wide its passband is decides how steep it must be, so a
//! step at a low rate is the long one and a step at a high rate a short one:
//!
//! | lower rate | all-passes | passes to (of the higher rate) | stops |
//! |------------|------------|--------------------------------|-------|
//! | < 80 kHz   | 10         | 0.2268 (20 kHz at 44.1)        | 106 dB|
//! | < 160 kHz  | 5          | 0.12                           | 98 dB |
//! | above      | 4          | 0.06                           | 97 dB |

use super::num::{Num, Numbers, Turn};

/// The coefficients from the table above.
const NEAR: [f32; 10] = [
    3.560_450_6e-2,
    1.329_014_1e-1,
    2.684_188e-1,
    4.157_484_6e-1,
    5.546_725e-1,
    6.744_397e-1,
    7.724_192e-1,
    8.511_296e-1,
    9.156_94e-1,
    9.724_077e-1,
];
const MIDDLE: [f32; 5] = [
    4.530_927e-2,
    1.710_682e-1,
    3.545_269e-1,
    5.773_311e-1,
    8.418_468e-1,
];
const FAR: [f32; 4] = [5.137_748_6e-2, 1.993_296e-1, 4.349_212_5e-1, 7.721_238e-1];

/// Half of one step: the two chains, in one direction, `N` all-passes
/// between them, the even ones the first chain's.
#[derive(Clone, Copy, Debug)]
struct Chains<const N: usize, T> {
    c: [f32; N],
    x: [T; N],
    y: [T; N],
}

impl<const N: usize, T: Num> Chains<N, T> {
    fn new(c: [f32; N]) -> Self {
        Self {
            c,
            x: [T::all(0.0); N],
            y: [T::all(0.0); N],
        }
    }

    #[inline(always)]
    fn pass(&mut self, i: usize, v: T) -> T {
        let y = T::all(self.c[i]) * (v - self.y[i]) + self.x[i];
        self.x[i] = v;
        self.y[i] = y;
        y
    }

    /// `a` down the first chain and `b` down the second.
    #[inline(always)]
    fn run(&mut self, mut a: T, mut b: T) -> (T, T) {
        let mut i = 0;
        while i + 1 < N {
            a = self.pass(i, a);
            b = self.pass(i + 1, b);
            i += 2;
        }
        if N % 2 == 1 {
            a = self.pass(N - 1, a);
        }
        (a, b)
    }

    #[inline(always)]
    fn turned<U: Num>(&self, by: &mut impl Turn<T, U>) -> Chains<N, U> {
        Chains {
            c: self.c,
            x: by.each(&self.x),
            y: by.each(&self.y),
        }
    }
}

/// One step's chains, as long as its rate needs.
#[derive(Clone, Copy, Debug)]
enum Step<T> {
    Near(Chains<10, T>),
    Middle(Chains<5, T>),
    Far(Chains<4, T>),
}

impl<T: Num> Step<T> {
    fn for_rate(lower: f32) -> Self {
        if lower < 80_000.0 {
            Step::Near(Chains::new(NEAR))
        } else if lower < 160_000.0 {
            Step::Middle(Chains::new(MIDDLE))
        } else {
            Step::Far(Chains::new(FAR))
        }
    }

    #[inline(always)]
    fn run(&mut self, a: T, b: T) -> (T, T) {
        match self {
            Step::Near(c) => c.run(a, b),
            Step::Middle(c) => c.run(a, b),
            Step::Far(c) => c.run(a, b),
        }
    }

    /// One sample into two.
    #[inline(always)]
    fn up(&mut self, x: T) -> (T, T) {
        self.run(x, x)
    }

    /// Two samples, `a` then `b`, into one.
    #[inline(always)]
    fn down(&mut self, a: T, b: T) -> T {
        let (p, q) = self.run(b, a);
        T::all(0.5) * (p + q)
    }

    #[inline(always)]
    fn turned<U: Num>(&self, by: &mut impl Turn<T, U>) -> Step<U> {
        match self {
            Step::Near(c) => Step::Near(c.turned(by)),
            Step::Middle(c) => Step::Middle(c.turned(by)),
            Step::Far(c) => Step::Far(c.turned(by)),
        }
    }

    /// The same step with nothing in it.
    #[inline(always)]
    fn silent<U: Num>(&self) -> Step<U> {
        match self {
            Step::Near(c) => Step::Near(Chains::new(c.c)),
            Step::Middle(c) => Step::Middle(Chains::new(c.c)),
            Step::Far(c) => Step::Far(Chains::new(c.c)),
        }
    }
}

/// The most times a filter runs faster than it is given.
pub const MOST: usize = 8;

/// Up by 1, 2, 4 or 8, and back.
#[derive(Clone, Copy, Debug)]
pub struct Over<T = f32> {
    steps: usize,
    up: [Step<T>; 3],
    down: [Step<T>; 3],
}

impl Default for Over {
    fn default() -> Self {
        Self::new()
    }
}

impl Over {
    pub fn new() -> Self {
        let c = Step::for_rate(48_000.0);
        Self {
            steps: 0,
            up: [c; 3],
            down: [c; 3],
        }
    }

    /// `factor` (1, 2, 4 or 8) times `rate`. Allocates nothing, and starts
    /// from silence.
    pub fn set(&mut self, rate: f32, factor: usize) {
        self.steps = match factor {
            0 | 1 => 0,
            2 => 1,
            3 | 4 => 2,
            _ => 3,
        };
        for s in 0..3 {
            let lower = rate * (1 << s) as f32;
            self.up[s] = Step::for_rate(lower);
            self.down[s] = Step::for_rate(lower);
        }
    }

    pub fn clear(&mut self) {
        for s in self.up.iter_mut().chain(&mut self.down) {
            *s = s.silent();
        }
    }
}

impl<T: Num> Over<T> {
    pub fn factor(&self) -> usize {
        1 << self.steps
    }

    /// One sample at the given rate into `factor()` of them, in `out`.
    #[inline(always)]
    pub fn up(&mut self, x: T, out: &mut [T; MOST]) {
        let [s0, s1, s2] = &mut self.up;
        match self.steps {
            0 => out[0] = x,
            1 => (out[0], out[1]) = s0.up(x),
            2 => {
                let (a, b) = s0.up(x);
                (out[0], out[1]) = s1.up(a);
                (out[2], out[3]) = s1.up(b);
            }
            _ => {
                let (a, b) = s0.up(x);
                let (a0, a1) = s1.up(a);
                let (b0, b1) = s1.up(b);
                (out[0], out[1]) = s2.up(a0);
                (out[2], out[3]) = s2.up(a1);
                (out[4], out[5]) = s2.up(b0);
                (out[6], out[7]) = s2.up(b1);
            }
        }
    }

    /// `factor()` samples of `buf` back into one.
    #[inline(always)]
    pub fn down(&mut self, buf: &mut [T; MOST]) -> T {
        let [s0, s1, s2] = &mut self.down;
        let b = *buf;
        match self.steps {
            0 => b[0],
            1 => s0.down(b[0], b[1]),
            2 => {
                let a = s1.down(b[0], b[1]);
                let c = s1.down(b[2], b[3]);
                s0.down(a, c)
            }
            _ => {
                let a = s2.down(b[0], b[1]);
                let c = s2.down(b[2], b[3]);
                let d = s2.down(b[4], b[5]);
                let e = s2.down(b[6], b[7]);
                let ac = s1.down(a, c);
                let de = s1.down(d, e);
                s0.down(ac, de)
            }
        }
    }
}

impl<T: Num> Numbers<T> for Over<T> {
    type With<U: Num> = Over<U>;

    /// The steps that are not taken have nothing in them.
    #[inline(always)]
    fn turned<U: Num>(&self, by: &mut impl Turn<T, U>) -> Over<U> {
        let mut up = [
            self.up[0].silent(),
            self.up[1].silent(),
            self.up[2].silent(),
        ];
        let mut down = up;
        for k in 0..self.steps {
            up[k] = self.up[k].turned(by);
            down[k] = self.down[k].turned(by);
        }
        Over {
            steps: self.steps,
            up,
            down,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The level of a sine at `hz` after going up and straight back down,
    /// as a share of what went in.
    fn through(rate: f32, factor: usize, hz: f32) -> f32 {
        let mut o = Over::new();
        o.set(rate, factor);
        let mut buf = [0.0; MOST];
        let (mut din, mut dout) = (0.0f64, 0.0f64);
        for n in 0..20_000 {
            let x = ((f64::from(hz) * n as f64 / f64::from(rate)).fract() * std::f64::consts::TAU)
                .sin() as f32;
            o.up(x, &mut buf);
            let y = o.down(&mut buf);
            if n >= 10_000 {
                din += f64::from(x * x);
                dout += f64::from(y * y);
            }
        }
        (dout / din).sqrt() as f32
    }

    #[test]
    fn up_and_down_passes_what_can_be_heard_untouched() {
        for rate in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            for factor in [2, 4, 8] {
                for hz in [100.0, 5_000.0, 19_000.0] {
                    let p = through(rate, factor, hz);
                    assert!((p - 1.0).abs() < 2e-3, "{rate} x{factor} {hz} Hz: {p}");
                }
            }
        }
    }

    #[test]
    fn what_is_made_above_the_given_rate_does_not_fold_back() {
        // A tone at 3/8 of the doubled rate, made there, comes back down at
        // 1/8 of the given rate unless the step stops it.
        for rate in [44_100.0f32, 48_000.0, 96_000.0, 192_000.0] {
            let mut o = Over::new();
            o.set(rate, 2);
            let mut buf = [0.0; MOST];
            let mut peak = 0.0f32;
            // Three eighths of a turn a sample repeats every eight samples.
            let at = |t: usize| (std::f64::consts::TAU * 0.375 * (t % 8) as f64).sin() as f32;
            for n in 0..10_000 {
                buf[0] = at(2 * n);
                buf[1] = at(2 * n + 1);
                let y = o.down(&mut buf);
                if n > 5_000 {
                    peak = peak.max(y.abs());
                }
            }
            assert!(peak < 10f32.powf(-90.0 / 20.0), "{rate}: {peak}");
        }
    }
}

#[cfg(test)]
mod bench {
    use super::*;

    #[test]
    #[ignore]
    fn over_cost() {
        for (rate, factor) in [
            (48_000.0, 2),
            (48_000.0, 4),
            (96_000.0, 2),
            (48_000.0, 8),
            (192_000.0, 2),
        ] {
            let mut o = Over::new();
            o.set(rate, factor);
            let mut buf = [0.0; MOST];
            let n = 2_000_000;
            let t = std::time::Instant::now();
            let mut acc = 0.0;
            for i in 0..n {
                o.up((i % 100) as f32 * 0.01, &mut buf);
                acc += o.down(&mut buf);
            }
            println!(
                "{rate} x{factor}: {:.1} ns ({acc})",
                t.elapsed().as_secs_f64() * 1e9 / n as f64
            );
        }
    }
}
