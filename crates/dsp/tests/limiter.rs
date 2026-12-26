//! **The limiter**, measured: that nothing gets over its ceiling, between the
//! samples either, that what is under it comes out as it went in, and what its
//! characters do to a sound that is.

use applause_dsp_shared as _;

mod measure;

use applause_dsp::effects::limiter::{Limiter as L, WIDTH};
use applause_dsp::LoudnessMeter;
use applause_plugin::{BuiltinId, Plugin};
use measure::*;

const RATES: [f32; 6] = [44_100.0, 48_000.0, 88_200.0, 96_000.0, 176_400.0, 192_000.0];

fn limiter(sr: f32, sets: &[(u32, f32)]) -> Box<dyn Plugin> {
    let mut p = applause_dsp::make(BuiltinId::Limiter);
    p.prepare(sr, 512);
    for &(id, v) in sets {
        p.set_param(id, v);
    }
    p
}

/// Silence after everything, so that no sound ends where the listening does.
const AFTER: usize = 400;

/// `x` through it, with the latency cut off the front.
fn through(p: &mut dyn Plugin, x: [&[f32]; 2]) -> [Vec<f32>; 2] {
    let late = p.latency() as usize;
    let mut out = x.map(|x| [x, &vec![0.0; late + AFTER]].concat());
    let [l, r] = &mut out;
    play(p, l, r);
    out.map(|x| x[late..].to_vec())
}

/// The highest a line drawn through `x` goes: thirty-two times the rate by a
/// sinc a hundred and twenty-eight samples long under a window of its own, which
/// shares nothing with what the limiter measures by.
fn true_peak(x: &[f32]) -> f32 {
    const TIMES: usize = 32;
    const REACH: isize = 64;
    use std::f64::consts::PI;
    let most = peak(x);
    let table: Vec<Vec<f32>> = (0..TIMES)
        .map(|p| {
            let row = |k: isize| {
                let t = k as f64 - p as f64 / TIMES as f64;
                let a = PI * t / REACH as f64;
                let window = match t.abs() < REACH as f64 {
                    true => {
                        0.358_75
                            + 0.488_29 * a.cos()
                            + 0.141_28 * (2.0 * a).cos()
                            + 0.011_68 * (3.0 * a).cos()
                    }
                    false => 0.0,
                };
                let line = if t.abs() < 1e-12 {
                    1.0
                } else {
                    (PI * t).sin() / (PI * t)
                };
                (line * window) as f32
            };
            (1 - REACH..=REACH).map(row).collect()
        })
        .collect();
    let at = |k: isize| x.get(k as usize).copied().unwrap_or(0.0);
    let mut top = most;
    for n in 0..x.len() as isize {
        // Only where it could be higher than the samples are.
        if at(n).abs().max(at(n + 1).abs()) < 0.4 * most {
            continue;
        }
        let near: Vec<f32> = (n + 1 - REACH..=n + REACH).map(at).collect();
        for row in &table[1..] {
            let y: f32 = row.iter().zip(&near).map(|(h, x)| h * x).sum();
            top = top.max(y.abs());
        }
    }
    top
}

/// A bar of a drum kit, made here: a kick with a click, a snare, and hats.
fn drums(sr: f32, seconds: f32) -> Vec<f32> {
    let n = (sr * seconds) as usize;
    let hiss = noise(n, 1.0);
    let mut last = 0.0;
    (0..n)
        .map(|k| {
            let t = k as f32 / sr;
            let since = |every: f32, from: f32| (t - from).rem_euclid(every);
            let kick = since(0.5, 0.0);
            let turns = 45.0 * kick + 6.0 * (1.0 - (-kick * 40.0).exp());
            let mut y = 0.9 * (std::f32::consts::TAU * turns).sin() * (-kick * 7.0).exp();
            let snare = since(1.0, 0.5);
            if t >= 0.5 {
                y += 0.6 * hiss[k] * (-snare * 18.0).exp();
                y += 0.4 * (std::f32::consts::TAU * 190.0 * snare).sin() * (-snare * 14.0).exp();
            }
            let hat = since(0.125, 0.0);
            let bright = hiss[k] - last;
            last = hiss[k];
            y + 0.15 * bright * (-hat * 60.0).exp()
        })
        .collect()
}

fn square(sr: f32, hz: f32, level: f32, n: usize) -> Vec<f32> {
    let side = |k: usize| (k as f32 * hz / sr).fract() < 0.5;
    (0..n)
        .map(|k| if side(k) { level } else { -level })
        .collect()
}

