//! **What smears an echo without moving it.**
//!
//! Four all-passes one after another, a side. With nothing asked of them they
//! are four plain delays, and what is asked lets some of the sound by sooner
//! and some later. The middle of what comes out, by energy, is as late as the
//! four are long *whatever is asked*. So a delay that is read that much earlier
//! keeps its echoes where they were, on the beat, and they only get softer edges
//! on both sides of it. All-passes lose nothing and gain nothing, so what goes
//! round through them still dies away as fast as it did.

use super::super::common::*;

const STEPS: usize = 4;
/// How long each step is on each side, in seconds, if there is room.
const LONG: [[f32; STEPS]; 2] = [
    [0.0437, 0.0293, 0.0179, 0.0113],
    [0.0419, 0.0271, 0.0197, 0.0131],
];
/// How much of the time of an echo they take up at most.
const PART: f32 = 0.6;
/// The shortest echo there is room for them in, in samples.
pub(super) const SHORTEST: usize = 16;

/// The smearing of one side.
pub(super) struct Blur {
    side: usize,
    sr: f32,
    rings: [Vec<f32>; STEPS],
    write: usize,
    /// How long the steps are, and were while the one fades into the other.
    long: [usize; STEPS],
    was: [usize; STEPS],
    /// For how many samples nothing has gone round in it.
    quiet: usize,
}

impl Blur {
    pub fn new(side: usize, sr: f32) -> Self {
        let ring = |seconds: f32| vec![0.0; ((seconds * sr) as usize + 2).next_power_of_two()];
        Self {
            side,
            sr,
            rings: LONG[side].map(ring),
            write: 0,
            long: [1; STEPS],
            was: [1; STEPS],
            quiet: usize::MAX,
        }
    }

    /// The steps for an echo of so many samples, and how long they are in all.
    pub fn go(&mut self, echo: usize) -> usize {
        let whole = LONG[self.side].iter().sum::<f32>() * self.sr;
        let by = (PART * echo as f32 / whole).min(1.0) * self.sr;
        self.was = self.long;
        self.long = LONG[self.side].map(|s| ((s * by) as usize).max(1));
        self.total()
    }

    pub fn total(&self) -> usize {
        self.long.iter().sum()
    }

    /// Begin for an echo of so many samples as if it had been there all along
    /// and asked for nothing: `past` is what was heard so many samples ago, or
    /// would be in so many if that is less than nothing.
    pub fn begin(&mut self, echo: usize, past: impl Fn(isize) -> f32) -> usize {
        let total = self.go(echo) as isize;
        self.was = self.long;
        self.quiet = 0;
        let mut ahead = total;
        for (ring, &long) in self.rings.iter_mut().zip(&self.long) {
            let mask = ring.len() - 1;
            for k in 1..=long {
                ring[self.write.wrapping_sub(k) & mask] = past(k as isize - ahead);
            }
            ahead -= long as isize;
        }
        total as usize
    }

    /// Whether there is nothing in it.
    pub fn is_quiet(&self) -> bool {
        self.quiet > self.rings[0].len()
    }

    /// `much` from 0, which only delays, to not quite 1; `there` is how far the
    /// fade from the steps there were has got.
    #[inline]
    pub fn step(&mut self, mut x: f32, much: f32, there: f32) -> f32 {
        let w = self.write;
        self.write = w.wrapping_add(1);
        let mut any = 0.0f32;
        for (k, ring) in self.rings.iter_mut().enumerate() {
            let mask = ring.len() - 1;
            let mut late = ring[w.wrapping_sub(self.long[k]) & mask];
            if there < 1.0 {
                let old = ring[w.wrapping_sub(self.was[k]) & mask];
                late = old + (late - old) * there;
            }
            let into = fd(x - much * late);
            ring[w & mask] = into;
            any += into.abs();
            x = late + much * into;
        }
        self.quiet = match any > 0.0 {
            true => 0,
            false => self.quiet.saturating_add(1),
        };
        x
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_middle_of_an_echo_stays_where_it_was_and_nothing_is_lost() {
        for side in 0..2 {
            for echo in [40, 900, 5_000, 40_000] {
                for much in [0.0, 0.2, 0.62] {
                    let mut b = Blur::new(side, 48_000.0);
                    let want = b.begin(echo, |_| 0.0);
                    let out: Vec<f64> = (0..96_000)
                        .map(|k| f64::from(b.step((k == 0) as u8 as f32, much, 1.0)))
                        .collect();
                    let energy: f64 = out.iter().map(|x| x * x).sum();
                    let at = out.iter().enumerate().map(|(k, x)| k as f64 * x * x);
                    let middle = at.sum::<f64>() / energy;
                    assert!((energy - 1.0).abs() < 1e-3, "{echo}, {much}: {energy}");
                    let off = (middle - want as f64).abs();
                    assert!(off < 1.0 + 1e-3 * want as f64, "{echo}, {much}: {off}");
                }
            }
        }
    }
}
