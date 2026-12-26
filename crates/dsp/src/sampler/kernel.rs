//! **Reading a recording between its samples**, at whatever pitch.
//!
//! What lies between two samples is a sum over those around it, each times a
//! point of a sinc under a Kaiser window (J. O. Smith and P. Gossett, "A
//! flexible sampling-rate conversion method", ICASSP 1984). The points are
//! worked out once for [`PHASES`] places between two samples, and a place
//! between those is a straight line between the two nearest, which is right to
//! about -94 dB at the very top of the band and better below it.
//!
//! **A note played higher than it was recorded** has harmonics the sample rate
//! has no room for, and they would fold back down as other notes. So there is a
//! kernel for each semitone of an octave up, each letting through that much
//! less and that much longer; past an octave the recording is read from a copy
//! at half the rate ([`super::levels`]), and the same twelve do again. What is
//! lost is what would have been over the top, and what still folds lands in the
//! last sixth of the band, over 18 kHz.
//!
//! At its own pitch, on a sample, the kernel is a one with noughts either side:
//! a recording played as it was made comes out as it was, bit for bit.
//!
//! The sums are eight at a time, built twice: once for every machine and once
//! for those with AVX2, which does the same sums on the same numbers in the
//! same order, so that a song is the same on both.

use std::f64::consts::PI;
use std::sync::LazyLock;

/// The places between two samples a kernel is worked out for.
pub const PHASES: usize = 256;

/// The kernels to an octave.
pub const STEPS: usize = 12;

/// The longest kernel there is, in samples.
pub const LONGEST: usize = 64;

/// Samples a kernel can reach either side of where it reads.
pub const REACH: usize = LONGEST / 2;

/// How carefully it is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Care {
    /// Eight samples: for a hundred voices or an old machine.
    Eco,
    /// Sixteen.
    Good,
    /// Thirty-two.
    Best,
    /// None: whichever sample was last. What it does to a note played off its
    /// own pitch is what the first samplers did, and why they are missed.
    Vintage,
}

impl Care {
    pub const ALL: [Care; 4] = [Care::Eco, Care::Good, Care::Best, Care::Vintage];
    pub const NAMES: [&'static str; 4] = ["Eco", "Good", "Best", "Vintage"];

    pub fn at(v: f32) -> Self {
        Self::ALL[(v.max(0.0) as usize).min(3)]
    }

    /// Samples read for one, at or below the recording's own pitch.
    fn taps(self) -> usize {
        [8, 16, 32, 8][self as usize]
    }

    /// The window's shape: how deep it stops against how soon.
    fn beta(self) -> f64 {
        [4.5, 6.5, 8.0, 0.0][self as usize]
    }
}

/// One kernel: `PHASES + 1` rows of `taps` numbers.
pub struct Kernel {
    taps: usize,
    rows: Vec<f32>,
}

impl Kernel {
    /// For what is played `up` times as fast as it was recorded.
    fn new(care: Care, up: f64) -> Self {
        if care == Care::Vintage {
            let mut row = [0.0; 8];
            row[3] = 1.0;
            return Self {
                taps: 8,
                rows: row.repeat(PHASES + 1),
            };
        }
        let taps = ((care.taps() as f64 * up / 8.0).ceil() as usize * 8).min(LONGEST);
        let half = taps as f64 / 2.0;
        let cut = 1.0 / up;
        let beta = care.beta();
        let top = bessel(beta);
        let mut rows = Vec::with_capacity((PHASES + 1) * taps);
        let mut row = vec![0.0f64; taps];
        for phase in 0..=PHASES {
            let between = phase as f64 / PHASES as f64;
            for (k, r) in row.iter_mut().enumerate() {
                let x = k as f64 - (half - 1.0) - between;
                let w = (1.0 - (x / half).powi(2)).max(0.0).sqrt();
                *r = cut * sinc(x * cut) * bessel(beta * w) / top;
            }
            // As loud at every place between two samples: what is steady stays
            // steady.
            let sum: f64 = row.iter().sum();
            rows.extend(row.iter().map(|r| (r / sum) as f32));
        }
        Self { taps, rows }
    }