fn sine(sr: f32, hz: f32, level: f32, n: usize) -> Vec<f32> {
    let w = std::f64::consts::TAU * f64::from(hz) / f64::from(sr);
    (0..n)
        .map(|k| level * (w * k as f64).sin() as f32)
        .collect()
}

fn bursts(sr: f32, n: usize) -> Vec<f32> {
    let hiss = noise(n, 1.0);
    let each = (sr * 0.03) as usize;
    let on = |k: usize| k / each % 3 == 1;
    (0..n)
        .map(|k| if on(k) { hiss[k] } else { 0.05 * hiss[k] })
        .collect()
}

/// What it is tried with: everything that goes higher between the samples than
/// at them, or arrives without warning.
fn trials(sr: f32) -> Vec<(String, Vec<f32>)> {
    let n = (sr * 0.12) as usize;
    let mut out = vec![
        ("drums".into(), drums(sr, 0.6)),
        ("noise in bursts".into(), bursts(sr, n)),
    ];
    for hz in [100.0, 997.0, 7_350.0] {
        out.push((format!("a square at {hz}"), square(sr, hz, 1.0, n)));
    }
    for part in [0.24999, 0.45, 0.47, 0.49] {
        out.push((
            format!("a tone at {part} of the rate"),
            sine(sr, part * sr, 1.0, n),
        ));
    }
    let mut one = vec![0.0; n];
    for k in (500..n).step_by(3_001) {
        // As high between two samples as four in a row can make it.
        (one[k], one[k + 1], one[k + 2], one[k + 3]) = (-0.7, 1.0, 1.0, -0.7);
    }
    out.push(("four samples".into(), one));
    out
}

#[test]
fn nothing_gets_over_the_ceiling_between_the_samples_either() {
    let ways: [&[(u32, f32)]; 6] = [
        &[],
        &[(L::CHARACTER, 1.0), (L::LINK, 0.0)],
        &[(L::CHARACTER, 2.0)],
        &[
            (L::CHARACTER, 2.0),
            (L::AHEAD, 0.5),
            (L::AUTO, 0.0),
            (L::RELEASE, 5.0),
        ],
        &[(L::AHEAD, 1.0), (L::AUTO, 0.0), (L::RELEASE, 5.0)],
        &[(L::CLIP, 1.0), (L::CLIP_OVER, 1.0), (L::CHARACTER, 1.0)],
    ];
    // The worst of each sound and way over all the rates.
    let mut worst: Vec<(String, [f32; 6])> = Vec::new();
    for sr in RATES {
        for (k, (name, x)) in trials(sr).into_iter().enumerate() {
            if sr == RATES[0] {
                worst.push((name.clone(), [-99.0; 6]));
            }
            let other: Vec<f32> = x.iter().map(|x| -0.6 * x).collect();
            for (w, way) in ways.iter().enumerate() {
                let sets = [&[(L::GAIN, 12.0), (L::CEILING, -1.0)], *way].concat();
                let out = through(&mut *limiter(sr, &sets), [&x, &other]);
                let ceiling = 10f32.powf(-1.0 / 20.0);
                for side in &out {
                    let most = peak(side);
                    assert!(most <= ceiling, "{name}, {sr}, {w}: a sample at {most}");
                }
                let over = db(true_peak(&out[0]).max(true_peak(&out[1]))) + 1.0;
                worst[k].1[w] = worst[k].1[w].max(over);
            }
        }
    }
    for (name, over) in &worst {
        println!("{name:>28}: {}", over.map(|x| format!("{x:+.3}")).join(" "));
        for (way, over) in over.iter().enumerate() {
            // A soft clip puts something back above what it is measured by, and
            // a tone a hundredth under half the rate is hardly there to be.
            let most = match (way, name.contains("0.49")) {
                (5, _) => 0.4,
                (_, true) => 0.45,
                _ => 0.17,
            };
            assert!(*over < most, "{name}, way {way}: {over} dB over");
            // And it is turned down no further than that takes.
            assert!(*over > -0.2, "{name}, way {way}: {over} dB under");
        }
    }
}

/// Harmonics of `hz` in `x`, as a share of it.
fn distortion(x: &[f32], hz: f32) -> f32 {
    let over: f32 = (2..=9).map(|k| at(x, hz * k as f32).powi(2)).sum();
    over.sqrt() / at(x, hz)
}

