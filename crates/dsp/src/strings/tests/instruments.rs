//! Every instrument that comes with it: as loud as the next, in tune, and
//! quiet again.

use super::measure::*;
use super::play::*;
use crate::strings::instruments::{Instrument, FAMILIES, INSTRUMENTS};
use crate::strings::params::{param as p, Hands, Values};
use crate::strings::scale;
use crate::strings::trims::{CHORD, MOST, NOTE, TRIMS};
use crate::strings::ways::Tool;
use crate::LoudnessMeter;

/// Whether it is for one note at a time.
fn alone(i: &Instrument) -> bool {
    let v = values(i);
    let line = v.get(p::OVERLAP) > 1.5;
    // A section that divides a chord plays it, line or no line.
    v.hands() == Hands::Neck
        && !divided(&v)
        && (line || i.family == "Basses" || v.strings().played().len() < 3)
}

fn divided(v: &Values) -> bool {
    v.get(p::PLAYERS) > 1.0 && v.get(p::DIVIDE) > 0.5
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

/// As many notes as are struck at once: every string open, or two hands' worth.
fn handful(i: &Instrument) -> Vec<u8> {
    let v = values(i);
    match v.hands() {
        Hands::Neck => {
            let all = v.strings();
            let mut keys: Vec<u8> = all.played().iter().take(6).map(|k| *k as u8).collect();
            keys.dedup();
            keys
        }
        _ => {
            let low = range(&v).0.max(36);
            [0, 7, 12, 16, 19, 24].map(|k| low + k).to_vec()
        }
    }
}

/// The peak of them, in dB.
fn at_most(i: &Instrument, velocity: f32, sets: &[(u32, f32)]) -> f32 {
    let mut s = Song::of(i, sets);
    let [l, r] = s.chord(0.0, &handful(i), velocity, 1.0).play(1.0);
    20.0 * peak(&l).max(peak(&r)).log10()
}

/// How loud it is as it is meant to be played, with nothing turned up, against
/// how loud it is to be: over a few places in its range. Or how far what is
/// struck as hard as can be is from [`MOST`], if that is less.
fn off(i: &Instrument) -> f32 {
    let (lo, hi) = range(&values(i));
    let wide = f32::from(hi - lo);
    let (mut sum, places) = (0.0, [0.15, 0.35, 0.55]);
    for at in places {
        let base = lo + (wide * at) as u8;
        let chord = [base, base + 7, base + 12, base + 16];
        let off = |notes: &[u8], to: f32| {
            let mut s = Song::of(i, &[(p::VOLUME, 0.0)]);
            s.chord(0.0, notes, 0.8, 1.2);
            let [l, r] = s.play(1.4);
            to - loudest(&l, &r)
        };
        sum += match (alone(i), divided(&values(i))) {
            (true, _) => off(&chord[..1], NOTE),
            (_, false) => off(&chord, CHORD),
            // As many play one note as four, and it is as loud: so it is too
            // loud for the one by as much as it is too soft for the other.
            _ => 0.5 * (off(&chord[..1], NOTE) + off(&chord, CHORD)),
        };
    }
    (sum / places.len() as f32).min(MOST - at_most(i, 1.0, &[(p::VOLUME, 0.0)]))
}

#[test]
#[ignore = "measures the trims again"]
fn print_the_trims() {
    for i in INSTRUMENTS {
        println!("    {:.1}, // {}", off(i), i.name);
    }
}

#[test]
fn the_trims_are_current() {
    assert_eq!(TRIMS.len(), INSTRUMENTS.len());
    for (i, trim) in INSTRUMENTS.iter().zip(TRIMS) {
        let off = off(i);
        assert!((off - trim).abs() < 1.0, "{}: {off:.1}, not {trim}", i.name);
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
    }
    for f in FAMILIES {
        assert!(INSTRUMENTS.iter().any(|i| i.family == *f));
    }
}

/// A project that says nothing of its strings was saved when they were this,
/// and has to find them so: what is made with nothing said is never made
/// better. What is new is said: see `fresh`.
#[test]
fn before_anybody_touches_it_it_is_what_it_always_was() {
    assert_eq!(values(named("Nylon Guitar, As It Was")), Values::default());
    let fresh: Vec<(u32, f32)> = crate::strings::fresh();
    assert_eq!(fresh.len(), Values::default().infos().len());
    let mut v = Values::default();
    for &(id, x) in &fresh {
        v.set(id, x);
    }
    assert_eq!(v, values(&INSTRUMENTS[0]));
}

#[test]
fn every_instrument_is_in_tune_over_its_range_however_hard_it_is_played() {
    // Nothing that is there to make it less than exact: those have tests of
    // their own, and what buzzes against its bridge, or has a bolt in it, or is
    // kept going by a magnet that leads it, is as far off as it really would be.
    let close = |name: &str| match name {
        "Prepared Piano" | "Wire Gamelan" => None,
        "Shamisen" | "Tanpura" | "Jawari Bass" | "Everlasting Guitar" => None,
        "Bowed Piano" | "Sitar" => Some(5.0),
        _ => Some(2.0),
    };
    for i in INSTRUMENTS {
        let Some(close) = close(i.name) else {
            continue;
        };
        // One of them, with the instrument that the parameters say.
        let mut v = values(i);
        v.set(p::KIND, 0.0);
        let (lo, hi) = range(&v);
        for (n, velocity) in [0.25, 1.0, 0.6, 0.9, 0.4].into_iter().enumerate() {
            let key = lo + ((hi - lo) as usize * n / 4) as u8;
            let mut s = Song::plain(i.name, &[]);
            let x = s
                .note(0.0, key, velocity, 2.5)
                .heard(if i.name.starts_with("Double Bass") {
                    2.0
                } else {
                    1.2
                });
            let f = hertz(key.into());
            // The lowest of a double bass takes a second to settle, and the
            // highest of a lute is gone after one.
            let part = match values(i).tool() {
                Tool::Bow if i.name.starts_with("Double Bass") => 48_000..96_000,
                Tool::Bow => 16_000..57_600,
                _ => 4_800..24_000,
            };
            // A piano is tuned to itself, and that is not where twelve equal
            // steps are: `scale.rs`.
            let stretched = scale::tuned(v.get(p::STRUNG) as usize, f32::from(key));
            let off = cents(pitch(&x[part], RATE, f), f) - f64::from(stretched);
            assert!(
                off.abs() < close,
                "{} {key} at {velocity}: {off:+.1}",
                i.name
            );
        }
    }
}

#[test]
fn every_instrument_falls_silent_and_stays_so() {
    for i in INSTRUMENTS {
        let (lo, hi) = range(&values(i));
        // What has no dampers rings for as long as it likes; here it is told
        // not to.
        let mut s = Song::of(i, &[(p::RELEASE, 0.1), (p::UNDAMPED, 128.0)]);
        for (n, key) in [lo, (lo + hi) / 2, hi].into_iter().enumerate() {
            s.note(0.2 * n as f64, key, 0.9, 0.3);
        }
        s.note(1.0, (lo + hi) / 2, 1.0, 0.5);
        s.event(
            2.0,
            applause_plugin::NoteEvent::Cc {
                frame: 0,
                controller: 120,
                value: 0,
                channel: 0,
            },
        );
        let [l, r] = s.play(14.0);
        let end = 13 * 48_000;
        let left = l[end..].iter().chain(&r[end..]).find(|x| **x != 0.0);
        assert!(left.is_none(), "{}: {left:?}", i.name);
        let all = l.iter().chain(&r);
        let slow = all.filter(|x| x.is_subnormal()).count();
        assert!(
            slow < 50,
            "{}: {slow} numbers too small to be quick",
            i.name
        );
    }
}

/// The others at their defaults: the polysynth's middle C is at -26 dB and the
/// chips' at -15.
#[test]
fn a_note_is_as_loud_as_the_others_and_a_handful_is_under_full_scale() {
    for i in INSTRUMENTS {
        let keys = handful(i);
        let [l, r] = Song::of(i, &[])
            .note(0.0, keys[keys.len() / 2], 0.8, 1.0)
            .play(1.0);
        let note = db(rms(&[l, r].concat()));
        let (chord, hard) = (at_most(i, 0.8, &[]), at_most(i, 1.0, &[]));
        println!("{:26} {note:6.1}, {chord:6.1}, {hard:6.1}", i.name);
        assert!((-39.0..-15.0).contains(&note), "{}: {note:.1}", i.name);
        assert!(chord < -2.0, "{}: {chord:.1}", i.name);
        assert!(hard < 0.0, "{}: {hard:.1}", i.name);
    }
}
