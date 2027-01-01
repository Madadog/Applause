//! What the wavetable synthesiser has to do: be in tune, be the same however
//! the blocks are cut and whichever way the sums are done, make the tones that
//! are to come of one oscillator pushing another, and never click, whistle on
//! or go on for ever.
//!
//! How clean each module and warp is, is in `wavetable_clean.rs`; what it costs,
//! in `wavetable_realtime.rs`.

use applause_dsp_shared as _;
mod measure;
mod wavetables;

use std::sync::Arc;

use applause_dsp::parts::env::knob as env;
use applause_dsp::parts::wide::Path;
use applause_dsp::wavetable::own::{waves, Between, Own, Table, Wave, LONG};
use applause_dsp::wavetable::params::{
    self, cell, envelope, filter, hiss, knob, lfo, osc, side, sub, turns, way, Kind, Module, Way,
};
use applause_dsp::wavetable::{board, dest, filters, rack, source, WavetableSynth};
use applause_plugin::{NoteEvent, NoteExpr, Plugin};
use measure::{db, peak, rms};
use wavetables::*;

/// The Bessel function of the first kind.
fn bessel(n: i32, x: f64) -> f64 {
    let steps = 2_000;
    let sum: f64 = (0..steps)
        .map(|k| {
            let t = std::f64::consts::PI * (f64::from(k) + 0.5) / f64::from(steps);
            (f64::from(n) * t - x * t.sin()).cos()
        })
        .sum();
    sum / f64::from(steps)
}

/// The second oscillator going, but not heard.
fn pushing(to: usize, how: Way, amount: f32) -> Vec<(u32, f32)> {
    vec![
        (osc(1, knob::ON), 1.0),
        (osc(1, knob::LEVEL), 0.0),
        (cell(to, 1), amount),
        (way(to.min(2), 1), if to < 3 { how as u8 as f32 } else { 0.0 }),
    ]
}

#[test]
fn every_module_is_in_tune_at_every_rate_and_quality() {
    for m in Module::ALL.into_iter().filter(|m| *m != Module::Noise) {
        for (rate, quality) in [(44_100.0, 0.0), (48_000.0, 1.0), (96_000.0, 1.0), (48_000.0, 2.0)] {
            for pitch in [33, 57, 81] {
                // With nothing scattered, since that is out of tune.
                let sets = with(&[module(m), (params::QUALITY, quality), (osc(0, knob::SCATTER), 0.0)]);
                let [x, _] = play(&mut synth(rate, &sets), 40_000, &[on(0, pitch)], &[512]);
                let off = cents_off(&x[7_000..], hz(pitch), f64::from(rate));
                assert!(off.abs() < 1.5, "{m:?} at {rate}, {quality}, {pitch}: {off:.2} cents");
            }
        }
    }
}

/// Grains are from about where the position is, and with it off by nothing and nothing
/// scattered they come to the wave itself; scattered they are as loud, never the same
/// twice, and each as far from the note as its list says.
#[test]
fn a_cloud_is_its_table_in_grains() {
    let sets = |more: &[(u32, f32)]| {
        let of_two = [(osc(0, knob::TABLE), applause_dsp::wavetable::tables::OWN as f32), (osc(0, knob::CHANCE), 0.0)];
        with(&[&of_two[..], more].concat())
    };
    let hear = |more: &[(u32, f32)]| {
        let mut p = synth(RATE, &sets(more));
        hand_over(&p, &two_waves());
        play(&mut p, 96_000, &[on(0, 57)], &[512])[0][24_000..].to_vec()
    };
    let cloud = |x: [f32; 4], notes: f32| {
        let what = [knob::PLACE, knob::STRAY, knob::LONG, knob::SCATTER];
        let mut sets: Vec<_> = what.into_iter().zip(x).map(|(k, v)| (osc(0, k), v)).collect();
        sets.extend([module(Module::Cloud), (osc(0, knob::NOTES), notes)]);
        hear(&sets)
    };
    let power = |x: &[f32]| x.iter().map(|x| x * x).sum::<f32>() / x.len() as f32;
    // Two frames, and as they are at either end and between.
    for at in [0.0, 0.5, 1.0] {
        let plain = hear(&[(osc(0, knob::POSITION), at)]);
        let grains = cloud([at, 0.0, 0.3, 0.0], 0.0);
        let off: Vec<f32> = plain.iter().zip(&grains).map(|(a, b)| a - b).collect();
        let left = 10.0 * (power(&off) / power(&plain)).log10();
        assert!(left < -45.0, "{at}: {left}");
    }
    let plain = power(&hear(&[(osc(0, knob::POSITION), 0.0)]));
    for notes in 0..6 {
        for long in [0.1, 0.5] {
            let x = cloud([0.0, 0.0, long, 1.0], notes as f32);
            let louder = 10.0 * (power(&x) / plain).log10();
            assert!(louder.abs() < 3.0, "{notes}, {long}: {louder}");
        }
    }
    // Octaves up: at 220, 440 and 880, and nothing at a fifth.
    let x = cloud([0.0, 0.0, 0.7, 0.8], 1.0);
    let [one, two, four, fifth] = [220.0, 440.0, 880.0, 330.0].map(|hz| at_db(&x, hz));
    assert!(two > fifth + 25.0 && four > fifth + 20.0 && one > fifth + 20.0, "{one} {two} {four} {fifth}");
}

/// A table that is made of what a module plays sounds as that did, through the synth
/// itself, and as loud.
#[test]
fn a_table_made_of_the_sound_sounds_like_it() {
    for (m, sets) in [
        (Module::Table, vec![(osc(0, knob::WARP_A), 3.0), (osc(0, knob::AMOUNT_A), 0.5)]),
        (Module::Table, vec![(osc(0, knob::WARP_B), 20.0), (osc(0, knob::AMOUNT_B), 0.5)]),
        (Module::Analog, vec![(osc(0, knob::SHAPE), 1.0), (osc(0, knob::PULSE), 0.3)]),
        (Module::Stack, vec![(osc(0, knob::DEPTH_1), 0.4)]),
        (Module::Bent, vec![]),
        (Module::Harmonics, vec![]),
    ] {
        // Softly, so that there is room for the level to make up for a high wave.
        let sets = with(&[&[module(m), (osc(0, knob::LEVEL), 0.5)], &sets[..]].concat());
        let at = |id: u32| {
            let set = sets.iter().rev().find(|s| s.0 == id);
            set.map_or_else(|| params::info(id).map_or(0.0, |i| i.default), |s| s.1)
        };
        let own = Own::default();
        let (table, new) = applause_dsp::wavetable::shown::baked(0, &at, &own).unwrap();
        let hear = |sets: &[(u32, f32)], own: &Own| {
            let mut p = synth(RATE, sets);
            hand_over(&p, own);
            play(&mut p, 72_000, &[on(0, 45)], &[512])[0][24_000..].to_vec()
        };
        let was = hear(&sets, &own);
        let mut own = own;
        own.tables[0] = Some(Arc::new(table));
        let is = hear(&[&sets[..], &new[..]].concat(), &own);
        for k in 1..12 {
            let [a, b] = [&was, &is].map(|x| at_db(x, 110.0 * f64::from(k)));
            assert!((a - b).abs() < 0.7 || a.max(b) < -60.0, "{m:?}, harmonic {k}: {a:.1} and {b:.1}");
        }
    }
}

