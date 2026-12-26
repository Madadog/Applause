//! **The transform the convolution is made of**: [`crate::fft`]'s arrangement,
//! with two differences. A pass can be done a piece at a time, because the
//! large ones are spread over many blocks of sound; and the inner loops are
//! written eight numbers at a time, and compiled a second time for processors
//! that have registers that wide.
//!
//! Both ways do the same sums in the same order, none of them fused, so they
//! give the same bits: a song is the same on every machine.

use std::f64::consts::TAU;

/// Eight numbers side by side.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C, align(32))]
pub struct V(pub [f32; 8]);

/// Which of the two ways to go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lanes {
    /// Whatever the compiler makes of it for any machine.
    Plain,
    /// Registers of eight.
    Wide,
}

impl Lanes {
    /// The best this machine has. To be asked once, off the audio thread.
    pub fn here() -> Self {
        #[cfg(target_arch = "x86_64")]
        if is_x86_feature_detected!("avx2") {
            return Lanes::Wide;
        }
        Lanes::Plain
    }
}

/// A function that is also compiled for registers of eight, and the choice
/// between the two.
macro_rules! both_ways {
    ($(#[$doc:meta])* $vis:vis fn $name:ident / $wide:ident / $body:ident ( $($arg:ident : $ty:ty),* $(,)? )) => {
        $(#[$doc])*
        #[allow(clippy::too_many_arguments)]
        #[inline]
        $vis fn $name(lanes: Lanes, $($arg: $ty),*) {
            #[cfg(target_arch = "x86_64")]
            if lanes == Lanes::Wide {
                // SAFETY: `Lanes::Wide` is only ever made by `Lanes::here`,
                // which asked whether the processor has these.
                return unsafe { $wide($($arg),*) };
            }
            let _ = lanes;
            $body($($arg),*)
        }

        #[cfg(target_arch = "x86_64")]
        #[allow(clippy::too_many_arguments)]
        #[target_feature(enable = "avx2")]
        fn $wide($($arg: $ty),*) {
            $body($($arg),*)
        }
    };
}
pub(super) use both_ways;

#[inline(always)]
fn eight(x: &[f32], at: usize) -> [f32; 8] {
    x[at..at + 8].try_into().expect("eight of them")
}

#[inline(always)]
fn put(y: &mut [f32], at: usize, v: [f32; 8]) {
    y[at..at + 8].copy_from_slice(&v);
}

/// A transform of one size: only its twiddles, so that any number of
/// convolutions can share it.
pub struct Fourier {
    n: usize,
    passes: Vec<Pass>,
}

struct Pass {
    /// How many transforms are interleaved.
    stride: usize,
    /// `w`, `w²` and `w³` at each step, real and imaginary parts apart.
    w: [Vec<f32>; 6],
}

/// A real and an imaginary part.
pub type Pair = [Vec<f32>; 2];

impl Fourier {
    /// For `n` points: a power of two, 64 or more.
    pub fn new(n: usize) -> Self {
        assert!(n.is_power_of_two() && n >= 64, "{n} points");
        let mut passes = Vec::new();
        let (mut len, mut stride) = (n, 1);
        while len >= 4 {
            let mut w: [Vec<f32>; 6] = Default::default();
            for p in 0..len / 4 {
                for (m, w) in w.chunks_exact_mut(2).enumerate() {
                    let a = -TAU * (p * (m + 1)) as f64 / len as f64;
                    w[0].push(a.cos() as f32);
                    w[1].push(a.sin() as f32);
                }
            }
            passes.push(Pass { stride, w });
            len /= 4;
            stride *= 4;
        }
        Self { n, passes }
    }

    pub fn size(&self) -> usize {
        self.n
    }

    /// How many passes a transform takes; which of two buffers it ends in is
    /// whether that is odd.
    pub fn passes(&self) -> usize {
        self.passes.len() + usize::from(self.has_two())
    }

    /// Whether the last pass is one of two, the size not being a power of four.
    fn has_two(&self) -> bool {
        self.n.trailing_zeros() % 2 == 1
    }

    /// A pass is this many steps, and can be done from any multiple of 16 to
    /// any other.
    pub fn steps(&self) -> usize {
        self.n / 4
    }

    /// Steps `from` to `to` of pass `i`, out of `x` and into `y`. Give the
    /// imaginary part first, in both, for the transform back (times `n`).
    pub fn pass(
        &self,
        lanes: Lanes,
        i: usize,
        steps: std::ops::Range<usize>,
        x: [&[f32]; 2],
        y: [&mut [f32]; 2],
    ) {
        let n = self.n;
        let ([xr, xi], [yr, yi]) = (x, y);
        let (xr, xi, yr, yi) = (&xr[..n], &xi[..n], &mut yr[..n], &mut yi[..n]);
        let (from, to) = (steps.start, steps.end);
        match self.passes.get(i) {
            Some(pass) => match pass.stride {
                1 => first(lanes, &pass.w, from, to, xr, xi, yr, yi),
                4 => second(lanes, &pass.w, from, to, xr, xi, yr, yi),
                s => later(lanes, &pass.w, s, from, to, xr, xi, yr, yi),
            },
            None => two(lanes, 2 * from, 2 * to, xr, xi, yr, yi),
        }
    }

    /// All of it: `x` is transformed, through `spare`, and is where the answer
    /// is afterwards.
    pub fn forward(&self, lanes: Lanes, x: &mut Pair, spare: &mut Pair) {
        for i in 0..self.passes() {
            let [xr, xi] = &*x;
            let [yr, yi] = &mut *spare;
            self.pass(lanes, i, 0..self.steps(), [xr, xi], [yr, yi]);
            std::mem::swap(x, spare);
        }
    }

    /// And back, `n` times as loud.
    pub fn back(&self, lanes: Lanes, x: &mut Pair, spare: &mut Pair) {
        x.swap(0, 1);
        self.forward(lanes, x, spare);
        x.swap(0, 1);
    }
}

type Twiddles = [Vec<f32>; 6];

/// Four numbers into four, and three of them turned.
#[inline(always)]
fn butterfly<const L: usize>(x: [[f32; L]; 8], w: [[f32; L]; 6]) -> [[f32; L]; 8] {
    let [ar, ai, br, bi, cr, ci, dr, di] = x;
    let mut y = [[0.0f32; L]; 8];
    for k in 0..L {
        let (sr, si) = (ar[k] + cr[k], ai[k] + ci[k]);
        let (tr, ti) = (ar[k] - cr[k], ai[k] - ci[k]);
        let (ur, ui) = (br[k] + dr[k], bi[k] + di[k]);
        // i·(b − d)
        let (vr, vi) = (di[k] - bi[k], br[k] - dr[k]);
        y[0][k] = sr + ur;
        y[1][k] = si + ui;
        let (r, i) = (tr - vr, ti - vi);
        y[2][k] = r * w[0][k] - i * w[1][k];
        y[3][k] = r * w[1][k] + i * w[0][k];
        let (r, i) = (sr - ur, si - ui);
        y[4][k] = r * w[2][k] - i * w[3][k];
        y[5][k] = r * w[3][k] + i * w[2][k];
        let (r, i) = (tr + vr, ti + vi);
        y[6][k] = r * w[4][k] - i * w[5][k];
        y[7][k] = r * w[5][k] + i * w[4][k];
    }
    y
}

both_ways! {
    /// The first pass: every step has a twiddle of its own.
    fn first / first_wide / first_body(w: &Twiddles, from: usize, to: usize,
        xr: &[f32], xi: &[f32], yr: &mut [f32], yi: &mut [f32])
}

#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn first_body(
    w: &Twiddles,
    from: usize,
    to: usize,
    xr: &[f32],
    xi: &[f32],
    yr: &mut [f32],
    yi: &mut [f32],
) {
    let quarter = xr.len() / 4;
    for p in (from..to).step_by(8) {
        let x = std::array::from_fn(|j| {
            let part = if j % 2 == 0 { xr } else { xi };
            eight(part, p + j / 2 * quarter)
        });
        let w = std::array::from_fn(|j| eight(&w[j], p));
        let y = butterfly(x, w);
        let (yr, yi) = (&mut yr[4 * p..][..32], &mut yi[4 * p..][..32]);
        for k in 0..8 {
            for j in 0..4 {
                yr[4 * k + j] = y[2 * j][k];
                yi[4 * k + j] = y[2 * j + 1][k];
            }
        }
    }
}

both_ways! {
    /// The second: four at a time have the same.
    fn second / second_wide / second_body(w: &Twiddles, from: usize, to: usize,
        xr: &[f32], xi: &[f32], yr: &mut [f32], yi: &mut [f32])
}

#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn second_body(
    w: &Twiddles,
    from: usize,
    to: usize,
    xr: &[f32],
    xi: &[f32],
    yr: &mut [f32],
    yi: &mut [f32],
) {
    let quarter = xr.len() / 4;
    // Two steps, eight numbers, at a time.
    for at in (from..to).step_by(8) {
        let p = at / 4;
        let x = std::array::from_fn(|j| {
            let part = if j % 2 == 0 { xr } else { xi };
            eight(part, at + j / 2 * quarter)
        });
        let w = std::array::from_fn(|j| {
            let (a, b) = (w[j][p], w[j][p + 1]);
            [a, a, a, a, b, b, b, b]
        });
        let y = butterfly(x, w);
        let (yr, yi) = (&mut yr[4 * at..][..32], &mut yi[4 * at..][..32]);
        for j in 0..4 {
            yr[4 * j..][..4].copy_from_slice(&y[2 * j][..4]);
            yr[16 + 4 * j..][..4].copy_from_slice(&y[2 * j][4..]);
            yi[4 * j..][..4].copy_from_slice(&y[2 * j + 1][..4]);
            yi[16 + 4 * j..][..4].copy_from_slice(&y[2 * j + 1][4..]);
        }
    }
}

