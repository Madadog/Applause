//! **A wavetable**: frames of one cycle each, kept so that they can be read at
//! any pitch without whistling, and read well.
//!
//! # What is kept
//!
//! A frame is its harmonics ([`Partials`]). From those come [`Level`]s: the same
//! frame with all of its harmonics, with half of them, with a quarter, down to
//! the first alone. A level is read while its last harmonic is under half the
//! sample rate ([`Bank::level`]), so nothing is played that would fold back.
//!
//! Each point is two numbers: the wave there, and how steeply it goes, for the
//! length of one step. Between two such points there is one cubic that has both
//! values and both slopes (Hermite's), and it is out by a four-hundredth of the
//! fourth power of how far a harmonic turns in a step. With eight points to the
//! shortest wave there is, that is 60 dB under the last harmonic and 84 under
//! the one half way up. A straight line between points would need forty times
//! as many of them for that. The two points are side by side, so reading is one
//! load of four numbers whether it is a line or a cubic. The first level, which
//! only the lowest notes use, has half as many points: its last harmonics are
//! where nobody hears.
//!
//! # Reading it
//!
//! [`Bank::frame`] hands out a frame of a level, and [`read`] eight samples of
//! it, at eight phases; [`between`] eight samples somewhere between two frames.
//! A phase is a `u32`, a turn being all of it, so that it wraps by itself.

use super::wide::{Eight, EightWhole};
use crate::fft::Fft;

/// The harmonics of a cycle, from the first: how much of a cosine and how much
/// of a sine each is.
pub type Partials = Vec<[f32; 2]>;

/// The wave at a point, and how far it would go in a step at the slope it has
/// there.
pub type Point = [f32; 2];

/// Points to a harmonic's cycle, in all levels but the first.
const FINE: usize = 8;
/// The fewest points a level has.
const LEAST: usize = 32;

/// How a level is laid out.
#[derive(Clone, Copy, Debug)]
pub struct Level {
    /// How many harmonics are in it.
    pub harmonics: usize,
    /// How many points a cycle has is two to this.
    pub bits: u32,
    /// Where its first frame begins.
    at: usize,
}

impl Level {
    pub fn points(&self) -> usize {
        1 << self.bits
    }
}

/// Frames of one cycle, ready to be read.
pub struct Bank {
    frames: usize,
    levels: Vec<Level>,
    /// Level by level, and in each frame by frame, with the first point again
    /// at the end of every frame.
    data: Vec<Point>,
}

/// What is done about how loud a frame is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Loud {
    /// Each as high as the next: the highest point of every frame is at 1.
    Alike,
    /// As they are given.
    AsGiven,
}

impl Bank {
    /// Of `frames`, with up to `most` harmonics (a power of two): any past
    /// those are left out.
    pub fn new(frames: &[Partials], most: usize, loud: Loud) -> Self {
        assert!(most.is_power_of_two() && !frames.is_empty());
        let mut levels = Vec::new();
        let (mut harmonics, mut at) = (most, 0);
        while harmonics > 0 {
            let fine = if harmonics == most { FINE / 2 } else { FINE };
            let points = (harmonics * fine).max(LEAST);
            let bits = points.trailing_zeros();
            levels.push(Level {
                harmonics,
                bits,
                at,
            });
            at += (points + 1) * frames.len();
            harmonics /= 2;
        }
        let mut bank = Self {
            frames: frames.len(),
            levels,
            data: vec![[0.0; 2]; at],
        };
        let mut gains = vec![1.0; frames.len()];
        for level in 0..bank.levels.len() {
            let n = bank.levels[level].points();
            let mut fft = Fft::new(n);
            let (mut re, mut im) = (vec![0.0; n], vec![0.0; n]);
            for (f, partials) in frames.iter().enumerate() {
                let partials = &partials[..partials.len().min(bank.levels[level].harmonics)];
                cycle(&mut fft, partials, &mut re, &mut im);
                if level == 0 && loud == Loud::Alike {
                    let peak = re.iter().fold(0.0f32, |m, x| m.max(x.abs()));
                    gains[f] = 1.0 / peak.max(1e-6);
                }
                let from = bank.levels[level].at + f * (n + 1);
                let to = &mut bank.data[from..from + n + 1];
                for (k, p) in to.iter_mut().enumerate() {
                    *p = [re[k % n] * gains[f], im[k % n] * gains[f]];
                }
            }
        }
        bank
    }

