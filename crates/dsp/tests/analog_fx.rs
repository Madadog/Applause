//! **The analog effects against what is known of their machines**: delay
//! times, how far and how fast they move, where a phaser's notches are, how
//! long a reverb lasts, what a ring and a shifter leave, and that nothing
//! runs away whatever the knobs say.

mod analog;

use applause_dsp_shared as _;

use analog::*;
use applause_dsp::analog::fx::{Effect, MODELS};
use applause_dsp::analog::Quality;

/// Clicks every `every` samples into a slot set all wet: how late the
/// loudest answer to each was, in ms, and when (s).
fn click_delays(e: &mut Effect, secs: f32, every: usize, window: usize) -> Vec<(f64, f64)> {
    let n = (secs * RATE) as usize;
    let mut x = silence(n);
    for k in (0..n).step_by(every) {
        x[k] = 0.5;
    }
    let (l, _) = play(e, &x);
    (0..n - window)
        .step_by(every)
        .skip(4)
        .map(|k| {
            let at = loudest(&l[k + 8..k + window]) + 8;
            (
                k as f64 / f64::from(RATE),
                at as f64 * 1000.0 / f64::from(RATE),
            )
        })
        .collect()
}

/// The shortest and longest of the delays, and how often they go round,
/// from where they cross their middle going up.
fn swing(d: &[(f64, f64)]) -> (f64, f64, f64) {
    let lo = d.iter().map(|v| v.1).fold(f64::MAX, f64::min);
    let hi = d.iter().map(|v| v.1).fold(f64::MIN, f64::max);
    let mid = 0.5 * (lo + hi);
    let ups: Vec<f64> = d
        .windows(2)
        .filter(|w| w[0].1 < mid && w[1].1 >= mid)
        .map(|w| w[1].0)
        .collect();
    let hz = if ups.len() >= 2 {
        (ups.len() - 1) as f64 / (ups[ups.len() - 1] - ups[0])
    } else {
        0.0
    };
    (lo, hi, hz)
}

#[test]
fn the_juno_chorus_sweeps_as_measured_on_the_machine() {
    // I 0.513 Hz and II 0.863 Hz, 1.66 to 5.35 ms, triangle; I+II 9.75 Hz, 3.3 to 3.7.
    for q in QUALITIES {
        for (mode, hz, lo, hi) in [(0.0, 0.513, 1.66, 5.35), (1.0, 0.863, 1.66, 5.35)] {
            let mut e = fx(
                "Juno Chorus",
                q,
                RATE,
                &[("Mode", mode), ("Mix", 100.0), ("Hiss", 0.0)],
            );
            let d = click_delays(&mut e, 6.0, 480, 400);
            let (got_lo, got_hi, got_hz) = swing(&d);
            assert!(
                (got_lo - lo).abs() < 0.2,
                "{q:?} {mode}: shortest {got_lo:.2} ms"
            );
            assert!(
                (got_hi - hi).abs() < 0.2,
                "{q:?} {mode}: longest {got_hi:.2} ms"
            );
            assert!(
                (got_hz - hz).abs() < 0.06 * hz,
                "{q:?} {mode}: {got_hz:.3} Hz"
            );
        }
        let mut e = fx(
            "Juno Chorus",
            q,
            RATE,
            &[("Mode", 2.0), ("Mix", 100.0), ("Hiss", 0.0)],
        );
        let d = click_delays(&mut e, 1.0, 240, 220);
        let (lo, hi, hz) = swing(&d);
        assert!(
            lo > 3.1 && hi < 3.9 && hi - lo > 0.25,
            "{q:?} I+II: {lo:.2} to {hi:.2}"
        );
        assert!((hz - 9.75).abs() < 1.0, "{q:?} I+II: {hz:.2} Hz");
    }
}

