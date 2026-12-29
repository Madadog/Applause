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

use crate::parts::wide::Eight;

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
    /// One over the quality, and half of that.
    k: Row,
    half: Row,
    /// Of what a filter holds in its first half: how much of that it keeps, and
    /// how much it takes of what comes; and how much of it goes into the second.
    keep: Row,
    take: Row,
    g: Row,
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
            half: [0.5; MOST],
            keep: [0.0; MOST],
            take: [0.0; MOST],
            g: [0.0; MOST],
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
            self.half[n] = 0.5 * self.k[n];
            let by = 1.0 / (1.0 + g * (g + self.k[n]));
            // `2·by − 1`, without losing its last bits where `g` is small.
            self.keep[n] = (1.0 - g * (g + self.k[n])) * by;
            self.take[n] = 2.0 * g * by;
            self.g[n] = g;
        }
    }

    /// Which band `hz` is in the middle of, with a fraction.
    pub fn band(&self, hz: f32) -> f32 {
        (place(hz) - self.first) / self.step - 0.5
    }

    /// How many are worked out: so many eights.
    pub fn eights(&self) -> usize {
        self.bands.div_ceil(8).min(MOST / 8)
    }
}

/// Bands `8·k` and the seven after it.
#[inline(always)]
pub fn eight<E: Eight>(row: &Row, k: usize) -> E {
    E::of(&row.as_chunks::<8>().0[k])
}

#[inline(always)]
pub fn put<E: Eight>(row: &mut Row, k: usize, x: E) {
    x.put(&mut row.as_chunks_mut::<8>().0[k]);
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

    /// Some samples, one after another, through bands `8·k` and the seven after it:
    /// what each lets through, and how loud that is. For as many as there is room.
    #[inline(always)]
    pub fn some<E: Eight>(
        &mut self,
        shape: &Shape,
        k: usize,
        x: &[f32],
        out: &mut [E],
        loud: &mut [E],
    ) {
        match shape.stages {
            2 => self.in_a_row::<E, 2>(shape, k, x, out, loud),
            _ => self.in_a_row::<E, STAGES>(shape, k, x, out, loud),
        }
    }

    /// What the filters hold stays at hand from one sample to the next, which it
    /// would not if all the bands were done for each.
    #[inline(always)]
    fn in_a_row<E: Eight, const S: usize>(
        &mut self,
        shape: &Shape,
        i: usize,
        x: &[f32],
        out: &mut [E],
        loud: &mut [E],
    ) {
        // The filter's two halves by what they hold: what comes out of either is the
        // mean of what it held and what it holds next, which is a good third fewer
        // sums than working out the one and then the other.
        let (keep, take, g): (E, E, E) = (
            eight(&shape.keep, i),
            eight(&shape.take, i),
            eight(&shape.g, i),
        );
        let half: E = eight(&shape.half, i);
        let mut one = [E::all(0.0); S];
        let mut two = one;
        for s in 0..S {
            (one[s], two[s]) = (eight(&self.held[s][0], i), eight(&self.held[s][1], i));
        }
        for ((x, out), loud) in x.iter().zip(out).zip(loud) {
            let (mut a, mut b) = (E::all(*x), E::all(0.0));
            for s in 0..S {
                let was = one[s];
                one[s] = keep * was + take * (a - two[s]);
                let both = was + one[s];
                let was = two[s];
                two[s] = was + g * both;
                a = half * both;
                b = was + two[s];
            }
            let b = half * b;
            (*out, *loud) = (a, (a * a + b * b).sqrt());
        }
        for s in 0..S {
            put(&mut self.held[s][0], i, one[s]);
            put(&mut self.held[s][1], i, two[s]);
        }
    }

    /// Numbers too small to matter are none.
    #[inline(always)]
    pub fn settle<E: Eight>(&mut self, shape: &Shape) {
        let least = E::all(1e-15);
        for half in self.held[..shape.stages].iter_mut().flatten() {
            for k in 0..shape.eights() {
                let x: E = eight(half, k);
                put(half, k, E::all(0.0).or(x, x.abs(), least));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl Filters {
        /// One sample through all of them.
        #[inline(always)]
        fn run<E: Eight>(&mut self, shape: &Shape, x: f32, out: &mut Row, loud: &mut Row) {
            for k in 0..shape.eights() {
                let (mut a, mut b) = ([E::all(0.0)], [E::all(0.0)]);
                self.some::<E>(shape, k, &[x], &mut a, &mut b);
                put(out, k, a[0]);
                put(loud, k, b[0]);
            }
        }
    }
    use crate::parts::wide::{on_path, Loops, Path};

    const RATE: f32 = 48_000.0;

    /// How loud each band is at most, a while into a tone.
    fn heard(shape: &Shape, hz: f32) -> Row {
        let mut f = Filters::new();
        let mut most: Row = [0.0; MOST];
        let (mut out, mut loud) = ([0.0; MOST], [0.0; MOST]);
        for k in 0..24_000 {
            let x = (std::f32::consts::TAU * (hz / RATE * k as f32).fract()).sin();
            f.run::<Loops>(shape, x, &mut out, &mut loud);
            if k >= 22_000 {
                (most.iter_mut().zip(&loud)).for_each(|(to, x)| *to = x.max(*to));
            }
        }
        most
    }

    #[test]
    fn a_tone_is_in_its_own_band_and_in_the_next_but_one_as_far_as_the_width_says() {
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
                    (beside / want - 1.0).abs() < 0.02,
                    "{stages} of {bands}: {beside} for {want}"
                );
            }
        }
    }

    #[inline(always)]
    fn click<E: Eight>(shape: &Shape, heard: &mut Vec<[Row; 2]>) {
        let mut f = Filters::new();
        for k in 0..500 {
            let (mut out, mut loud) = ([0.0; MOST], [0.0; MOST]);
            f.run::<E>(shape, 1.0 / (1.0 + k as f32), &mut out, &mut loud);
            heard.push([out, loud]);
        }
    }

    #[test]
    fn however_many_at_once_they_are_the_same_to_the_bit() {
        for (stages, bands) in [(2, 5), (4, 33)] {
            let mut shape = Shape::new();
            shape.stages = stages;
            shape.set(bands, [80.0, 12_000.0], 1.0, RATE, |_| 0.0);
            let shape = &shape;
            let mut all = Vec::new();
            for path in Path::all() {
                let mut heard = Vec::new();
                let to = &mut heard;
                on_path!(path, click(shape: &Shape, to: &mut Vec<[Row; 2]>));
                all.push(heard);
            }
            assert!(all.iter().all(|x| *x == all[0]));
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