    pub fn frames(&self) -> usize {
        self.frames
    }

    pub fn levels(&self) -> &[Level] {
        &self.levels
    }

    /// Bytes it takes up.
    pub fn size(&self) -> usize {
        self.data.len() * std::mem::size_of::<Point>()
    }

    /// Which level to read for a wave that goes no faster than `turns` round
    /// in a sample, so that no harmonic goes faster than `room`: half, for
    /// nothing to fold back at all.
    #[inline]
    pub fn level(&self, turns: f32, room: f32) -> usize {
        let times = turns * self.levels[0].harmonics as f32 / room;
        if !(times > 1.0) {
            return 0;
        }
        // The next power of two up from it, read off its exponent.
        let bits = times.to_bits();
        let up = (bits >> 23) as usize - 127 + usize::from(bits & 0x7f_ffff != 0);
        up.min(self.levels.len() - 1)
    }

    /// One frame of a level: its points, and the first again.
    #[inline]
    pub fn frame(&self, level: usize, frame: usize) -> Frame<'_> {
        let l = self.levels[level];
        let n = l.points() + 1;
        let from = l.at + frame.min(self.frames - 1) * n;
        Frame {
            points: &self.data[from..from + n],
            bits: l.bits,
        }
    }

    /// The wave `turns` round, `along` from the first frame, 0, to the last,
    /// 1, with every harmonic it has: for drawing it.
    pub fn drawn(&self, along: f32, turns: f32) -> f32 {
        let place = along.clamp(0.0, 1.0) * (self.frames - 1) as f32;
        let part = place - place.floor();
        let at = |f: usize| {
            let frame = self.frame(0, f);
            let x = (turns - turns.floor()) * (frame.points.len() - 1) as f32;
            let k = (x as usize).min(frame.points.len() - 2);
            let [a, b] = [frame.points[k][0], frame.points[k + 1][0]];
            a + (b - a) * (x - k as f32)
        };
        let first = place as usize;
        at(first) * (1.0 - part) + at(first + 1) * part
    }
}

/// The wave of some harmonics into `re`, and its slope for a step into `im`:
/// both out of one transform, since both are real.
fn cycle(fft: &mut Fft, partials: &[[f32; 2]], re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let step = std::f32::consts::TAU / n as f32;
    re.fill(0.0);
    im.fill(0.0);
    for (k, [cos, sin]) in partials.iter().enumerate() {
        let k = k + 1;
        let turn = k as f32 * step;
        // Half of it goes round one way and half the other; the slope is the
        // same times how far it turns, a quarter ahead, and as an imaginary
        // part a quarter ahead again.
        let (a, b) = (0.5 * cos, -0.5 * sin);
        (re[k], im[k]) = (a * (1.0 - turn), b * (1.0 - turn));
        (re[n - k], im[n - k]) = (a * (1.0 + turn), -b * (1.0 + turn));
    }
    // The transform the other way is the same one with the two parts changed
    // over, before and after.
    fft.forward(im, re);
}

/// One frame of one level.
#[derive(Clone, Copy)]
pub struct Frame<'a> {
    points: &'a [Point],
    bits: u32,
}

impl<'a> Frame<'a> {
    /// Its points, and the first of them again.
    pub fn points(&self) -> &'a [Point] {
        self.points
    }
}

/// Eight samples of a frame.
#[inline(always)]
pub fn read<E: Eight>(frame: Frame<'_>, phase: E::Whole) -> E {
    let (at, x) = place::<E>(phase, frame.bits);
    let [v0, d0, v1, d1] = points::<E>([frame.points.as_ptr(); 8], &at);
    cubic(v0, d0, v1, d1, x)
}

/// Eight samples from between two frames of a level: at `along` 0 from the
/// first and at 1 from the second.
#[inline(always)]
pub fn between<E: Eight>(a: Frame<'_>, b: Frame<'_>, along: E, phase: E::Whole) -> E {
    let (at, x) = place::<E>(phase, a.bits);
    let [a, b] = [a, b].map(|f| [f.points.as_ptr(); 8]);
    mixed(a, b, along, &at, x)
}