/// Copies are about the note, and the transposing and tuning add up.
#[test]
fn what_tunes_it_tunes_it() {
    let at = |more: &[(u32, f32)]| held(RATE, &with(more), 57);
    let x = at(&[(params::TRANSPOSE, 12.0), (params::TUNE, 50.0), (osc(0, knob::COARSE), -5.0)]);
    let to_be = hz(57) * 2f64.powf(7.5 / 12.0);
    assert!(cents_off(&x, to_be, 48e3).abs() < 1.0);
    // Two copies fifty hundredths either way of it.
    let x = at(&[(osc(0, knob::COPIES), 2.0), (osc(0, knob::DETUNE), 50.0)]);
    for way in [-0.5, 0.5] {
        let to_be = hz(57) * 2f64.powf(way / 12.0);
        assert!(at_db(&x, to_be) > -22.0, "{}", at_db(&x, to_be));
    }
    assert!(at_db(&x, hz(57)) < -60.0);
    // One that does not follow the key stays at middle C.
    let x = at(&[(osc(0, knob::FOLLOWS), 0.0)]);
    assert!(cents_off(&x, hz(60), 48e3).abs() < 1.0);
}

fn at_db(x: &[f32], hz: f64) -> f64 {
    20.0 * at(x, hz, f64::from(RATE)).max(1e-9).log10()
}

/// The sidebands are where J. Chowning's paper of 1973 puts them and as strong.
#[test]
fn an_oscillator_that_pushes_the_phase_of_another_makes_the_tones_it_is_to_make() {
    let note = hz(57);
    let from = note * 2f64.powf(-5.0 / 12.0);
    for amount in [0.2f32, 0.35, -0.5] {
        let sets = with(&[&pushing(0, Way::Phase, amount)[..], &[(osc(1, knob::COARSE), -5.0)]].concat());
        let x = held(RATE, &sets, 57);
        let index = std::f64::consts::TAU * 2.0 * f64::from(amount * amount);
        for n in -5..=5i32 {
            let side = (note + f64::from(n) * from).abs();
            let is = 4.0 * at(&x, side, 48e3);
            let to_be = bessel(n, index).abs();
            assert!((is - to_be).abs() < 4e-3, "{amount} {n}: {is:.4} and {to_be:.4}");
        }
    }
}

/// However low the note, and however little it is pushed.
#[test]
fn an_oscillator_that_is_pushed_keeps_its_top() {
    let saw = [(osc(0, knob::MODULE), 1.0), (osc(0, knob::SHAPE), 2.0 / 3.0)];
    for pitch in [28, 33, 45, 57] {
        // How loud what there is about 4 and 8 kHz is.
        let top = |amount: f32| {
            let sets = with(&[&saw[..], &pushing(0, Way::Phase, amount)].concat());
            let x = held(RATE, &sets, pitch);
            [4e3, 8e3].map(|to| {
                let first = (to / hz(pitch)).round();
                let each = (0..6).map(|n| at(&x, hz(pitch) * (first + f64::from(n)), 48e3).powi(2));
                10.0 * each.sum::<f64>().log10()
            })
        };
        let alone = top(0.0);
        for amount in [0.03, 0.1, 0.3] {
            for (is, was) in top(amount).into_iter().zip(alone) {
                assert!((is - was).abs() < 0.5, "{pitch} pushed by {amount}: {is:.1} dB and {was:.1}");
            }
        }
    }
}

#[test]
fn the_other_ways_of_pushing_make_theirs() {
    let note = hz(69);
    let from = note * 2f64.powf(-14.0 / 12.0);
    let tones = |how: Way, amount: f32| {
        let sets = with(&[&pushing(0, how, amount)[..], &[(osc(1, knob::COARSE), -14.0)]].concat());
        let x = held(RATE, &sets, 69);
        [-2.0, -1.0, 0.0, 1.0, 2.0].map(|n: f64| 4.0 * at(&x, (note + n * from).abs(), 48e3))
    };
    let near = |is: [f64; 5], to_be: [f64; 5], what: &str| {
        let off = is.iter().zip(to_be).map(|(a, b)| (a - b).abs());
        assert!(off.fold(0.0, f64::max) < 5e-3, "{what}: {is:.3?} and {to_be:.3?}");
    };
    // Turned up and down: half as much on either side of what it was.
    near(tones(Way::Level, 0.6), [0.0, 0.3, 1.0, 0.3, 0.0], "level");
    // Multiplied: those, and less of itself; at the top nothing of itself.
    near(tones(Way::Ring, 1.0), [0.0, 0.5, 0.0, 0.5, 0.0], "ring");
    near(tones(Way::Ring, 0.5), [0.0, 0.25, 0.5, 0.25, 0.0], "half ring");
    // The frequency pushed so far is the phase pushed by as much less as the
    // one that pushes is quicker than the one that is pushed.
    let amount = 0.25f32;
    let index = std::f64::consts::TAU * 2.0 * f64::from(amount * amount) * note / from;
    let j = |n: i32| bessel(n, index).abs();
    near(tones(Way::Frequency, amount), [j(2), j(1), j(0), j(1), j(2)], "frequency");
}

