//! **The multiband compressor**, measured: that the bands add up, that each is
//! turned as far as its lines say and as fast as its knobs say, and that a
//! steady note stays one.

use applause_dsp_shared as _;

mod measure;

use applause_dsp::effects::multiband::law::Law;
use applause_dsp::effects::multiband::{param, Field as F, Multiband as M};
use applause_plugin::{BuiltinId, Plugin};
use measure::*;

fn multiband(sets: &[(u32, f32)]) -> Box<dyn Plugin> {
    ready(BuiltinId::Multiband, sets)
}

/// Every band's `field` at `v`.
fn all(field: F, v: f32) -> impl Iterator<Item = (u32, f32)> {
    (0..4).map(move |b| (param(b, field), v))
}

/// Nothing turned either way.
fn neutral() -> Vec<(u32, f32)> {
    all(F::DownRatio, 1.0).collect()
}

#[test]
fn with_nothing_turned_it_is_flat_and_so_is_any_share_of_the_dry() {
    let hz: Vec<f32> = (0..60).map(|k| 20.0 * 1.12f32.powi(k)).collect();
    for four in [0.0, 1.0] {
        for mix in [100.0, 50.0, 0.0] {
            let sets = [
                neutral(),
                vec![(M::BANDS, four), (M::MIX, mix), (M::CROSS[0], 90.0)],
            ]
            .concat();
            let is = response(&mut *multiband(&sets), &hz);
            let worst = is.iter().fold(0.0f32, |m, x| m.max(x.abs()));
            println!("bands {four}, mix {mix}: flat to {worst:.4} dB");
            assert!(worst < 0.01, "{worst}");
        }
    }
}

/// What a tone comes out at against what it went in at, once it has settled.
fn change(sets: &[(u32, f32)], hz: f32, level: f32) -> f32 {
    let mut p = multiband(sets);
    let x = tone(hz, 10f32.powf(level / 20.0), 96_000);
    let (mut l, mut r) = (x.clone(), x);
    play(&mut *p, &mut l, &mut r);
    db(at(&l[72_000..], hz)) - level
}

#[test]
fn a_band_is_turned_as_far_as_its_lines_say() {
    for average in [0.0, 1.0] {
        for knee in [0.0, 12.0] {
            let law = Law {
                down_from: -20.0,
                down_ratio: 4.0,
                up_from: -40.0,
                up_ratio: 3.0,
                knee,
                most: 15.0,
                floor: -72.0,
            };
            let mut sets = neutral();
            // Far enough from the neighbours that all of it is in this band.
            sets.extend([(M::CROSS[0], 60.0), (M::CROSS[1], 7_000.0)]);
            sets.extend([
                (param(1, F::DownFrom), law.down_from),
                (param(1, F::DownRatio), law.down_ratio),
                (param(1, F::UpFrom), law.up_from),
                (param(1, F::UpRatio), law.up_ratio),
                (M::KNEE, knee),
                (M::MOST, law.most),
                (M::QUIET, law.floor),
                (M::READS, average),
            ]);
            let mut worst = 0.0f32;
            for k in 0..=26 {
                let level = -78.0 + 3.0 * k as f32;
                let off = change(&sets, 620.0, level) - law.change(level);
                worst = worst.max(off.abs());
            }
            println!("average {average}, knee {knee}: within {worst:.3} dB of the lines");
            assert!(worst < 0.1, "{worst}");
        }
    }
}

/// How long the gain takes to do 63% of what it does, in ms, once the level of
/// a tone has changed from `a` to `b` dB.
fn takes(sets: &[(u32, f32)], hz: f32, a: f32, b: f32) -> f32 {
    let mut p = multiband(sets);
    let n = 48_000;
    let lin = |db: f32| 10f32.powf(db / 20.0);
    let x: Vec<f32> = tone(hz, 1.0, 3 * n)
        .iter()
        .enumerate()
        .map(|(k, x)| x * lin(if k < n { a } else { b }))
        .collect();
    let (mut l, mut r) = (x.clone(), x.clone());
    play(&mut *p, &mut l, &mut r);
    // The bands are turned in phase, so it is read off whole periods.
    let each = (48_000.0 / hz).round() as usize;
    let gain = |k: usize| db(rms(&l[k..k + each]) / rms(&x[k..k + each]));
    let (from, to) = (gain(n - 2 * each), gain(3 * n - 2 * each));
    let part = |k: usize| (gain(k) - from) / (to - from);
    let k = (n..3 * n - each).rfind(|k| part(*k) < 0.632).unwrap();
    // The middle of the period it was read off.
    (k + each / 2 - n) as f32 / 48.0
}

