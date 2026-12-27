//! **Eight times as many samples, and back**, and what is worked out between.
//!
//! An amplifier with everything turned up makes a square of whatever goes in,
//! and what a square has over half the rate comes back down as notes nobody
//! played. So all that bends does it at 350 to 400 thousand samples a second,
//! each bend averaged from one of them to the next ([`Bend`]; Parker,
//! Zavalishin and Le Bivic 2016), which takes as much again off whatever would
//! land where it is heard.
//!
//! Both sides go through together: they are the same sums, and a processor does
//! two in the time of one.

use super::course::TICK;
use crate::parts::wide::Eight;

/// A sample of either side.
pub type Pair = [f32; 2];

/// The most times as many there are.
pub const MOST: usize = 8;

/// As many samples a second as there have to be where something bends.
const ENOUGH: f32 = 350_000.0;

/// How many times as many it takes at `rate`.
pub fn times(rate: f32) -> usize {
    let mut n = 2;
    while n < MOST && rate * (n as f32) < ENOUGH {
        n *= 2;
    }
    n
}

/// One side of three half-band filters, every second tap but the middle one
/// being nothing: equiripple, 80 dB down and more. The first is level to 18 kHz
/// of 48 and stops what would be folded under there.
const SHARP: [f32; 11] = [
    0.315_740_66,
    -0.098_654_5,
    0.051_934_65,
    -0.030_371_86,
    0.017_956_49,
    -0.010_287_65,
    0.005_548_04,
    -0.002_736_67,
    0.001_188_08,
    -0.000_424_33,
    0.000_107_11,
];
const MIDDLE: [f32; 4] = [0.303_529_5, -0.068_363_13, 0.017_460_74, -0.002_627_12];
const LOOSE: [f32; 3] = [0.294_514_3, -0.051_213_03, 0.006_698_73];

/// Twice as many, or half.
struct Half<const K: usize, const PAST: usize> {
    taps: [f32; K],
    up: [Pair; PAST],
    down: [Pair; PAST],
}

impl<const K: usize, const PAST: usize> Half<K, PAST> {
    fn new(taps: [f32; K]) -> Self {
        // Twice the taps going up, four times going down.
        assert!(PAST == 4 * K);
        Half {
            taps,
            up: [[0.0; 2]; PAST],
            down: [[0.0; 2]; PAST],
        }
    }

    fn clear(&mut self) {
        self.up = [[0.0; 2]; PAST];
        self.down = [[0.0; 2]; PAST];
    }

    #[inline(always)]
    fn up(&mut self, x: &[Pair], out: &mut [Pair]) {
        let (n, past) = (x.len(), 2 * K);
        let mut line = [[0.0f32; 2]; MOST * TICK / 2 + 64];
        line[..past].copy_from_slice(&self.up[..past]);
        line[past..past + n].copy_from_slice(x);
        // Tap after tap over all of it, which the compiler does four at a time.
        let mut between = [[0.0f32; 2]; MOST * TICK / 2];
        for (k, h) in self.taps.iter().enumerate() {
            let a = line[K - k..][..n].as_flattened();
            let b = line[K + 1 + k..][..n].as_flattened();
            for (y, (a, b)) in between.as_flattened_mut().iter_mut().zip(a.iter().zip(b)) {
                *y += 2.0 * h * (a + b);
            }
        }
        let both = line[K..].iter().zip(&between[..n]);
        for (out, (at, between)) in out.as_chunks_mut::<2>().0.iter_mut().zip(both) {
            *out = [*at, *between];
        }
        self.up[..past].copy_from_slice(&line[n..n + past]);
    }

    #[inline(always)]
    fn down(&mut self, x: &[Pair], out: &mut [Pair]) {
        let n = out.len();
        // Every other one by itself: the middle tap falls on one kind and all the
        // rest on the other.
        let mut kept = [[0.0f32; 2]; MOST * TICK / 2 + 64];
        let mut rest = [[0.0f32; 2]; MOST * TICK / 2 + 64];
        let half = PAST / 2;
        let both = self
            .down
            .as_chunks::<2>()
            .0
            .iter()
            .chain(x.as_chunks::<2>().0);
        for (two, (a, b)) in both.zip(rest.iter_mut().zip(&mut kept)) {
            (*a, *b) = (two[0], two[1]);
        }
        // The newest of each is at half + n - 1; the middle is K back from it.
        for (y, x) in out
            .as_flattened_mut()
            .iter_mut()
            .zip(rest[half + 1 - K..][..n].as_flattened())
        {
            *y = 0.5 * x;
        }
        for (k, h) in self.taps.iter().enumerate() {
            let a = kept[half - K - k..][..n].as_flattened();
            let b = kept[half + 1 - K + k..][..n].as_flattened();
            for (y, (a, b)) in out.as_flattened_mut().iter_mut().zip(a.iter().zip(b)) {
                *y += h * (a + b);
            }
        }
        for (two, at) in self.down.as_chunks_mut::<2>().0.iter_mut().zip(n..) {
            (two[0], two[1]) = (rest[at], kept[at]);
        }
    }
}

