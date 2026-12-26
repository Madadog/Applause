//! **Twice as many samples, and half as many**, for what bends inside the
//! keyboards.
//!
//! A tine in front of a magnet, and a valve, make harmonics without end, so
//! both are worked out at about 190 thousand samples a second and brought down
//! again here. Each step is a half-band filter of two chains of all-passes
//! side by side (Valenzuela and Constantinides 1983): a tenth of the sums a
//! filter with a straight phase takes for the same 100 dB, and nothing to
//! report as latency, because what it adds is under a tenth of a millisecond
//! low down. The turn it gives the highs is of no consequence to a sound that
//! has only just been made.

/// As many samples a second as there have to be where something bends.
const ENOUGH: f32 = 170_000.0;

/// How many times as many it takes at `rate`: 4, 2 or 1.
pub fn times(rate: f32) -> usize {
    match rate {
        r if r >= ENOUGH => 1,
        r if 2.0 * r >= ENOUGH => 2,
        _ => 4,
    }
}

/// The coefficients of a half-band filter of `N` all-passes whose pass band
/// ends `edge` of the higher rate under the middle: the elliptic design, from
/// its theta series.
fn taps<const N: usize>(edge: f64) -> [f32; N] {
    use std::f64::consts::PI;
    let k = ((1.0 - 2.0 * edge) * PI / 4.0).tan().powi(2);
    let root = (1.0 - k * k).powf(0.25);
    let e = 0.5 * (1.0 - root) / (1.0 + root);
    let e4 = e.powi(4);
    let q = e * (1.0 + e4 * (2.0 + e4 * (15.0 + 150.0 * e4)));
    let order = (2 * N + 1) as f64;
    std::array::from_fn(|n| {
        let c = (n + 1) as f64;
        let sign = |i: i32| if i % 2 == 0 { 1.0 } else { -1.0 };
        let over: f64 = (0..8)
            .map(|i| sign(i) * q.powi(i * (i + 1)) * (f64::from(2 * i + 1) * c * PI / order).sin())
            .sum();
        let under: f64 = (1..8)
            .map(|i| sign(i) * q.powi(i * i) * (f64::from(2 * i) * c * PI / order).cos())
            .sum();
        let w = (2.0 * q.powf(0.25) * over / (1.0 + 2.0 * under)).powi(2);
        let x = ((1.0 - w * k) * (1.0 - w / k)).sqrt() / (1.0 + w);
        ((1.0 - x) / (1.0 + x)) as f32
    })
}

/// One way through one filter.
#[derive(Clone, Copy, Debug)]
struct Pass<const N: usize> {
    taps: [f32; N],
    x: [f32; N],
    y: [f32; N],
}

impl<const N: usize> Pass<N> {
    fn new(edge: f64) -> Self {
        Pass {
            taps: taps(edge),
            x: [0.0; N],
            y: [0.0; N],
        }
    }

    /// Two samples through the two chains, side by side.
    #[inline(always)]
    fn run(&mut self, mut a: f32, mut b: f32) -> (f32, f32) {
        for n in 0..N {
            let v = if n % 2 == 0 { &mut a } else { &mut b };
            let y = self.taps[n] * (*v - self.y[n]) + self.x[n];
            self.x[n] = *v;
            self.y[n] = y;
            *v = y;
        }
        (a, b)
    }

    fn clear(&mut self) {
        self.x = [0.0; N];
        self.y = [0.0; N];
    }

    fn settle(&mut self) {
        settle(&mut self.x);
        settle(&mut self.y);
    }
}

/// Numbers too small to be quick, to nothing.
pub fn settle(x: &mut [f32]) {
    for x in x {
        if x.abs() < 1e-18 {
            *x = 0.0;
        }
    }
}

/// From the higher rate down to the lower.
#[derive(Clone, Copy, Debug)]
pub struct Down {
    times: usize,
    first: Pass<4>,
    last: Pass<10>,
}

/// The first step has room to spare; the last stops within 4 kHz of 48.
const EASY: f64 = 0.15;
const SHARP: f64 = 0.035;

impl Down {
    pub fn new(times: usize) -> Self {
        Down {
            times,
            first: Pass::new(EASY),
            last: Pass::new(SHARP),
        }
    }

