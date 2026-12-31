//! **The sound in four, that add up to it again.**
//!
//! Each crossover is Linkwitz and Riley's of the fourth order: two Butterworth
//! filters one after the other either way, whose outputs are in phase with one
//! another everywhere and add up to an all-pass (S. Linkwitz and R. Riley,
//! "Active crossover networks for noncoincident drivers", JAES 24, 1976). With
//! more than one of them the outer bands have to be turned by the all-pass of
//! the crossover they never went through, or the sum has dips. So:
//!
//! ```text
//!         ┌ under 2 ─ turned as by 3 ─┬ under 1 ─ band 1
//!   x ────┤                           └ over 1 ── band 2
//!         └ over 2 ── turned as by 1 ─┬ under 3 ─ band 3
//!                                     └ over 3 ── band 4
//! ```
//!
//! Each band is then five second-order filters in a row, and the four of them
//! on both sides are eight rows alike: one filter, eight at a time. The filters
//! are the trapezoidal state-variable kind (A. Simper, "Linear trapezoidal
//! integrated state variable filter"), which stay exact in single precision
//! where a biquad at 40 Hz does not, and can be moved while they run.

/// Four bands on the left and then four on the right.
pub const LANES: usize = 8;
pub const BANDS: usize = 4;

pub type Eight = [f32; LANES];

/// Filters in a row.
const ROW: usize = 5;

/// The damping of a Butterworth filter.
const K: f32 = std::f32::consts::SQRT_2;

/// One filter, `N` times over, each at a place of its own.
#[derive(Clone, Copy)]
pub(crate) struct Filter<const N: usize> {
    a: [[f32; N]; 3],
    /// How much of what goes in, of the band and of the low it is.
    out: [[f32; N]; 3],
    band: [f32; N],
    low: [f32; N],
}

impl<const N: usize> Default for Filter<N> {
    fn default() -> Self {
        Self {
            a: [[0.0; N]; 3],
            out: [[0.0; N]; 3],
            band: [0.0; N],
            low: [0.0; N],
        }
    }
}

impl<const N: usize> Filter<N> {
    #[inline(always)]
    pub(crate) fn step(&mut self, x: &[f32; N]) -> [f32; N] {
        let mut y = [0.0; N];
        for i in 0..N {
            let up = x[i] - self.low[i];
            let band = self.a[0][i] * self.band[i] + self.a[1][i] * up;
            let low = self.low[i] + self.a[1][i] * self.band[i] + self.a[2][i] * up;
            self.band[i] = 2.0 * band - self.band[i];
            self.low[i] = 2.0 * low - self.low[i];
            y[i] = self.out[0][i] * x[i] + self.out[1][i] * band + self.out[2][i] * low;
        }
        y
    }

    /// Lane `i` at `g`, which is what [`place`] says, and what it is there for.
    pub(crate) fn set(&mut self, i: usize, g: f32, out: [f32; 3]) {
        let a1 = 1.0 / (1.0 + g * (g + K));
        for (a, x) in self.a.iter_mut().zip([a1, g * a1, g * g * a1]) {
            a[i] = x;
        }
        for (o, x) in self.out.iter_mut().zip(out) {
            o[i] = x;
        }
    }

    pub(crate) fn clear(&mut self) {
        (self.band, self.low) = ([0.0; N], [0.0; N]);
    }

    /// Let go of what is far too quiet to hear before it gets so small that the
    /// processor stumbles over it. The most there is left.
    pub(crate) fn tidy(&mut self) -> f32 {
        let mut most = 0.0f32;
        for x in self.band.iter_mut().chain(&mut self.low) {
            if x.abs() < 1e-18 {
                *x = 0.0;
            }
            most = most.max(x.abs());
        }
        most
    }
}

/// Where a filter at `hz` is, as it is told.
pub(crate) fn place(hz: f32, sr: f32) -> f32 {
    (std::f32::consts::PI * (hz / sr).clamp(1e-5, 0.49)).tan()
}

/// What is under it, what is over it, and all of it with only its phase turned.
pub(crate) const UNDER: [f32; 3] = [0.0, 0.0, 1.0];
pub(crate) const OVER: [f32; 3] = [1.0, -K, -1.0];
pub(crate) const TURNED: [f32; 3] = [1.0, -2.0 * K, 0.0];

#[derive(Clone, Default)]
pub struct Split {
    row: [Filter<LANES>; ROW],
}

