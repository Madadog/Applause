//! Notes into each other, notes at once, and what is let go.

use super::measure::*;
use super::play::*;
use crate::strings::touch::Hiss;
use crate::winds::instruments::INSTRUMENTS;
use crate::winds::params::param as p;
use crate::winds::{Told, WindPlayer};
use applause_plugin::{NoteEvent, NoteExpr, Plugin};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// Who plays what, after `at` seconds.
fn at(s: &mut Song, at: f64) -> Vec<(usize, f32)> {
    let mut then = Vec::new();
    s.watched(at, 64, |_, s| then = s.playing());
    let mut out: Vec<_> = then.iter().map(|p| (p.0, p.1)).collect();
    out.sort_by(|a, b| a.1.total_cmp(&b.1));
    out
}

fn keys(of: &[(usize, f32)]) -> Vec<f32> {
    of.iter().map(|p| p.1).collect()
}

/// The quietest 5 ms between two times, against the loudest there.
fn dip(x: &[f32], from: f64, to: f64) -> f64 {
    let part = &x[(from * RATE) as usize..(to * RATE) as usize];
    let e: Vec<f64> = part.as_chunks::<240>().0.iter().map(|x| rms(x)).collect();
    let most = e.iter().fold(0.0f64, |a, b| a.max(*b));
    let least = e.iter().fold(f64::MAX, |a, b| a.min(*b));
    db(least / most)
}

#[test]
fn a_note_that_begins_before_the_last_has_ended_is_slurred_from_it() {
    for name in [
        "Flute",
        "Clarinet",
        "Oboe",
        "Alto Saxophone",
        "Trumpet",
        "Trombone",
    ] {
        let line = |over: f64| {
            let mut s = Song::plain(name, &[]);
            s.note(0.0, 70, 0.7, 0.5 + over).note(0.5, 72, 0.7, 0.6);
            let one = at(&mut s, 0.7);
            assert_eq!(one, [(0, 72.0)], "{name}: one breath, one note");
            s.heard(1.0)
        };
        let (slurred, tongued) = (line(0.05), line(-0.06));
        let (a, b) = (dip(&slurred, 0.35, 0.75), dip(&tongued, 0.35, 0.75));
        assert!(a > -9.0, "{name}: {a:.1} dB of a hole in a slur");
        assert!(b < a - 6.0, "{name}: {b:.1} dB between two tongued notes");
        // And it gets there.
        let f = hertz(72.0);
        let off = cents(pitch(&slurred[31_000..46_000], RATE, f), f);
        assert!(off.abs() < 3.0, "{name}: {off:.1} cents");
    }
}

#[test]
fn letting_go_goes_back_to_what_is_still_held() {
    let mut s = Song::plain("Clarinet", &[]);
    s.note(0.0, 60, 0.7, 1.5).note(0.3, 64, 0.7, 0.4);
    assert_eq!(at(&mut s, 0.6), [(0, 64.0)]);
    assert_eq!(at(&mut s, 1.0), [(0, 60.0)]);
    assert_eq!(at(&mut s, 1.7), []);
}

#[test]
fn keys_that_go_down_together_are_a_chord_and_each_is_somebodys() {
    let mut s = Song::plain("Trumpet", &[]);
    s.chord(0.0, &[60, 64, 67], 0.7, 1.0);
    // By hand, and so not all at once.
    s.note(0.02, 72, 0.7, 1.0);
    let four = at(&mut s, 0.4);
    assert_eq!(keys(&four), [60.0, 64.0, 67.0, 72.0]);
    let x = s.heard(1.0);
    for key in [60, 64, 67, 72] {
        let l = db(level(&x[24_000..40_000], RATE, hertz(key.into())));
        assert!(l > -60.0, "{key}: {l:.1} dB");
    }
}

