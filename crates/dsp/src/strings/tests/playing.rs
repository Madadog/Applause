//! The one who plays it: which string, how, and what happens to the note
//! before.

use super::measure::*;
use super::play::*;
use crate::strings::instruments::INSTRUMENTS;
use crate::strings::params::{param as p, span};
use crate::strings::ways::{switches, ways_of, WAYS};

/// How loud the note `key` is in a part of a second of it, in dB.
fn there(x: &[f32], from: f64, key: u8) -> f64 {
    let x = &x[(from * RATE) as usize..((from + 0.25) * RATE) as usize];
    db(level(x, RATE, hertz(key.into())))
}

#[test]
fn a_string_sounds_one_note_at_a_time() {
    // Both of these are only to be had on the lowest string.
    let x = Song::plain("Nylon Guitar", &[])
        .note(0.0, 40, 0.8, 3.0)
        .note(0.6, 43, 0.8, 2.0)
        .heard(1.5);
    assert!(there(&x, 0.2, 40) > -45.0);
    assert!(there(&x, 1.0, 43) > -45.0);
    assert!(there(&x, 1.0, 40) < there(&x, 0.2, 40) - 30.0);
    // And these on two, where the first goes on.
    let x = Song::plain("Nylon Guitar", &[])
        .note(0.0, 40, 0.8, 3.0)
        .note(0.6, 52, 0.8, 2.0)
        .heard(1.5);
    assert!(there(&x, 1.0, 40) > there(&x, 0.2, 40) - 12.0);
}

#[test]
fn a_chord_is_laid_over_the_strings_and_all_of_it_sounds() {
    for (name, chord) in [
        ("Nylon Guitar", &[40u8, 47, 52, 56, 59, 64][..]),
        ("Steel Guitar", &[43, 47, 50, 55, 59, 67]),
        ("Steel Guitar", &[45, 52, 57, 61, 64]),
        ("Ukulele", &[60, 64, 67, 72]),
        ("Banjo", &[50, 55, 59, 62, 67]),
        ("Grand Piano", &[36, 48, 55, 64, 71, 74]),
        ("Violin", &[55, 62]),
    ] {
        let name = if name == "Banjo" {
            "Bluegrass Banjo"
        } else {
            name
        };
        let mut s = Song::plain(name, &[]);
        s.chord(0.0, chord, 0.8, 2.0).heard(0.5);
        let on = s.s.all_there_is();
        for key in chord {
            let of_it = on
                .iter()
                .filter(|(_, at, loud)| (at - f32::from(*key)).abs() < 0.1 && *loud > 0.002);
            assert_eq!(of_it.count(), 1, "{name}: {key} in {on:?}");
        }
    }
}

/// How much is over 3 kHz in so many milliseconds from `at`, in dB.
fn edge(x: &[f32], at: f64, ms: f64) -> f64 {
    let from = (at * RATE) as usize;
    let x = &x[from..from + (ms * 48.0) as usize];
    let d: Vec<f32> = x.windows(3).map(|w| w[0] - 2.0 * w[1] + w[2]).collect();
    db(rms(&d))
}

#[test]
fn a_note_over_another_is_slurred_if_the_hand_slurs() {
    let play = |overlap: f32, mark: &str| {
        let sets = [(p::OVERLAP, overlap), (p::TOOL, 2.0)];
        let x = Song::plain("Steel Guitar", &sets)
            .note(0.0, 41, 0.8, 1.5)
            .marked(0.5, 43, 0.8, 1.0, mark)
            .heard(1.2);
        (edge(&x, 0.5, 60.0), there(&x, 0.8, 43), there(&x, 0.8, 41))
    };
    let (plucked, hammered) = (play(0.0, ""), play(1.0, ""));
    assert!(hammered.0 < plucked.0 - 1.0, "{hammered:?} {plucked:?}");
    assert!(hammered.1 > plucked.1 - 14.0, "{hammered:?} {plucked:?}");
    assert!(hammered.2 < hammered.1 - 20.0);
    // Saying so on the note is the same, whatever the hand would do.
    let said = play(0.0, "hammer");
    assert!((said.0 - hammered.0).abs() < 2.0, "{said:?} {hammered:?}");
}