#[test]
fn what_is_under_the_ceiling_comes_out_as_it_went_in_to_the_bit() {
    for sr in RATES {
        let n = sr as usize;
        let x: Vec<f32> = drums(sr, 1.0).iter().map(|x| x * 0.4).collect();
        let y: Vec<f32> = noise(n, 0.35);
        let most = true_peak(&x).max(true_peak(&y));
        assert!((0.6..0.89).contains(&most), "{most}");
        for way in [&[][..], &[(L::CHARACTER, 2.0), (L::LINK, 30.0)]] {
            let mut p = limiter(sr, way);
            // Told or not, it is the same.
            let watch = p.watch().unwrap();
            watch.look(true, 0);
            let [l, r] = through(&mut *p, [&x, &y]);
            assert!(l[..n].iter().zip(&x).all(|(a, b)| a == b), "{sr}");
            assert!(r[..n].iter().zip(&y).all(|(a, b)| a == b), "{sr}");
        }
    }
}

#[test]
fn after_a_peak_it_comes_back_to_exactly_that() {
    let mut x: Vec<f32> = noise(480_000, 0.2);
    x[1_000] = 3.0;
    for character in 0..3 {
        let mut p = limiter(48_000.0, &[(L::CHARACTER, character as f32)]);
        let [l, _] = through(&mut *p, [&x, &x]);
        let same = |from: usize, to: usize| (from..to).all(|k| l[k] == x[k]);
        assert!(same(0, 700), "{character}");
        assert!(!same(700, 5_000), "{character}");
        assert!(same(450_000, 480_000), "{character}");
    }
}

#[test]
fn what_is_taken_and_what_is_left_are_what_went_in() {
    let x = drums(48_000.0, 1.0);
    let y: Vec<f32> = x.iter().rev().copied().collect();
    let sets = [(L::GAIN, 8.0), (L::CLIP, 1.0)];
    let of = |more: &[(u32, f32)]| {
        let sets = [&sets[..], more].concat();
        through(&mut *limiter(48_000.0, &sets), [&x, &y])
    };
    let (left, taken) = (of(&[]), of(&[(L::LISTEN, 1.0)]));
    let matched = of(&[(L::MATCH, 1.0)]);
    let gain = 10f32.powf(8.0 / 20.0);
    for (side, x) in [&x, &y].into_iter().enumerate() {
        for k in 0..x.len() {
            let sum = left[side][k] + taken[side][k];
            assert!((sum - gain * x[k]).abs() < 1e-5, "{k}: {sum}");
            assert!(
                (matched[side][k] * gain - left[side][k]).abs() < 1e-5,
                "{k}"
            );
        }
    }
}

#[test]
fn the_picture_does_not_lean_unless_it_is_asked_to() {
    let (x, y) = (tone(500.0, 1.0, 48_000), tone(500.0, 0.1, 48_000));
    let leans = |link: f32| {
        let sets = [(L::GAIN, 9.0), (L::LINK, link)];
        let [l, r] = through(&mut *limiter(48_000.0, &sets), [&x, &y]);
        db(at(&l[24_000..44_000], 500.0) / at(&r[24_000..44_000], 500.0))
    };
    assert!((leans(100.0) - 20.0).abs() < 0.001, "{}", leans(100.0));
    assert!((leans(0.0) - 10.0).abs() < 0.1, "{}", leans(0.0));
}

#[test]
fn a_knob_that_is_turned_does_not_click() {
    let n = 48_000;
    let x = tone(300.0, 0.9, n);
    for (id, from, to) in [
        (L::GAIN, 0.0, 12.0),
        (L::GAIN, 12.0, -12.0),
        (L::CEILING, -1.0, -12.0),
        (L::CEILING, -12.0, 0.0),
        (L::CHARACTER, 0.0, 2.0),
        (L::AHEAD, 5.0, 0.5),
        (L::AUTO, 1.0, 0.0),
        (L::LINK, 100.0, 0.0),
        (L::CLIP, 0.0, 1.0),
        (L::LISTEN, 0.0, 1.0),
        (L::MATCH, 0.0, 1.0),
    ] {
        let mut p = limiter(48_000.0, &[(L::GAIN, 6.0), (id, from)]);
        let (mut l, mut r) = (x.clone(), x.clone());
        play(&mut *p, &mut l[..24_064], &mut r[..24_064]);
        p.turn(id, to);
        play(&mut *p, &mut l[24_064..], &mut r[24_064..]);
        // No corner sharper than those of the same tone at the louder end.
        let still = bend(&l[12_000..24_000]).max(bend(&l[40_000..]));
        let most = bend(&l[12_000..]);
        assert!(
            most < 1.6 * still + 2e-3,
            "{id}, {from} to {to}: {most}, {still}"
        );
    }
}

