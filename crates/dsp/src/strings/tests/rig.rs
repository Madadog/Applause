//! The pedals, the amplifiers and the cabinets: that they are as loud as each
//! other, that nothing folds back, that the tone controls are the network they
//! are said to be, and that the gate is quick enough for a riff.

use std::f64::consts::TAU;

use super::measure::{db, rms};
use crate::strings::amp::{Stack, AMPS};
use crate::strings::cab::{through, CABS};
use crate::strings::params::{param as p, Settings, Values};
use crate::strings::pedals::DIRT;
use crate::strings::rig::Chain;
use crate::LoudnessMeter;

const RATE: f32 = 48_000.0;

fn chain(sets: &[(u32, f32)], rate: f32) -> Chain {
    let mut v = Values::default();
    for &(id, x) in sets {
        v.set(id, x);
    }
    let mut c = Chain::new(rate);
    c.set(Settings::read(&v).rig);
    c
}

/// What comes out for `x`, both sides being the same.
fn through_it(sets: &[(u32, f32)], rate: f32, x: &[f32]) -> Vec<f32> {
    let mut c = chain(sets, rate);
    let (mut l, mut r) = (x.to_vec(), x.to_vec());
    for (l, r) in l.chunks_mut(32).zip(r.chunks_mut(32)) {
        c.run(l, r, None);
    }
    assert_eq!(l, r);
    l
}

/// An open fifth with its octave, struck four times: as loud as a coil gives it,
/// and not made by the strings, so that they may change.
fn fifth() -> Vec<f32> {
    let n = RATE as usize;
    let mut x = vec![0.0f32; 2 * n];
    for stroke in 0..4 {
        let from = stroke * n / 2;
        for (f, loud) in [(82.4, 0.5), (123.5, 0.4), (164.8, 0.4)] {
            for k in 1..24 {
                let k = f64::from(k);
                // A string plucked a seventh of the way along, through a coil.
                let at = (std::f64::consts::PI * k / 7.0).sin().abs() / k;
                let size = loud * at / (1.0 + (k * f / 2700.0).powi(4)).sqrt();
                let falls = 1.2 + k * 0.35;
                for (i, x) in x[from..from + n / 2].iter_mut().enumerate() {
                    let t = i as f64 / f64::from(RATE);
                    let on = (t * 400.0).min(1.0) * ((0.48 - t) * 200.0).clamp(0.0, 1.0);
                    *x += (size * on * (-falls * t).exp() * (TAU * k * f * t).sin()) as f32;
                }
            }
        }
    }
    x
}

fn loudness(x: &[f32]) -> f32 {
    let mut meter = LoudnessMeter::new();
    meter.prepare(RATE);
    x.iter().for_each(|x| meter.push(*x, *x));
    meter.lufs_integrated()
}

/// How loud each is to be.
const LOUD: f32 = -12.0;

/// How much amplifier `kind` is off with its gain at `gain`.
fn off(kind: usize, gain: f32) -> f32 {
    let sets = [
        (p::AMP, kind as f32),
        (p::DRIVE, 100.0 * gain),
        (p::CABINET, 4.0),
    ];
    LOUD - loudness(&through_it(&sets, RATE, &fifth()))
}

#[test]
#[ignore = "measures the levels again"]
fn print_the_levels() {
    for (kind, amp) in AMPS.iter().enumerate().skip(1) {
        let at = |n: usize| amp.level[n] + off(kind, n as f32 / 4.0);
        let l: Vec<String> = (0..5).map(|n| format!("{:.1}", at(n))).collect();
        println!("LEVEL {kind} {}", l.join(", "));
    }
}

#[test]
fn every_amplifier_is_as_loud_as_the_next_wherever_its_gain_stands() {
    for (kind, amp) in AMPS.iter().enumerate().skip(1) {
        for gain in [0.0, 0.25, 0.4, 0.5, 0.7, 0.9, 1.0] {
            let off = off(kind, gain);
            assert!(off.abs() < 2.0, "{} at {gain}: {off:.1}", amp.name);
        }
    }
}

/// The partials of a tenth of a second, 10 Hz apart, all of them that can be
/// heard: those of `hz` and the loudest of the others, in dB.
fn folded(x: &[f32], hz: usize) -> (f64, f64, usize) {
    let n = x.len();
    let (mut own, mut other, mut at) = (0.0f64, 0.0f64, 0);
    for k in 4..2000 {
        let w = TAU * k as f64 / n as f64;
        let (c, mut s1, mut s2) = (2.0 * w.cos(), 0.0f64, 0.0f64);
        for x in x {
            (s2, s1) = (s1, f64::from(*x) + c * s1 - s2);
        }
        let size = (s1 * s1 + s2 * s2 - c * s1 * s2).max(0.0).sqrt();
        if (10 * k) % hz == 0 {
            own = own.max(size);
        } else if size > other {
            (other, at) = (size, 10 * k);
        }
    }
    (db(own), db(other), at)
}