/// The way there and the way back.
pub struct Finer {
    times: usize,
    sharp: Half<11, 44>,
    middle: Half<4, 16>,
    loose: Half<3, 12>,
}

/// As many samples as there are of one tick.
pub type Fine = [Pair; MOST * TICK];

impl Finer {
    pub fn new(rate: f32) -> Self {
        Finer {
            times: times(rate),
            sharp: Half::new(SHARP),
            middle: Half::new(MIDDLE),
            loose: Half::new(LOOSE),
        }
    }

    pub fn clear(&mut self) {
        self.sharp.clear();
        self.middle.clear();
        self.loose.clear();
    }

    /// How many there are for `n`.
    pub fn many(&self, n: usize) -> usize {
        n * self.times
    }

    /// The first [`many`](Self::many) of `out` are `l` and `r`.
    #[inline(always)]
    pub fn up(&mut self, l: &[f32], r: &[f32], out: &mut Fine) {
        let n = l.len();
        let mut one = [[0.0f32; 2]; TICK];
        for (o, (l, r)) in one.iter_mut().zip(l.iter().zip(r)) {
            *o = [*l, *r];
        }
        let mut two = [[0.0f32; 2]; 2 * TICK];
        let mut four = [[0.0f32; 2]; 4 * TICK];
        match self.times {
            2 => self.sharp.up(&one[..n], &mut out[..2 * n]),
            4 => {
                self.sharp.up(&one[..n], &mut two[..2 * n]);
                self.middle.up(&two[..2 * n], &mut out[..4 * n]);
            }
            _ => {
                self.sharp.up(&one[..n], &mut two[..2 * n]);
                self.middle.up(&two[..2 * n], &mut four[..4 * n]);
                self.loose.up(&four[..4 * n], &mut out[..8 * n]);
            }
        }
    }

    #[inline(always)]
    pub fn down(&mut self, x: &Fine, l: &mut [f32], r: &mut [f32]) {
        let n = l.len();
        let mut one = [[0.0f32; 2]; TICK];
        let mut two = [[0.0f32; 2]; 2 * TICK];
        let mut four = [[0.0f32; 2]; 4 * TICK];
        match self.times {
            2 => self.sharp.down(&x[..2 * n], &mut one[..n]),
            4 => {
                self.middle.down(&x[..4 * n], &mut two[..2 * n]);
                self.sharp.down(&two[..2 * n], &mut one[..n]);
            }
            _ => {
                self.loose.down(&x[..8 * n], &mut four[..4 * n]);
                self.middle.down(&four[..4 * n], &mut two[..2 * n]);
                self.sharp.down(&two[..2 * n], &mut one[..n]);
            }
        }
        for (o, (l, r)) in one.iter().zip(l.iter_mut().zip(r.iter_mut())) {
            [*l, *r] = *o;
        }
    }
}

/// One pole's share a sample, for a corner at `hz`.
pub fn share(hz: f32, rate: f32) -> f32 {
    1.0 - (-std::f32::consts::TAU * hz / rate).exp()
}

/// One pole, in place: what is under its corner, with `by` its [`share`].
#[inline(always)]
pub fn under(x: &mut [Pair], state: &mut Pair, by: f32) {
    let keep = 1.0 - by;
    let mut low = *state;
    for x in x.iter_mut() {
        for k in 0..2 {
            low[k] = keep * low[k] + by * x[k];
        }
        *x = low;
    }
    settle(&mut low);
    *state = low;
}

/// Numbers too small to be quick, to nothing.
pub fn settle(x: &mut [f32]) {
    for x in x {
        if x.abs() < 1e-15 {
            *x = 0.0;
        }
    }
}

/// See [`settle`].
#[inline(always)]
pub(super) fn settled<E: Eight>(x: E) -> E {
    E::all(0.0).or(x, x.abs(), E::all(1e-15))
}

/// How many there may be [`Abreast`].
pub(super) const ABREAST: usize = 4;

/// What bends is worked out so many samples at a time, and what charges and what
/// gives way is looked at once in them, and goes from where it was to where it is
/// in between.
pub(super) const LOOKS: usize = 32;

