//! **What makes a sound moves things too** in the PolySynth: the oscillators,
//! the one underneath, the noise and a quick LFO are sources like an envelope.
//! That the tones which come of it are the ones there should be, that nothing
//! jumps when one is connected or let go of, and that whatever pushes whatever
//! stays within bounds.

use applause_dsp_shared as _;

use applause_dsp::synth::matrix::{Dest, Source};
use applause_dsp::synth::param;
use applause_plugin::{BuiltinId, NoteEvent, Plugin};

const RATE: f32 = 48_000.0;

fn synth(sets: &[(u32, f32)]) -> Box<dyn Plugin> {
    let mut p = applause_dsp::make(BuiltinId::PolySynth);
    p.prepare(RATE, 512);
    for &(id, v) in sets {
        p.set_param(id, v);
    }
    p
}

/// The filter out of the way, one sine, and the second oscillator another that
/// is not to be heard.
const SINES: [(u32, f32); 8] = [
    (param::CUTOFF, 20_000.0),
    (param::RESONANCE, 0.707),
    (param::SUSTAIN, 1.0),
    (param::LEVEL, 1.0),
    (param::ATTACK, 0.001),
    (param::WAVE, 0.0),
    (param::WAVE_2, 0.0),
    (param::OSC_LEVEL_2, 0.0),
];

fn slot(n: u32, from: Source, to: Dest, amount: f32) -> [(u32, f32); 3] {
    [
        (param::source(n), from as u8 as f32),
        (param::dest(n), to as u8 as f32),
        (param::amount(n), amount),
    ]
}

fn on(pitch: u8) -> NoteEvent {
    NoteEvent::On {
        frame: 0,
        pitch,
        velocity: 1.0,
        channel: 0,
    }
}

/// The left of `n` samples, in blocks of `size`.
fn play(p: &mut dyn Plugin, n: usize, notes: &[NoteEvent], size: usize) -> Vec<f32> {
    let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
    for (k, (l, r)) in l.chunks_mut(size).zip(r.chunks_mut(size)).enumerate() {
        p.process(l, r, if k == 0 { notes } else { &[] });
    }
    l
}

/// How much there is of `hz` in `x`, a tone of 1 being 1.
fn tone(x: &[f32], hz: f64) -> f64 {
    let n = x.len() as f64;
    let (mut re, mut im) = (0.0, 0.0);
    for (k, x) in x.iter().enumerate() {
        let k = k as f64;
        let window = 1.0 - (std::f64::consts::TAU * (k + 0.5) / n).cos();
        let t = std::f64::consts::TAU * hz * k / f64::from(RATE);
        re += f64::from(*x) * window * t.cos();
        im += f64::from(*x) * window * t.sin();
    }
    2.0 * re.hypot(im) / n
}

/// The A over middle C is 440 Hz, and the second oscillator this much higher.
const A: f64 = 440.0;
const SEVEN: (u32, f32) = (param::SEMI_2, 7.0);
fn fifth() -> f64 {
    A * (7.0f64 / 12.0).exp2()
}

/// The sound of the A after it has settled.
fn steady(sets: &[(u32, f32)]) -> Vec<f32> {
    let mut p = synth(sets);
    play(&mut *p, 48_000, &[on(69)], 256)[14_400..].to_vec()
}

#[test]
fn an_unheard_oscillator_on_the_volume_makes_the_tones_of_the_two_together() {
    let mut sets = SINES.to_vec();
    sets.push(SEVEN);
    let alone = tone(&steady(&sets), A);
    sets.extend(slot(0, Source::Osc2, Dest::Volume, 0.5));
    let x = steady(&sets);
    assert!((tone(&x, A) / alone - 1.0).abs() < 0.02);
    for hz in [fifth() - A, fifth() + A] {
        // Half of the half on either side.
        let part = tone(&x, hz) / alone;
        assert!((part - 0.25).abs() < 0.01, "{hz}: {part}");
    }
    assert!(tone(&x, fifth()) / alone < 0.002, "it is not heard itself");
}

/// The first few of what a sine is spread over that is pushed by another, `x`
/// radians far.
fn bessel(order: i32, x: f64) -> f64 {
    let steps = 2_000;
    let at = |k: i32| {
        let t = std::f64::consts::PI * (f64::from(k) + 0.5) / f64::from(steps);
        (f64::from(order) * t - x * t.sin()).cos()
    };
    (0..steps).map(at).sum::<f64>() / f64::from(steps)
}