#[test]
fn the_dimension_widens_more_with_each_button() {
    let mut last = 0.0;
    for mode in 0..4 {
        let mut e = fx(
            "Dimension",
            Quality::Good,
            RATE,
            &[("Mode", mode as f32), ("Mix", 100.0), ("Hiss", 0.0)],
        );
        let d = click_delays(&mut e, 4.5, 960, 480);
        let (lo, hi, _) = swing(&d);
        let wide = hi - lo;
        assert!(wide > last, "button {}: {wide:.2} ms", mode + 1);
        assert!(
            lo > 2.5 && hi < 4.5,
            "button {}: {lo:.2} to {hi:.2}",
            mode + 1
        );
        last = wide;
    }
}

#[test]
fn a_bucket_brigade_echo_is_as_late_as_its_knob_says_and_darker_the_longer() {
    for q in QUALITIES {
        for ms in [40.0f32, 100.0, 250.0] {
            let mut e = fx(
                "BBD Delay",
                q,
                RATE,
                &[
                    ("Time", ms),
                    ("Repeat", 0.0),
                    ("Mix", 100.0),
                    ("Hiss", 0.0),
                    ("Spread", 0.0),
                ],
            );
            let mut x = silence((0.4 * RATE) as usize);
            x[100] = 0.5;
            let (l, _) = play(&mut e, &x);
            let got = (loudest(&l) - 100) as f64 * 1000.0 / f64::from(RATE);
            assert!(
                (got - f64::from(ms)).abs() < 0.01 * f64::from(ms) + 0.4,
                "{q:?} {ms} ms: {got:.2}"
            );
        }
    }
    // A tone at 3.5 kHz against one at 500 Hz: Good follows the clock down,
    // Best holds each bucket for a whole tick, which takes off the top.
    for q in [Quality::Good, Quality::Best] {
        let top = |ms: f32| {
            let level = |hz: f32| {
                let mut e = fx(
                    "BBD Delay",
                    q,
                    RATE,
                    &[
                        ("Time", ms),
                        ("Repeat", 0.0),
                        ("Mix", 100.0),
                        ("Hiss", 0.0),
                        ("Spread", 0.0),
                    ],
                );
                let (l, _) = play(&mut e, &tone(hz, 0.2, RATE as usize, RATE));
                at(&l[(0.4 * RATE) as usize..], f64::from(hz), RATE)
            };
            db(level(3_500.0) / level(500.0))
        };
        let (short, long) = (top(40.0), top(300.0));
        assert!(
            long < short - 3.0,
            "{q:?}: {short:.1} dB at 40 ms, {long:.1} at 300"
        );
    }
}

#[test]
fn a_slow_clock_folds_at_best_and_not_at_good() {
    // 300 ms on 4096 stages is a clock of 6.83 kHz: 3 kHz comes back at 3.83 too.
    let fold = |q| {
        let mut e = fx(
            "BBD Delay",
            q,
            RATE,
            &[
                ("Time", 300.0),
                ("Repeat", 0.0),
                ("Mix", 100.0),
                ("Hiss", 0.0),
                ("Spread", 0.0),
            ],
        );
        let (l, _) = play(&mut e, &tone(3_000.0, 0.3, RATE as usize, RATE));
        let tail = &l[(0.4 * RATE) as usize..];
        let clock = 4096.0 / (2.0 * 0.3);
        db(at(tail, clock - 3_000.0, RATE) / at(tail, 3_000.0, RATE))
    };
    let (good, best) = (fold(Quality::Good), fold(Quality::Best));
    assert!(best > -25.0, "Best: the fold is {best:.1} dB");
    assert!(good < -60.0, "Good: the fold is {good:.1} dB");
}

#[test]
fn echoes_turned_past_one_howl_and_hold() {
    for (name, knob, v) in [
        ("BBD Delay", "Repeat", 120.0),
        ("Tape Echo", "Intensity", 130.0),
    ] {
        for q in QUALITIES {
            let mut e = fx(name, q, RATE, &[(knob, v), ("Mix", 100.0)]);
            let mut x = noise((0.2 * RATE) as usize, 0.3, 3);
            x.extend(silence((4.0 * RATE) as usize));
            let (l, _) = play(&mut e, &x);
            let last = &l[l.len() - RATE as usize..];
            assert!(
                rms(last) > 0.03,
                "{name} {q:?}: the howl died ({:.4})",
                rms(last)
            );
            assert!(peak(&l) < 3.0, "{name} {q:?}: it ran away ({})", peak(&l));
            assert!(e.tail().is_infinite(), "{name} {q:?}");
        }
    }
}