/// One note with nothing else in it, as loud as a string is struck, through
/// everything at its most, all the way up the neck and an octave past it: what
/// is not one of its partials has been folded back.
#[test]
fn what_is_too_high_to_be_heard_does_not_come_back_as_something_else() {
    let mut rigs: Vec<(String, Vec<(u32, f32)>)> = Vec::new();
    let all = [(p::DRIVE, 100.0), (p::PRESENCE, 100.0), (p::TREBLE, 100.0)];
    for (kind, amp) in AMPS.iter().enumerate() {
        let sets = [&all[..], &[(p::AMP, kind as f32), (p::MASTER, 100.0)]].concat();
        rigs.push((amp.name.into(), sets));
    }
    for (kind, name) in DIRT.iter().enumerate().skip(1) {
        let dirt = [(p::AMP, 3.0), (p::DIRT, kind as f32), (p::DIRT_MUCH, 100.0)];
        let sets = [&all[..], &dirt[..], &[(p::BOOST, 100.0)]].concat();
        rigs.push((format!("{name}, boosted, hot"), sets));
    }
    let mut worst = f64::MIN;
    for (name, sets) in &rigs {
        let mut line = format!("{name:32}");
        for hz in [330, 990, 1310, 1670, 2630, 3370] {
            let x: Vec<f32> = (0..48_000)
                .map(|n| 0.7 * (TAU * hz as f64 * n as f64 / f64::from(RATE)).sin() as f32)
                .collect();
            let y = through_it(sets, RATE, &x);
            let (own, other, at) = folded(&y[43_200..], hz);
            line += &format!(" {:6.1} at {at:5}", other - own);
            let most = if hz < 2000 { -60.0 } else { -54.0 };
            assert!(other - own < most, "{line}");
            worst = worst.max(other - own);
        }
        println!("{line}");
    }
    println!("the worst of it: {worst:.1} dB");
}

/// The network with the parts of a well-known American amplifier of 1959 and
/// every control in the middle, solved by its nodes: what Yeh and Smith (2006)
/// worked out on paper is the same thing.
#[test]
fn the_tone_controls_are_the_network_they_are_said_to_be() {
    let stack = Stack::of([250e3, 1e6, 25e3, 56e3], [250e-12, 20e-9, 20e-9]);
    for (hz, half, odd) in [
        (60.0, -1.78, -5.50),
        (120.0, -3.41, -5.42),
        (400.0, -10.30, -11.39),
        (900.0, -12.10, -10.96),
        (2500.0, -7.27, -3.35),
        (6000.0, -5.02, -0.76),
    ] {
        let a = stack.response([0.5, 0.5, 0.5], hz);
        let b = stack.response([1.0, 0.3, 0.1], hz);
        assert!(
            (a - half).abs() < 0.01 && (b - odd).abs() < 0.01,
            "{hz}: {a:.2} {b:.2}"
        );
    }
}

#[test]
fn a_loudspeaker_for_a_guitar_stops_at_five_kilohertz_and_is_loudest_under_it() {
    for (n, cab) in CABS.iter().enumerate().skip(4) {
        let at = |hz: f64| through(n, hz, RATE);
        let bass = cab.name.contains("bass");
        let top = (15..50)
            .map(|k| at(100.0 * f64::from(k)))
            .fold(f64::MIN, f64::max);
        println!(
            "{:22} 50 Hz {:5.1}, 100 {:5.1}, 400 {:5.1}, 1k {:5.1}, top {top:5.1}, 7k {:5.1}, 10k {:5.1}",
            cab.name,
            at(50.0),
            at(100.0),
            at(400.0),
            at(1000.0),
            at(7000.0),
            at(10_000.0)
        );
        assert!(at(10_000.0) < top - 20.0, "{}", cab.name);
        assert!(bass || at(400.0) < top - 3.0, "{}", cab.name);
        assert!(bass || at(50.0) < at(150.0) - 6.0, "{}", cab.name);
    }
}

/// A chug, stopped by two hands within a fortieth of a second, through all the
/// gain there is. The loudspeaker itself takes a fortieth of a second more to
/// come to rest, as a real one does, so it is left out.
#[test]
fn the_gate_shuts_between_two_strokes_and_not_inside_a_note() {
    let rate = f64::from(RATE);
    let held = (0.15 * rate) as usize;
    let x: Vec<f32> = (0..24_000)
        .map(|n| {
            let t = n as f64 / rate;
            let stopped = match n > held {
                true => (-6.9 * (t - 0.15) / 0.025).exp(),
                false => 1.0,
            };
            (0.5 * stopped * (TAU * 46.25 * t).sin()) as f32
        })
        .collect();
    let loud = [(p::AMP, 5.0), (p::DRIVE, 80.0)];
    let shut = |gate: f32| {
        let sets = [&loud[..], &[(p::GATE, gate), (p::SHUTS, 8.0)]].concat();
        let y = through_it(&sets, RATE, &x);
        let full = rms(&y[held - 4800..held]);
        // No hole in the note.
        for (n, part) in y[2400..held].as_chunks::<1200>().0.iter().enumerate() {
            assert!(rms(part) > 0.3 * full, "{gate}: {n}");
        }
        let last = y.iter().rposition(|y| f64::from(y.abs()) > 0.001 * full);
        (last.unwrap_or(0) - held) as f64 / rate * 1000.0
    };
    let (without, with) = (shut(0.0), shut(60.0));
    println!("60 dB down after {without:.0} ms without a gate and {with:.0} with one");
    assert!(with < 45.0 && with < 0.8 * without, "{with} of {without}");
}

#[test]
fn nothing_comes_of_nothing() {
    let sets = [
        (p::AMP, 5.0),
        (p::DRIVE, 100.0),
        (p::CABINET, 4.0),
        (p::DIRT, 4.0),
        (p::BOOST, 50.0),
        (p::UNDER, 50.0),
        (p::WAH, 1.0),
        (p::MIC_FAR, 80.0),
        (p::MIC_OTHER, 50.0),
    ];
    let y = through_it(&sets, RATE, &[0.0; 4800]);
    assert!(y.iter().all(|y| *y == 0.0));
    // And what has died away is gone, and not a number too small to be quick.
    let mut x = fifth();
    x.resize(5 * RATE as usize, 0.0);
    let y = through_it(&sets, RATE, &x);
    let end = &y[4 * RATE as usize..];
    assert!(end.iter().all(|y| !y.is_subnormal()));
    assert!(rms(end) < 1e-5);
}
