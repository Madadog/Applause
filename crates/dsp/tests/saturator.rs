//! **The saturator, measured**: the overtones each curve adds, and how little
//! of what does not fit comes back down.

mod measure;

use applause_dsp_shared as _;

use applause_dsp::effects::saturator::Curve;
use applause_dsp::Saturator as S;
use applause_plugin::{BuiltinId, Plugin};
use measure::*;

fn of(settings: &[(u32, f32)]) -> Box<dyn Plugin> {
    ready(BuiltinId::Saturator, settings)
}

/// A tone through it, settled.
fn through(settings: &[(u32, f32)], hz: f32, level: f32) -> Vec<f32> {
    let mut p = of(settings);
    let mut l = tone(hz, level, 96_000);
    let mut r = l.clone();
    play(&mut *p, &mut l, &mut r);
    l.split_off(48_000)
}

#[test]
fn bent_clean_nothing_folds_back() {
    for (k, curve) in Curve::ALL.into_iter().enumerate() {
        let set = |clean: f32| [(S::DRIVE, 4.0), (S::CURVE, k as f32), (S::CLEAN, clean)];
        // 7 kHz: its fifth overtone is 35 kHz, which folds to 13, and its
        // seventh to 1.
        let folded = |clean: f32| {
            let x = through(&set(clean), 7_000.0, 0.5);
            let body = db(at(&x, 7_000.0));
            db(at(&x, 13_000.0)).max(db(at(&x, 1_000.0))) - body
        };
        let (rough, clean) = (folded(0.0), folded(1.0));
        println!("{curve:?}: {rough:.0} dB folded as it comes, {clean:.0} clean");
        assert!(rough > -60.0, "{curve:?}: nothing to see, {rough}");
        assert!(clean < -70.0, "{curve:?}: {clean}");
    }
}

/// What is not `hz` or an overtone of it, under 16 kHz, against `hz`.
fn folded(x: &[f32], hz: f32) -> f32 {
    let own = |f: f32| (f / hz - (f / hz).round()).abs() < 1e-4;
    let back = (2..60).map(|k| k as f32 * hz);
    let back = back.map(|f| (f - RATE * (f / RATE).round()).abs());
    let back = back.filter(|f| *f < 16_000.0 && *f > 1.0 && !own(*f));
    db(back.map(|f| at(x, f)).fold(0.0, f32::max)) - db(at(x, hz))
}

#[test]
fn driven_hard_the_clean_way_is_still_clean() {
    for (k, curve) in Curve::ALL.into_iter().enumerate() {
        let mut line = format!("{curve:?}, driven by 12:");
        for hz in [1_000.0, 2_500.0, 5_000.0, 7_000.0, 10_000.0] {
            let of = |clean: f32| {
                let set = [(S::DRIVE, 12.0), (S::CURVE, k as f32), (S::CLEAN, clean)];
                folded(&through(&set, hz, 0.5), hz)
            };
            let (rough, clean) = (of(0.0), of(1.0));
            line += &format!(" {rough:.0} -> {clean:.0}");
            assert!(clean < -60.0, "{curve:?}, {hz}: {clean}");
        }
        println!("{line} dB");
    }
}

#[test]
fn the_clean_way_says_how_late_it_is_and_is_that_late() {
    let x = noise(4_800, 0.4);
    // To the bit.
    let late = |p: &mut dyn Plugin| {
        let (mut l, mut r) = (x.clone(), x.clone());
        play(p, &mut l, &mut r);
        (0..9).find(|k| l[*k..] == x[..x.len() - k])
    };
    assert_eq!(of(&[]).settled(), Some(S::CLEAN));
    let mut rough = of(&[(S::MIX, 0.0)]);
    let mut clean = of(&[(S::MIX, 0.0), (S::CLEAN, 1.0)]);
    assert_eq!((rough.latency(), clean.latency()), (0, 4));
    assert_eq!((late(&mut *rough), late(&mut *clean)), (Some(0), Some(4)));
    // Turned while it plays it stays what it said.
    rough.turn(S::CLEAN, 1.0);
    clean.turn(S::CLEAN, 0.0);
    assert_eq!((rough.latency(), clean.latency()), (0, 4));
    assert_eq!(late(&mut *clean), Some(4));
}

#[test]
fn what_is_left_alone_lines_up_with_what_goes_through() {
    let x = noise(9_600, 0.4);
    for above in [110.0, 300.0, 1_000.0] {
        let mut p = of(&[(S::MIX, 0.0), (S::CLEAN, 1.0), (S::ABOVE, above)]);
        let (mut l, mut r) = (x.clone(), x.clone());
        play(&mut *p, &mut l, &mut r);
        let off = l[4..].iter().zip(&x);
        let off = off.fold(0.0f32, |m, (y, x)| m.max((y - x).abs()));
        assert!(off < 1e-6, "{above}: {off}");
    }
}

#[test]
fn a_block_of_any_size_is_the_same_sound() {
    let x: Vec<f32> = tone(330.0, 0.5, 9_600);
    let run = |size: usize| {
        let mut p = of(&[(S::CLEAN, 1.0), (S::DRIVE, 5.0), (S::ABOVE, 200.0)]);
        let (mut l, mut r) = (x.clone(), x.clone());
        for (k, (l, r)) in l.chunks_mut(2_400).zip(r.chunks_mut(2_400)).enumerate() {
            match k {
                1 => p.turn(S::CURVE, 1.0),
                2 => p.turn(S::CLEAN, 0.0),
                3 => p.turn(S::MIX, 0.5),
                _ => (),
            }
            for (l, r) in l.chunks_mut(size).zip(r.chunks_mut(size)) {
                p.process(l, r, &[]);
            }
        }
        l
    };
    let whole = run(2_400);
    for size in [1, 7, 32, 100] {
        assert!(run(size) == whole, "{size}");
    }
}