/// Both sides of what goes in, and after them what each of those that are
/// [`Abreast`] has made of what it had: a place further on, that is what each has
/// next.
pub(super) type Passed = [f32; 2 * ABREAST + 2];

/// A few things that sound goes through one after another, and that each have to
/// wait for themselves from one sample to the next, side by side: two of eight
/// places to each, one for either side of the sound. What one makes of
/// [`LOOKS`] samples the next one has while the first is at the next of them, so
/// that they all work at the same time, and each still does what it would after
/// the one before it.
pub(super) trait Abreast<E: Eight> {
    /// What they remember.
    type Held: Either<E>;

    fn held(&mut self) -> &mut Self::Held;

    /// The next samples of every one of them: from the first eight of every row,
    /// to the last eight of it.
    fn step(&mut self, passed: &mut [Passed]);

    /// `x` through the first `many` of them.
    #[inline(always)]
    fn run(&mut self, many: usize, x: &mut [Pair]) {
        let (x, rest) = x.split_at_mut(x.len() - x.len() % LOOKS);
        self.some(many, x, LOOKS);
        self.some(many, rest, rest.len());
    }

    /// The same, `n` samples at a time, of which there are so many times `n`.
    #[inline(always)]
    fn some(&mut self, many: usize, x: &mut [Pair], n: usize) {
        if x.is_empty() || many == 0 {
            return;
        }
        let times = x.len() / n;
        let mut passed: [Passed; LOOKS] = [[0.0; 2 * ABREAST + 2]; LOOKS];
        let passed = &mut passed[..n];
        for t in 0..times + many - 1 {
            if t < times {
                for (row, x) in passed.iter_mut().zip(&x[t * n..]) {
                    (row[0], row[1]) = (x[0], x[1]);
                }
            }
            // The first are done before the last, and the last begin after them.
            let works = |s: usize| s < many && s <= t && t - s < times;
            let was = *self.held();
            self.step(passed);
            if !(0..ABREAST).all(works) {
                let some = E::of(&std::array::from_fn(|n| f32::from(u8::from(works(n / 2)))));
                *self.held() = self.held().or(&was, some);
            }
            if t + 1 >= many {
                let to = &mut x[(t + 1 - many) * n..][..n];
                for (x, row) in to.iter_mut().zip(&*passed) {
                    *x = [row[2 * many], row[2 * many + 1]];
                }
            }
        }
    }
}

/// Eights of something.
pub(super) trait Either<E>: Copy {
    /// This where `some` is 1, and `o` where it is nothing.
    fn or(self, o: &Self, some: E) -> Self;
}

/// `x / sqrt(1 + x²)`, averaged from one sample to the next: for this curve that
/// is a division and a root, and there is nothing to go wrong when two samples
/// are the same.
#[derive(Clone, Copy, Debug)]
pub struct Bend {
    pub(super) x: Pair,
    pub(super) root: Pair,
}

impl Default for Bend {
    fn default() -> Self {
        Bend {
            x: [0.0; 2],
            root: [1.0; 2],
        }
    }
}

impl Bend {
    /// All of it at once, in place: the roots and the divisions several at a time.
    #[inline(always)]
    pub fn run(&mut self, x: &mut [Pair]) {
        for x in x.chunks_mut(CHUNK) {
            self.some(x.as_flattened_mut());
        }
    }

    #[inline(always)]
    fn some(&mut self, x: &mut [f32]) {
        let n = x.len();
        // Two samples further on is the next of the same side.
        let mut u = [0.0f32; 2 * CHUNK + 2];
        let mut root = [0.0f32; 2 * CHUNK + 2];
        u[..2].copy_from_slice(&self.x);
        u[2..n + 2].copy_from_slice(x);
        root[..2].copy_from_slice(&self.root);
        for (r, u) in root[2..n + 2].iter_mut().zip(&u[2..n + 2]) {
            *r = (1.0 + u * u).sqrt();
        }
        let (was, is) = (u[..n].iter().zip(&root[..n]), &u[2..n + 2]);
        for ((y, (a, ra)), (b, rb)) in x.iter_mut().zip(was).zip(is.iter().zip(&root[2..n + 2])) {
            *y = (a + b) / (ra + rb);
        }
        self.x.copy_from_slice(&u[n..n + 2]);
        self.root.copy_from_slice(&root[n..n + 2]);
    }

    /// Having had `x` last, with its root.
    pub(super) fn put(&mut self, x: Pair, root: Pair) {
        (self.x, self.root) = (x, root);
    }

    /// Standing still at `x`.
    pub fn at(x: f32) -> Self {
        Bend {
            x: [x; 2],
            root: [(1.0 + x * x).sqrt(); 2],
        }
    }
}

