//! **The gain and the stereo tool, measured.**

mod measure;

use applause_dsp_shared as _;

use applause_dsp::{Gain, StereoUtil as S};
use applause_plugin::BuiltinId;
use measure::*;

/// Half a second of one thing on the left and another on the right.
fn through(settings: &[(u32, f32)], l: &[f32], r: &[f32]) -> [Vec<f32>; 2] {
    let mut p = ready(BuiltinId::StereoUtil, settings);
    let (mut l, mut r) = (l.to_vec(), r.to_vec());
    play(&mut *p, &mut l, &mut r);
    [l, r]
}

fn both() -> [Vec<f32>; 2] {
    [tone(300.0, 0.4, 24_000), tone(700.0, 0.2, 24_000)]
}

fn near(a: &[f32], b: &[f32]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5)
}

#[test]
fn the_sides_are_swapped_and_flipped() {
    let [l, r] = both();
    let [a, b] = through(&[(S::SWAP, 1.0)], &l, &r);
    assert!(near(&a, &r) && near(&b, &l));
    let [a, b] = through(&[(S::FLIP_L, 1.0)], &l, &r);
    let flipped: Vec<f32> = l.iter().map(|x| -x).collect();
    assert!(near(&a, &flipped) && near(&b, &r));
    // The right one is flipped before they change places.
    let [a, _] = through(&[(S::FLIP_R, 1.0), (S::SWAP, 1.0)], &l, &r);
    let flipped: Vec<f32> = r.iter().map(|x| -x).collect();
    assert!(near(&a, &flipped));
}

#[test]
fn the_middle_and_the_sides_have_levels_of_their_own() {
    let [l, r] = both();
    let middle: Vec<f32> = l.iter().zip(&r).map(|(l, r)| 0.5 * (l + r)).collect();
    let [a, b] = through(&[(S::SIDE, -60.0)], &l, &r);
    assert!(near(&a, &middle) && near(&b, &middle));
    let [a, b] = through(&[(S::LISTEN, 1.0)], &l, &r);
    assert!(near(&a, &middle) && near(&b, &middle));
    let [a, b] = through(&[(S::LISTEN, 2.0)], &l, &r);
    assert!(
        a.iter().zip(&b).all(|(a, b)| (a + b).abs() < 1e-5),
        "only what differs"
    );
    // One side alone is as much middle as sides.
    let silent = vec![0.0; l.len()];
    let [a, _] = through(&[(S::MID, 6.0), (S::SIDE, 6.0)], &l, &silent);
    assert!((db(rms(&a)) - db(rms(&l)) - 6.0).abs() < 0.01);
}

#[test]
fn the_bottom_is_brought_to_the_middle_and_the_top_is_not() {
    let wide = |hz: f32| {
        let l = tone(hz, 0.4, 48_000);
        let r: Vec<f32> = l.iter().map(|x| -x).collect();
        let [a, _] = through(&[(S::BASS, 150.0)], &l, &r);
        db(rms(&a[24_000..])) - db(rms(&l))
    };
    assert!(wide(40.0) < -20.0, "{}", wide(40.0));
    assert!(wide(1_000.0).abs() < 0.3, "{}", wide(1_000.0));
    let l = tone(40.0, 0.4, 24_000);
    let [a, b] = through(&[(S::BASS, 150.0)], &l, &l);
    assert!(
        near(&a, &l) && near(&b, &l),
        "what is in the middle is left alone"
    );
}

#[test]
fn a_flipped_gain_is_only_flipped() {
    let mut p = ready(BuiltinId::Gain, &[(Gain::FLIP, 1.0), (Gain::DB, -6.0)]);
    let x = tone(300.0, 0.4, 4_800);
    let (mut l, mut r) = (x.clone(), x.clone());
    play(&mut *p, &mut l, &mut r);
    let want: Vec<f32> = x.iter().map(|x| -x * 10f32.powf(-0.3)).collect();
    assert!(near(&l, &want) && near(&r, &want));
}

#[test]
fn nothing_that_is_turned_clicks() {
    let turn = |id: BuiltinId, knob: u32, v: f32| {
        let mut p = ready(id, &[]);
        let mut l = tone(200.0, 0.3, 96_000);
        let mut r = tone(310.0, 0.2, 96_000);
        play(&mut *p, &mut l[..48_128], &mut r[..48_128]);
        p.turn(knob, v);
        play(&mut *p, &mut l[48_128..], &mut r[48_128..]);
        let still = bend(&l[40_000..48_000]).max(bend(&l[72_000..]));
        let now = bend(&l[40_000..]);
        assert!(
            now < still * 1.8 + 2e-4,
            "{id:?}, {knob} to {v}: {now} after {still}"
        );
    };
    for (knob, v) in [
        (S::WIDTH, 0.0),
        (S::BALANCE, 1.0),
        (S::MONO, 1.0),
        (S::MID, -60.0),
        (S::SIDE, 12.0),
        (S::BASS, 400.0),
        (S::SWAP, 1.0),
        (S::FLIP_L, 1.0),
        (S::LISTEN, 2.0),
        (S::OUTPUT, 12.0),
    ] {
        turn(BuiltinId::StereoUtil, knob, v);
    }
    turn(BuiltinId::Gain, Gain::DB, -60.0);
    turn(BuiltinId::Gain, Gain::FLIP, 1.0);
}

/// `CARGO_PROFILE_TEST_OPT_LEVEL=3 cargo test -p applause-dsp --test stereo --
/// --nocapture cost`.
#[test]
fn what_it_costs() {
    let x = noise(48_000, 0.3);
    let say = |what: &str, set: &[(u32, f32)]| {
        let mut p = ready(BuiltinId::StereoUtil, set);
        println!("cost: stereo, {what}: {:.1} ns a sample", cost(&mut *p, &x));
    };
    say("as it comes", &[]);
    say("levels", &[(S::SIDE, 3.0)]);
    say("and the bottom", &[(S::SIDE, 3.0), (S::BASS, 120.0)]);
}
