//! **The filter of one voice**: both sides at once, from six to twenty-four
//! decibels an octave.
//!
//! State-variable sections solved for their own output (V. Zavalishin, *The
//! Art of VA Filter Design*), which stay where they are put however fast the
//! cutoff is moved; the four-pole ones are two in a row, damped as Butterworth
//! damped his, and only the second is made to ring. What moves goes in a
//! straight line over the samples between two settings, so nothing steps; or,
//! moved by something that is sound itself, has a place for each ([`Course`]).

use std::f32::consts::{PI, SQRT_2};

use super::quick::Line;
use super::seam::STEP;
use crate::parts::wide::{exp2, Eight};
use crate::synth::fast::{tan, Four};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Off,
    Low6,
    Low12,
    Low24,
    High6,
    High12,
    High24,
    Band,
    Notch,
}

impl Kind {
    pub const ALL: [Kind; 9] = [
        Kind::Off,
        Kind::Low6,
        Kind::Low12,
        Kind::Low24,
        Kind::High6,
        Kind::High12,
        Kind::High24,
        Kind::Band,
        Kind::Notch,
    ];
    pub const NAMES: [&'static str; 9] = [
        "Off",
        "Low 6 dB",
        "Low 12 dB",
        "Low 24 dB",
        "High 6 dB",
        "High 12 dB",
        "High 24 dB",
        "Band",
        "Notch",
    ];

    pub fn at(v: usize) -> Self {
        Self::ALL[v.min(Self::ALL.len() - 1)]
    }

    fn four(self) -> bool {
        matches!(self, Kind::Low24 | Kind::High24)
    }

    /// How loud `hz` comes out, as a gain: for a picture.
    pub fn gain(self, hz: f32, cutoff: f32, resonance: f32) -> f32 {
        let w = f64::from(hz / cutoff.max(1.0));
        let k = |k: f32| f64::from(k);
        let (first, second) = damping(self, resonance);
        // |numerator| / |1 − w² + jkw|.
        let two = |top: f64, k: f64| top / ((1.0 - w * w).powi(2) + (k * w).powi(2)).sqrt();
        (match self {
            Kind::Off => 1.0,
            Kind::Low6 => 1.0 / (1.0 + w * w).sqrt(),
            Kind::High6 => w / (1.0 + w * w).sqrt(),
            Kind::Low12 => two(1.0, k(second)),
            Kind::High12 => two(w * w, k(second)),
            Kind::Low24 => two(1.0, k(first)) * two(1.0, k(second)),
            Kind::High24 => two(w * w, k(first)) * two(w * w, k(second)),
            Kind::Band => two(k(second) * w, k(second)),
            Kind::Notch => two((1.0 - w * w).abs(), k(second)),
        }) as f32
    }
}

/// How both sections are damped, for a `resonance` in dB over none.
fn damping(kind: Kind, resonance: f32) -> (f32, f32) {
    let ring = crate::synth::fast::exp2(resonance.clamp(0.0, 40.0) * -0.166_096_4);
    match kind.four() {
        true => (BUTTER[0], BUTTER[1] * ring),
        false => (1.0, SQRT_2 * ring),
    }
}

/// The two sections of four poles that ring no more than they have to.
const BUTTER: [f32; 2] = [1.847_759, 0.765_367];

/// Where a filter stands: what [`Filter::run`] goes from and to.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Set {
    g: f32,
    first: f32,
    second: f32,
}

impl Set {
    /// `cutoff` in Hz and `resonance` in dB, at `rate`.
    pub fn new(kind: Kind, cutoff: f32, resonance: f32, rate: f32) -> Self {
        let part = (cutoff / rate).clamp(1e-4, 0.49);
        let (first, second) = damping(kind, resonance);
        Self {
            g: tan(PI * part),
            first,
            second,
        }
    }
}

/// What the sections multiply by, `i` samples on.
trait Along {
    /// With one pole: how much of the way it goes at once.
    fn one(&self) -> impl Fn(usize) -> f32;
    /// Section `which` of those with two: its cutoff, how it is damped, and one
    /// over what the two of them come to.
    fn two(&self, which: usize) -> impl Fn(usize) -> [f32; 3];
}

