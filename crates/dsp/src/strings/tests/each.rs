//! What one string of a neck is by itself, how old the strings are, and what
//! makes a line of notes that overlap.

use super::measure::{cents, db, level, pitch, rms};
use super::play::{hertz, Song, RATE};
use crate::strings::params::param as p;

fn frames(seconds: f64) -> usize {
    (seconds * RATE) as usize
}

const STILL: (u32, f32) = (p::HUMAN, 0.0);

/// The open strings of a guitar: E A D G B E, and the key of each.
const OPEN: [u8; 6] = [40, 45, 50, 55, 59, 64];

#[test]
fn one_string_is_off_by_as_many_cents_as_it_is_set_to() {
    for (n, off) in [(0u32, 20.0f32), (3, -35.0), (5, 50.0)] {
        let sets = [STILL, (p::STRING_CENTS + n, off)];
        for (k, key) in OPEN.iter().enumerate() {
            let x = Song::plain("Steel Guitar", &sets)
                .note(0.0, *key, 0.7, 1.0)
                .heard(1.0);
            let plain = Song::plain("Steel Guitar", &[STILL])
                .note(0.0, *key, 0.7, 1.0)
                .heard(1.0);
            let f = hertz(f64::from(*key));
            let of = |x: &[f32]| pitch(&x[frames(0.2)..frames(0.9)], RATE, f);
            let by = cents(of(&x), of(&plain));
            let wanted = if k as u32 == n { f64::from(off) } else { 0.0 };
            assert!(
                (by - wanted).abs() < 1.5,
                "string {k} with {n} at {off}: {by:.1}"
            );
        }
    }
}

#[test]
fn one_string_is_louder_or_softer_and_to_one_side() {
    let sets = [
        STILL,
        (p::STRING_LEVEL + 4, -12.0),
        (p::STRING_PAN + 1, 100.0),
    ];
    for (k, key) in OPEN.iter().enumerate() {
        let [l, r] = Song::plain("Steel Guitar", &sets)
            .note(0.0, *key, 0.7, 1.0)
            .play(1.0);
        let [pl, pr] = Song::plain("Steel Guitar", &[STILL])
            .note(0.0, *key, 0.7, 1.0)
            .play(1.0);
        let all = |l: &[f32], r: &[f32]| (rms(l).powi(2) + rms(r).powi(2)).sqrt();
        let by = db(all(&l, &r) / all(&pl, &pr));
        let side = db(rms(&r) / rms(&l)) - db(rms(&pr) / rms(&pl));
        match k {
            4 => assert!((by + 12.0).abs() < 0.5, "string 5: {by:.1} dB"),
            1 => assert!(side > 6.0, "string 2: {side:.1} dB to the right"),
            _ => assert!(
                by.abs() < 0.2 && side.abs() < 0.2,
                "string {k}: {by:.2} {side:.2}"
            ),
        }
    }
}

/// Old strings: the highs are gone in a moment and the note does not last,
/// all of them or the one.
#[test]
fn old_strings_are_dull_and_short() {
    let high = |x: &[f32]| {
        // What is over 1.5 kHz, a third of a second in.
        let k = 1.0 - (-std::f64::consts::TAU * 1500.0 / RATE).exp();
        let (mut low, mut sum) = (0.0f64, 0.0f64);
        for &v in &x[frames(0.3)..frames(0.5)] {
            low += k * (f64::from(v) - low);
            sum += (f64::from(v) - low).powi(2);
        }
        sum.sqrt()
    };
    let play = |sets: &[(u32, f32)], key: u8| {
        Song::plain("Steel Guitar", &[&[STILL], sets].concat())
            .note(0.0, key, 0.8, 3.0)
            .heard(3.0)
    };
    let (new, old) = (play(&[], 45), play(&[(p::AGE, 100.0)], 45));
    assert!(
        db(high(&old) / high(&new)) < -12.0,
        "{:.1}",
        db(high(&old) / high(&new))
    );
    let late = |x: &[f32]| rms(&x[frames(2.0)..frames(2.5)]) / rms(&x[frames(0.1)..frames(0.3)]);
    assert!(
        db(late(&old) / late(&new)) < -6.0,
        "{:.1}",
        db(late(&old) / late(&new))
    );
    // Half as old is between the two.
    let half = play(&[(p::AGE, 50.0)], 45);
    assert!(high(&half) < high(&new) && high(&half) > high(&old));
    // One old string among new ones.
    let one = [(p::STRING_AGE + 1, 100.0)];
    assert!(db(high(&play(&one, 45)) / high(&new)) < -12.0);
    assert!(db(high(&play(&one, 52)) / high(&play(&[], 52))).abs() < 0.1);
}

