//! **What there is between the samples.** A converter, or a lossy coder, draws
//! a smooth line through the samples it is given, and the line goes higher than
//! any of them: up to 3 dB for ordinary music, more for a square wave.
//!
//! The line is worked out at three places between each two samples, which makes
//! four times the rate (what ITU-R BS.1770-4 asks of a true-peak meter), by a
//! windowed sinc. That leaves up to 0.7 dB unseen between *those* points, so at
//! every crest the sine through its three points is taken instead of the middle
//! one: exact for a tone, and within a few hundredths of a decibel for anything
//! else. The sinc is [`MEASURES`] samples long either way, four or five times as
//! long as the standard's: what is just under half the rate rings that far.
//!
//! A shorter one does the soft clip, which has to happen at four times the rate
//! too or its overtones fold back. Only what the clip *takes away* goes through
//! the filters; the sound itself does not, so where nothing is clipped nothing
//! is changed, to the bit.

use super::super::level::{clipped, PAD};

/// The most samples worked out at once.
pub const CHUNK: usize = 64;
/// How many samples either way the line looks, to measure and to clip.
pub const MEASURES: usize = 32;
pub const CLIPS: usize = 16;

const PADDED: usize = CHUNK + PAD;

/// The filter: what each sample counts for half way between two, and at a
/// quarter from one of them for those on the near side of it and the far.
pub struct Between<const REACH: usize> {
    half: [f32; REACH],
    near: [f32; REACH],
    far: [f32; REACH],
    /// Half the sum of the last two, and half the difference.
    both: [f32; REACH],
    apart: [f32; REACH],
    /// Whether there are eight at a time to be had.
    wide: bool,
    /// The most it can make of samples that are none of them over one.
    pub most: f32,
}

/// The value at each sample and at the three quarters after it.
#[derive(Clone)]
pub struct Four(pub [[f32; PADDED]; 4]);

impl Default for Four {
    fn default() -> Self {
        Self::new()
    }
}

impl Four {
    pub const fn new() -> Self {
        Self([[0.0; PADDED]; 4])
    }
}

fn bessel(x: f64) -> f64 {
    let (mut sum, mut term) = (1.0, 1.0);
    for k in 1..40 {
        term *= (x / (2.0 * k as f64)).powi(2);
        sum += term;
    }
    sum
}

/// The windowed sinc, `t` samples from its middle.
fn sinc(t: f64, reach: usize) -> f64 {
    const ROUND: f64 = 4.0;
    let along = t / reach as f64;
    if along.abs() >= 1.0 {
        return 0.0;
    }
    let window = bessel(ROUND * (1.0 - along * along).sqrt()) / bessel(ROUND);
    let x = std::f64::consts::PI * t;
    let line = if x.abs() < 1e-9 { 1.0 } else { x.sin() / x };
    line * window
}

impl<const REACH: usize> Default for Between<REACH> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const REACH: usize> Between<REACH> {
    /// Samples there must be before a chunk to work it out.
    pub const BEFORE: usize = 2 * REACH - 1;

    pub fn new() -> Self {
        let place = |k: usize, off: f64| sinc(k as f64 + 1.0 - off, REACH);
        // Each of them adds up to one, so that a steady level reads itself.
        let halves: [f64; REACH] = std::array::from_fn(|k| place(k, 0.5));
        let half = 2.0 * halves.iter().sum::<f64>();
        let (nears, fars): (Vec<f64>, Vec<f64>) =
            (0..REACH).map(|k| (place(k, 0.75), place(k, 0.25))).unzip();
        let quarter: f64 = nears.iter().chain(&fars).sum();
        let sizes = |x: &[f64]| x.iter().map(|x| x.abs()).sum::<f64>();
        let most = (2.0 * sizes(&halves) / half).max((sizes(&nears) + sizes(&fars)) / quarter);
        let near: [f32; REACH] = std::array::from_fn(|k| (nears[k] / quarter) as f32);
        let far: [f32; REACH] = std::array::from_fn(|k| (fars[k] / quarter) as f32);
        Self {
            half: halves.map(|x| (x / half) as f32),
            near,
            far,
            both: std::array::from_fn(|k| 0.5 * (near[k] + far[k])),
            apart: std::array::from_fn(|k| 0.5 * (near[k] - far[k])),
            wide: wide(),
            most: most as f32,
        }
    }

    /// The line through `x` at the `n` samples from `x[REACH - 1]` on and the
    /// three places after each. `x` goes [`REACH`] past the last, and [`PAD`]
    /// past that.
    pub fn up(&self, x: &[f32], n: usize, out: &mut Four) {
        #[cfg(target_arch = "x86_64")]
        if self.wide {
            // SAFETY: only where the processor was found to have it.
            return unsafe { self.up_wide(x, n, out) };
        }
        self.up_by(x, n, out);
    }

    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2")]
    fn up_wide(&self, x: &[f32], n: usize, out: &mut Four) {
        self.up_by(x, n, out);
    }