/// What a section with two poles multiplies by, sample by sample. All of it is
/// worked out before any sound goes through, four at a time: a division for each
/// sample, in between, is what the sound would wait for.
struct Each<const N: usize> {
    k: [f32; N],
    /// What is left of the first state after a sample.
    stays: [f32; N],
    /// How much of what is between the input and the second state gets into the
    /// first, and into the second.
    first: [f32; N],
    second: [f32; N],
}

impl<const N: usize> Each<N> {
    #[inline(always)]
    fn of(at: impl Fn(usize) -> [f32; 3]) -> Self {
        let none = [0.0; N];
        let (mut gs, mut k, mut hs) = (none, none, none);
        for i in 0..N {
            [gs[i], k[i], hs[i]] = at(i);
        }
        let (mut stays, mut first, mut second) = (none, none, none);
        for i in 0..N {
            stays[i] = 2.0 * hs[i] - 1.0;
            first[i] = 2.0 * gs[i] * hs[i];
            second[i] = gs[i] * first[i];
        }
        Self {
            k,
            stays,
            first,
            second,
        }
    }

    /// All four of them.
    #[inline(always)]
    fn at(&self, i: usize) -> [f32; 4] {
        [self.k[i], self.stays[i], self.first[i], self.second[i]]
    }
}

/// In a straight line over `N` samples.
struct Between<const N: usize>(Set, Set);

impl<const N: usize> Along for Between<N> {
    #[inline(always)]
    fn one(&self) -> impl Fn(usize) -> f32 {
        let Self(from, to) = *self;
        let dg = (to.g - from.g) / N as f32;
        move |i| {
            let g = from.g + dg * (i + 1) as f32;
            g / (1.0 + g)
        }
    }

    #[inline(always)]
    fn two(&self, which: usize) -> impl Fn(usize) -> [f32; 3] {
        let Self(from, to) = *self;
        let (k0, k1) = match which {
            0 => (from.first, to.first),
            _ => (from.second, to.second),
        };
        let part = 1.0 / N as f32;
        let (dg, dk) = ((to.g - from.g) * part, (k1 - k0) * part);
        move |i| {
            let g = from.g + dg * (i + 1) as f32;
            let k = k0 + dk * (i + 1) as f32;
            [g, k, 1.0 / (1.0 + g * (g + k))]
        }
    }
}

/// A place for each sample of a [`STEP`].
#[derive(Clone, Copy, Debug)]
pub struct Course {
    g: Line,
    k: Line,
    /// What [`Along`] has last, or all, for each section.
    whole: [Line; 2],
}

impl Course {
    pub const NONE: Self = Self {
        g: Line::NONE,
        k: Line::NONE,
        whole: [Line::NONE; 2],
    };

    /// The `n`th eight of it: `cutoff` as a part of the rate, `resonance` in dB.
    #[inline(always)]
    pub fn set<E: Eight>(&mut self, n: usize, kind: Kind, cutoff: E, resonance: E) {
        let one = E::all(1.0);
        let x = cutoff.within(1e-4, 0.49) * E::all(PI);
        // The tangent, as [`tan`] has it.
        let q = x * x;
        let up = E::all(945.0) + q * (q - E::all(105.0));
        let down = E::all(945.0) + q * (E::all(15.0) * q - E::all(420.0));
        let g = x * up / down;
        if matches!(kind, Kind::Low6 | Kind::High6) {
            self.whole[0].set(n, g / (one + g));
            return;
        }
        let ring = exp2(resonance.within(0.0, 40.0) * E::all(-0.166_096_4));
        let k = ring * E::all(if kind.four() { BUTTER[1] } else { SQRT_2 });
        self.g.set(n, g);
        self.k.set(n, k);
        self.whole[1].set(n, one / (one + g * (g + k)));
        if kind.four() {
            let first = E::all(BUTTER[0]);
            self.whole[0].set(n, one / (one + g * (g + first)));
        }
    }
}

impl Along for &Course {
    #[inline(always)]
    fn one(&self) -> impl Fn(usize) -> f32 {
        |i| self.whole[0].0[i]
    }

