//! **Reading a frame between its samples**, for a voice whose pitch moves
//! while the frame is read.
//!
//! A frame holds steady sines. Read one sample a sample and they stay where
//! they were made; read it faster or slower, by exactly as much as the pitch
//! has moved since, and every partial follows the pitch inside the frame
//! (see [`super::engine`]). Where the reading falls between two samples the
//! value is worked out from those around it:
//!
//! * four points of a Lagrange cubic, at Eco: flat to a fifth of the rate and
//!   12 dB down at nine-tenths of the top, which only the highest partials of a
//!   bend ever see;
//! * a windowed sinc of twelve or twenty-four points, at Good and Best, out of
//!   a table of 512 phases with a straight line between two: flat to within a
//!   tenth of a decibel to 15 and 19 kHz.
//!
//! When the pitch does not move the reading falls on the samples, and nothing
//! is worked out at all.

/// How a frame is read between samples.
pub enum Reading {
    Cubic,
    Sinc {
        taps: usize,
        /// `PHASES + 1` rows of `taps`, each summing to one.
        table: Vec<f32>,
    },
}

const PHASES: usize = 512;

impl Reading {
    pub fn new(taps: usize) -> Reading {
        if taps <= 4 {
            return Reading::Cubic;
        }
        // Kaiser's beta for some 70 dB, at the lengths used.
        let beta = match taps {
            0..=12 => 6.5,
            _ => 8.0,
        };
        let half = (taps / 2) as f64;
        let i0 = |x: f64| {
            // The modified Bessel function of the first kind, by its series.
            let (mut sum, mut term) = (1.0, 1.0);
            for k in 1..40 {
                term *= (x / (2.0 * k as f64)).powi(2);
                sum += term;
            }
            sum
        };
        let mut table = Vec::with_capacity((PHASES + 1) * taps);
        for p in 0..=PHASES {
            let d = p as f64 / PHASES as f64;
            let row: Vec<f64> = (0..taps)
                .map(|t| {
                    let x = t as f64 - (half - 1.0) - d;
                    let sinc = match x.abs() < 1e-12 {
                        true => 1.0,
                        false => (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x),
                    };
                    let w = (1.0 - (x / half).powi(2)).max(0.0);
                    sinc * i0(beta * w.sqrt()) / i0(beta)
                })
                .collect();
            let sum: f64 = row.iter().sum();
            table.extend(row.iter().map(|v| (v / sum) as f32));
        }
        Reading::Sinc { taps, table }
    }

    /// How many samples before the one read it looks at, and after.
    pub fn reach(&self) -> (usize, usize) {
        match self {
            Reading::Cubic => (1, 2),
            Reading::Sinc { taps, .. } => (taps / 2 - 1, taps / 2),
        }
    }

    /// Both channels at `at + d`, `d` from 0 to 1.
    #[inline]
    pub fn read(&self, l: &[f32], r: &[f32], at: usize, d: f32) -> (f32, f32) {
        match self {
            Reading::Cubic => {
                let (a, b, c) = (d + 1.0, d - 1.0, d - 2.0);
                let h = [
                    -d * b * c * (1.0 / 6.0),
                    a * b * c * 0.5,
                    -a * d * c * 0.5,
                    a * d * b * (1.0 / 6.0),
                ];
                let (l, r) = (&l[at - 1..at + 3], &r[at - 1..at + 3]);
                let mut out = (0.0, 0.0);
                for k in 0..4 {
                    out.0 += h[k] * l[k];
                    out.1 += h[k] * r[k];
                }
                out
            }
            Reading::Sinc { taps, table } => match taps {
                12 => sinc::<12>(table, l, r, at, d),
                24 => sinc::<24>(table, l, r, at, d),
                _ => unreachable!("{taps} points"),
            },
        }
    }
}

#[inline]
fn sinc<const T: usize>(table: &[f32], l: &[f32], r: &[f32], at: usize, d: f32) -> (f32, f32) {
    let x = d * PHASES as f32;
    let p = (x as usize).min(PHASES - 1);
    let a = x - p as f32;
    let rows = &table[p * T..][..2 * T];
    let (h0, h1) = rows.split_at(T);
    let from = at + 1 - T / 2;
    let l: &[f32; T] = l[from..from + T].try_into().unwrap();
    let r: &[f32; T] = r[from..from + T].try_into().unwrap();
    let (mut ol, mut or) = (0.0, 0.0);
    for k in 0..T {
        let h = h0[k] + a * (h1[k] - h0[k]);
        ol += h * l[k];
        or += h * r[k];
    }
    (ol, or)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How far from a sine of `cycles` a sample the reading is, at its worst,
    /// at many places between samples.
    fn worst(reading: &Reading, cycles: f64) -> f64 {
        let w = 2.0 * std::f64::consts::PI * cycles;
        let s: Vec<f32> = (0..64).map(|t| (w * t as f64 + 0.3).sin() as f32).collect();
        let mut worst = 0.0f64;
        for k in 0..97 {
            let d = k as f32 / 97.0;
            let (got, _) = reading.read(&s, &s, 30, d);
            let want = (w * (30.0 + f64::from(d)) + 0.3).sin();
            worst = worst.max((f64::from(got) - want).abs());
        }
        worst
    }

    #[test]
    fn a_reading_between_samples_is_the_sine_that_was_sampled() {
        let db = |x: f64| 20.0 * x.log10();
        let cubic = Reading::new(4);
        assert!(db(worst(&cubic, 0.05)) < -50.0);
        let good = Reading::new(12);
        let best = Reading::new(24);
        for (reading, top, most) in [(&good, 0.30, -40.0), (&best, 0.39, -40.0)] {
            let at = db(worst(reading, top));
            assert!(at < most, "{at:.1} dB at {top}");
            assert!(db(worst(reading, 0.1)) < -60.0);
        }
        // On a sample it is the sample.
        for reading in [&cubic, &good, &best] {
            let s: Vec<f32> = (0..64).map(|t| (t as f32 * 0.37).sin()).collect();
            assert_eq!(reading.read(&s, &s, 30, 0.0).0, s[30]);
        }
    }
}
