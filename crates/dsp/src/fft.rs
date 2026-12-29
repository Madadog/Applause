//! **A Fourier transform**, small enough to read: complex, forward, powers of
//! two, and no dependency.
//!
//! Stockham's arrangement in steps of four. Each pass reads one buffer and
//! writes the other, with the reordering done on the way, so there is no
//! bit-reversal and the inner loop is a straight run over two arrays, eight
//! numbers at once ([`crate::parts::wide`]). In the first two passes there are
//! only one and four numbers to a step, so there it is steps that go side by
//! side. What comes out is the same to the bit however many go at once. 8192
//! points take some 20 µs.
//!
//! For real signals feed **two at once**, one as the real part and one as the
//! imaginary: that is how [`crate::spectrum`] reads a stereo pair for the
//! price of one transform. Where there is only one, [`Real`] takes half the time.

use std::f64::consts::TAU;
use std::ops::{Add, Mul, Sub};

use crate::parts::wide::{on_path, Eight, Path};

/// A transform of one size, with its twiddles worked out.
#[derive(Clone)]
pub struct Fft {
    path: Path,
    n: usize,
    /// For each pass of four, `[w, w², w³]` at each step, flattened.
    passes: Vec<Vec<[f32; 6]>>,
    /// Those of the first two passes, each of the six by itself, and one for
    /// every number in a step.
    long: [[Vec<f32>; 6]; 2],
    re: Vec<f32>,
    im: Vec<f32>,
}