#[test]
fn each_bucket_brigade_echo_is_what_repeat_says_of_the_last() {
    // The compander squeezes what goes in and opens out what comes out, with
    // detectors that lag: from the second echo on, each is what the knob says
    // of the last to within 1.5 dB (the second falls 1 to 2.5 dB more, as the
    // compander settles).
    for repeat in [30.0, 50.0, 80.0] {
        for q in QUALITIES {
            let mut e = fx(
                "BBD Delay",
                q,
                RATE,
                &[
                    ("Time", 200.0),
                    ("Repeat", repeat),
                    ("Mix", 100.0),
                    ("Spread", 0.0),
                ],
            );
            let mut x = tone(1_000.0, 0.3, (0.03 * RATE) as usize, RATE);
            x.extend(silence((1.4 * RATE) as usize));
            let (l, _) = play(&mut e, &x);
            let echo = |n: usize| {
                let at = (n as f32 * 0.2 * RATE) as usize;
                rms(&l[at - (0.01 * RATE) as usize..at + (0.05 * RATE) as usize])
            };
            let want = db(repeat as f64 / 100.0);
            for n in 2..5 {
                let got = db(echo(n + 1) / echo(n));
                assert!(
                    (got - want).abs() < 1.5,
                    "{repeat}% {q:?}: echo {} is {got:.1} dB of echo {n}, not {want:.1}",
                    n + 1
                );
            }
        }
    }
}

#[test]
fn a_tape_echos_heads_are_one_two_and_three_spacings_late() {
    for q in QUALITIES {
        let mut e = fx(
            "Tape Echo",
            q,
            RATE,
            &[
                ("Time", 100.0),
                ("Heads", 6.0),
                ("Intensity", 0.0),
                ("Mix", 100.0),
                ("Wow", 0.0),
            ],
        );
        let mut x = silence((0.5 * RATE) as usize);
        x[0] = 0.5;
        let (l, _) = play(&mut e, &x);
        for head in 1..=3 {
            let from = ((head as f32 * 0.1 - 0.02) * RATE) as usize;
            let got = (from + loudest(&l[from..from + (0.04 * RATE) as usize])) as f64 * 1000.0
                / f64::from(RATE);
            assert!(
                (got - 100.0 * head as f64).abs() < 1.0,
                "{q:?} head {head}: {got:.2} ms"
            );
        }
    }
}

#[test]
fn moving_a_tapes_speed_slides_the_pitch_of_its_echoes() {
    let mut e = fx(
        "Tape Echo",
        Quality::Good,
        RATE,
        &[
            ("Time", 100.0),
            ("Heads", 0.0),
            ("Intensity", 0.0),
            ("Mix", 100.0),
            ("Wow", 0.0),
        ],
    );
    let x = tone(1_000.0, 0.2, (3.0 * RATE) as usize, RATE);
    let (mut l, mut r) = (x.clone(), x.clone());
    let second = RATE as usize;
    e.process(&mut l[..second], &mut r[..second]);
    set(&mut e, &[("Time", 200.0)]);
    for (l, r) in l[second..].chunks_mut(256).zip(r[second..].chunks_mut(256)) {
        e.process(l, r);
    }
    let p = pitch(&l, RATE);
    let during = p
        .iter()
        .filter(|(t, _)| *t > 1.05 && *t < 1.5)
        .map(|v| v.1)
        .fold(f64::MAX, f64::min);
    let after = p.iter().filter(|(t, _)| *t > 2.7).map(|v| v.1).sum::<f64>()
        / p.iter().filter(|(t, _)| *t > 2.7).count() as f64;
    assert!(
        during < 900.0,
        "slowing down it only fell to {during:.0} Hz"
    );
    assert!(
        (after - 1_000.0).abs() < 2.0,
        "it came back to {after:.1} Hz"
    );
}

