//! Several of them: who has which note, and that they are several.

use super::measure::*;
use super::play::*;
use crate::winds::params::param as p;
use crate::winds::{seats, WindPlayer};
use applause_plugin::Plugin;

fn playing(name: &str, keys: &[u8]) -> Vec<(usize, f32)> {
    let mut s = Song::of(named(name), &[]);
    s.chord(0.0, keys, 0.7, 1.0);
    let mut then = Vec::new();
    s.watched(0.8, 64, |_, s| then = s.playing());
    then.iter().map(|p| (p.0, p.1)).collect()
}

#[test]
fn a_quintet_is_five_people_and_a_chord_is_divided_from_the_top() {
    // Flute, oboe, clarinet, horn, bassoon.
    let all = playing("Woodwind Quintet", &[46, 58, 65, 70, 77]);
    let has = |who: usize| all.iter().find(|p| p.0 == who).map(|p| p.1);
    assert_eq!(all.len(), 5, "{all:?}");
    assert_eq!(has(0), Some(77.0), "the flute has the top: {all:?}");
    assert_eq!(has(4), Some(46.0), "the bassoon has the bottom: {all:?}");
}

#[test]
fn everybody_plays_when_there_is_one_note() {
    let all = playing("French Horns, Four", &[60]);
    assert_eq!(all.len(), 4);
    assert!(all.iter().all(|p| p.1 == 60.0));
}

#[test]
fn nobody_plays_what_is_not_on_their_instrument() {
    for name in [
        "Orchestral Woodwinds",
        "Orchestral Brass",
        "Wind Band",
        "Brass Band",
    ] {
        let v = values(named(name));
        let kind = &crate::winds::parts::KINDS_ARE[v.get(p::KIND) as usize];
        let count = v.get(p::PLAYERS) as usize;
        for chord in [vec![36, 48, 55, 64, 72, 79], vec![41], vec![74, 77]] {
            for (who, key) in playing(name, &chord) {
                let (at, ..) = kind.place(who % count, count);
                let part = &kind.parts[at];
                let (lo, hi) = part.home;
                // Whoever there is nobody better than may have to.
                assert!(
                    key >= lo - 12.0 && key <= hi + 12.0,
                    "{name}: {} plays {key}",
                    part.name
                );
            }
        }
    }
}

#[test]
fn a_section_is_wide_and_one_instrument_is_in_the_middle() {
    let sides = |name: &str| {
        let [l, r] = Song::of(named(name), &[]).note(0.0, 67, 0.7, 1.0).play(1.0);
        let far: Vec<f32> = l.iter().zip(&r).map(|(a, b)| a - b).collect();
        rms(&far) / rms(&l)
    };
    assert!(sides("Trumpet") < 1e-4, "{}", sides("Trumpet"));
    assert!(
        sides("Trumpets, Three") > 0.1,
        "{}",
        sides("Trumpets, Three")
    );
}

#[test]
fn a_section_is_as_loud_as_one_and_not_as_many() {
    // Two that are nearly in tune are now louder and now softer, so this is
    // over several notes.
    let loud = |players: f32| {
        let sets = [(p::PLAYERS, players), (p::ROOM, 0.0)];
        let mut s = Song::of(named("Trumpet"), &sets);
        for (n, key) in [67, 62, 71, 65, 69, 60].into_iter().enumerate() {
            s.note(0.5 * n as f64, key, 0.7, 0.45);
        }
        db(rms(&s.play(3.0).concat()))
    };
    let one = loud(1.0);
    for n in [2.0, 5.0, 16.0] {
        assert!((loud(n) - one).abs() < 3.0, "{n}: {} and {one}", loud(n));
    }
}

#[test]
fn there_is_a_seat_for_everybody_who_is_heard() {
    for (name, each, want) in [
        ("Trumpet", 1.0, 1),
        ("Woodwind Quintet", 1.0, 5),
        ("Brass Quintet", 2.0, 10),
        ("Wind Band", 1.0, 16),
    ] {
        let mut v = values(named(name));
        v.set(p::EACH, each);
        let all = seats(&v);
        assert_eq!(all.len(), want, "{name}");
        assert!(all.iter().all(|s| s.across.abs() <= 1.0 && s.back >= 0.0));
        assert_eq!(all.iter().filter(|s| !s.made).count(), want / each as usize);
    }
}

#[test]
fn more_is_made_of_each_without_another_note() {
    let one = Song::of(named("Trumpets, Three"), &[])
        .note(0.0, 67, 0.7, 1.0)
        .heard(1.0);
    let two = Song::of(named("Trumpets, Three"), &[(p::EACH, 3.0)])
        .note(0.0, 67, 0.7, 1.0)
        .heard(1.0);
    assert!(one != two);
    let (a, b) = (db(rms(&one)), db(rms(&two)));
    assert!((a - b).abs() < 3.5, "{a:.1} and {b:.1}");
}

#[test]
fn whoever_is_made_of_another_has_forgotten_it_when_there_are_more_again() {
    let first = |before: bool| {
        let mut s = WindPlayer::new();
        s.load(&named("Trumpet").params());
        s.set_param(p::EACH, 3.0);
        s.prepare(48_000.0, 256);
        let (mut l, mut r) = ([0.0f32; 256], [0.0f32; 256]);
        let on = |pitch| applause_plugin::NoteEvent::On {
            frame: 0,
            pitch,
            velocity: 0.8,
            channel: 0,
        };
        if before {
            s.process(&mut l, &mut r, &[on(72)]);
            for n in 0..400 {
                // One of them alone, in the middle of it.
                if n == 60 {
                    s.set_param(p::EACH, 1.0);
                }
                s.process(&mut l, &mut r, &[]);
            }
            s.set_param(p::EACH, 3.0);
        }
        s.process(&mut l, &mut r, &[on(60)]);
        rms(&l)
    };
    let (fresh, again) = (first(false), first(true));
    assert!(again < 2.0 * fresh + 1e-6, "{fresh} and {again}");
}

#[test]
fn anything_can_be_turned_while_it_plays() {
    let mut s = WindPlayer::new();
    s.load(&named("Orchestral Brass").params());
    s.prepare(48_000.0, 256);
    let (mut l, mut r) = ([0.0f32; 256], [0.0f32; 256]);
    let on = |pitch| applause_plugin::NoteEvent::On {
        frame: 0,
        pitch,
        velocity: 0.8,
        channel: 0,
    };
    for (n, info) in s.params().iter().enumerate() {
        for at in [0.0, 1.0, 0.4] {
            s.set_param(info.id, info.at(at));
            s.process(&mut l, &mut r, &[on(40 + (n % 40) as u8)]);
            s.process(&mut l, &mut r, &[]);
            let most = peak(&l).max(peak(&r));
            assert!(most.is_finite() && most < 60.0, "{}: {most}", info.name);
        }
    }
}
