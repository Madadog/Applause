//! **Edges**: how a sound made of jumps is put into samples without aliasing.
//!
//! What a sound chip puts out is a level that holds still and then changes at
//! once: a pulse, a wave of thirty-two steps, a shift register's noise, a
//! volume register being written. Sampled as it stands, the part of each jump
//! above half the sample rate folds back down as tones that are in no key.
//!
//! So the sources here never sample themselves. They say *when* they change, to
//! a fraction of a sample, and by how much, and [`Line`] draws each change as
//! the jump a perfect low-pass filter would have let through. Every way there
//! is for a level to change goes through the same door: the edges of a pulse,
//! a wave's steps, a reset by another oscillator, a new duty or wave or volume
//! in the middle of a cycle, a note cut off. That is the whole of the aliasing
//! question, answered once.
//!
//! What is heard is then exactly this: the chip's own output, infinitely finely
//! sampled, with everything above hearing taken out. The bright top of a 4-bit
//! triangle is part of that and stays.
//!
//! # How
//!
//! A source writes its plain level at every sample ([`Line::level`]) and, for
//! each change, the difference between a band-limited step and a bare one
//! ([`Line::step`]), which is nothing further than sixteen samples away. A
//! change of *slope* has the same thing one integral up ([`Line::corner`]).
//! The sound comes out [`LATE`] samples after it was written.

use std::f64::consts::PI;
use std::sync::OnceLock;

/// How many samples one edge touches.
pub const TAPS: usize = 32;
/// Samples from writing to hearing: a third of a millisecond.
pub const LATE: usize = TAPS / 2 - 1;
/// Places between two samples the edge is worked out for; in between them it
/// is interpolated.
const PLACES: usize = 256;
/// The longest stretch drawn at once.
pub const MOST: usize = 64;

type Row = [f32; TAPS];

/// The differences, by place and then by sample.
pub struct Kernel {
    step: Box<[Row; PLACES + 1]>,
    corner: Box<[Row; PLACES + 1]>,
}

/// The middle of the slope of the low-pass filter, in cycles a sample, and the
/// shape of its window. At 44.1 kHz it is flat to 17.5 kHz and more than 70 dB
/// down at 24.1, which is the lowest frequency that folds to below 20.
const CUTOFF: f64 = 0.4685;
const BETA: f64 = 7.2;

impl Kernel {
    /// The one there is, made on first asking. Ask off the audio thread.
    pub fn get() -> &'static Kernel {
        static KERNEL: OnceLock<Kernel> = OnceLock::new();
        KERNEL.get_or_init(Kernel::make)
    }

    fn make() -> Kernel {
        // The low-pass filter's response, summed twice on a grid fine enough
        // that Simpson's rule is exact to the last bit of an f32.
        const FINE: usize = 2;
        let half = TAPS as f64 / 2.0;
        let per = PLACES * FINE;
        let n = TAPS * per;
        let dt = 1.0 / per as f64;
        let at = |i: usize| response(i as f64 * dt - half, half);
        let mut step = vec![0.0f64; n + 1];
        let mut ramp = vec![0.0f64; n + 1];
        for i in 0..n {
            let mid = response((i as f64 + 0.5) * dt - half, half);
            let (a, b) = (at(i), at(i + 1));
            let whole = dt / 6.0 * (a + 4.0 * mid + b);
            step[i + 1] = step[i] + whole;
            // The step in the middle of the slice, from a parabola through it.
            let middle = step[i] + dt / 24.0 * (5.0 * a + 8.0 * mid - b);
            ramp[i + 1] = ramp[i] + dt / 6.0 * (step[i] + 4.0 * middle + step[i + 1]);
        }
        let total = step[n];
        let mut k = Kernel {
            step: Box::new([[0.0; TAPS]; PLACES + 1]),
            corner: Box::new([[0.0; TAPS]; PLACES + 1]),
        };
        for place in 0..=PLACES {
            for tap in 0..TAPS {
                // From the edge to this sample, in samples.
                let fine = (tap * per + per) as i64 - (place * FINE) as i64;
                let fine = fine.clamp(0, n as i64) as usize;
                let tau = fine as f64 * dt - half;
                let after = tap > LATE;
                let s = step[fine] / total - f64::from(u8::from(after));
                let r = ramp[fine] / total - if after { tau } else { 0.0 };
                k.step[place][tap] = s as f32;
                k.corner[place][tap] = r as f32;
            }
        }
        k
    }
}

