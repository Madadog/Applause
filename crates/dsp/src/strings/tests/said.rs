//! What is said of one note is heard of that note, what is said at a moment is
//! done at that moment, and neither has to do with how the blocks are cut.

use super::measure::*;
use super::play::*;
use crate::strings::instruments::INSTRUMENTS;
use crate::strings::params::{param as p, Hands};
use crate::strings::touch::Hiss;
use crate::strings::StringPlayer;
use applause_plugin::{NoteEvent, NoteExpr, Plugin};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

fn finger(pitch: u8, value: f32) -> NoteEvent {
    NoteEvent::Expression {
        frame: 0,
        pitch,
        which: NoteExpr::Tuning,
        value,
    }
}

fn key(pitch: u8, velocity: f32) -> NoteEvent {
    NoteEvent::On {
        frame: 0,
        pitch,
        velocity,
        channel: 0,
    }
}

/// The strings that sound after `at` seconds, to the semitone, lowest first.
fn sounds(s: &mut Song, at: f64) -> Vec<f32> {
    let mut then = Vec::new();
    s.watched(at, 64, |_, s| then = s.all_there_is());
    let loudest = then.iter().fold(0.0f32, |m, x| m.max(x.2));
    let heard = then.iter().filter(|x| x.2 > 0.1 * loudest);
    let mut all: Vec<f32> = heard.map(|x| x.1.round()).collect();
    all.sort_by(f32::total_cmp);
    all
}

const STILL: &[(u32, f32)] = &[(p::VIBRATO, 0.0), (p::HUMAN, 0.0), (p::APART, 0.0)];

#[test]
fn a_note_that_is_bent_is_bent_from_its_beginning() {
    for name in ["Steel Guitar", "Violin", "Grand Piano", "Violin Section"] {
        // Told on the frame it begins on, which is how a clip tells it.
        let mut s = Song::of(named(name), STILL);
        s.note(0.0, 67, 0.7, 0.6).event(0.0, finger(67, 3.0));
        let all = sounds(&mut s, 0.4);
        assert!(!all.is_empty(), "{name}");
        assert!(all.iter().all(|p| *p == 70.0), "{name}: {all:?}");
        // The next is itself again.
        s.note(3.0, 67, 0.7, 0.5);
        let all = sounds(&mut s, 3.4);
        assert!(all.iter().all(|p| *p == 67.0), "{name}: {all:?}");
    }
}

#[test]
fn a_bend_is_not_the_next_notes_on_the_string_and_is_there_again_after_it() {
    for (moved, is) in [(None, 70.0), (Some(2.0), 69.0)] {
        let mut s = Song::plain("Violin", &[]);
        s.note(0.0, 67, 0.7, 2.0).event(0.1, finger(67, 3.0));
        s.note(0.5, 71, 0.7, 0.5);
        if let Some(to) = moved {
            s.event(0.8, finger(67, to));
        }
        assert_eq!(sounds(&mut s, 0.4), [70.0]);
        assert_eq!(sounds(&mut s, 0.9), [71.0], "slurred, and not bent");
        assert_eq!(sounds(&mut s, 1.5), [is], "and back");
    }
}

#[test]
fn whoever_joins_in_has_the_note_where_the_others_have_it() {
    let mut s = Song::of(named("Violin Section"), STILL);
    s.event(0.0, key(62, 0.7)).event(0.5, key(67, 0.7));
    s.event(0.5, finger(67, 3.0)).event(0.55, key(62, 0.0));
    let all = sounds(&mut s, 1.4);
    assert_eq!(all, [70.0; 8]);
}

#[test]
fn a_chord_of_one_key_is_bent_as_one() {
    let mut s = Song::plain("Electric, Bridge Pickup", &[(p::ONE_KEY, 2.0)]);
    s.note(0.0, 45, 0.8, 1.0);
    let before = sounds(&mut s, 0.4);
    assert!(before.len() > 1, "{before:?}");
    s.event(0.1, finger(45, 2.0));
    let after = sounds(&mut s, 0.4);
    let up: Vec<f32> = before.iter().map(|p| p + 2.0).collect();
    assert_eq!(after, up);
}

