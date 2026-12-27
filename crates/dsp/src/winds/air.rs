//! **What a tube is made of**, for whoever works one out: a wave that takes its
//! time, a filter that knows how late it makes things, and a place to listen
//! along the way that can be moved without a click.
//!
//! A tube is a delay: what goes in at one end comes out of the other a while
//! later, and part of it comes back. Everything about being in tune is in how
//! long that takes, to a fraction of a sample, so everything here can say it.

use std::f32::consts::TAU;
use std::sync::LazyLock;

/// What is as good as nothing.
pub(super) const STILL: f32 = 1e-18;

/// What is as good as nothing is nothing: numbers any smaller take a processor
/// a hundred times as long.
#[inline]
fn still(x: f32) -> f32 {
    if x.abs() < STILL {
        0.0
    } else {
        x
    }
}

/// A wave on its way: what went in, for as long as there is room for.
#[derive(Clone, Debug, Default)]
pub struct Line {
    /// A power of two of them, and the first few once more after the last, so
    /// that four next to each other are always in one piece.
    kept: Box<[f32]>,
    at: usize,
}

/// How many of the first are there again.
const AGAIN: usize = 3;

/// What is asked for has to be at least this many samples old.
pub const SOONEST: f32 = 1.0;

impl Line {
    /// Room for `samples` and a few more.
    pub fn new(samples: usize) -> Self {
        Line {
            kept: vec![0.0; (samples + 8).next_power_of_two() + AGAIN].into_boxed_slice(),
            at: 0,
        }
    }

    /// The most it can be asked for.
    pub fn longest(&self) -> f32 {
        (self.kept.len() - AGAIN - 4) as f32
    }

    /// Where a place is that goes round.
    #[inline(always)]
    fn round(&self, at: usize) -> usize {
        at & self.kept.len().wrapping_sub(AGAIN + 1)
    }

    /// What goes in next. It is not so little that it takes long.
    #[inline(always)]
    pub(super) fn put(&mut self, x: f32) {
        self.at = self.round(self.at + 1);
        self.kept[self.at] = x;
        if self.at < AGAIN {
            let end = self.kept.len() - AGAIN;
            self.kept[end + self.at] = x;
        }
    }

    /// Four that went in one after another, the last but one of them `whole`
    /// samples before the last.
    #[inline(always)]
    pub(super) fn four(&self, whole: usize) -> &[f32; 4] {
        let from = self.round(self.at.wrapping_sub(whole + 2));
        match self.kept[from..].first_chunk() {
            Some(four) => four,
            None => &[0.0; 4],
        }
    }

    #[cfg(test)]
    pub fn push(&mut self, x: f32) {
        self.put(still(x));
    }

    /// What went in `d` samples before the last, between [`SOONEST`] and
    /// [`longest`](Self::longest): through four of them, which is flat enough
    /// up to a third of the rate.
    #[cfg(test)]
    pub fn ago(&self, d: f32) -> f32 {
        let whole = d as usize;
        let t = d - whole as f32;
        let [e, c, b, a] = self.four(whole);
        let (up, down, far) = (t + 1.0, t - 1.0, t - 2.0);
        (up * far * 0.5) * (down * b - t * c) + (t * down / 6.0) * (up * e - far * a)
    }

    pub fn clear(&mut self) {
        self.kept.fill(0.0);
    }
}

/// Where along a [`Line`] somebody listens. A little further on it walks; to
/// somewhere else altogether it is faded over to, as when a finger comes off a
/// hole.
#[derive(Clone, Copy, Debug)]
pub struct Tap {
    pub(super) at: f32,
    pub(super) step: f32,
    pub(super) was: f32,
    /// How much of where it was is still heard, and how much less with every
    /// sample.
    pub(super) old: f32,
    pub(super) less: f32,
}

impl Default for Tap {
    fn default() -> Self {
        Self::new()
    }
}

impl Tap {
    pub fn new() -> Self {
        Tap {
            at: SOONEST,
            step: 0.0,
            was: SOONEST,
            old: 0.0,
            less: 1.0,
        }
    }

    /// Be at `to` after `samples`.
    pub fn walk(&mut self, to: f32, samples: f32) {
        self.step = (to - self.at) / samples;
    }

    /// Be at `to` at once, and forget where it was in `over` samples.
    pub fn jump(&mut self, to: f32, over: f32) {
        if self.old < 0.5 {
            // From where it is now, unless it had hardly got there.
            (self.was, self.old) = (self.at, 1.0);
        }
        (self.at, self.step) = (to, 0.0);
        self.less = self.old / over.max(1.0);
    }

    /// As if it had always been at `to`.
    pub fn put(&mut self, to: f32) {
        *self = Tap {
            at: to,
            ..Tap::new()
        };
    }