impl Fft {
    /// For `n` points, which must be a power of two and at least 2.
    pub fn new(n: usize) -> Self {
        assert!(n.is_power_of_two() && n >= 2, "{n} points");
        let mut passes: Vec<Vec<[f32; 6]>> = Vec::new();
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
        let long = std::array::from_fn(|k| {
            let steps = passes.get(k).map_or(&[][..], |p| &p[..]);
            let each = [1, 4][k];
            std::array::from_fn(|j| {
                (steps.iter())
                    .flat_map(|w| std::iter::repeat_n(w[j], each))
                    .collect()
            })
        });
        Self {
            path: Path::best(),
            n,
            passes,
            long,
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
        self.on(self.path, re, im);
    }

    fn on(&mut self, path: Path, re: &mut [f32], im: &mut [f32]) {
        assert!(re.len() == self.n && im.len() == self.n);
        let fft = self;
        on_path!(
            path,
            transform(fft: &mut Fft, re: &mut [f32], im: &mut [f32])
        );
    }
}

#[inline(always)]
fn transform<E: Eight>(fft: &mut Fft, re: &mut [f32], im: &mut [f32]) {
    let mut stride = 1;
    let mut flipped = false;
    for (k, pass) in fft.passes.iter().enumerate() {
        let (xr, xi, yr, yi) = match flipped {
            false => (&*re, &*im, &mut fft.re[..], &mut fft.im[..]),
            true => (&fft.re[..], &fft.im[..], &mut *re, &mut *im),
        };
        match fft.long.get(k) {
            Some(w) if pass.len() * stride >= 8 => short::<E>(w, stride, xr, xi, yr, yi),
            _ => four::<E>(pass, stride, xr, xi, yr, yi),
        }
        flipped = !flipped;
        stride *= 4;
    }
    if stride < fft.n {
        match flipped {
            false => two(re, im, &mut fft.re, &mut fft.im),
            true => two(&fft.re, &fft.im, re, im),
        }
        flipped = !flipped;
    }
    if flipped {
        re.copy_from_slice(&fft.re);
        im.copy_from_slice(&fft.im);
    }
}

/// Four numbers in, the sums they come to and `[w, w², w³]` with them out: the
/// four as `[real, imaginary]`.
#[inline(always)]
fn turned<T>([a, b, c, d]: [[T; 2]; 4], w: [T; 6]) -> [[T; 2]; 4]
where
    T: Copy + Add<Output = T> + Sub<Output = T> + Mul<Output = T>,
{
    let (sr, si) = (a[0] + c[0], a[1] + c[1]);
    let (tr, ti) = (a[0] - c[0], a[1] - c[1]);
    let (ur, ui) = (b[0] + d[0], b[1] + d[1]);
    // i·(b − d)
    let (vr, vi) = (d[1] - b[1], b[0] - d[0]);
    let by = |r: T, i: T, k: usize| [r * w[k] - i * w[k + 1], r * w[k + 1] + i * w[k]];
    [
        [sr + ur, si + ui],
        by(tr - vr, ti - vi, 0),
        by(sr - ur, si - ui, 2),
        by(tr + vr, ti + vi, 4),
    ]
}

/// One pass of four: `s` interleaved transforms, a quarter done.
#[inline(always)]
fn four<E: Eight>(
    pass: &[[f32; 6]],
    s: usize,
    xr: &[f32],
    xi: &[f32],
    yr: &mut [f32],
    yi: &mut [f32],
) {
    let quarter = pass.len() * s;
    for (p, w) in pass.iter().enumerate() {
        let at = p * s;
        let from: [[&[f32]; 2]; 4] =
            std::array::from_fn(|k| [xr, xi].map(|x| &x[k * quarter + at..][..s]));
        let (yr, yi) = (&mut yr[4 * at..][..4 * s], &mut yi[4 * at..][..4 * s]);
        let mut q = 0;
        while q + 8 <= s {
            // Not `map`, which the compiler does not always take into the loop.
            let eight = |x: &[f32]| E::of(x[q..].first_chunk().unwrap());
            let [a, b, c, d] = from;
            let x = [
                [eight(a[0]), eight(a[1])],
                [eight(b[0]), eight(b[1])],
                [eight(c[0]), eight(c[1])],
                [eight(d[0]), eight(d[1])],
            ];
            for (k, [r, i]) in turned(x, w.map(E::all)).into_iter().enumerate() {
                r.put(yr[k * s + q..].first_chunk_mut().unwrap());
                i.put(yi[k * s + q..].first_chunk_mut().unwrap());
            }
            q += 8;
        }
        for q in q..s {
            let x = from.map(|x| x.map(|x| x[q]));
            for (k, [r, i]) in turned(x, *w).into_iter().enumerate() {
                (yr[k * s + q], yi[k * s + q]) = (r, i);
            }
        }
    }
}

/// The same where a step is one number or four: eight steps or two at once.
/// `w` has a number for each there is, a whole number of eights.
#[inline(always)]
fn short<E: Eight>(
    w: &[Vec<f32>; 6],
    s: usize,
    xr: &[f32],
    xi: &[f32],
    yr: &mut [f32],
    yi: &mut [f32],
) {
    let quarter = w[0].len();
    let eight = |x: &[f32], at: usize| E::of(x[at..].first_chunk().unwrap());
    let out = (yr.as_chunks_mut::<32>().0.iter_mut()).zip(yi.as_chunks_mut::<32>().0);
    for (at, (yr, yi)) in (0..quarter).step_by(8).zip(out) {
        let x = std::array::from_fn(|k| [xr, xi].map(|x| eight(x, k * quarter + at)));
        let y = turned(x, std::array::from_fn(|k| eight(&w[k], at)));
        if s == 1 {
            // The four of each step are next to each other.
            let [a, b, c, d] = y;
            let rows = E::turned([a[0], b[0], c[0], d[0], a[1], b[1], c[1], d[1]]);
            for (row, k) in rows.into_iter().zip((0..32).step_by(4)) {
                let row = row.each();
                yr[k..k + 4].copy_from_slice(&row[..4]);
                yi[k..k + 4].copy_from_slice(&row[4..]);
            }
        } else {
            for ([r, i], k) in y.into_iter().zip((0..16).step_by(4)) {
                for (y, x) in [(&mut *yr, r.each()), (&mut *yi, i.each())] {
                    y[k..k + 4].copy_from_slice(&x[..4]);
                    y[k + 16..k + 20].copy_from_slice(&x[4..]);
                }
            }
        }
    }
}

/// The last pass, where the size is twice a power of four.
#[inline(always)]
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

/// A transform of a sound with nothing imaginary in it, by one of half the size:
/// every second sample as the real part, and the ones between as the imaginary.
pub struct Real {
    half: Fft,
    /// How far each frequency has turned from one sample to the next.
    turns: [Vec<f32>; 2],
    re: Vec<f32>,
    im: Vec<f32>,
}

impl Real {
    /// For `n` samples, which must be a power of two and at least 4.
    pub fn new(n: usize) -> Self {
        let half = Fft::new(n / 2);
        let turn = |k: usize| -TAU * k as f64 / n as f64;
        Self {
            half,
            turns: [
                (0..=n / 2).map(|k| turn(k).cos() as f32).collect(),
                (0..=n / 2).map(|k| turn(k).sin() as f32).collect(),
            ],
            re: vec![0.0; n / 2 + 1],
            im: vec![0.0; n / 2 + 1],
        }
    }

    /// What is in `x` from nothing up to half the rate, both of them with it:
    /// one more than half as many as there are samples. The rest are the same
    /// ones mirrored.
    pub fn forward(&mut self, x: &[f32], re: &mut [f32], im: &mut [f32]) {
        let half = self.half.size();
        assert!(x.len() == 2 * half && re.len() == half + 1 && im.len() == half + 1);
        for ((x, r), i) in x
            .as_chunks::<2>()
            .0
            .iter()
            .zip(&mut self.re)
            .zip(&mut self.im)
        {
            (*r, *i) = (x[0], x[1]);
        }
        self.half
            .forward(&mut self.re[..half], &mut self.im[..half]);
        (self.re[half], self.im[half]) = (self.re[0], self.im[0]);
        let (from, turns) = ([&self.re[..], &self.im[..]], &self.turns);
        on_path!(
            self.half.path,
            parted(from: [&[f32]; 2], turns: &[Vec<f32>; 2], re: &mut [f32], im: &mut [f32])
        );
    }

