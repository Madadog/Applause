//! **The compressor and the gate, measured**: how far they turn a tone down,
//! what their detectors hear, and that nothing clicks.

mod measure;

use applause_dsp_shared as _;

use applause_dsp::effects::dynamics::{give_back, squeeze, FLOOR, WIDTH};
use applause_dsp::{Compressor as C, Gate as G};
use applause_plugin::{BuiltinId, Plugin};
use measure::*;

/// How loud a tone this loud comes out once it has settled, in dB. A tone at
/// its peak, as both detectors read one.
fn settled(p: &mut dyn Plugin, hz: f32, level: f32) -> f32 {
    let mut l = tone(hz, 10f32.powf(level / 20.0), 48_000);
    let mut r = l.clone();
    play(p, &mut l, &mut r);
    db(rms(&l[24_000..]) * std::f32::consts::SQRT_2)
}

/// Quick to rise and slow to fall, so that the detector holds a tone's peak.
const HOLDS: [(u32, f32); 2] = [(C::ATTACK, 0.1), (C::RELEASE, 1_000.0)];

fn compressor(settings: &[(u32, f32)]) -> Box<dyn Plugin> {
    ready(BuiltinId::Compressor, &[&HOLDS, settings].concat())
}

#[test]
fn the_curve_drawn_is_the_one_that_is_heard() {
    for (threshold, ratio, knee) in [(-30.0, 4.0, 0.0), (-24.0, 3.0, 12.0), (-20.0, 20.0, 24.0)] {
        for level in [-40.0, -30.0, -24.0, -18.0, -6.0] {
            let set = [
                (C::THRESHOLD, threshold),
                (C::RATIO, ratio),
                (C::KNEE, knee),
            ];
            let out = settled(&mut *compressor(&set), 997.0, level);
            let drawn = level + squeeze(level, threshold, ratio, knee);
            assert!(
                (out - drawn).abs() < 0.35,
                "{set:?} at {level}: {out} and not {drawn}"
            );
        }
    }
}

#[test]
fn a_knee_has_no_corner_in_it() {
    let at = |level: f32| squeeze(level, -20.0, 8.0, 10.0);
    let slope = |level: f32| (at(level + 0.01) - at(level - 0.01)) / 0.02;
    for k in 0..400 {
        let level = -40.0 + k as f32 * 0.1;
        assert!(
            (slope(level + 0.1) - slope(level)).abs() < 0.02,
            "at {level}"
        );
    }
}

#[test]
fn mixed_with_itself_it_is_squeezed_by_half() {
    let set = [(C::THRESHOLD, -30.0), (C::RATIO, 10.0)];
    let wet = settled(&mut *compressor(&set), 997.0, -6.0);
    let half = [&set[..], &[(C::MIX, 0.5)]].concat();
    let both = settled(&mut *compressor(&half), 997.0, -6.0);
    let want = db((10f32.powf(-6.0 / 20.0) + 10f32.powf(wet / 20.0)) / 2.0);
    assert!((both - want).abs() < 0.2, "{both} and not {want}");
}

#[test]
fn auto_makeup_gives_back_what_it_says() {
    let set = [(C::THRESHOLD, -24.0), (C::RATIO, 4.0)];
    let without = settled(&mut *compressor(&set), 997.0, -12.0);
    let auto = [&set[..], &[(C::AUTO_MAKEUP, 1.0)]].concat();
    let with = settled(&mut *compressor(&auto), 997.0, -12.0);
    let said = give_back(-24.0, 4.0, 0.0);
    assert!((with - without - said).abs() < 0.1);
    assert!((said - 9.0).abs() < 0.01);
}

#[test]
fn an_average_reads_a_tone_at_its_peak_and_a_click_hardly_at_all() {
    let set = [(C::THRESHOLD, -30.0), (C::RATIO, 8.0), (C::ATTACK, 1.0)];
    let mean = [&set[..], &[(C::DETECTOR, 1.0)]].concat();
    let (a, b) = (
        settled(&mut *compressor(&set), 997.0, -12.0),
        settled(&mut *compressor(&mean), 997.0, -12.0),
    );
    assert!((a - b).abs() < 0.6, "{a} and {b}");
    // A single sample: peaks duck the tone after it, an average does not.
    let ducked = |set: &[(u32, f32)]| {
        let mut p = compressor(set);
        let mut l = tone(997.0, 0.02, 4_800);
        l[2_400] = 1.0;
        let mut r = l.clone();
        play(&mut *p, &mut l, &mut r);
        db(peak(&l[2_420..2_700]) / peak(&l[1_200..2_000]))
    };
    let fast = [&set[..], &[(C::ATTACK, 0.1)]].concat();
    let fast_mean = [&mean[..], &[(C::ATTACK, 0.1)]].concat();
    assert!(ducked(&fast) < -2.0, "{}", ducked(&fast));
    assert!(ducked(&fast_mean) > ducked(&fast) + 1.0);
}

#[test]
fn the_key_can_have_its_bottom_cut_off_and_be_listened_to() {
    let set = [(C::THRESHOLD, -40.0), (C::RATIO, 20.0)];
    let cut = [&set[..], &[(C::KEY_LOW, 400.0)]].concat();
    let all = settled(&mut *compressor(&set), 50.0, -6.0);
    let deaf = settled(&mut *compressor(&cut), 50.0, -6.0);
    assert!(all < -30.0, "{all}");
    assert!(deaf > -13.0, "a kick pumps it all the same: {deaf}");
    // What is listened to is what the detector hears: the bass is gone from it.
    let listen = [&cut[..], &[(C::LISTEN, 1.0)]].concat();
    let heard = settled(&mut *compressor(&listen), 50.0, -6.0);
    assert!(heard < -36.0, "{heard}");
    let heard = settled(&mut *compressor(&listen), 4_000.0, -6.0);
    assert!(
        (heard + 6.0).abs() < 0.2,
        "and the rest is as it was: {heard}"
    );
}