#[test]
fn what_it_tells_is_what_is_heard() {
    let kit = drums(48_000.0, 6.0);
    let mut p = limiter(48_000.0, &[(L::GAIN, 9.0), (L::CEILING, -2.0)]);
    let watch = p.watch().unwrap();
    watch.look(true, 0);
    let (mut l, mut r) = (kit.clone(), kit.clone());
    let (mut seen, mut rows) = (0, Vec::new());
    for k in (0..l.len()).step_by(256) {
        let to = (k + 256).min(l.len());
        p.process(&mut l[k..to], &mut r[k..to], &[]);
        watch.read(&mut seen, |row| {
            rows.push(<[f32; WIDTH]>::try_from(row).unwrap())
        });
    }
    let mut meter = LoudnessMeter::new();
    meter.prepare(48_000.0);
    l.iter().zip(&r).for_each(|(l, r)| meter.push(*l, *r));
    let last = rows[rows.len() - 1];
    println!("{} readings, the last {last:.2?}", rows.len());
    assert!(rows.len() > 1_400);
    assert!(
        (last[5] - meter.lufs_short()).abs() < 0.3,
        "{}",
        meter.lufs_short()
    );
    assert!((last[6] - meter.lufs_integrated()).abs() < 0.2);
    // What went in at its loudest, and what came out.
    let top = |k: usize| rows.iter().fold(-99.0f32, |m, r| m.max(r[k]));
    assert!((top(0) - db(peak(&kit))).abs() < 0.1, "{}", top(0));
    assert!((top(1) - db(peak(&l))).abs() < 0.1, "{}", top(1));
    assert!((last[7] - db(true_peak(&l))).abs() < 0.1, "{}", last[7]);
    let down = rows.iter().fold(0.0f32, |m, r| m.min(r[2]));
    let over = db(true_peak(&kit)) + 9.0 + 2.0;
    assert!((down + over).abs() < 0.1, "{down} dB for {over}");
}

#[test]
fn what_is_not_a_number_is_gone_as_soon_as_it_is_not_fed_any_more() {
    let mut p = limiter(48_000.0, &[(L::GAIN, 24.0), (L::CLIP, 1.0)]);
    let mut x = noise(9_600, 0.5);
    (x[100], x[200], x[300]) = (f32::NAN, f32::INFINITY, -3e30);
    let [l, _] = through(&mut *p, [&x, &x]);
    assert!(l.iter().all(|x| x.is_finite() && x.abs() <= 0.8913));
    p.set_param(L::GAIN, f32::NAN);
    assert!(rms(&l[4_800..9_600]) > 0.3);
}

#[test]
fn it_is_as_late_as_it_says_whatever_it_is_set_to() {
    for sr in RATES {
        let first = limiter(sr, &[]).latency();
        println!("{sr}: {first} samples, {:.2} ms", first as f32 / sr * 1e3);
        for sets in [
            vec![],
            vec![(L::AHEAD, 0.5), (L::CHARACTER, 2.0)],
            vec![(L::CLIP, 1.0), (L::AHEAD, 2.0)],
        ] {
            let mut p = limiter(sr, &sets);
            assert_eq!(p.latency(), first);
            let (mut l, mut r) = (vec![0.0; 4_000], vec![0.0; 4_000]);
            (l[100], r[100]) = (2.0, 2.0);
            play(&mut *p, &mut l, &mut r);
            let most = (0..l.len()).max_by(|a, b| l[*a].abs().total_cmp(&l[*b].abs()));
            assert_eq!(most, Some(100 + first as usize), "{sr}, {sets:?}");
        }
    }
}