#[test]
fn the_way_it_is_played_is_the_same_thing_set_switched_or_written_down() {
    for name in ["Nylon Guitar", "Violin", "Grand Piano", "Koto"] {
        let v = values(named(name));
        let keys: Vec<_> = switches(&v).map(|(key, n, _)| (key, n)).collect();
        assert!(!keys.is_empty(), "{name}");
        for way in ways_of(crate::strings::ways::kinds(&v)) {
            let n = WAYS.iter().position(|w| w.word == way.word).unwrap();
            let line = |s: &mut Song, mark: &str| {
                s.marked(0.1, 62, 0.7, 0.4, mark)
                    .marked(0.4, 64, 0.7, 0.4, mark);
                s.heard(1.0)
            };
            let sets = [(p::HUMAN, 0.0)];
            let written = line(&mut Song::of(named(name), &sets), way.word);
            let set = line(
                &mut Song::of(named(name), &[sets[0], (p::WAY, n as f32)]),
                "",
            );
            assert!(written == set, "{name}: {}", way.word);
            if let Some((key, _)) = keys.iter().find(|k| k.1 == n) {
                let mut s = Song::of(named(name), &[sets[0], (p::SWITCHES, 1.0)]);
                s.note(0.0, *key, 1.0, 0.05);
                assert!(
                    line(&mut s, "") == written,
                    "{name}: the key of {}",
                    way.word
                );
            }
        }
    }
}

#[test]
fn words_it_does_not_know_are_passed_over() {
    let play = |mark: &str| {
        Song::of(named("Nylon Guitar"), &[])
            .marked(0.0, 57, 0.7, 0.4, mark)
            .heard(0.3)
    };
    assert!(play("la la") == play(""));
    assert!(play("Mute, please") == play("mute"));
    assert!(play("mute") != play(""));
}

#[test]
fn every_way_of_playing_is_heard_on_every_instrument_that_has_it() {
    // Dry, for a room makes more of what is held than of what is struck.
    let dry = [(p::ROOM, 0.0)];
    for (n, i) in INSTRUMENTS.iter().enumerate() {
        let v = values(i);
        let (lo, hi) = range(&v);
        let key = lo + (hi - lo) / 3;
        let plain = {
            let x = Song::of(i, &dry)
                .note(0.0, key, 0.8, 0.5)
                .note(0.4, key + 2, 0.8, 0.4)
                .heard(0.9);
            db(rms(&x[..24_000]))
        };
        // A quarter of them each, and another quarter for the next.
        let ways = ways_of(crate::strings::ways::kinds(&v));
        for way in ways.skip(n % 4).step_by(4) {
            let x = Song::of(i, &dry)
                .marked(0.0, key, 0.8, 0.5, way.word)
                .marked(0.4, key + 2, 0.8, 0.4, way.word)
                .heard(0.9);
            let has = db(rms(&x[..24_000])) - plain;
            // A pick along the windings is not much without an amplifier.
            let least = match way.word {
                "dead" | "wood" | "scrape" => -32.0,
                _ => -24.0,
            };
            assert!(has > least, "{} {}: {has:.0} dB", i.name, way.word);
            assert!(
                has < 12.0 && peak(&x) < 4.0,
                "{} {}: {has:.0} dB",
                i.name,
                way.word
            );
        }
    }
}

#[test]
fn a_harmonic_is_the_note_with_nothing_of_its_string_below() {
    // The twelfth over an open string: a third of it.
    let x = Song::plain("Nylon Guitar", &[])
        .marked(0.0, 59, 0.9, 2.0, "harmonic")
        .heard(1.0);
    let lower = there(&x, 0.4, 40).max(there(&x, 0.4, 52));
    assert!(there(&x, 0.4, 59) > lower + 25.0);
}

/// The note itself and its octave are gone, and what is left is nearly as loud.
#[test]
fn a_pinched_note_squeals() {
    for name in ["Electric, Bridge Pickup", "Steel Guitar"] {
        for key in [45, 48, 55, 62, 67, 72, 76] {
            let play = |mark: &str| {
                let x = Song::plain(name, &[])
                    .marked(0.0, key, 0.9, 2.0, mark)
                    .heard(0.6);
                x[(0.2 * RATE) as usize..].to_vec()
            };
            let (plain, x) = (db(rms(&play("plain"))), play("pinch"));
            let f = hertz(f64::from(key));
            let low = db(level(&x, RATE, f)).max(db(level(&x, RATE, 2.0 * f)));
            let all = db(rms(&x));
            assert!(all > low + 20.0, "{name} {key}: {low:.1} in {all:.1}");
            assert!(all > plain - 18.0, "{name} {key}: {all:.1}, {plain:.1}");
        }
    }
}

