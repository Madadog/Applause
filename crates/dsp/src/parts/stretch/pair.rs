//! **Two sides in one transform**, read about a middle.
//!
//! One side is the real part and the other the imaginary, which gives the
//! spectra of both for the price of one; and what is wanted of them here never
//! needs them taken apart. With `x` the transform, the left side's bin `k` is in
//! `x[k]` and in `x[n − k]` both, and so is the right's. The sum over the two
//! sides of how loud they are is half the sum of the squares of those two. The
//! sum over the sides of one spectrum times the conjugate of another is a
//! line as short. And both sides are turned by an angle when `x[k]` is turned by
//! it one way and `x[n − k]` the other.
//!
//! That the sides are only ever looked at together is not a saving, it is the
//! point: both are turned alike, so what stood to the left stands to the left.

use crate::fft::Fft;
use crate::parts::wide::{on_path, Eight, Path};

/// A transform with its two halves apart.
#[derive(Clone, Default)]
pub struct Bins {
    pub re: Vec<f32>,
    pub im: Vec<f32>,
}

impl Bins {
    fn long(&mut self, n: usize) {
        self.re.resize(n, 0.0);
        self.im.resize(n, 0.0);
    }
}

/// Windows of one length, and the transform that goes with them.
#[derive(Clone)]
pub struct Lens {
    path: Path,
    fft: Fft,
    /// Hann's, which is nothing at its first sample and one in its middle.
    pub window: Vec<f32>,
}

impl Lens {
    pub fn new(n: usize) -> Self {
        Self::on(Path::best(), n)
    }

    pub(super) fn on(path: Path, n: usize) -> Self {
        let turn = std::f64::consts::TAU / n as f64;
        Self {
            path,
            fft: Fft::new(n),
            window: (0..n)
                .map(|i| (0.5 - 0.5 * (turn * i as f64).cos()) as f32)
                .collect(),
        }
    }

    pub fn size(&self) -> usize {
        self.window.len()
    }

    /// The spectrum of one or two `sides` seen through `window` with its middle
    /// at `middle`, by which its phases are counted. There is silence before
    /// the beginning and after the end.
    pub fn look(&mut self, sides: &[&[f32]], middle: i64, window: &[f32], to: &mut Bins) {
        let n = self.size();
        to.long(n);
        if sides.len() < 2 {
            to.im.fill(0.0);
        }
        for (side, out) in sides.iter().zip([&mut to.re, &mut to.im]) {
            read(side, middle - n as i64 / 2, window, out);
        }
        self.fft.forward(&mut to.re, &mut to.im);
    }

    /// Back from a spectrum to the samples about the middle, `n` times too loud,
    /// the first half of them after the second as [`look`](Self::look) takes them.
    pub fn back(&mut self, x: &mut Bins) {
        // A transform there of the two halves exchanged is one back.
        self.fft.forward(&mut x.im, &mut x.re);
    }

    /// Add how loud the two sides are together at each bin up to the middle one.
    pub fn power(&self, x: &Bins, to: &mut [f32]) {
        on_path!(self.path, power(x: &Bins, to: &mut [f32]));
    }

    /// Add `z` times the conjugate of `x`, summed over the two sides.
    pub fn against(&self, z: &Bins, x: &Bins, to: &mut Bins) {
        on_path!(self.path, against(z: &Bins, x: &Bins, to: &mut Bins));
    }

    /// Turn both sides by the angle whose cosine and sine are in `by`.
    pub fn turn(&self, x: &mut Bins, by: &Bins) {
        on_path!(self.path, turn(x: &mut Bins, by: &Bins));
    }
}