#[test]
fn all_notes_off_is_when_it_is_said_and_not_a_block_before() {
    for block in [64, 512, 4096] {
        for name in ["Steel Guitar", "Violin"] {
            // Heard for as long as it was held, and no longer.
            let mut s = Song::plain(name, &[]);
            s.note(0.011, 67, 0.8, 3.0).cc(0.08, 123, 0);
            let [x, _] = s.watched(1.5, block, |_, _| {});
            let (held, over) = (peak(&x[..3800]), peak(&x[60_000..]));
            assert!(held > 0.003, "{name}, in blocks of {block}: {held}");
            assert!(over < 0.01 * held, "{name}, in blocks of {block}: {over}");
        }
        // How loud they are to be is not a note, however late somebody is.
        let next = |told: f64| {
            let mut s = Song::of(named("Violin Section"), &[(p::LOOSE, 100.0)]);
            s.note(0.0, 67, 0.7, 0.3).cc(told, 11, 10).cc(0.4, 123, 0);
            s.note(1.0, 67, 0.7, 1.0);
            db(rms(&s.watched(2.0, block, |_, _| {})[0][67_000..]))
        };
        let (a, b) = (next(0.05), next(0.398));
        assert!((a - b).abs() < 0.5, "{a:.1} dB and {b:.1} dB");
    }
}

#[test]
fn whoever_is_made_of_another_has_forgotten_it_when_there_are_more_again() {
    let first = |before: bool| {
        let mut s = StringPlayer::new();
        s.load(&named("Violin").params());
        s.set_param(p::EACH, 3.0);
        s.prepare(48_000.0, 256);
        let (mut l, mut r) = ([0.0f32; 256], [0.0f32; 256]);
        if before {
            s.process(&mut l, &mut r, &[key(76, 0.9)]);
            for n in 0..800 {
                // One of them alone, in the middle of it.
                if n == 100 {
                    s.set_param(p::EACH, 1.0);
                }
                s.process(&mut l, &mut r, &[]);
            }
            s.set_param(p::EACH, 3.0);
        }
        // Before they come to it, for they are late.
        s.process(&mut l, &mut r, &[key(60, 0.8)]);
        peak(&l)
    };
    let (fresh, again) = (first(false), first(true));
    assert!(again < fresh + 1e-3, "{fresh} and {again}");
}

#[test]
fn who_goes_on_holding_a_note_is_not_moved_by_what_the_others_begin() {
    // The cello and the one who is made of it, with the others and without.
    let cello = |others: bool| {
        let sets = [(p::EACH, 2.0), (p::ROOM, 0.0)];
        let mut s = Song::of(named("String Quartet"), &sets);
        s.s.set_aside(0b0111);
        s.note(0.0, 40, 0.7, 2.0);
        if others {
            s.note(0.8, 76, 0.7, 0.5).note(1.1, 69, 0.7, 0.5);
        }
        s.play(2.0)
    };
    let (alone, among) = (cello(false), cello(true));
    assert!(peak(&alone[0]) > 1e-3, "it is the cello that has it");
    assert!(alone == among);
}

#[test]
fn a_gate_shuts_when_it_does_however_long_it_was_asked_before() {
    let play = |block: usize| {
        let mut s = Song::of(named("Thrash Rhythm"), &[(p::ROOM, 0.0)]);
        s.note(6_000.25 / RATE, 40, 0.9, 0.1);
        s.watched(0.8, block, |_, _| {})
    };
    let (a, b) = (play(64), play(512));
    let two = a.iter().flatten().zip(b.iter().flatten());
    let far = two.fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
    assert!(far < 1e-3 * peak(&a[0]), "{far} of {}", peak(&a[0]));
}

