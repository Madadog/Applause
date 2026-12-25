//! The equalizer, measured.

mod measure;

use applause_dsp_shared as _;

use applause_dsp::effects::eq::{self, param, Field, Kind, Place, Settings, BANDS};
use applause_dsp::Equalizer;
use applause_plugin::{BuiltinId, Plugin};
use measure::*;

const HZ: [f32; 13] = [
    25.0, 40.0, 63.0, 100.0, 180.0, 400.0, 1_000.0, 1_700.0, 3_000.0, 6_000.0, 9_000.0, 13_000.0,
    18_000.0,
];

fn kind(k: Kind) -> f32 {
    k as u8 as f32
}

fn read(settings: &[(u32, f32)]) -> Settings {
    let infos = Equalizer::new().params();
    Settings::read(|id| {
        let set = settings.iter().rev().find(|(i, _)| *i == id);
        set.map_or_else(|| infos.iter().find(|p| p.id == id).unwrap().value, |s| s.1)
    })
}

/// A band on, shaped `k`, at `hz`.
fn band(n: usize, k: Kind, hz: f32, gain: f32, q: f32) -> Vec<(u32, f32)> {
    vec![
        (param(n, Field::On), 1.0),
        (param(n, Field::Kind), kind(k)),
        (param(n, Field::Freq), hz),
        (param(n, Field::Gain), gain),
        (param(n, Field::Q), q),
    ]
}

