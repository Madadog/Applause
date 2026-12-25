//! **The filter, measured**: that its drawing is what it does, that it follows
//! what it is told to follow, and that it changes hands without a sound.

mod measure;

use applause_dsp_shared as _;

use applause_dsp::effects::filter::{Settings, MODES};
use applause_dsp::{Filter as F, LowPass};
use applause_plugin::{BuiltinId, Plugin, SongPosition};
use measure::*;

fn of(settings: &[(u32, f32)]) -> Box<dyn Plugin> {
    ready(BuiltinId::Filter, settings)
}

fn song(beat: f64) -> SongPosition {
    SongPosition {
        frame: 0,
        playing: true,
        recording: false,
        sample: 0,
        beat,
        tempo: 120.0,
        meter: (4, 4),
        bar: 0,
        bar_start: 0.0,
        looping: None,
    }
}

#[test]
fn its_drawing_is_what_it_does() {
    let hz = [60.0, 250.0, 700.0, 1_000.0, 1_500.0, 4_000.0, 12_000.0];
    for (mode, name) in MODES.iter().enumerate() {
        for steep in [0.0, 1.0] {
            let set = [
                (F::MODE, mode as f32),
                (F::CUTOFF, 900.0),
                (F::Q, 2.0),
                (F::GAIN, 9.0),
                (F::SLOPE, steep),
            ];
            let got = response(&mut *of(&set), &hz);
            let value = |id: u32| set.iter().find(|(i, _)| *i == id).unwrap().1;
            let said = Settings::read(value);
            for ((hz, got), said) in
                hz.iter()
                    .zip(got)
                    .zip(said.response(900.0, RATE, hz.into_iter()))
            {
                if said > -70.0 {
                    assert!(
                        (got - said).abs() < 0.15,
                        "{name} at {hz}: {got}, drawn {said}"
                    );
                }
            }
        }
    }
}

#[test]
fn a_steep_one_falls_twice_as_fast() {
    let fall = |steep: f32| {
        let got = response(
            &mut *of(&[(F::CUTOFF, 500.0), (F::SLOPE, steep)]),
            &[2_000.0, 4_000.0],
        );
        got[0] - got[1]
    };
    assert!((fall(0.0) - 12.0).abs() < 1.0 && (fall(1.0) - 24.0).abs() < 1.5);
}

/// A tone at the cutoff with every other setting changed under it: nothing is
/// to be heard but the change.
#[test]
fn nothing_that_is_turned_clicks() {
    let each = [
        (F::CUTOFF, 4_000.0),
        (F::CUTOFF, 60.0),
        (F::Q, 6.0),
        (F::SLOPE, 1.0),
        (F::DRIVE, 12.0),
        (F::FOLLOW, 3.0),
        (F::SWEEP, 2.0),
        (F::MIX, 0.0),
        (F::MODE, 1.0),
        (F::MODE, 3.0),
        (F::MODE, 4.0),
    ];
    for (id, v) in each {
        let mut p = of(&[(F::CUTOFF, 800.0), (F::GAIN, 6.0)]);
        let mut l = tone(200.0, 0.3, 96_000);
        let mut r = l.clone();
        play(&mut *p, &mut l[..48_128], &mut r[..48_128]);
        p.turn(id, v);
        play(&mut *p, &mut l[48_128..], &mut r[48_128..]);
        let still = bend(&l[40_000..48_000]).max(bend(&l[72_000..]));
        let now = bend(&l[40_000..]);
        assert!(now < still * 2.0 + 3e-4, "{id} to {v}: {now} after {still}");
    }
}

#[test]
fn it_goes_back_to_the_old_arithmetic_without_a_sound() {
    for id in [BuiltinId::Filter, BuiltinId::LowPass] {
        let knob = match id {
            BuiltinId::Filter => F::CUTOFF,
            _ => LowPass::CUTOFF,
        };
        let mut moved = ready(id, &[(knob, 1_000.0)]);
        let mut still = ready(id, &[(knob, 1_000.0)]);
        let mut x = tone(300.0, 0.5, 96_000);
        let mut y = x.clone();
        let mut spare = x.clone();
        for k in 0..750 {
            if k == 100 {
                moved.turn(knob, 3_000.0);
            }
            if k == 130 {
                moved.turn(knob, 1_000.0);
            }
            let at = k * 128..(k + 1) * 128;
            moved.process(&mut x[at.clone()], &mut spare[at.clone()], &[]);
            still.process(&mut y[at.clone()], &mut spare[at], &[]);
        }
        let off = |from: usize| {
            let by: Vec<f32> = x[from..]
                .iter()
                .zip(&y[from..])
                .map(|(a, b)| a - b)
                .collect();
            db(peak(&by))
        };
        assert!(off(48_000) < -90.0, "{id:?}: {}", off(48_000));
        assert!(
            bend(&x[12_000..]) < 1.3 * bend(&y[12_000..]) + 1e-4,
            "{id:?}"
        );
    }
}