/// A windowed sinc.
fn response(t: f64, half: f64) -> f64 {
    let x = t / half;
    if x.abs() >= 1.0 {
        return 0.0;
    }
    let window = bessel(BETA * (1.0 - x * x).sqrt()) / bessel(BETA);
    let w = 2.0 * PI * CUTOFF * t;
    2.0 * CUTOFF * window * if w.abs() < 1e-9 { 1.0 } else { w.sin() / w }
}

/// The modified Bessel function of order nought.
fn bessel(x: f64) -> f64 {
    let (mut sum, mut term, mut k) = (1.0, 1.0, 1.0);
    while term > sum * 1e-17 {
        term *= (x / (2.0 * k)).powi(2);
        sum += term;
        k += 1.0;
    }
    sum
}

/// A stretch of sound being drawn, and the part of it that edges already drawn
/// reach into what comes next.
#[derive(Clone)]
pub struct Line {
    y: [f32; MOST + TAPS],
}

impl Line {
    pub const SILENT: Line = Line {
        y: [0.0; MOST + TAPS],
    };

    /// Where the level at each of the next `n` samples is added.
    #[inline]
    pub fn level(&mut self, n: usize) -> &mut [f32] {
        &mut self.y[LATE..LATE + n]
    }

    /// The level changes by `by`, `t` of the way from sample `i` to the next
    /// (0 to 1). Sample `i` is before it and `i + 1` after.
    #[inline]
    pub fn step(&mut self, k: &Kernel, i: usize, t: f32, by: f32) {
        draw(&mut self.y, &k.step, i, t, by);
    }

    /// All of `edges` between sample `i` and the next, and none left in it.
    /// What [`step`](Self::step) does for each, but they are added to one
    /// another first and the line is written once, which saves half of the time
    /// when there are five of them.
    #[inline]
    pub fn steps(&mut self, k: &Kernel, i: usize, edges: &mut Edges) {
        let all = &edges.all[..std::mem::take(&mut edges.n)];
        let Some(y) = self.y.get_mut(i..i + TAPS) else {
            return;
        };
        let mut sum = [0.0f32; TAPS];
        for e in all {
            let (a, b) = (&k.step[e.place], &k.step[e.place + 1]);
            for n in 0..TAPS {
                sum[n] += e.near * a[n] + e.far * b[n];
            }
        }
        for n in 0..TAPS {
            y[n] += sum[n];
        }
    }

    /// The slope changes by `by` a sample.
    #[inline]
    pub fn corner(&mut self, k: &Kernel, i: usize, t: f32, by: f32) {
        draw(&mut self.y, &k.corner, i, t, by);
    }

    /// The level changes by `by` at the very next sample, which is after it.
    /// What a control does, and it does it between two stretches.
    pub fn jump(&mut self, k: &Kernel, by: f32) {
        for (y, r) in self.y.iter_mut().zip(&k.step[PLACES][1..]) {
            *y += by * r;
        }
    }

    /// The slope changes by `by` at the very next sample.
    pub fn bend(&mut self, k: &Kernel, by: f32) {
        for (y, r) in self.y.iter_mut().zip(&k.corner[PLACES][1..]) {
            *y += by * r;
        }
    }

    /// The next `n` samples are finished: add them to `out`, and move on.
    #[inline]
    pub fn take(&mut self, n: usize, mut each: impl FnMut(usize, f32)) {
        for (i, y) in self.y[..n].iter().enumerate() {
            each(i, *y);
        }
        self.y.copy_within(n..n + TAPS, 0);
        self.y[TAPS..TAPS + n].fill(0.0);
    }
}