#[test]
fn wow_and_flutter_move_the_pitch_by_what_the_knob_says() {
    for (wow, lo, hi) in [(0.0, 0.0, 0.0005), (100.0, 0.007, 0.016)] {
        let mut e = fx(
            "Tape Echo",
            Quality::Good,
            RATE,
            &[
                ("Time", 100.0),
                ("Heads", 0.0),
                ("Intensity", 0.0),
                ("Mix", 100.0),
                ("Wow", wow),
            ],
        );
        let (l, _) = play(&mut e, &tone(1_000.0, 0.2, (5.0 * RATE) as usize, RATE));
        let p: Vec<f64> = pitch(&l, RATE)
            .iter()
            .filter(|(t, _)| *t > 0.5)
            .map(|v| v.1)
            .collect();
        let most = p
            .iter()
            .map(|f| (f / 1_000.0 - 1.0).abs())
            .fold(0.0, f64::max);
        assert!(
            most >= lo && most <= hi,
            "wow {wow}%: the pitch moved by {:.3}%",
            100.0 * most
        );
    }
}

#[test]
fn a_spring_lasts_as_long_as_its_decay_and_its_highs_come_last() {
    for q in QUALITIES {
        for secs in [1.5f32, 3.0] {
            let mut e = fx(
                "Spring Reverb",
                q,
                RATE,
                &[("Decay", secs), ("Mix", 100.0), ("Dwell", 0.0)],
            );
            let mut x = silence((5.0 * RATE) as usize);
            x[0] = 0.5;
            let (l, _) = play(&mut e, &x);
            let got = decay(&l, RATE);
            assert!(
                (got - f64::from(secs)).abs() < 0.3 * f64::from(secs),
                "{q:?} {secs} s: {got:.2}"
            );
        }
        // The first trip of the first spring (it is 56 ms there and back): under
        // the transition frequency the highs are slower.
        let mut e = fx("Spring Reverb", q, RATE, &[("Mix", 100.0), ("Dwell", 0.0)]);
        let mut x = silence((0.2 * RATE) as usize);
        x[0] = 0.5;
        let (l, _) = play(&mut e, &x);
        let arrive = |hz: f64| {
            let w = (0.002 * RATE) as usize;
            (0..(0.06 * RATE) as usize / w)
                .map(|k| (k, at(&l[k * w..(k + 2) * w], hz, RATE)))
                .fold((0, 0.0), |a, b| if b.1 > a.1 { b } else { a })
                .0 as f64
                * 2.0
        };
        let (low, high) = (arrive(400.0), arrive(4_000.0));
        assert!(
            high > low + 3.0,
            "{q:?}: 400 Hz at {low} ms, 4 kHz at {high} ms"
        );
    }
}

#[test]
fn kicking_the_tank_makes_it_crash_with_nothing_playing() {
    let mut e = fx("Spring Reverb", Quality::Good, RATE, &[("Mix", 100.0)]);
    let (mut l, mut r) = (silence(4800), silence(4800));
    e.process(&mut l, &mut r);
    assert!(peak(&l) == 0.0);
    set(&mut e, &[("Kick", 80.0)]);
    let (mut l, mut r) = (silence(24_000), silence(24_000));
    e.process(&mut l, &mut r);
    assert!(rms(&l) > 0.01, "{}", rms(&l));
}

#[test]
fn a_plate_lasts_as_long_as_its_decay() {
    for q in QUALITIES {
        for secs in [1.0f32, 2.5, 5.0] {
            let mut e = fx(
                "Plate Reverb",
                q,
                RATE,
                &[
                    ("Decay", secs),
                    ("Mix", 100.0),
                    ("Pre-delay", 0.0),
                    ("Damping", 0.0),
                ],
            );
            let mut x = silence((7.0 * RATE) as usize);
            x[0] = 0.5;
            let (l, _) = play(&mut e, &x);
            let got = decay(&l, RATE);
            assert!(
                (got - f64::from(secs)).abs() < 0.25 * f64::from(secs),
                "{q:?} {secs} s: {got:.2}"
            );
        }
    }
}

