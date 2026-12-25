//! Every instrument that comes with it: as loud as the next, in tune, and
//! quiet again.

use super::measure::*;
use super::play::*;
use crate::strings::trims::{CHORD, MOST, NOTE};
use crate::winds::instruments::{Instrument, FAMILIES, INSTRUMENTS};
use crate::winds::params::{param as p, Values};
use crate::winds::trims::TRIMS;
use crate::LoudnessMeter;

/// Whether it is for one note at a time.
fn alone(v: &Values) -> bool {
    v.get(p::PLAYERS) < 2.0 && v.get(p::OVERLAP) < 1.5
}

/// The loudest 400 ms there is in it.
fn loudest(l: &[f32], r: &[f32]) -> f32 {
    let mut meter = LoudnessMeter::new();
    meter.prepare(48_000.0);
    let mut most = f32::MIN;
    for (k, (l, r)) in l.iter().zip(r).enumerate() {
        meter.push(*l, *r);
        if k % 4_800 == 4_799 {
            most = most.max(meter.lufs());
        }
    }
    most
}

/// A key so far up its range, from 0 to 1.
fn up(v: &Values, at: f32) -> u8 {
    let (lo, hi) = v.range();
    lo + (f32::from(hi - lo) * at) as u8
}

/// As many notes as are played at once.
fn handful(v: &Values) -> Vec<u8> {
    let low = up(v, 0.2);
    match alone(v) {
        true => vec![low],
        false => [0, 7, 12, 16].map(|k| low + k).to_vec(),
    }
}

/// The peak of them, in dB.
fn at_most(i: &Instrument, velocity: f32, sets: &[(u32, f32)]) -> f32 {
    let v = values(i);
    let mut most = 0.0f32;
    for keys in [handful(&v), vec![up(&v, 0.95)]] {
        let [l, r] = Song::of(i, sets).chord(0.0, &keys, velocity, 0.8).play(0.8);
        most = most.max(peak(&l)).max(peak(&r));
    }
    20.0 * most.log10()
}

/// How loud it is as it is meant to be played, with nothing turned up, against
/// how loud it is to be: over a few places in its range. Or how far what is
/// blown as hard as can be is from [`MOST`], if that is less.
fn off(i: &Instrument) -> f32 {
    let v = values(i);
    let (mut sum, places) = (0.0, [0.2, 0.4, 0.6]);
    let slow = 1.0 + f64::from(v.get(p::ATTACK)) / 250.0;
    for at in places {
        let base = up(&v, at);
        let chord = [base, base + 7, base + 12, base + 16];
        let off = |notes: &[u8], to: f32| {
            let mut s = Song::of(i, &[(p::VOLUME, 0.0)]);
            s.chord(0.0, notes, 0.8, slow);
            let [l, r] = s.play(slow + 0.1);
            to - loudest(&l, &r)
        };
        sum += match alone(&v) {
            true => off(&chord[..1], NOTE),
            // As many play one note as four, and it is about as loud.
            false => 0.5 * (off(&chord[..1], NOTE) + off(&chord, CHORD)),
        };
    }
    (sum / places.len() as f32).min(MOST - at_most(i, 1.0, &[(p::VOLUME, 0.0)]))
}

