//! The pianos, held to what has been measured of real ones: how stiff their
//! strings are, how a note begins and how it goes on, what the hammer does
//! when it is hit harder, and what the three pedals do.

use super::measure::{db, level, partial, peak, ring, rms};
use super::play::{hertz, named, Song, RATE};
use crate::strings::params::param as p;
use crate::strings::scale;

fn frames(seconds: f64) -> usize {
    (seconds * RATE) as usize
}

fn grand() -> Song {
    Song::of(named("Grand Piano"), &[(p::HUMAN, 0.0)])
}

/// How much of `x` is over `hz`, as a part of all of it: four poles, so
/// that a fundamental three octaves under is 70 dB down and not in it.
fn over(x: &[f32], hz: f64) -> f64 {
    let k = 1.0 - (-std::f64::consts::TAU * hz / RATE).exp();
    let (mut low, mut high, mut all) = ([0.0f64; 4], 0.0f64, 0.0f64);
    for &v in x {
        let mut v = f64::from(v);
        all += v * v;
        for low in &mut low {
            *low += k * (v - *low);
            v -= *low;
        }
        high += v * v;
    }
    (high / all.max(1e-30)).sqrt()
}

/// How much of `x` is at any of a few pitches under `hz`, where a high note
/// has nothing of its own.
fn under(x: &[f32], hz: f64) -> f64 {
    let all = (2..=10).map(|k| level(x, RATE, hz * f64::from(k) / 10.0).powi(2));
    all.sum::<f64>().sqrt()
}

/// Fletcher's B as it is heard: from where the partials of a note are. Rigaud,
/// David and Daudet's figure 4 for a grand, and a third either way.
#[test]
fn the_partials_of_a_piano_are_as_sharp_as_a_grands() {
    for (key, n, least, most) in [
        (33u8, 12.0, 6e-5, 1.6e-4),
        (45, 10.0, 6e-5, 1.2e-4),
        (57, 8.0, 1.4e-4, 3.2e-4),
        (69, 6.0, 4.5e-4, 9e-4),
        (81, 4.0, 1.3e-3, 2.9e-3),
    ] {
        let x = grand().note(0.0, key, 0.8, 2.0).heard(1.5);
        let x = &x[frames(0.1)..];
        let tuned = f64::from(scale::tuned(1, f32::from(key)));
        let f = hertz(f64::from(key)) * (tuned / 1200.0).exp2();
        let one = partial(x, RATE, f, 0.02 * f);
        let wide: f64 = 0.5 * n * n * most * 1.6;
        let at = n * one * (1.0 + 0.5 * n * n * f64::sqrt(least * most));
        let high = partial(x, RATE, at, at * wide.max(0.004));
        // f_n = n f_1 sqrt((1 + B n^2) / (1 + B))
        let ratio = (high / (n * one)).powi(2);
        let b = (ratio - 1.0) / (n * n - ratio);
        println!("{key}: B {b:.2e}, a grand's {least:.1e} to {most:.1e}");
        assert!((least / 1.33..most * 1.33).contains(&b), "{key}: {b:.2e}");
    }
}

/// Railsback's curve: flat at the bottom, sharp at the top, and nothing at
/// the A that everything is tuned from.
#[test]
fn a_piano_is_tuned_as_a_tuner_tunes_it() {
    assert!(scale::tuned(1, 69.0).abs() < 1e-3);
    let (low, high) = (scale::tuned(1, 21.0), scale::tuned(1, 108.0));
    println!("A0 {low:.1} cents, C8 {high:.1}");
    assert!((-35.0..-5.0).contains(&low), "{low}");
    assert!((12.0..45.0).contains(&high), "{high}");
    // Hardly anything over the two octaves in the middle.
    for key in [48.0, 60.0, 72.0] {
        assert!(scale::tuned(1, key).abs() < 4.0, "{key}");
    }
    // An upright's short bass strings are stiffer, and tuned flatter for it.
    assert!(scale::tuned(3, 21.0) < low - 3.0);
    // And it is heard: the lowest A is as flat as that.
    let x = grand().note(0.0, 33, 0.7, 2.0).heard(2.0);
    let f = hertz(33.0);
    let by = 1200.0 * (partial(&x[frames(0.2)..], RATE, f, 0.03 * f) / f).log2();
    let wanted = f64::from(scale::tuned(1, 33.0));
    assert!(
        (by - wanted).abs() < 2.5,
        "{by:.1} cents and not {wanted:.1}"
    );
}