/// How loud a quiet tone comes out of a phaser standing still.
fn phaser_at(q: Quality, knobs: &[(&str, f32)], hz: f32) -> f64 {
    let mut e = fx("Phaser", q, RATE, knobs);
    set(&mut e, &[("Depth", 0.0), ("Manual", 50.0), ("Mix", 50.0)]);
    let (l, _) = play(&mut e, &tone(hz, 0.05, 9_600, RATE));
    rms(&l[4_800..]) / (0.05 / 2f64.sqrt())
}

#[test]
fn a_phasers_notches_are_where_its_stages_turn_half_round() {
    // Four equal stages at f cancel at f·tan(22.5°) and f·tan(67.5°); six at
    // f·tan(15°), f and f·tan(75°). In the middle of the sweep a JFET's
    // corner is 90 + 2510/4 = 717.5 Hz and an OTA's 60·√(5000/60) = 547.7.
    let t = |deg: f32| deg.to_radians().tan();
    let cases: [(f32, f32, Vec<f32>); 3] = [
        (0.0, 717.5, vec![t(22.5), t(67.5)]),
        (1.0, 547.7, vec![t(22.5), t(67.5)]),
        (0.0, 717.5, vec![t(15.0), 1.0, t(75.0)]),
    ];
    for q in QUALITIES {
        for (n, (parts, corner, at)) in cases.iter().enumerate() {
            let stages = if n == 2 { 1.0 } else { 0.0 };
            let knobs = [("Stages", stages), ("Parts", *parts)];
            for k in at {
                // The notch is somewhere within a few percent: the stages
                // are not quite equal.
                let deepest = (-4..=4)
                    .map(|i| phaser_at(q, &knobs, corner * k * (1.0 + 0.012 * i as f32)))
                    .fold(f64::MAX, f64::min);
                assert!(
                    db(deepest) < -20.0,
                    "{q:?} case {n}: at {:.0} Hz only {:.1} dB",
                    corner * k,
                    db(deepest)
                );
            }
        }
    }
}

/// How fast the loudness of `x` goes up and down, Hz, between `from` and `to`
/// seconds: the strongest wobble of its envelope between 2 and 9 Hz.
fn wobble(x: &[f32], from: f32, to: f32) -> f64 {
    let (a, b) = ((from * RATE) as usize, (to * RATE) as usize);
    let by = 1.0 - (-std::f32::consts::TAU * 30.0 / RATE).exp();
    let (mut one, mut two) = (0.0f32, 0.0f32);
    let mut env = Vec::new();
    for (k, v) in x[..b].iter().enumerate() {
        one += by * (v.abs() - one);
        two += by * (one - two);
        if k >= a && k % 48 == 0 {
            env.push(two);
        }
    }
    let mean = env.iter().sum::<f32>() / env.len() as f32;
    let env: Vec<f32> = env.iter().map(|v| v - mean).collect();
    (0..=700)
        .map(|i| 2.0 + 0.01 * f64::from(i))
        .map(|hz| (hz, at(&env, hz, 1_000.0)))
        .fold((0.0, 0.0), |a, b| if b.1 > a.1 { b } else { a })
        .0
}

