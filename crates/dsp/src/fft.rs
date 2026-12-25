//! **A Fourier transform**, small enough to read: complex, forward, powers of
//! two, and no dependency.
//!
//! Stockham's arrangement in steps of four. Each pass reads one buffer and
//! writes the other, with the reordering done on the way, so there is no
//! bit-reversal and the inner loop is a straight run over two arrays the
//! compiler can vectorise. 8192 points take some 40 µs.
//!
//! For real signals feed **two at once**, one as the real part and one as the
//! imaginary: that is how [`crate::spectrum`] reads a stereo pair for the
//! price of one transform.

use std::f64::consts::TAU;

/// A transform of one size, with its twiddles worked out.
pub struct Fft {
    n: usize,
    /// For each pass of four, `[w, w², w³]` at each step, flattened.
    passes: Vec<Vec<[f32; 6]>>,
    re: Vec<f32>,
    im: Vec<f32>,
}

impl Fft {
    /// For `n` points, which must be a power of two and at least 2.
    pub fn new(n: usize) -> Self {
        assert!(n.is_power_of_two() && n >= 2, "{n} points");
        let mut passes = Vec::new();
        let mut len = n;
        while len >= 4 {
            let w = |k: usize| {
                let a = -TAU * k as f64 / len as f64;
                (a.cos() as f32, a.sin() as f32)
            };
            let pass = (0..len / 4)
                .map(|p| {
                    let (a, b, c) = (w(p), w(2 * p), w(3 * p));
                    [a.0, a.1, b.0, b.1, c.0, c.1]
                })
                .collect();
            passes.push(pass);
            len /= 4;
        }
        Self {
            n,
            passes,
            re: vec![0.0; n],
            im: vec![0.0; n],
        }
    }

    /// How many points.
    pub fn size(&self) -> usize {
        self.n
    }

    /// Transform `re` and `im` in place. Both must be [`size`](Self::size)
    /// long.
    pub fn forward(&mut self, re: &mut [f32], im: &mut [f32]) {
        assert!(re.len() == self.n && im.len() == self.n);
        let mut stride = 1;
        let mut flipped = false;
        for pass in &self.passes {
            match flipped {
                false => four(pass, stride, re, im, &mut self.re, &mut self.im),
                true => four(pass, stride, &self.re, &self.im, re, im),
            }
            flipped = !flipped;
            stride *= 4;
        }
        if stride < self.n {
            match flipped {
                false => two(re, im, &mut self.re, &mut self.im),
                true => two(&self.re, &self.im, re, im),
            }
            flipped = !flipped;
        }
        if flipped {
            re.copy_from_slice(&self.re);
            im.copy_from_slice(&self.im);
        }
    }
}

/// One pass of four: `s` interleaved transforms, a quarter done.
fn four(pass: &[[f32; 6]], s: usize, xr: &[f32], xi: &[f32], yr: &mut [f32], yi: &mut [f32]) {
    let quarter = pass.len() * s;
    for (p, w) in pass.iter().enumerate() {
        let at = p * s;
        let (ar, ai) = (&xr[at..at + s], &xi[at..at + s]);
        let (br, bi) = (&xr[quarter + at..][..s], &xi[quarter + at..][..s]);
        let (cr, ci) = (&xr[2 * quarter + at..][..s], &xi[2 * quarter + at..][..s]);
        let (dr, di) = (&xr[3 * quarter + at..][..s], &xi[3 * quarter + at..][..s]);
        let (yr, yi) = (&mut yr[4 * at..][..4 * s], &mut yi[4 * at..][..4 * s]);
        let (y0r, yr) = yr.split_at_mut(s);
        let (y1r, yr) = yr.split_at_mut(s);
        let (y2r, y3r) = yr.split_at_mut(s);
        let (y0i, yi) = yi.split_at_mut(s);
        let (y1i, yi) = yi.split_at_mut(s);
        let (y2i, y3i) = yi.split_at_mut(s);
        for q in 0..s {
            let (sr, si) = (ar[q] + cr[q], ai[q] + ci[q]);
            let (tr, ti) = (ar[q] - cr[q], ai[q] - ci[q]);
            let (ur, ui) = (br[q] + dr[q], bi[q] + di[q]);
            // i·(b − d)
            let (vr, vi) = (di[q] - bi[q], br[q] - dr[q]);
            y0r[q] = sr + ur;
            y0i[q] = si + ui;
            let (r, i) = (tr - vr, ti - vi);
            y1r[q] = r * w[0] - i * w[1];
            y1i[q] = r * w[1] + i * w[0];
            let (r, i) = (sr - ur, si - ui);
            y2r[q] = r * w[2] - i * w[3];
            y2i[q] = r * w[3] + i * w[2];
            let (r, i) = (tr + vr, ti + vi);
            y3r[q] = r * w[4] - i * w[5];
            y3i[q] = r * w[5] + i * w[4];
        }
    }
}

/// The last pass, where the size is twice a power of four.
fn two(xr: &[f32], xi: &[f32], yr: &mut [f32], yi: &mut [f32]) {
    let half = xr.len() / 2;
    for (x, y) in [(xr, yr), (xi, yi)] {
        let ((a, b), (sum, diff)) = (x.split_at(half), y.split_at_mut(half));
        for q in 0..half {
            sum[q] = a[q] + b[q];
            diff[q] = a[q] - b[q];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The definition, to hold the fast one to.
    fn slow(re: &[f32], im: &[f32]) -> Vec<(f64, f64)> {
        let n = re.len();
        (0..n)
            .map(|k| {
                (0..n).fold((0.0, 0.0), |(r, i), j| {
                    let a = -TAU * (k * j % n) as f64 / n as f64;
                    let (x, y) = (f64::from(re[j]), f64::from(im[j]));
                    (r + x * a.cos() - y * a.sin(), i + x * a.sin() + y * a.cos())
                })
            })
            .collect()
    }

    #[test]
    fn it_is_the_transform_at_every_size() {
        let mut seed = 1u32;
        let mut noise = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / (1u32 << 23) as f32 - 1.0
        };
        for bits in 1..=9 {
            let n = 1 << bits;
            let mut re: Vec<f32> = (0..n).map(|_| noise()).collect();
            let mut im: Vec<f32> = (0..n).map(|_| noise()).collect();
            let want = slow(&re, &im);
            Fft::new(n).forward(&mut re, &mut im);
            for (k, (r, i)) in want.iter().enumerate() {
                let off = (f64::from(re[k]) - r).abs() + (f64::from(im[k]) - i).abs();
                assert!(off < 1e-3, "{n} points, bin {k}: off by {off}");
            }
        }
    }
}
