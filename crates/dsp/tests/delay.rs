//! **The delay, measured**: where every echo falls, what wears it down, and
//! that nothing it does is heard to happen.

mod measure;

use applause_dsp_shared as _;

use applause_dsp::effects::delay::{taps, Pattern, Settings, DIVISIONS, WIDTH};
use applause_dsp::Delay as D;
use applause_plugin::{BuiltinId, Plugin, SongPosition};
use measure::*;

/// Only the echoes.
const WET: (u32, f32) = (D::MIX, 1.0);

fn delay(settings: &[(u32, f32)]) -> Box<dyn Plugin> {
    ready(BuiltinId::Delay, &[&[WET], settings].concat())
}

/// A click on both sides, and what comes back of it.
fn click(p: &mut dyn Plugin, seconds: f32) -> [Vec<f32>; 2] {
    let n = (seconds * RATE) as usize;
    let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
    (l[0], r[0]) = (1.0, 1.0);
    play(p, &mut l, &mut r);
    [l, r]
}

fn song(tempo: f64) -> SongPosition {
    SongPosition {
        frame: 0,
        playing: true,
        recording: false,
        sample: 0,
        beat: 0.0,
        tempo,
        meter: (4, 4),
        bar: 0,
        bar_start: 0.0,
        looping: None,
    }
}

#[test]
fn the_echoes_fall_where_they_are_drawn() {
    for (k, pattern) in Pattern::ALL.into_iter().enumerate() {
        for (right, width) in [(0.1, 1.0), (0.17, 1.0), (0.1, 0.4), (0.13, 1.7)] {
            let mut p = delay(&[
                (D::TIME, 0.1),
                (D::APART, 1.0),
                (D::TIME_R, right),
                (D::FEEDBACK, 0.6),
                (D::PATTERN, k as f32),
                (D::WIDTH, width),
            ]);
            let heard = click(&mut *p, 1.0);
            let set = Settings {
                pattern,
                feedback: 0.6,
                width,
                morph: 0.0,
            };
            let drawn = taps(&set, [0.1, right], 0.02, 8);
            assert!(drawn.len() >= 5, "{drawn:?}");
            for tap in drawn.iter().filter(|t| t.at < 0.98) {
                let at = (tap.at * RATE).round() as usize;
                for (side, want) in heard.iter().zip(tap.sides) {
                    let got = side[at - 3..at + 4].iter().sum::<f32>();
                    assert!(
                        (got - want).abs() < 2e-3,
                        "{pattern:?}, right {right}, width {width}: {tap:?} and {got}"
                    );
                }
            }
        }
    }
}

#[test]
fn ping_pong_goes_from_side_to_side() {
    let mut p = delay(&[(D::TIME, 0.1), (D::FEEDBACK, 0.5), (D::PATTERN, 1.0)]);
    let [l, r] = click(&mut *p, 0.5);
    let near = |x: &[f32], at: f32| {
        let at = (at * RATE) as usize;
        peak(&x[at - 20..at + 20])
    };
    assert!(near(&l, 0.1) > 0.99 && near(&r, 0.1) < 1e-6);
    assert!(near(&r, 0.2) > 0.49 && near(&l, 0.2) < 1e-6);
    assert!(near(&l, 0.3) > 0.24 && near(&r, 0.3) < 1e-6);
}

#[test]
fn it_keeps_time_with_the_song() {
    for tempo in [60.0, 97.0, 174.0] {
        for (k, (name, beats)) in DIVISIONS.into_iter().enumerate() {
            let mut p = delay(&[(D::SYNC, 1.0), (D::DIVISION, k as f32), (D::FEEDBACK, 0.0)]);
            assert!(p.follows_song());
            p.set_song(&[song(tempo)]);
            let [l, _] = click(&mut *p, 6.5);
            let at = l.iter().position(|x| x.abs() > 0.5).expect("an echo");
            let mut want = beats * 60.0 / tempo;
            while want > 6.0 {
                want /= 2.0;
            }
            let got = at as f64 / f64::from(RATE);
            assert!(
                (got - want).abs() < 2.0 / f64::from(RATE),
                "{name} at {tempo}: {got}"
            );
        }
    }
}