#[test]
fn an_oscillator_on_the_phase_of_another_is_what_it_is_on_paper() {
    let mut sets = SINES.to_vec();
    sets.push(SEVEN);
    let alone = tone(&steady(&sets), A);
    for amount in [0.2f32, 0.35, 0.5] {
        let mut sets = sets.clone();
        sets.extend(slot(0, Source::Osc2, Dest::Phase, amount));
        let x = steady(&sets);
        let far = std::f64::consts::TAU * f64::from(Dest::Phase.reach(amount));
        for order in 0..4 {
            for side in [-1.0, 1.0] {
                let hz = (A + side * f64::from(order) * fifth()).abs();
                let (is, to_be) = (tone(&x, hz) / alone, bessel(order, far).abs());
                assert!(
                    (is - to_be).abs() < 0.02,
                    "{amount}, {hz} Hz: {is}, and not {to_be}"
                );
            }
        }
    }
}

#[test]
fn an_lfo_that_keeps_to_the_note_makes_the_same_tones_of_every_note() {
    let infos = synth(&[]).params();
    let ratio = infos.iter().find(|i| i.id == param::LFO_2_RATIO);
    let names = &ratio.expect("it has one").choices;
    let (three, _) = names.iter().find(|(_, n)| n == "3").expect("three times");
    let mut sets = SINES.to_vec();
    sets.extend([(param::LFO_2_SYNC, 2.0), (param::LFO_2_RATIO, *three)]);
    sets.extend(slot(0, Source::Lfo2, Dest::Volume, 0.6));
    for (pitch, hz) in [(57, 220.0), (69, 440.0), (76, 659.255)] {
        let mut p = synth(&sets);
        let x = &play(&mut *p, 48_000, &[on(pitch)], 256)[14_400..];
        let part = |of: f64| tone(x, of * hz) / tone(x, hz);
        assert!((part(2.0) - 0.3).abs() < 0.015, "{hz}: {}", part(2.0));
        assert!((part(4.0) - 0.3).abs() < 0.015, "{hz}: {}", part(4.0));
    }
}

#[test]
fn an_lfo_sounds_the_same_on_both_sides_of_where_it_is_taken_for_a_sound() {
    let of = |to: Dest, hz: f32| {
        let mut sets = SINES.to_vec();
        sets.extend([
            (param::WAVE, 1.0),
            (param::CUTOFF, 1_500.0),
            (param::LOW_CUT, 60.0),
            (param::OSC_LEVEL_2, 0.4),
            (param::SUB_LEVEL, 0.5),
            (param::NOISE, 0.5),
            (param::LFO_2_SYNC, param::TONE),
            (param::LFO_2_HZ, hz),
            (param::UNISON, 2.0),
            (param::DETUNE, 5.0),
        ]);
        sets.extend(slot(0, Source::Lfo2, to, 0.4));
        let mut p = synth(&sets);
        play(&mut *p, 24_000, &[on(45)], 256)
    };
    let power = |x: &mut dyn Iterator<Item = f32>| x.map(|x| x * x).sum::<f32>();
    for to in Dest::ALL {
        // What is a share of a spread cannot follow every sample, and does not.
        if matches!(to, Dest::Detune | Dest::Detune2) {
            continue;
        }
        let (slow, quick) = (of(to, 39.999), of(to, 40.0));
        let apart = &mut slow.iter().zip(&quick).map(|(a, b)| a - b);
        let part = (power(apart) / power(&mut slow.iter().copied())).sqrt();
        assert!(part < 0.05, "{}: {part}", to.name());
    }
}

#[test]
fn how_the_blocks_are_cut_makes_no_difference() {
    let mut sets = SINES.to_vec();
    sets.extend([
        SEVEN,
        (param::WAVE, 2.0),
        (param::OSC_LEVEL_2, 0.3),
        (param::UNISON, 3.0),
        (param::SPREAD, 0.6),
        (param::LFO_2_SYNC, param::TONE),
        (param::LFO_2_HZ, 130.0),
    ]);
    sets.extend(slot(0, Source::Osc2, Dest::Phase, 0.3));
    sets.extend(slot(1, Source::Osc1, Dest::Phase2, 0.2));
    sets.extend(slot(2, Source::Lfo2, Dest::Cutoff, -0.2));
    sets.extend(slot(3, Source::Noise, Dest::Pan, 0.2));
    sets.extend(slot(4, Source::Sub, Dest::Width, 0.4));
    let of = |size: usize| play(&mut *synth(&sets), 12_000, &[on(50)], size);
    let whole = of(256);
    for size in [1, 16, 37, 512] {
        assert!(of(size) == whole, "in blocks of {size}");
    }
}

/// The most the sound bends from one sample to the next.
fn sharpest(x: &[f32]) -> f32 {
    let bends = x.windows(3).map(|w| (w[0] - 2.0 * w[1] + w[2]).abs());
    bends.fold(0.0, f32::max)
}