/// Every instrument, four at a time: there are many.
fn each<T: Send>(what: impl Fn(&'static Instrument) -> T + Sync) -> Vec<T> {
    let part = INSTRUMENTS.len().div_ceil(4);
    std::thread::scope(|s| {
        let parts = INSTRUMENTS.chunks(part);
        let all: Vec<_> = parts
            .map(|is| s.spawn(|| is.iter().map(&what).collect::<Vec<T>>()))
            .collect();
        all.into_iter()
            .flat_map(|t| t.join().unwrap_or_else(|e| std::panic::resume_unwind(e)))
            .collect()
    })
}

/// How many dB louder it is with every octave up, by ear.
fn slope(i: &Instrument, sets: &[(u32, f32)]) -> f32 {
    let v = values(i);
    let at = [0.05, 0.25, 0.5, 0.75, 0.95].map(|at| {
        let key = up(&v, at);
        let mut s = Song::of(i, &[&[(p::PLAYERS, 1.0), (p::KIND, 0.0)], sets].concat());
        let [l, r] = s.note(0.0, key, 0.75, 1.0).play(1.0);
        (f32::from(key) / 12.0, loudest(&l, &r))
    });
    let mean = |f: &dyn Fn(&(f32, f32)) -> f32| at.iter().map(f).sum::<f32>() / 5.0;
    let (x, y) = (mean(&|a| a.0), mean(&|a| a.1));
    mean(&|a| (a.0 - x) * (a.1 - y)) / mean(&|a| (a.0 - x) * (a.0 - x))
}

#[test]
#[ignore = "measures the trims again"]
fn print_the_trims() {
    for (i, off) in INSTRUMENTS.iter().zip(each(off)) {
        println!("    {off:.1}, // {}", i.name);
    }
}

#[test]
#[ignore = "how much louder each gets, with nothing done about it"]
fn print_the_slopes() {
    for (i, by) in INSTRUMENTS
        .iter()
        .zip(each(|i| slope(i, &[(p::BALANCE, 0.0)])))
    {
        println!("{by:.2}\t{}", i.name);
    }
}

#[test]
fn the_trims_are_current() {
    assert_eq!(TRIMS.len(), INSTRUMENTS.len());
    for ((i, trim), off) in INSTRUMENTS.iter().zip(TRIMS).zip(each(off)) {
        assert!((off - trim).abs() < 1.0, "{}: {off:.1}, not {trim}", i.name);
    }
}

#[test]
fn no_end_of_an_instrument_is_left_behind_by_the_other() {
    let one = |i: &&Instrument| values(i).get(p::KIND) < 0.5;
    let all = INSTRUMENTS.iter().zip(each(|i| slope(i, &[])));
    for (i, by) in all.filter(|a| one(&a.0)) {
        assert!(
            (-1.5..3.5).contains(&by),
            "{}: {by:.1} dB an octave",
            i.name
        );
    }
}

#[test]
fn every_instrument_is_in_a_family_and_has_a_name_of_its_own() {
    for (n, i) in INSTRUMENTS.iter().enumerate() {
        assert!(FAMILIES.contains(&i.family), "{}", i.name);
        assert!(INSTRUMENTS[..n].iter().all(|o| o.name != i.name));
        // Nothing is set to what it cannot be.
        let mut v = Values::default();
        for (id, x) in i.params() {
            v.set(id, x);
            assert_eq!(v.get(id), x, "{}: {id}", i.name);
        }
        let (lo, hi) = v.range();
        assert!(hi >= lo + 12, "{}: {lo} to {hi}", i.name);
    }
    for f in FAMILIES {
        assert!(INSTRUMENTS.iter().any(|i| i.family == *f));
    }
}

#[test]
fn a_new_one_is_the_first_instrument_and_says_so_in_full() {
    let fresh = crate::winds::fresh();
    assert_eq!(fresh.len(), Values::default().infos().len());
    assert_eq!(Values::of(&fresh), values(&INSTRUMENTS[0]));
}

#[test]
fn every_instrument_is_in_tune_over_its_range_however_hard_it_is_blown() {
    each(|i| {
        let v = values(i);
        let (lo, hi) = (v.get(p::LOWEST) as u8, v.get(p::HIGHEST) as u8);
        for (n, velocity) in [0.25, 1.0, 0.6, 0.9, 0.4].into_iter().enumerate() {
            let key = lo + ((hi - lo) as usize * n / 4) as u8;
            // What takes seconds to begin is given a moment here, and what is
            // nearly all breath has a note in it all the same.
            let mut s = Song::plain(i.name, &[(p::ATTACK, 15.0), (p::AIR, 5.0)]);
            let x = s.note(0.0, key, velocity, 1.4).heard(1.4);
            let f = hertz(key.into());
            let off = cents(pitch(&x[24_000..], RATE, f), f);
            // Eight hertz has not been round often by then.
            let close = if key < 20 { 8.0 } else { 3.0 };
            assert!(
                off.abs() < close,
                "{} {key} at {velocity}: {off:+.1}",
                i.name
            );
        }
    });
}

#[test]
fn every_instrument_falls_silent_and_stays_so() {
    each(|i| {
        let v = values(i);
        let (lo, hi) = v.range();
        let mut s = Song::of(i, &[(p::ROOM, 0.0)]);
        for (n, key) in [lo, up(&v, 0.5), hi].into_iter().enumerate() {
            s.note(0.2 * n as f64, key, 0.9, 0.3);
        }
        s.note(1.0, up(&v, 0.5), 1.0, 0.5);
        let [l, r] = s.play(5.0);
        let end = 4 * 48_000;
        let left = l[end..].iter().chain(&r[end..]).find(|x| **x != 0.0);
        assert!(left.is_none(), "{}: {left:?}", i.name);
        let all = l.iter().chain(&r);
        let slow = all.clone().filter(|x| x.is_subnormal()).count();
        assert!(
            slow < 50,
            "{}: {slow} numbers too small to be quick",
            i.name
        );
        assert!(all.clone().all(|x| x.is_finite()), "{}", i.name);
    });
}

#[test]
fn a_note_is_as_loud_as_the_others_and_a_handful_is_under_full_scale() {
    let measured = each(|i| {
        let key = up(&values(i), 0.4);
        let [l, r] = Song::of(i, &[]).note(0.0, key, 0.8, 1.0).play(1.0);
        let note = db(rms(&[l, r].concat()));
        (note, at_most(i, 0.8, &[]), at_most(i, 1.0, &[]))
    });
    for (i, (note, chord, hard)) in INSTRUMENTS.iter().zip(measured) {
        println!("{:26} {note:6.1}, {chord:6.1}, {hard:6.1}", i.name);
        assert!((-39.0..-15.0).contains(&note), "{}: {note:.1}", i.name);
        assert!(chord < -2.0, "{}: {chord:.1}", i.name);
        assert!(hard < 0.0, "{}: {hard:.1}", i.name);
    }
}