/// Weinreich's two decays: three strings a cent apart give the bridge what
/// they have in common quickly, and what is left goes slowly.
#[test]
fn a_note_falls_fast_and_then_slowly() {
    for key in [48u8, 60, 67] {
        let x = grand().note(0.0, key, 0.7, 12.0).heard(9.0);
        let f = hertz(f64::from(key));
        let fall = |from: f64, to: f64| {
            let n = frames(0.25);
            let a = level(&x[frames(from)..frames(from) + n], RATE, f);
            let b = level(&x[frames(to)..frames(to) + n], RATE, f);
            db(a / b) / (to - from)
        };
        let (first, later) = (fall(0.1, 1.1), fall(4.0, 8.0));
        println!("{key}: {first:.1} dB/s at first, {later:.1} later");
        assert!(first > 1.6 * later, "{key}: {first:.1} then {later:.1}");
        assert!((0.3..7.0).contains(&later), "{key}: {later:.1} dB/s");
        let _ = ring;
    }
}

/// A felt hammer is harder the harder it is hit. On the grand measured here
/// the part of middle C over 2 kHz is 31 dB more at the hardest than at the
/// softest of sixteen; it goes up with every step.
#[test]
fn a_harder_blow_is_a_brighter_note() {
    let all: Vec<f64> = [0.15f32, 0.3, 0.5, 0.7, 0.9, 1.0]
        .iter()
        .map(|velocity| {
            let x = grand().note(0.0, 60, *velocity, 1.0).heard(0.6);
            db(over(&x[frames(0.02)..frames(0.5)], 2000.0))
        })
        .collect();
    println!("over 2 kHz, softest to hardest: {all:.1?}");
    for pair in all.windows(2) {
        assert!(pair[1] > pair[0] + 1.0, "{all:.1?}");
    }
    let spread = all[all.len() - 1] - all[0];
    assert!((18.0..42.0).contains(&spread), "{spread:.1} dB");
}

/// A piano's note is not there at once: the board has to be got going. The
/// grand measured here takes 20 ms to its loudest at middle C; the old model
/// took 3.
#[test]
fn a_note_takes_a_moment_to_be_at_its_loudest() {
    for (key, least, most) in [(60u8, 0.006, 0.04), (36, 0.008, 0.12), (84, 0.0005, 0.02)] {
        let x = grand().note(0.0, key, 0.6, 1.0).heard(0.5);
        let top = peak(&x);
        let begins = x.iter().position(|v| v.abs() > 0.02 * top).unwrap();
        // The loudest 5 ms.
        let n = frames(0.005);
        let loud = |at: usize| rms(&x[at..at + n]);
        let at = (begins..frames(0.3))
            .step_by(24)
            .max_by(|a, b| loud(*a).total_cmp(&loud(*b)));
        let takes = (at.unwrap() - begins) as f64 / RATE;
        println!("{key}: loudest after {:.1} ms", 1000.0 * takes);
        assert!((least..most).contains(&takes), "{key}: {takes:.4} s");
    }
}

/// Up, half down, down: a key let go rings on for a moment, for longer, and
/// until it has rung out.
#[test]
fn the_pedal_can_be_half_down() {
    let left = |pedal: u8| {
        let x = grand()
            .cc(0.0, 64, pedal)
            .note(0.05, 55, 0.7, 0.4)
            .heard(1.6);
        let f = hertz(55.0);
        let at = |from: f64| level(&x[frames(from)..frames(from + 0.2)], RATE, f);
        db(at(1.1) / at(0.2))
    };
    let (up, low, half, most, down) = (left(0), left(60), left(80), left(92), left(127));
    println!("0.65 s after the key: up {up:.1}, 60 {low:.1}, 80 {half:.1}, 92 {most:.1}, down {down:.1} dB");
    assert!(up < -45.0, "{up:.1}");
    // Under half is up: whatever takes 64 to be the pedal is right.
    assert!((low - up).abs() < 0.5);
    assert!(half > up + 10.0 && half < down - 6.0, "{half:.1}");
    assert!(most > half + 3.0 && most < down + 2.0, "{most:.1}");
    // As far as the note falls by itself in that time.
    assert!(down > -25.0, "{down:.1}");
    // One that is only down or up is down from 64.
    let x = Song::of(named("Grand Piano"), &[(p::PEDALLING, 0.0)])
        .cc(0.0, 64, 80)
        .note(0.05, 55, 0.7, 0.4)
        .heard(1.6);
    let f = hertz(55.0);
    let at = |from: f64| level(&x[frames(from)..frames(from + 0.2)], RATE, f);
    assert!(db(at(1.1) / at(0.2)) > -25.0);
}