/// The steps between one sample and the next, to be drawn together.
pub struct Edges {
    all: [Edge; Edges::MOST],
    n: usize,
}

#[derive(Clone, Copy)]
struct Edge {
    place: usize,
    near: f32,
    far: f32,
}

impl Default for Edges {
    fn default() -> Edges {
        let none = Edge {
            place: 0,
            near: 0.0,
            far: 0.0,
        };
        Edges {
            all: [none; Edges::MOST],
            n: 0,
        }
    }
}

impl Edges {
    /// More than a source may have in a sample.
    const MOST: usize = 64;

    pub fn is_empty(&self) -> bool {
        self.n == 0
    }

    /// The level changes by `by`, `t` of the way along.
    #[inline]
    pub fn add(&mut self, t: f32, by: f32) {
        let x = t * PLACES as f32;
        let place = (x as usize).min(PLACES - 1);
        let over = x - place as f32;
        if let Some(e) = self.all.get_mut(self.n) {
            *e = Edge {
                place,
                near: by * (1.0 - over),
                far: by * over,
            };
            self.n += 1;
        }
    }
}

#[inline]
fn draw(y: &mut [f32; MOST + TAPS], rows: &[Row; PLACES + 1], i: usize, t: f32, by: f32) {
    let x = t * PLACES as f32;
    let place = (x as usize).min(PLACES - 1);
    let over = x - place as f32;
    let (near, far) = (by * (1.0 - over), by * over);
    let Some(y) = y.get_mut(i..i + TAPS) else {
        return;
    };
    let (a, b) = (&rows[place], &rows[place + 1]);
    for n in 0..TAPS {
        y[n] += near * a[n] + far * b[n];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One step, or one corner, drawn at `t` and read back.
    fn drawn(t: f32, corner: bool) -> Vec<f32> {
        let k = Kernel::get();
        let mut line = Line::SILENT;
        let mut out = Vec::new();
        for block in 0..3 {
            if block == 1 {
                match corner {
                    true => line.corner(k, 0, t, 1.0),
                    false => line.step(k, 0, t, 1.0),
                }
            }
            for (i, y) in line.level(32).iter_mut().enumerate() {
                let after = (block * 32 + i) as f32 - 32.0 - t;
                *y += match corner {
                    true => after.max(0.0),
                    false => f32::from(u8::from(after > 0.0)),
                };
            }
            line.take(32, |_, y| out.push(y));
        }
        out
    }

    #[test]
    fn a_step_settles_on_either_side_wherever_it_falls() {
        for t in [0.0, 0.1, 0.5, 0.77, 0.999] {
            let y = drawn(t, false);
            assert!(y[..28].iter().all(|y| y.abs() < 1e-5), "{t}");
            assert!(y[66..].iter().all(|y| (y - 1.0).abs() < 1e-5), "{t}");
            // Half way up at the moment it happens.
            let at = 32.0 + LATE as f32 + t;
            let (i, f) = (at as usize, at.fract());
            let there = y[i] * (1.0 - f) + y[i + 1] * f;
            assert!((there - 0.5).abs() < 0.04, "{t}: {there}");
        }
    }

    #[test]
    fn a_corner_settles_on_the_new_slope() {
        for t in [0.0, 0.3, 0.9] {
            let y = drawn(t, true);
            assert!(y[..28].iter().all(|y| y.abs() < 1e-5), "{t}");
            for (i, y) in y.iter().enumerate().skip(66) {
                let want = i as f32 - 32.0 - LATE as f32 - t;
                assert!((y - want).abs() < 1e-4, "{t}: {y} for {want}");
            }
        }
    }

    #[test]
    fn a_jump_between_stretches_is_a_step_at_the_end_of_the_last_sample() {
        let k = Kernel::get();
        let (mut a, mut b) = (Line::SILENT, Line::SILENT);
        a.step(k, 0, 1.0, 0.7);
        a.take(1, |_, _| {});
        b.take(1, |_, _| {});
        b.jump(k, 0.7);
        for i in 0..TAPS {
            assert!((a.y[i] - b.y[i]).abs() < 1e-6);
        }
    }
}