#[test]
fn it_opens_with_the_sound_and_with_whatever_else_it_listens_to() {
    let top = |follow: f32, level: f32| {
        let mut p = of(&[(F::CUTOFF, 300.0), (F::FOLLOW, follow)]);
        let mut l = tone(2_000.0, level, 48_000);
        let mut r = l.clone();
        play(&mut *p, &mut l, &mut r);
        db(at(&l[24_000..], 2_000.0)) - db(level)
    };
    assert!((top(0.0, 0.5) - top(0.0, 0.01)).abs() < 0.1);
    assert!(top(4.0, 0.5) > top(4.0, 0.01) + 12.0);

    let keyed = |key: f32| {
        let mut p = of(&[(F::CUTOFF, 300.0), (F::FOLLOW, 4.0)]);
        let mut l = tone(2_000.0, 0.01, 48_000);
        let mut r = l.clone();
        for (l, r) in l.chunks_mut(480).zip(r.chunks_mut(480)) {
            p.set_sidechain(&[key; 480]);
            p.process(l, r, &[]);
        }
        db(rms(&l[24_000..]))
    };
    assert!(keyed(0.8) > keyed(0.0) + 15.0);
}

#[test]
fn it_sweeps_where_the_song_is() {
    // A square a beat long at 120: half a second, the first half of it open.
    let set = [
        (F::CUTOFF, 1_000.0),
        (F::SWEEP, 3.0),
        (F::SYNC, 1.0),
        (F::DIVISION, 5.0),
        (F::SHAPE, 4.0),
    ];
    let mut p = of(&set);
    assert!(p.follows_song());
    let mut l = tone(4_000.0, 0.3, 48_000);
    let mut r = l.clone();
    for (k, (l, r)) in l.chunks_mut(480).zip(r.chunks_mut(480)).enumerate() {
        p.set_song(&[song(8.0 + k as f64 * 0.02)]);
        p.process(l, r, &[]);
    }
    let loud = |from: f32| {
        let from = (from * RATE) as usize;
        db(rms(&l[from..from + 4_800]))
    };
    assert!(loud(0.05) > loud(0.30) + 25.0);
    assert!((loud(0.55) - loud(0.05)).abs() < 0.5);
}

#[test]
fn the_sides_can_be_swept_apart() {
    let apart = |spread: f32| {
        let mut p = of(&[(F::SWEEP, 2.0), (F::RATE, 2.0), (F::SPREAD, spread)]);
        let (mut l, mut r) = (tone(2_000.0, 0.3, 48_000), tone(2_000.0, 0.3, 48_000));
        play(&mut *p, &mut l, &mut r);
        let by: Vec<f32> = l.iter().zip(&r).map(|(l, r)| l - r).collect();
        rms(&by)
    };
    assert_eq!(apart(0.0), 0.0);
    assert!(apart(180.0) > 0.02);
}

#[test]
fn it_says_where_it_is_while_it_is_watched() {
    let mut p = of(&[(F::SWEEP, 1.0), (F::RATE, 5.0)]);
    let watch = p.watch().unwrap();
    let mut x = tone(200.0, 0.3, 48_000);
    let mut y = x.clone();
    play(&mut *p, &mut x, &mut y);
    assert_eq!(watch.written(), 0, "nobody is looking");
    watch.look(true, 0);
    play(&mut *p, &mut x, &mut y);
    let (mut seen, mut low, mut high) = (0, f32::MAX, 0.0f32);
    watch.read(&mut seen, |r| (low, high) = (low.min(r[0]), high.max(r[0])));
    assert!(
        (480.0..560.0).contains(&low) && (1_800.0..2_020.0).contains(&high),
        "{low} {high}"
    );
}

/// `CARGO_PROFILE_TEST_OPT_LEVEL=3 cargo test -p applause-dsp --test filter --
/// --nocapture cost`.
#[test]
fn what_it_costs() {
    let x = noise(48_000, 0.3);
    let say = |what: &str, set: &[(u32, f32)]| {
        println!(
            "cost: filter, {what}: {:.1} ns a sample",
            cost(&mut *of(set), &x)
        );
    };
    say("as it comes", &[]);
    say("steep", &[(F::SLOPE, 1.0)]);
    say("following", &[(F::FOLLOW, 2.0)]);
    say("swept", &[(F::SWEEP, 2.0)]);
    say("driven", &[(F::DRIVE, 12.0)]);
    say(
        "everything",
        &[
            (F::SLOPE, 1.0),
            (F::FOLLOW, 2.0),
            (F::SWEEP, 2.0),
            (F::SPREAD, 90.0),
            (F::DRIVE, 12.0),
            (F::MIX, 0.8),
        ],
    );
}