#[test]
fn every_echo_is_duller_than_the_one_before() {
    let mut p = delay(&[
        (D::TIME, 0.2),
        (D::FEEDBACK, 0.95),
        (D::LOW_CUT, 300.0),
        (D::HIGH_CUT, 3_000.0),
    ]);
    let [l, _] = click(&mut *p, 1.1);
    let echo = |k: usize, hz: f32| {
        let from = k * (0.2 * RATE) as usize - 100;
        db(at(&l[from..from + 9_000], hz))
    };
    for hz in [60.0, 12_000.0] {
        let falls = [1, 2, 3].map(|k| echo(k, hz) - echo(k + 1, hz));
        assert!(falls.iter().all(|f| *f > 6.0), "at {hz}: {falls:?}");
    }
    let middle = echo(1, 1_000.0) - echo(4, 1_000.0);
    assert!(middle < 5.0, "and the middle stays: {middle}");
}

#[test]
fn driven_it_is_warm_and_folds_nothing_back() {
    // A tone whose overtones do not fit under the top: what is not a multiple
    // of it came back down.
    let mut p = delay(&[(D::TIME, 0.05), (D::FEEDBACK, 0.0), (D::DRIVE, 1.0)]);
    let mut l = tone(5_000.0, 0.5, 48_000);
    let mut r = l.clone();
    play(&mut *p, &mut l, &mut r);
    let x = &l[24_000..];
    let body = db(at(x, 5_000.0));
    assert!(db(at(x, 15_000.0)) > body - 50.0, "it does nothing");
    // The fifth overtone folds to 23 kHz and the seventh to 13.
    let folded = db(at(x, 13_000.0)) - body;
    assert!(folded < -50.0, "{folded}");
}

#[test]
fn frozen_it_goes_round_for_ever_and_lets_nothing_in() {
    let mut p = delay(&[
        (D::TIME, 0.1),
        (D::FEEDBACK, 0.3),
        (D::HIGH_CUT, 1_000.0),
        (D::DRIVE, 0.5),
    ]);
    let mut l = tone(440.0, 0.4, 48_000);
    let mut r = l.clone();
    play(&mut *p, &mut l, &mut r);
    p.set_param(D::FREEZE, 1.0);
    let run = |p: &mut dyn Plugin, x: f32| {
        let mut l = noise(48_000, x);
        let mut r = l.clone();
        play(p, &mut l, &mut r);
        rms(&l[24_000..])
    };
    let first = run(&mut *p, 0.3);
    let later = (0..20).map(|_| run(&mut *p, 0.3)).last().unwrap();
    assert!(first > 0.05, "{first}");
    assert!(
        (db(later) - db(first)).abs() < 0.01,
        "{first} became {later}"
    );
    p.set_param(D::FREEZE, 0.0);
    run(&mut *p, 0.0);
    assert!(run(&mut *p, 0.0) < 1e-3, "let go, it dies away");
}

#[test]
fn the_echoes_get_out_of_the_way() {
    let level = |duck: f32| {
        let mut p = delay(&[(D::TIME, 0.1), (D::DUCK, duck), (D::FEEDBACK, 0.9)]);
        let mut l = tone(300.0, 0.5, 96_000);
        l[48_000..].fill(0.0);
        let mut r = l.clone();
        play(&mut *p, &mut l, &mut r);
        (rms(&l[24_000..48_000]), rms(&l[72_000..]))
    };
    let (free, rest) = level(0.0);
    let (ducked, tail) = level(20.0);
    let down = db(ducked) - db(free);
    assert!((down + 20.0).abs() < 0.5, "{down}");
    assert!((db(tail) - db(rest)).abs() < 1.0, "and come back after");
}

#[test]
fn swaying_moves_the_pitch_a_little_and_the_sides_apart() {
    let mut p = delay(&[
        (D::TIME, 0.1),
        (D::FEEDBACK, 0.0),
        (D::SWAY, 1.0),
        (D::SWAY_RATE, 2.0),
    ]);
    let mut l = tone(1_000.0, 0.5, 96_000);
    let mut r = l.clone();
    play(&mut *p, &mut l, &mut r);
    let one = db(at(&l[48_000..], 1_000.0)) - db(0.5);
    assert!(one < -3.0, "all of it is still at one pitch: {one}");
    let apart: Vec<f32> = l.iter().zip(&r).map(|(l, r)| l - r).collect();
    assert!(rms(&apart[48_000..]) > 0.1);
}

