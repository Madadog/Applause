//! **The filters of a vocoder**: a row of band-passes, all the bands of it at
//! once, so that forty cost what a few would.
//!
//! Each band is the same resonator two or four times over (the state-variable
//! filter as A. Simper writes it: "Linear trapezoidal integrated SVF", 2013,
//! which stays put when it is retuned while it sounds). The last of them has a
//! low-pass beside its band-pass, a quarter of a turn behind and in the middle
//! of the band as loud: the two of them together are how loud the band is
//! *now*, without the ripple that a rectifier leaves.

use std::f32::consts::PI;

/// The most bands.
pub const MOST: usize = 40;
/// The most filters in a row.
pub const STAGES: usize = 4;

pub type Row = [f32; MOST];

/// Where the bands are.
#[derive(Clone, Copy, Debug)]
pub struct Shape {
    pub bands: usize,
    pub stages: usize,
    k: Row,
    a1: Row,
    a2: Row,
    a3: Row,
    /// The middle of each, in Hz.
    pub middle: Row,
    /// The edges, on the scale they are even on.
    first: f32,
    step: f32,
}

/// An ear's scale, near enough, and in Hz again: every band is as wide as the
/// next on it. A band at the bottom is not so narrow that the harmonics of a
/// voice go through one at a time.
pub fn place(hz: f32) -> f32 {
    (1.0 + hz / 750.0).ln()
}

pub fn hz(place: f32) -> f32 {
    750.0 * (place.exp() - 1.0)
}

impl Shape {
    pub fn new() -> Self {
        Self {
            bands: 0,
            stages: 2,
            k: [1.0; MOST],
            a1: [0.0; MOST],
            a2: [0.0; MOST],
            a3: [0.0; MOST],
            middle: [1_000.0; MOST],
            first: 0.0,
            step: 1.0,
        }
    }

    /// So many bands between two frequencies, each `wide` times the room it
    /// has. `off` is by how much each is out of tune, as a part of it.
    pub fn set(
        &mut self,
        bands: usize,
        range: [f32; 2],
        wide: f32,
        rate: f32,
        off: impl Fn(usize) -> f32,
    ) {
        let top = 0.45 * rate;
        self.bands = bands.clamp(1, MOST);
        self.first = place(range[0]);
        self.step = (place(range[1].min(top)) - self.first) / self.bands as f32;
        // Several in a row are narrower than one.
        let several = (2f32.powf(1.0 / self.stages as f32) - 1.0).sqrt();
        for n in 0..self.bands {
            let edge = |k: usize| hz(self.first + self.step * k as f32);
            let (low, high) = (edge(n), edge(n + 1));
            let middle = (low * high).sqrt() * (1.0 + off(n));
            let q = middle / ((high - low) * wide) * several;
            let g = (PI * middle.min(top) / rate).tan();
            self.middle[n] = middle;
            self.k[n] = 1.0 / q.max(0.2);
            self.a1[n] = 1.0 / (1.0 + g * (g + self.k[n]));
            self.a2[n] = g * self.a1[n];
            self.a3[n] = g * self.a2[n];
        }
    }

    /// Which band `hz` is in the middle of, with a fraction.
    pub fn band(&self, hz: f32) -> f32 {
        (place(hz) - self.first) / self.step - 0.5
    }

    /// How many are worked out: whole eights.
    fn lanes(&self) -> usize {
        self.bands.next_multiple_of(8).min(MOST)
    }
}

/// What a row of filters has in it.
#[derive(Clone, Debug)]
pub struct Filters {
    held: [[Row; 2]; STAGES],
}

impl Filters {
    pub fn new() -> Self {
        Self {
            held: [[[0.0; MOST]; 2]; STAGES],
        }
    }

    pub fn clear(&mut self) {
        *self = Self::new();
    }

    /// One sample through all of them: what each band lets through, and how loud
    /// that is.
    #[inline]
    pub fn run(&mut self, shape: &Shape, x: f32, out: &mut Row, loud: &mut Row) {
        let lanes = shape.lanes();
        out[..lanes].fill(x);
        for [one, two] in &mut self.held[..shape.stages] {
            for i in 0..lanes {
                let v3 = out[i] - two[i];
                let v1 = shape.a1[i] * one[i] + shape.a2[i] * v3;
                let v2 = two[i] + shape.a2[i] * one[i] + shape.a3[i] * v3;
                one[i] = 2.0 * v1 - one[i];
                two[i] = 2.0 * v2 - two[i];
                out[i] = shape.k[i] * v1;
                loud[i] = shape.k[i] * v2;
            }
        }
        for i in 0..lanes {
            loud[i] = (out[i] * out[i] + loud[i] * loud[i]).sqrt();
        }
    }

    /// Numbers too small to matter are none.
    pub fn settle(&mut self) {
        for x in self.held.iter_mut().flatten().flatten() {
            if x.abs() < 1e-15 {
                *x = 0.0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f32 = 48_000.0;

    /// How loud each band is at most, a while into a tone.
    fn heard(shape: &Shape, hz: f32) -> Row {
        let mut f = Filters::new();
        let mut most: Row = [0.0; MOST];
        let (mut out, mut loud) = ([0.0; MOST], [0.0; MOST]);
        for k in 0..24_000 {
            let x = (std::f32::consts::TAU * (hz / RATE * k as f32).fract()).sin();
            f.run(shape, x, &mut out, &mut loud);
            if k >= 22_000 {
                (most.iter_mut().zip(&loud)).for_each(|(to, x)| *to = x.max(*to));
            }
        }
        most
    }

    #[test]
    fn a_tone_is_heard_in_its_own_band_and_hardly_in_the_next_but_one() {
        for (stages, bands) in [(2, 16), (4, 40), (4, 16), (2, 8)] {
            let mut shape = Shape::new();
            shape.stages = stages;
            shape.set(bands, [80.0, 12_000.0], 1.0, RATE, |_| 0.0);
            for n in [1, bands / 2, bands - 3] {
                let loud = heard(&shape, shape.middle[n]);
                assert!((loud[n] - 1.0).abs() < 0.03, "{bands}: {}", loud[n]);
                // What a filter of that width does to it, so many in a row; and
                // the half of it that is a quarter turn behind is by so much
                // too loud under the middle as that is under it.
                let far = |hz: f32| (PI * hz / RATE).tan();
                let by = far(shape.middle[n]) / far(shape.middle[n + 2]);
                let one = 1.0 / (1.0 + ((by - 1.0 / by) / shape.k[n + 2]).powi(2)).sqrt();
                let (beside, want) = (loud[n + 2], one.powi(stages as i32) / by);
                assert!(
                    (beside / want - 1.0).abs() < 0.05 && beside < 0.2,
                    "{stages} of {bands}: {beside} for {want}"
                );
            }
        }
    }

    #[test]
    fn a_band_is_where_it_says() {
        let mut shape = Shape::new();
        shape.set(20, [100.0, 10_000.0], 1.0, RATE, |_| 0.0);
        for n in 0..20 {
            assert!((shape.band(shape.middle[n]) - n as f32).abs() < 0.08);
        }
    }
}