#[test]
fn chords_into_each_other_go_on_with_the_nearest_voice() {
    let mut s = Song::plain("Clarinet", &[]);
    s.chord(0.0, &[60, 64, 67], 0.7, 1.0);
    let before = at(&mut s, 0.5);
    s.chord(0.95, &[59, 65, 69], 0.7, 1.0);
    let after = at(&mut s, 1.5);
    assert_eq!(keys(&after), [59.0, 65.0, 69.0]);
    let who = |of: &[(usize, f32)]| of.iter().map(|p| p.0).collect::<Vec<_>>();
    assert_eq!(who(&before), who(&after), "each to the next");
}

#[test]
fn it_can_be_told_that_everybody_has_a_note_of_their_own() {
    let mut s = Song::plain("Clarinet", &[(p::OVERLAP, 2.0)]);
    s.note(0.0, 60, 0.7, 1.0).note(0.4, 67, 0.7, 1.0);
    assert_eq!(keys(&at(&mut s, 0.8)), [60.0, 67.0]);
    // When there is nobody left the first is over, and does not come back.
    let mut s = Song::plain("Clarinet", &[(p::OVERLAP, 2.0)]);
    for n in 0..20 {
        s.note(0.05 * f64::from(n), 50 + n, 0.7, 2.0 - 0.05 * f64::from(n));
    }
    assert_eq!(at(&mut s, 1.5).len(), 16);
    assert_eq!(at(&mut s, 2.5), []);
    // Or that the tongue is between them, on one instrument.
    let mut s = Song::plain("Clarinet", &[(p::OVERLAP, 1.0)]);
    s.note(0.0, 60, 0.7, 1.0).note(0.4, 67, 0.7, 1.0);
    assert_eq!(keys(&at(&mut s, 0.8)), [67.0]);
}

#[test]
fn a_key_that_is_only_touched_is_a_short_note_and_not_none() {
    // What is played live comes a block at a time, so a tap is an on and an off
    // at one moment; and in a section somebody is later than that.
    for name in ["Flute", "Trumpet", "Bassoon", "Clarinet Choir"] {
        let mut s = Song::of(named(name), &[]);
        s.note(0.1, 62, 0.8, 1e-5);
        let x = s.heard(2.5);
        assert!(peak(&x[..24_000]) > 0.005, "{name}: {}", peak(&x[..24_000]));
        assert_eq!(at(&mut s, 2.5), [], "{name}");
    }
}

#[test]
fn a_pedal_keeps_what_was_let_go_and_its_end_ends_it() {
    let mut s = Song::plain("French Horn", &[]);
    s.cc(0.0, 64, 127).chord(0.1, &[53, 57, 60], 0.7, 0.4);
    s.cc(2.0, 64, 0);
    assert_eq!(keys(&at(&mut s, 1.5)), [53.0, 57.0, 60.0]);
    assert_eq!(at(&mut s, 2.3), []);
}

#[test]
fn a_pedal_that_comes_up_leaves_a_key_that_is_still_down() {
    let mut s = Song::plain("French Horn", &[]);
    s.note(0.0, 53, 0.7, 2.0).note(0.3, 57, 0.7, 0.4);
    s.cc(0.5, 64, 127).cc(1.0, 64, 0);
    assert_eq!(keys(&at(&mut s, 0.9)), [57.0], "the pedal has it");
    assert_eq!(keys(&at(&mut s, 1.4)), [53.0], "and then the finger");
    assert_eq!(at(&mut s, 2.4), []);
}

/// Where each of those who blow has the pitch, in semitones.
fn bent(s: &mut Song, at: f64) -> Vec<f32> {
    let mut then = Vec::new();
    s.watched(at, 64, |_, s| then = s.playing());
    then.iter().map(|p| p.2.round()).collect()
}

fn finger(pitch: u8, value: f32) -> NoteEvent {
    NoteEvent::Expression {
        frame: 0,
        pitch,
        which: NoteExpr::Tuning,
        value,
    }
}