#[test]
fn turning_the_knobs_does_not_click() {
    let mut p = compressor(&[(C::THRESHOLD, -30.0), (C::ATTACK, 50.0)]);
    let mut l = tone(200.0, 0.5, 48_000);
    let mut r = l.clone();
    play(&mut *p, &mut l[..24_000], &mut r[..24_000]);
    let still = bend(&l[12_000..24_000]);
    for (id, v) in [
        (C::THRESHOLD, -6.0),
        (C::RATIO, 12.0),
        (C::MAKEUP, 12.0),
        (C::KNEE, 18.0),
        (C::MIX, 0.4),
        (C::AUTO_MAKEUP, 1.0),
        (C::LISTEN, 1.0),
    ] {
        let mut p = compressor(&[(C::THRESHOLD, -30.0), (C::ATTACK, 50.0)]);
        let (mut l, mut r) = (tone(200.0, 0.5, 48_000), tone(200.0, 0.5, 48_000));
        play(&mut *p, &mut l[..24_000], &mut r[..24_000]);
        p.turn(id, v);
        play(&mut *p, &mut l[24_000..], &mut r[24_000..]);
        // Measured against the loudest it is either side.
        let loud = peak(&l[12_000..]) / peak(&l[12_000..24_000]);
        let now = bend(&l[12_000..]);
        assert!(
            now < still * loud * 1.5 + 2e-3,
            "{id} to {v}: {now} after {still}"
        );
    }
}

/// A tone that is loud, then just under the threshold, then loud again: how
/// loud it is in each half of the quiet stretch.
fn gated(settings: &[(u32, f32)], quiet: f32) -> [f32; 2] {
    let base = [(G::THRESHOLD, -20.0), (G::RELEASE, 5.0), (G::ATTACK, 0.1)];
    let mut p = ready(BuiltinId::Gate, &[&base, settings].concat());
    let mut l = tone(997.0, 0.5, 48_000);
    for x in &mut l[9_600..] {
        *x *= 10f32.powf((quiet + 6.02) / 20.0);
    }
    let mut r = l.clone();
    play(&mut *p, &mut l, &mut r);
    [&l[14_400..24_000], &l[38_400..]].map(|x| db(peak(x)))
}

#[test]
fn the_gate_stays_open_for_what_is_only_a_little_quieter() {
    let [a, b] = gated(&[], -24.0);
    assert!(a < -60.0 && b < -60.0, "{a} and {b}");
    let [a, b] = gated(&[(G::HYSTERESIS, 8.0)], -24.0);
    assert!(
        (a + 24.0).abs() < 0.2 && (b + 24.0).abs() < 0.2,
        "{a} and {b}"
    );
    let [_, b] = gated(&[(G::HYSTERESIS, 8.0)], -32.0);
    assert!(b < -60.0, "{b}");
}

#[test]
fn the_gate_holds_before_it_closes() {
    let [a, b] = gated(&[(G::HOLD, 350.0)], -30.0);
    assert!((a + 30.0).abs() < 0.2, "shut early: {a}");
    assert!(b < -60.0, "and it does shut: {b}");
}

#[test]
fn whoever_watches_is_told_the_levels_and_the_gain() {
    let mut p = compressor(&[(C::THRESHOLD, -26.0), (C::RATIO, 4.0)]);
    let watch = p.watch().expect("it can be watched");
    watch.look(true, 0);
    let mut seen = watch.written();
    let out = settled(&mut *p, 997.0, -6.0);
    let mut rows: Vec<Vec<f32>> = Vec::new();
    watch.read(&mut seen, |r| rows.push(r.to_vec()));
    assert!(
        (370..=376).contains(&rows.len()),
        "{} in a second",
        rows.len()
    );
    let last = rows.last().unwrap();
    assert_eq!(last.len(), WIDTH);
    assert!((last[0] + 6.0).abs() < 0.3, "the level: {last:?}");
    assert!((last[1] + 6.0).abs() < 0.1, "in: {last:?}");
    assert!((last[2] - out).abs() < 0.2, "out: {last:?} and {out}");
    assert!((last[3] + 15.0).abs() < 0.3, "the gain: {last:?}");
    assert!(rows.iter().flatten().all(|x| *x >= FLOOR));
}

/// `CARGO_PROFILE_TEST_OPT_LEVEL=3 cargo test -p applause-dsp --test dynamics
/// -- --nocapture cost`.
#[test]
fn what_it_costs() {
    let x = noise(48_000, 0.5);
    let new = [(C::KNEE, 6.0), (C::AUTO_MAKEUP, 1.0), (C::MIX, 0.7)];
    let key = [&new[..], &[(C::KEY_LOW, 100.0), (C::KEY_HIGH, 8_000.0)]].concat();
    for (id, what, set) in [
        (BuiltinId::Compressor, "as it comes", vec![]),
        (BuiltinId::Compressor, "quiet", vec![(C::THRESHOLD, 0.0)]),
        (BuiltinId::Compressor, "knee, mix", new.to_vec()),
        (BuiltinId::Compressor, "and its key cut", key),
        (BuiltinId::Gate, "as it comes", vec![]),
        (BuiltinId::Gate, "its key cut", vec![(G::KEY_LOW, 100.0)]),
    ] {
        let mut p = ready(id, &set);
        let ns = cost(&mut *p, &x);
        p.watch().unwrap().look(true, 0);
        let told = cost(&mut *p, &x);
        println!("cost: {id:?}, {what}: {ns:.1} ns a sample, {told:.1} watched");
        assert!(ns < 2_000.0, "{what}: {ns} ns a sample");
    }
}