    #[cfg(test)]
    pub fn read(&mut self, line: &Line) -> f32 {
        self.at += self.step;
        let x = line.ago(self.at);
        if self.old <= 0.0 {
            return x;
        }
        self.old = (self.old - self.less).max(0.0);
        x + self.old * (line.ago(self.was) - x)
    }
}

/// A filter with two poles.
#[derive(Clone, Copy, Debug, Default)]
pub struct Two {
    pub(super) b: [f32; 3],
    pub(super) a: [f32; 2],
    pub(super) z: [f32; 2],
}

impl Two {
    /// Nothing is done to what goes through.
    pub const OPEN: Two = Two {
        b: [1.0, 0.0, 0.0],
        a: [0.0; 2],
        z: [0.0; 2],
    };

    fn made(&mut self, b: [f32; 3], a: [f32; 3]) {
        self.b = b.map(|x| x / a[0]);
        self.a = [a[1] / a[0], a[2] / a[0]];
    }

    /// The sine and cosine there are at `hz`, never too near the top.
    fn turn(hz: f32, rate: f32) -> (f32, f32) {
        (TAU * (hz / rate).clamp(1e-5, 0.45)).sin_cos()
    }

    /// Only what is below `hz`.
    pub fn low(&mut self, hz: f32, q: f32, rate: f32) {
        let (sin, cos) = Self::turn(hz, rate);
        let al = sin / (2.0 * q);
        let one = 1.0 - cos;
        self.made(
            [0.5 * one, one, 0.5 * one],
            [1.0 + al, -2.0 * cos, 1.0 - al],
        );
    }

    /// Only what is above it.
    pub fn high(&mut self, hz: f32, q: f32, rate: f32) {
        let (sin, cos) = Self::turn(hz, rate);
        let al = sin / (2.0 * q);
        let one = 1.0 + cos;
        self.made(
            [0.5 * one, -one, 0.5 * one],
            [1.0 + al, -2.0 * cos, 1.0 - al],
        );
    }

    /// `db` more of what is about there.
    pub fn hill(&mut self, hz: f32, q: f32, db: f32, rate: f32) {
        let (sin, cos) = Self::turn(hz, rate);
        let (al, g) = (sin / (2.0 * q), 10f32.powf(db / 40.0));
        self.made(
            [1.0 + al * g, -2.0 * cos, 1.0 - al * g],
            [1.0 + al / g, -2.0 * cos, 1.0 - al / g],
        );
    }

    /// `db` more of all that is above it.
    pub fn shelf(&mut self, hz: f32, db: f32, rate: f32) {
        let (sin, cos) = Self::turn(hz, rate);
        let g = 10f32.powf(db / 40.0);
        let al = sin * std::f32::consts::FRAC_1_SQRT_2 * g.sqrt() * 2.0;
        let (p, m) = (g + 1.0, g - 1.0);
        self.made(
            [
                g * (p + m * cos + al),
                -2.0 * g * (m + p * cos),
                g * (p + m * cos - al),
            ],
            [p - m * cos + al, 2.0 * (m - p * cos), p - m * cos - al],
        );
    }

    #[inline]
    pub fn run(&mut self, x: f32) -> f32 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = still(self.b[1] * x - self.a[0] * y + self.z[1]);
        self.z[1] = still(self.b[2] * x - self.a[1] * y);
        y
    }

    /// What comes of putting `x` through each of `list`, one after another. Each
    /// waits for what it gave last, which is most of what it costs, and several
    /// wait at the same time.
    pub fn chain<'a>(list: impl Iterator<Item = &'a mut Two>, x: &mut [f32]) {
        let mut list = list.fuse();
        loop {
            match std::array::from_fn(|_| list.next()) {
                [Some(a), Some(b), Some(c), Some(d)] => Self::together([a, b, c, d], x),
                [Some(a), Some(b), Some(c), None] => return Self::together([a, b, c], x),
                [Some(a), Some(b), ..] => return Self::together([a, b], x),
                [Some(a), ..] => return Self::together([a], x),
                _ => return,
            }
        }
    }

    #[inline(always)]
    fn together<const N: usize>(all: [&mut Two; N], x: &mut [f32]) {
        let mut is = all.each_ref().map(|f| **f);
        for x in x {
            for f in &mut is {
                *x = f.run(*x);
            }
        }
        for (f, is) in all.into_iter().zip(is) {
            *f = is;
        }
    }

    /// How many samples late it makes a tone of `hz`.
    pub fn late(&self, hz: f32, rate: f32) -> f32 {
        let w = TAU * hz / rate;
        let ((s, c), (t, d)) = (w.sin_cos(), (2.0 * w).sin_cos());
        let ([b0, b1, b2], [a1, a2]) = (self.b, self.a);
        let above = (-(b1 * s + b2 * t)).atan2(b0 + b1 * c + b2 * d);
        let below = (-(a1 * s + a2 * t)).atan2(1.0 + a1 * c + a2 * d);
        let mut turn = above - below;
        while turn > 0.01 {
            turn -= TAU;
        }
        -turn / w
    }

    /// How loud it makes a tone of `hz`.
    #[cfg(test)]
    pub fn loud(&self, hz: f32, rate: f32) -> f32 {
        let w = TAU * hz / rate;
        let ((s, c), (t, d)) = (w.sin_cos(), (2.0 * w).sin_cos());
        let ([b0, b1, b2], [a1, a2]) = (self.b, self.a);
        let above = (b0 + b1 * c + b2 * d).hypot(b1 * s + b2 * t);
        above / (1.0 + a1 * c + a2 * d).hypot(a1 * s + a2 * t)
    }

    pub fn clear(&mut self) {
        self.z = [0.0; 2];
    }
}