#[test]
fn a_note_that_is_bent_is_bent_from_its_beginning_and_as_long_as_it_is_held() {
    for name in ["Trumpet", "French Horns, Four"] {
        // Told on the frame it begins on, which is how a clip tells it.
        let mut s = Song::of(named(name), &[(p::VIBRATO, 0.0), (p::HUMAN, 0.0)]);
        s.note(0.0, 60, 0.7, 1.0).event(0.0, finger(60, 5.0));
        let all = bent(&mut s, 0.5);
        assert!(!all.is_empty() && all.iter().all(|p| *p == 65.0), "{all:?}");
        // The next is itself again.
        s.note(1.2, 60, 0.7, 0.5);
        let all = bent(&mut s, 1.6);
        assert!(!all.is_empty() && all.iter().all(|p| *p == 60.0), "{all:?}");
    }
    // Gone back to as it was, and as it has been moved since.
    for (moved, is) in [(None, 65.0), (Some(3.0), 63.0)] {
        let mut s = Song::plain("Trumpet", &[]);
        s.note(0.0, 60, 0.7, 1.5).event(0.0, finger(60, 5.0));
        s.note(0.3, 67, 0.7, 0.5);
        if let Some(to) = moved {
            s.event(0.5, finger(60, to));
        }
        assert_eq!(bent(&mut s, 0.6), [67.0]);
        assert_eq!(bent(&mut s, 1.2), [is]);
    }
    // And whoever joins in has it where the others do.
    let mut s = Song::of(named("French Horns, Four"), &[(p::VIBRATO, 0.0)]);
    for (at, pitch, velocity) in [(0.0, 55, 0.7), (0.2, 60, 0.7), (0.25, 55, 0.0)] {
        let on = NoteEvent::On {
            frame: 0,
            pitch,
            velocity,
            channel: 0,
        };
        s.event(at, on);
    }
    s.event(0.2, finger(60, 5.0));
    assert_eq!(bent(&mut s, 1.4), [65.0; 4]);
}

#[test]
fn all_notes_off_is_when_it_is_said_and_not_a_block_before() {
    for block in [16, 512, 4096] {
        let off = |s: &mut Song, at: f64| {
            s.cc(at, 123, 0);
        };
        // Heard for as long as it was held, and no longer.
        let mut s = Song::plain("Trumpet", &[]);
        s.note(0.011, 65, 0.7, 3.0);
        off(&mut s, 0.08);
        let [x, _] = s.watched(1.0, block, |_, _| {});
        assert!(peak(&x[..4000]) > 0.02, "in blocks of {block}");
        assert_eq!(peak(&x[24_000..]), 0.0, "in blocks of {block}");
        // How loud they are to be is not a note, however late somebody is.
        let next = |told: f64| {
            let mut s = Song::of(named("French Horns, Eight"), &[(p::LOOSE, 100.0)]);
            s.note(0.0, 55, 0.7, 0.3).cc(told, 11, 10);
            off(&mut s, 0.4);
            // Long enough for the last of them to be there.
            s.note(1.0, 55, 0.7, 1.0);
            db(rms(&s.watched(2.0, block, |_, _| {})[0][67_000..]))
        };
        let (a, b) = (next(0.05), next(0.398));
        assert!((a - b).abs() < 0.1, "{a:.1} dB and {b:.1} dB");
    }
}