/// A string that is still ringing under its damper is caught by a pedal that
/// comes down in time, and one that has stopped is not woken.
#[test]
fn a_pedal_that_comes_down_soon_enough_catches_the_note() {
    let left = |pedal_at: Option<f64>| {
        let mut song = grand();
        song.note(0.0, 48, 0.8, 0.3);
        if let Some(at) = pedal_at {
            song.cc(at, 64, 127);
        }
        let x = song.heard(2.0);
        let f = hertz(48.0);
        db(level(&x[frames(1.5)..frames(1.9)], RATE, f)
            / level(&x[frames(0.1)..frames(0.3)], RATE, f))
    };
    let (none, soon, late) = (left(None), left(Some(0.34)), left(Some(1.0)));
    println!("no pedal {none:.1}, after 40 ms {soon:.1}, after 0.7 s {late:.1} dB");
    assert!(soon > none + 15.0, "{soon:.1} and {none:.1}");
    assert!(late < soon - 10.0, "{late:.1}");
}

/// The middle pedal holds the dampers that were up when it came down, and no
/// others.
#[test]
fn the_middle_pedal_holds_what_was_held() {
    let x = grand()
        .note(0.0, 48, 0.7, 0.5)
        .cc(0.3, 66, 127)
        .note(0.8, 64, 0.7, 0.3)
        .cc(2.0, 66, 0)
        .heard(3.0);
    let at = |key: f64, from: f64| level(&x[frames(from)..frames(from + 0.2)], RATE, hertz(key));
    // Held: the C is there long after its key came up.
    let held = db(at(48.0, 1.7) / at(48.0, 0.2));
    // Not held: the E is gone as soon as any.
    let other = db(at(64.0, 1.7) / at(64.0, 0.9));
    // Let go of: the C stops with the pedal.
    let gone = db(at(48.0, 2.6) / at(48.0, 1.7));
    println!("held {held:.1}, another {other:.1}, let go {gone:.1} dB");
    // (Held is as far down as a C falls by itself in a second and a half.)
    assert!(held > -35.0 && other < -40.0 && gone < -30.0);
}

/// The left pedal moves the hammers over: two strings of three are struck,
/// with felt that has not been packed hard. Softer and duller, and the third
/// string, which was not struck, is slow to give what it gets to the bridge.
#[test]
fn the_left_pedal_is_softer_and_duller() {
    let play = |soft: u8| {
        grand()
            .cc(0.0, 67, soft)
            .note(0.05, 60, 0.7, 1.0)
            .heard(1.0)
    };
    let (usual, soft) = (play(0), play(127));
    let quieter =
        db(rms(&soft[frames(0.06)..frames(0.5)]) / rms(&usual[frames(0.06)..frames(0.5)]));
    let duller = db(over(&soft[frames(0.06)..frames(0.5)], 2000.0)
        / over(&usual[frames(0.06)..frames(0.5)], 2000.0));
    println!("una corda: {quieter:.1} dB, and {duller:.1} dB over 2 kHz");
    assert!((-9.0..-1.0).contains(&quieter), "{quieter:.1}");
    assert!(duller < -1.0, "{duller:.1}");
}

/// The dampers leaving the strings and coming back are heard, as much as on
/// the sampled grand it was set by plays its own (some 40 dB under a forte
/// middle C going down, 50 coming up), and not at all if that is turned off.
#[test]
fn the_pedal_is_heard_going_down_and_coming_up() {
    let note = peak(&grand().note(0.0, 60, 0.8, 0.5).heard(0.5));
    let x = grand().cc(0.2, 64, 127).cc(1.2, 64, 0).heard(2.5);
    let down = db(f64::from(peak(&x[frames(0.2)..frames(1.2)]) / note));
    let up = db(f64::from(peak(&x[frames(1.2)..frames(2.0)]) / note));
    println!("pedal down {down:.1} dB under a forte middle C, up {up:.1}");
    assert!((-45.0..-14.0).contains(&down), "{down:.1}");
    assert!((-60.0..-20.0).contains(&up) && up < down, "{up:.1}");
    assert!(rms(&x[frames(2.3)..]) < 1e-5 * f64::from(note) + 1e-7);
    let quiet = Song::of(named("Grand Piano"), &[(p::PEDAL_NOISE, 0.0)])
        .cc(0.2, 64, 127)
        .cc(1.2, 64, 0)
        .heard(2.0);
    assert!(peak(&quiet) < 1e-6);
}

