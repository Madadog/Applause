//! A string that breaks: what is heard of it, and that nothing is left of it.

use super::measure::{db, level, peak, rms};
use super::play::{hertz, Song, RATE};
use crate::strings::instruments::INSTRUMENTS;
use crate::strings::switches;
use crate::strings::ways::{Blow, Manner, Way};

fn frames(seconds: f64) -> usize {
    (seconds * RATE) as usize
}

/// One of every kind, and the key it is tried on.
const KINDS: &[(&str, u8)] = &[
    ("Steel Guitar", 64),
    ("Steel Guitar", 40),
    ("Nylon Guitar", 64),
    ("Electric, Driven", 45),
    ("Electric Bass, Fingers", 28),
    ("Grand Piano", 60),
    ("Grand Piano", 30),
    ("Harpsichord", 60),
    ("Harp", 55),
    ("Violin", 76),
    ("Cello", 40),
    ("Sitar", 60),
];

#[test]
fn it_is_a_word_of_its_own_and_not_the_snap() {
    let breaks = Manner::default().with("break");
    assert!(breaks.breaks && breaks.blow == Blow::None);
    let snap = Manner::default().with("snap");
    assert!(!snap.breaks && snap.blow == Blow::Snap);
    // Neither word is another way of writing the other, and each says in its
    // own line what the other is not.
    let (a, b) = (Way::named("break").unwrap(), Way::named("snap").unwrap());
    assert!(a.says.contains("breaks") && b.says.contains("whole"));
    assert!(Way::named("snapped").is_none());
    // "As it is usually played" takes it off again.
    assert!(!breaks.with("open").breaks);
}

#[test]
fn there_is_a_key_for_it_on_every_instrument_that_has_keys_for_ways() {
    for i in INSTRUMENTS {
        let v = super::play::values(i);
        let all: Vec<_> = switches(&v).collect();
        if all.len() < 3 {
            continue;
        }
        let room = all.iter().any(|(_, _, w)| w.word == "break");
        // What has no room under its lowest note for all of them goes without
        // the last ones, and this is the last.
        let full = all.len() < crate::strings::WAYS.len() && !room;
        assert!(room || full, "{}", i.name);
    }
    let v = super::play::values(super::play::named("Steel Guitar"));
    assert!(switches(&v).any(|(_, _, w)| w.word == "break"));
}

/// A moment of the note, then the loudest thing in it, then nothing: where a
/// string that was left whole is still ringing, this one is 40 dB down.
#[test]
fn the_note_is_heard_and_then_the_crack_and_then_nothing() {
    for &(name, key) in KINDS {
        let whole = Song::plain(name, &[]).note(0.1, key, 0.8, 2.0).heard(2.0);
        let broken = Song::plain(name, &[])
            .marked(0.1, key, 0.8, 2.0, "break")
            .heard(4.0);
        // The same until it breaks.
        let parts = (0..frames(2.0)).find(|&n| (whole[n] - broken[n]).abs() > 1e-6);
        let parts = parts.unwrap_or_else(|| panic!("{name} {key}: it never broke"));
        let after = parts as f64 / RATE - 0.1;
        assert!(
            (0.04..0.25).contains(&after),
            "{name} {key}: after {after:.3} s"
        );
        // Louder than the note that was.
        let note = peak(&whole[..parts]);
        let crack = peak(&broken[parts..parts + frames(0.03)]);
        let over = db(f64::from(crack / note));
        assert!(
            (1.0..14.0).contains(&over),
            "{name} {key}: {over:.1} dB over the note"
        );
        // And gone.
        let left = rms(&broken[parts + frames(1.0)..parts + frames(1.5)]);
        let rings = rms(&whole[parts + frames(1.0)..parts + frames(1.5)]);
        let under = db(left / f64::from(note));
        assert!(under < -52.0, "{name} {key}: {under:.1} dB a second later");
        // Whoever still holds the key hears nothing of the string any more.
        if rings > 1e-4 * f64::from(note) && name != "Sitar" && name != "Harp" {
            assert!(
                db(left / rings) < -15.0,
                "{name} {key}: {:.1}",
                db(left / rings)
            );
        }
        let end = rms(&broken[frames(3.5)..]);
        assert!(
            db(end / f64::from(note)) < -70.0,
            "{name} {key}: {:.1} at the end",
            db(end)
        );
    }
}

/// The next note on the string that broke is a note like any other.
#[test]
fn the_string_is_whole_again_for_the_next_note() {
    for &(name, key) in KINDS {
        let plain = Song::plain(name, &[(crate::strings::params::param::HUMAN, 0.0)])
            .note(1.5, key, 0.7, 1.0)
            .heard(2.5);
        let after = Song::plain(name, &[(crate::strings::params::param::HUMAN, 0.0)])
            .marked(0.1, key, 0.8, 0.5, "break")
            .note(1.5, key, 0.7, 1.0)
            .heard(2.5);
        let f = hertz(f64::from(key));
        let (from, to) = (frames(1.7), frames(2.3));
        let (a, b) = (
            level(&plain[from..to], RATE, f),
            level(&after[from..to], RATE, f),
        );
        assert!(db(b / a).abs() < 1.5, "{name} {key}: {:.1} dB", db(b / a));
        let (a, b) = (rms(&plain[from..to]), rms(&after[from..to]));
        assert!(
            db(b / a).abs() < 1.5,
            "{name} {key}: {:.1} dB in all",
            db(b / a)
        );
    }
}

