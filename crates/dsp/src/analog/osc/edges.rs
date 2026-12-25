//! **Band-limited corners**: what a jump or a bend of a wave would have looked
//! like through an ideal low pass, added to the naive wave around the moment it
//! happened.
//!
//! A wave made of straight pieces has all of its spectrum in its corners: a
//! jump in its value (a saw's reset, a pulse's edges) and a jump in its slope
//! (a triangle's tips). Each is replaced by what it would be through a low pass
//! that stops before half the sample rate: the step by a band-limited step
//! (BLEP, Stilson and Smith 1996 for the impulse train, Brandt 2001 for the
//! step), the bend by its integral (BLAMP, Esqueda, Välimäki and Bilbao 2016).
//! What is added is the difference between the two, which is nothing a few
//! samples away, so a corner costs [`TAPS`] multiply-adds and nothing between
//! corners does.
//!
//! The low pass is a Kaiser-windowed sinc, linear in phase: every corner of
//! every wave, and the straight pieces between them, come out [`DELAY`] samples
//! late together. Each quality has its own, because each runs at its own rate:
//! at 1x the pass band reaches 0.45 of the rate, at 2x 0.30 and at 4x 0.20,
//! where the voice's decimator takes over. Measured on a sawtooth swept to the
//! top octave in `tests/analog_osc.rs`; the numbers are in the module doc of
//! [`super`].

use std::sync::OnceLock;

use super::super::Quality;

/// How many samples a corner reaches over, before and after it together.
pub const TAPS: usize = 16;
/// How late everything comes out, in samples of the rate it is made at.
pub const DELAY: usize = TAPS / 2;
/// Points of the table between two samples.
const PHASES: usize = 64;
/// The ring a wave is written to: a power of two over `TAPS`.
const RING: usize = 32;

/// One kind of corner, read by where between two samples it fell.
#[derive(Debug)]
pub struct Table {
    /// `v[p * TAPS + j]`: tap `j` of a corner a `p / PHASES` of a sample before
    /// the newest sample, for `p` in `0..=PHASES`.
    v: Vec<f32>,
}

impl Table {
    /// The `TAPS` values of a corner `ago` samples (0 to 1) before the newest.
    #[inline]
    fn taps(&self, ago: f32, out: &mut [f32; TAPS]) {
        let x = ago.clamp(0.0, 0.999_99) * PHASES as f32;
        let p = x as usize;
        let f = x - p as f32;
        let a = &self.v[p * TAPS..p * TAPS + TAPS];
        let b = &self.v[(p + 1) * TAPS..(p + 1) * TAPS + TAPS];
        for j in 0..TAPS {
            out[j] = a[j] + f * (b[j] - a[j]);
        }
    }
}

/// A step's and a bend's tables, for one quality.
#[derive(Debug)]
pub struct Kernel {
    step: Table,
    bend: Table,
    curve: Table,
    third: Table,
}

/// How each quality's low pass is drawn: where it stops passing, as a share
/// of its own rate, and the window's beta.
fn design(q: Quality) -> (f64, f64) {
    match q {
        Quality::Eco => (0.45, 8.0),
        Quality::Good => (0.30, 8.0),
        Quality::Best => (0.20, 8.0),
    }
}

/// The modified Bessel function of the first kind, order zero, for the
/// Kaiser window.
fn bessel0(x: f64) -> f64 {
    let (mut sum, mut term, mut k) = (1.0, 1.0, 1.0);
    while term > 1e-12 * sum {
        term *= (x / (2.0 * k)) * (x / (2.0 * k));
        sum += term;
        k += 1.0;
    }
    sum
}

fn kernel(q: Quality) -> Kernel {
    let (fc, beta) = design(q);
    let half = DELAY as f64;
    // The impulse on a fine grid from −half to half, integrated twice.
    const FINE: usize = PHASES * 8;
    let n = TAPS * FINE;
    let dx = 1.0 / FINE as f64;
    let imp = |x: f64| {
        let s = 2.0 * fc * x;
        let sinc = if s.abs() < 1e-12 {
            1.0
        } else {
            (std::f64::consts::PI * s).sin() / (std::f64::consts::PI * s)
        };
        let w = (1.0 - (x / half) * (x / half)).max(0.0).sqrt();
        2.0 * fc * sinc * bessel0(beta * w) / bessel0(beta)
    };
    let mut step = vec![0.0f64; n + 1];
    let mut acc = 0.0;
    for (i, s) in step.iter_mut().enumerate().skip(1) {
        let x0 = -half + (i - 1) as f64 * dx;
        acc += 0.5 * (imp(x0) + imp(x0 + dx)) * dx;
        *s = acc;
    }
    let total = acc;
    // What is added: the band-limited step less the naive one.
    let resid: Vec<f64> = (0..=n)
        .map(|i| {
            let x = -half + i as f64 * dx;
            step[i] / total - if x >= 0.0 { 1.0 } else { 0.0 }
        })
        .collect();
    let integral = |of: &[f64]| {
        let mut out = vec![0.0f64; n + 1];
        let mut acc = 0.0;
        for i in 1..=n {
            acc += 0.5 * (of[i - 1] + of[i]) * dx;
            out[i] = acc;
        }
        out
    };
    let bend = integral(&resid);
    // Further in, a low pass moves a curve as well as rounding its corner
    // (by its second moment): that part is a band-limited step, taken out so
    // that what is added is nothing again after the corner.
    let settled = |mut v: Vec<f64>| {
        let last = v[n];
        for (x, s) in v.iter_mut().zip(&step) {
            *x -= last * s / total;
        }
        v
    };
    let curve = settled(integral(&bend));
    let third = settled(integral(&curve));
    // Tap `j` of a corner `p / PHASES` before the newest sample sits at
    // x = j − half + p / PHASES from it. Which side of the step a tap is on
    // goes by the tap, not by x: at p = PHASES the tap before the newest
    // sample is at x = 0, and is still before the step.
    let table = |f: &dyn Fn(usize, usize) -> f64| {
        let mut v = vec![0.0f32; (PHASES + 1) * TAPS];
        for p in 0..=PHASES {
            for j in 0..TAPS {
                let i = (j * FINE + p * (FINE / PHASES)).min(n);
                v[p * TAPS + j] = f(i, j) as f32;
            }
        }
        Table { v }
    };
    let after = |j: usize| if j >= DELAY { 1.0 } else { 0.0 };
    Kernel {
        step: table(&|i, j| step[i] / total - after(j)),
        bend: table(&|i, _| bend[i]),
        curve: table(&|i, _| curve[i]),
        third: table(&|i, _| third[i]),
    }
}

