//! **The two shelves at the end of a channel**: one for the lows and one for
//! the highs, each some decibels up or down.
//!
//! Gentle ones, of the first order, as a tone control's are. A cut is the
//! exact inverse of the same boost, and either is halfway to its gain, in
//! decibels, at its frequency. Gain and frequency may be others at every
//! sample: nothing in here steps when it moves, and what comes out does
//! not depend on how it was cut into blocks.

/// A shelf's frequency as the filter has it, which [`Shelves::process`] is
/// given.
pub fn corner(hz: f32, sample_rate: f32) -> f32 {
    (std::f32::consts::PI * (hz / sample_rate).min(0.45)).tan()
}

/// How far the two lift `at` hertz, in decibels: a curve to draw. Each is its
/// frequency and its gain in decibels.
pub fn response(at: f32, low: (f32, f32), high: (f32, f32)) -> f32 {
    let f = at * at;
    let (w, a) = (low.0 * low.0, 10f32.powf(low.1 / 20.0));
    let lows = (f + w * a) / (f + w / a);
    let (w, a) = (high.0 * high.0, 10f32.powf(high.1 / 20.0));
    let highs = (a * a * f + w * a) / (f + w * a);
    10.0 * (lows * highs).log10()
}

/// The state of both, for two channels.
#[derive(Clone, Debug, Default)]
pub struct Shelves {
    low: Shelf,
    high: Shelf,
}

impl Shelves {
    /// Forget what went through.
    pub fn clear(&mut self) {
        self.low.held = [0.0; 2];
        self.high.held = [0.0; 2];
    }

    /// Through both, each with a linear gain and a [`corner`] a sample.
    pub fn process(
        &mut self,
        l: &mut [f32],
        r: &mut [f32],
        (low, low_at): (&[f32], &[f32]),
        (high, high_at): (&[f32], &[f32]),
    ) {
        let lows = low.iter().zip(low_at);
        let highs = high.iter().zip(high_at);
        for (((l, r), (&low, &low_at)), (&high, &high_at)) in
            l.iter_mut().zip(r).zip(lows).zip(highs)
        {
            // The low one adds some of what is below it, the high one some of
            // what is left without that.
            self.low.tune(low, low_at, |gain| 1.0 / gain.sqrt());
            self.high.tune(high, high_at, f32::sqrt);
            for (ch, x) in [l, r].into_iter().enumerate() {
                *x += (low - 1.0) * self.low.under(ch, *x);
                *x += (high - 1.0) * (*x - self.high.under(ch, *x));
            }
        }
    }
}

#[derive(Clone, Debug, Default)]
struct Shelf {
    /// The gain and the corner `share` was worked out for.
    tuned: (f32, f32),
    share: f32,
    held: [f32; 2],
}

impl Shelf {
    /// Put the corner `by` times as high as `at`: where it has to be for the
    /// shelf to be halfway at its own frequency with this gain.
    #[inline]
    fn tune(&mut self, gain: f32, at: f32, by: impl Fn(f32) -> f32) {
        if (gain, at) != self.tuned {
            let g = at * by(gain.max(1e-3));
            (self.tuned, self.share) = ((gain, at), g / (1.0 + g));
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
    const LOW_HZ: f32 = 150.0;
    const HIGH_HZ: f32 = 6_000.0;

    /// How many decibels louder a tone at `hz` comes out.
    fn at(hz: f32, low_db: f32, high_db: f32) -> f32 {
        heard(hz, (LOW_HZ, low_db), (HIGH_HZ, high_db))
    }

    fn heard(hz: f32, low: (f32, f32), high: (f32, f32)) -> f32 {
        let n = 48_000;
        let tone = |i: usize| (std::f32::consts::TAU * hz * i as f32 / RATE).sin();
        let mut l: Vec<f32> = (0..n).map(tone).collect();
        let mut r = vec![0.0; n];
        let rows = |(hz, db): (f32, f32)| (vec![crate::db_to_lin(db); n], vec![corner(hz, RATE); n]);
        let (low, high) = (rows(low), rows(high));
        Shelves::default().process(&mut l, &mut r, (&low.0, &low.1), (&high.0, &high.1));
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
    fn wherever_they_are_put_they_do_what_is_drawn_of_them() {
        for (low, high) in [
            ((60.0, 9.0), (2_000.0, -12.0)),
            ((1_500.0, -6.0), (700.0, 12.0)),
            ((400.0, 12.0), (3_000.0, 5.0)),
        ] {
            for hz in [30.0, 200.0, 900.0, 4_000.0] {
                let (got, drawn) = (heard(hz, low, high), response(hz, low, high));
                assert!((got - drawn).abs() < 0.3, "{low:?} {high:?} at {hz}: {got}, {drawn}");
            }
        }
    }

    #[test]
    fn flat_is_what_came_in() {
        assert_eq!(at(440.0, 0.0, 0.0), 0.0);
    }
}