/// `n` samples of `side` from `from` on, through a window, so that the middle comes
/// first and what is before it at the end.
fn read(side: &[f32], from: i64, window: &[f32], out: &mut [f32]) {
    let half = window.len() / 2;
    let (late, early) = out.split_at_mut(half);
    let (first, second) = window.split_at(half);
    for (from, window, out) in [(from, first, early), (from + half as i64, second, late)] {
        // What there is of it, and silence for the rest.
        let begin = (-from).clamp(0, half as i64) as usize;
        let end = (side.len() as i64 - from).clamp(begin as i64, half as i64) as usize;
        out[..begin].fill(0.0);
        out[end..].fill(0.0);
        if begin < end {
            let there = &side[(from + begin as i64) as usize..][..end - begin];
            for ((out, x), w) in out[begin..end]
                .iter_mut()
                .zip(there)
                .zip(&window[begin..end])
            {
                *out = x * w;
            }
        }
    }
}

#[inline(always)]
fn power<E: Eight>(x: &Bins, to: &mut [f32]) {
    let n = x.re.len();
    let h = n / 2;
    let one = |k: usize| x.re[k] * x.re[k] + x.im[k] * x.im[k];
    to[0] += one(0);
    to[h] += one(h);
    let up = x.re[1..h].iter().zip(&x.im[1..h]);
    let down = x.re[h + 1..].iter().rev().zip(x.im[h + 1..].iter().rev());
    for ((to, (a, b)), (c, d)) in to[1..h].iter_mut().zip(up).zip(down) {
        *to += 0.5 * ((a * a + b * b) + (c * c + d * d));
    }
}

#[inline(always)]
fn against<E: Eight>(z: &Bins, x: &Bins, to: &mut Bins) {
    let n = x.re.len();
    let h = n / 2;
    for k in [0, h] {
        // Both sides are real there.
        to.re[k] += z.re[k] * x.re[k] + z.im[k] * x.im[k];
    }
    let (zr, zi, xr, xi) = (&z.re[1..h], &z.im[1..h], &x.re[1..h], &x.im[1..h]);
    let (yr, yi, wr, wi) = (
        &z.re[h + 1..],
        &z.im[h + 1..],
        &x.re[h + 1..],
        &x.im[h + 1..],
    );
    let (tr, ti) = (&mut to.re[1..h], &mut to.im[1..h]);
    let m = h - 1;
    assert!([zr, zi, xr, xi, yr, yi, wr, wi]
        .iter()
        .all(|v| v.len() == m));
    assert!(tr.len() == m && ti.len() == m);
    for i in 0..m {
        let j = m - 1 - i;
        let re = (zr[i] * xr[i] + zi[i] * xi[i]) + (yr[j] * wr[j] + yi[j] * wi[j]);
        let im = (zi[i] * xr[i] - zr[i] * xi[i]) + (yr[j] * wi[j] - yi[j] * wr[j]);
        tr[i] += 0.5 * re;
        ti[i] += 0.5 * im;
    }
}

#[inline(always)]
fn turn<E: Eight>(x: &mut Bins, by: &Bins) {
    let n = x.re.len();
    let h = n / 2;
    for k in [0, h] {
        // What is real stays real: as much of it as points that way.
        x.re[k] *= by.re[k];
        x.im[k] *= by.re[k];
    }
    let m = h - 1;
    let (cos, sin) = (&by.re[1..h], &by.im[1..h]);
    let (ur, dr) = x.re.split_at_mut(h);
    let (ui, di) = x.im.split_at_mut(h);
    let (ur, ui, dr, di) = (&mut ur[1..], &mut ui[1..], &mut dr[1..], &mut di[1..]);
    assert!(ur.len() == m && ui.len() == m && dr.len() == m && di.len() == m);
    assert!(cos.len() == m && sin.len() == m);
    for i in 0..m {
        let (r, j) = (ur[i], ui[i]);
        ur[i] = r * cos[i] - j * sin[i];
        ui[i] = r * sin[i] + j * cos[i];
    }
    for i in 0..m {
        let (c, s) = (cos[m - 1 - i], sin[m - 1 - i]);
        let (r, j) = (dr[i], di[i]);
        dr[i] = r * c + j * s;
        di[i] = j * c - r * s;
    }
}