impl Split {
    /// Put the crossovers at these, in Hz.
    pub fn tune(&mut self, at: [f32; 3], sr: f32) {
        let [one, two, three] = at.map(|hz| place(hz, sr));
        // What each of the five is, band by band.
        let rows = [
            [(two, UNDER), (two, UNDER), (two, OVER), (two, OVER)],
            [(two, UNDER), (two, UNDER), (two, OVER), (two, OVER)],
            [
                (three, TURNED),
                (three, TURNED),
                (one, TURNED),
                (one, TURNED),
            ],
            [(one, UNDER), (one, OVER), (three, UNDER), (three, OVER)],
            [(one, UNDER), (one, OVER), (three, UNDER), (three, OVER)],
        ];
        for (f, row) in self.row.iter_mut().zip(rows) {
            for lane in 0..LANES {
                let (g, out) = row[lane % BANDS];
                f.set(lane, g, out);
            }
        }
    }

    pub fn clear(&mut self) {
        self.row.iter_mut().for_each(Filter::clear);
    }

    /// Both sides in, each four times over, and every band of each out. One
    /// filter goes over all of it before the next does: a filter has to wait for
    /// its own last sample, so it is the only way that it waits for nothing else.
    #[inline(always)]
    pub fn run(&mut self, x: &mut [Eight]) {
        for f in &mut self.row {
            let mut now = *f;
            for x in x.iter_mut() {
                *x = now.step(x);
            }
            (f.band, f.low) = (now.band, now.low);
        }
    }

    /// See [`Filter::tidy`].
    pub fn tidy(&mut self) -> f32 {
        self.row.iter_mut().fold(0.0, |m, f| m.max(f.tidy()))
    }
}

/// The gain of one band at `hz`, in dB, with the crossovers at `at`: what a
/// picture draws. The size of an all-pass is one, so only the crossovers count.
pub fn response(band: usize, hz: f32, at: [f32; 3]) -> f32 {
    let under = |f: f32| {
        let r = (hz / f).powi(4);
        1.0 / (1.0 + r)
    };
    let over = |f: f32| 1.0 - under(f);
    let [one, two, three] = at;
    let g = match band {
        0 => under(two) * under(one),
        1 => under(two) * over(one),
        2 => over(two) * under(three),
        _ => over(two) * over(three),
    };
    20.0 * g.max(1e-9).log10()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An impulse through it: the size of each band's and of the sum's spectrum
    /// at `hz`, in dB.
    fn heard(at: [f32; 3], sr: f32, hz: f32) -> [f64; 5] {
        let mut split = Split::default();
        split.tune(at, sr);
        let w = std::f64::consts::TAU * f64::from(hz) / f64::from(sr);
        let mut sums = [(0.0f64, 0.0f64); 5];
        let mut out = vec![[0.0; LANES]; sr as usize];
        out[0][..BANDS].fill(1.0);
        for out in out.chunks_mut(64) {
            split.run(out);
            split.tidy();
        }
        for (k, x) in out.iter().enumerate() {
            let (s, c) = (w * k as f64).sin_cos();
            let all: f64 = x[..4].iter().map(|x| f64::from(*x)).sum();
            let each = x[..4].iter().map(|x| f64::from(*x)).chain([all]);
            for (sum, x) in sums.iter_mut().zip(each) {
                sum.0 += x * c;
                sum.1 += x * s;
            }
        }
        sums.map(|(a, b)| 10.0 * (a * a + b * b).max(1e-18).log10())
    }

    #[test]
    fn the_bands_add_up_flat_and_are_where_the_picture_says() {
        let mut worst = 0.0f64;
        for sr in [44_100.0, 192_000.0] {
            for at in [
                [120.0, 1_000.0, 6_000.0],
                [40.0, 60.0, 90.0],
                [150.0, 2_500.0, 0.49 * sr],
                [500.0, 700.0, 18_000.0],
            ] {
                for hz in [
                    20.0, 45.0, 100.0, 130.0, 400.0, 990.0, 2_600.0, 6_100.0, 16_000.0,
                ] {
                    let seen = heard(at, sr, hz);
                    worst = worst.max(seen[4].abs());
                    assert!(seen[4].abs() < 0.01, "{sr}, {at:?}, {hz}: {}", seen[4]);
                    if hz < sr * 0.1 && at[2] < sr * 0.1 {
                        for (band, seen) in seen[..4].iter().enumerate() {
                            let want = f64::from(response(band, hz, at));
                            let near = (seen - want).abs() < 1.0 || want < -40.0;
                            assert!(near, "{sr}, {at:?}, {hz}, {band}: {seen}, {want}");
                        }
                    }
                }
            }
        }
        println!("the sum is flat to {worst:.5} dB");
    }
}