    #[inline(always)]
    fn two(&self, which: usize) -> impl Fn(usize) -> [f32; 3] {
        let whole = &self.whole[which];
        move |i| {
            let k = if which == 0 { BUTTER[0] } else { self.k.0[i] };
            [self.g.0[i], k, whole.0[i]]
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Section {
    a: [f32; 2],
    b: [f32; 2],
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Filter {
    sections: [Section; 2],
}

impl Filter {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Filter `x` in place, moving from `from` to `to` over it.
    pub fn run<const N: usize>(&mut self, kind: Kind, from: Set, to: Set, x: &mut [[f32; N]; 2]) {
        self.along(kind, Between::<N>(from, to), x);
    }

    /// The same with a place for each sample.
    pub fn follow(&mut self, kind: Kind, course: &Course, x: &mut [[f32; STEP]; 2]) {
        self.along(kind, course, x);
    }

    #[inline(always)]
    fn along<const N: usize>(&mut self, kind: Kind, at: impl Along, x: &mut [[f32; N]; 2]) {
        match kind {
            Kind::Off => {}
            Kind::Low6 => self.one(&at, x, |_, low| low),
            Kind::High6 => self.one(&at, x, |x, low| x - low),
            Kind::Low12 => self.two(&at, x, |_, _, _, low| low),
            Kind::High12 => self.two(&at, x, |x, k, band, low| x - k * band - low),
            Kind::Band => self.two(&at, x, |_, k, band, _| k * band),
            Kind::Notch => self.two(&at, x, |x, k, band, _| x - k * band),
            Kind::Low24 => self.four(&at, x, |_, _, _, low| low),
            Kind::High24 => self.four(&at, x, |x, k, band, low| x - k * band - low),
        }
        // Too small to hear and slow to work with.
        for s in &mut self.sections {
            for v in s.a.iter_mut().chain(&mut s.b) {
                if v.abs() < 1e-15 {
                    *v = 0.0;
                }
            }
        }
    }

    #[inline(always)]
    fn one<const N: usize>(
        &mut self,
        at: &impl Along,
        x: &mut [[f32; N]; 2],
        pick: impl Fn(f32, f32) -> f32,
    ) {
        let s = &mut self.sections[0];
        let at = at.one();
        for i in 0..N {
            let g = at(i);
            for c in 0..2 {
                let v = (x[c][i] - s.a[c]) * g;
                let low = v + s.a[c];
                s.a[c] = low + v;
                x[c][i] = pick(x[c][i], low);
            }
        }
    }

    /// The second section, both sides of it at once.
    #[inline(always)]
    fn two<const N: usize>(
        &mut self,
        at: &impl Along,
        x: &mut [[f32; N]; 2],
        pick: impl Fn(Four, Four, Four, Four) -> Four,
    ) {
        let each = Each::<N>::of(at.two(1));
        let mut sides = Pair::of(&self.sections[1], &self.sections[1]);
        let [left, right] = x;
        for (i, (l, r)) in left.iter_mut().zip(right).enumerate() {
            let by = each.at(i).map(Four::all);
            let out = sides.on(Four::of([*l, *r, 0.0, 0.0]), by, &pick);
            [*l, *r, _, _] = out.each();
        }
        [self.sections[1], _] = sides.apart();
    }

    /// One section after the other, and both sides of both at once: the second has at
    /// each sample what the first made of the one before.
    #[inline(always)]
    fn four<const N: usize>(
        &mut self,
        at: &impl Along,
        x: &mut [[f32; N]; 2],
        pick: impl Fn(Four, Four, Four, Four) -> Four,
    ) {
        let (first, second) = (Each::<N>::of(at.two(0)), Each::<N>::of(at.two(1)));
        let mut sides = Pair::of(&self.sections[0], &self.sections[1]);
        let [left, right] = x;
        let mut last = [0.0; 4];
        for i in 0..=N {
            // At either end only one of them has something to do.
            let a = if i < N { first.at(i) } else { STILL };
            let b = if i > 0 { second.at(i - 1) } else { STILL };
            let by = std::array::from_fn(|n| Four::of([a[n], a[n], b[n], b[n]]));
            let (l, r) = match i < N {
                true => (left[i], right[i]),
                false => (0.0, 0.0),
            };
            last = sides
                .on(Four::of([l, r, last[0], last[1]]), by, &pick)
                .each();
            if i > 0 {
                [_, _, left[i - 1], right[i - 1]] = last;
            }
        }
        self.sections = sides.apart();
    }
}

/// What leaves a section as it is, whatever goes in: see [`Each::at`].
const STILL: [f32; 4] = [0.0, 1.0, 0.0, 0.0];

/// Both sides of two sections.
struct Pair {
    a: Four,
    b: Four,
}

impl Pair {
    #[inline(always)]
    fn of(one: &Section, two: &Section) -> Self {
        Self {
            a: Four::of([one.a[0], one.a[1], two.a[0], two.a[1]]),
            b: Four::of([one.b[0], one.b[1], two.b[0], two.b[1]]),
        }
    }

    #[inline(always)]
    fn apart(self) -> [Section; 2] {
        let ([a, b, c, d], [e, f, g, h]) = (self.a.each(), self.b.each());
        let section = |a, b| Section { a, b };
        [section([a, b], [e, f]), section([c, d], [g, h])]
    }

    /// One sample on. The two states' next are each as few steps from their last as
    /// can be: that is what the next sample waits for.
    #[inline(always)]
    fn on(
        &mut self,
        x: Four,
        [k, stays, first, second]: [Four; 4],
        pick: impl Fn(Four, Four, Four, Four) -> Four,
    ) -> Four {
        let (a, b, half) = (self.a, self.b, Four::all(0.5));
        self.a = (stays * a + first * x) - first * b;
        self.b = b + ((first * a + second * x) - second * b);
        pick(x, k, half * (a + self.a), half * (b + self.b))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How loud a tone at `hz` comes out.
    fn through(kind: Kind, hz: f32, set: Set) -> f32 {
        let mut f = Filter::default();
        let mut sum = 0.0;
        for block in 0..800 {
            let mut x = [[0.0f32; 16]; 2];
            for (i, x) in x[0].iter_mut().enumerate() {
                let t = (block * 16 + i) as f64 / 48_000.0;
                *x = (std::f64::consts::TAU * f64::from(hz) * t).sin() as f32;
            }
            f.run(kind, set, set, &mut x);
            if block >= 400 {
                sum += x[0].iter().map(|x| x * x).sum::<f32>();
            }
        }
        (sum / 6_400.0 * 2.0).sqrt()
    }

    #[test]
    fn each_does_what_its_name_says_and_what_its_picture_says() {
        for kind in Kind::ALL {
            for resonance in [0.0, 12.0] {
                let set = Set::new(kind, 1_000.0, resonance, 48_000.0);
                for hz in [125.0, 500.0, 750.0, 1_500.0, 3_000.0] {
                    let is = 20.0 * through(kind, hz, set).log10();
                    let says = 20.0 * kind.gain(hz, 1_000.0, resonance).log10();
                    assert!(
                        (is - says).abs() < 0.6,
                        "{kind:?} {resonance} {hz}: {is} against {says}"
                    );
                }
            }
        }
        let at = |kind, hz| 20.0 * through(kind, hz, Set::new(kind, 500.0, 0.0, 48_000.0)).log10();
        for (kind, fall) in [(Kind::Low6, 6.0), (Kind::Low12, 12.0), (Kind::Low24, 24.0)] {
            let fell = at(kind, 2_000.0) - at(kind, 4_000.0);
            assert!((fell - fall).abs() < 1.5, "{kind:?}: {fell}");
        }
    }

    #[test]
    fn thrown_about_it_stays_in_bounds() {
        let mut f = Filter::default();
        let mut seed = 1u32;
        for n in 0..4_000 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let a = Set::new(Kind::Low24, (seed >> 16) as f32, 30.0, 48_000.0);
            let b = Set::new(Kind::Low24, (seed >> 8) as f32 % 24_000.0, 0.0, 48_000.0);
            let mut x = [[if n % 7 < 3 { 1.0 } else { -1.0 }; 16]; 2];
            f.run(Kind::Low24, a, b, &mut x);
            assert!(x[0].iter().all(|x| x.abs() < 100.0), "{n}");
        }
    }
}