/// Once it has arrived, each period is like the one before.
#[test]
fn a_slide_under_a_bow_arrives_without_a_stumble() {
    for name in ["Erhu", "Violin", "Cello"] {
        let key = if name == "Cello" { 53 } else { 77 } - if name == "Erhu" { 12 } else { 0 };
        let x = Song::plain(name, &[])
            .note(0.0, key - 3, 0.6, 0.65)
            .marked(0.6, key, 0.6, 2.0, "slide")
            .heard(1.6);
        let period = RATE / hertz(f64::from(key));
        let long = period.ceil() as usize;
        // How much a period is unlike the next, against how much there is.
        let unlike = |at: f64| {
            let n = (at * RATE) as usize;
            let (mut off, mut all) = (0.0, 0.0);
            for k in n..n + long {
                let t = k as f64 + period;
                let (i, part) = (t as usize, t.fract() as f32);
                off += (x[k] - x[i] - part * (x[i + 1] - x[i])).powi(2);
                all += x[k].powi(2);
            }
            (off / all).sqrt()
        };
        let worst = |a: f64, b: f64| {
            let n = ((b - a) / 0.002) as usize;
            (0..n)
                .map(|k| unlike(a + 0.002 * k as f64))
                .fold(0.0, f32::max)
        };
        let (arrives, later) = (worst(0.71, 0.87), worst(1.1, 1.5));
        println!("{name}: {arrives:.3}, and later {later:.3}");
        assert!(
            arrives < later + 0.15,
            "{name}: {arrives:.3}, then {later:.3}"
        );
    }
}

#[test]
fn a_muted_string_is_short_and_a_pedalled_one_is_not() {
    let fall = |name: &str, mark: &str, pedal: bool| {
        let mut s = Song::plain(name, &[]);
        if pedal {
            s.cc(0.0, 64, 127);
        }
        let x = s.marked(0.05, 52, 0.8, 0.3, mark).heard(1.6);
        there(&x, 0.1, 52) - there(&x, 1.2, 52)
    };
    // The first second of a piano's note is the fast part of it.
    assert!(fall("Grand Piano", "", true) < 24.0);
    assert!(fall("Grand Piano", "", false) > 40.0);
    assert!(fall("Electric, Neck Pickup", "mute ring", false) > 30.0);
}

#[test]
fn it_slides_bends_and_shakes_to_where_it_is_told() {
    let at = |x: &[f32], t: f64, key: f64| {
        let from = (t * RATE) as usize;
        cents(pitch(&x[from..from + 9_600], RATE, hertz(key)), hertz(key))
    };
    let mut s = Song::plain("Electric, Neck Pickup", &[(p::BEND_RANGE, 2.0)]);
    s.note(0.0, 57, 0.8, 3.0).event(
        1.0,
        applause_plugin::NoteEvent::PitchBend {
            frame: 0,
            value: 8_191,
            channel: 0,
        },
    );
    let x = s.heard(2.0);
    assert!(at(&x, 0.5, 57.0).abs() < 4.0);
    assert!(at(&x, 1.5, 59.0).abs() < 4.0);
    let x = Song::plain("Electric, Neck Pickup", &[])
        .note(0.0, 57, 0.8, 1.0)
        .marked(0.6, 60, 0.8, 1.5, "slide")
        .heard(1.8);
    assert!(at(&x, 1.2, 60.0).abs() < 4.0, "{}", at(&x, 1.2, 60.0));
}

#[test]
fn a_string_taken_for_another_note_does_not_click() {
    for (name, first, second) in [
        ("Nylon Guitar", 41u8, 43u8),
        ("Steel Guitar", 41, 44),
        ("Violin", 56, 58),
        ("Harp", 60, 60),
        ("Grand Piano", 60, 60),
    ] {
        // The new note is next to nothing, so what is heard is the old one's
        // being stopped.
        let x = Song::plain(name, &[(p::DYNAMICS, 40.0)])
            .note(0.0, first, 1.0, 2.0)
            .note(0.5, second, 0.02, 1.0)
            .heard(0.8);
        let step = |a: usize, b: usize| {
            x[a..b]
                .windows(2)
                .fold(0.0f32, |m, w| m.max((w[1] - w[0]).abs()))
        };
        // What a hand does to a string is less than plucking it was.
        let (began, after) = (step(0, 2_400), step(23_990, 26_400));
        let before = step(19_200, 23_900);
        assert!(
            after < (0.25 * began).max(1.2 * before),
            "{name}: {after} after {began} and {before}"
        );
    }
}