both_ways! {
    /// The rest, where sixteen or more have the same.
    fn later / later_wide / later_body(w: &Twiddles, s: usize, from: usize, to: usize,
        xr: &[f32], xi: &[f32], yr: &mut [f32], yi: &mut [f32])
}

#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn later_body(
    w: &Twiddles,
    s: usize,
    from: usize,
    to: usize,
    xr: &[f32],
    xi: &[f32],
    yr: &mut [f32],
    yi: &mut [f32],
) {
    let quarter = xr.len() / 4;
    let mut at = from;
    while at < to {
        let p = at / s;
        let until = ((p + 1) * s).min(to);
        let w = std::array::from_fn(|j| [w[j][p]; 8]);
        // Where the first of the four that come of this goes.
        let base = 3 * p * s;
        while at < until {
            let x = std::array::from_fn(|j| {
                let part = if j % 2 == 0 { xr } else { xi };
                eight(part, at + j / 2 * quarter)
            });
            let y = butterfly(x, w);
            for j in 0..4 {
                put(yr, base + at + j * s, y[2 * j]);
                put(yi, base + at + j * s, y[2 * j + 1]);
            }
            at += 8;
        }
    }
}

both_ways! {
    /// The last, where the size is twice a power of four.
    fn two / two_wide / two_body(from: usize, to: usize,
        xr: &[f32], xi: &[f32], yr: &mut [f32], yi: &mut [f32])
}

