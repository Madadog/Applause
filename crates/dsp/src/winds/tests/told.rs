//! What is written on a note, and that every word of it does something.

use super::measure::*;
use super::play::*;
use crate::winds::params::param as p;
use crate::winds::ways::{ways_for, WAYS};
use crate::winds::Told;
use applause_plugin::Plugin;

/// One of each kind, and what it plays here.
const FOUR: [(&str, u8); 4] = [
    ("Alto Saxophone", 62),
    ("Trumpet", 65),
    ("Flute", 72),
    ("Trombone", 53),
];

/// Two notes that overlap, the second with `mark` on it.
fn played(name: &str, key: u8, mark: &str) -> Vec<f32> {
    let mut s = Song::plain(name, &[]);
    s.note(0.0, key - 5, 0.6, 0.42)
        .marked(0.4, key, 0.6, 0.6, mark);
    s.heard(1.8)
}

/// How far apart two sounds are, against how loud the first is.
fn apart(a: &[f32], b: &[f32]) -> f64 {
    let far: Vec<f32> = a.iter().zip(b).map(|(a, b)| a - b).collect();
    rms(&far) / rms(a)
}

#[test]
fn every_way_that_is_listed_for_an_instrument_changes_what_is_heard() {
    for (name, key) in FOUR {
        let usual = played(name, key, "");
        let set: Vec<(u32, f64)> = named(name)
            .params()
            .iter()
            .map(|&(id, v)| (id, f64::from(v)))
            .collect();
        for way in ways_for(&set) {
            // Slurred is what two notes that overlap are, and so are the
            // others that say what this one is already.
            if ["", "legato", "open", "straight", "unmuted", "narrow"].contains(&way.word) {
                continue;
            }
            let x = played(name, key, way.word);
            assert!(x.iter().all(|x| x.is_finite()), "{name}: {}", way.word);
            let far = apart(&usual, &x);
            assert!(far > 0.03, "{name}: {} does nothing ({far:.3})", way.word);
            assert!(peak(&x) < 1.0, "{name}: {}: {}", way.word, peak(&x));
            assert!(
                x[80_000..].iter().all(|x| x.abs() < 1e-3),
                "{name}: {} goes on",
                way.word
            );
        }
    }
}

#[test]
fn no_word_does_harm_where_it_is_not_for() {
    for way in WAYS {
        for (name, key) in FOUR {
            let x = Song::plain(name, &[])
                .marked(0.0, key, 0.9, 0.2, way.word)
                .heard(1.5);
            assert!(x.iter().all(|x| x.is_finite() && x.abs() < 1.0));
            assert!(peak(&x) > 1e-4, "{name}: {} is silent", way.word);
            assert!(x[60_000..].iter().all(|x| x.abs() < 1e-3), "{}", way.word);
        }
    }
}

#[test]
fn a_fall_falls_and_a_doit_goes_up_when_the_note_is_over() {
    let ends = |mark: &str| {
        let mut s = Song::plain("Trumpet", &[]);
        s.marked(0.0, 65, 0.8, 0.4, mark);
        let mut last = 0.0;
        s.watched(0.7, 64, |_, s| last = s.pitch());
        last
    };
    assert_eq!(ends(""), 65.0);
    let (fall, doit) = (ends("fall"), ends("doit"));
    assert!(fall < 62.0 && doit > 68.0, "{fall} and {doit}");
    let tail = |mark: &str| {
        let x = Song::plain("Trumpet", &[])
            .marked(0.0, 65, 0.8, 0.4, mark)
            .heard(1.2);
        rms(&x[26_000..34_000])
    };
    assert!(tail("fall") > 3.0 * tail(""));
}

#[test]
fn a_staccato_is_short_and_a_tenuto_is_not() {
    let long = |mark: &str| {
        let x = Song::plain("Clarinet", &[])
            .marked(0.0, 67, 0.7, 0.5, mark)
            .heard(1.0);
        let most = rms(&x[3_000..6_000]);
        x.chunks(240).filter(|x| rms(x) > 0.3 * most).count() * 5
    };
    assert!(
        (60..200).contains(&long("staccato")),
        "{}",
        long("staccato")
    );
    assert!(long("tenuto") > 440, "{}", long("tenuto"));
}

