use std::f64::consts::TAU;

use super::pair::{Bins, Lens};
use super::*;
use crate::parts::wide::Path;

const RATE: f32 = 48_000.0;

/// Numbers between −1 and 1 that look like nothing.
fn rough(seed: u32, long: usize) -> Vec<f32> {
    let mut x = seed.wrapping_mul(2_654_435_761) | 1;
    let mut next = || {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x as f32 / (1u64 << 31) as f32 - 1.0
    };
    (0..long).map(|_| next()).collect()
}

/// Sines at `hz`, each 0.1 loud.
fn sines(hz: &[f64], long: usize) -> Vec<f32> {
    let at = |i: usize, f: f64| (TAU * f * i as f64 / f64::from(RATE)).sin();
    (0..long)
        .map(|i| hz.iter().map(|&f| 0.1 * at(i, f)).sum::<f64>() as f32)
        .collect()
}

/// Noise that is struck at each of `hits` and dies away in 30 ms.
fn struck(hits: &[usize], long: usize) -> Vec<f32> {
    let noise = rough(7, long);
    (0..long)
        .map(|i| {
            let last = hits.iter().rev().find(|&&h| h <= i);
            last.map_or(0.0, |&h| {
                0.5 * noise[i] * (-((i - h) as f32) / 1440.0).exp()
            })
        })
        .collect()
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|x| x * x).sum::<f32>() / x.len() as f32).sqrt()
}

fn db(a: f32) -> f32 {
    20.0 * (a + 1e-12).log10()
}

/// How loud a sine at `hz` is in `x` about `at`, and at what angle.
fn partial(x: &[f32], at: usize, hz: f64) -> (f64, f64) {
    const N: usize = 4096;
    let (mut re, mut im) = (0.0, 0.0);
    for i in 0..N {
        let window = 0.5 - 0.5 * (TAU * i as f64 / N as f64).cos();
        let turn = TAU * hz * (at + i) as f64 / f64::from(RATE);
        re += window * f64::from(x[at + i]) * turn.cos();
        im += window * f64::from(x[at + i]) * turn.sin();
    }
    (re.hypot(im) * 4.0 / N as f64, im.atan2(re))
}

#[test]
fn as_long_as_it_was_it_is_the_same_to_the_bit() {
    let (l, r) = (rough(1, 30_000), rough(2, 30_000));
    let out = stretched(&[&l, &r], RATE, 30_000);
    assert!(out[0] == l && out[1] == r);
}

#[test]
fn hardly_longer_it_is_hardly_different() {
    // One sample more in two seconds of noise: what is not turned is a copy, up to where it
    // is nearer to one sample on.
    let x = rough(3, 96_000);
    let out = stretched(&[&x], RATE, 96_001).remove(0);
    let first = out.iter().zip(&x).take(30_000);
    let off: Vec<f32> = first.map(|(a, b)| a - b).collect();
    assert!(
        db(rms(&off) / rms(&x)) < -100.0,
        "{}",
        db(rms(&off) / rms(&x))
    );
}

#[test]
fn what_is_struck_is_found_to_the_millisecond() {
    let hits = [9_000, 21_133, 40_000, 47_777, 60_001];
    let mut x = struck(&hits, 72_000);
    let chord = sines(&[220.0, 277.2, 329.6], 72_000);
    x.iter_mut().zip(&chord).for_each(|(x, c)| *x += c);
    let found = hits::find(&[&x], RATE);
    // The chord begins with the recording, which is not a hit.
    assert_eq!(found.len(), hits.len(), "{found:?}");
    for (found, hit) in found.iter().zip(hits) {
        assert!(found.abs_diff(hit) < 48, "{found} for {hit}");
    }
}

#[test]
fn a_recording_that_begins_with_a_hit_still_does() {
    let x = &struck(&[9_000], 40_000)[9_000..];
    for ratio in [0.7, 1.4, 4.0] {
        let long = (x.len() as f64 * ratio) as usize;
        let out = stretched(&[x], RATE, long).remove(0);
        let off: Vec<f32> = (0..280).map(|i| out[i] - x[i]).collect();
        let off = db(rms(&off) / rms(&x[..280]));
        assert!(off < -60.0, "{ratio}: {off} dB of something else in it");
    }
}

