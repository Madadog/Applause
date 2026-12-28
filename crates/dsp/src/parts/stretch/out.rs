//! **What comes out**: windows laid over one another, and noise made afresh.

use super::pair::{Bins, Lens};
use super::places::Place;
use super::windows::{bands, BANDS};

/// Noise is made afresh where it becomes longer or shorter by the second of these factors,
/// and left as it is up to the first.
const AFRESH: [f64; 2] = [1.1, 1.35];
/// Of what stretch of its spectrum the loudness is taken, to either side, in Hz.
const SMOOTH: f32 = 200.0;

/// Less than this much of a window does not say enough to be made up to a whole one.
const LEAST: f32 = 0.2;

/// The sides, and how much of a window has been laid down at every sample.
pub struct Out {
    sides: Vec<Vec<f32>>,
    pub count: Vec<f32>,
}

impl Out {
    pub fn new(sides: usize, long: usize) -> Self {
        Self {
            sides: vec![vec![0.0; long]; sides],
            count: vec![0.0; long],
        }
    }

    /// Where a window about `to` begins, and which of its samples are in here.
    fn inside(&self, to: i64, n: usize) -> (i64, std::ops::Range<usize>) {
        let first = to - n as i64 / 2;
        let begin = (-first).clamp(0, n as i64) as usize;
        let end = (self.count.len() as i64 - first).clamp(begin as i64, n as i64) as usize;
        (first, begin..end)
    }

    /// Add both sides of the `pair`th two, back from their spectrum, through a window about
    /// `to`.
    pub fn add(&mut self, pair: usize, to: i64, window: &[f32], x: &Bins) {
        let n = window.len();
        let (first, inside) = self.inside(to, n);
        let by = 1.0 / n as f32;
        for (side, from) in self.sides[2 * pair..].iter_mut().zip([&x.re, &x.im]) {
            // The second half of the window is the first of what comes back.
            for part in [0..n / 2, n / 2..n] {
                let (begin, end) = (part.start.max(inside.start), part.end.min(inside.end));
                if begin >= end {
                    continue;
                }
                let out = &mut side[(first + begin as i64) as usize..][..end - begin];
                let from = &from[(begin + n / 2) % n..][..end - begin];
                for ((out, x), w) in out.iter_mut().zip(from).zip(&window[begin..end]) {
                    *out += x * (w * by);
                }
            }
        }
    }

    /// That a window has been laid down there.
    pub fn count(&mut self, to: i64, window: &[f32]) {
        let (first, inside) = self.inside(to, window.len());
        if inside.is_empty() {
            return;
        }
        let count = &mut self.count[(first + inside.start as i64) as usize..];
        for (count, w) in count.iter_mut().zip(&window[inside]) {
            *count += w * w;
        }
    }

    /// What has been laid down, as loud as it was.
    pub fn done(mut self) -> Vec<Vec<f32>> {
        for side in &mut self.sides {
            for (x, count) in side.iter_mut().zip(&self.count) {
                *x /= count.max(LEAST);
            }
        }
        self.sides
    }
}

/// White noise that belongs to the place it is heard at, the same every time.
fn white(at: i64, side: usize) -> f32 {
    let mut x = (at as u64) ^ ((side as u64 + 1) << 48);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    // As loud as noise is whose mean square is one.
    ((x >> 40) as f32 / (1 << 23) as f32 - 1.0) * 1.732_050_8
}

/// How much of each bin is to be made afresh; nothing if none is. `noise` is how much of each
/// half octave is noise.
pub fn share(place: &Place, noise: &[f32; BANDS], rate: f32) -> Option<Vec<f32>> {
    let much = place.longer.max(1.0 / place.longer.max(0.01));
    let much = ((much - AFRESH[0]) / (AFRESH[1] - AFRESH[0])).clamp(0.0, 1.0) as f32;
    if much == 0.0 || noise.iter().all(|&n| n == 0.0) {
        return None;
    }
    let mut share = vec![0.0; place.size / 2 + 1];
    for (bins, noise) in bands(place.size, rate).into_iter().zip(noise) {
        share[bins].fill(noise * much);
    }
    Some(share)
}

/// Put `share` of new noise for as much of what is in `x`: as loud as it was about each bin, on
/// either side, and as much the same on both.
pub fn afresh(
    lens: &mut Lens,
    rate: f32,
    window: &[f32],
    place: &Place,
    pair: usize,
    share: &[f32],
    x: &mut Bins,
) {
    let n = lens.size();
    let half = n / 2;
    let first = place.to - half as i64;
    // Both sides of new noise, each bin of which has a mean square of one.
    let mut new = Bins::default();
    let sides = [2 * pair, 2 * pair + 1]
        .map(|side| -> Vec<f32> { (0..n as i64).map(|i| white(first + i, side)).collect() });
    lens.look(&[&sides[0], &sides[1]], half as i64, window, &mut new);
    let all: f32 = window.iter().map(|w| w * w).sum();
    let even = 1.0 / (all + 1e-9).sqrt();

    // How loud either side is, and how much of one there is in the other, summed up from the
    // bottom so that any stretch of it is one difference.
    let mut sums = vec![[0.0f64; 4]; half + 1];
    for k in 1..half {
        let ([a, b], [c, d]) = apart(x, k);
        let here = [a * a + b * b, c * c + d * d, c * a + d * b, d * a - c * b];
        sums[k] = std::array::from_fn(|i| sums[k - 1][i] + f64::from(here[i]));
    }
    let wide = ((SMOOTH * n as f32 / rate) as usize).max(1);
    for k in 1..half {
        let share = share[k];
        if share <= 0.0 {
            continue;
        }
        let (low, high) = ((k - 1).saturating_sub(wide), (k + wide).min(half - 1));
        let of = 1.0 / (high - low) as f64;
        let [left, right, re, im]: [f32; 4] =
            std::array::from_fn(|i| ((sums[high][i] - sums[low][i]) * of) as f32);
        let ([a, b], [c, d]) = apart(&new, k);
        // What the other side has of this one, and never more than all of it: where there is
        // next to nothing, the sums above are not exact enough to say.
        let (root, most) = (left.max(0.0).sqrt(), right.max(0.0).sqrt());
        let with = (re.hypot(im) / (most + 1e-20)).max(root) + 1e-20;
        let (re, im) = (re / with, im / with);
        let alone = (right - re * re - im * im).max(0.0).sqrt();
        let one = [root * a, root * b];
        let two = [re * a - im * b + alone * c, re * b + im * a + alone * d];
        let (kept, made) = ((1.0 - share).sqrt(), share.sqrt() * even);
        x.re[k] = kept * x.re[k] + made * (one[0] - two[1]);
        x.im[k] = kept * x.im[k] + made * (one[1] + two[0]);
        x.re[n - k] = kept * x.re[n - k] + made * (one[0] + two[1]);
        x.im[n - k] = kept * x.im[n - k] + made * (two[0] - one[1]);
    }
}

/// Bin `k` of the two sides, each by itself.
fn apart(x: &Bins, k: usize) -> ([f32; 2], [f32; 2]) {
    let m = x.re.len() - k;
    let (a, b, c, d) = (x.re[k], x.im[k], x.re[m], x.im[m]);
    (
        [0.5 * (a + c), 0.5 * (b - d)],
        [0.5 * (b + d), 0.5 * (c - a)],
    )
}