#[test]
fn a_block_of_any_size_is_the_same_sound() {
    let sets = [(L::GAIN, 9.0), (L::CLIP, 1.0), (L::LINK, 40.0)];
    let x = drums(48_000.0, 1.2);
    let y = bursts(48_000.0, x.len());
    let run = |sizes: &[usize]| {
        let mut p = limiter(48_000.0, &sets);
        let (mut l, mut r) = (x.clone(), y.clone());
        let (mut from, mut k) = (0, 0);
        while from < l.len() {
            // A turn of the knobs at the same sample whatever the blocks are.
            for (at, id, v) in [
                (12_288, L::GAIN, 14.0),
                (19_968, L::CHARACTER, 2.0),
                (20_480, L::AHEAD, 1.0),
                (21_504, L::CHARACTER, 1.0),
                (30_720, L::CEILING, -6.0),
                (38_400, L::CLIP, 0.0),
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
        let same = whole.iter().zip(&other).all(|(a, b)| a == b);
        assert!(same, "{sizes:?}");
    }
}

#[test]
fn a_bass_note_is_turned_down_and_not_bent() {
    for (character, most) in [(0, 0.0005), (1, 0.03), (2, 0.08)] {
        for auto in [0.0, 1.0] {
            let sets = [
                (L::GAIN, 6.0),
                (L::CHARACTER, character as f32),
                (L::AUTO, auto),
            ];
            let mut p = limiter(48_000.0, &sets);
            let x = tone(50.0, 0.9, 48_000 * 6);
            let [l, _] = through(&mut *p, [&x, &x]);
            let d = distortion(&l[48_000 * 5..48_000 * 6], 50.0);
            println!("{character}, auto {auto}: {:.4} % at 50 Hz", d * 100.0);
            assert!(d < most, "{character}: {d}");
        }
    }
}

/// How far down, in dB, a quiet tone goes with a loud peak, and how long until
/// it is within a decibel of what it was.
fn dip(sets: &[(u32, f32)]) -> (f32, f32) {
    let mut x = tone(1_000.0, 0.2, 96_000);
    let y = x.clone();
    for (k, x) in x[48_000..48_048].iter_mut().enumerate() {
        *x += 1.6 * (std::f32::consts::PI * k as f32 / 48.0).sin();
    }
    let mut p = limiter(48_000.0, sets);
    let [l, r] = through(&mut *p, [&x, &y]);
    let _ = l;
    let level = |k: usize| db(at(&r[k..k + 192], 1_000.0) / at(&y[k..k + 192], 1_000.0));
    let downs: Vec<f32> = (0..400).map(|k| level(47_000 + k * 48)).collect();
    let most = downs.iter().fold(0.0f32, |m, x| m.min(*x));
    let from = downs.iter().position(|x| *x < -1.0).unwrap();
    let to = downs.iter().rposition(|x| *x < -1.0).unwrap();
    (most, (to - from) as f32)
}

#[test]
fn the_characters_are_not_one_another() {
    let sr = 48_000.0;
    let kit = drums(sr, 8.0);
    let mut seen = Vec::new();
    for character in 0..3 {
        let sets = [(L::GAIN, 12.0), (L::CHARACTER, character as f32)];
        let mut p = limiter(sr, &sets);
        let [l, r] = through(&mut *p, [&kit, &kit]);
        let mut meter = LoudnessMeter::new();
        meter.prepare(sr);
        l.iter().zip(&r).for_each(|(l, r)| meter.push(*l, *r));
        let loud = meter.lufs_integrated();
        let (down, long) = dip(&[(L::CHARACTER, character as f32)]);
        println!(
            "{}: drums at {loud:.2} LUFS, a peak is a dip of {down:.1} dB and {long} ms",
            L::CHARACTERS[character]
        );
        seen.push((loud, long));
    }
    assert!(
        seen[2].0 > seen[1].0 + 0.5 && seen[1].0 > seen[0].0 + 0.5,
        "{seen:?}"
    );
    assert!(
        seen[0].1 > 2.0 * seen[1].1 && seen[1].1 > 2.0 * seen[2].1,
        "{seen:?}"
    );
}

#[test]
fn what_it_costs() {
    let x: Vec<f32> = drums(48_000.0, 2.0);
    let quiet: Vec<f32> = x.iter().map(|x| x * 0.1).collect();
    for (name, sets, x) in [
        ("limiting", vec![(L::GAIN, 9.0)], &x),
        (
            "limiting and clipping",
            vec![(L::GAIN, 9.0), (L::CLIP, 1.0)],
            &x,
        ),
        ("under the ceiling", vec![], &quiet),
        ("silence", vec![], &vec![0.0; 48_000]),
    ] {
        let mut p = limiter(48_000.0, &sets);
        let (took, slow) = paced(&mut *p, x);
        println!(
            "{name}: {took:.1} ns a sample, {:.2} % of a core ({slow:.2})",
            took * 48e-4
        );
        p.watch().unwrap().look(true, 0);
        let (took, _) = paced(&mut *p, x);
        println!("    watched: {took:.1} ns");
    }
}