#[test]
fn nothing_that_is_turned_clicks() {
    let still = {
        let mut p = delay(&[(D::TIME, 0.1), (D::FEEDBACK, 0.5)]);
        let mut l = tone(200.0, 0.3, 96_000);
        let mut r = l.clone();
        play(&mut *p, &mut l, &mut r);
        bend(&l[48_000..])
    };
    for (id, v) in [
        (D::TIME, 0.2137),
        (D::FEEDBACK, 0.9),
        (D::MIX, 0.3),
        (D::SYNC, 1.0),
        (D::PATTERN, 1.0),
        (D::PATTERN, 2.0),
        (D::LOW_CUT, 600.0),
        (D::HIGH_CUT, 500.0),
        (D::DRIVE, 1.0),
        (D::SWAY, 1.0),
        (D::WIDTH, 0.0),
        (D::DUCK, 20.0),
        (D::FREEZE, 1.0),
        (D::MORPH, 0.2),
        (D::MORPH, 1.0),
    ] {
        let mut p = delay(&[(D::TIME, 0.1), (D::FEEDBACK, 0.5)]);
        let mut l = tone(200.0, 0.3, 96_000);
        let mut r = l.clone();
        play(&mut *p, &mut l[..48_128], &mut r[..48_128]);
        p.turn(id, v);
        play(&mut *p, &mut l[48_128..], &mut r[48_128..]);
        let now = bend(&l[40_000..]);
        assert!(
            now < still * 3.0 + 1.5e-3,
            "{id} to {v}: {now} after {still}"
        );
    }
}

/// How loud a click comes back in all, when the middle of its first echo does,
/// and how long it takes to be 60 dB down.
fn dies_away(p: &mut dyn Plugin, time: f32) -> (f32, f32, f32) {
    let [l, r] = click(p, 8.0);
    let power: Vec<f64> = l
        .iter()
        .zip(&r)
        .map(|(l, r)| f64::from(l * l + r * r))
        .collect();
    let mut left = 0.0;
    let mut fall: Vec<f64> = power
        .iter()
        .rev()
        .map(|x| {
            left += x;
            left
        })
        .collect();
    fall.reverse();
    let down = |db: f64| {
        let to = fall[0] * 10f64.powf(-db / 10.0);
        fall.iter().position(|x| *x < to).unwrap_or(fall.len()) as f32 / RATE
    };
    // Up to half way to the second echo.
    let first = &power[..(time * 1.5 * RATE) as usize];
    let sum: f64 = first.iter().sum();
    let middle = first
        .iter()
        .enumerate()
        .map(|(k, x)| k as f64 * x)
        .sum::<f64>()
        / sum;
    let all = 10.0 * fall[0].log10() as f32;
    (
        all,
        middle as f32 / RATE,
        (down(45.0) - down(10.0)) / 35.0 * 60.0,
    )
}

#[test]
fn on_the_way_to_a_reverb_it_lasts_as_long_and_is_as_loud() {
    for (time, feedback) in [(0.12, 0.6), (0.3, 0.7), (0.4, 0.5)] {
        let want = -3.0 * time / f32::log10(feedback);
        let of = |morph: f32| {
            let set = [(D::TIME, time), (D::FEEDBACK, feedback), (D::MORPH, morph)];
            dies_away(&mut *delay(&set), time)
        };
        let (loud, ..) = of(0.0);
        for morph in [0.1, 0.25, 0.4, 0.6, 0.8, 1.0] {
            let (all, middle, long) = of(morph);
            let is =
                format!("{time} s, {feedback}, {morph}: {all} dB of {loud}, {long} s of {want}");
            println!("{is}, the first at {middle}");
            assert!((all - loud).abs() < 1.5, "{is}");
            assert!((long / want - 1.0).abs() < 0.25, "{is}");
            if morph <= 0.3 {
                assert!((middle - time).abs() < 0.01, "{is}: the first at {middle}");
            }
        }
    }
}

#[test]
fn all_the_way_there_no_echo_is_left() {
    // The loudest moment against its surroundings, from the third echo on.
    let sticks_out = |morph: f32| {
        let mut p = delay(&[(D::TIME, 0.3), (D::FEEDBACK, 0.7), (D::MORPH, morph)]);
        let [l, _] = click(&mut *p, 3.0);
        let step = (0.02 * RATE) as usize;
        let levels: Vec<f32> = l[(0.75 * RATE) as usize..]
            .chunks(step)
            .map(|x| db(rms(x)))
            .collect();
        // Thirty of them, two echoes, with how it goes down taken out.
        let falls = db(0.7) * 0.02 / 0.3;
        let flat: Vec<f32> = (0..90)
            .map(|k| levels[k].max(-120.0) - falls * k as f32)
            .collect();
        let mean = flat.iter().sum::<f32>() / 90.0;
        flat.iter().fold(0.0, |m: f32, x| m.max(x - mean))
    };
    let (echoes, reverb) = (sticks_out(0.0), sticks_out(1.0));
    println!("{echoes} and {reverb} dB");
    assert!(echoes > 20.0 && reverb < 4.0, "{echoes} and {reverb} dB");
}