#[test]
fn a_drum_is_found_among_the_pulses_of_a_bass() {
    let hits = [12_000, 24_300, 36_800];
    let mut x = struck(&hits, 48_000);
    // One pulse every 654 samples, each as sudden as a drum and a tenth as loud.
    for (i, x) in x.iter_mut().enumerate() {
        *x += 0.05 * (-((i % 654) as f32) / 60.0).exp();
    }
    let found = hits::find(&[&x], RATE);
    for hit in hits {
        let off = found.iter().map(|f| f.abs_diff(hit)).min();
        assert!(off < Some(48), "{hit} among {found:?}");
    }
}

/// The pulses of a bass at 55 Hz: all of its partials, each half as loud as if it had been a
/// saw's above 400 Hz.
fn bass(long: usize) -> Vec<f32> {
    let at = |i: usize, k: f64| (TAU * 55.0 * k * i as f64 / f64::from(RATE)).sin();
    let loud = |k: f64| 0.2 / k / (1.0 + (k * 55.0 / 400.0).powi(2));
    (0..long)
        .map(|i| {
            (1..60)
                .map(|k| loud(k.into()) * at(i, k.into()))
                .sum::<f64>() as f32
        })
        .collect()
}

#[test]
fn a_kick_is_placed_where_it_is_and_not_at_a_pulse_of_the_bass_under_it() {
    let hits = [9_000usize, 20_250, 31_600, 42_950, 54_300, 65_333];
    let mut x = bass(76_000);
    for hit in hits {
        let mut turns = 0.0;
        for (i, x) in x[hit..].iter_mut().enumerate() {
            let t = i as f64 / f64::from(RATE);
            turns += (48.0 + 130.0 * (-t / 0.025).exp()) / f64::from(RATE);
            *x += (0.8 * (TAU * turns).sin() * (-t / 0.09).exp()) as f32;
        }
    }
    let found = hits::find(&[&x], RATE);
    for hit in hits {
        let off = found.iter().map(|f| f.abs_diff(hit)).min();
        assert!(off < Some(48), "{hit} among {found:?}");
    }
}

#[test]
fn a_note_hardly_louder_than_the_chord_it_is_played_over_is_a_hit() {
    let hits = [15_000usize, 33_000, 51_000];
    let mut x = sines(&[110.0, 220.0, 277.2, 329.6, 440.0], 72_000);
    for (hit, hz) in hits.into_iter().zip([220.0, 293.7, 370.0]) {
        for (i, x) in x[hit..].iter_mut().take(12_000).enumerate() {
            let t = i as f64 / f64::from(RATE);
            let partial = |k: i32| (TAU * hz * f64::from(k) * t).sin() / f64::from(k);
            *x += (0.03 * (1..12).map(partial).sum::<f64>() * (-t / 0.1).exp()) as f32;
        }
    }
    let found = hits::find(&[&x], RATE);
    assert_eq!(found.len(), hits.len(), "{found:?}");
    for (found, hit) in found.iter().zip(hits) {
        assert!(found.abs_diff(hit) < 144, "{found} for {hit}");
    }
}

#[test]
fn what_goes_up_and_down_all_the_time_is_not_struck() {
    let mut x = sines(&[196.0, 293.7, 392.0, 587.3], 144_000);
    for (i, x) in x.iter_mut().enumerate() {
        *x *= (0.6 + 0.4 * (TAU * 6.0 * i as f64 / f64::from(RATE)).sin()) as f32;
    }
    let found = hits::find(&[&x], RATE);
    assert!(found.len() < 3, "{found:?}");
    let found = hits::find(&[&rough(17, 144_000)], RATE);
    assert!(found.len() < 6, "{found:?}");
}

#[test]
fn a_hit_is_heard_once_and_as_sharp_at_its_new_place() {
    let hits = [12_000usize, 30_000, 41_000, 60_000];
    let x = struck(&hits, 72_000);
    for ratio in [0.7, 0.95, 1.1, 1.5, 2.5] {
        let long = (72_000.0 * ratio) as usize;
        let out = stretched(&[&x], RATE, long).remove(0);
        for hit in hits {
            let at = (hit as f64 * ratio).round() as usize;
            // To the sample, or two: places are whole numbers.
            let near = (at - 60..at + 60)
                .min_by(|&a, &b| {
                    let off = |a: usize| -> f32 {
                        let pairs = out[a..a + 200].iter().zip(&x[hit..hit + 200]);
                        pairs.map(|(o, x)| (o - x) * (o - x)).sum()
                    };
                    off(a).total_cmp(&off(b))
                })
                .unwrap();
            assert!(near.abs_diff(at) < 50, "{ratio}: at {near} for {at}");
            // A copy, for the first five milliseconds.
            let off: Vec<f32> = (0..240).map(|i| out[near + i] - x[hit + i]).collect();
            let off = db(rms(&off) / rms(&x[hit..hit + 240]));
            assert!(off < -60.0, "{ratio}: {off} dB of something else in it");
            // And no shadow of it before.
            let before = db(rms(&out[near - 480..near - 48]) / rms(&x[hit..hit + 400]));
            let was = db(rms(&x[hit - 480..hit - 48]) / rms(&x[hit..hit + 400]));
            assert!(
                before < was.max(-90.0) + 6.0,
                "{ratio}: {before} dB before it, and it was {was}"
            );
        }
    }
}

