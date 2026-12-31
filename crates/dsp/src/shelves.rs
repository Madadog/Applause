//! **The two shelves at the end of a channel**: one for the lows and one for
//! the highs, each some decibels up or down.
//!
//! Gentle ones, of the first order, as a tone control's are. A cut is the
//! exact inverse of the same boost, and either is halfway, in decibels, at
//! [`LOW_HZ`] or [`HIGH_HZ`] whatever it is set to. A gain may be another at
//! every sample: nothing in here steps when it moves, and what comes out does
//! not depend on how it was cut into blocks.

/// Where the low shelf is halfway to its gain.
pub const LOW_HZ: f32 = 150.0;
/// Where the high shelf is.
pub const HIGH_HZ: f32 = 6_000.0;

/// The state of both, for two channels.
#[derive(Clone, Debug)]
pub struct Shelves {
    low: Shelf,
    high: Shelf,
}

impl Shelves {
    pub fn new(sample_rate: f32) -> Self {
        let at = |hz: f32| (std::f32::consts::PI * (hz / sample_rate).min(0.45)).tan();
        Self {
            low: Shelf::new(at(LOW_HZ)),
            high: Shelf::new(at(HIGH_HZ)),
        }
    }

    /// Forget what went through.
    pub fn clear(&mut self) {
        self.low.held = [0.0; 2];
        self.high.held = [0.0; 2];
    }

    /// Through both, each with a linear gain a sample.
    pub fn process(&mut self, l: &mut [f32], r: &mut [f32], low: &[f32], high: &[f32]) {
        for (((l, r), &low), &high) in l.iter_mut().zip(r).zip(low).zip(high) {
            // The low one adds some of what is below it, the high one some of
            // what is left without that.
            self.low.tune(low, 1.0 / low.max(1e-3).sqrt());
            self.high.tune(high, high.max(1e-3).sqrt());
            for (ch, x) in [l, r].into_iter().enumerate() {
                *x += (low - 1.0) * self.low.under(ch, *x);
                *x += (high - 1.0) * (*x - self.high.under(ch, *x));
            }
        }
    }
}

#[derive(Clone, Debug)]
struct Shelf {
    /// Its frequency, as the tangent of half the angle a sample.
    at: f32,
    /// The gain `share` was worked out for.
    gain: f32,
    share: f32,
    held: [f32; 2],
}

impl Shelf {
    fn new(at: f32) -> Self {
        Self {
            at,
            gain: f32::NAN,
            share: 0.0,
            held: [0.0; 2],
        }
    }

    /// Put the corner `by` times as high: where it has to be for the shelf to
    /// be halfway at its own frequency with this gain.
    #[inline]
    fn tune(&mut self, gain: f32, by: f32) {
        if gain != self.gain {
            let g = self.at * by;
            (self.gain, self.share) = (gain, g / (1.0 + g));
        }
    }

    /// What of `x` is below the corner.
    #[inline]
    fn under(&mut self, ch: usize, x: f32) -> f32 {
        let v = (x - self.held[ch]) * self.share;
        let y = v + self.held[ch];
        self.held[ch] = y + v;
        y
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f32 = 48_000.0;

    /// How many decibels louder a tone at `hz` comes out.
    fn at(hz: f32, low_db: f32, high_db: f32) -> f32 {
        let n = 48_000;
        let tone = |i: usize| (std::f32::consts::TAU * hz * i as f32 / RATE).sin();
        let mut l: Vec<f32> = (0..n).map(tone).collect();
        let mut r = vec![0.0; n];
        let gain = |db: f32| vec![crate::db_to_lin(db); n];
        Shelves::new(RATE).process(&mut l, &mut r, &gain(low_db), &gain(high_db));
        assert!(r.iter().all(|x| *x == 0.0), "one side is on the other");
        let rms = |x: &[f32]| (x.iter().map(|x| x * x).sum::<f32>() / x.len() as f32).sqrt();
        let before: Vec<f32> = (n / 2..n).map(tone).collect();
        20.0 * (rms(&l[n / 2..]) / rms(&before)).log10()
    }

    #[test]
    fn each_reaches_its_gain_is_halfway_at_its_frequency_and_leaves_the_rest() {
        for db in [-12.0, -6.0, 6.0, 12.0] {
            for (hz, low, high, want) in [
                (15.0, db, 0.0, db),
                (LOW_HZ, db, 0.0, db * 0.5),
                (HIGH_HZ, db, 0.0, 0.0),
                (HIGH_HZ, 0.0, db, db * 0.5),
                (LOW_HZ, 0.0, db, 0.0),
                (22_000.0, 0.0, db, db),
            ] {
                let got = at(hz, low, high);
                assert!((got - want).abs() < 0.6, "{low} {high} at {hz}: {got}, not {want}");
            }
        }
    }

    #[test]
    fn flat_is_what_came_in() {
        assert_eq!(at(440.0, 0.0, 0.0), 0.0);
    }
}