/// How many are bent at once.
const CHUNK: usize = 64;

/// What a filter of two poles does.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Shape {
    /// Around `hz`, by so many dB.
    Bell,
    /// Everything under it, or over it.
    LowShelf,
    HighShelf,
    LowPass,
    HighPass,
}

/// Two poles that stay exact however far under the rate they are: the
/// trapezoidal state-variable filter (Simper 2013), both sides at once. What it
/// remembers is worked out from what it remembered in one step, and doubly
/// exact, for what is added in a step at 90 Hz is a millionth.
#[derive(Clone, Copy, Default, Debug)]
pub struct Poles {
    /// To the first and the second it remembers, from each of them and from what
    /// comes in.
    turn: [[f64; 3]; 2],
    /// And to what goes out.
    out: [f64; 3],
    memory: [[f64; 2]; 2],
}

impl Poles {
    pub fn set(&mut self, shape: Shape, hz: f32, q: f32, db: f32, rate: f32) {
        let (hz, q, rate) = (f64::from(hz), f64::from(q), f64::from(rate));
        let root = 10f64.powf(f64::from(db) / 40.0);
        let g = (std::f64::consts::PI * (hz / rate).min(0.49)).tan();
        let (g, k) = match shape {
            Shape::Bell => (g, 1.0 / (q * root)),
            Shape::LowShelf => (g / root.sqrt(), 1.0 / q),
            Shape::HighShelf => (g * root.sqrt(), 1.0 / q),
            _ => (g, 1.0 / q),
        };
        let a1 = 1.0 / (1.0 + g * (g + k));
        let (a2, a3) = (g * a1, g * g * a1);
        // How much of what comes in, of the band and of the low.
        let [m0, m1, m2] = match shape {
            Shape::Bell => [1.0, k * (root * root - 1.0), 0.0],
            Shape::LowShelf => [1.0, k * (root - 1.0), root * root - 1.0],
            Shape::HighShelf => [root * root, k * (1.0 - root) * root, 1.0 - root * root],
            Shape::LowPass => [0.0, 0.0, 1.0],
            Shape::HighPass => [1.0, -k, -1.0],
        };
        self.turn = [
            [2.0 * a1 - 1.0, -2.0 * a2, 2.0 * a2],
            [2.0 * a2, 1.0 - 2.0 * a3, 2.0 * a3],
        ];
        self.out = [
            m1 * a1 + m2 * a2,
            m2 * (1.0 - a3) - m1 * a2,
            m0 + m1 * a2 + m2 * a3,
        ];
    }

    pub fn clear(&mut self) {
        self.memory = [[0.0; 2]; 2];
    }

    #[inline(always)]
    pub fn one(&mut self, x: [f64; 2]) -> [f64; 2] {
        let ([[a, b, c], [d, e, f]], [g, h, i]) = (self.turn, self.out);
        let mut y = [0.0f64; 2];
        for k in 0..2 {
            let [s, t] = self.memory[k];
            y[k] = i * x[k] + g * s + h * t;
            self.memory[k] = [c * x[k] + b * t + a * s, f * x[k] + d * s + e * t];
        }
        y
    }

    /// Numbers too small to be quick, to nothing.
    pub fn settle(&mut self) {
        for x in self.memory.as_flattened_mut() {
            if x.abs() < 1e-15 {
                *x = 0.0;
            }
        }
    }
}

/// Several of them, one after another.
#[inline(always)]
pub fn filter(poles: &mut [Poles], x: &mut [Pair]) {
    for x in x {
        let mut y = x.map(f64::from);
        for p in poles.iter_mut() {
            y = p.one(y);
        }
        *x = y.map(|y| y as f32);
    }
    poles.iter_mut().for_each(Poles::settle);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_and_back_is_the_same_but_later() {
        for rate in [44_100.0f32, 48_000.0, 96_000.0, 192_000.0] {
            let mut f = Finer::new(rate);
            let hz = 3000.0;
            let mut out = Vec::new();
            for b in 0..60 {
                let x: [f32; 48] = std::array::from_fn(|n| {
                    (std::f32::consts::TAU * hz * (48 * b + n) as f32 / rate).sin()
                });
                let mut fine: Fine = [[0.0; 2]; MOST * TICK];
                f.up(&x, &x, &mut fine);
                let (mut l, mut r) = ([0.0; 48], [0.0; 48]);
                f.down(&fine, &mut l, &mut r);
                assert_eq!(l, r);
                out.extend(l);
            }
            let top = out[600..].iter().fold(0.0f32, |a, b| a.max(b.abs()));
            assert!((top - 1.0).abs() < 0.02, "{rate}: {top}");
        }
    }
}