#[test]
fn connecting_and_letting_go_do_not_click() {
    for (from, to) in [
        (Source::Osc2, Dest::Volume),
        (Source::Osc2, Dest::Phase),
        (Source::Osc1, Dest::Phase),
        (Source::Osc2, Dest::Cutoff),
        (Source::Sub, Dest::Pan),
        (Source::Sub, Dest::Level),
        (Source::Lfo2, Dest::Phase),
    ] {
        let mut sets = SINES.to_vec();
        sets.extend([SEVEN, (param::LFO_2_SYNC, param::TONE)]);
        sets.push((param::LFO_2_HZ, 300.0));
        // One that has nothing to do, so that it is the same engine throughout.
        sets.extend(slot(1, Source::Key, Dest::Drive, 0.001));
        let steady = {
            let mut with = sets.clone();
            with.extend(slot(0, from, to, 0.3));
            let mut p = synth(&with);
            sharpest(&play(&mut *p, 24_000, &[on(57)], 256)[4_800..])
        };
        let mut p = synth(&sets);
        let mut x = play(&mut *p, 9_600, &[on(57)], 256);
        for amount in [0.3, 0.0, 0.3] {
            for (id, v) in slot(0, from, to, amount) {
                p.set_param(id, v);
            }
            x.extend(play(&mut *p, 4_801, &[], 256));
        }
        // Another source, and another thing to move, at once.
        p.set_param(param::source(0), Source::Lfo2 as u8 as f32);
        x.extend(play(&mut *p, 4_801, &[], 256));
        p.set_param(param::dest(0), Dest::Volume as u8 as f32);
        x.extend(play(&mut *p, 4_801, &[], 256));
        let here = sharpest(&x[4_800..]);
        assert!(
            here < 2.0 * steady + 0.02,
            "{} on {}: {here} beside {steady}",
            from.name(),
            to.name()
        );
    }
}

#[test]
fn an_oscillator_that_pushes_itself_keeps_to_its_harmonics() {
    let alone = steady(&SINES);
    let (loud, whistle) = (tone(&alone, A), 23_990.0);
    for amount in [0.2, 0.3, 0.4] {
        let mut sets = SINES.to_vec();
        sets.extend(slot(0, Source::Osc1, Dest::Phase, amount));
        let x = steady(&sets);
        assert!(tone(&x, 2.0 * A) / loud > 0.05, "{amount}: it is brighter");
        for hz in [0.5 * A, 1.5 * A, 2.5 * A, 7_777.0, whistle] {
            let part = tone(&x, hz) / loud;
            assert!(part < 0.002, "{amount}, {hz} Hz: {part}");
        }
    }
}

#[test]
fn seven_copies_that_push_themselves_are_seven_of_one_that_does() {
    let sound = |copies: f32| {
        let mut sets = SINES.to_vec();
        sets.extend([
            (param::WAVE, 2.0),
            (param::UNISON, copies),
            (param::DETUNE, 0.0),
        ]);
        sets.extend(slot(0, Source::Osc1, Dest::Phase, 0.15));
        steady(&sets)
    };
    let (one, seven) = (sound(1.0), sound(7.0));
    // Each starts somewhere else, so that only what tones there are is the same.
    for hz in [A, 2.0 * A, 3.0 * A] {
        let (one, seven) = (tone(&one, hz), tone(&seven, hz));
        assert!(one > 0.01 && seven > 0.01 && seven < 3.0 * one, "{hz}");
    }
    assert!(tone(&seven, 1.5 * A) < 0.002);
}

/// The next of a row of numbers from 0 to 1 that look like chance.
fn next(seed: &mut u32) -> f32 {
    *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    (*seed >> 8) as f32 / (1 << 24) as f32
}

#[test]
fn whatever_pushes_whatever_nothing_runs_away() {
    let infos = synth(&[]).params();
    let mut seed = 7;
    for turn in 0..150 {
        let mut p = synth(&[]);
        let any = |seed: &mut u32, p: &mut dyn Plugin| {
            for i in &infos {
                if next(seed) < 0.3 && i.id != param::LEVEL {
                    p.set_param(i.id, i.min + (i.max - i.min) * next(seed));
                }
            }
            for n in 0..6 {
                let from = Source::ALL[(next(seed) * Source::COUNT as f32) as usize];
                let to = Dest::ALL[(next(seed) * Dest::COUNT as f32) as usize];
                for (id, v) in slot(n, from, to, 2.0 * next(seed) - 1.0) {
                    p.set_param(id, v);
                }
            }
        };
        any(&mut seed, &mut *p);
        for part in 0..4 {
            let notes = [on(30 + 20 * part), on(41 + 17 * part)];
            let x = play(&mut *p, 1_800, &notes, 128);
            let most = x.iter().fold(0.0f32, |a, x| a.max(x.abs()));
            assert!(x.iter().all(|x| x.is_finite()), "patch {turn}");
            assert!(most < 30.0, "patch {turn}: {most}");
            // And from any of them to any other while it sounds.
            any(&mut seed, &mut *p);
        }
    }
}