/// Somebody at a keyboard who does everything at once, on some instrument or
/// other: keys into each other and chords, taps, wheels, pedals, bends of one
/// note, words and the panic button.
///
/// All of it on the strings' own step, for between two of them a note is only as
/// near as a block lets it be.
fn anything(seed: u32, each: f32, step: usize) -> (String, Song) {
    let mut dice = Hiss(seed.wrapping_mul(0x9E37_79B9) | 1);
    let mut below = move |n: usize| ((0.5 + 0.5 * dice.draw()) * n as f32) as usize % n;
    let i = &INSTRUMENTS[below(INSTRUMENTS.len())];
    let mut sets = vec![(p::ROOM, 0.0), (p::EACH, each)];
    let v = values(i);
    if v.get(p::KIND) < 0.5 && v.get(p::PLAYERS) < 1.5 {
        sets.push((p::PLAYERS, [1.0, 2.0, 5.0][below(3)]));
        sets.push((p::DIVIDE, below(2) as f32));
    }
    if v.hands() == Hands::Neck && below(4) == 0 {
        // Somebody strums it, if it can be strummed.
        sets.push((p::HAND, 1.0 + below(3) as f32));
    }
    let mut s = Song::of(i, &sets);
    let (lo, hi) = range(&v);
    let mut n = below(4000);
    let mut last = None;
    while n < 40_000 {
        // Between two samples, for the clock is not whole numbers.
        let at = ((n - n % step) as f64 + 0.25) / RATE;
        let k = lo + below(usize::from(hi - lo) + 1) as u8;
        let cc = [1, 11, 11, 64, 64, 123][below(6)];
        let value = [0, 30, 90, 127][below(4)];
        match below(10) {
            0 | 1 => _ = s.cc(at, cc, value),
            2 => {
                let value = below(16_000) as i16 - 8000;
                s.event(at, NoteEvent::PitchBend { frame: 0, value, channel: 0 });
            }
            3 => _ = s.event(at, finger(last.unwrap_or(k), below(5) as f32)),
            _ => {
                let long = [64, 640, 3008, 9024, 20_032][below(5)] as f64 / RATE;
                s.marked(at, k, 0.2 + 0.1 * below(8) as f32, long, "");
                if below(3) == 0 {
                    s.event(at, finger(k, 2.0));
                }
                last = Some(k);
            }
        }
        // Together, close, in the next block, or after everybody has rested.
        n += [0, 96, 512, 1504, 4000, 13_024][below(6)];
    }
    (format!("{}, {seed}", i.name), s)
}

/// `SEEDS=5000` plays as many of them.
#[test]
fn whatever_is_played_is_the_same_however_the_blocks_are_cut() {
    let far = |seed: u32, each: f32| {
        let (name, mut s) = anything(seed, each, 64);
        let whole = s.watched(1.2, 512, |_, _| {});
        let block = [64, 1024, 4096][seed as usize / 3 % 3];
        // Somebody new: nobody's hands are as uneven twice.
        let cut = anything(seed, each, 64).1.watched(1.2, block, |_, _| {});
        let most = whole.iter().flatten().fold(0.0f32, |m, a| m.max(a.abs()));
        let two = whole.iter().flatten().zip(cut.iter().flatten());
        let far = two.fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
        (name, each, block, far / most.max(1e-3))
    };
    let seeds = std::env::var("SEEDS").map_or(100, |n| n.parse().unwrap());
    let next = AtomicU32::new(0);
    let all: Vec<_> = std::thread::scope(|on| {
        let some = || {
            let mine = std::iter::repeat_with(|| next.fetch_add(1, Relaxed));
            let mine = mine.take_while(|n| *n < seeds);
            mine.map(|n| far(n, 1.0 + (n % 3) as f32))
                .collect::<Vec<_>>()
        };
        let all: Vec<_> = (0..4).map(|_| on.spawn(some)).collect();
        all.into_iter().flat_map(|t| t.join().unwrap()).collect()
    });
    let bad: Vec<_> = all.iter().filter(|a| a.3 > 1e-3).collect();
    assert!(bad.is_empty(), "{} of {seeds}: {bad:#?}", bad.len());
}
