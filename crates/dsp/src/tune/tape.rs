//! **What went by**: the last of a sound, to be read in one piece, or between
//! its samples and at any speed.
//!
//! Everything here is said in samples since the processor was prepared, so a
//! place in the sound has the same name whoever asks and whatever the block.

use std::f64::consts::PI;
use std::sync::OnceLock;

/// The last so many samples of one side of a sound. Each is written twice, a
/// length apart, so that any stretch can be had as a slice.
pub struct Tape {
    buf: Vec<f32>,
    len: usize,
}

impl Tape {
    pub fn new(at_least: usize) -> Self {
        let len = at_least.max(64).next_power_of_two();
        Self {
            buf: vec![0.0; 2 * len],
            len,
        }
    }

    pub fn clear(&mut self) {
        self.buf.fill(0.0);
    }

    /// Write `x` where sample `at` goes.
    pub fn write(&mut self, at: i64, x: &[f32]) {
        for (k, x) in x.iter().enumerate() {
            let i = (at + k as i64) as usize & (self.len - 1);
            self.buf[i] = *x;
            self.buf[i + self.len] = *x;
        }
    }

    /// `n` samples from `from` on. What is asked for must still be there.
    #[inline]
    pub fn piece(&self, from: i64, n: usize) -> &[f32] {
        debug_assert!(n <= self.len);
        &self.buf[from as usize & (self.len - 1)..][..n]
    }
}

/// How many samples a read between samples looks at.
pub const TAPS: usize = 16;
/// How far before and after the place it is read at.
pub const REACH: i64 = TAPS as i64 / 2;
const PLACES: usize = 256;

type Row = [f32; TAPS];

/// How a sound is read between its samples: a windowed sinc, worked out at
/// [`PLACES`] places between two samples and in a straight line between those.
///
/// Read faster than it was written, a sound would fold down from the top; so
/// there is one for each of a few speeds, with less of the top the faster it is.
pub struct Reader {
    rows: Vec<Box<[Row; PLACES + 1]>>,
    /// The logarithm of what each lets through, by frequency.
    passes: Vec<[f32; STEPS + 1]>,
}

/// Places between nothing and half the rate that is worked out for.
const STEPS: usize = 128;

/// The speeds, and what each lets through as a part of what there is.
const SPEEDS: [(f64, f64); 6] = [
    (1.02, 0.93),
    (1.15, 0.84),
    (1.35, 0.72),
    (1.62, 0.6),
    (2.1, 0.46),
    (f64::MAX, 0.24),
];

impl Reader {
    /// The one there is, made on first asking. Ask off the audio thread.
    pub fn get() -> &'static Reader {
        static READER: OnceLock<Reader> = OnceLock::new();
        READER.get_or_init(|| {
            let rows: Vec<_> = SPEEDS.iter().map(|&(_, pass)| rows(pass)).collect();
            let passes = rows.iter().map(|r| passes(r)).collect();
            Reader { rows, passes }
        })
    }

    fn which(speed: f64) -> usize {
        let k = SPEEDS.iter().position(|&(most, _)| speed <= most);
        k.unwrap_or(SPEEDS.len() - 1)
    }

    /// The one to read `speed` samples a sample with.
    #[inline]
    pub fn at(&self, speed: f64) -> &[Row; PLACES + 1] {
        &self.rows[Self::which(speed)]
    }

    /// The logarithm of what is to be made up, of each frequency in cycles a
    /// sample, for what reading at that speed takes off the top: no more than
    /// 12 dB.
    pub fn lost(&self, speed: f64) -> impl Fn(f32) -> f32 + '_ {
        let all = &self.passes[Self::which(speed)];
        move |f| {
            let x = (f * 2.0 * STEPS as f32).clamp(0.0, STEPS as f32 - 0.01);
            let k = x as usize;
            -(all[k] + (all[k + 1] - all[k]) * (x - k as f32)).max(-1.4)
        }
    }
}

fn passes(rows: &[Row; PLACES + 1]) -> [f32; STEPS + 1] {
    std::array::from_fn(|k| {
        let w = PI * k as f64 / STEPS as f64;
        let mut sum = 0.0;
        for (p, row) in rows[..PLACES].iter().enumerate().step_by(8) {
            for (i, tap) in row.iter().enumerate() {
                let t = i as f64 - (REACH - 1) as f64 - p as f64 / PLACES as f64;
                sum += f64::from(*tap) * (w * t).cos();
            }
        }
        (sum * 8.0 / PLACES as f64).max(1e-3).ln() as f32
    })
}

fn rows(pass: f64) -> Box<[Row; PLACES + 1]> {
    let half = TAPS as f64 / 2.0;
    let mut all = Box::new([[0.0f32; TAPS]; PLACES + 1]);
    for (p, row) in all.iter_mut().enumerate() {
        let off = p as f64 / PLACES as f64;
        let mut sum = 0.0;
        let mut taps = [0.0f64; TAPS];
        for (k, tap) in taps.iter_mut().enumerate() {
            // From the place to the sample.
            let t = k as f64 - (half - 1.0) - off;
            let x = PI * t * pass;
            let sinc = if x.abs() < 1e-9 { 1.0 } else { x.sin() / x };
            let w = (t / half).clamp(-1.0, 1.0);
            let window = 0.42 + 0.5 * (PI * w).cos() + 0.08 * (2.0 * PI * w).cos();
            // Between the two windows usual for this: a narrower slope than
            // Blackman's, and further down than Hann's.
            let hann = 0.5 + 0.5 * (PI * w).cos();
            *tap = sinc * (0.5 * window + 0.5 * hann);
            sum += *tap;
        }
        for (to, tap) in row.iter_mut().zip(taps) {
            *to = (tap / sum) as f32;
        }
    }
    all
}