#[test]
fn the_same_is_heard_at_every_rate() {
    for name in [
        "Steel Guitar",
        "Violin",
        "Grand Piano",
        "Sitar",
        "Electric, Driven",
    ] {
        let at = |rate: f64| {
            let mut s = Song::of(
                named(name),
                &[(p::HUMAN, 0.0), (p::VIBRATO, 0.0), (p::HAIR, 0.0)],
            )
            .at_rate(rate);
            let x = s.note(0.0, 57, 0.8, 1.5).heard(1.0);
            let x = &x[(0.3 * rate) as usize..];
            [1.0, 2.0, 3.0, 5.0, 8.0].map(|n| {
                let f = partial(x, rate, n * hertz(57.0), 40.0);
                db(level(x, rate, f))
            })
        };
        let usual = at(48_000.0);
        for rate in [44_100.0, 96_000.0, 192_000.0] {
            let has = at(rate);
            for (n, (a, b)) in has.iter().zip(&usual).enumerate() {
                // What is 45 dB under the rest is not the sound of it.
                let heard = usual.iter().fold(-200.0f64, |m, x| m.max(*x)) - 45.0;
                assert!(
                    (a - b).abs() < 3.5 || a.max(*b) < heard,
                    "{name} at {rate}, {n}: {has:.0?} and {usual:.0?}"
                );
            }
        }
    }
}

#[test]
fn nothing_is_folded_down_under_a_high_note() {
    for (name, key) in [
        ("Violin", 93u8),
        ("Harp", 96),
        ("Harpsichord", 89),
        ("Mandolin", 88),
    ] {
        let mut s = Song::plain(name, &[(p::HAIR, 0.0), (p::HARD, 100.0)]);
        let x = s.note(0.0, key, 1.0, 1.0).heard(0.9);
        let x = &x[14_400..];
        let f = hertz(key.into());
        let note = level(x, RATE, f);
        let mut most = 0.0f64;
        for n in 2..60 {
            most = most.max(level(x, RATE, f * f64::from(n) / 64.0));
        }
        // A bow lets go between two samples, and what that leaves is under the
        // noise of its hair.
        let least = if name == "Violin" { -44.0 } else { -60.0 };
        assert!(db(most / note) < least, "{name}: {:.0}", db(most / note));
    }
}

/// A cheap one, the same every time.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }
}

#[test]
fn nothing_anybody_can_set_makes_it_blow_up() {
    let mut dice = Dice(0x5eed_cafe);
    let ids: Vec<u32> = (0..p::COUNT as u32)
        // What only a coil hears is thrown at coils, in `electric.rs`.
        .filter(|id| span(*id).is_some() && !(p::RATTLE..192).contains(id))
        .collect();
    for n in 0..100 {
        let i = &INSTRUMENTS[n % INSTRUMENTS.len()];
        let rate = [44_100.0, 48_000.0, 96_000.0, 192_000.0][n % 4];
        // All at random, or an instrument with a few things at their ends.
        let mut sets: Vec<(u32, f32)> = Vec::new();
        for id in &ids {
            let (lo, hi) = span(*id).unwrap();
            let x = dice.next();
            match n % 3 {
                0 => sets.push((*id, lo + (hi - lo) * x)),
                _ if x < 0.15 => sets.push((*id, if x < 0.075 { lo } else { hi })),
                _ => {}
            }
        }
        // Loudness is not what is asked about.
        sets.push((p::VOLUME, 0.0));
        let mut s = Song::of(i, &sets).at_rate(rate);
        for k in 0..14 {
            let mark = WAYS[(dice.next() * WAYS.len() as f32) as usize].word;
            let key = 20 + (dice.next() * 88.0) as u8;
            let at = 0.07 * f64::from(k);
            s.marked(at, key, dice.next(), f64::from(dice.next()) * 0.5, mark);
        }
        s.cc(0.3, 1, 127).cc(0.5, 64, 127);
        let [l, r] = s.play(1.1);
        let most = peak(&l).max(peak(&r));
        // (The loudest of them is 16: a double bass through a pickup, an
        // amplifier and a cabinet with everything turned up. The 107 there
        // was once, from a harpsichord with its highs at ten seconds, was the
        // crack of a string that breaks, whose filter was past what it could
        // do at 44.1 kHz: `rub::EDGE`, and
        // `no_pitch_and_no_width_makes_the_filter_ring_by_itself`.)
        assert!(
            l.iter().chain(&r).all(|x| x.is_finite()) && most < 30.0,
            "{n}, {} at {rate}: {most} from {sets:?}",
            i.name
        );
    }
}

/// Everything that says how long something rings, and the two ends of each.
const LASTS: &[u32] = &[
    p::RING,
    p::RING_KEY,
    p::HIGHS,
    p::HIGHS_KEY,
    p::STOPPED,
    p::RELEASE,
    p::UNDAMPED,
    p::SYMPATHY,
    p::EXTRA_RING,
    p::EXTRA_LEVEL,
    p::HELD_RING,
    p::PEDALLING,
    p::BODY_RING,
    p::ROOM_RING,
];

