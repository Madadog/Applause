//! **The de-esser**, measured: that it finds what is sharp whatever its level, and lets
//! everything else be.

use applause_dsp_shared as _;

mod measure;

use applause_dsp::effects::deesser::{DeEsser as D, WIDTH};
use applause_plugin::{BuiltinId, Plugin};
use measure::*;

fn through(sets: &[(u32, f32)], x: &[f32]) -> Vec<f32> {
    let (mut l, mut r) = (x.to_vec(), x.to_vec());
    play(&mut *ready(BuiltinId::DeEsser, sets), &mut l, &mut r);
    assert!(l == r);
    l
}

/// A sung vowel: a low note and its overtones, less of each.
fn vowel(level: f32, n: usize) -> Vec<f32> {
    let mut out = vec![0.0; n];
    for k in 1..40 {
        let one = tone(220.0 * k as f32, level / (k * k) as f32, n);
        out.iter_mut().zip(one).for_each(|(x, y)| *x += y);
    }
    out
}

/// An "s": noise, with the low taken out of it by what each sample differs from the one
/// before, three times over.
fn hiss(level: f32, n: usize) -> Vec<f32> {
    let mut x = noise(n + 3, 1.0);
    for _ in 0..3 {
        x = x.windows(2).map(|w| (w[1] - w[0]) / 2.0).collect();
    }
    let by = level / rms(&x);
    x.iter().map(|x| x * by).collect()
}

#[test]
fn a_vowel_comes_out_as_it_went_in_to_the_bit() {
    for level in [0.01, 0.4] {
        let x = vowel(level, 48_000);
        assert!(through(&[], &x) == x);
    }
}

#[test]
fn an_s_is_turned_down_by_as_much_loud_or_soft_and_never_by_more_than_is_said() {
    for most in [4.0, 12.0] {
        for level in [0.01, 0.1, 0.3] {
            let x = hiss(level, 48_000);
            let y = through(&[(D::MOST, most)], &x);
            let by = db(rms(&y[9_600..])) - db(rms(&x[9_600..]));
            // All of it that is over the split, which is not quite all of it.
            assert!((-most..-0.7 * most).contains(&by), "{most} at {level}: {by}");
        }
    }
}

#[test]
fn it_is_on_it_within_a_few_milliseconds_and_off_again() {
    let (v, s) = (vowel(0.3, 48_000), hiss(0.1, 4_800));
    let mut x = v.clone();
    x[24_000..28_800].copy_from_slice(&s);
    let y = through(&[(D::MOST, 12.0)], &x);
    let by = |from: usize| db(rms(&y[from..from + 240])) - db(rms(&x[from..from + 240]));
    assert!(by(24_000 + 480) < -7.0, "{}", by(24_480));
    // The vowel after it is whole again, and hardly has anything up there to miss.
    assert!(by(28_800 + 480) > -0.5, "{}", by(29_280));
    // It lets go ever more slowly, and then altogether.
    assert!(y[47_500..] == x[47_500..]);
}

#[test]
fn what_is_taken_and_what_is_left_are_what_came_in() {
    let mut x = vowel(0.3, 24_000);
    x.extend(hiss(0.1, 24_000));
    for turns in [0.0, 1.0] {
        let left = through(&[(D::TURNS, turns)], &x);
        let taken = through(&[(D::TURNS, turns), (D::LISTEN, 1.0)], &x);
        let worst = (0..x.len()).map(|i| (left[i] + taken[i] - x[i]).abs()).fold(0.0, f32::max);
        assert!(worst < 1e-6, "{worst}");
        assert!(rms(&taken[..20_000]) == 0.0 && rms(&taken[30_000..]) > 0.02);
    }
}

#[test]
fn it_tells_what_it_heard_and_what_it_did() {
    let mut p = ready(BuiltinId::DeEsser, &[(D::MOST, 10.0)]);
    let watch = p.watch().unwrap();
    watch.look(true, 0);
    let (mut l, mut r) = (hiss(0.1, 24_000), vec![0.0; 24_000]);
    play(&mut *p, &mut l, &mut r);
    let (mut seen, mut last) = (0, [0.0; WIDTH]);
    watch.read(&mut seen, |row| last.copy_from_slice(row));
    assert!(last[0] > 6.0 && (-20.0..0.0).contains(&last[1]) && last[2] > 9.0, "{last:?}");
}

#[test]
fn it_costs_next_to_nothing() {
    let mut p = ready(BuiltinId::DeEsser, &[]);
    let (each, slow) = paced(&mut *p, &hiss(0.1, 96_000));
    println!("{each:.1} ns a sample, {:.2} % of a core", each * 48_000.0 / 1e7);
    // Without optimising, as the tests are built, it takes many times as long.
    let most = if cfg!(debug_assertions) { 1_500.0 } else { 60.0 };
    assert!(each < most * slow, "{each}");
}