/// A slot with an oscillator, a filter or a quick LFO in it does to a tone what
/// the sum says, whether or not the one that pushes is switched on: how far it
/// goes is the slot's business, and its own level is about being heard.
#[test]
fn a_slot_with_something_quick_in_it_makes_the_tones_it_is_to_make() {
    let note = hz(69);
    let osc_2 = note * 2f64.powf(-14.0 / 12.0);
    // The second oscillator is off, as it is to begin with.
    let base = [
        (osc(1, knob::COARSE), -14.0),
        (osc(1, knob::LEVEL), 0.3),
        (lfo(0) + turns::RATE, 300.0),
        (lfo(1) + turns::SYNC, 2.0),
        (lfo(1) + turns::RATIO, 1.0),
    ];
    let sources = [
        ("oscillator", source::OSC + 1, osc_2),
        ("LFO", source::LFO, 300.0),
        ("LFO in tune", source::LFO + 1, note / 4.0),
    ];
    let level = [(osc(0, knob::LEVEL), 0.6)];
    let tau = std::f64::consts::TAU;
    for (who, from, by) in sources {
        let tones = |to: usize, amount: f32, more: &[(u32, f32)]| {
            let sets = with(&[&base[..], &slot(0, from, to, amount), more].concat());
            let x = held(RATE, &sets, 69);
            [0.0, 1.0, 2.0].map(|n: f64| 4.0 * at(&x, note + n * by, 48e3))
        };
        let near = |is: [f64; 3], to_be: [f64; 3], what: &str| {
            let off = is.iter().zip(to_be).map(|(a, b)| (a - b.abs()).abs());
            let off = off.fold(0.0, f64::max);
            assert!(off < 6e-3, "{who}, {what}: {is:.4?} and {to_be:.4?}");
        };
        let j = |index: f64| [0, 1, 2].map(|n| bessel(n, index));
        let turns = 2.0 * 0.3 * 0.3;
        near(tones(dest::push(0, dest::TURNS), 0.3, &[]), j(tau * turns), "phase");
        let index = tau * 2.0 * 0.2 * 0.2 * note / by;
        near(tones(dest::push(0, dest::FREQUENCY), 0.2, &[]), j(index), "frequency");
        near(tones(dest::push(0, dest::RING), 1.0, &[]), [0.0, 0.5, 0.0], "ring");
        near(tones(dest::push(0, dest::RING), -0.5, &[]), [0.5, 0.25, 0.0], "half ring");
        let squared = [0.36 + 0.045, 0.18, 0.0225];
        near(tones(dest::osc(0, dest::LEVEL), 0.3, &level), squared, "level");
        // A little of a pitch is as much of a frequency.
        let d = &board().dests[dest::osc(0, dest::OSC_PITCH)];
        let index = (f64::from(d.reach(0.1)) / 12.0).exp2() - 1.0;
        near(tones(dest::osc(0, dest::OSC_PITCH), 0.1, &[]), j(index * note / by), "pitch");
        // Half as far when an envelope that is half way up says how far.
        let half = [
            (board().via(0).unwrap(), (source::ENV + 1) as f32),
            (envelope(1) + env::MIDDLE, 0.5),
            (envelope(1) + env::SUSTAIN, 0.5),
        ];
        let is = tones(dest::push(0, dest::TURNS), 0.3, &half);
        near(is, j(tau * turns / 2.0), "half the phase");
        // And the other way round it is the same.
        let sets = [
            (board().source(0), (source::ENV + 1) as f32),
            (board().via(0).unwrap(), from as f32),
        ];
        let is = tones(dest::push(0, dest::TURNS), 0.3, &[&half[..], &sets].concat());
        near(is, j(tau * turns / 2.0), "half the phase, the other way round");
        // Multiplied by itself it goes twice as fast, about the middle.
        let sets = [(board().via(0).unwrap(), from as f32)];
        let is = tones(dest::push(0, dest::TURNS), 0.3, &sets);
        near(is, [bessel(0, tau * turns / 2.0), 0.0, bessel(1, tau * turns / 2.0)], "squared");
    }
}

/// An LFO that is a little too slow to be a line of samples does what one does
/// that is a little quicker.
#[test]
fn an_lfo_is_the_same_whichever_way_it_is_worked_out() {
    for to in [
        dest::osc(0, dest::OSC_PITCH),
        dest::osc(0, dest::LEVEL),
        dest::push(0, dest::TURNS),
        dest::push(0, dest::RING),
        dest::VOLUME,
    ] {
        let tones = |rate: f32| {
            let level = (osc(0, knob::LEVEL), 0.6);
            let sets = [&slot(0, source::LFO, to, 0.15)[..], &[level, (lfo(0) + turns::RATE, rate)]];
            let x = held(RATE, &with(&sets.concat()), 69);
            [-1.0, 0.0, 1.0].map(|n| 4.0 * at(&x, hz(69) + n * f64::from(rate), 48e3))
        };
        let (slow, quick) = (tones(39.9), tones(40.1));
        assert!(slow[0] > 0.01, "{}: nothing moves", board().dests[to].name);
        for (a, b) in slow.iter().zip(quick) {
            assert!((a - b).abs() < 0.006, "{}: {slow:.4?} {quick:.4?}", board().dests[to].name);
        }
    }
}

fn hand_over(p: &WavetableSynth, own: &Own) {
    p.takes_state().unwrap().put_state(Some(&own.to_bytes()));
}

fn harmonic(n: usize) -> Wave {
    let turn = std::f32::consts::TAU * n as f32 / LONG as f32;
    Wave::of(&(0..LONG).map(|k| (turn * k as f32).sin()).collect::<Vec<_>>())
}

fn two_waves() -> Own {
    let mut own = Own::default();
    own.tables[0] = Some(Arc::new(Table::new("Two", vec![harmonic(1), harmonic(3)])));
    own
}

/// From one frame of somebody's own to the other and back at the speed of
/// sound: each frame's tone gets a tone on either side.
#[test]
fn a_position_is_pushed_at_the_speed_of_sound() {
    let sets = with(
        &[
            &pushing(0, Way::Shape, 0.4)[..],
            &[
                (osc(1, knob::COARSE), -17.0),
                (osc(0, knob::TABLE), 0.0),
                (osc(0, knob::POSITION), 0.5),
            ],
        ]
        .concat(),
    );
    let mut p = synth(RATE, &sets);
    hand_over(&p, &two_waves());
    let [x, _] = play(&mut p, 48_000, &[on(0, 69)], &[512]);
    let x = &x[48_000 - 32_768..];
    let (note, from) = (hz(69), hz(69) * 2f64.powf(-17.0 / 12.0));
    let level = |hz: f64| 4.0 * at(x, hz, 48e3);
    for h in [1.0, 3.0] {
        let tones = [-1.0, 0.0, 1.0].map(|n| level(h * note + n * from));
        for (is, to_be) in tones.iter().zip([0.2, 0.5, 0.2]) {
            assert!((is - to_be).abs() < 0.01, "{h}: {tones:.3?}");
        }
    }
    assert!(level(2.0 * note) < 1e-3);
}

/// A filter whose cutoff goes up and down slowly enough to watch is, at each
/// moment, the filter that has that cutoff.
#[test]
fn a_cutoff_is_pushed_as_far_as_it_says() {
    let amount = 0.4f32;
    let octaves = 5.0 * amount * amount;
    let kind = Kind::Low12;
    let mut sets = with(&pushing(3, Way::Phase, amount));
    sets.extend(filtered(kind, 700.0, 0.1));
    // The one that pushes stays at a sixteenth of middle C.
    sets.extend([(osc(1, knob::FOLLOWS), 0.0), (osc(1, knob::COARSE), -48.0)]);
    let [x, _] = play(&mut synth(RATE, &sets), 48_000, &[on(0, 81)], &[512]);
    let turn = (48_000.0 / (hz(60) / 16.0)) as usize;
    let levels: Vec<f32> = x[20_000..20_000 + 2 * turn]
        .chunks(110)
        .map(|c| 1.41 * rms(c))
        .collect();
    let (least, most) = (levels.iter().fold(1.0f32, |a, b| a.min(*b)), peak(&levels));
    let at = |way: f32| filters::response(kind, 700.0 * (way * octaves).exp2(), 0.1, 0.5, hz(81) as f32);
    let (low, high) = (at(-1.0), at(1.0));
    assert!((db(4.0 * most) - high).abs() < 0.8, "{} and {high}", db(4.0 * most));
    assert!((db(4.0 * least) - low).abs() < 1.2, "{} and {low}", db(4.0 * least));
}