#[test]
fn one_instrument_is_not_as_late_as_the_section_it_was() {
    let mut s = WindPlayer::new();
    s.load(&named("Trumpet").params());
    s.set_param(p::PLAYERS, 16.0);
    s.set_param(p::LOOSE, 100.0);
    s.set_param(p::DEPTH, 100.0);
    s.set_param(p::VIBRATO, 0.0);
    s.set_param(p::HUMAN, 0.0);
    s.prepare(RATE as f32, 256);
    let (mut l, mut r) = ([0.0f32; 256], [0.0f32; 256]);
    let on = |pitch| NoteEvent::On {
        frame: 0,
        pitch,
        velocity: 0.8,
        channel: 0,
    };
    s.process(&mut l, &mut r, &[on(60)]);
    s.set_param(p::PLAYERS, 1.0);
    s.process(&mut l, &mut r, &[on(60)]);
    for _ in 0..60 {
        s.process(&mut l, &mut r, &[]);
    }
    let up = NoteEvent::PitchBend {
        frame: 0,
        value: 8191,
        channel: 0,
    };
    let before = s.pitch();
    s.process(&mut l, &mut r, &[up]);
    s.process(&mut l, &mut r, &[]);
    assert!(s.pitch() > before + 1.5, "{before} and {}", s.pitch());
}

#[test]
fn the_same_key_again_is_the_same_note_again() {
    for name in ["Trumpet", "Woodwind Quintet"] {
        let mut s = Song::of(named(name), &[(p::HUMAN, 0.0)]);
        s.note(0.0, 65, 0.7, 0.6).note(0.3, 65, 0.7, 1.0);
        s.watched(0.62, 64, |_, _| {});
        let all = at(&mut s, 0.55);
        assert!(!all.is_empty() && all.iter().all(|p| p.1 == 65.0), "{name}");
        // One key, one end, whichever is first.
        assert_eq!(at(&mut s, 3.0), [], "{name}");
    }
}

#[test]
fn more_notes_than_there_are_players_are_all_played() {
    for (name, count) in [
        ("Flutes, Three", 3),
        ("Woodwind Quintet", 5),
        ("Flugelhorn", 1),
    ] {
        let mut s = Song::of(named(name), &[]);
        let chord: Vec<u8> = (0..9).map(|k| 48 + 3 * k).collect();
        s.chord(0.0, &chord, 0.7, 1.0);
        let mut all = keys(&at(&mut s, 0.7));
        all.dedup();
        let want: Vec<f32> = chord.iter().map(|k| f32::from(*k)).collect();
        assert_eq!(all, want, "{name}, of {count}");
        assert_eq!(at(&mut s, 2.5), [], "{name}");
    }
}

#[test]
fn a_key_below_the_instrument_chooses_how_it_is_played_and_makes_no_sound() {
    let v = values(named("Trumpet"));
    let (key, way, _) = crate::winds::switches(&v)
        .find(|s| crate::winds::WAYS[s.1].word == "staccato")
        .expect("a key for it");
    assert!(key < v.range().0, "{key}, {way}");
    let mut s = Song::plain("Trumpet", &[]);
    s.note(0.0, key, 0.8, 0.2);
    assert!(s.heard(0.5).iter().all(|x| *x == 0.0));
    s.note(0.5, 65, 0.8, 1.0);
    let short = s.heard(1.5);
    let long = Song::plain("Trumpet", &[])
        .note(0.5, 65, 0.8, 1.0)
        .heard(1.5);
    let late = 52_000..64_000;
    assert!(rms(&long[late.clone()]) > 100.0 * rms(&short[late]));
}

#[test]
fn the_wheels_do_what_they_are_set_to() {
    let bent = |sets: &[(u32, f32)], e: NoteEvent| {
        let mut s = Song::plain("Alto Saxophone", sets);
        s.event(0.0, e).note(0.0, 65, 0.7, 1.2);
        let x = s.heard(1.2);
        cents(pitch(&x[24_000..52_000], RATE, hertz(65.0)), hertz(65.0))
    };
    let up = NoteEvent::PitchBend {
        frame: 0,
        value: 4096,
        channel: 0,
    };
    assert!((bent(&[], up) - 100.0).abs() < 4.0);
    // A breath controller says how hard, whatever the key was struck with.
    let blown = |value| {
        let mut s = Song::plain("Trumpet", &[]);
        s.cc(0.0, 2, value).note(0.0, 65, 0.2, 1.0);
        db(rms(&s.heard(1.0)[24_000..]))
    };
    assert!(blown(127) > blown(40) + 9.0);
}

