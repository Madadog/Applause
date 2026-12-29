//! **The buffer the grains are cut from**: the last of what was played, kept
//! three times: as it is, at half the rate, and at a quarter.
//!
//! A grain an octave up goes past its frames two at a time, and what was above
//! half of what can be heard would come back down as something else. Read from
//! the copy at half the rate, it goes past them one at a time, and there is
//! nothing up there to come down.
//!
//! Each is kept as [`parts::line`](crate::parts::line) keeps it, its top lifted
//! by as much as reading between its frames takes off: written once, and read
//! by sixty grains.

use crate::effects::glitch::past::Past;
use crate::parts::line::{Lift, LATE as LIFTED};

/// Taps on either side of the middle of the half-band filter.
const SIDE: usize = 15;
const TAPS: usize = SIDE.div_ceil(2) + 1;
/// How much later than the sound each copy of it is ready, in frames of the
/// first: the filters reach this far ahead.
pub(super) const LATE: [i64; 3] = {
    let (thin, lift) = (SIDE as i64, LIFTED as i64);
    [lift, thin + 2 * lift + 2, 3 * thin + 4 * lift + 6]
};
/// The most frames written at once.
const RUN: usize = 32;
/// Frames kept of each as it came, for the next to be made from.
const KEPT: usize = 2 * RUN;
const _: () = assert!(KEPT > RUN + 2 * SIDE);

pub(super) struct Tape {
    /// Each at half the rate of the one before.
    pub levels: [Past; 3],
    lifts: [Lift<2>; 3],
    /// The last few frames of each before they were lifted, and how many there
    /// have been.
    came: [[[f32; 2]; KEPT]; 3],
    count: [i64; 3],
    /// The filter's middle, and every second tap from there out. The ones
    /// between are nothing.
    taps: [f32; TAPS],
}

impl Tape {
    pub fn new() -> Self {
        Self {
            levels: [Past::new(), Past::new(), Past::new()],
            lifts: [Lift::new(), Lift::new(), Lift::new()],
            came: [[[0.0; 2]; KEPT]; 3],
            count: [0; 3],
            taps: taps(),
        }
    }

    /// Empty, and long enough. Allocates.
    pub fn prepare(&mut self, rate: f32) {
        for (k, level) in self.levels.iter_mut().enumerate() {
            level.prepare(rate / (1 << k) as f32);
        }
        self.count = [0; 3];
        self.forget();
    }

    /// Frames there is room for.
    pub fn len(&self) -> i64 {
        self.levels[0].len()
    }

    /// The place the next frame will have.
    pub fn end(&self) -> i64 {
        self.count[0]
    }

    pub fn write(&mut self, x: &[[f32; 2]]) {
        for x in x.chunks(RUN) {
            let mut now = [[0.0; 2]; RUN];
            now[..x.len()].copy_from_slice(x);
            let mut n = x.len();
            for k in 0..3 {
                self.put(k, &mut now[..n]);
                if k == 2 {
                    break;
                }
                // Frame `m` of the one is in the middle of frame `2m` of the
                // other.
                let at = 2 * self.count[k + 1];
                let ready = self.count[k] - SIDE as i64 - at;
                n = if ready > 0 {
                    (ready as usize).div_ceil(2)
                } else {
                    0
                };
                thin(&self.taps, &self.came[k], at, &mut now[..n]);
            }
        }
    }

    /// The next frames of copy `k`.
    fn put(&mut self, k: usize, x: &mut [[f32; 2]]) {
        for (at, x) in (self.count[k]..).zip(x.iter()) {
            self.came[k][at as usize % KEPT] = *x;
        }
        self.lifts[k].run(x);
        // The first to come out are from before there was anything.
        let early = (LIFTED as i64 - self.count[k]).clamp(0, x.len() as i64);
        for x in &x[early as usize..] {
            self.levels[k].push(*x);
        }
        self.count[k] += x.len() as i64;
    }

    /// Let the last `n` frames die away, for what comes next not to follow on
    /// from them.
    pub fn close(&mut self, n: i64) {
        for (k, level) in self.levels.iter_mut().enumerate() {
            level.close(n >> k);
        }
        self.forget();
    }

    /// Nothing of what is not on the tape yet will be.
    fn forget(&mut self) {
        self.lifts.iter_mut().for_each(Lift::clear);
        self.came = [[[0.0; 2]; KEPT]; 3];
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

/// The filter about the frame at `at` and every second one after it.
#[inline]
fn thin(taps: &[f32; TAPS], from: &[[f32; 2]; KEPT], at: i64, out: &mut [[f32; 2]]) {
    const HALF: usize = RUN / 2 + 1;
    let n = out.len();
    assert!(n <= HALF);
    // Every tap but the middle one falls on a frame between two of those asked
    // for, so these by themselves lie in a row for all of them.
    let mut between = [[0.0f32; HALF + SIDE + 1]; 2];
    let mut sum = [[0.0f32; HALF]; 2];
    for k in 0..n + SIDE {
        let x = from[(at + 2 * k as i64 - SIDE as i64) as usize % KEPT];
        (between[0][k], between[1][k]) = (x[0], x[1]);
    }
    for k in 0..n {
        let x = from[(at + 2 * k as i64) as usize % KEPT];
        (sum[0][k], sum[1][k]) = (x[0] * taps[0], x[1] * taps[0]);
    }
    for (sum, x) in sum.iter_mut().zip(&between) {
        for (j, tap) in taps.iter().enumerate().skip(1) {
            let a: &[f32; HALF] = x[TAPS - 1 - j..].first_chunk().unwrap();
            let b: &[f32; HALF] = x[TAPS - 2 + j..].first_chunk().unwrap();
            for k in 0..HALF {
                sum[k] += tap * (a[k] + b[k]);
            }
        }
    }
    for (k, out) in out.iter_mut().enumerate() {
        *out = [sum[0][k], sum[1][k]];
    }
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
    use crate::parts::line::weights;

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
            assert!(t.end() - 4 * t.levels[2].end() < LATE[2]);
            // On the very same places.
            let mut out = [0.0; 2];
            for (k, out) in out.iter_mut().enumerate() {
                let to = &t.levels[k + 1];
                let every = 2 << k;
                let of = |m: i64| -> f32 {
                    let each = to.four(m).into_iter().zip(weights(0.0));
                    each.map(|(x, w)| x[0] * w).sum()
                };
                let all: Vec<f32> = (200..900).map(of).collect();
                *out = level(&all);
                if hz < 4_000.0 {
                    for (m, y) in all.iter().enumerate() {
                        let want = x[(m + 200) * every][0];
                        assert!((y - want).abs() < 0.012, "{hz}: {y} for {want}");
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
