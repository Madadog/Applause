//! A string whose losses stop growing at some height: one of steel, over a
//! pickup.

use super::measure::*;
use super::string::{tapped, wants};
use crate::strings::fit::Wants;

const RATES: [f64; 3] = [44_100.0, 48_000.0, 96_000.0];

fn steel(rate: f64, note: i32, ring: f64, high: f64) -> (Wants, f64) {
    let f = 440.0 * 2f64.powf((f64::from(note) - 69.0) / 12.0);
    let w = Wants {
        ring,
        high,
        knee: 5_500.0,
        ..wants(rate, f)
    };
    (w, f)
}

#[test]
fn it_is_in_tune_and_rings_as_long_as_it_is_told_to() {
    for rate in RATES {
        for note in [28, 40, 55, 64, 76, 88] {
            for (long, high) in [(8.0, 1.5), (4.0, 0.2), (0.4, 0.1)] {
                if note > 80 && high < 0.05 * long + 0.01 {
                    // More than a filter can do to so short a string, this one
                    // or the other: it keeps its pitch, and some of its highs.
                    continue;
                }
                let (w, f) = steel(rate, note, long, high);
                let x = tapped(&w, (long * 0.6).min(3.0));
                let low = ring(&x, rate, f, f);
                assert!((low / long - 1.0).abs() < 0.07, "{note}: {low} of {long}");
                let got = pitch(&x[(0.02 * rate) as usize..], rate, f);
                let off = cents(got, f);
                assert!(off.abs() < 1.0, "{rate} {note} {long}: {off:.2} cents");
                let n = (4000.0 / f).round().max(3.0);
                let to = (1.5 * high * rate) as usize;
                let top = ring(&x[..to.min(x.len())], rate, n * f, f);
                let at = 1.0 / long + (1.0 / high - 1.0 / long) * ((n * f).powi(2) - f * f) / 16e6;
                assert!(
                    (top * at - 1.0).abs() < 0.15,
                    "{rate} {note} partial {n}: {top} of {}",
                    1.0 / at
                );
            }
        }
    }
}

#[test]
fn a_partial_at_8_khz_lasts_half_as_long_as_one_at_4() {
    // Measured on the plain strings of an electric guitar: 0.84 of 1.5 s on
    // the second, 1.1 of 1.7 on the first, 0.5 of 0.9 on the fourth.
    for (note, high) in [(50, 0.9), (59, 1.5), (64, 1.7)] {
        let (w, f) = steel(48_000.0, note, 7.0, high);
        let x = tapped(&w, 1.5);
        let at = |hz: f64| ring(&x[2_000..48_000], 48_000.0, (hz / f).round() * f, f);
        let part = at(8_000.0) / at(4_000.0);
        assert!((0.45..0.65).contains(&part), "{note}: {part}");
        // Without it they last a quarter or so.
        let x = tapped(&Wants { knee: 0.0, ..w }, 1.5);
        let at = |hz: f64| ring(&x[2_000..48_000], 48_000.0, (hz / f).round() * f, f);
        assert!(at(8_000.0) / at(4_000.0) < 0.4, "{note}");
    }
}