/// What whoever looks is told: the note as it sounds, and the tube as it is
/// fingered, which knows nothing of the key it is played from.
#[test]
fn the_tube_that_is_told_of_is_the_one_that_is_fingered() {
    for over in [0.0, 2.0] {
        let mut s = Song::plain("Trumpet", &[(p::TRANSPOSE, over)]);
        // A D over middle C: the third partial of three semitones up.
        s.note(0.0, 62 - over as u8, 0.8, 1.0);
        let watch = s.s.watch().unwrap();
        watch.look(true, 0);
        s.watched(0.5, 64, |_, _| ());
        let mut last = None;
        watch.read(&mut 0, |row| {
            if let Some(Told::Note {
                pitch,
                partial,
                tube,
                ..
            }) = Told::read(row)
            {
                last = Some((pitch.round(), partial, tube.round()));
            }
        });
        assert_eq!(last, Some((62.0, 3, 43.0)), "{over} up");
    }
}

#[test]
fn it_is_the_same_however_the_blocks_are_cut() {
    let one = |name: &str, room: f32, block: usize| {
        let mut s = Song::of(named(name), &[(p::ROOM, room)]);
        s.chord(0.0131, &[62, 66, 69], 0.8, 0.31)
            .marked(0.35, 71, 0.6, 0.2, "scoop flutter")
            .marked(0.5002, 74, 0.9, 0.24, "fall growl")
            .cc(0.41, 1, 90)
            .note(0.7, 57, 0.5, 0.2);
        s.watched(1.6, block, |_, _| {})
    };
    for name in [
        "Trumpet, Lead",
        "Trumpet, Wah",
        "Horn Section",
        "Shakuhachi",
        "Everlasting Breath",
    ] {
        let whole = one(name, 0.0, 1024);
        for block in [1, 31, 256] {
            let cut = one(name, 0.0, block);
            let same = whole[0].iter().zip(&cut[0]).position(|(a, b)| a != b);
            assert_eq!(same, None, "{name}, in blocks of {block}");
            assert!(cut == whole, "{name}, in blocks of {block}");
        }
    }
    // A room does not hear the first few samples of next to nothing, and which
    // those are is by the block.
    let (whole, cut) = (one("Horn Section", 3.0, 1024), one("Horn Section", 3.0, 1));
    let far = whole.iter().flatten().zip(cut.iter().flatten());
    let far = far.fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
    assert!(far < 1e-6, "{far}");
}

/// Somebody at a keyboard who does everything at once: keys into each other and
/// chords, taps, wheels and pedals, bends of one note, words, and the panic
/// button, on some instrument or other.
fn anything(seed: u32, each: f32) -> (String, Song) {
    let mut dice = Hiss(seed.wrapping_mul(0x9E37_79B9) | 1);
    let mut below = move |n: usize| ((0.5 + 0.5 * dice.draw()) * n as f32) as usize % n;
    let i = &INSTRUMENTS[below(INSTRUMENTS.len())];
    let players = [1.0, 2.0, 5.0][below(3)];
    let mut s = Song::of(i, &[(p::ROOM, 0.0), (p::EACH, each)]);
    if values(i).get(p::KIND) < 0.5 {
        s = Song::of(i, &[(p::ROOM, 0.0), (p::EACH, each), (p::PLAYERS, players)]);
    }
    let (lo, hi) = values(i).range();
    let mut n = below(4000);
    let mut last = None;
    while n < 40_000 {
        // Between two samples, for the clock is not whole numbers.
        let at = (n as f64 + 0.25) / RATE;
        let key = lo + below(usize::from(hi - lo) + 1) as u8;
        let cc = [1, 2, 11, 64, 64, 123][below(6)];
        let value = [0, 30, 90, 127][below(4)];
        match below(10) {
            0 | 1 => _ = s.cc(at, cc, value),
            2 => {
                let value = below(16_000) as i16 - 8000;
                s.event(at, NoteEvent::PitchBend { frame: 0, value, channel: 0 });
            }
            3 => _ = s.event(at, finger(last.unwrap_or(key), below(5) as f32)),
            _ => {
                let long = [40, 600, 3000, 9000, 20_000][below(5)] as f64 / RATE;
                let word = ["", "", "", "slap", "keys", "fall", "wah"][below(7)];
                s.marked(at, key, 0.2 + 0.1 * below(8) as f32, long, word);
                if below(3) == 0 {
                    s.event(at, finger(key, 2.0));
                }
                last = Some(key);
            }
        }
        // Together, close, in the next block, or after everybody has rested.
        n += [0, 90, 500, 1500, 4000, 13_000][below(6)];
    }
    (format!("{}, {seed}", i.name), s)
}