/// At the top of a piano the hammer's knock on the frame is a good part of
/// the note: 25 dB under it at C7 on the grand measured here, in the 60 to
/// 300 Hz where the note has nothing.
#[test]
fn the_knock_of_the_hammer_is_heard_where_the_notes_are_thin() {
    let low = |knock: f32, key: u8| {
        let x = Song::of(named("Grand Piano"), &[(p::HUMAN, 0.0), (p::KNOCK, knock)])
            .note(0.0, key, 0.6, 0.5)
            .heard(0.3);
        // What is under 300 Hz in the first 60 ms, beside the note.
        let first = &x[..frames(0.06)];
        db(under(first, 300.0) / level(first, RATE, hertz(f64::from(key))))
    };
    let (with, without) = (low(50.0, 96), low(0.0, 96));
    println!("C7: under 300 Hz {with:.1} dB with the knock, {without:.1} without");
    // (To -8 and not -10: voiced again, C7 itself is over sooner.)
    assert!((-36.0..-8.0).contains(&with), "{with:.1}");
    assert!(with > without + 8.0);
    // An octave over the middle it is far under the note.
    let middle = low(50.0, 72);
    println!("C5: {middle:.1} dB");
    assert!(middle < with - 6.0, "{middle:.1}");
}

/// Each of the pianos is one: an upright is shorter and its bass falls sooner,
/// a honky-tonk beats, a felt piano is dull and a tack piano is bright.
#[test]
fn the_pianos_are_not_one_another() {
    let of = |name: &str, key: u8, velocity: f32, seconds: f64| {
        Song::of(named(name), &[(p::HUMAN, 0.0)])
            .note(0.0, key, velocity, seconds)
            .heard(seconds)
    };
    // How long the bass lasts.
    let lasts = |name: &str| {
        let x = of(name, 36, 0.7, 6.0);
        let f = hertz(36.0) * 2.0;
        db(level(&x[frames(5.0)..frames(5.8)], RATE, f)
            / level(&x[frames(0.5)..frames(1.3)], RATE, f))
    };
    let (grand, small, upright) = (
        lasts("Grand Piano"),
        lasts("Small Grand"),
        lasts("Upright Piano"),
    );
    println!("C2 after 4.5 s: grand {grand:.1}, small {small:.1}, upright {upright:.1} dB");
    assert!(grand > small + 0.5 && small > upright + 0.5);
    // How bright.
    let bright = |name: &str, hz: f64| {
        let x = of(name, 60, 0.7, 0.6);
        db(over(&x[frames(0.02)..frames(0.5)], hz))
    };
    let (felt, soft, grand) = (
        bright("Felt Piano", 2000.0),
        bright("Soft Piano", 2000.0),
        bright("Grand Piano", 2000.0),
    );
    println!("over 2 kHz at mf: felt {felt:.1}, soft {soft:.1}, grand {grand:.1} dB");
    assert!(felt < grand - 6.0 && soft < grand - 3.0);
    // A tack in the felt is heard higher up than that.
    let (grand, tack) = (bright("Grand Piano", 4000.0), bright("Tack Piano", 4000.0));
    println!("over 4 kHz at mf: grand {grand:.1}, tack {tack:.1} dB");
    assert!(tack > grand + 2.5);
    // How much a unison beats: how far the first partial's level is from
    // going evenly, a twentieth of a second at a time. (A note that falls fast
    // and then slowly bends once; one that beats goes up and down.)
    let beats = |name: &str| {
        let x = of(name, 64, 0.7, 3.0);
        let f = hertz(64.0);
        let levels: Vec<f64> = (4..56)
            .map(|k| {
                let at = frames(0.05 * f64::from(k));
                db(level(&x[at..at + frames(0.05)], RATE, f))
            })
            .collect();
        let bends = levels
            .windows(3)
            .map(|w| (w[0] - 2.0 * w[1] + w[2]).powi(2));
        (bends.sum::<f64>() / (levels.len() - 2) as f64).sqrt()
    };
    let (tuned, honky) = (beats("Upright Piano"), beats("Honky-Tonk Piano"));
    println!("E4 wavers by {tuned:.2} dB on an upright, {honky:.2} on a honky-tonk");
    assert!(
        honky > 2.0 * tuned && honky > 1.0,
        "{honky:.2} and {tuned:.2}"
    );
}