/// No amplifier and no pedals: those are made to hold a note up as it dies,
/// and this is about the strings.
const BARE: &[(u32, f32)] = &[
    (p::DRIVE, 0.0),
    (p::AMP, 0.0),
    (p::DIRT, 0.0),
    (p::BOOST, 0.0),
    (p::GATE, 0.0),
    (p::CLEAN, 0.0),
    (p::FEEDBACK, 0.0),
];

/// A string and what rings along with it are things that lose what they are
/// given: however long every part of every instrument is told to ring, under
/// the pedal or not, at 44.1, 48 and 96 kHz, nothing gets louder once nobody
/// is playing, and told to ring for ever it is not much louder than the
/// instrument as it is made.
#[test]
fn nothing_told_to_ring_for_ever_rings_louder_and_louder() {
    let mut dice = Dice(0x0dd_ba11);
    for (n, i) in INSTRUMENTS.iter().enumerate() {
        let v = values(i);
        let (low, high) = range(&v);
        let rate = [44_100.0, 48_000.0, 96_000.0][n % 3];
        // Ten notes of its own in a second, the last of them let go at 1.2.
        let notes: Vec<(f64, u8, f32, f64)> = (0..10)
            .map(|k| {
                let key = low + (dice.next() * f32::from(high.saturating_sub(low))) as u8;
                let at = 0.1 * f64::from(k);
                (at, key.min(108), 0.5 + 0.5 * dice.next(), 0.1 + 0.1 * f64::from(dice.next()))
            })
            .collect();
        let play = |sets: &[(u32, f32)], pedal: u8, seconds: f64| {
            let mut s = Song::of(i, &[BARE, sets].concat()).at_rate(rate);
            for (at, key, velocity, long) in &notes {
                s.note(*at, *key, *velocity, *long);
            }
            s.cc(0.0, 64, pedal).cc(2.0, 64, 0);
            let [l, r] = s.play(seconds);
            assert!(l.iter().chain(&r).all(|x| x.is_finite()), "{}", i.name);
            // The louder side, in quarters of a second.
            let quarter = (0.25 * rate) as usize;
            let loud = |x: &[f32]| x.chunks(quarter).map(peak).collect::<Vec<f32>>();
            let (l, r) = (loud(&l), loud(&r));
            l.iter().zip(&r).map(|(a, b)| a.max(*b)).collect::<Vec<f32>>()
        };
        let made = play(&[], 0, 1.5).iter().fold(0.0f32, |m, x| m.max(*x));
        // Everything at its longest under the pedal; everything at its
        // shortest; and each where the dice say, the pedal half down.
        for way in 0..3 {
            let sets: Vec<(u32, f32)> = LASTS
                .iter()
                .map(|id| {
                    let (lo, hi) = span(*id).unwrap();
                    // (No dampers from the lowest key up, and no shorter
                    // higher up or lower down, are the low ends of theirs.)
                    let down = [p::UNDAMPED, p::RING_KEY, p::HIGHS_KEY].contains(id);
                    let most = if down { lo } else { hi };
                    let least = if most == lo { hi } else { lo };
                    match way {
                        0 => (*id, most),
                        1 => (*id, least),
                        _ => (*id, if dice.next() < 0.5 { least } else { most }),
                    }
                })
                .collect();
            let pedal = [127, 0, 64][way];
            let loud = play(&sets, pedal, 4.5);
            let most = loud.iter().fold(0.0f32, |m, x| m.max(*x));
            // Nobody plays after 1.2 s and the pedal comes up at 2: from half
            // a second after that nothing is ever as loud again as it was.
            let before = loud[..10].iter().fold(0.0f32, |m, x| m.max(*x));
            let after = loud[10..].iter().fold(0.0f32, |m, x| m.max(*x));
            assert!(
                after <= before,
                "{} at {rate}, {way}: {after} after {before} from {sets:?}",
                i.name
            );
            // Told to ring for ever, it is what was played and no more: three
            // times the instrument as it is made is the most of these, a
            // section of violas whose bows the pedal keeps going.
            assert!(
                way > 0 || most < 4.0 * made,
                "{} at {rate}: {most}, and {made} as it is made",
                i.name
            );
            // (3.3 is the most of them, an electric guitar with no amplifier
            // after it. It was 12.6 from a piano told to be over at once, the
            // pedal half down: every string of it took of the bridge what it
            // was to lose, and together eleven times what there was
            // (`along::ALL`). And 7 from violins as dead, whose bows were as
            // much heavier as the strings lost more, without end.)
            assert!(most < 6.0, "{} at {rate}, {way}: {most} from {sets:?}", i.name);
        }
    }
}