#[test]
fn attack_and_release_take_as_long_as_they_say() {
    for (attack, release) in [(10.0, 100.0), (30.0, 300.0), (3.0, 50.0)] {
        let mut sets = neutral();
        sets.extend([
            (M::KNEE, 0.0),
            (param(1, F::DownFrom), -30.0),
            (param(1, F::DownRatio), 4.0),
            (param(1, F::UpFrom), -40.0),
            (param(1, F::UpRatio), 4.0),
            (param(1, F::Attack), attack),
            (param(1, F::Release), release),
        ]);
        let near = |is: f32, want: f32| {
            println!("{is:.1} ms for {want}");
            // And up to a hold of five milliseconds, and the period it is read
            // over.
            assert!(
                is > want * 0.9 - 1.0 && is < want * 1.1 + 6.5,
                "{is} for {want}"
            );
        };
        // Down from the upper line, and back; and the same at the lower.
        near(takes(&sets, 800.0, -32.0, -10.0), attack);
        near(takes(&sets, 800.0, -10.0, -32.0), release);
        near(takes(&sets, 800.0, -56.0, -38.0), attack);
        near(takes(&sets, 800.0, -38.0, -56.0), release);
        // All of them together, by one knob.
        let twice = [&sets[..], &[(M::TIME, 2.0)]].concat();
        near(takes(&twice, 800.0, -32.0, -10.0), attack * 2.0);
    }
}

#[test]
fn a_steady_note_is_not_bent() {
    for average in [0.0, 1.0] {
        for hz in [40.0, 50.0, 200.0, 5_000.0] {
            let mut sets: Vec<_> = all(F::DownFrom, -30.0).collect();
            sets.extend(all(F::DownRatio, 8.0));
            sets.extend(all(F::Attack, 5.0));
            sets.extend(all(F::Release, 60.0));
            sets.push((M::READS, average));
            let mut p = multiband(&sets);
            let x = tone(hz, 0.7, 48_000 * 3);
            let (mut l, mut r) = (x.clone(), x);
            play(&mut *p, &mut l, &mut r);
            let l = &l[96_000..];
            let over: f32 = (2..=6)
                .filter(|k| hz * *k as f32 <= 20_000.0)
                .map(|k| at(l, hz * k as f32).powi(2))
                .sum();
            let d = over.sqrt() / at(l, hz);
            println!("{hz} Hz, average {average}: {:.4} %", 100.0 * d);
            assert!(d < 0.004 + 0.004 * average, "{hz}: {d}");
        }
    }
}

#[test]
fn one_band_is_heard_alone_and_one_can_be_left_out() {
    let hz = [60.0, 700.0, 9_000.0];
    for band in 0..3 {
        let alone = [neutral(), vec![(param(band, F::Alone), 1.0)]].concat();
        let muted = [neutral(), vec![(param(band, F::Muted), 1.0)]].concat();
        let alone = response(&mut *multiband(&alone), &hz);
        let muted = response(&mut *multiband(&muted), &hz);
        for k in 0..3 {
            let (on, off) = if k == band {
                (&alone, &muted)
            } else {
                (&muted, &alone)
            };
            assert!(on[k].abs() < 0.5, "{band}, {k}: {}", on[k]);
            assert!(off[k] < -25.0, "{band}, {k}: {}", off[k]);
        }
    }
}