#[test]
fn a_rotary_speakers_horn_and_drum_come_up_to_speed_at_their_own_pace() {
    let mut horn = fx(
        "Rotary Speaker",
        Quality::Good,
        RATE,
        &[("Speed", 2.0), ("Drive", 0.0)],
    );
    let mut drum = fx(
        "Rotary Speaker",
        Quality::Good,
        RATE,
        &[("Speed", 2.0), ("Drive", 0.0)],
    );
    let (h, _) = play(&mut horn, &tone(4_000.0, 0.2, (9.0 * RATE) as usize, RATE));
    let (d, _) = play(&mut drum, &tone(150.0, 0.2, (9.0 * RATE) as usize, RATE));
    let early = (wobble(&h, 1.0, 2.0), wobble(&d, 1.0, 2.0));
    let late = (wobble(&h, 6.0, 9.0), wobble(&d, 6.0, 9.0));
    assert!(
        (late.0 - 6.7).abs() < 0.35,
        "horn at speed: {:.2} Hz",
        late.0
    );
    assert!(
        (late.1 - 5.7).abs() < 0.35,
        "drum at speed: {:.2} Hz",
        late.1
    );
    assert!(
        early.0 > 6.0,
        "the horn is up to speed within a second: {:.2}",
        early.0
    );
    assert!(early.1 < 4.5, "the drum is not: {:.2}", early.1);
}

#[test]
fn a_rotary_horn_bends_the_pitch_as_it_comes_and_goes() {
    // One path, so that what is measured is the horn and not its echoes.
    let mut e = fx(
        "Rotary Speaker",
        Quality::Eco,
        RATE,
        &[("Speed", 2.0), ("Drive", 0.0), ("Balance", 100.0)],
    );
    let (l, _) = play(&mut e, &tone(3_000.0, 0.2, (4.0 * RATE) as usize, RATE));
    let p: Vec<f64> = pitch(&l, RATE)
        .iter()
        .filter(|(t, _)| *t > 2.0)
        .map(|v| v.1)
        .collect();
    // A horn 15 cm out at 6.7 turns a second moves at 6.3 m/s: ±1.8%.
    let hi = p.iter().copied().fold(0.0, f64::max) / 3_000.0 - 1.0;
    let lo = 1.0 - p.iter().copied().fold(f64::MAX, f64::min) / 3_000.0;
    assert!(
        hi > 0.012 && hi < 0.03 && lo > 0.012 && lo < 0.03,
        "+{hi:.4} −{lo:.4}"
    );
}

#[test]
fn a_ring_modulator_leaves_the_sum_and_the_difference() {
    // A ring folds what it makes back down at Eco, where only the arithmetic
    // is clean.
    let x = tone(1_000.0, 0.5, RATE as usize, RATE);
    for q in QUALITIES {
        for kind in [0.0, 1.0, 2.0] {
            if q == Quality::Eco && kind < 2.0 {
                continue;
            }
            let mut e = fx(
                "Ring Modulator",
                q,
                RATE,
                &[
                    ("Frequency", 330.0),
                    ("Kind", kind),
                    ("Leak", 0.0),
                    ("Mix", 100.0),
                ],
            );
            let (l, _) = play(&mut e, &x);
            let l = &l[4_800..];
            let side = at(l, 670.0, RATE).max(at(l, 1_330.0, RATE));
            for (what, hz) in [("the input", 1_000.0), ("the carrier", 330.0)] {
                let left = db(at(l, hz, RATE) / side);
                assert!(left < -50.0, "{q:?} kind {kind}: {what} is {left:.1} dB");
            }
        }
        let mut e = fx(
            "Ring Modulator",
            q,
            RATE,
            &[
                ("Frequency", 330.0),
                ("Kind", 0.0),
                ("Leak", 100.0),
                ("Mix", 100.0),
            ],
        );
        let (l, _) = play(&mut e, &x);
        let leak = db(at(&l[4_800..], 330.0, RATE) / at(&l[4_800..], 670.0, RATE));
        assert!(leak > -45.0, "{q:?}: unequal diodes leak only {leak:.1} dB");
    }
}