    pub fn times(&self) -> usize {
        self.times
    }

    pub fn clear(&mut self) {
        self.first.clear();
        self.last.clear();
    }

    pub fn settle(&mut self) {
        self.first.settle();
        self.last.settle();
    }

    /// `x` has [`times`](Self::times) as many as `out`.
    pub fn run(&mut self, x: &[f32], out: &mut [f32]) {
        match self.times {
            4 => {
                for (x, out) in x.as_chunks::<4>().0.iter().zip(out) {
                    let (a, b) = self.first.run(x[1], x[0]);
                    let (c, d) = self.first.run(x[3], x[2]);
                    let (a, b) = self.last.run(0.5 * (c + d), 0.5 * (a + b));
                    *out = 0.5 * (a + b);
                }
            }
            2 => {
                for (x, out) in x.as_chunks::<2>().0.iter().zip(out) {
                    let (a, b) = self.last.run(x[1], x[0]);
                    *out = 0.5 * (a + b);
                }
            }
            _ => out.copy_from_slice(&x[..out.len()]),
        }
    }
}

/// From the lower rate up to the higher.
#[derive(Clone, Copy, Debug)]
pub struct Up {
    times: usize,
    first: Pass<10>,
    last: Pass<4>,
}

impl Up {
    pub fn new(times: usize) -> Self {
        Up {
            times,
            first: Pass::new(SHARP),
            last: Pass::new(EASY),
        }
    }

    pub fn clear(&mut self) {
        self.first.clear();
        self.last.clear();
    }

    pub fn settle(&mut self) {
        self.first.settle();
        self.last.settle();
    }

    /// One sample, as up to four; as many as there are times are of use.
    #[inline]
    pub fn one(&mut self, x: f32) -> [f32; 4] {
        match self.times {
            4 => {
                let (a, b) = self.first.run(x, x);
                let (a, b) = (self.last.run(a, a), self.last.run(b, b));
                [a.0, a.1, b.0, b.1]
            }
            2 => {
                let (a, b) = self.first.run(x, x);
                [a, b, 0.0, 0.0]
            }
            _ => [x, 0.0, 0.0, 0.0],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How loud `hz` comes out of going down from four times 48 kHz, in dB.
    fn down(hz: f64) -> f64 {
        let fine = 192_000.0;
        let mut d = Down::new(4);
        let x: Vec<f32> = (0..64_000)
            .map(|n| (std::f64::consts::TAU * hz * f64::from(n) / fine).sin() as f32)
            .collect();
        let mut out = vec![0.0; x.len() / 4];
        d.run(&x, &mut out);
        let tail = &out[4000..];
        let power: f64 = tail.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>();
        10.0 * (2.0 * power / tail.len() as f64).max(1e-20).log10()
    }

    #[test]
    fn what_can_be_heard_goes_through_and_what_would_fold_does_not() {
        for hz in [30.0, 1_000.0, 10_000.0, 19_000.0] {
            assert!(down(hz).abs() < 0.05, "{hz}: {}", down(hz));
        }
        // What would land under 19 kHz, from either side of 48 and 96.
        for hz in [29_000.0, 35_000.0, 47_000.0, 60_000.0, 77_000.0, 90_000.0] {
            assert!(down(hz) < -84.0, "{hz}: {}", down(hz));
        }
    }

    #[test]
    fn up_and_down_again_is_as_loud_as_it_was() {
        for times in [1, 2, 4] {
            let (mut up, mut down) = (Up::new(times), Down::new(times));
            for hz in [100.0f32, 5_000.0, 18_000.0] {
                let mut power = 0.0f32;
                for n in 0..8_000 {
                    let x = (std::f32::consts::TAU * (hz * n as f32 / 48_000.0).fract()).sin();
                    let fine = up.one(x);
                    let mut out = [0.0];
                    down.run(&fine[..times], &mut out);
                    if n >= 3_200 {
                        power += out[0] * out[0] / 2_400.0;
                    }
                }
                assert!((power - 1.0).abs() < 0.01, "{times} at {hz}: {power}");
            }
        }
    }
}