#[test]
fn over_the_top_leaves_a_sound_all_but_one_level() {
    let presets = applause_dsp::shelf::presets(BuiltinId::Multiband);
    let sets = &presets
        .iter()
        .find(|p| p.name == "Over the top")
        .unwrap()
        .sets;
    // Three notes, one in each band, as loud as music is and then far quieter.
    let after = |level: f32| {
        let mut p = multiband(sets);
        let notes = [(60.0, 0.4), (600.0, 0.25), (7_000.0, 0.08)];
        let all = notes.map(|(hz, x)| tone(hz, x * 10f32.powf(level / 20.0), 96_000));
        let mut l: Vec<f32> = (0..96_000)
            .map(|k| all.iter().map(|x| x[k]).sum())
            .collect();
        let mut r = l.clone();
        play(&mut *p, &mut l, &mut r);
        notes.map(|(hz, x)| db(at(&l[72_000..], hz) / x))
    };
    let (loud, quiet) = (after(0.0), after(-24.0));
    println!("out against in: {loud:.1?} dB; from 24 dB further down: {quiet:.1?}");
    for (loud, quiet) in loud.iter().zip(quiet) {
        let left = loud - quiet;
        assert!(left > 0.0 && left < 9.0, "24 dB became {left}");
    }
}

#[test]
fn both_sides_are_turned_together_and_the_picture_does_not_lean() {
    let mut sets: Vec<_> = all(F::DownFrom, -40.0).collect();
    sets.extend(all(F::DownRatio, 10.0));
    let leans = |link: f32| {
        let sets = [&sets[..], &[(M::LINK, link)]].concat();
        let mut p = multiband(&sets);
        let (mut l, mut r) = (tone(500.0, 0.5, 96_000), tone(500.0, 0.05, 96_000));
        play(&mut *p, &mut l, &mut r);
        db(at(&l[72_000..], 500.0) / at(&r[72_000..], 500.0))
    };
    assert!((leans(100.0) - 20.0).abs() < 0.01, "{}", leans(100.0));
    assert!(leans(0.0) < 5.0, "{}", leans(0.0));
}

#[test]
fn a_key_works_the_bands_it_is_in_and_no_others() {
    let mut sets: Vec<_> = all(F::DownFrom, -40.0).collect();
    sets.extend(all(F::DownRatio, 10.0));
    let mut p = multiband(&sets);
    let key = tone(60.0, 0.5, 48_000);
    let (low, high) = (tone(70.0, 0.01, 48_000), tone(6_000.0, 0.01, 48_000));
    let mut l: Vec<f32> = low.iter().zip(&high).map(|(a, b)| a + b).collect();
    let mut r = l.clone();
    for (k, key) in key.chunks(256).enumerate() {
        let to = (k * 256 + 256).min(l.len());
        p.set_sidechain(key);
        p.process(&mut l[k * 256..to], &mut r[k * 256..to], &[]);
    }
    let turned = |hz: f32| db(at(&l[24_000..], hz) / 0.01);
    assert!(turned(70.0) < -20.0, "{}", turned(70.0));
    assert!(turned(6_000.0) > -1.0, "{}", turned(6_000.0));
}

fn busy() -> Vec<(u32, f32)> {
    let mut sets: Vec<_> = all(F::DownFrom, -30.0).collect();
    sets.extend(all(F::DownRatio, 10.0));
    sets.extend(all(F::UpFrom, -35.0));
    sets.extend(all(F::UpRatio, 4.0));
    sets.extend([(M::BANDS, 1.0), (M::LINK, 50.0)]);
    sets
}

fn music(n: usize) -> [Vec<f32>; 2] {
    let hiss = noise(n, 1.0);
    let one = |k: usize, shift: f32| {
        let t = k as f32 / RATE;
        let beat = (t * 2.0).fract();
        let kick = (std::f32::consts::TAU * 50.0 * beat).sin() * (-beat * 12.0).exp() * 0.7;
        let hat = hiss[k] * (-(t * 8.0).fract() * 9.0).exp() * 0.2;
        let tune = (std::f32::consts::TAU * (330.0 + shift) * t).sin() * 0.15;
        kick + hat + tune
    };
    [0.0, 3.0].map(|shift| (0..n).map(|k| one(k, shift)).collect())
}