#[test]
fn a_tail_is_held_too() {
    for morph in [0.5, 1.0] {
        let mut p = delay(&[(D::TIME, 0.1), (D::FEEDBACK, 0.8), (D::MORPH, morph)]);
        // Not a tone, whose echoes add up now one way and now another.
        let mut l = noise(48_000, 0.4);
        let mut r = l.clone();
        play(&mut *p, &mut l, &mut r);
        p.set_param(D::FREEZE, 1.0);
        let mut run = |x: f32| {
            let mut l = noise(48_000, x);
            let mut r = l.clone();
            play(&mut *p, &mut l, &mut r);
            rms(&l[4_800..])
        };
        let first = run(0.3);
        let later = (0..10).map(|_| run(0.3)).last().unwrap();
        assert!(first > 0.05, "{morph}: {first}");
        assert!(
            (db(later) - db(first)).abs() < 1.0,
            "{morph}: {first} became {later}"
        );
    }
}

#[test]
fn there_and_back_again_it_is_a_delay_and_never_clicks() {
    for sway in [0.0, 0.6] {
        let of = |morphs: bool| {
            let set = [(D::TIME, 0.15), (D::FEEDBACK, 0.4), (D::SWAY, sway)];
            let mut p = delay(&set);
            let mut l = tone(200.0, 0.3, 480_000);
            let mut r = l.clone();
            for (k, (l, r)) in l.chunks_mut(256).zip(r.chunks_mut(256)).enumerate() {
                // Up for a second and a half, and down again.
                let t = k as f32 * 256.0 / RATE;
                let to = ((t - 1.0) / 1.5).min((4.0 - t) / 1.5).clamp(0.0, 1.0);
                if morphs {
                    p.turn(D::MORPH, to);
                }
                p.process(l, r, &[]);
            }
            [l, r]
        };
        let (still, moved) = (of(false), of(true));
        let (was, is) = (bend(&still[0][24_000..]), bend(&moved[0][24_000..]));
        assert!(is < was * 3.0 + 1.5e-3, "sway {sway}: {is} after {was}");
        let off = still[0].iter().zip(&moved[0]).map(|(a, b)| a - b);
        let off: Vec<f32> = off.skip(432_000).collect();
        // Swaying, the smearing stays in and is a little behind with it.
        let least = if sway > 0.0 { 0.3 } else { 1e-3 };
        assert!(rms(&off) < least, "sway {sway}: {}", rms(&off));
    }
}

#[test]
fn whoever_watches_is_told_the_times_there_are() {
    let mut p = delay(&[(D::SYNC, 1.0), (D::DIVISION, 8.0)]);
    let watch = p.watch().expect("it can be watched");
    watch.look(true, 0);
    p.set_song(&[song(100.0)]);
    let mut seen = watch.written();
    let mut l = tone(300.0, 0.5, 96_000);
    let mut r = l.clone();
    play(&mut *p, &mut l, &mut r);
    let mut last = Vec::new();
    watch.read(&mut seen, |r| last = r.to_vec());
    assert_eq!(last.len(), WIDTH);
    assert!((last[0] - 0.6).abs() < 1e-3, "{last:?}");
    assert!(last[3] > 0.45, "{last:?}");
}

/// `CARGO_PROFILE_TEST_OPT_LEVEL=3 cargo test -p applause-dsp --test delay --
/// --nocapture cost`.
#[test]
fn what_it_costs() {
    let x = noise(48_000, 0.5);
    let cuts = [(D::LOW_CUT, 100.0), (D::HIGH_CUT, 6_000.0)];
    let all = [
        &cuts[..],
        &[
            (D::DRIVE, 0.3),
            (D::SWAY, 0.4),
            (D::DUCK, 6.0),
            (D::WIDTH, 1.3),
        ],
    ]
    .concat();
    for (what, set) in [
        ("as it comes", vec![]),
        ("ping-pong", vec![(D::PATTERN, 1.0)]),
        ("its ends cut", cuts.to_vec()),
        ("half way to a reverb", vec![(D::MORPH, 0.5)]),
        ("a reverb", vec![(D::MORPH, 1.0)]),
        ("everything", all),
    ] {
        let mut p = delay(&set);
        let ns = cost(&mut *p, &x);
        println!("cost: delay, {what}: {ns:.1} ns a sample");
        assert!(ns < 4_000.0, "{what}: {ns} ns a sample");
    }
}
