//! **One grain**: a moment of the tape, played at its own speed, on its own
//! side, under its own window.
//!
//! Sixty of them can sound at once, so this is where the time goes. Where a
//! grain is, and how loud, is worked out for every sample from how old it is
//! and nothing else: the same however the time is cut up, and in loops a
//! compiler can do four at a time. Only the reading is written out for SSE2,
//! which every x86-64 has; what it gives is the same to the bit.

use crate::effects::glitch::past::Past;
#[cfg(any(test, not(target_arch = "x86_64")))]
use crate::parts::line::weights;
#[cfg(target_arch = "x86_64")]
use crate::parts::line::{EVEN, ODD};

/// The most samples asked for at once.
pub(super) const MOST: usize = 32;

/// How a grain comes and goes: over what part of it it rises and falls, and
/// how bent each is, from a plain slope to a sharp one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Window {
    pub rise: f32,
    pub fall: f32,
    pub bend_in: f32,
    pub bend_out: f32,
}

impl Window {
    pub const NAMES: [&'static str; 5] = ["Smooth", "Flat", "Struck", "Swelling", "Pointed"];

    pub fn at(v: f32) -> Self {
        let make = |rise, fall, bend_in, bend_out| Window {
            rise,
            fall,
            bend_in,
            bend_out,
        };
        match v.max(0.0) as usize {
            0 => make(0.5, 0.5, 0.0, 0.0),
            1 => make(0.12, 0.12, 0.0, 0.0),
            2 => make(0.02, 0.98, 0.0, 1.0),
            3 => make(0.98, 0.02, 1.0, 0.0),
            _ => make(0.5, 0.5, 1.0, 1.0),
        }
    }

    /// How loud it is `x` of the way through.
    pub fn level(&self, x: f32) -> f32 {
        shape(
            x,
            1.0 / self.rise,
            1.0 / self.fall,
            self.bend_in,
            self.bend_out,
        )
    }

    /// Its mean, and the mean of its square.
    pub fn means(&self) -> [f32; 2] {
        let n = 256;
        let mut sum = [0.0; 2];
        for k in 0..n {
            let w = self.level((k as f32 + 0.5) / n as f32);
            sum = [sum[0] + w, sum[1] + w * w];
        }
        sum.map(|s| s / n as f32)
    }
}

#[inline(always)]
fn shape(x: f32, rise: f32, fall: f32, bend_in: f32, bend_out: f32) -> f32 {
    let side = |x: f32, bend: f32| {
        let x = x.clamp(0.0, 1.0);
        let y = x * x * (3.0 - 2.0 * x);
        y + (y * y * y - y) * bend
    };
    side(x * rise, bend_in) * side((1.0 - x) * fall, bend_out)
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Grain {
    /// Which copy of the tape it is read from.
    pub level: usize,
    /// Where on it it begins, and how many of its frames go by in a sample.
    pub from: i64,
    pub off: f64,
    pub speed: f64,
    /// Samples it has been sounding, and will.
    pub age: i32,
    pub long: i32,
    pub gains: [f32; 2],
    pub window: Window,
    /// The loudest it has been since that was last asked.
    pub peak: f32,
}

impl Grain {
    pub fn alive(&self) -> bool {
        self.age < self.long
    }

    pub fn over() -> Self {
        Grain {
            level: 0,
            from: 0,
            off: 0.0,
            speed: 1.0,
            age: 0,
            long: 0,
            gains: [0.0; 2],
            window: Window::at(0.0),
            peak: 0.0,
        }
    }

    /// How far through it is, from 0 to 1.
    pub fn along(&self) -> f32 {
        self.age as f32 / self.long.max(1) as f32
    }

    /// Where it is on the tape it is read from.
    pub fn place(&self) -> f64 {
        self.from as f64 + self.off + self.speed * f64::from(self.age)
    }

    /// Add the next `out.len()` samples of it.
    pub fn add(&mut self, tape: &Past, out: &mut [[f32; 2]]) {
        let n = out.len().min((self.long - self.age) as usize).min(MOST);
        let mut at = [0i32; MOST];
        let mut part = [0.0f32; MOST];
        let mut gain = [0.0f32; MOST];
        let age = self.age;
        // Counted in whole numbers of a frame's 2³²th: rounding down is a
        // shift, and as exact at the end of a grain as at its beginning.
        const FRAME: f64 = (1u64 << 32) as f64;
        let (off, speed) = ((self.off * FRAME) as i64, (self.speed * FRAME) as i64);
        for k in 0..n {
            let z = off + speed * i64::from(age + k as i32);
            at[k] = (z >> 32) as i32;
            part[k] = ((z >> 8) & 0xff_ffff) as i32 as f32 * (1.0 / (1 << 24) as f32);
        }
        let one = 1.0 / self.long as f32;
        let w = self.window;
        let (rise, fall) = (1.0 / w.rise, 1.0 / w.fall);
        for (k, g) in gain[..n].iter_mut().enumerate() {
            let x = (age + k as i32) as f32 * one;
            *g = shape(x, rise, fall, w.bend_in, w.bend_out);
        }
        let read = Read {
            tape,
            from: self.from,
            at: &at[..n],
            part: &part[..n],
            gain: &gain[..n],
            sides: self.gains,
        };
        let peak = read.add(&mut out[..n]);
        self.peak = self.peak.max(peak);
        self.age += n as i32;
    }
}

/// Some samples of a grain, all worked out but for what is on the tape.
struct Read<'a> {
    tape: &'a Past,
    from: i64,
    at: &'a [i32],
    part: &'a [f32],
    gain: &'a [f32],
    sides: [f32; 2],
}

impl Read<'_> {
    /// Add it to `out`, and say how loud it was.
    fn add(&self, out: &mut [[f32; 2]]) -> f32 {
        #[cfg(target_arch = "x86_64")]
        return self.add_sse2(out);
        #[cfg(not(target_arch = "x86_64"))]
        self.add_plain(out)
    }