#[test]
fn a_chord_stays_as_loud_and_in_tune() {
    let hz = [110.0, 261.6, 329.6, 392.0, 987.8, 3_000.0];
    let x = sines(&hz, 120_000);
    for ratio in [0.6, 0.97, 1.25, 2.0] {
        let long = (120_000.0 * ratio) as usize;
        let out = stretched(&[&x], RATE, long).remove(0);
        for hz in hz {
            let step = 960;
            // All but the end, where it is brought to how it was recorded.
            let seen: Vec<(f64, f64)> = (8_000..long - 40_000)
                .step_by(step)
                .map(|at| partial(&out, at, hz))
                .collect();
            for two in seen.windows(2) {
                let level = 20.0 * (two[0].0 / 0.1).log10();
                assert!(level.abs() < 0.5, "{ratio}, {hz} Hz: {level} dB");
                let drift = wrapped((two[1].1 - two[0].1) as f32);
                let off = f64::from(drift) / TAU * f64::from(RATE) / step as f64;
                assert!(
                    off.abs() < 0.002 * hz + 0.2,
                    "{ratio}: {hz} Hz off by {off}"
                );
            }
        }
    }
}

#[test]
fn a_recording_cut_in_two_still_joins() {
    let x = sines(&[146.8, 220.0, 370.0], 96_000);
    let (first, second) = x.split_at(51_234);
    for ratio in [0.8, 1.3] {
        let long = |x: &[f32]| (x.len() as f64 * ratio) as usize;
        let mut out = stretched(&[first], RATE, long(first)).remove(0);
        let cut = out.len();
        out.extend(stretched(&[second], RATE, long(second)).remove(0));
        // No step there greater than there is anywhere: and it does not turn round either.
        let step = |i: usize| (out[i + 1] - out[i]).abs();
        let bend = |i: usize| (out[i + 2] - 2.0 * out[i + 1] + out[i]).abs();
        let most =
            |of: &dyn Fn(usize) -> f32, r: std::ops::Range<usize>| r.map(of).fold(0.0f32, f32::max);
        let far = 10_000..30_000;
        let here = cut - 40..cut + 40;
        let (steps, bends) = (most(&step, here.clone()), most(&bend, here));
        assert!(steps < 1.2 * most(&step, far.clone()), "{ratio}: {steps}");
        assert!(
            bends < 2.0 * most(&bend, far.clone()),
            "{ratio}: {bends} for {}",
            most(&bend, far)
        );
    }
}

#[test]
fn everything_stays_where_it_stands_between_two_sides() {
    let mut l = struck(&[15_000, 40_000], 60_000);
    let chord = sines(&[196.0, 246.9, 587.3], 60_000);
    l.iter_mut().zip(&chord).for_each(|(x, c)| *x += c);
    let r: Vec<f32> = l.iter().map(|x| -0.25 * x).collect();
    let out = stretched(&[&l, &r], RATE, 80_000);
    for (l, r) in out[0].iter().zip(&out[1]) {
        assert!((r + 0.25 * l).abs() < 1e-5, "{l} and {r}");
    }
}

#[test]
fn a_third_side_goes_with_the_first_two() {
    let sides = [sines(&[300.0], 40_000), sines(&[300.0, 700.0], 40_000)];
    let two = stretched(&[&sides[1], &sides[1]], RATE, 50_000);
    let three = stretched(&[&sides[1], &sides[1], &sides[1]], RATE, 50_000);
    assert_eq!(three.len(), 3);
    for (a, b) in three[2].iter().zip(&three[0]) {
        assert!((a - b).abs() < 1e-5);
    }
    assert_eq!(two[0].len(), three[0].len());
    // One that is shorter is silent when it is over.
    let out = stretched(&[&sides[0], &sides[1][..20_000]], RATE, 50_000);
    assert!(rms(&out[1][35_000..]) < 1e-5);
}

