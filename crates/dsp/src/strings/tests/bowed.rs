//! The bow: that the string goes round as Helmholtz saw it go, soon, in tune,
//! and wherever the instrument is played.

use super::measure::*;
use super::play::*;
use crate::strings::params::param as p;

/// Whether a wave at the bridge is the sawtooth of one corner going round: the
/// partials fall as one over their number, and faster high up, where a corner
/// is round for its length.
fn one_corner(x: &[f32], f: f64) -> Result<f64, String> {
    let f0 = pitch(x, RATE, f);
    let h: Vec<f64> = (1..=4)
        .map(|n| db(level(x, RATE, f0 * f64::from(n))))
        .collect();
    let falls: Vec<f64> = h[1..].iter().map(|l| h[0] - l).collect();
    let right = falls
        .iter()
        .zip([6.0, 9.5, 12.0])
        .all(|(a, b)| a - b > -4.5 && a - b < 3.5 + 6.0 * f / 1_000.0);
    match right {
        true => Ok(cents(f0, f)),
        false => Err(format!("{falls:.0?}")),
    }
}

#[test]
fn a_bowed_string_has_one_corner_over_the_whole_of_every_fiddle() {
    for (name, lo, hi) in [
        ("Violin", 55, 96),
        ("Viola", 48, 88),
        ("Cello", 36, 80),
        ("Double Bass", 30, 62),
        ("Erhu", 62, 88),
    ] {
        for velocity in [0.2, 0.6, 1.0] {
            for n in 0..5 {
                let key = lo + (hi - lo) * n / 4;
                let x = Song::plain(name, &[])
                    .note(0.0, key, velocity, 2.0)
                    .heard(1.2);
                let off = one_corner(&x[28_000..], hertz(key.into()))
                    .unwrap_or_else(|e| panic!("{name} {key} at {velocity}: {e}"));
                let close = if name == "Double Bass" { 4.0 } else { 2.0 };
                assert!(off.abs() < close, "{name} {key} at {velocity}: {off:+.1}");
            }
        }
    }
}

#[test]
fn it_holds_for_every_speed_and_place_and_for_half_the_pressures_there_are() {
    for (id, values) in [
        (p::BOW_SPEED, [0.05, 0.1, 0.4, 0.8]),
        (p::PLACE, [5.0, 8.0, 13.0, 16.0]),
        (p::BOW_PRESSURE, [35.0, 45.0, 60.0, 75.0]),
    ] {
        for v in values {
            for key in [55, 69, 81] {
                let x = Song::plain("Violin", &[(id, v)])
                    .note(0.0, key, 0.7, 2.0)
                    .heard(1.2);
                one_corner(&x[28_000..], hertz(key.into()))
                    .unwrap_or_else(|e| panic!("{id} at {v}, {key}: {e}"));
            }
        }
    }
}

/// How unlike each period is to the one after it: 0 for the same.
pub fn unlike(x: &[f32], period: f64) -> f64 {
    (-8..=8)
        .map(|d| {
            let p = period * (1.0 + 0.001_5 * f64::from(d));
            let (i, f) = (p as usize, p.fract() as f32);
            let (mut e, mut s) = (0.0f64, 1e-9f64);
            for n in 0..(2.0 * period) as usize {
                let y = x[n + i] + f * (x[n + i + 1] - x[n + i]);
                e += f64::from(x[n] - y).powi(2);
                s += f64::from(x[n]).powi(2) + f64::from(y).powi(2);
            }
            e / s
        })
        .fold(f64::MAX, f64::min)
}

#[test]
fn it_speaks_within_a_twentieth_of_a_second_or_a_few_periods() {
    // Guettler and Askenfelt (1997): listeners take an attack for a good one up
    // to 50 ms of scratch, or 90 of a surface sound.
    for (name, keys) in [
        ("Violin", [55, 64, 76, 88]),
        ("Cello", [36, 45, 57, 69]),
        ("Double Bass", [31, 38, 45, 55]),
    ] {
        for key in keys {
            let x = Song::plain(name, &[(p::HAIR, 0.0)])
                .note(0.0, key, 0.75, 1.0)
                .heard(0.6);
            let period = RATE / hertz(key.into());
            let hop = (0.5 * period) as usize;
            let last = x.len() - (4.2 * period) as usize - 4;
            let rough = (0..last)
                .step_by(hop)
                .rfind(|at| unlike(&x[*at..], period) > 0.06);
            let soon = rough.unwrap_or(0) as f64 / RATE;
            let most = 0.05f64.max(6.0 * period / RATE);
            assert!(soon < most, "{name} {key}: {:.0} ms", 1000.0 * soon);
        }
    }
}

#[test]
fn a_louder_note_is_a_faster_bow_and_not_another_note() {
    let play = |v| Song::plain("Violin", &[]).note(0.0, 67, v, 2.0).heard(1.0);
    let levels = [0.2, 0.4, 0.6, 0.8, 1.0].map(|v| db(rms(&play(v)[24_000..])));
    assert!(levels.windows(2).all(|w| w[1] > w[0] + 2.0), "{levels:?}");
}
