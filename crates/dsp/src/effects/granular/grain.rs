//! **One grain**: a moment of the tape, played at its own speed, on its own
//! side, under its own window.
//!
//! Sixty of them can sound at once, so this is where the time goes. Where a
//! grain is, and how loud, is worked out for every sample from how old it is
//! and nothing else: the same however the time is cut up, and in loops a
//! compiler can do four at a time. Only the reading is written out for SSE2,
//! which every x86-64 has; what it gives is the same to the bit.

use crate::effects::glitch::past::Past;
#[cfg(test)]
use crate::parts::line::weights;
use crate::parts::line::{EVEN, ODD};
use crate::parts::wide::Eight;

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
    #[inline(always)]
    pub fn add<E: Eight>(&mut self, tape: &Past, out: &mut [[f32; 2]]) {
        let n = out.len().min((self.long - self.age) as usize).min(MOST);
        if n == 0 {
            return;
        }
        let age = self.age;
        // Counted in whole numbers of a frame's 2³²th: rounding down is a
        // shift, and as exact at the end of a grain as at its beginning.
        const FRAME: f64 = (1u64 << 32) as f64;
        let (off, speed) = ((self.off * FRAME) as i64, (self.speed * FRAME) as i64);
        let first = off.wrapping_add(speed.wrapping_mul(i64::from(age)));
        let mut at = [0i32; MOST];
        let mut part = [0.0f32; MOST];
        for k in 0..MOST {
            let z = first.wrapping_add(speed.wrapping_mul(k as i64));
            at[k] = (z >> 32) as i32;
            // The 24 bits after the point.
            part[k] = (z as u32 >> 8) as i32 as f32 * (1.0 / (1 << 24) as f32);
        }
        let one = 1.0 / self.long as f32;
        let w = self.window;
        let (rise, fall) = (1.0 / w.rise, 1.0 / w.fall);
        let mut gain = [0.0f32; MOST];
        for (k, g) in gain.iter_mut().enumerate() {
            let x = (age + k as i32) as f32 * one;
            *g = shape(x, rise, fall, w.bend_in, w.bend_out);
        }
        // There is nothing after the end of it, and it is read where its last
        // sample was.
        gain[n..].fill(0.0);
        let last = at[n - 1];
        at[n..].fill(last);
        let read = Read {
            tape,
            from: self.from,
            at: &at,
            part: &part,
            gain: &gain,
            sides: self.gains,
        };
        let peak = read.add::<E>(&mut out[..n]);
        self.peak = self.peak.max(peak);
        self.age += n as i32;
    }
}

/// Some samples of a grain, all worked out but for what is on the tape. Where
/// they are read goes one way.
struct Read<'a> {
    tape: &'a Past,
    from: i64,
    at: &'a [i32; MOST],
    part: &'a [f32; MOST],
    gain: &'a [f32; MOST],
    sides: [f32; 2],
}