/// `SEEDS=5000` plays as many of them.
#[test]
fn whatever_is_played_is_the_same_however_the_blocks_are_cut() {
    let far = |seed: u32, each: f32| {
        let (name, mut s) = anything(seed, each);
        let whole = s.watched(1.2, 512, |_, _| {});
        let block = [64, 37, 7, 1, 1024][seed as usize % 5];
        let cut = s.watched(1.2, block, |_, _| {});
        let two = whole.iter().flatten().zip(cut.iter().flatten());
        let far = two.fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
        (name, each, block, far)
    };
    let seeds = std::env::var("SEEDS").map_or(300, |n| n.parse().unwrap());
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
    // Whoever is made of another may not be done with the last of it when that
    // one puts the instrument down: 80 dB down and less.
    let bad: Vec<_> = all.iter().filter(|a| a.3 > 1e-4).collect();
    assert!(bad.is_empty(), "{} of {seeds}: {bad:#?}", bad.len());
}

#[test]
fn it_is_in_tune_and_as_loud_at_every_rate() {
    for (name, key) in [
        ("Clarinet", 72),
        ("Trumpet", 70),
        ("Flute", 84),
        ("Oboe", 76),
    ] {
        let at = |rate: f64| {
            let x = Song::plain(name, &[])
                .at_rate(rate)
                .note(0.0, key, 0.8, 1.2)
                .heard(1.2);
            let part = &x[(0.5 * rate) as usize..];
            let f = hertz(key.into());
            (cents(pitch(part, rate, f), f), db(rms(part)))
        };
        let (_, usual) = at(48_000.0);
        for rate in [22_050.0, 44_100.0, 88_200.0, 96_000.0, 192_000.0] {
            let (off, loud) = at(rate);
            assert!(off.abs() < 3.0, "{name} at {rate}: {off:.1} cents");
            assert!(
                (loud - usual).abs() < 2.0,
                "{name} at {rate}: {loud:.1}, {usual:.1}"
            );
        }
    }
}

#[test]
fn everything_stops_when_it_is_told_to() {
    for name in ["Tuba", "Wind Band", "Glass Flute"] {
        let mut s = Song::of(named(name), &[(p::ROOM, 0.0)]);
        s.chord(0.0, &[50, 57, 62], 0.9, 30.0).cc(1.0, 123, 0);
        assert_eq!(at(&mut s, 1.2), [], "{name}");
        s.s.all_notes_off();
        // And begins again as if nothing had been.
        let mut l = [0.0f32; 512];
        let mut r = [0.0f32; 512];
        let on = NoteEvent::On {
            frame: 0,
            pitch: 60,
            velocity: 0.8,
            channel: 0,
        };
        let mut heard = 0.0f32;
        for block in 0..80 {
            let notes: &[NoteEvent] = if block == 0 { &[on] } else { &[] };
            s.s.process(&mut l, &mut r, notes);
            heard = heard.max(peak(&l));
        }
        assert!(heard > 0.005, "{name}: {heard}");
    }
}