/// Two frames, and a level, for each of eight that are read together.
#[derive(Clone, Copy)]
pub struct Frames<'a> {
    a: [*const Point; 8],
    b: [*const Point; 8],
    /// How many points each has to a cycle.
    sizes: [f32; 8],
    of: std::marker::PhantomData<Frame<'a>>,
}

impl<'a> Frames<'a> {
    /// The two of each are to be of the same level.
    pub fn new(each: [(Frame<'a>, Frame<'a>); 8]) -> Self {
        Self {
            a: each.map(|f| f.0.points.as_ptr()),
            b: each.map(|f| f.1.points.as_ptr()),
            sizes: each.map(|f| {
                assert_eq!(f.0.bits, f.1.bits);
                (1u32 << f.0.bits) as f32
            }),
            of: std::marker::PhantomData,
        }
    }

    /// A sample from between the two frames of each, as [`between`] does it.
    #[inline(always)]
    pub fn read<E: Eight>(&self, along: E, phase: E::Whole) -> E {
        // How many points a frame has differs, and SSE2 cannot shift each of
        // four by its own number of bits; a multiplication can. It loses the
        // last eight bits of the phase, which leaves thirteen between two
        // points.
        let turns = phase.down(8).real() * E::all(1.0 / 16_777_216.0);
        let x = turns * E::of(&self.sizes);
        let at = x.whole();
        mixed(self.a, self.b, along, &at.each(), x - at.real())
    }
}

#[inline(always)]
fn mixed<E: Eight>(a: [*const Point; 8], b: [*const Point; 8], along: E, at: &[u32; 8], x: E) -> E {
    let [v0, d0, v1, d1] = points::<E>(a, at);
    let [w0, e0, w1, e1] = points::<E>(b, at);
    let (v0, v1) = (v0 + along * (w0 - v0), v1 + along * (w1 - v1));
    let (d0, d1) = (d0 + along * (e0 - d0), d1 + along * (e1 - d1));
    cubic(v0, d0, v1, d1, x)
}

/// Which point each phase comes after, and how far on it is to the next, 0 to
/// 1.
#[inline(always)]
fn place<E: Eight>(phase: E::Whole, bits: u32) -> ([u32; 8], E) {
    let part = phase.up(bits).down(8).real() * E::all(1.0 / 16_777_216.0);
    (phase.down(32 - bits).each(), part)
}

/// The points on either side of each of those places, in frames that begin at
/// `frames` and have more points than any of the places.
#[inline(always)]
fn points<E: Eight>(frames: [*const Point; 8], at: &[u32; 8]) -> [E; 4] {
    let mut from = [std::ptr::null::<f32>(); 8];
    for ((from, frame), at) in from.iter_mut().zip(frames).zip(at) {
        // SAFETY: a phase's top `bits` bits are less than the points in a
        // cycle, and there is one more after those.
        *from = unsafe { frame.add(*at as usize).cast() };
    }
    // SAFETY: that point and the next, two numbers each.
    unsafe { E::rows(&from) }
}

/// The cubic with these values and slopes at its ends.
#[inline(always)]
fn cubic<E: Eight>(v0: E, d0: E, v1: E, d1: E, x: E) -> E {
    let up = v1 - v0;
    let cube = (d0 + d1) - (up + up);
    let square = (up - d0) - cube;
    v0 + x * (d0 + x * (square + x * cube))
}