    /// The way back, `n` times too loud: from as many as
    /// [`forward`](Self::forward) gives.
    pub fn back(&mut self, re: &[f32], im: &[f32], x: &mut [f32]) {
        let half = self.half.size();
        assert!(x.len() == 2 * half && re.len() == half + 1 && im.len() == half + 1);
        let (from, turns) = ([re, im], &self.turns);
        let (to_re, to_im) = (&mut self.re[..], &mut self.im[..]);
        on_path!(
            self.half.path,
            joined(from: [&[f32]; 2], turns: &[Vec<f32>; 2], to_re: &mut [f32], to_im: &mut [f32])
        );
        // The same transform with the two parts changed over is the way back.
        self.half
            .forward(&mut self.im[..half], &mut self.re[..half]);
        for ((x, r), i) in x
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .zip(&self.re)
            .zip(&self.im)
        {
            *x = [*r, *i];
        }
    }
}

/// What the one transform of both halves is, told apart into that of each and
/// put together as that of all.
// `E` says which machine this copy is for.
#[allow(clippy::extra_unused_type_parameters)]
#[inline(always)]
fn parted<E: Eight>(from: [&[f32]; 2], turns: &[Vec<f32>; 2], re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let ([r, i], [c, s]) = (from.map(|x| &x[..n]), [&turns[0][..n], &turns[1][..n]]);
    let im = &mut im[..n];
    for k in 0..n {
        let m = n - 1 - k;
        let (ar, ai) = (0.5 * (r[k] + r[m]), 0.5 * (i[k] - i[m]));
        let (br, bi) = (0.5 * (i[k] + i[m]), 0.5 * (r[m] - r[k]));
        re[k] = ar + (br * c[k] - bi * s[k]);
        im[k] = ai + (br * s[k] + bi * c[k]);
    }
}

/// And the other way about.
// `E` says which machine this copy is for.
#[allow(clippy::extra_unused_type_parameters)]
#[inline(always)]
fn joined<E: Eight>(from: [&[f32]; 2], turns: &[Vec<f32>; 2], re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let ([r, i], [c, s]) = (from.map(|x| &x[..n]), [&turns[0][..n], &turns[1][..n]]);
    let im = &mut im[..n];
    for k in 0..n {
        let m = n - 1 - k;
        let (ar, ai) = (r[k] + r[m], i[k] - i[m]);
        let (dr, di) = (r[k] - r[m], i[k] + i[m]);
        // Turned back, and then a quarter on.
        let (br, bi) = (dr * c[k] + di * s[k], di * c[k] - dr * s[k]);
        re[k] = ar - bi;
        im[k] = ai + br;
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
    fn however_many_go_at_once_it_is_the_same_to_the_bit() {
        for bits in 1..=12 {
            let n = 1 << bits;
            let x = |by: f32| -> Vec<f32> { (0..n).map(|k| (k as f32 * by).sin()).collect() };
            let mut one: Option<[Vec<f32>; 2]> = None;
            for path in Path::all() {
                let [mut re, mut im] = [x(1.7), x(2.9)];
                Fft::new(n).on(path, &mut re, &mut im);
                match &one {
                    None => one = Some([re, im]),
                    Some(one) => assert_eq!(*one, [re, im], "{path:?}, {n} points"),
                }
            }
        }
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

    #[test]
    fn a_real_sound_by_half_the_transform_is_the_same_and_comes_back() {
        for bits in 2..=11 {
            let n = 1 << bits;
            let x: Vec<f32> = (0..n).map(|k| (k as f32 * k as f32 * 0.37).sin()).collect();
            let (mut re, mut im) = (x.clone(), vec![0.0; n]);
            Fft::new(n).forward(&mut re, &mut im);
            let mut real = Real::new(n);
            let (mut a, mut b) = (vec![0.0; n / 2 + 1], vec![0.0; n / 2 + 1]);
            real.forward(&x, &mut a, &mut b);
            for k in 0..=n / 2 {
                let off = (re[k] - a[k]).abs() + (im[k] - b[k]).abs();
                assert!(off < 1e-6 * n as f32, "{n} points, bin {k}: off by {off}");
            }
            let mut y = vec![0.0; n];
            real.back(&a, &b, &mut y);
            for (x, y) in x.iter().zip(&y) {
                assert!((x - y / n as f32).abs() < 1e-6, "{n} points: {x} and {y}");
            }
        }
    }
}