#[test]
fn the_clean_way_is_level_to_the_top() {
    let mut p = of(&[(S::MIX, 0.0), (S::CLEAN, 1.0)]);
    let hz = [50.0, 1_000.0, 10_000.0, 18_000.0, 20_000.0];
    for (hz, got) in hz.iter().zip(response(&mut *p, &hz)) {
        assert!(got.abs() < 0.05, "{hz}: {got} dB");
    }
}

#[test]
fn a_tube_has_even_overtones_and_the_others_none() {
    for (k, curve) in Curve::ALL.into_iter().enumerate() {
        let x = through(&[(S::DRIVE, 3.0), (S::CURVE, k as f32)], 500.0, 0.3);
        let second = db(at(&x, 1_000.0)) - db(at(&x, 500.0));
        match curve {
            Curve::Tube => assert!(second > -30.0, "{second}"),
            _ => assert!(second < -90.0, "{curve:?}: {second}"),
        }
        let middle = x.iter().sum::<f32>() / x.len() as f32;
        assert!(middle.abs() < 1e-3, "{curve:?} leans: {middle}");
    }
}

#[test]
fn what_is_quiet_goes_through_as_it_is() {
    for k in 0..5 {
        let x = through(&[(S::DRIVE, 1.0), (S::CURVE, k as f32)], 500.0, 1e-3);
        assert!((db(at(&x, 500.0)) + 60.0).abs() < 0.05);
    }
}

#[test]
fn only_what_is_above_is_bent() {
    let third = |hz: f32, above: f32| {
        let x = through(&[(S::DRIVE, 10.0), (S::ABOVE, above)], hz, 0.5);
        db(at(&x, hz * 3.0)) - db(at(&x, hz))
    };
    assert!(third(50.0, 20.0) > -15.0);
    assert!(third(50.0, 1_000.0) < third(50.0, 20.0) - 10.0);
    assert!(third(3_000.0, 300.0) > -15.0, "the top is bent as it was");
}

#[test]
fn the_tone_tips_about_the_middle() {
    let mut p = of(&[(S::MIX, 0.0), (S::TONE, 1.0)]);
    let [low, high] = response(&mut *p, &[50.0, 12_000.0])[..] else {
        unreachable!()
    };
    assert!(
        (low + 6.0).abs() < 0.6 && (high - 6.0).abs() < 0.6,
        "{low} {high}"
    );
}

#[test]
fn auto_gain_keeps_a_middling_sound_as_loud() {
    for (k, curve) in Curve::ALL.into_iter().enumerate().take(4) {
        for drive in [2.0, 6.0, 16.0] {
            let set = [(S::DRIVE, drive), (S::CURVE, k as f32), (S::AUTO, 1.0)];
            let x = through(&set, 500.0, 0.25);
            let by = db(rms(&x)) - db(0.25 * std::f32::consts::FRAC_1_SQRT_2);
            assert!(by.abs() < 3.1, "{curve:?} at {drive}: {by}");
        }
    }
}

#[test]
fn auto_gain_turns_down_only_what_was_bent() {
    let loud = |set: &[(u32, f32)], hz: f32| {
        let x = through(
            &[&[(S::DRIVE, 16.0), (S::AUTO, 1.0)], set].concat(),
            hz,
            0.25,
        );
        db(at(&x, hz)) - db(0.25)
    };
    assert!(loud(&[(S::MIX, 0.0)], 500.0).abs() < 0.1, "all of it dry");
    let spared = loud(&[(S::ABOVE, 1_000.0)], 40.0);
    assert!(spared.abs() < 1.0, "the bottom was left alone: {spared}");
}

#[test]
fn nothing_that_is_turned_clicks() {
    for (id, v) in [
        (S::DRIVE, 6.0),
        (S::MIX, 0.0),
        (S::OUTPUT, 6.0),
        (S::CURVE, 2.0),
        (S::CURVE, 4.0),
        (S::CLEAN, 1.0),
        (S::TONE, 1.0),
        (S::ABOVE, 400.0),
        (S::AUTO, 1.0),
    ] {
        let mut p = of(&[]);
        let mut l = tone(200.0, 0.3, 96_000);
        let mut r = l.clone();
        play(&mut *p, &mut l[..48_128], &mut r[..48_128]);
        p.turn(id, v);
        play(&mut *p, &mut l[48_128..], &mut r[48_128..]);
        let still = bend(&l[40_000..48_000]).max(bend(&l[72_000..]));
        let now = bend(&l[40_000..]);
        assert!(now < still * 1.6 + 2e-4, "{id} to {v}: {now} after {still}");
    }
}

/// `CARGO_PROFILE_TEST_OPT_LEVEL=3 cargo test -p applause-dsp --test saturator
/// -- --nocapture cost`.
#[test]
fn what_it_costs() {
    let x = noise(48_000, 0.4);
    for (k, curve) in Curve::ALL.into_iter().enumerate() {
        let way = |clean: f32| {
            let set = [(S::CURVE, k as f32), (S::CLEAN, clean)];
            cost(&mut *of(&set), &x)
        };
        println!(
            "cost: saturator, {curve:?}: {:.1} ns a sample, {:.1} clean",
            way(0.0),
            way(1.0)
        );
    }
}