/// Three pedals at once, the right one anywhere on its way down, on every
/// piano and both ways of taking the pedal: when the keys and the pedals are
/// up, nothing is held and no string that has a damper is heard.
#[test]
fn whatever_the_pedals_do_every_note_ends() {
    let mut seed = 0x51a7_e5ee_du64;
    let mut dice = move |n: u32| {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((seed >> 33) as u32) % n.max(1)
    };
    let pianos = [
        "Grand Piano",
        "Small Grand",
        "Upright Piano",
        "Felt Piano",
        "Soft Piano",
        "Honky-Tonk Piano",
        "Tack Piano",
        "Fortepiano",
        "Prepared Piano",
    ];
    let mut wrong = Vec::new();
    for (n, name) in pianos.iter().enumerate() {
        for round in 0..4 {
            let pedalling = (round % 2) as f32;
            let mut song = Song::of(named(name), &[(p::PEDALLING, pedalling)]);
            for _ in 0..40 {
                let at = f64::from(dice(3000)) / 1000.0;
                match dice(10) {
                    0..=5 => {
                        // Under the keys that have no dampers: those ring out.
                        let key = 28 + dice(58) as u8;
                        let velocity = 0.1 + 0.9 * dice(100) as f32 / 100.0;
                        let seconds = 0.02 + f64::from(dice(900)) / 1000.0;
                        song.note(at, key, velocity, seconds);
                    }
                    6 | 7 => {
                        song.cc(at, 64, dice(128) as u8);
                    }
                    8 => {
                        song.cc(at, 66, 127 * dice(2) as u8);
                    }
                    _ => {
                        song.cc(at, 67, 127 * dice(2) as u8);
                    }
                }
            }
            // All of them up, in whichever order.
            let order = dice(2) as f64 * 0.01;
            song.cc(4.0 + order, 64, 0)
                .cc(4.01 - order, 66, 0)
                .cc(4.0, 67, 0);
            let mut left = Vec::new();
            let x = song.watched(7.5, [1, 64, 256, 1024][(n + round) % 4], |at, s| {
                if at + 1024 >= frames(7.5) {
                    left = s.left_on(1e-4);
                    if s.holding() != (0, 0) {
                        left.push(format!("holding {:?}", s.holding()));
                    }
                }
            });
            let loud = x
                .iter()
                .flat_map(|x| &x[frames(7.3)..])
                .fold(0.0f32, |a, v| a.max(v.abs()));
            // (The strings at the top have no dampers and ring along with
            // whatever was played: that is still to be heard, far down.)
            if !left.is_empty() || loud > 2e-3 || x.iter().flatten().any(|v| !v.is_finite()) {
                wrong.push(format!(
                    "{name}, round {round}: {left:?}, heard at {loud:.1e}"
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A key held down has no damper on its strings. Middle C struck hard and let
/// go over a C that is held an octave under it leaves the lower one's second
/// partial ringing, 40 dB under what was struck, and nothing when no key is
/// held or when the instrument is told not to (as it was).
#[test]
fn a_key_held_down_rings_along_with_what_is_struck_over_it() {
    let play = |held: bool, rings: f32| {
        let mut song = Song::of(named("Grand Piano"), &[(p::HELD_RING, rings), (p::HUMAN, 0.0)]);
        if held {
            // As softly as a key can be pressed.
            song.note(0.0, 48, 0.004, 5.0);
        }
        song.note(1.0, 60, 0.9, 0.15).heard(4.0)
    };
    let c4 = hertz(60.0);
    let at = |x: &[f32], from: f64, to: f64| {
        let x = &x[frames(from)..frames(to)];
        db(level(x, RATE, partial(x, RATE, c4, 4.0)))
    };
    let (with, without, alone) = (play(true, 1.0), play(true, 0.0), play(false, 1.0));
    // What the held key's strings add, apart from the little that pressing it
    // made itself.
    let added: Vec<f32> = with.iter().zip(&without).map(|(a, b)| a - b).collect();
    let struck = at(&alone, 1.0, 1.1);
    let left = at(&added, 1.8, 2.8) - struck;
    assert!((-46.0..-32.0).contains(&left), "{left:.1} dB");
    // To the held note itself they are a fourth string, a long way under it.
    let own = db(rms(&added[..frames(0.99)]) / rms(&without[..frames(0.99)]));
    assert!(own < -20.0, "{own:.1} dB");
    assert!(at(&alone, 1.8, 2.8) - struck < -90.0);
    // And it is still there a second later: a string, not an echo.
    assert!(at(&added, 2.8, 3.8) - struck > left - 6.0);
}