/// How many steps a turn of a wave has.
const STEPS: usize = 1024;

/// One turn of a wave, to be read at any point of it, and a little of the next.
pub struct Turned([f32; STEPS + 4]);

impl Turned {
    fn of(f: impl Fn(f32) -> f32) -> Turned {
        Turned(std::array::from_fn(|k| f(k as f32 / STEPS as f32)))
    }

    /// Four next to each other, from `k` on.
    #[inline(always)]
    pub(super) fn four(&self, k: usize) -> &[f32; 4] {
        match self.0[k % STEPS..].first_chunk() {
            Some(four) => four,
            None => &[0.0; 4],
        }
    }
}

/// The waves there are to read.
pub struct Waves {
    pub sine: Turned,
    pub cosine: Turned,
    /// Shut for most of the turn and open for a little of it, as the reed of a
    /// cone moves.
    pub beat: Turned,
}

/// Made once, before anybody plays: see [`waves`].
static WAVES: LazyLock<Waves> = LazyLock::new(|| Waves {
    sine: Turned::of(|x| (TAU * x).sin()),
    cosine: Turned::of(|x| (TAU * x).cos()),
    beat: Turned::of(|x| 2.0 * (2.0 * ((TAU * x).cos() - 1.0)).exp() - 1.0),
});

pub fn waves() -> &'static Waves {
    &WAVES
}

/// How far a turn of `hz` goes with every sample.
#[inline]
pub fn turning(hz: f32, rate: f32) -> u32 {
    (f64::from(hz) / f64::from(rate) * 4_294_967_296.0) as u32
}

/// Near enough to a hyperbolic tangent, and never past 1.
#[inline]
pub fn bent(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    x * (27.0 + x * x) / (27.0 + 9.0 * x * x)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_gives_back_what_went_in_that_long_ago_and_between_samples_too() {
        let mut l = Line::new(256);
        let w = 0.21f32;
        for k in 0..600 {
            l.push((w * k as f32).sin());
        }
        for d in [1.0f32, 1.5, 7.25, 100.9, 200.0] {
            let want = (w * (599.0 - d)).sin();
            assert!((l.ago(d) - want).abs() < 2e-3, "{d}: {} {want}", l.ago(d));
        }
    }

    #[test]
    fn a_tap_walks_and_jumps_without_a_step_in_what_is_heard() {
        let mut l = Line::new(512);
        let mut t = Tap::new();
        t.put(100.0);
        let (mut last, mut most) = (0.0f32, 0.0f32);
        for k in 0..4000 {
            l.push((0.05 * k as f32).sin());
            match k {
                1000 => t.walk(110.0, 200.0),
                1200 => t.walk(110.0, 1.0),
                2000 => t.jump(300.0, 300.0),
                _ => {}
            }
            let x = t.read(&l);
            if k > 200 {
                most = most.max((x - last).abs());
            }
            last = x;
        }
        assert!(most < 0.08, "{most}");
    }

    #[test]
    fn a_filter_is_as_late_and_as_loud_as_it_says() {
        let rate = 96_000.0;
        let mut f = Two::default();
        f.low(1500.0, 0.7, rate);
        for hz in [200.0f32, 700.0, 1500.0] {
            let (late, loud) = (f.late(hz, rate), f.loud(hz, rate));
            f.clear();
            let w = TAU * hz / rate;
            let mut most = 0.0f32;
            for k in 0..20_000 {
                let y = f.run((w * k as f32).sin());
                if k > 10_000 {
                    most = most.max((y - loud * (w * (k as f32 - late)).sin()).abs());
                }
            }
            assert!(most < 0.03, "{hz}: {most}");
        }
        f.hill(1000.0, 1.0, 9.0, rate);
        assert!((20.0 * f.loud(1000.0, rate).log10() - 9.0).abs() < 0.1);
        f.shelf(1000.0, -12.0, rate);
        assert!((20.0 * f.loud(20_000.0, rate).log10() + 12.0).abs() < 0.3);
        assert!(20.0 * f.loud(50.0, rate).log10() > -0.2);
    }
}
