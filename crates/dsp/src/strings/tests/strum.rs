//! **A chord is held and a hand plays it**: what comes out of the strings
//! when the keys only say which chord.

use applause_plugin::{NoteEvent, Plugin};

use super::measure::{peak, rms};
use super::play::{named, Song};
use crate::strings::params::param as p;
use crate::strings::strum::PATTERNS;
use crate::strings::StringPlayer;

const C: [u8; 3] = [60, 64, 67];

/// The strings that sound, by the note each is at, lowest string first.
fn sounding(s: &StringPlayer) -> Vec<(usize, i32)> {
    let all = s.all_there_is().into_iter().filter(|x| x.0 < 12);
    all.map(|(i, pitch, _)| (i, pitch.round() as i32)).collect()
}

#[test]
fn three_keys_are_five_strings_of_a_guitar_one_after_another() {
    let mut song = Song::of(named("Steel Guitar"), &[(p::HAND, 1.0), (p::HUMAN, 0.0)]);
    song.chord(0.05, &C, 0.8, 1.0);
    let mut seen = Vec::new();
    let mut late = Vec::new();
    let heard = song.watched(2.5, 64, |n, s| {
        let t = n as f64 / 48_000.0;
        if seen.len() < sounding(s).len() && t < 0.5 {
            seen.push((t, sounding(s)));
        }
        if t > 2.3 {
            late = s.left_on(1e-4);
        }
    });
    // x32010, the lowest string first.
    let last = &seen.last().unwrap().1;
    assert_eq!(*last, [(1, 48), (2, 52), (3, 55), (4, 60), (5, 64)], "{seen:?}");
    assert_eq!(seen.len(), 5, "{seen:?}");
    let over = seen[4].0 - seen[0].0;
    assert!((0.01..0.08).contains(&over), "{over}");
    assert!(late.is_empty(), "{late:?}");
    let [l, _] = heard;
    assert!(peak(&l[..48_000]) > 0.02);
    assert!(peak(&l[110_000..]) < 2e-3, "{}", peak(&l[110_000..]));
}

#[test]
fn a_chord_that_is_only_tapped_is_strummed_and_let_go() {
    for mode in [1.0, 2.0] {
        let mut s = StringPlayer::new();
        s.load(&[(p::HAND, mode)]);
        s.prepare(48_000.0, 256);
        let on = |pitch| NoteEvent::On {
            frame: 0,
            pitch,
            velocity: 0.8,
            channel: 0,
        };
        let off = |pitch| NoteEvent::Off { frame: 0, pitch, channel: 0 };
        let (mut l, mut r) = ([0.0f32; 256], [0.0f32; 256]);
        s.process(&mut l, &mut r, &[on(60), on(64), on(67), off(60), off(64), off(67)]);
        let mut loudest = peak(&l);
        for _ in 0..400 {
            s.process(&mut l, &mut r, &[]);
            loudest = loudest.max(peak(&l));
        }
        assert!(loudest > 1e-3, "{mode}: it was played, {loudest}");
        assert!(peak(&l) < 1e-4, "{mode}: and is over, {}", peak(&l));
        assert!(s.left_on(1e-4).is_empty(), "{:?}", s.left_on(1e-4));
    }
}

#[test]
fn every_pattern_sounds_on_every_neck_it_is_for_and_ends_with_the_chord() {
    let necks = ["Steel Guitar", "Nylon Guitar", "Ukulele", "Mandolin", "Bluegrass Banjo", "Bouzouki", "Electric, Both", "Twelve-String"];
    for (n, pattern) in PATTERNS.iter().enumerate() {
        let name = necks[n % necks.len()];
        let sets = [(p::HAND, 2.0), (p::HAND_PATTERN, n as f32)];
        let mut song = Song::of(named(name), &sets);
        song.chord(0.0, &C, 0.8, 2.0);
        song.chord(2.0, &[57, 60, 64], 0.6, 1.0);
        let mut late = Vec::new();
        let heard = song.watched(5.0, 256, |n, s| {
            if n > 230_000 {
                late = s.left_on(1e-4);
            }
        });
        let [l, r] = heard;
        assert!(l.iter().chain(&r).all(|x| x.is_finite()), "{}", pattern.name);
        assert!(rms(&l[..96_000]) > 1e-3, "{} on {name}: {}", pattern.name, rms(&l[..96_000]));
        assert!(late.is_empty(), "{} on {name}: {late:?}", pattern.name);
        assert!(peak(&l[230_000..]) < 2e-3, "{} on {name}: {}", pattern.name, peak(&l[230_000..]));
    }
}

