//! The arithmetic of [`engine`](super::engine), eight numbers at a time: taking
//! the spectra of two sides apart and putting them together, multiplying them,
//! and the part of the response that is multiplied out.

use super::engine::{Ir, HEAD};
use super::fourier::{both_ways, Lanes, V};

/// The spectra of the two sides of a piece of sound, eight bins at a time.
pub(super) type Bins = [V; 4];

/// The two halves of the transform of two real signals at once, twice as large
/// as they are.
pub(super) fn split(lanes: Lanes, x: [&[f32]; 2], out: &mut [Bins], from: usize, to: usize) {
    split_both(lanes, x[0], x[1], out, from, to);
}

both_ways! {
    fn split_both / split_wide / split_body(re: &[f32], im: &[f32], out: &mut [Bins],
        from: usize, to: usize)
}

#[inline(always)]
fn split_body(re: &[f32], im: &[f32], out: &mut [Bins], from: usize, to: usize) {
    let n = re.len();
    let half = n / 2;
    for (g, out) in out.iter_mut().enumerate().take(to).skip(from) {
        let k = 8 * g;
        let [lr, li, rr, ri] = out;
        if g > 0 && k + 8 <= half {
            let (a, b) = (&re[k..k + 8], &im[k..k + 8]);
            let (c, d) = (&re[n - k - 7..n - k + 1], &im[n - k - 7..n - k + 1]);
            for j in 0..8 {
                lr.0[j] = a[j] + c[7 - j];
                li.0[j] = b[j] - d[7 - j];
                rr.0[j] = b[j] + d[7 - j];
                ri.0[j] = c[7 - j] - a[j];
            }
            continue;
        }
        *out = Bins::default();
        for j in 0..8 {
            let k = k + j;
            if k > half {
                break;
            }
            let m = (n - k) % n;
            out[0].0[j] = re[k] + re[m];
            out[1].0[j] = im[k] - im[m];
            out[2].0[j] = im[k] + im[m];
            out[3].0[j] = re[m] - re[k];
        }
    }
}

both_ways! {
    /// Both sums as one transform, to be undone at once.
    pub(super) fn join / join_wide / join_body(sum: &[Bins], re: &mut [f32], im: &mut [f32])
}

#[inline(always)]
fn join_body(sum: &[Bins], re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let half = n / 2;
    for (g, [lr, li, rr, ri]) in sum.iter().enumerate() {
        let k = 8 * g;
        if g > 0 && k + 8 <= half {
            for j in 0..8 {
                re[k + j] = lr.0[j] - ri.0[j];
                im[k + j] = li.0[j] + rr.0[j];
            }
            let (c, d) = (&mut re[n - k - 7..n - k + 1], &mut im[n - k - 7..n - k + 1]);
            for j in 0..8 {
                c[7 - j] = lr.0[j] + ri.0[j];
                d[7 - j] = rr.0[j] - li.0[j];
            }
            continue;
        }
        for j in 0..8 {
            let k = k + j;
            if k > half {
                break;
            }
            let m = (n - k) % n;
            if m != k {
                re[m] = lr.0[j] + ri.0[j];
                im[m] = rr.0[j] - li.0[j];
            }
            re[k] = lr.0[j] - ri.0[j];
            im[k] = li.0[j] + rr.0[j];
        }
    }
}

both_ways! {
    /// Each side with its own response.
    pub(super) fn multiply_two / two_wide / two_body(x: &[Bins], h: &[V], sum: &mut [Bins])
}

#[inline(always)]
fn two_body(x: &[Bins], h: &[V], sum: &mut [Bins]) {
    for ((x, h), sum) in x.iter().zip(h.as_chunks::<4>().0).zip(sum) {
        for j in 0..8 {
            let [lr, li, rr, ri] = [x[0].0[j], x[1].0[j], x[2].0[j], x[3].0[j]];
            let [a, b, c, d] = [h[0].0[j], h[1].0[j], h[2].0[j], h[3].0[j]];
            sum[0].0[j] += lr * a - li * b;
            sum[1].0[j] += lr * b + li * a;
            sum[2].0[j] += rr * c - ri * d;
            sum[3].0[j] += rr * d + ri * c;
        }
    }
}

both_ways! {
    /// Each side with its way to both.
    pub(super) fn multiply_four / four_wide / four_body(x: &[Bins], h: &[V], sum: &mut [Bins])
}

#[inline(always)]
fn four_body(x: &[Bins], h: &[V], sum: &mut [Bins]) {
    for ((x, h), sum) in x.iter().zip(h.as_chunks::<8>().0).zip(sum) {
        for j in 0..8 {
            let [lr, li, rr, ri] = [x[0].0[j], x[1].0[j], x[2].0[j], x[3].0[j]];
            // Left to left, left to right, right to left, right to right.
            let [a, b, c, d] = [h[0].0[j], h[1].0[j], h[2].0[j], h[3].0[j]];
            let [e, f, g, i] = [h[4].0[j], h[5].0[j], h[6].0[j], h[7].0[j]];
            sum[0].0[j] += (lr * a - li * b) + (rr * e - ri * f);
            sum[1].0[j] += (lr * b + li * a) + (rr * f + ri * e);
            sum[2].0[j] += (lr * c - li * d) + (rr * g - ri * i);
            sum[3].0[j] += (lr * d + li * c) + (rr * i + ri * g);
        }
    }
}

/// The first of the response, for the `m` samples from `at` on.
pub(super) fn fir(
    lanes: Lanes,
    ir: &Ir,
    input: [&[f32]; 2],
    at: usize,
    m: usize,
    out: &mut [[f32; HEAD]; 2],
) {
    let [l, r] = out;
    match ir.crosses {
        false => {
            taps(lanes, &ir.head[0], input[0], at, &mut l[..m]);
            taps(lanes, &ir.head[1], input[1], at, &mut r[..m]);
        }
        true => {
            taps(lanes, &ir.head[0], input[0], at, &mut l[..m]);
            taps(lanes, &ir.head[1], input[0], at, &mut r[..m]);
            taps(lanes, &ir.head[2], input[1], at, &mut l[..m]);
            taps(lanes, &ir.head[3], input[1], at, &mut r[..m]);
        }
    }
}

both_ways! {
    /// Add each sample's last 128, times `h` backwards.
    fn taps / taps_wide / taps_body(h: &[f32; HEAD], x: &[f32], at: usize, out: &mut [f32])
}

#[inline(always)]
fn taps_body(h: &[f32; HEAD], x: &[f32], at: usize, out: &mut [f32]) {
    for (i, out) in out.iter_mut().enumerate() {
        let last = HEAD + at + i;
        let x: &[f32; HEAD] = x[last + 1 - HEAD..=last].try_into().expect("as many");
        let mut sums = [[0.0f32; 8]; 4];
        for (x, h) in x.as_chunks::<32>().0.iter().zip(h.as_chunks::<32>().0) {
            for (j, sum) in sums.iter_mut().enumerate() {
                for k in 0..8 {
                    sum[k] += x[8 * j + k] * h[8 * j + k];
                }
            }
        }
        let [a, b, c, d] = sums;
        let mut all = [0.0f32; 8];
        for k in 0..8 {
            all[k] = (a[k] + b[k]) + (c[k] + d[k]);
        }
        let [a, b, c, d, e, f, g, h] = all;
        *out += ((a + b) + (c + d)) + ((e + f) + (g + h));
    }
}