/// Its note goes down as the pull leaves it: a bowed one, which has the most
/// to lose, is under where it was a twentieth of a second later.
#[test]
fn the_note_falls_as_the_pull_leaves_the_string() {
    let x = Song::plain("Violin", &[])
        .marked(0.1, 76, 0.8, 2.0, "break")
        .heard(1.0);
    let f = hertz(76.0);
    let at = |from: f64, f: f64| level(&x[frames(from)..frames(from + 0.03)], RATE, f);
    // Before: at the note. After: more of it a fourth and an octave under.
    assert!(at(0.25, f) > 10.0 * at(0.25, f / 1.5));
    let after = 0.1 + 0.2 + 0.05;
    let low = at(after, f / 1.33)
        .max(at(after, f / 1.5))
        .max(at(after, f / 2.0));
    assert!(
        low > at(after, f),
        "{low:e} under it, {:e} at it",
        at(after, f)
    );
}

/// Plain steel pings, gut and nylon pop, and a thick wound string thuds and
/// takes its time: where most of the crack is, and how long the end flaps.
#[test]
fn every_kind_of_string_breaks_as_its_own() {
    let crack = |name: &str, key: u8| {
        let whole = Song::plain(name, &[]).note(0.1, key, 0.8, 2.0).heard(1.2);
        let broken = Song::plain(name, &[])
            .marked(0.1, key, 0.8, 2.0, "break")
            .heard(1.2);
        let parts = (0..whole.len()).find(|&n| (whole[n] - broken[n]).abs() > 1e-6);
        let parts = parts.unwrap();
        let only: Vec<f32> = (parts..parts + frames(0.5))
            .map(|n| broken[n] - whole[n] * 0.0)
            .collect();
        // How much of the first 25 ms is over 2.5 kHz: a one-pole split.
        let (mut low, mut all, mut high) = (0.0f64, 0.0f64, 0.0f64);
        let k = 1.0 - (-std::f64::consts::TAU * 2500.0 / RATE).exp();
        for &x in &only[..frames(0.025)] {
            low += k * (f64::from(x) - low);
            all += f64::from(x).powi(2);
            high += (f64::from(x) - low).powi(2);
        }
        // And when the last of the flapping is: the last 5 ms that reach a
        // tenth of the crack.
        let top = peak(&only[..frames(0.03)]);
        let last = (0..only.len()).rev().find(|&n| only[n].abs() > 0.1 * top);
        (high / all, last.unwrap_or(0) as f64 / RATE)
    };
    let (steel, quick) = crack("Steel Guitar", 64);
    let (nylon, _) = crack("Nylon Guitar", 64);
    let (wound, slow) = crack("Electric Bass, Fingers", 28);
    // (Half as much again, and not twice: the nylon is played with the nail.)
    assert!(steel > 1.4 * nylon, "steel {steel:.3}, nylon {nylon:.3}");
    assert!(steel > 2.0 * wound, "steel {steel:.3}, wound {wound:.3}");
    assert!(
        slow > 1.3 * quick,
        "a bass string {slow:.3} s, a thin one {quick:.3} s"
    );
}

/// A chord of them, a tremolo of them, one at every velocity, at any rate and
/// in blocks of any size: nothing that is not a number, and silence after.
#[test]
fn whatever_breaks_ends() {
    for &(name, key) in KINDS {
        for rate in [44_100.0, 96_000.0] {
            let mut song = Song::plain(name, &[]).at_rate(rate);
            song.marked(0.05, key, 1.0, 0.02, "break")
                .marked(0.3, key, 0.01, 1.0, "break tremolo")
                .marked(0.9, key + 3, 0.6, 0.5, "break harmonic")
                .marked(0.9, key + 7, 0.6, 0.5, "break mute")
                .marked(0.9, key + 10, 0.6, 0.5, "break slide")
                .marked(1.0, key + 5, 0.6, 0.5, "break snap")
                .marked(1.3, key, 1.0, 0.1, "break ring");
            let x = song.heard(6.0);
            assert!(x.iter().all(|v| v.is_finite()), "{name} at {rate}");
            let end = rms(&x[(5.5 * rate) as usize..]);
            assert!(end < 1e-4, "{name} at {rate}: {end:e} left");
        }
    }
}

/// The crack is as far over its note whatever the sound card's rate is: a
/// piano's was 10 dB over at 44.1 kHz and level with the note at 96, from a
/// filter that was past what it could do at the lower rates (`rub::EDGE`).
#[test]
fn a_string_breaks_the_same_at_every_rate() {
    for &(name, key) in KINDS {
        let over = |rate: f64| {
            let whole = Song::plain(name, &[])
                .at_rate(rate)
                .note(0.1, key, 0.8, 2.0)
                .heard(0.5);
            let broken = Song::plain(name, &[])
                .at_rate(rate)
                .marked(0.1, key, 0.8, 2.0, "break")
                .heard(0.5);
            let parts = (0..whole.len()).find(|&n| (whole[n] - broken[n]).abs() > 1e-6);
            let parts = parts.unwrap_or_else(|| panic!("{name} {key}: it never broke"));
            let crack = peak(&broken[parts..parts + (0.03 * rate) as usize]);
            db(f64::from(crack / peak(&whole[..parts])))
        };
        let usual = over(48_000.0);
        for rate in [44_100.0, 96_000.0] {
            let has = over(rate);
            // (Hiss is not the same samples at another rate, and its loudest
            // one is a few dB either way; at 96 kHz there is more of it that
            // nobody hears.)
            assert!(
                (has - usual).abs() < 4.5,
                "{name} {key}: {has:.1} dB over the note at {rate}, {usual:.1} at 48 kHz"
            );
        }
    }
}