#[inline(always)]
fn two_body(from: usize, to: usize, xr: &[f32], xi: &[f32], yr: &mut [f32], yi: &mut [f32]) {
    let half = xr.len() / 2;
    for (x, y) in [(xr, yr), (xi, yi)] {
        let ((a, b), (sum, diff)) = (x.split_at(half), y.split_at_mut(half));
        let (a, b) = (&a[from..to], &b[from..to]);
        let (sum, diff) = (&mut sum[from..to], &mut diff[from..to]);
        for q in 0..a.len() {
            sum[q] = a[q] + b[q];
            diff[q] = a[q] - b[q];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(n: usize, seed: u32) -> Vec<f32> {
        let mut x = seed;
        let mut next = || {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (x >> 8) as f32 / (1u32 << 23) as f32 - 1.0
        };
        (0..n).map(|_| next()).collect()
    }

    #[test]
    fn it_is_the_transform_and_there_and_back_is_where_it_was() {
        for bits in 6..=14 {
            let n = 1 << bits;
            let mut x = [noise(n, 1), noise(n, 2)];
            let was = x.clone();
            let (mut re, mut im) = (x[0].clone(), x[1].clone());
            crate::fft::Fft::new(n).forward(&mut re, &mut im);
            let mut spare = [vec![0.0; n], vec![0.0; n]];
            let f = Fourier::new(n);
            f.forward(Lanes::Plain, &mut x, &mut spare);
            for k in 0..n {
                let off = (x[0][k] - re[k]).abs().max((x[1][k] - im[k]).abs());
                assert!(off < 1e-3 * (n as f32).sqrt(), "{n} points, bin {k}: {off}");
            }
            f.back(Lanes::Plain, &mut x, &mut spare);
            for k in 0..n {
                assert!((x[0][k] / n as f32 - was[0][k]).abs() < 2e-6);
                assert!((x[1][k] / n as f32 - was[1][k]).abs() < 2e-6);
            }
        }
    }

    #[test]
    fn both_ways_and_in_any_pieces_it_is_the_same_bits() {
        if Lanes::here() == Lanes::Plain {
            return;
        }
        for n in [256usize, 2048, 8192] {
            let f = Fourier::new(n);
            let mut spare = [vec![0.0; n], vec![0.0; n]];
            let mut whole = [noise(n, 3), noise(n, 4)];
            let mut x = whole.clone();
            f.forward(Lanes::Plain, &mut whole, &mut spare);
            for i in 0..f.passes() {
                let mut at = 0;
                while at < f.steps() {
                    let to = (at + 16 * (1 + (at / 16) % 5)).min(f.steps());
                    let ([xr, xi], [yr, yi]) = (&x, &mut spare);
                    f.pass(Lanes::Wide, i, at..to, [xr, xi], [yr, yi]);
                    at = to;
                }
                std::mem::swap(&mut x, &mut spare);
            }
            for s in 0..2 {
                let same = |(a, b): (&f32, &f32)| a.to_bits() == b.to_bits();
                assert!(x[s].iter().zip(&whole[s]).all(same), "{n} points");
            }
        }
    }
}