/// Two keys, the second while the first is held. On an instrument that makes a
/// line of that, the first note is gone when the second begins; if they are a
/// chord, both are there.
fn first_after_second(sets: &[(u32, f32)], apart: f64, velocity: f32) -> f64 {
    let x = Song::plain("Electric, Lead", &[&[STILL], sets].concat())
        .note(0.0, 64, 0.7, 1.5)
        .note(apart, 67, velocity, 1.5)
        .heard(1.2);
    let f = hertz(64.0);
    let before = level(&x[frames(apart - 0.08).max(0)..frames(apart)], RATE, f);
    let after = level(&x[frames(apart + 0.25)..frames(apart + 0.45)], RATE, f);
    db(after / before)
}

#[test]
fn keys_that_go_down_almost_together_are_a_chord_if_that_is_asked_for() {
    // With no window, as it was: any overlap is a line.
    let none = [(p::SLUR_TOGETHER, 0.0)];
    assert!(first_after_second(&none, 0.15, 0.7) < -20.0);
    let window = [(p::SLUR_TOGETHER, 40.0)];
    // Within the window: a chord. The first is still there.
    let chord = first_after_second(&window, 0.1, 0.7);
    assert!(chord < -20.0, "0.1 s apart is no chord: {chord:.1}");
    let x = Song::plain("Electric, Lead", &[STILL, window[0]])
        .note(0.0, 64, 0.7, 1.5)
        .note(0.025, 67, 0.7, 1.5)
        .heard(0.8);
    let (a, b) = (hertz(64.0), hertz(67.0));
    let both = |f: f64| level(&x[frames(0.3)..frames(0.6)], RATE, f);
    assert!(
        db(both(a) / both(b)).abs() < 12.0,
        "{:.1}",
        db(both(a) / both(b))
    );
    let y = Song::plain("Electric, Lead", &[STILL, none[0]])
        .note(0.0, 64, 0.7, 1.5)
        .note(0.025, 67, 0.7, 1.5)
        .heard(0.8);
    let one = |f: f64| level(&y[frames(0.3)..frames(0.6)], RATE, f);
    assert!(db(one(a) / one(b)) < -20.0, "{:.1}", db(one(a) / one(b)));
    // The instrument as it comes has a window: a chord put down by a hand is
    // one.
    let z = Song::plain("Electric, Lead", &[STILL])
        .note(0.0, 64, 0.7, 1.5)
        .note(0.025, 67, 0.7, 1.5)
        .heard(0.8);
    let as_it_comes = |f: f64| level(&z[frames(0.3)..frames(0.6)], RATE, f);
    assert!(db(as_it_comes(a) / as_it_comes(b)).abs() < 12.0);
}

#[test]
fn a_note_struck_harder_than_a_slur_may_be_is_struck() {
    // What is plucked has the knock of a pick at its beginning, and what a
    // finger hammers on has not: the 5 ms after it begins, over 3 kHz.
    let click = |sets: &[(u32, f32)], velocity: f32| {
        let x = Song::plain(
            "Steel Guitar",
            &[&[STILL, (p::OVERLAP, 1.0)], sets].concat(),
        )
        .note(0.0, 64, 0.7, 1.5)
        .note(0.3, 66, velocity, 1.0)
        .heard(1.0);
        let k = 1.0 - (-std::f64::consts::TAU * 3000.0 / RATE).exp();
        let (mut low, mut sum) = (0.0f64, 0.0f64);
        for &v in &x[frames(0.29)..frames(0.32)] {
            low += k * (f64::from(v) - low);
            sum += (f64::from(v) - low).powi(2);
        }
        sum.sqrt()
    };
    let (slurred, struck) = (click(&[], 0.9), click(&[(p::SLUR_BELOW, 70.0)], 0.9));
    assert!(
        struck > 2.0 * slurred,
        "struck {struck:e}, slurred {slurred:e}"
    );
    // Softer than that it is a slur as before.
    let (a, b) = (click(&[], 0.5), click(&[(p::SLUR_BELOW, 70.0)], 0.5));
    assert!((a - b).abs() < 1e-9, "{a:e} {b:e}");
}

#[test]
fn a_slur_reaches_as_far_as_it_is_set_to() {
    // A fourth is in reach of a slur on one string, an octave is not: unless
    // it is set to be.
    let gone = |sets: &[(u32, f32)], to: u8| {
        let x = Song::plain(
            "Steel Guitar",
            &[&[STILL, (p::OVERLAP, 1.0)], sets].concat(),
        )
        .note(0.0, 52, 0.7, 1.5)
        .note(0.3, to, 0.6, 1.0)
        .heard(1.0);
        let f = hertz(52.0);
        db(level(&x[frames(0.5)..frames(0.8)], RATE, f)
            / level(&x[frames(0.1)..frames(0.3)], RATE, f))
    };
    assert!(gone(&[], 57) < -20.0, "{:.1}", gone(&[], 57));
    assert!(gone(&[], 62) > -15.0, "{:.1}", gone(&[], 62));
    assert!(gone(&[(p::SLUR_REACH, 12.0)], 62) < -20.0);
    assert!(gone(&[(p::SLUR_REACH, 3.0)], 57) > -15.0);
}