#[test]
fn a_dead_stroke_is_a_knock_and_a_palm_is_shorter_than_an_open_chord() {
    // Keys of its own: C5 is down, C#5 down with the hand on the strings.
    let level = |key: u8| {
        let mut song = Song::of(named("Steel Guitar"), &[(p::HAND, 3.0), (p::HUMAN, 0.0)]);
        song.chord(0.0, &[48, 52, 55], 0.8, 2.0);
        song.note(0.1, key, 0.8, 0.1);
        let x = song.heard(1.5);
        (rms(&x[4_800..9_600]), rms(&x[33_600..48_000]))
    };
    let (open, rings) = level(72);
    let (dead, gone) = level(73);
    assert!(dead > 0.1 * open, "a knock is heard: {dead} {open}");
    assert!(gone < 0.03 * rings, "and nothing rings after it: {gone} {rings}");
}

#[test]
fn the_hand_is_the_same_in_blocks_of_any_size() {
    let play = |block: usize| {
        let sets = [(p::HAND, 2.0), (p::HAND_PATTERN, 3.0), (p::HAND_SWING, 40.0)];
        let mut song = Song::of(named("Steel Guitar"), &sets);
        // (On the strings' own step: between two of them a note is as near as
        // a block lets it be, with a hand or without.)
        song.chord(0.02, &C, 0.8, 1.18);
        song.chord(1.2, &[55, 59, 62], 0.7, 0.8);
        song.watched(2.5, block, |_, _| {})
    };
    let a = play(256);
    for block in [1, 61, 4096] {
        let b = play(block);
        // Not to the bit: the strings move on in steps of their own, and a
        // stroke between two of them is taken up at the next.
        let apart: Vec<f32> = a[0].iter().zip(&b[0]).map(|(x, y)| x - y).collect();
        let off = rms(&apart) / rms(&a[0]);
        assert!(off < 0.05, "blocks of {block}: {off}");
    }
}

#[test]
fn nothing_goes_wrong_with_the_hand_s_settings_at_their_ends() {
    use crate::strings::params::span;
    let ids = [p::HAND, p::HAND_PATTERN, p::HAND_SPEED, p::HAND_SWING, p::HAND_VOICE, p::HAND_FRET,
        p::HAND_ACCENT, p::HAND_QUICK, p::HAND_KEYS, p::HAND_UP, p::STRUM, p::FRETS, p::CAPO, p::HUMAN];
    for rate in [44_100.0, 48_000.0, 96_000.0] {
        for (n, block) in [1usize, 7, 64, 4096].into_iter().enumerate() {
            for end in 0..4 {
                let mut s = StringPlayer::new();
                let mut sets = vec![(p::HAND, 2.0)];
                for (k, id) in ids.iter().enumerate() {
                    let (lo, hi) = span(*id).unwrap();
                    let which = (end >> (k % 2)) & 1 == 1;
                    sets.push((*id, if which { hi } else { lo }));
                }
                sets.push((p::HAND, 1.0 + ((n + end) % 3) as f32));
                s.load(&sets);
                s.prepare(rate, block);
                let (mut l, mut r) = (vec![0.0f32; block], vec![0.0f32; block]);
                let on = |pitch| NoteEvent::On { frame: 0, pitch, velocity: 1.0, channel: 0 };
                let mut events = vec![on(0), on(40), on(64), on(127), on(72), on(73), on(86)];
                let blocks = (0.4 * rate as f64 / block as f64) as usize + 2;
                for b in 0..blocks.min(3000) {
                    s.process(&mut l, &mut r, &events);
                    events.clear();
                    if b == 2 {
                        events.push(on(82));
                    }
                    assert!(l.iter().chain(&r).all(|x| x.is_finite()));
                }
            }
        }
    }
}