impl Read<'_> {
    /// Add it to `out`, and say how loud it was.
    #[inline(always)]
    fn add<E: Eight>(&self, out: &mut [[f32; 2]]) -> f32 {
        let (one, other) = (self.at[0], self.at[MOST - 1]);
        let low = one.min(other);
        let many = one.abs_diff(other) as usize + 4;
        let from = self.from + i64::from(low);
        // Where they lie, or gathered up where the tape goes round.
        let mut copied = [[[0.0f32; 2]; 4]; MOST];
        let lies = self.tape.reach(from - 1, many);
        if lies.is_none() {
            for (four, at) in copied.iter_mut().zip(self.at) {
                *four = self.tape.four(self.from + i64::from(*at));
            }
        }
        let mut peak = E::all(0.0);
        for (block, out) in out.chunks_mut(8).enumerate() {
            let k = 8 * block;
            let mut fours = [&[[0.0f32; 2]; 4]; 8];
            for (j, four) in fours.iter_mut().enumerate() {
                *four = match lies {
                    Some(tape) => {
                        let at = (self.at[k + j] - low) as usize;
                        tape[at..at + 4].first_chunk().unwrap()
                    }
                    None => &copied[k + j],
                };
            }
            let mut near = [&[0.0f32; 4]; 8];
            let mut far = near;
            for j in 0..8 {
                let four = fours[j].as_flattened();
                near[j] = four[..4].first_chunk().unwrap();
                far[j] = four[4..].first_chunk().unwrap();
            }
            let ([al, ar, bl, br], [cl, cr, dl, dr]) = (E::fours(near), E::fours(far));
            // `weights`, eight at once.
            let x = E::of(self.part[k..k + 8].first_chunk().unwrap()) - E::all(0.5);
            let x2 = x * x;
            let mut w = [E::all(0.0); 4];
            for (j, w) in w.iter_mut().enumerate() {
                let evens = E::all(EVEN[0][j]) + E::all(EVEN[1][j]) * x2;
                let odds = E::all(ODD[0][j]) + E::all(ODD[1][j]) * x2;
                *w = evens + x * odds;
            }
            let gain = E::of(self.gain[k..k + 8].first_chunk().unwrap());
            let l = (al * w[0] + cl * w[2]) + (bl * w[1] + dl * w[3]);
            let r = (ar * w[0] + cr * w[2]) + (br * w[1] + dr * w[3]);
            let l = l * (gain * E::all(self.sides[0]));
            let r = r * (gain * E::all(self.sides[1]));
            peak = l.abs().most(r.abs()).most(peak);
            let (l, r) = (l.each(), r.each());
            for (k, out) in out.iter_mut().enumerate() {
                *out = [out[0] + l[k], out[1] + r[k]];
            }
        }
        peak.top()
    }

    /// The same a sample at a time, to hold the other against.
    #[cfg(test)]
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parts::wide::Path;

    #[test]
    fn every_way_of_reading_gives_the_same_bits() {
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
        let part = std::array::from_fn(|k| (k as f32 * 0.377).fract());
        // The second goes over the end of the ring.
        let far = tape.len() - 20;
        for (from, by, long) in [(1_234, 7, 32), (far, 2, 32), (2_000, -3, 13), (3_000, 0, 1)] {
            let at = std::array::from_fn(|k| (k.min(long - 1) as i32) * by);
            let heard = |k| 0.1 + k as f32 * 0.02;
            let gain = std::array::from_fn(|k| if k < long { heard(k) } else { 0.0 });
            let read = Read {
                tape: &tape,
                from,
                at: &at,
                part: &part,
                gain: &gain,
                sides: [0.7, 1.2],
            };
            let mut a = [[0.25f32; 2]; MOST];
            let peak = read.add_plain(&mut a[..long]);
            for path in Path::all() {
                let mut b = [[0.25f32; 2]; MOST];
                #[inline(always)]
                fn work<E: Eight>(read: &Read<'_>, out: &mut [[f32; 2]]) -> f32 {
                    read.add::<E>(out)
                }
                let other = match path {
                    #[cfg(target_arch = "x86_64")]
                    Path::Avx2 => {
                        #[target_feature(enable = "avx2")]
                        fn avx2(read: &Read<'_>, out: &mut [[f32; 2]]) -> f32 {
                            work::<crate::parts::wide::Avx>(read, out)
                        }
                        // SAFETY: only where there is AVX2.
                        unsafe { avx2(&read, &mut b[..long]) }
                    }
                    #[cfg(target_arch = "x86_64")]
                    Path::Sse2 => work::<crate::parts::wide::Sse>(&read, &mut b[..long]),
                    _ => work::<crate::parts::wide::Loops>(&read, &mut b[..long]),
                };
                assert_eq!(a, b, "{path:?} from {from}");
                assert_eq!(peak, other, "{path:?} from {from}");
            }
        }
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