    pub fn taps(&self) -> usize {
        self.taps
    }
}

fn sinc(x: f64) -> f64 {
    match x.abs() < 1e-9 {
        true => 1.0,
        // A whole number of samples away it is nothing, and not nearly nothing.
        false if x == x.round() => 0.0,
        false => (PI * x).sin() / (PI * x),
    }
}

/// The modified Bessel function of the first kind, order nought.
pub(super) fn bessel(x: f64) -> f64 {
    let q = x * x / 4.0;
    let (mut sum, mut term) = (1.0, 1.0);
    for k in 1..40 {
        term *= q / (k * k) as f64;
        sum += term;
        if term < 1e-12 * sum {
            break;
        }
    }
    sum
}

/// All the kernels of one [`Care`]: at the recording's own pitch or below, and
/// for each semitone up to an octave over it.
pub type Kernels = [Kernel; STEPS + 1];

/// Worked out the first time they are asked for: not on the audio thread.
pub fn kernels(care: Care) -> &'static Kernels {
    static ALL: LazyLock<[Kernels; 4]> = LazyLock::new(|| {
        Care::ALL.map(|care| {
            std::array::from_fn(|k| Kernel::new(care, (k as f64 / STEPS as f64).exp2()))
        })
    });
    &ALL[care as usize]
}

/// Whether this machine has AVX2: decided once, where there is time to ask.
pub fn wide() -> bool {
    #[cfg(target_arch = "x86_64")]
    return std::arch::is_x86_feature_detected!("avx2");
    #[cfg(not(target_arch = "x86_64"))]
    false
}

/// The most samples read at once.
pub const SPAN: usize = 32;

/// Where to read from, and how fast.
#[derive(Clone, Copy, Debug)]
pub struct Way {
    /// In samples from the beginning of what is read.
    pub at: f64,
    pub step: f64,
    /// How much longer each step is than the one before.
    pub more: f64,
}