#[test]
fn a_trill_is_two_notes_and_a_half_one_is_nearer() {
    let reaches = |mark: &str| {
        let mut s = Song::plain("Flute", &[(p::BELOW, 0.0)]);
        s.marked(0.0, 74, 0.7, 1.2, mark);
        let mut most = 0.0f32;
        let mut turns = 0;
        let mut above = false;
        s.watched(1.2, 64, |_, s| {
            let at = s.playing().first().map_or(74.0, |p| p.2);
            most = most.max(at);
            turns += usize::from((at > 74.5) != above);
            above = at > 74.5;
        });
        (most, turns)
    };
    let (whole, turns) = reaches("trill");
    assert!((whole - 76.0).abs() < 0.1 && turns > 10, "{whole}, {turns}");
    assert!((reaches("trill half").0 - 75.0).abs() < 0.1);
}

#[test]
fn a_flutter_rolls_and_a_growl_is_rough() {
    // How much its loudness goes up and down between 15 and 200 times a second.
    let rough = |mark: &str| {
        let x = Song::plain("Tenor Saxophone", &[])
            .marked(0.0, 72, 0.7, 1.2, mark)
            .heard(1.2);
        // A period at a time, or it is the note itself that goes up and down.
        let turn = (RATE / hertz(72.0)).round() as usize;
        let e: Vec<f32> = x[24_000..56_000]
            .chunks(turn)
            .map(|x| rms(x) as f32)
            .collect();
        let slow: Vec<f32> = e
            .windows(40)
            .map(|w| w.iter().sum::<f32>() / 40.0)
            .collect();
        let quick: Vec<f32> = e[20..].iter().zip(&slow).map(|(a, b)| a - b).collect();
        rms(&quick) / rms(&slow)
    };
    let plain = rough("");
    assert!(
        rough("flutter") > 3.0 * plain,
        "{} {plain}",
        rough("flutter")
    );
    assert!(rough("growl") > 1.5 * plain, "{} {plain}", rough("growl"));
}

#[test]
fn a_hand_opens_what_is_in_the_bell_or_a_plunger() {
    let wah = |name: &str, mark: &str| played(name, 65, mark);
    // The one that is in has room for a hand.
    assert!(wah("Trumpet, Wah", "wah") == wah("Trumpet, Wah", "stem wah"));
    assert!(wah("Trumpet, Wah", "wah") != wah("Trumpet, Wah", "plunger wah"));
    // Of a Harmon it is the stem, in whichever order it is written.
    assert!(wah("Trumpet", "harmon wah") == wah("Trumpet", "stem wah"));
    assert!(wah("Trumpet", "wah harmon") == wah("Trumpet", "stem wah"));
    // Anything else has none, and it is a plunger.
    assert!(wah("Trumpet", "cup wah") == wah("Trumpet", "wah"));
    assert!(wah("Trumpet", "cup wah") != wah("Trumpet", "cup"));
}

#[test]
fn whoever_only_clapped_the_keys_puts_it_down_in_the_end() {
    for word in ["slap", "keys"] {
        let mut s = Song::plain("Clarinet", &[]).at_rate(22_050.0);
        s.marked(0.1, 72, 0.8, 0.004, word)
            .note(0.105, 65, 0.8, 0.3);
        let watch = s.s.watch().unwrap();
        watch.look(true, 0);
        let mut seen = 0;
        let mut told = Vec::new();
        s.watched(3.0, 256, |n, _| {
            watch.read(&mut seen, |row| {
                if let Some(Told::Note { .. }) = Told::read(row) {
                    told.push(n);
                }
            });
        });
        let last = *told.last().expect("it was seen");
        assert!(last < 22_050, "{word}: seen until {last}");
    }
}