    #[inline(always)]
    fn up_by(&self, x: &[f32], n: usize, out: &mut Four) {
        let [whole, one, two, three] = &mut out.0;
        whole[..n].copy_from_slice(&x[REACH - 1..REACH - 1 + n]);
        // Eight at a time to the end, and what is past it means nothing.
        let n = n.next_multiple_of(8);
        let (one, two, three) = (&mut one[..n], &mut two[..n], &mut three[..n]);
        one.fill(0.0);
        two.fill(0.0);
        three.fill(0.0);
        // Four pairs at once, so that the sums are fetched and put back a
        // quarter as often.
        for k in (0..REACH).step_by(4) {
            let pairs: [_; 4] = std::array::from_fn(|j| pair::<REACH>(x, k + j, n));
            let of = |h: &[f32; REACH]| -> [f32; 4] { std::array::from_fn(|j| h[k + j]) };
            let (h, s, d) = (of(&self.half), of(&self.both), of(&self.apart));
            for i in 0..n {
                let (mut mid, mut both, mut apart) = (0.0, 0.0, 0.0);
                for j in 0..4 {
                    let (a, b) = (pairs[j].0[i], pairs[j].1[i]);
                    mid += h[j] * (a + b);
                    both += s[j] * (a + b);
                    apart += d[j] * (a - b);
                }
                two[i] += mid;
                one[i] += both - apart;
                three[i] += both + apart;
            }
        }
    }

    /// Back down: what `four` of them (each from [`Self::BEFORE`] samples before the
    /// chunk) come to at the rate of the samples, [`REACH`] − 1 after the first.
    pub fn down(&self, four: [&[f32]; 4], n: usize, out: &mut [f32; PADDED]) {
        #[cfg(target_arch = "x86_64")]
        if self.wide {
            // SAFETY: as above.
            return unsafe { self.down_wide(four, n, out) };
        }
        self.down_by(four, n, out);
    }

    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2")]
    fn down_wide(&self, four: [&[f32]; 4], n: usize, out: &mut [f32; PADDED]) {
        self.down_by(four, n, out);
    }

    #[inline(always)]
    fn down_by(&self, four: [&[f32]; 4], n: usize, out: &mut [f32; PADDED]) {
        let n = n.next_multiple_of(8);
        let [whole, one, two, three] = four;
        out[..n].copy_from_slice(&whole[REACH..REACH + n]);
        for k in (0..REACH).step_by(2) {
            let pairs = |line| -> [(&[f32], &[f32]); 2] {
                std::array::from_fn(|j| pair::<REACH>(line, k + j, n))
            };
            let (one, two, three) = (pairs(one), pairs(two), pairs(three));
            let of = |h: &[f32; REACH]| -> [f32; 2] { std::array::from_fn(|j| h[k + j]) };
            let (h, u, v) = (of(&self.half), of(&self.near), of(&self.far));
            for (i, out) in out[..n].iter_mut().enumerate() {
                let mut sum = 0.0;
                for j in 0..2 {
                    let (one, two, three) = (one[j], two[j], three[j]);
                    sum += h[j] * (two.0[i] + two.1[i])
                        + u[j] * (one.0[i] + three.1[i])
                        + v[j] * (one.1[i] + three.0[i]);
                }
                *out += sum;
            }
        }
        out[..n].iter_mut().for_each(|x| *x *= 0.25);
    }
}

/// The `n` samples `k` after the first after a point, and `k` before the last
/// before it.
#[inline(always)]
fn pair<const REACH: usize>(x: &[f32], k: usize, n: usize) -> (&[f32], &[f32]) {
    let (after, before) = (REACH + k, REACH - 1 - k);
    (&x[after..after + n], &x[before..before + n])
}

/// Whether this processor does eight at a time. It gives the same bits either
/// way: nothing here is fused, and the sums are in one order.
fn wide() -> bool {
    #[cfg(target_arch = "x86_64")]
    return is_x86_feature_detected!("avx2");
    #[cfg(not(target_arch = "x86_64"))]
    false
}

/// The square of what the line reaches about `b`, whose neighbours are `a` and
/// `c`: if it is a crest, the crest of the sine through the three. How far the
/// neighbours are under it is taken from each on its own, so that a top that is
/// flat but for the rounding is no crest at all.
#[inline(always)]
fn crest(a: f32, b: f32, c: f32) -> f32 {
    let p = b * b;
    let by = c - a;
    let under = (b - a) + (b - c);
    let fit = p + by * by * p / (under * ((b + a) + (b + c)) + 1e-20);
    let top = (b.abs() >= a.abs()) & (b.abs() >= c.abs());
    if top {
        fit
    } else {
        p
    }
}