#[test]
fn the_curve_drawn_is_the_curve_heard_for_every_shape_and_slope() {
    for k in Kind::ALL {
        for slope in 0..eq::SLOPES.len() {
            if slope > 0 && !k.has_slope() {
                continue;
            }
            for (hz, q) in [(45.0, 0.707), (700.0, 3.0), (9_500.0, 1.2)] {
                let mut set = band(4, k, hz, 7.5, q);
                set.push((param(4, Field::Slope), slope as f32));
                let heard = response(&mut *ready(BuiltinId::Eq, &set), &HZ);
                let drawn = read(&set).bands[4];
                for (hz, heard) in HZ.iter().zip(heard) {
                    let drawn = drawn.response(*hz, 0.0, RATE);
                    if drawn > -90.0 {
                        assert!(
                            (drawn - heard).abs() < 0.05,
                            "{k:?} slope {slope}: drawn {drawn} heard {heard} at {hz}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn a_pass_filter_is_a_butterworth_at_every_slope() {
    // Against the textbook: 3 dB down at the corner and 6 dB an octave for
    // each order, with nothing above the line.
    for (slope, order) in [1, 2, 3, 4, 6, 8].into_iter().enumerate() {
        let mut set = band(
            5,
            Kind::HighPass,
            500.0,
            0.0,
            std::f32::consts::FRAC_1_SQRT_2,
        );
        set.push((param(5, Field::Slope), slope as f32));
        let b = read(&set).bands[5];
        for hz in [62.5f32, 125.0, 250.0, 500.0, 1_000.0, 4_000.0] {
            let ideal = -10.0 * (1.0 + (500.0 / hz).powi(2 * order)).log10();
            let is = b.response(hz, 0.0, RATE);
            assert!(
                (is - ideal).abs() < 0.15,
                "order {order} at {hz}: {is} not {ideal}"
            );
        }
    }
}

#[test]
fn a_tilt_is_a_straight_line_through_its_middle() {
    let b = read(&band(3, Kind::Tilt, 1_000.0, 6.0, 1.0)).bands[3];
    assert!(b.response(1_000.0, 0.0, RATE).abs() < 0.01);
    let steps: Vec<f32> = [125.0, 250.0, 500.0, 1_000.0, 2_000.0, 4_000.0]
        .windows(2)
        .map(|w: &[f32]| b.response(w[1], 0.0, RATE) - b.response(w[0], 0.0, RATE))
        .collect();
    for s in &steps {
        assert!((0.9..1.5).contains(s), "dB in each octave: {steps:?}");
    }
}

#[test]
fn bands_add_up_and_the_output_gain_is_on_top() {
    let mut set = band(3, Kind::Bell, 200.0, 5.0, 1.0);
    set.extend(band(6, Kind::HighShelf, 4_000.0, -8.0, 0.707));
    set.push((Equalizer::LOW_GAIN, 3.0));
    set.push((Equalizer::OUTPUT, -2.0));
    let heard = response(&mut *ready(BuiltinId::Eq, &set), &HZ);
    let s = read(&set);
    for (hz, heard) in HZ.iter().zip(heard) {
        let on = s.bands.iter().filter(|b| b.on);
        let sum: f32 = on.map(|b| b.response(*hz, 0.0, RATE)).sum::<f32>() - 2.0;
        assert!((sum - heard).abs() < 0.05, "{sum} {heard} at {hz}");
    }
}

#[test]
fn a_band_on_the_sides_leaves_what_both_sides_share_alone() {
    for (place, in_mid, in_side) in [
        (Place::Mid, 12.0, 0.0),
        (Place::Side, 0.0, 12.0),
        (Place::Stereo, 12.0, 12.0),
    ] {
        let mut set = band(3, Kind::Bell, 1_000.0, 12.0, 1.0);
        set.push((param(3, Field::Place), place as u8 as f32));
        for (sign, want) in [(1.0, in_mid), (-1.0, in_side)] {
            let mut p = ready(BuiltinId::Eq, &set);
            let mut l = tone(1_000.0, 0.1, 24_000);
            let mut r: Vec<f32> = l.iter().map(|x| x * sign).collect();
            play(&mut *p, &mut l, &mut r);
            let gain = db(at(&l[12_000..], 1_000.0) / 0.1);
            assert!(
                (gain - want).abs() < 0.1,
                "{place:?} {sign}: {gain} not {want}"
            );
        }
    }
}

#[test]
fn a_moving_band_comes_down_only_while_the_sound_there_is_loud() {
    let mut set = band(3, Kind::Bell, 1_000.0, 0.0, 1.0);
    set.extend([
        (param(3, Field::Range), -9.0),
        (param(3, Field::Threshold), -30.0),
    ]);
    let gain = |level: f32, hz: f32| {
        let mut p = ready(BuiltinId::Eq, &set);
        let mut l = tone(hz, level, 48_000);
        let mut r = l.clone();
        play(&mut *p, &mut l, &mut r);
        db(at(&l[24_000..], hz) / level)
    };
    assert!(
        gain(0.01, 1_000.0).abs() < 0.1,
        "quiet, under the threshold"
    );
    // 8 dB over, three quarters of it.
    let some = gain(10f32.powf(-22.0 / 20.0), 1_000.0);
    assert!((some + 6.0).abs() < 0.4, "{some}");
    let most = gain(0.7, 1_000.0);
    assert!((most + 9.0).abs() < 0.1, "{most}: as far as it may");
    assert!(gain(0.7, 60.0).abs() < 0.3, "loud somewhere else");
}

#[test]
fn a_moving_band_makes_room_for_the_side_chain() {
    let mut set = band(3, Kind::Bell, 1_000.0, 0.0, 1.0);
    set.extend([
        (param(3, Field::Range), -9.0),
        (param(3, Field::Threshold), -40.0),
    ]);
    let mut p = ready(BuiltinId::Eq, &set);
    let (mut l, mut r) = (tone(1_000.0, 0.1, 48_000), tone(1_000.0, 0.1, 48_000));
    let vocal = tone(1_100.0, 0.5, 24_000);
    for (k, (l, r)) in l.chunks_mut(256).zip(r.chunks_mut(256)).enumerate() {
        let silence = vec![0.0; l.len()];
        let from = k * 256;
        let key = vocal.get(from..from + l.len()).unwrap_or(&silence);
        p.set_sidechain(key);
        p.process(l, r, &[]);
    }
    let under = db(at(&l[12_000..24_000], 1_000.0) / 0.1);
    let after = db(at(&l[40_000..], 1_000.0) / 0.1);
    assert!(under < -7.5, "{under} under the vocal");
    assert!(after.abs() < 0.2, "{after} once it has stopped");
}

#[test]
fn auto_gain_gives_back_what_the_bands_took() {
    // Pink-ish noise: white through the tilt the ear is used to.
    let mut x = noise(96_000, 0.5);
    let mut low = [0.0f32; 3];
    for s in &mut x {
        low[0] = 0.997 * low[0] + 0.03 * *s;
        low[1] = 0.97 * low[1] + 0.07 * *s;
        low[2] = 0.7 * low[2] + 0.1 * *s;
        *s = low.iter().sum::<f32>();
    }
    let loud = |auto: f32| {
        let mut set = band(3, Kind::Bell, 500.0, 12.0, 0.4);
        set.push((Equalizer::AUTO_GAIN, auto));
        let mut p = ready(BuiltinId::Eq, &set);
        let (mut l, mut r) = (x.clone(), x.clone());
        play(&mut *p, &mut l, &mut r);
        db(rms(&l[24_000..]) / rms(&x[24_000..]))
    };
    let (without, with) = (loud(0.0), loud(1.0));
    assert!(without > 5.0, "{without}");
    assert!(with.abs() < 2.0, "{with}");
}

#[test]
fn nothing_that_is_switched_or_turned_while_it_plays_clicks() {
    // On a quiet low tone any step in the output stands out.
    let moves: [&[(u32, f32)]; 8] = [
        &[(Equalizer::LOW_GAIN, 24.0)],
        &[(param(3, Field::On), 1.0), (param(3, Field::Gain), 12.0)],
        &[(param(3, Field::Kind), kind(Kind::HighPass))],
        &[(param(3, Field::Freq), 4_000.0)],
        &[(param(3, Field::Place), 2.0)],
        &[(Equalizer::OUTPUT, -12.0), (Equalizer::AUTO_GAIN, 1.0)],
        &[(param(3, Field::On), 0.0), (Equalizer::AUTO_GAIN, 0.0)],
        &[(Equalizer::OUTPUT, 0.0), (Equalizer::LOW_GAIN, 0.0)],
    ];
    let mut p = ready(BuiltinId::Eq, &[]);
    let mut l = tone(50.0, 0.1, 48_000 * 2);
    let mut r = l.clone();
    for (k, (l, r)) in l.chunks_mut(256).zip(r.chunks_mut(256)).enumerate() {
        if k % 40 == 20 {
            for &(id, v) in moves.get(k / 40).copied().unwrap_or_default() {
                p.turn(id, v);
            }
        }
        p.process(l, r, &[]);
    }
    // Even 36 dB up, a 50 Hz tone bends by 0.0003 a sample.
    let sharpest = bend(&l);
    assert!(sharpest < 0.002, "a corner of {sharpest}");
    // And back where it began, it is the old equalizer doing nothing.
    let (flat, want) = (&l[90_000..], &tone(50.0, 0.1, 96_000)[90_000..]);
    let off = flat
        .iter()
        .zip(want)
        .fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
    assert!(off < 1e-4, "{off}");
}

#[test]
fn one_band_is_heard_alone_while_an_editor_asks_and_no_longer() {
    let set = band(3, Kind::Bell, 1_000.0, 6.0, 2.0);
    let mut p = ready(BuiltinId::Eq, &set);
    let watch = p.watch().unwrap();
    let hear = |p: &mut dyn Plugin, hz: f32| {
        let (mut l, mut r) = (tone(hz, 0.1, 24_000), tone(hz, 0.1, 24_000));
        play(p, &mut l, &mut r);
        db(at(&l[12_000..], hz) / 0.1)
    };
    watch.look(true, 4);
    assert!(hear(&mut *p, 100.0) < -20.0);
    assert!(hear(&mut *p, 1_000.0) > 5.0);
    watch.look(false, 4);
    assert!(hear(&mut *p, 100.0).abs() < 0.1, "nobody is asking");
}

#[test]
fn a_steep_cut_in_the_bass_is_quiet() {
    // What single precision cannot do: 48 dB an octave at 30 Hz, with the
    // error it leaves behind under −110 dB.
    let mut set = band(3, Kind::HighPass, 30.0, 0.0, 0.707);
    set.push((param(3, Field::Slope), 5.0));
    let mut p = ready(BuiltinId::Eq, &set);
    let (mut l, mut r) = (tone(2_000.0, 0.5, 96_000), tone(2_000.0, 0.5, 96_000));
    play(&mut *p, &mut l, &mut r);
    let tail = &l[48_000..];
    let level = at(tail, 2_000.0);
    assert!((db(level / 0.5)).abs() < 0.01);
    for hz in [35.0, 120.0, 700.0, 5_000.0] {
        assert!(db(at(tail, hz)) < -110.0, "{} at {hz}", db(at(tail, hz)));
    }
}

/// `CARGO_PROFILE_TEST_OPT_LEVEL=3 cargo test -p applause-dsp --test eq --
/// --nocapture cost`.
#[test]
fn what_it_costs() {
    let x = noise(48_000, 0.3);
    let mut all: Vec<(u32, f32)> = Vec::new();
    for n in 0..BANDS {
        all.extend(band(n, Kind::Bell, 100.0 * (n as f32 + 1.0), 3.0, 1.0));
    }
    let mut moving = all.clone();
    moving.extend((0..BANDS).map(|n| (param(n, Field::Range), -6.0)));
    let one = band(3, Kind::Bell, 500.0, 3.0, 1.0);
    for (what, set) in [
        ("as it comes", vec![]),
        ("one band more", one),
        ("eight bands", all),
        ("eight that move", moving),
    ] {
        let ns = cost(&mut *ready(BuiltinId::Eq, &set), &x);
        println!("cost: eq, {what}: {ns:.1} ns a sample");
        assert!(ns < 4_000.0, "{what}: {ns} ns a sample");
    }
}