#[test]
fn a_block_of_any_size_is_the_same_sound() {
    let [mut x, mut y] = music(96_000);
    // And a silence that it goes to sleep in.
    for x in [&mut x, &mut y] {
        x[33_333..88_888].fill(0.0);
    }
    let run = |sizes: &[usize]| {
        let mut p = multiband(&busy());
        let (mut l, mut r) = (x.clone(), y.clone());
        let (mut from, mut k) = (0, 0);
        while from < l.len() {
            for (at, id, v) in [
                (12_288, M::CROSS[1], 900.0),
                (19_968, param(1, F::DownFrom), -50.0),
                (20_480, M::BANDS, 0.0),
                (30_720, M::OUTPUT, -6.0),
                (86_016, M::OUTPUT, 3.0),
            ] {
                if from == at {
                    p.turn(id, v);
                }
            }
            let to = (from + sizes[k % sizes.len()]).min(l.len());
            let to = to.min((from / 256 + 1) * 256);
            p.process(&mut l[from..to], &mut r[from..to], &[]);
            (from, k) = (to, k + 1);
        }
        [l, r].concat()
    };
    let whole = run(&[256]);
    for sizes in [&[1][..], &[7, 64, 1, 100], &[37]] {
        let other = run(sizes);
        let off = whole
            .iter()
            .zip(&other)
            .fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
        assert!(off == 0.0, "{sizes:?}: {off}");
    }
}

#[test]
fn turning_a_knob_does_not_click() {
    let sharp = |id: u32, v: f32| {
        let mut p = multiband(&busy());
        let x = tone(200.0, 0.3, 48_000);
        let (mut l, mut r) = (x.clone(), x);
        play(&mut *p, &mut l[..24_064], &mut r[..24_064]);
        p.turn(id, v);
        play(&mut *p, &mut l[24_064..], &mut r[24_064..]);
        let loud = (peak(&l[12_000..]) / peak(&l[12_000..24_000])).max(1.0);
        bend(&l[12_000..]) - 1.5 * loud * bend(&l[12_000..24_000])
    };
    for (id, v) in [
        (M::INPUT, 12.0),
        (M::OUTPUT, -20.0),
        (M::DEPTH, 0.0),
        (M::MIX, 0.0),
        (M::BANDS, 0.0),
        (M::READS, 1.0),
        (M::KNEE, 24.0),
        (M::CROSS[0], 400.0),
        (M::CROSS[1], 300.0),
        (param(1, F::DownFrom), 0.0),
        (param(1, F::Gain), 12.0),
        (param(0, F::Muted), 1.0),
        (param(0, F::Alone), 1.0),
        (param(1, F::Bypassed), 1.0),
    ] {
        let by = sharp(id, v);
        assert!(by < 2e-3, "{id} to {v}: a corner of {by}");
    }
}

#[test]
fn silence_stays_silence_and_everything_ends() {
    let mut p = multiband(&busy());
    let (mut l, mut r) = (vec![0.0; 4_800], vec![0.0; 4_800]);
    play(&mut *p, &mut l, &mut r);
    assert_eq!(peak(&l), 0.0);
    let [mut l, mut r] = music(24_000);
    play(&mut *p, &mut l, &mut r);
    let (mut l, mut r) = (vec![0.0; 480_000], vec![0.0; 480_000]);
    play(&mut *p, &mut l, &mut r);
    assert!(peak(&l[48_000..]) < 1e-5, "{}", peak(&l[48_000..]));
    assert_eq!(peak(&l[384_000..]).max(peak(&r[384_000..])), 0.0);
}

#[test]
fn what_it_costs() {
    let [x, _] = music(96_000);
    for (name, sets, x) in [
        ("three bands", vec![], &x),
        ("four, up and down", busy(), &x),
        ("silence", vec![], &vec![0.0; 48_000]),
    ] {
        let mut p = multiband(&sets);
        let (took, slow) = paced(&mut *p, x);
        println!(
            "{name}: {took:.1} ns a sample, {:.2} % of a core ({slow:.2})",
            took * 48e-4
        );
        assert!(took < 260.0 * slow, "{name}: {took}");
    }
}