/// The three kernels, made the first time any oscillator is.
pub fn kernels() -> &'static [Kernel; 3] {
    static K: OnceLock<[Kernel; 3]> = OnceLock::new();
    K.get_or_init(|| Quality::ALL.map(kernel))
}

/// One wave's last few samples, which corners are still being added to.
#[derive(Clone, Debug)]
pub struct Edges {
    ring: [f32; RING],
    /// The slot of the newest sample.
    now: usize,
}

impl Default for Edges {
    fn default() -> Self {
        Self {
            ring: [0.0; RING],
            now: 0,
        }
    }
}

impl Edges {
    /// A jump of `height` in the wave `ago` samples before the newest (0 to 1).
    /// The newest sample already holds the value after it.
    #[inline]
    pub fn step(&mut self, k: &Kernel, ago: f32, height: f32) {
        self.add(&k.step, ago, height);
    }

    /// A jump of `change` in the slope, in value per sample.
    #[inline]
    pub fn bend(&mut self, k: &Kernel, ago: f32, change: f32) {
        self.add(&k.bend, ago, change);
    }

    /// A jump of `change` in the curve (the slope's slope), in value per
    /// sample squared. A wave made of curves, not straight pieces, has its
    /// spectrum in these as well.
    #[inline]
    pub fn curve(&mut self, k: &Kernel, ago: f32, change: f32) {
        self.add(&k.curve, ago, change);
    }

    /// A jump of `change` in the curve's slope, per sample cubed.
    #[inline]
    pub fn third(&mut self, k: &Kernel, ago: f32, change: f32) {
        self.add(&k.third, ago, change);
    }

    #[inline]
    fn add(&mut self, t: &Table, ago: f32, h: f32) {
        let mut taps = [0.0; TAPS];
        t.taps(ago, &mut taps);
        // Tap 0 is `DELAY` samples before the newest one.
        let first = self.now.wrapping_sub(DELAY);
        for (j, v) in taps.iter().enumerate() {
            self.ring[first.wrapping_add(j) & (RING - 1)] += h * v;
        }
    }

    /// Writes the newest naive sample and gives back the one `DELAY` before it,
    /// finished.
    #[inline]
    pub fn push(&mut self, naive: f32) -> f32 {
        self.ring[self.now & (RING - 1)] += naive;
        let out_at = self.now.wrapping_sub(DELAY) & (RING - 1);
        let out = self.ring[out_at];
        self.ring[out_at] = 0.0;
        self.now = self.now.wrapping_add(1);
        out
    }

    /// Silence, at once.
    pub fn clear(&mut self) {
        self.ring = [0.0; RING];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_band_limited_step_settles_on_the_step() {
        for k in kernels() {
            // Far before a corner nothing is added, far after the step is whole.
            let mut taps = [0.0; TAPS];
            k.step.taps(0.5, &mut taps);
            assert!(taps[0].abs() < 1e-3 && taps[TAPS - 1].abs() < 1e-3);
            k.bend.taps(0.5, &mut taps);
            assert!(taps[0].abs() < 1e-3 && taps[TAPS - 1].abs() < 1e-3);
            for t in [&k.curve, &k.third] {
                t.taps(0.5, &mut taps);
                assert!(
                    taps[0].abs() < 1e-3 && taps[TAPS - 1].abs() < 1e-3,
                    "{taps:?}"
                );
            }
        }
    }

    #[test]
    fn a_square_made_of_steps_has_no_offset() {
        let k = &kernels()[1];
        let mut e = Edges::default();
        let mut sum = 0.0;
        let mut v = -1.0;
        for i in 0..4000 {
            if i % 37 == 0 {
                v = -v;
                e.step(k, 0.3, 2.0 * v);
            }
            sum += e.push(v);
        }
        assert!((sum / 4000.0f32).abs() < 0.02, "{sum}");
    }
}