/// What a filter does to a quiet sine is what the window draws.
#[test]
fn every_filter_is_what_its_curve_says() {
    let mut wrong = Vec::new();
    for kind in Kind::ALL.into_iter().filter(|k| *k != Kind::Off) {
        // What makes tones of its own has no curve.
        if matches!(kind, Kind::Crush | Kind::Ring | Kind::Fold) {
            continue;
        }
        let mut worst = (0.0f32, 0.0, 0.0);
        for pitch in [45u8, 57, 69, 76, 81, 93, 100] {
            let mut sets = with(&filtered(kind, 800.0, 0.3));
            sets.push((osc(0, knob::LEVEL), 0.1));
            let x = held(RATE, &sets, pitch);
            let is = at_db(&x, hz(pitch)) as f32 + 12.04 + 40.0;
            let to_be = filters::response(kind, 800.0, 0.3, 0.5, hz(pitch) as f32);
            if (is - to_be).abs() > worst.0 && to_be > -50.0 {
                worst = ((is - to_be).abs(), is, to_be);
            }
        }
        println!("{:22} {:5.2} dB off at worst: {:.1} and {:.1}", kind.name(), worst.0, worst.1, worst.2);
        if worst.0 > 1.0 {
            wrong.push((kind.name(), worst));
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

/// A patch with a bit of everything.
fn rich() -> Vec<(u32, f32)> {
    let mut sets = vec![
        (osc(1, knob::ON), 1.0),
        (osc(2, knob::ON), 1.0),
        (osc(0, knob::COPIES), 5.0),
        (osc(0, knob::TABLE), 9.0),
        (osc(0, knob::POSITION), 0.4),
        (osc(0, knob::WARP_A), 1.0),
        (osc(0, knob::AMOUNT_A), 0.3),
        (osc(0, knob::WARP_B), 11.0),
        (osc(0, knob::AMOUNT_B), 0.2),
        (osc(0, knob::FAN), 0.3),
        (osc(1, knob::MODULE), 2.0),
        (osc(1, knob::FINE), 7.0),
        (osc(1, knob::PAN), -0.5),
        (osc(1, knob::TO), 1.0),
        (osc(2, knob::MODULE), 6.0),
        (osc(2, knob::COPIES), 2.0),
        (osc(2, knob::PAST), 0.3),
        (cell(0, 1), 0.2),
        (cell(1, 0), 0.15),
        (cell(1, 1), 0.2),
        (cell(2, 4), 0.1),
        (cell(3, 2), 0.3),
        (cell(4, 5), 0.2),
        (params::SUB, 1.0),
        (params::NOISE, 1.0),
        (params::NOISE + hiss::WIDTH, 0.6),
        (params::NOISE + hiss::LEVEL, 0.2),
        (params::SERIES, 0.4),
        (params::VIBRATO, 0.3),
        (params::GLIDE, 0.05),
        (params::DRIFT, 0.4),
        (lfo(0) + turns::RATE, 170.0),
        (lfo(1), 0.0),
        (lfo(2), 7.0),
        (lfo(3) + turns::RUNS, 1.0),
        (lfo(3) + turns::SYNC, 1.0),
        (filter(0, side::KIND), Kind::Ladder as u8 as f32),
        (filter(0, side::CUTOFF), 1_800.0),
        (filter(0, side::RESONANCE), 0.4),
        (filter(0, side::SPREAD), 0.3),
        (filter(1, side::KIND), Kind::CombUp as u8 as f32),
        (filter(1, side::CUTOFF), 500.0),
        (filter(1, side::MIX), 0.6),
        (filter(1, side::KEY_TRACK), 1.0),
    ];
    for unit in [0, 1, 6, 7] {
        sets.push((rack::unit(unit), 1.0));
    }
    let own = |n: usize, m: Module| dest::own(n, m);
    for (n, (from, to, amount)) in [
        (source::LFO + 1, dest::CUTOFFS, 0.2),
        (source::VELOCITY, dest::CELLS + 1, 0.3),
        (source::WHEEL, own(0, Module::Table), 0.5),
        (source::PRESSURE, dest::osc(1, dest::OSC_PITCH), 0.2),
        (source::CHANCE, dest::osc(2, dest::OSC_PAN), 0.5),
        (source::NOTE_BEND, dest::SUB_LEVEL, 0.5),
        (source::ENV + 1, dest::filter(1, dest::CUTOFF), 0.3),
        (source::LFO + 3, dest::EFFECTS, 0.5),
        (source::KEY_CURVE, own(1, Module::Stack), 0.4),
        // And quick ones, one of which goes round.
        (source::OSC + 2, dest::push(0, dest::RING), 0.3),
        (source::FILTER, dest::push(1, dest::FREQUENCY), 0.1),
        (source::LFO, own(0, Module::Table) + 1, 0.2),
        (source::NOISE, dest::filter(0, dest::RESONANCE), 0.3),
        (source::SUB, dest::osc(2, dest::LEVEL), 0.2),
        (source::OSC, dest::osc(1, dest::OSC_PITCH), 0.2),
        (source::OSC + 1, dest::VOLUME, 0.1),
        (source::OSC, dest::osc(1, dest::OSC_PAN), 0.3),
        (source::FILTER + 1, dest::filter(1, dest::DRIVE), 0.2),
    ]
    .into_iter()
    .enumerate()
    {
        sets.extend(slot(n as u32, from, to, amount));
    }
    sets.push((board().via(9).unwrap(), (source::ENV + 1) as f32));
    sets
}

fn slot(n: u32, from: usize, to: usize, amount: f32) -> [(u32, f32); 3] {
    let b = board();
    [
        (b.source(n), from as f32),
        (b.dest(n), to as f32),
        (b.amount(n), amount),
    ]
}

/// A part with everything in it that can be sent.
fn part() -> Vec<NoteEvent> {
    let mut out = Vec::new();
    for k in 0..24u32 {
        let pitch = 36 + (k * 7 % 36) as u8;
        out.push(on(k * 3_001, pitch));
        out.push(off(k * 3_001 + 9_000, pitch));
        out.push(NoteEvent::PitchBend {
            frame: k * 2_777,
            value: (k as i16 * 600) - 7_000,
            channel: 0,
        });
        let pedal = if k % 5 == 0 { 64 } else { 1 };
        out.push(cc(k * 1_999, pedal, (k * 37 % 128) as u8));
        out.push(NoteEvent::ChannelPressure {
            frame: k * 2_111,
            value: (k * 5) as u8,
            channel: 0,
        });
        out.push(NoteEvent::Expression {
            frame: k * 3_001 + 500,
            pitch,
            which: [NoteExpr::Tuning, NoteExpr::Modulation][k as usize % 2],
            value: 0.7,
        });
    }
    out.sort_by_key(NoteEvent::frame);
    out
}

#[test]
fn it_does_not_matter_how_the_blocks_are_cut_or_which_path_is_taken() {
    let part = part();
    let ways = [&[512][..], &[64], &[1, 333, 7, 480, 16, 15]];
    // Every module and every filter has its turn.
    for round in 0..16usize {
        let m = Module::ALL[round % 8] as u8 as f32;
        let kind = |k: usize| ((k * 3 + round * 5) % Kind::ALL.len()) as f32;
        let sets = [
            &rich()[..],
            &[
                (params::PLAY, (round % 3) as f32),
                (params::QUALITY, [1.0, 2.0, 0.0, 1.0][round % 4]),
                (osc(round % 3, knob::MODULE), m),
                (osc(1, knob::COPIES), [1.0, 4.0, 16.0][round % 3]),
                (osc(0, knob::WARP_A), (round + 1) as f32),
                (filter(0, side::KIND), kind(0)),
                (filter(1, side::KIND), kind(1)),
            ],
        ]
        .concat();
        let sets = [sets, no_effects()].concat();
        let ready = || {
            let p = synth(RATE, &sets);
            hand_over(&p, &two_waves());
            p
        };
        let first = play(&mut ready(), 72_000, &part, ways[0]);
        assert!(peak(&first[0]) > 0.02 && first[0] != first[1], "{round}");
        for sizes in &ways[1..] {
            let again = play(&mut ready(), 72_000, &part, sizes);
            assert!(first == again, "round {round}, blocks of {sizes:?}");
        }
        for path in Path::all() {
            let again = play(&mut ready().on(path), 72_000, &part, &[512]);
            assert!(first == again, "round {round}, by {path:?}");
        }
    }
}

/// A wave that has nothing to do with the others is worked out in another way than one
/// that pushes somebody (`wavetable/alone.rs`), and comes to the same, to the bit: here
/// it pushes one that is not heard.
#[test]
fn a_wave_by_itself_is_what_it_is_among_others() {
    let part = part();
    for round in 0..12usize {
        let of = |all: &[f32]| all[round % all.len()];
        let module = [Module::Table, Module::Analog][round % 2] as u8 as f32;
        let mut sets = with(&[
            (params::QUALITY, of(&[1.0, 2.0, 0.0])),
            (osc(0, knob::MODULE), module),
            (osc(0, knob::POSITION), of(&[0.0, 0.0, 0.37])),
            (osc(0, knob::STEPS), of(&[0.0, 0.0, 0.0, 0.0, 1.0])),
            (osc(0, knob::SHAPE), of(&[0.0, 2.0 / 3.0, 0.0, 0.2, 0.0, 0.8, 0.0, 1.0])),
            (osc(0, knob::COPIES), of(&[1.0, 5.0, 16.0, 2.0])),
            (osc(0, knob::WIDTH), of(&[0.0, 0.8, 0.5])),
            (osc(1, knob::ON), 1.0),
            (osc(1, knob::LEVEL), 0.0),
        ]);
        let own = dest::own(0, Module::ALL[module as usize]);
        sets.extend(slot(0, source::LFO, own + round % 3 / 2, of(&[0.0, 0.0, 0.0, 0.0, 0.0, 0.3])));
        sets.extend(slot(1, source::LFO + 1, dest::osc(0, dest::OSC_PITCH), 0.02));
        let by_itself = play(&mut synth(RATE, &sets), 48_000, &part, &[333]);
        sets.push((cell(1, 0), 0.4));
        let among = play(&mut synth(RATE, &sets), 48_000, &part, &[333]);
        assert!(peak(&among[0]) > 0.02 && by_itself == among, "round {round}");
    }
}

/// The same of oscillators that say where they jump to those they push: a saw, a pulse
/// whose width moves, and one on its way there from a sine and back.
#[test]
fn nor_does_it_for_one_that_is_pushed_by_a_saw() {
    let part = part();
    for round in 0..8usize {
        let of = |all: &[f32]| all[round % all.len()];
        let module = [Module::Table, Module::Analog][round / 4] as u8 as f32;
        let mut sets = with(&[
            (params::QUALITY, of(&[1.0, 2.0, 0.0])),
            (osc(0, knob::MODULE), module),
            (osc(0, knob::POSITION), 0.6),
            (osc(0, knob::COPIES), of(&[1.0, 5.0])),
            (osc(1, knob::ON), 1.0),
            (osc(1, knob::MODULE), Module::Analog as u8 as f32),
            (osc(1, knob::SHAPE), of(&[0.667, 1.0, 0.4, 0.85])),
            (osc(1, knob::COPIES), of(&[1.0, 1.0, 3.0])),
            (osc(1, knob::COARSE), of(&[0.0, 7.0, -12.0])),
            (cell(0, 1), of(&[0.5, 0.9, 0.3])),
            (way(0, 1), Way::Phase as u8 as f32),
            (osc(2, knob::ON), 1.0),
            (osc(2, knob::MODULE), Module::Analog as u8 as f32),
            (osc(2, knob::COARSE), 5.0),
            (cell(0, 2), of(&[0.0, 0.4])),
            (way(0, 2), Way::Phase as u8 as f32),
        ]);
        let shape = dest::own(1, Module::Analog);
        sets.extend(slot(0, source::LFO, shape + round % 2, 0.8));
        sets.extend(slot(1, source::LFO + 1, dest::CELLS + 1, 0.4));
        let ready = || synth(RATE, &sets);
        let first = play(&mut ready(), 72_000, &part, &[512]);
        assert!(peak(&first[0]) > 0.02 && peak(&first[0]) < 4.0, "{round}");
        for sizes in [&[64][..], &[1, 333, 7, 480, 16, 15]] {
            let again = play(&mut ready(), 72_000, &part, sizes);
            assert!(first == again, "round {round}, blocks of {sizes:?}");
        }
        for path in Path::all() {
            let again = play(&mut ready().on(path), 72_000, &part, &[512]);
            assert!(first == again, "round {round}, by {path:?}");
        }
    }
}

/// Saws and pulses that go round faster than there are samples, or push so far that what
/// they push does. There is no right wave for that, but there is a loudness.
#[test]
fn what_saws_push_too_far_and_too_fast_is_no_louder_for_it() {
    for (module, semis, shape, amount) in [
        (Module::Table, 60.0, 0.667, 1.0),
        (Module::Table, 60.0, 0.667, -1.0),
        (Module::Analog, 60.0, 0.334, -1.0),
        (Module::Analog, 48.0, 1.0, 1.0),
        (Module::Table, 12.0, 1.0, 1.0),
        (Module::Analog, 0.0, 0.667, 1.0),
    ] {
        for rate in [44_100.0, 192_000.0] {
            let mut sets = with(&[
                (params::QUALITY, 0.0),
                (osc(0, knob::MODULE), module as u8 as f32),
                (osc(0, knob::COPIES), 7.0),
            ]);
            for o in 1..3 {
                sets.extend([
                    (osc(o, knob::ON), 1.0),
                    (osc(o, knob::LEVEL), 0.0),
                    (osc(o, knob::MODULE), Module::Analog as u8 as f32),
                    (osc(o, knob::SHAPE), shape),
                    (osc(o, knob::COARSE), semis),
                    (cell(0, o), amount),
                    (way(0, o), Way::Phase as u8 as f32),
                ]);
            }
            for pitch in [40, 76, 100, 127] {
                let loud = |sets: &[(u32, f32)]| {
                    peak(&play(&mut synth(rate, sets), 24_000, &[on(0, pitch)], &[512])[0])
                };
                let (alone, pushed) = (loud(&sets[..sets.len() - 14]), loud(&sets));
                println!("{module:?} {semis} {amount} {pitch} at {rate}: {alone:.3} {pushed:.3}");
                assert!(pushed < 2.5 * alone.max(0.1), "{module:?} {semis} {pitch}");
            }
        }
    }
}

fn no_effects() -> Vec<(u32, f32)> {
    (0..rack::UNITS).map(|n| (rack::unit(n), 0.0)).collect()
}

/// The effects look at their knobs every so many samples of what they are
/// given, so with them it is only as good as the same.
#[test]
fn with_the_effects_on_blocks_differ_by_less_than_anybody_can_hear() {
    let mut worst = 0.0f32;
    for unit in 0..rack::UNITS {
        let sets = [rich(), no_effects(), vec![(rack::unit(unit), 1.0)]].concat();
        let first = play(&mut synth(RATE, &sets), 72_000, &part(), &[512]);
        for sizes in [&[64][..], &[1, 333, 7, 480, 16, 15]] {
            let again = play(&mut synth(RATE, &sets), 72_000, &part(), sizes);
            let off = first[0].iter().zip(&again[0]).map(|(a, b)| (a - b).abs());
            // As a part of how loud it gets.
            let off = off.fold(0.0, f32::max) / peak(&first[0]);
            println!("effect {unit}, blocks of {sizes:?}: {off:e}");
            worst = worst.max(off);
        }
    }
    // Seventy decibels under the loudest of it. Most is the chorus, which reads
    // its line at places counted from where in the line it is.
    assert!(worst < 3e-4, "{worst}");
}

/// The effects go on turning as they do anywhere, so this is without them.
#[test]
fn a_song_played_again_is_the_same_again() {
    let part = part();
    let mut p = synth(RATE, &[rich(), no_effects()].concat());
    let still = [
        NoteEvent::PitchBend { frame: 0, value: 0, channel: 0 },
        cc(0, 1, 0),
        cc(0, 64, 0),
        NoteEvent::ChannelPressure { frame: 0, value: 0, channel: 0 },
    ];
    let mut twice = || {
        p.all_notes_off();
        play(&mut p, 960_000, &still, &[512]);
        play(&mut p, 96_000, &part, &[512])
    };
    let (first, again) = (twice(), twice());
    assert!(peak(&first[0]) > 0.02);
    let off: Vec<f32> = first[0].iter().zip(&again[0]).map(|(a, b)| a - b).collect();
    assert!(peak(&off) == 0.0, "{} at {:?}", peak(&off), off.iter().position(|x| *x != 0.0));
}

/// What a click is made of: the sharpest four samples in a row.
fn crackle(x: &[f32]) -> f32 {
    let sharp: Vec<f32> = x
        .windows(5)
        .map(|w| w[0] - 4.0 * w[1] + 6.0 * w[2] - 4.0 * w[3] + w[4])
        .collect();
    peak(&sharp)
}

/// A dull sound with everything in it that a knob could have something to move.
fn dull() -> Vec<(u32, f32)> {
    let mut sets = with(&[
        (osc(1, knob::ON), 1.0),
        (osc(1, knob::MODULE), 2.0),
        (osc(1, knob::DEPTH_1), 0.1),
        (osc(2, knob::ON), 1.0),
        (osc(2, knob::MODULE), 3.0),
        (osc(2, knob::BEND), 0.05),
        (osc(2, knob::RESONANCE), 0.0),
        (osc(0, knob::COPIES), 2.0),
        (cell(0, 1), 0.15),
        (envelope(0) + env::ATTACK, 0.02),
        (params::SUB, 1.0),
        (filter(0, side::KIND), 1.0),
        (filter(0, side::CUTOFF), 2_000.0),
        (filter(1, side::KIND), Kind::Ladder as u8 as f32),
        (filter(1, side::CUTOFF), 2_000.0),
        (osc(1, knob::TO), 0.5),
        (params::SERIES, 0.5),
    ]);
    sets.extend(slot(0, source::MACROS, dest::CUTOFFS, 0.1));
    sets.extend(slot(1, source::MACROS + 1, dest::CELLS + 1, 0.2));
    sets.extend(slot(2, source::OSC, dest::push(1, dest::TURNS), 0.1));
    sets.extend(slot(3, source::LFO, dest::filter(0, dest::CUTOFF), 0.1));
    sets.push((lfo(0) + turns::RATE, 60.0));
    sets
}

/// There is little that is sharp in it, so a step anywhere would stand out: it is no
/// sharper while something is turned than it is with that at either end.
#[test]
fn nothing_a_hand_turns_clicks() {
    let mut loud = Vec::new();
    // These make tones that are sharp by nature.
    let sharp = |id: u32| {
        (500..600).contains(&id)
            || (0..2).any(|n| id == filter(n, side::DRIVE))
            || [params::VIBRATO_RATE, osc(2, knob::BEND), osc(2, knob::RESONANCE)].contains(&id)
            || [osc(1, knob::DEPTH_1), osc(1, knob::DEPTH_2), osc(1, knob::FEEDBACK)].contains(&id)
    };
    let smooth = |i: &&applause_plugin::ParamInfo| !i.stepped && !sharp(i.id) && i.id < 1200;
    let still = |more: &[(u32, f32)]| {
        let mut p = synth(RATE, &[&dull()[..], more].concat());
        crackle(&play(&mut p, 24_000, &[on(0, 57)], &[256])[0][12_000..])
    };
    let as_it_is = still(&[]);
    for info in params::all().iter().filter(smooth) {
        let mut p = synth(RATE, &dull());
        play(&mut p, 12_000, &[on(0, 57)], &[256]);
        // A hand, from one end to the other and back.
        let mut x = Vec::new();
        for k in 0..40 {
            p.turn(info.id, info.at([0.2, 0.7][(k / 10) % 2]));
            x.extend(play(&mut p, 256, &[], &[256])[0].iter());
        }
        let c = crackle(&x);
        if c <= 0.004 + as_it_is {
            continue;
        }
        let ends = [0.2, 0.7].map(|at| still(&[(info.id, info.at(at))]));
        if c > 0.004 + ends[0].max(ends[1]) {
            loud.push((info.name.clone(), c, ends));
        }
    }
    assert!(loud.is_empty(), "{loud:?}");
}

/// Nor does anything there is no way between.
#[test]
fn nothing_that_is_switched_clicks() {
    let mut loud = Vec::new();
    let mut p = synth(RATE, &dull());
    play(&mut p, 12_000, &[on(0, 45), on(0, 52)], &[256]);
    let quiet = |x: &[f32]| {
        // What is sharp in the middle of a change that is made in silence.
        crackle(x)
    };
    let still = quiet(&play(&mut p, 12_000, &[], &[256])[0]);
    for info in params::all().iter().filter(|i| i.stepped && i.id < 1000) {
        // These stop the note, or make other tones, which are sharp by nature.
        let makes = (500..600).contains(&info.id)
            || info.name.contains("Module")
            || info.name.contains("Table")
            || info.name.contains("Kind")
            || info.name.contains("Play")
            || info.name.contains("arp")
            || info.name.contains("Sub: ")
            || info.name.contains("Noise: ")
            || info.name.contains("FM")
            || info.name.contains("ave")
            || info.name.contains("Bend");
        if makes {
            continue;
        }
        for v in [info.max, info.default] {
            p.turn(info.id, v);
            let c = quiet(&play(&mut p, 2_048, &[], &[256])[0]);
            if c > 2.5 * still + 0.01 {
                loud.push((info.name.clone(), v, c));
            }
        }
        p.turn(info.id, info.default);
        for &(id, v) in dull().iter().filter(|(id, _)| *id == info.id) {
            p.turn(id, v);
        }
        play(&mut p, 2_048, &[], &[256]);
    }
    println!("still {still}");
    assert!(loud.is_empty(), "{loud:?}");
}

#[test]
fn stolen_voices_do_not_click() {
    let still = crackle(&play(&mut synth(RATE, &dull()), 24_000, &[on(0, 57)], &[256])[0]);
    let notes: Vec<_> = (0..12).map(|k| on(k * 2_003, 50 + k as u8 * 2)).collect();
    for more in [
        &[(params::MOST_VOICES, 2.0)][..],
        &[(params::PLAY, 1.0)],
        &[(params::PLAY, 2.0), (params::GLIDE, 0.1)],
    ] {
        let mut p = synth(RATE, &[&dull()[..], more].concat());
        let stolen = crackle(&play(&mut p, 24_000, &notes, &[256])[0]);
        println!("still {still}, {more:?} {stolen}");
        assert!(stolen < 0.02 + still, "{more:?}: {stolen}");
    }
}

/// Everything at once at both ends of its range, and at random: it stays a
/// number, stays within reason, and dies away when it is let go.
#[test]
fn whatever_the_knobs_it_stays_in_bounds_and_stops() {
    for round in 0..160u32 {
        let mut seed = round.wrapping_mul(0x9e37_79b9) | 1;
        let mut dice = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as f32 / u32::MAX as f32
        };
        let mut p = synth([44_100.0, 48_000.0, 96_000.0][round as usize % 3], &[]);
        hand_over(&p, &two_waves());
        let mut turn = |p: &mut dyn Plugin| {
            for info in params::all() {
                let x = dice();
                let x = if round % 4 == 0 { x.round() } else { x };
                p.set_param(info.id, info.at(x));
            }
        };
        turn(&mut p);
        let notes: Vec<_> = (0..12).map(|k| on(k * 100, (k * 11) as u8)).collect();
        for again in 0..3 {
            let notes = if again == 0 { &notes[..] } else { &[] };
            let [l, r] = play(&mut p, 4_000, notes, &[512]);
            let most = peak(&l).max(peak(&r));
            assert!(most.is_finite() && most < 2_000.0, "round {round}: {most}");
            turn(&mut p);
        }
        // No longer than a moment to let go of anything, or it takes all day.
        p.set_param(envelope(0) + env::RELEASE, 0.2);
        for n in 0..params::SLOTS as u32 {
            p.set_param(board().amount(n), 0.0);
        }
        for unit in 0..rack::UNITS {
            p.set_param(rack::unit(unit), 0.0);
        }
        play(&mut p, 512, &[], &[512]);
        p.all_notes_off();
        let end = || peak(&play(&mut p, 120_000, &[], &[512])[0][119_000..]);
        // A string in the graph rings on by itself.
        let ends: Vec<f32> = std::iter::repeat_with(end).take(8).take_while(|x| *x > 0.0).collect();
        if !ends.is_empty() {
            println!("round {round}: {ends:?}");
        }
        assert!(ends.len() < 8, "round {round} goes on: {ends:?}");
    }
}

#[test]
fn a_number_that_is_none_and_a_knob_there_is_not_are_let_pass() {
    let mut p = synth(RATE, &[]);
    let before: Vec<f32> = p.params().iter().map(|i| i.value).collect();
    for id in 0..params::COUNT as u32 + 50 {
        p.set_param(id, f32::NAN);
        p.turn(id, f32::INFINITY);
    }
    p.set_param(u32::MAX, 1.0);
    let after: Vec<f32> = p.params().iter().map(|i| i.value).collect();
    assert_eq!(before, after);
    p.set_param(filter(0, side::CUTOFF), 1e30);
    p.set_param(params::BEND, 7.4);
    let value = |p: &WavetableSynth, id| p.params().iter().find(|i| i.id == id).unwrap().value;
    assert_eq!(value(&p, filter(0, side::CUTOFF)), 20_000.0);
    assert_eq!(value(&p, params::BEND), 7.0);
}

#[test]
fn a_note_is_held_by_the_pedal_and_let_go_with_it() {
    let mut p = synth(RATE, &plain());
    let events = [on(0, 60), cc(100, 64, 127), off(4_000, 60), cc(30_000, 64, 0)];
    let [l, _] = play(&mut p, 60_000, &events, &[256]);
    assert!(rms(&l[25_000..29_000]) > 0.1);
    assert!(peak(&l[50_000..]) == 0.0);
}

/// Legato goes on where it was, mono begins again, and a glide gets there.
#[test]
fn one_voice_glides_and_goes_back_to_the_key_that_is_still_down() {
    for how in [1.0, 2.0] {
        let sets = with(&[(params::PLAY, how), (params::GLIDE, 0.1)]);
        let mut p = synth(RATE, &sets);
        let events = [on(0, 57), on(20_000, 69), off(60_000, 69)];
        let [l, _] = play(&mut p, 120_000, &events, &[256]);
        for (from, pitch) in [(4_000, 57), (40_000, 69), (90_000, 57)] {
            let x = &l[from..from + 16_384];
            assert!(at_db(x, hz(pitch)) > -13.5, "{how} at {from}: {}", at_db(x, hz(pitch)));
            let other = if pitch == 57 { 69 } else { 57 };
            assert!(at_db(x, hz(other)) < -50.0);
        }
    }
}

#[test]
fn a_bend_of_one_note_bends_no_other() {
    let mut p = synth(RATE, &with(&[(params::BEND, 12.0)]));
    let bend = NoteEvent::Expression {
        frame: 10,
        pitch: 57,
        which: NoteExpr::Tuning,
        value: 3.0,
    };
    let [l, _] = play(&mut p, 48_000, &[on(0, 57), on(0, 69), bend], &[256]);
    let x = &l[12_000..12_000 + 32_768];
    assert!(at_db(x, hz(60)) > -14.0 && at_db(x, hz(69)) > -14.0);
    assert!(at_db(x, hz(57)) < -50.0);
    // And the wheel bends them all.
    let mut p = synth(RATE, &with(&[(params::BEND, 12.0)]));
    let up = NoteEvent::PitchBend {
        frame: 0,
        value: 8_191,
        channel: 0,
    };
    let [l, _] = play(&mut p, 48_000, &[on(0, 57), up], &[256]);
    assert!(at_db(&l[12_000..12_000 + 32_768], hz(69)) > -13.0);
}

/// An LFO that is drawn goes where it was drawn, a second source turns the
/// first down, and what the key says goes through its curve.
#[test]
fn a_drawn_lfo_moves_what_it_is_led_to() {
    use applause_dsp::wavetable::lfo::{Drawn, Point};
    let mut sets = with(&[
        (lfo(0) + turns::WAVE, 0.0),
        (lfo(0) + turns::RATE, 2.0),
        (lfo(0) + turns::GOES, 1.0),
        (osc(0, knob::LEVEL), 0.0),
    ]);
    sets.extend(slot(0, source::LFO, dest::osc(0, dest::LEVEL), 1.0));
    let mut own = Own::default();
    own.lfos[0] = Drawn::of(&[Point::stay(0.0, 1.0), Point::stay(0.25, 0.0), Point::new(1.0, 0.0)]);
    let level = |more: &[(u32, f32)]| {
        let mut p = synth(RATE, &[&sets[..], more].concat());
        hand_over(&p, &own);
        let [l, _] = play(&mut p, 48_000, &[on(0, 57)], &[256]);
        [2_000, 10_000, 26_000, 40_000].map(|at| rms(&l[at..at + 1_500]))
    };
    let [a, b, c, d] = level(&[]);
    assert!(a > 0.1 && b < 1e-3 && (c - a).abs() < 0.01 && d < 1e-4, "{a} {b} {c} {d}");
    // The wheel says how much of it, and is down.
    let via = board().via(0).expect("a second source");
    let [a, ..] = level(&[(via, source::WHEEL as f32)]);
    assert!(a < 1e-4, "{a}");
}

/// A state of one's own can be taken away again, and may be anything.
#[test]
fn any_state_can_be_given_while_it_plays() {
    let mut p = synth(RATE, &with(&[(osc(0, knob::TABLE), 0.0), (osc(0, knob::POSITION), 1.0)]));
    let desk = p.takes_state().unwrap();
    let level = |p: &mut WavetableSynth, notes: &[NoteEvent]| {
        let [l, _] = play(p, 20_000, notes, &[256]);
        [1.0, 3.0].map(|h| 4.0 * at(&l[3_000..3_000 + 16_384], h * hz(57), 48e3))
    };
    assert!(level(&mut p, &[on(0, 57)])[0] > 0.3, "with none there is something plain");
    desk.put_state(Some(&two_waves().to_bytes()));
    let [first, third] = level(&mut p, &[]);
    assert!(first < 0.01 && (third - 1.0).abs() < 0.01, "{first} {third}");
    desk.put_state(Some(b"WTB1nonsense, all of it"));
    assert!(level(&mut p, &[])[0] > 0.3);
    desk.put_state(None);
    assert!(level(&mut p, &[])[0] > 0.3);
    // A stroke after a stroke does not go quiet in between.
    let mut own = two_waves();
    desk.put_state(Some(&own.to_bytes()));
    play(&mut p, 4_096, &[], &[256]);
    let mut out = Vec::new();
    for k in 0..40 {
        let mut table = own.tables[0].as_deref().unwrap().clone();
        let mut wave = table.keys[1].wave.samples();
        waves::line(&mut wave, (0.0, 0.0), (0.02 * k as f32 / 40.0, 0.1));
        table.set(1, Wave::of(&wave));
        own.tables[0] = Some(Arc::new(table));
        desk.put_state(Some(&own.to_bytes()));
        out.extend(play(&mut p, 512, &[], &[256])[0].iter());
    }
    let least = out.chunks(1_024).map(rms).fold(1.0, f32::min);
    assert!(least > 0.1, "{least}");
    assert_eq!(Between::default(), Between::Fade);
}

#[test]
fn the_sub_and_the_noise_are_heard_where_they_are_led() {
    let quiet = with(&[(osc(0, knob::LEVEL), 0.0)]);
    let alone = |more: &[(u32, f32)]| {
        let sets = [&quiet[..], more].concat();
        play(&mut synth(RATE, &sets), 48_000, &[on(0, 57)], &[512])
    };
    let [l, _] = alone(&[(params::SUB, 1.0), (params::SUB + sub::OCTAVE, -1.0)]);
    assert!(cents_off(&l[8_000..40_000], hz(45), 48e3).abs() < 1.0);
    let noise = [(params::NOISE, 1.0), (params::NOISE + hiss::WIDTH, 1.0)];
    let [l, r] = alone(&noise);
    let both: f32 = l.iter().zip(&r).map(|(a, b)| a * b).sum::<f32>();
    let one: f32 = l.iter().map(|a| a * a).sum::<f32>();
    assert!(one > 10.0 && both.abs() < 0.1 * one, "the two sides have nothing in common");
    // Through a filter that lets nothing by, or past it.
    let shut = filtered(Kind::Low24, 20.0, 0.0);
    let to = |more: &[(u32, f32)]| rms(&alone(&[&noise[..], &shut, more].concat())[0]);
    let past = to(&[(params::NOISE + hiss::PAST, 1.0)]);
    assert!(to(&[]) < 0.04 * past, "{} {past}", to(&[]));
}

#[test]
fn a_string_is_plucked_again_by_every_note_of_a_line_in_mono() {
    let sets = with(&[
        module(Module::Pluck),
        (osc(0, knob::DECAY), 0.3), // rings for about a third of a second
        (params::PLAY, 1.0),
    ]);
    let events = [on(0, 57), on(96_000, 60), off(96_100, 57)];
    let [l, _] = play(&mut synth(RATE, &sets), 120_000, &events, &[256]);
    let first = peak(&l[..20_000]);
    let second = peak(&l[96_000..116_000]);
    assert!(first > 0.02, "{first}");
    assert!(second > 0.25 * first, "the second note: {second}, the first: {first}");
}