#[test]
fn the_pulses_of_a_voice_stay_sharp() {
    // All of the partials of 120 Hz up to 6 kHz, together once a period.
    let hz: Vec<f64> = (1..50).map(|k| 120.0 * f64::from(k)).collect();
    let at = |i: usize, f: f64| (TAU * f * i as f64 / f64::from(RATE)).cos();
    let x: Vec<f32> = (0..72_000)
        .map(|i| hz.iter().map(|&f| 0.02 * at(i, f)).sum::<f64>() as f32)
        .collect();
    let crest = |x: &[f32]| x.iter().fold(0.0f32, |m, x| m.max(x.abs())) / rms(x);
    for ratio in [0.75, 1.25, 2.0] {
        let long = (72_000.0 * ratio) as usize;
        let out = stretched(&[&x], RATE, long).remove(0);
        // In every tenth of a second, and not only in the best of them.
        for part in out[9_600..long - 9_600].chunks_exact(4_800) {
            let lost = db(crest(&x[9_600..14_400])) - db(crest(part));
            assert!(lost < 2.0, "{ratio}: {lost} dB lower");
        }
    }
}

#[test]
fn noise_stays_as_loud_and_does_not_ring() {
    let x = rough(11, 96_000);
    let out = stretched(&[&x], RATE, 192_000).remove(0);
    let level = db(rms(&out[9_600..182_400]) / rms(&x));
    assert!(level.abs() < 1.0, "{level} dB");
    // What is heard twice is like itself a little later, and noise is not.
    let part = &out[40_000..140_000];
    let all: f32 = part.iter().map(|x| x * x).sum();
    for lag in 40..4_000 {
        let like: f32 = part.iter().zip(&part[lag..]).map(|(a, b)| a * b).sum();
        assert!(
            (like / all).abs() < 0.08,
            "{} like itself {lag} later",
            like / all
        );
    }
}

#[test]
fn it_is_as_long_as_asked_whatever_it_is() {
    for had in [1, 2, 31, 500, 1_023, 4_800, 9_601] {
        let x = rough(5, had);
        for long in [1, 7, 480, 5_000, 20_011] {
            let out = stretched(&[&x, &x], RATE, long);
            assert!(out.iter().all(|s| s.len() == long));
            assert!(out[0].iter().all(|x| x.abs() < 4.0), "{had} to {long}");
        }
    }
    assert_eq!(stretched(&[&[]], RATE, 100), vec![vec![0.0; 100]]);
    assert_eq!(stretched(&[&[1.0]], RATE, 0), vec![Vec::<f32>::new()]);
}

#[test]
fn noise_that_is_made_afresh_is_no_louder_where_there_is_next_to_none() {
    // Nothing over 3 kHz on one side and nothing at all on the other, but for what a
    // transform rounds off.
    let mut low = [0.0f32; 4];
    let l: Vec<f32> = (rough(9, 60_000).into_iter())
        .map(|x| {
            low.iter_mut().fold(x, |x, low| {
                *low += 0.3 * (x - *low);
                *low
            })
        })
        .collect();
    let r = vec![0.0; l.len()];
    for ratio in [0.6, 1.7, 3.0] {
        let long = (60_000.0 * ratio) as usize;
        let out = stretched(&[&l, &r], RATE, long);
        let peak = |x: &[f32]| x.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(peak(&out[0]) < 1.6 * peak(&l), "{ratio}: {}", peak(&out[0]));
        assert!(db(rms(&out[0]) / rms(&l)).abs() < 1.0);
        assert!(peak(&out[1]) < 1e-5, "{ratio}: {}", peak(&out[1]));
    }
}

#[test]
fn every_moment_has_a_window_over_it_however_close_the_hits_are() {
    let hits: Vec<usize> = (1..10).map(|i| 1_160 * i + 145 * (i % 5)).collect();
    let nearest = hits.windows(2).map(|two| two[1] - two[0]).min();
    assert_eq!(nearest, Some(580));
    for ratio in [0.1, 0.8, 3.0, 10.0] {
        let long = (22_000.0 * ratio) as usize;
        let map = places::Map::through(&hits, [22_000, long], RATE);
        for size in SIZES {
            let mut out = Out::new(1, long);
            for place in map.places(|_| size) {
                let mut window = Lens::new(size).window;
                map.part(&place, &mut window);
                out.count(place.to, &window);
            }
            let least = out.count.iter().fold(f32::MAX, |m, &c| m.min(c));
            assert!(least > 0.2, "{ratio}, {size}: {least}");
        }
    }
}