/// How high the line goes from each of `n` samples to the next, squared.
/// `last` is the place before the first and `next` the samples after each.
pub fn heights(four: &Four, last: f32, next: &[f32], n: usize, out: &mut [f32; PADDED]) {
    let [whole, one, two, three] = &four.0;
    let mut before = [0.0; PADDED];
    before[0] = last;
    before[1..n].copy_from_slice(&three[..n - 1]);
    let next = &next[..n];
    let out = &mut out[..n];
    let (whole, one, two, three) = (&whole[..n], &one[..n], &two[..n], &three[..n]);
    let before = &before[..n];
    for i in 0..n {
        let w = crest(before[i], whole[i], one[i]);
        let a = crest(whole[i], one[i], two[i]);
        let b = crest(one[i], two[i], three[i]);
        let c = crest(two[i], three[i], next[i]);
        let more = |a: f32, b: f32| if a > b { a } else { b };
        out[i] = more(more(w, a), more(b, c));
    }
}

/// What a soft clip at `tops` takes away at each of the four places. Whether it
/// was anything.
pub fn shave(four: &mut Four, tops: &[f32], n: usize) -> bool {
    let mut any = 0.0f32;
    for place in &mut four.0 {
        for (x, top) in place[..n].iter_mut().zip(tops) {
            *x = clipped(*x, *top);
            any += x.abs();
        }
    }
    any > 0.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tone_reads_its_own_height_whatever_its_pitch_and_phase() {
        let between = Between::<MEASURES>::new();
        assert!(between.most > 2.0 && between.most < 3.5);
        for k in 1..=94 {
            let f = k as f64 * 0.005;
            let x: Vec<f32> = (0..7 * CHUNK + 2 * MEASURES)
                .map(|n| (std::f64::consts::TAU * (f * n as f64 + 0.123 * k as f64)).sin() as f32)
                .collect();
            let (mut four, mut out) = (Four::new(), [0.0; PADDED]);
            let mut most = 0.0f32;
            let mut last = 0.0;
            for c in 0..6 {
                let from = &x[c * CHUNK..];
                between.up(from, CHUNK, &mut four);
                heights(&four, last, &from[MEASURES..], CHUNK, &mut out);
                last = four.0[3][CHUNK - 1];
                if c > 0 {
                    most = out[..CHUNK].iter().fold(most, |m, x| m.max(*x));
                }
            }
            let db = 10.0 * most.log10();
            // Slow enough that no crest falls in what is looked at, or so near
            // half the rate that it beats slower than that, it reads low.
            let low = if f < 0.008 { -0.3 } else { -0.01 };
            assert!(db > low && db < 0.06, "{f}: {db} dB");
        }
    }

    #[test]
    fn four_at_a_time_or_eight_it_is_the_same_to_the_bit() {
        let mut between = Between::<MEASURES>::new();
        let x: Vec<f32> = (0..CHUNK + 2 * MEASURES + PAD)
            .map(|k| ((k * 7919 % 1009) as f32 / 504.0 - 1.0) * 1.3)
            .collect();
        let mut both = [true, false].map(|wide| {
            between.wide &= wide;
            let (mut four, mut out) = (Four::new(), [0.0; PADDED]);
            between.up(&x, CHUNK, &mut four);
            between.down([&x, &x, &x, &x], 8, &mut out);
            (four, out)
        });
        let bits = |x: &[f32]| x.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        let [a, b] = &mut both;
        assert_eq!(bits(&a.1), bits(&b.1));
        for (a, b) in a.0 .0.iter().zip(&b.0 .0) {
            assert_eq!(bits(a), bits(b));
        }
    }

    #[test]
    fn a_flat_top_is_as_high_as_it_is() {
        let three = [3.981_071_7f32, 3.981_071_2, 3.981_072];
        for a in three {
            for b in three {
                for c in three {
                    let top = crest(a, b, c).sqrt();
                    assert!((top - 3.981_071_7).abs() < 2e-6, "{a}, {b}, {c}: {top}");
                }
            }
        }
    }

    #[test]
    fn up_and_down_again_is_where_it_was() {
        let between = Between::<CLIPS>::new();
        let n = 4 * CHUNK;
        let tone = |k: usize| (k as f32 * 0.7).sin() * 0.5;
        let x: Vec<f32> = (0..n + 4 * CLIPS + PAD).map(tone).collect();
        let mut lines = [(); 4].map(|_| Vec::new());
        for c in 0..4 {
            let mut four = Four::new();
            between.up(&x[c * CHUNK..], CHUNK, &mut four);
            for (line, four) in lines.iter_mut().zip(&four.0) {
                line.extend_from_slice(&four[..CHUNK]);
            }
        }
        let mut out = [0.0; PADDED];
        between.down([0, 1, 2, 3].map(|p| &lines[p][..]), CHUNK, &mut out);
        for (k, y) in out[..CHUNK].iter().enumerate() {
            let want = tone(k + 2 * CLIPS - 1);
            assert!((y - want).abs() < 3e-3, "{k}: {y} not {want}");
        }
    }
}
