//! Strings over a pickup: how they are let go, and what the magnet, the frets
//! and the thickness of them do.

use super::measure::*;
use super::play::*;
use crate::strings::params::{param as p, span};

/// The dry string, as a recording input would have it.
const DRY: &[(u32, f32)] = &[(p::CABINET, 0.0), (p::HUMAN, 0.0), (p::SCRAPE, 0.0)];

fn note(name: &str, sets: &[(u32, f32)], key: u8, velocity: f32, seconds: f64) -> Vec<f32> {
    let mut s = Song::of(named(name), &[DRY, sets].concat());
    s.note(0.0, key, velocity, seconds).heard(seconds)
}

#[test]
fn a_low_note_begins_when_it_is_plucked_and_not_a_period_later() {
    for name in [
        "Electric, Bridge Pickup",
        "Electric, Neck Pickup",
        "Electric Bass, Pick",
    ] {
        let x = note(name, &[], 40, 0.8, 0.3);
        let most = peak(&x);
        let first = x.iter().position(|y| y.abs() > 0.3 * most).unwrap();
        // A period of it is 583 samples.
        assert!(first < 200, "{name}: after {first} samples");
    }
}

/// How far the level of partial `n` gets from falling evenly, in decibels.
fn wavers(x: &[f32], f: f64, stiff: f64, n: usize) -> f64 {
    let n = n as f64;
    let hz = n * f * (1.0 + stiff * n * n).sqrt();
    let long = 4_800;
    let levels: Vec<f64> = (0..20)
        .map(|k| db(level(&x[3_000 + k * 2_400..][..long], 48_000.0, hz)))
        .collect();
    let m = levels.len() as f64;
    let mean = levels.iter().sum::<f64>() / m;
    let mid = (m - 1.0) / 2.0;
    let (mut up, mut all) = (0.0, 0.0);
    for (k, v) in levels.iter().enumerate() {
        up += (k as f64 - mid) * (v - mean);
        all += (k as f64 - mid).powi(2);
    }
    let off = levels.iter().enumerate();
    let off = off.map(|(k, v)| (v - mean - up / all * (k as f64 - mid)).powi(2));
    (off.sum::<f64>() / m).sqrt()
}

#[test]
fn the_high_partials_of_a_low_string_waver_and_the_lowest_do_not() {
    // On the recordings: 0.6 dB for the first four, 2 for the next six and 4.5
    // for the six after those.
    let x = note("Electric, Bridge Pickup", &[], 40, 0.8, 1.4);
    let x = &x[..];
    let f = pitch(&x[9_600..], 48_000.0, 82.41);
    let mean = |from: usize, to: usize| {
        (from..=to).map(|n| wavers(x, f, 1.6e-4, n)).sum::<f64>() / (to - from + 1) as f64
    };
    let (low, middle, high) = (mean(1, 4), mean(5, 10), mean(11, 16));
    assert!(low < 1.0, "{low}");
    assert!((1.0..4.5).contains(&middle), "{middle}");
    assert!((2.0..7.0).contains(&high), "{high}");
}

#[test]
fn nothing_a_coil_can_be_set_to_makes_it_blow_up() {
    let ids: Vec<u32> = (p::RING..p::ACTION + 1)
        .chain(p::PICKUP..192)
        .filter(|id| span(*id).is_some())
        .collect();
    let mut dice = crate::strings::touch::Hiss(0x5eed);
    for n in 0..60 {
        let name = [
            "Electric, Both",
            "Slap Bass",
            "Everlasting Guitar",
            "Lap Steel",
        ][n % 4];
        let rate = [48_000.0, 44_100.0, 192_000.0][n % 3];
        let mut sets = vec![(p::VOLUME, 0.0), (p::HUMAN, 100.0)];
        for id in &ids {
            let (lo, hi) = span(*id).unwrap();
            let x = 0.5 + 0.5 * dice.draw();
            match n % 2 {
                0 => sets.push((*id, lo + (hi - lo) * x)),
                _ if x < 0.2 => sets.push((*id, if x < 0.1 { lo } else { hi })),
                _ => {}
            }
        }
        let mut s = Song::of(named(name), &sets).at_rate(rate);
        for k in 0..12 {
            let key = 28 + (30.0 * dice.draw().abs()) as u8;
            let at = 0.06 * f64::from(k);
            s.marked(
                at,
                key,
                dice.draw().abs(),
                0.2,
                ["", "pop", "palm", "slide"][k as usize % 4],
            );
        }
        let [l, r] = s.play(0.9);
        let most = peak(&l).max(peak(&r));
        assert!(
            l.iter().chain(&r).all(|x| x.is_finite()) && most < 40.0,
            "{n}, {name} at {rate}: {most} from {sets:?}"
        );
    }
}