    #[cfg(any(test, not(target_arch = "x86_64")))]
    fn add_plain(&self, out: &mut [[f32; 2]]) -> f32 {
        let mut peak = 0.0f32;
        for (k, out) in out.iter_mut().enumerate() {
            let [a, b, c, d] = self.tape.four(self.from + i64::from(self.at[k]));
            let w = weights(self.part[k]);
            for s in 0..2 {
                // In the order the other adds them up in.
                let x = (a[s] * w[0] + c[s] * w[2]) + (b[s] * w[1] + d[s] * w[3]);
                let y = x * (self.gain[k] * self.sides[s]);
                out[s] += y;
                peak = peak.max(y.abs());
            }
        }
        peak
    }

    #[cfg(target_arch = "x86_64")]
    fn add_sse2(&self, out: &mut [[f32; 2]]) -> f32 {
        use std::arch::x86_64::*;
        // SAFETY: SSE2 is part of x86-64, and every load and store below is of
        // memory a slice or an array of that length has, unaligned.
        unsafe {
            let sides = _mm_setr_ps(self.sides[0], self.sides[1], 0.0, 0.0);
            let sign = _mm_set1_ps(-0.0);
            let [even, odd] = [EVEN, ODD].map(|x| x.map(|x| _mm_loadu_ps(x.as_ptr())));
            let mut peak = _mm_setzero_ps();
            for (k, out) in out.iter_mut().enumerate() {
                let place = self.from + i64::from(self.at[k]);
                let copied;
                let four = match self.tape.stretch::<4>(place - 1) {
                    Some(four) => four,
                    None => {
                        copied = self.tape.four(place);
                        &copied
                    }
                };
                // `weights`, all four at once.
                let x = _mm_set1_ps(self.part[k] - 0.5);
                let x2 = _mm_mul_ps(x, x);
                let evens = _mm_add_ps(even[0], _mm_mul_ps(even[1], x2));
                let odds = _mm_add_ps(odd[0], _mm_mul_ps(odd[1], x2));
                let w = _mm_add_ps(evens, _mm_mul_ps(x, odds));
                let first = four.as_ptr().cast::<f32>();
                let (near, far) = (_mm_loadu_ps(first), _mm_loadu_ps(first.add(4)));
                let near = _mm_mul_ps(near, _mm_unpacklo_ps(w, w));
                let far = _mm_mul_ps(far, _mm_unpackhi_ps(w, w));
                let sum = _mm_add_ps(near, far);
                let sum = _mm_add_ps(sum, _mm_movehl_ps(sum, sum));
                let gain = _mm_mul_ps(_mm_set1_ps(self.gain[k]), sides);
                let y = _mm_mul_ps(sum, gain);
                peak = _mm_max_ps(peak, _mm_andnot_ps(sign, y));
                let to = out.as_mut_ptr().cast::<__m128i>();
                let was = _mm_castsi128_ps(_mm_loadl_epi64(to));
                _mm_storel_epi64(to, _mm_castps_si128(_mm_add_ps(was, y)));
            }
            let mut two = [0.0f32; 4];
            _mm_storeu_ps(two.as_mut_ptr(), peak);
            two[0].max(two[1])
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_ways_of_reading_give_the_same_bits() {
        let mut tape = Past::new();
        tape.prepare(8_000.0);
        let mut seed = 1u32;
        for _ in 0..4_000 {
            let mut noise = || {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 8) as f32 / (1 << 23) as f32 - 1.0
            };
            tape.push([noise(), noise()]);
        }
        let at: Vec<i32> = (0..32).map(|k| k * 7 % 97).collect();
        let part: Vec<f32> = (0..32).map(|k| (k as f32 * 0.377).fract()).collect();
        let gain: Vec<f32> = (0..32).map(|k| 0.1 + k as f32 * 0.02).collect();
        let read = Read {
            tape: &tape,
            from: 1_234,
            at: &at,
            part: &part,
            gain: &gain,
            sides: [0.7, 1.2],
        };
        let (mut a, mut b) = ([[0.25f32; 2]; 32], [[0.25f32; 2]; 32]);
        let peaks = (read.add(&mut a), read.add_plain(&mut b));
        assert_eq!(a, b);
        assert_eq!(peaks.0, peaks.1);
    }

    #[test]
    fn a_window_begins_and_ends_with_nothing() {
        for k in 0..Window::NAMES.len() {
            let w = Window::at(k as f32);
            assert!(w.level(0.0) == 0.0 && w.level(1.0) == 0.0);
            let most = (0..100).map(|k| w.level(k as f32 / 100.0));
            assert!(most.fold(0.0, f32::max) > 0.9);
        }
    }
}
