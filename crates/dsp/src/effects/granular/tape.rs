//! **The buffer the grains are cut from**: the last of what was played, kept
//! three times: as it is, at half the rate, and at a quarter.
//!
//! A grain an octave up goes past its frames two at a time, and what was above
//! half of what can be heard would come back down as something else. Read from
//! the copy at half the rate, it goes past them one at a time, and there is
//! nothing up there to come down.

use crate::effects::glitch::past::Past;

/// Taps on either side of the middle of the half-band filter.
const SIDE: usize = 15;
const TAPS: usize = SIDE.div_ceil(2) + 1;
/// How much later than the sound its thinned copies are ready, in frames of the
/// first: the filters reach this far ahead.
pub(super) const LATE: i64 = 3 * SIDE as i64 + 6;

pub(super) struct Tape {
    /// Each at half the rate of the one before.
    pub levels: [Past; 3],
    /// The filter's middle, and every second tap from there out. The ones
    /// between are nothing.
    taps: [f32; TAPS],
}

impl Tape {
    pub fn new() -> Self {
        Self {
            levels: [Past::new(), Past::new(), Past::new()],
            taps: taps(),
        }
    }

    /// Empty, and long enough. Allocates.
    pub fn prepare(&mut self, rate: f32) {
        for (k, level) in self.levels.iter_mut().enumerate() {
            level.prepare(rate / (1 << k) as f32);
        }
    }

    /// Frames there is room for.
    pub fn len(&self) -> i64 {
        self.levels[0].len()
    }

    /// The place the next frame will have.
    pub fn end(&self) -> i64 {
        self.levels[0].end()
    }

    pub fn write(&mut self, x: &[[f32; 2]]) {
        for x in x {
            self.levels[0].push(*x);
        }
        for k in 0..2 {
            let [from, to] = match &mut self.levels {
                [a, b, _] if k == 0 => [a, b],
                [_, b, c] => [b, c],
            };
            // Frame `m` of the one is in the middle of frame `2m` of the other.
            while 2 * to.end() + (SIDE as i64) < from.end() {
                to.push(thin(&self.taps, from, 2 * to.end()));
            }
        }
    }

    /// The copy a grain that goes at `speed` is best read from.
    pub fn level_for(speed: f64) -> usize {
        match speed.abs() {
            v if v > 3.0 => 2,
            v if v > 1.5 => 1,
            _ => 0,
        }
    }
}

/// The filter about the frame at `at`.
#[inline]
fn thin(taps: &[f32; TAPS], from: &Past, at: i64) -> [f32; 2] {
    let copied;
    let near: &[[f32; 2]; 2 * SIDE + 1] = match from.stretch(at - SIDE as i64) {
        Some(near) => near,
        None => {
            copied = std::array::from_fn(|k| from.frame(at - SIDE as i64 + k as i64));
            &copied
        }
    };
    let mut sum = near[SIDE].map(|x| x * taps[0]);
    for (n, tap) in taps.iter().enumerate().skip(1) {
        let off = 2 * n - 1;
        let (a, b) = (near[SIDE - off], near[SIDE + off]);
        sum = [sum[0] + tap * (a[0] + b[0]), sum[1] + tap * (a[1] + b[1])];
    }
    sum
}

/// A half-band low pass: a windowed sinc, of which every second tap is nothing.
fn taps() -> [f32; TAPS] {
    let mut taps = [0.0; TAPS];
    taps[0] = 0.5;
    let mut sum = 0.5;
    for (n, tap) in taps.iter_mut().enumerate().skip(1) {
        let off = 2.0 * n as f64 - 1.0;
        let sinc = (std::f64::consts::FRAC_PI_2 * off).sin() / (std::f64::consts::PI * off);
        let along = std::f64::consts::PI * off / (SIDE as f64 + 1.0);
        let window = 0.42 + 0.5 * along.cos() + 0.08 * (2.0 * along).cos();
        *tap = (sinc * window) as f32;
        sum += 2.0 * sinc * window;
    }
    taps.map(|t| (f64::from(t) / sum) as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn level(x: &[f32]) -> f32 {
        x.iter().fold(0.0, |m, x| m.max(x.abs()))
    }

    #[test]
    fn a_thinned_copy_has_what_is_low_and_not_what_is_high() {
        let through = |hz: f32| {
            let mut t = Tape::new();
            t.prepare(48_000.0);
            let w = std::f32::consts::TAU * hz / 48_000.0;
            let x: Vec<[f32; 2]> = (0..4_096).map(|k| [(k as f32 * w).sin(); 2]).collect();
            for x in x.chunks(100) {
                t.write(x);
            }
            assert!(t.end() - 4 * t.levels[2].end() < LATE);
            // On the very same places.
            let mut out = [0.0; 2];
            for (k, out) in out.iter_mut().enumerate() {
                let to = &t.levels[k + 1];
                let every = 2 << k;
                let of = |m: i64| to.frame(m)[0];
                let all: Vec<f32> = (200..900).map(of).collect();
                *out = level(&all);
                if hz < 4_000.0 {
                    for (m, y) in all.iter().enumerate() {
                        let want = x[(m + 200) * every][0];
                        assert!((y - want).abs() < 2e-3, "{hz}: {y} for {want}");
                    }
                }
            }
            out
        };
        assert!(through(1_000.0)[1] > 0.99);
        assert!(through(3_000.0)[0] > 0.99);
        assert!(through(16_500.0)[0] < 0.001);
        assert!(through(8_300.0)[1] < 0.001);
    }
}