#[test]
fn a_frequency_shifter_moves_up_on_the_left_and_down_on_the_right() {
    let x = tone(1_000.0, 0.5, RATE as usize, RATE);
    for (q, least) in [
        (Quality::Eco, 40.0),
        (Quality::Good, 56.0),
        (Quality::Best, 75.0),
    ] {
        for f in [97.0, 1_000.0, 5_000.0] {
            let x = tone(f, 0.5, RATE as usize, RATE);
            let mut e = fx(
                "Frequency Shifter",
                q,
                RATE,
                &[("Shift", 100.0), ("Out", 2.0), ("Mix", 100.0)],
            );
            let (l, r) = play(&mut e, &x);
            let (l, r) = (&l[9_600..], &r[9_600..]);
            let up =
                db(at(l, f64::from(f) + 100.0, RATE) / at(l, f64::from(f) - 100.0, RATE).max(1e-9));
            let down =
                db(at(r, f64::from(f) - 100.0, RATE) / at(r, f64::from(f) + 100.0, RATE).max(1e-9));
            assert!(
                up > least && down > least,
                "{q:?} at {f} Hz: {up:.1} and {down:.1} dB"
            );
        }
        let _ = &x;
    }
}

#[test]
fn a_valve_leans_and_a_pair_of_diodes_does_not() {
    let x = tone(500.0, 0.5, RATE as usize, RATE);
    for q in QUALITIES {
        let mut valve = fx(
            "Drive",
            q,
            RATE,
            &[
                ("Kind", 0.0),
                ("Drive", 18.0),
                ("Bias", 20.0),
                ("Mix", 100.0),
            ],
        );
        let (l, _) = play(&mut valve, &x);
        let l = &l[9_600..];
        let even = db(at(l, 1_000.0, RATE) / at(l, 500.0, RATE));
        assert!(
            even > -30.0,
            "{q:?}: a valve's second harmonic is {even:.1} dB"
        );
        let mut diode = fx(
            "Drive",
            q,
            RATE,
            &[
                ("Kind", 3.0),
                ("Drive", 18.0),
                ("Bias", 0.0),
                ("Mix", 100.0),
            ],
        );
        let (l, _) = play(&mut diode, &x);
        let l = &l[9_600..];
        let even = db(at(l, 1_000.0, RATE) / at(l, 500.0, RATE));
        let odd = db(at(l, 1_500.0, RATE) / at(l, 500.0, RATE));
        assert!(
            even < -60.0 && odd > -30.0,
            "{q:?}: diodes give {even:.1} and {odd:.1} dB"
        );
    }
}

#[test]
fn every_model_stays_finite_and_bounded_with_any_knob_anywhere_at_any_rate() {
    let mut seed = 99u32;
    let mut chance = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as f32 / u32::MAX as f32
    };
    for rate in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
        let n = (0.25 * rate) as usize;
        let mut x = noise(n, 0.9, 5);
        for (k, v) in x.iter_mut().enumerate() {
            *v += 0.9 * (k as f32 * 0.37).sin();
        }
        x.extend(silence(n));
        for (m, model) in MODELS.iter().enumerate() {
            for q in QUALITIES {
                let mut e = Effect::new();
                e.prepare(rate, q);
                e.set_model(m);
                for round in 0..3 {
                    for (i, k) in model.knobs.iter().enumerate() {
                        let v = match round {
                            0 => k.max,
                            1 => k.min,
                            _ => k.min + chance() * (k.max - k.min),
                        };
                        e.set_knob(i, if k.steps.is_empty() { v } else { v.round() });
                    }
                    let (l, r) = play(&mut e, &x);
                    let all = l.iter().chain(&r);
                    assert!(
                        all.clone().all(|v| v.is_finite()),
                        "{} {q:?} at {rate}, round {round}",
                        model.name
                    );
                    let p = peak(&l).max(peak(&r));
                    assert!(
                        p < 30.0,
                        "{} {q:?} at {rate}, round {round}: {p}",
                        model.name
                    );
                }
            }
        }
    }
}

#[test]
fn off_is_nothing_at_all() {
    let x = noise(4_800, 0.5, 1);
    let mut e = fx("Off", Quality::Good, RATE, &[]);
    let (l, r) = play(&mut e, &x);
    assert_eq!(l, x);
    assert_eq!(r, x);
}

#[test]
fn a_slot_not_yet_prepared_lets_the_sound_through() {
    let mut e = Effect::new();
    e.set_model(5);
    let x = noise(1_000, 0.5, 2);
    let (l, _) = play(&mut e, &x);
    assert_eq!(l, x);
}