/// Read `n` samples (at most [`SPAN`]) of one or two channels along `way`.
/// Before and after what there is, is silence. Leaves `way` at the next.
pub fn read(
    kernel: &Kernel,
    from: [&[f32]; 2],
    stereo: bool,
    way: &mut Way,
    n: usize,
    out: &mut [[f32; SPAN]; 2],
    wide: bool,
) {
    debug_assert!(n <= SPAN);
    let long = match stereo {
        true => from[0].len().min(from[1].len()),
        false => from[0].len(),
    };
    // As it was recorded: nothing to work out.
    if way.step == 1.0 && way.more == 0.0 && way.at == way.at.floor() {
        let first = way.at as i64;
        if first >= 0 && first as usize + n <= long && kernel.rows[kernel.taps / 2 - 1] == 1.0 {
            let first = first as usize;
            for c in 0..1 + usize::from(stereo) {
                out[c][..n].copy_from_slice(&from[c][first..first + n]);
            }
            way.at += n as f64;
            return;
        }
    }
    let mut places = [(0i64, 0usize, 0f32); SPAN];
    for p in &mut places[..n] {
        // `floor` is a call where there is no instruction for it.
        let near = way.at as i64;
        let whole = near - i64::from(way.at < near as f64);
        let part = (way.at - whole as f64) as f32 * PHASES as f32;
        let row = (part as i32 as usize).min(PHASES - 1);
        *p = (whole, row, part - row as i32 as f32);
        way.at += way.step;
        way.step += way.more;
    }
    let half = kernel.taps as i64 / 2;
    let inside = |p: &(i64, usize, f32)| p.0 - half + 1 >= 0 && p.0 + half < long as i64;
    if inside(&places[0]) && inside(&places[n - 1]) {
        let places = &places[..n];
        #[cfg(target_arch = "x86_64")]
        if wide {
            // SAFETY: `wide` is only ever true where the machine has AVX2.
            unsafe { sum_wide(kernel, from, stereo, places, out) };
            return;
        }
        let _ = wide;
        sum(kernel, from, stereo, places, out);
        return;
    }
    // At an end: gather what there is of it, one at a time.
    let mut near = [[0.0f32; LONGEST]; 2];
    for (k, p) in places[..n].iter().enumerate() {
        for c in 0..1 + usize::from(stereo) {
            for (t, x) in near[c][..kernel.taps].iter_mut().enumerate() {
                let at = p.0 - half + 1 + t as i64;
                *x = match at >= 0 && at < long as i64 {
                    true => from[c][at as usize],
                    false => 0.0,
                };
            }
        }
        let place = [(half - 1, p.1, p.2)];
        let mut one = [[0.0; SPAN]; 2];
        let near = [&near[0][..kernel.taps], &near[1][..kernel.taps]];
        sum(kernel, near, stereo, &place, &mut one);
        (out[0][k], out[1][k]) = (one[0][0], one[1][0]);
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn sum_wide(
    kernel: &Kernel,
    from: [&[f32]; 2],
    stereo: bool,
    places: &[(i64, usize, f32)],
    out: &mut [[f32; SPAN]; 2],
) {
    sums::<eight::Wide>(kernel, from, stereo, places, out);
}

fn sum(
    kernel: &Kernel,
    from: [&[f32]; 2],
    stereo: bool,
    places: &[(i64, usize, f32)],
    out: &mut [[f32; SPAN]; 2],
) {
    sums::<eight::Plain>(kernel, from, stereo, places, out);
}

#[inline(always)]
fn sums<E: eight::Eight>(
    kernel: &Kernel,
    from: [&[f32]; 2],
    stereo: bool,
    places: &[(i64, usize, f32)],
    out: &mut [[f32; SPAN]; 2],
) {
    let taps = kernel.taps;
    for (k, &(whole, row, part)) in places.iter().enumerate() {
        let first = (whole - taps as i64 / 2 + 1) as usize;
        let rows = &kernel.rows[row * taps..(row + 2) * taps];
        let (a, b) = rows.split_at(taps);
        let part = E::all(part);
        let l = &from[0][first..first + taps];
        let each = a.chunks_exact(8).zip(b.chunks_exact(8));
        match stereo {
            true => {
                let r = &from[1][first..first + taps];
                let (mut x, mut y) = (E::all(0.0), E::all(0.0));
                for ((a, b), (l, r)) in each.zip(l.chunks_exact(8).zip(r.chunks_exact(8))) {
                    let a = E::of(a);
                    let c = a.plus(part.times(E::of(b).less(a)));
                    x = x.plus(c.times(E::of(l)));
                    y = y.plus(c.times(E::of(r)));
                }
                (out[0][k], out[1][k]) = (together(x.each()), together(y.each()));
            }
            false => {
                let mut x = E::all(0.0);
                for ((a, b), l) in each.zip(l.chunks_exact(8)) {
                    let a = E::of(a);
                    let c = a.plus(part.times(E::of(b).less(a)));
                    x = x.plus(c.times(E::of(l)));
                }
                out[0][k] = together(x.each());
            }
        }
    }
}

#[inline(always)]
fn together(x: [f32; 8]) -> f32 {
    let four = [x[0] + x[4], x[1] + x[5], x[2] + x[6], x[3] + x[7]];
    (four[0] + four[2]) + (four[1] + four[3])
}

/// Eight numbers done alike. Said outright, because where there are several
/// sums to keep at once the compiler does them one at a time.
mod eight {
    pub trait Eight: Copy {
        fn all(x: f32) -> Self;
        /// The first eight of `x`.
        fn of(x: &[f32]) -> Self;
        fn each(self) -> [f32; 8];
        fn plus(self, o: Self) -> Self;
        fn less(self, o: Self) -> Self;
        fn times(self, o: Self) -> Self;
    }

    #[cfg(target_arch = "x86_64")]
    pub use x86::{Plain, Wide};

    #[cfg(target_arch = "x86_64")]
    mod x86 {
        use super::Eight;
        use std::arch::x86_64::*;

        /// Two fours, which every x86-64 has.
        #[derive(Clone, Copy)]
        pub struct Plain(__m128, __m128);

        /// SAFETY, for all of these: sums on values, needing only SSE, which is
        /// part of x86-64; and reading eight numbers from a slice of eight.
        impl Eight for Plain {
            #[inline(always)]
            fn all(x: f32) -> Self {
                let x = unsafe { _mm_set1_ps(x) };
                Self(x, x)
            }
            #[inline(always)]
            fn of(x: &[f32]) -> Self {
                let x = &x[..8];
                unsafe { Self(_mm_loadu_ps(x.as_ptr()), _mm_loadu_ps(x.as_ptr().add(4))) }
            }
            #[inline(always)]
            fn each(self) -> [f32; 8] {
                let mut x = [0.0; 8];
                unsafe {
                    _mm_storeu_ps(x.as_mut_ptr(), self.0);
                    _mm_storeu_ps(x.as_mut_ptr().add(4), self.1);
                }
                x
            }
            #[inline(always)]
            fn plus(self, o: Self) -> Self {
                unsafe { Self(_mm_add_ps(self.0, o.0), _mm_add_ps(self.1, o.1)) }
            }
            #[inline(always)]
            fn less(self, o: Self) -> Self {
                unsafe { Self(_mm_sub_ps(self.0, o.0), _mm_sub_ps(self.1, o.1)) }
            }
            #[inline(always)]
            fn times(self, o: Self) -> Self {
                unsafe { Self(_mm_mul_ps(self.0, o.0), _mm_mul_ps(self.1, o.1)) }
            }
        }

        /// One eight.
        #[derive(Clone, Copy)]
        pub struct Wide(__m256);

        /// SAFETY, for all of these: only ever used from inside `sum_wide`,
        /// which is only called on a machine that has them.
        impl Eight for Wide {
            #[inline(always)]
            fn all(x: f32) -> Self {
                Self(unsafe { _mm256_set1_ps(x) })
            }
            #[inline(always)]
            fn of(x: &[f32]) -> Self {
                let x = &x[..8];
                Self(unsafe { _mm256_loadu_ps(x.as_ptr()) })
            }
            #[inline(always)]
            fn each(self) -> [f32; 8] {
                let mut x = [0.0; 8];
                unsafe { _mm256_storeu_ps(x.as_mut_ptr(), self.0) };
                x
            }
            #[inline(always)]
            fn plus(self, o: Self) -> Self {
                Self(unsafe { _mm256_add_ps(self.0, o.0) })
            }
            #[inline(always)]
            fn less(self, o: Self) -> Self {
                Self(unsafe { _mm256_sub_ps(self.0, o.0) })
            }
            #[inline(always)]
            fn times(self, o: Self) -> Self {
                Self(unsafe { _mm256_mul_ps(self.0, o.0) })
            }
        }
    }

    #[cfg(not(target_arch = "x86_64"))]
    #[derive(Clone, Copy)]
    pub struct Plain([f32; 8]);

    #[cfg(not(target_arch = "x86_64"))]
    impl Eight for Plain {
        #[inline(always)]
        fn all(x: f32) -> Self {
            Self([x; 8])
        }
        #[inline(always)]
        fn of(x: &[f32]) -> Self {
            Self(std::array::from_fn(|k| x[k]))
        }
        #[inline(always)]
        fn each(self) -> [f32; 8] {
            self.0
        }
        #[inline(always)]
        fn plus(self, o: Self) -> Self {
            Self(std::array::from_fn(|k| self.0[k] + o.0[k]))
        }
        #[inline(always)]
        fn less(self, o: Self) -> Self {
            Self(std::array::from_fn(|k| self.0[k] - o.0[k]))
        }
        #[inline(always)]
        fn times(self, o: Self) -> Self {
            Self(std::array::from_fn(|k| self.0[k] * o.0[k]))
        }
    }
}

/// One channel at one place, as carefully as can be: for what is worked out
/// before it is played.
pub fn between(from: &[f32], at: f64) -> f32 {
    let whole = at.floor();
    if at == whole {
        let there = (whole >= 0.0).then(|| from.get(whole as usize)).flatten();
        return there.copied().unwrap_or(0.0);
    }
    let mut out = [[0.0; SPAN]; 2];
    let mut way = Way {
        at,
        step: 1.0,
        more: 0.0,
    };
    let kernel = &kernels(Care::Best)[0];
    read(kernel, [from, &[]], false, &mut way, 1, &mut out, false);
    out[0][0]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(n: usize) -> Vec<f32> {
        let mut seed = 0x9e37_79b9u32;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as f32 / u32::MAX as f32 * 2.0 - 1.0
        };
        (0..n).map(|_| next()).collect()
    }

    #[test]
    fn at_its_own_pitch_a_recording_comes_out_bit_for_bit() {
        let x = noise(500);
        for care in Care::ALL {
            for more in [0.0, 1e-300] {
                // The second is the long way round, to the same answer.
                let mut way = Way {
                    at: 40.0,
                    step: 1.0,
                    more,
                };
                let mut out = [[0.0; SPAN]; 2];
                let kernel = &kernels(care)[0];
                read(kernel, [&x, &x], true, &mut way, 32, &mut out, false);
                assert_eq!(out[0], x[40..72], "{care:?}");
                assert_eq!(out[1], x[40..72], "{care:?}");
                assert_eq!(way.at, 72.0);
            }
        }
    }

    #[test]
    fn both_ways_of_adding_up_give_the_same_bits() {
        if !wide() {
            return;
        }
        let (l, r) = (noise(4_000), noise(4_001)[1..].to_vec());
        for care in Care::ALL {
            for (k, kernel) in kernels(care).iter().enumerate() {
                for stereo in [false, true] {
                    let start = Way {
                        at: 100.3 + k as f64,
                        step: 0.37 + 0.13 * k as f64,
                        more: 1e-5,
                    };
                    let (mut a, mut b) = ([[0.0; SPAN]; 2], [[0.0; SPAN]; 2]);
                    let (mut one, mut other) = (start, start);
                    read(kernel, [&l, &r], stereo, &mut one, 32, &mut a, false);
                    read(kernel, [&l, &r], stereo, &mut other, 32, &mut b, true);
                    let bits = |x: &[[f32; SPAN]; 2]| x.map(|c| c.map(f32::to_bits));
                    assert_eq!(bits(&a), bits(&b), "{care:?} {k}");
                }
            }
        }
    }

    #[test]
    fn past_either_end_is_silence_and_the_middle_does_not_know() {
        let x = noise(100);
        let kernel = &kernels(Care::Best)[7];
        let mut padded = vec![0.0; 200];
        padded[60..160].copy_from_slice(&x);
        for at in [-40.0, -3.7, 20.2, 70.9, 99.5, 130.0] {
            let go = |x: &[f32], at: f64| {
                let mut out = [[0.0; SPAN]; 2];
                let mut way = Way {
                    at,
                    step: 0.77,
                    more: 0.0,
                };
                read(kernel, [x, &[]], false, &mut way, 9, &mut out, false);
                out[0]
            };
            let (a, b) = (go(&x, at), go(&padded, at + 60.0));
            for (a, b) in a.iter().zip(b) {
                assert!((a - b).abs() < 1e-5, "{at}: {a} {b}");
            }
        }
        assert_eq!(between(&x, 12.0), x[12]);
        assert_eq!(between(&x, -1.0), 0.0);
    }
}