#[test]
fn what_is_not_a_number_stays_where_it_is() {
    let mut x = sines(&[220.0, 587.3], 96_000);
    x[40_000] = f32::NAN;
    for ratio in [0.8, 1.5] {
        let long = (96_000.0 * ratio) as usize;
        let out = stretched(&[&x], RATE, long).remove(0);
        let near = (40_000.0 * ratio) as usize;
        for (i, y) in out.iter().enumerate() {
            assert!(y.is_finite() || i.abs_diff(near) < 14_000, "{ratio}: {i}");
        }
    }
}

#[test]
fn silence_stays_silent_and_what_is_loud_is_not_lost() {
    let quiet = stretched(&[&[0.0; 30_000]], RATE, 41_000).remove(0);
    assert!(quiet.iter().all(|&x| x == 0.0));
    // The same thing at −120 dB and at +60 dB.
    let x = struck(&[9_000, 20_000], 30_000);
    let of = |by: f32| -> Vec<f32> {
        let x: Vec<f32> = x.iter().map(|x| x * by).collect();
        let out = stretched(&[&x], RATE, 41_000).remove(0);
        out.iter().map(|x| x / by).collect()
    };
    let plain = of(1.0);
    for by in [1e-6, 1e3] {
        let off: Vec<f32> = of(by).iter().zip(&plain).map(|(a, b)| a - b).collect();
        assert!(
            db(rms(&off) / rms(&plain)) < -40.0,
            "{by}: {}",
            db(rms(&off) / rms(&plain))
        );
    }
}

#[test]
fn at_twice_the_rate_it_is_the_same() {
    let hits = [12_000usize, 30_000];
    for (rate, by) in [(24_000.0, 0.5), (96_000.0, 2.0), (192_000.0, 4.0)] {
        let hits = hits.map(|h| (h as f64 * by) as usize);
        let x = struck(&hits, (48_000.0 * by) as usize);
        let out = stretched(&[&x], rate, (60_000.0 * by) as usize).remove(0);
        for hit in hits {
            let at = (hit as f64 * 1.25) as usize;
            let some = (200.0 * by) as usize;
            let was = rms(&x[hit..hit + some]);
            assert!(db(rms(&out[at..at + some]) / was).abs() < 1.5);
            assert!(db(rms(&out[at - some..at - some / 4]) / was) < -20.0);
        }
    }
}

#[test]
fn it_comes_to_the_same_however_many_go_at_once() {
    let (l, r) = (rough(21, 5_000), rough(22, 5_000));
    let of = |path: Path| {
        let mut lens = Lens::on(path, 1024);
        let window = lens.window.clone();
        let (mut x, mut z) = (Bins::default(), Bins::default());
        lens.look(&[&l, &r], 2_000, &window, &mut x);
        lens.look(&[&l, &r], 2_345, &window, &mut z);
        let mut power = vec![0.0; 513];
        lens.power(&x, &mut power);
        let mut d = Bins {
            re: vec![0.0; 513],
            im: vec![0.0; 513],
        };
        lens.against(&z, &x, &mut d);
        lens.turn(&mut x, &d);
        let all = [power, d.re, d.im, x.re, x.im].concat();
        all.iter().map(|x| x.to_bits()).collect::<Vec<u32>>()
    };
    let plain = of(Path::Plain);
    for path in Path::all() {
        assert!(of(path) == plain, "{path:?}");
    }
}

#[test]
fn it_comes_to_the_same_however_many_cores_there_are() {
    let mut l = struck(&[15_000, 40_000, 90_000], 120_000);
    let chord = sines(&[196.0, 246.9, 587.3], 120_000);
    l.iter_mut().zip(&chord).for_each(|(x, c)| *x += c);
    let r = bass(120_000);
    let of = |hands: usize| {
        let mut heard = Heard::by(hands, &[&l, &r], RATE);
        [0.7, 1.6].map(|ratio| heard.stretched((120_000.0 * ratio) as usize))
    };
    let one = of(1);
    for hands in [2, 3, 8] {
        assert!(of(hands) == one, "{hands}");
    }
}