/// The harmonics of a cycle that is given as a function of how far round it is,
/// 0 to 1, up to `most` of them. What it is on average is left out.
pub fn harmonics(most: usize, wave: impl Fn(f64) -> f64) -> Partials {
    // Read so finely that what an edge folds back is far below what it makes.
    let n = (most * 32).next_power_of_two();
    let mut fft = Fft::new(n);
    let at = |k: usize| wave((k as f64 + 0.5) / n as f64) as f32;
    let mut re: Vec<f32> = (0..n).map(at).collect();
    let mut im = vec![0.0; n];
    fft.forward(&mut re, &mut im);
    let scale = 2.0 / n as f32;
    (1..=most)
        .map(|k| {
            // The samples were taken half a step late.
            let late = std::f32::consts::PI * k as f32 / n as f32;
            let (c, s) = (late.cos(), late.sin());
            let (a, b) = (re[k] * scale, -im[k] * scale);
            [a * c - b * s, b * c + a * s]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::wide::{on_path, Loops, Path};
    use super::*;

    fn saw() -> Bank {
        let partials: Partials = (1..=512).map(|k| [0.0, 1.0 / k as f32]).collect();
        let square = (1..=512).map(|k| [0.0, (k % 2) as f32 / k as f32]);
        Bank::new(&[partials, square.collect()], 512, Loud::AsGiven)
    }

    /// A level read anywhere is the sum of its harmonics.
    #[test]
    fn what_is_read_is_the_sum_of_the_harmonics() {
        let bank = saw();
        for (level, most) in [(0, 8e-4), (1, 3e-4), (4, 3e-4), (9, 1e-5)] {
            let l = bank.levels()[level];
            let mut worst = 0.0f64;
            for k in 0..400u32 {
                let phase = k.wrapping_mul(2_654_435_761);
                let whole = <Loops as Eight>::Whole::all(phase);
                let is = read::<Loops>(bank.frame(level, 0), whole).each()[0];
                let x = f64::from(phase) / 4_294_967_296.0 * std::f64::consts::TAU;
                let to_be: f64 = (1..=l.harmonics)
                    .map(|h| (x * h as f64).sin() / h as f64)
                    .sum();
                worst = worst.max((f64::from(is) - to_be).abs());
            }
            assert!(worst < most, "level {level}: out by {worst:.2e}");
        }
    }

    #[test]
    fn half_way_between_two_frames_is_half_of_each_and_every_path_agrees() {
        let bank = saw();
        let phases: [u32; 8] = std::array::from_fn(|k| (k as u32).wrapping_mul(987_654_321));
        #[inline(always)]
        fn work<E: Eight>(bank: &Bank, phases: &[u32; 8], out: &mut Vec<[u32; 8]>) {
            let phase = E::Whole::of(phases);
            let [a, b] = [0, 1].map(|f| bank.frame(2, f));
            let half = between::<E>(a, b, E::all(0.5), phase);
            let each = Frames::new([(a, b); 8]).read::<E>(E::all(0.5), phase);
            for x in [read::<E>(a, phase), read::<E>(b, phase), half, each] {
                out.push(x.each().map(f32::to_bits));
            }
        }
        let mut runs = Vec::new();
        for path in Path::all() {
            let mut out = Vec::new();
            let (bank, phases, to) = (&bank, &phases, &mut out);
            on_path!(
                path,
                work(bank: &Bank, phases: &[u32; 8], to: &mut Vec<[u32; 8]>)
            );
            runs.push(out);
        }
        assert!(runs.windows(2).all(|w| w[0] == w[1]));
        for k in 0..8 {
            let [a, b, half, each] = [0, 1, 2, 3].map(|n| f32::from_bits(runs[0][n][k]));
            assert!((half - 0.5 * (a + b)).abs() < 1e-6);
            assert!((half - each).abs() < 1e-4);
        }
    }

    #[test]
    fn a_level_is_chosen_with_room_for_all_of_it() {
        let bank = saw();
        for (turns, harmonics) in [(1e-5, 512), (0.5 / 512.0, 512), (0.501 / 512.0, 256)] {
            let level = bank.level(turns, 0.5);
            assert_eq!(bank.levels()[level].harmonics, harmonics, "{turns}");
        }
        for k in 1..2_000 {
            let turns = k as f32 / 4_000.0;
            let l = bank.levels()[bank.level(turns, 0.5)];
            assert!(l.harmonics as f32 * turns <= 0.5, "{turns}: {l:?}");
        }
        assert_eq!(bank.levels()[bank.level(7.0, 0.5)].harmonics, 1);
        assert_eq!(bank.level(f32::NAN, 0.5), 0);
    }

    #[test]
    fn a_wave_is_taken_apart_and_put_together_again() {
        let partials = harmonics(64, |x| 2.0 * x - 1.0);
        for (k, [cos, sin]) in partials.iter().enumerate() {
            let to_be = -2.0 / (std::f32::consts::PI * (k + 1) as f32);
            assert!(
                (sin - to_be).abs() < 2e-4 && cos.abs() < 2e-4,
                "{k}: {cos} {sin}"
            );
        }
        let bank = Bank::new(&[harmonics(256, |x| (x * 9.0).fract())], 256, Loud::Alike);
        let top = (0..1000).map(|k| bank.drawn(0.0, k as f32 / 1000.0).abs());
        assert!((top.fold(0.0f32, f32::max) - 1.0).abs() < 0.02);
    }
}