/// The two sides at `at`, which is `at`'s whole part into both and a fraction.
/// `l` and `r` begin [`REACH`]` - 1` samples before sample 0.
#[inline]
pub fn read(rows: &[Row; PLACES + 1], l: &[f32], r: &[f32], at: f64) -> [f32; 2] {
    let whole = at as usize;
    let place = (at - whole as f64) as f32 * PLACES as f32;
    let p = (place as usize).min(PLACES - 1);
    let far = place - p as f32;
    let (a, b) = (&rows[p], &rows[p + 1]);
    let (Some(l), Some(r)) = (l.get(whole..whole + TAPS), r.get(whole..whole + TAPS)) else {
        return [0.0; 2];
    };
    let sums = weigh(a, b, far, l, r);
    sums.map(|s| (s[0] + s[2]) + (s[1] + s[3]))
}

/// The two sides, each times the row between `a` and `b`, in four sums each.
#[cfg(target_arch = "x86_64")]
#[inline]
fn weigh(a: &Row, b: &Row, far: f32, l: &[f32], r: &[f32]) -> [[f32; 4]; 2] {
    use std::arch::x86_64::*;
    assert!(l.len() >= TAPS && r.len() >= TAPS);
    let mut out = [[0.0f32; 4]; 2];
    // SAFETY: SSE2 is part of x86-64, and all four are at least `TAPS` long.
    unsafe {
        let far = _mm_set1_ps(far);
        let mut sums = [_mm_setzero_ps(); 2];
        for at in (0..TAPS).step_by(4) {
            let near = _mm_loadu_ps(a.as_ptr().add(at));
            let next = _mm_loadu_ps(b.as_ptr().add(at));
            let tap = _mm_add_ps(near, _mm_mul_ps(far, _mm_sub_ps(next, near)));
            let (x, y) = (
                _mm_loadu_ps(l.as_ptr().add(at)),
                _mm_loadu_ps(r.as_ptr().add(at)),
            );
            sums[0] = _mm_add_ps(sums[0], _mm_mul_ps(tap, x));
            sums[1] = _mm_add_ps(sums[1], _mm_mul_ps(tap, y));
        }
        _mm_storeu_ps(out[0].as_mut_ptr(), sums[0]);
        _mm_storeu_ps(out[1].as_mut_ptr(), sums[1]);
    }
    out
}

/// The same sums, in the same order, for everything else.
#[cfg_attr(target_arch = "x86_64", allow(dead_code))]
#[inline]
fn weigh_plain(a: &Row, b: &Row, far: f32, l: &[f32], r: &[f32]) -> [[f32; 4]; 2] {
    let mut sums = [[0.0f32; 4]; 2];
    for at in (0..TAPS).step_by(4) {
        for k in 0..4 {
            let tap = a[at + k] + far * (b[at + k] - a[at + k]);
            sums[0][k] += tap * l[at + k];
            sums[1][k] += tap * r[at + k];
        }
    }
    sums
}

#[cfg(not(target_arch = "x86_64"))]
use weigh_plain as weigh;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_stretch_that_is_kept_can_be_had_in_one_piece() {
        let mut t = Tape::new(100);
        let x: Vec<f32> = (0..1000).map(|k| k as f32).collect();
        for (k, x) in x.chunks(37).enumerate() {
            t.write(37 * k as i64, x);
        }
        for from in 1000 - 128..1000 - 60 {
            let got = t.piece(from as i64, 60);
            assert_eq!(got, &x[from..from + 60]);
        }
    }

    #[test]
    fn both_ways_of_adding_up_are_the_same_to_the_bit() {
        let rows = Reader::get().at(1.3);
        let x: Vec<f32> = (0..40).map(|k| (k as f32 * 1.7).sin()).collect();
        for k in 0..200 {
            let (a, b) = (&rows[k], &rows[k + 1]);
            let (l, r) = (&x[k % 20..][..TAPS], &x[(k * 7) % 20..][..TAPS]);
            let far = k as f32 * 0.005;
            assert_eq!(weigh(a, b, far, l, r), weigh_plain(a, b, far, l, r));
        }
    }

    #[test]
    fn what_a_read_takes_off_the_top_is_known() {
        let rows = Reader::get().at(1.0);
        let lost = Reader::get().lost(1.0);
        for f in [0.02f64, 0.2, 0.3, 0.38] {
            let x: Vec<f32> = (0..600)
                .map(|k| (2.0 * PI * f * k as f64).sin() as f32)
                .collect();
            let power: f64 = (0..4_000)
                .map(|k| read(rows, &x, &x, 5.0 + k as f64 * 0.141_3)[0])
                .map(|y| f64::from(y * y))
                .sum();
            let level = (2.0 * power / 4_000.0).sqrt() as f32 * lost(f as f32).exp();
            assert!((level - 1.0).abs() < 0.02, "{f}: {level}");
        }
    }

    #[test]
    fn a_tone_read_between_its_samples_is_the_tone() {
        let rows = Reader::get().at(1.0);
        for (hz, most) in [(100.0, 1e-4), (5_000.0, 3e-4), (15_000.0, 0.03)] {
            let w = 2.0 * PI * hz / 48_000.0;
            let x: Vec<f32> = (0..400).map(|k| (w * k as f64).sin() as f32).collect();
            let mut worst = 0.0f64;
            for k in 0..3_000 {
                let at = 100.0 + k as f64 * 0.0637;
                let [y, _] = read(rows, &x[(100 - REACH as usize + 1)..], &x, at - 100.0);
                worst = worst.max((f64::from(y) - (w * at).sin()).abs());
            }
            assert!(worst < most, "{hz} Hz is off by {worst}");
        }
    }
}
