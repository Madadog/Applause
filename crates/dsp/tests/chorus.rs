//! **The chorus and the flanger, measured**: how many voices there are, where
//! the comb is, and that going from the old loop to the new one and back is
//! not heard.

mod measure;

use applause_dsp_shared as _;

use applause_dsp::{Chorus as C, Flanger as F};
use applause_plugin::{BuiltinId, Plugin, SongPosition};
use measure::*;

fn chorus(settings: &[(u32, f32)]) -> Box<dyn Plugin> {
    ready(BuiltinId::Chorus, settings)
}

fn flanger(settings: &[(u32, f32)]) -> Box<dyn Plugin> {
    ready(BuiltinId::Flanger, settings)
}

/// A click through it: where each copy of it comes out on the left, and how
/// loud.
fn copies(p: &mut dyn Plugin) -> Vec<(f32, f32)> {
    let mut l = vec![0.0; 9_600];
    l[4_800] = 1.0;
    let mut r = l.clone();
    play(p, &mut l, &mut r);
    let mut out: Vec<(f32, f32)> = Vec::new();
    for (k, x) in l.iter().enumerate().filter(|(_, x)| x.abs() > 0.02) {
        let ms = (k as f32 - 4_800.0) / RATE * 1_000.0;
        match out.last_mut() {
            Some((at, level)) if ms - *at < 0.15 => {
                if x.abs() > *level {
                    (*at, *level) = (ms, x.abs());
                }
            }
            _ => out.push((ms, x.abs())),
        }
    }
    out
}

#[test]
fn every_voice_is_one_more_copy_at_a_time_of_its_own() {
    for voices in 1..=4 {
        let set = [
            (C::MIX, 1.0),
            (C::VOICES, voices as f32),
            (C::TIME, 10.0),
            (C::DEPTH, 0.0),
        ];
        let found = copies(&mut *chorus(&set));
        assert_eq!(found.len(), voices, "{found:?}");
        let latest = 10.0 * 1.43 + 4.0;
        assert!(
            found.iter().all(|(ms, _)| (8.0..latest + 0.2).contains(ms)),
            "{found:?}"
        );
    }
}

#[test]
fn more_voices_are_not_louder() {
    let loud = |voices: f32| {
        let mut p = chorus(&[(C::MIX, 1.0), (C::VOICES, voices)]);
        let (mut l, mut r) = (noise(96_000, 0.3), noise(96_000, 0.3));
        play(&mut *p, &mut l, &mut r);
        db(rms(&l[48_000..]))
    };
    let one = loud(1.0);
    for voices in [2.0, 3.0, 4.0] {
        assert!(
            (loud(voices) - one).abs() < 1.5,
            "{voices}: {} and {one}",
            loud(voices)
        );
    }
}

#[test]
fn the_comb_is_where_it_is_drawn() {
    // Standing still, so that it can be measured.
    for (feedback, mix) in [(0.5, 0.5), (-0.7, 0.5), (0.0, 1.0)] {
        let set = [
            (F::DEPTH, 0.0),
            (F::TIME, 2.0),
            (F::FEEDBACK, feedback),
            (F::MIX, mix),
        ];
        let hz = [100.0, 250.0, 500.0, 750.0, 1_000.0, 2_250.0];
        let got = response(&mut *flanger(&set), &hz);
        let said: Vec<f32> = F::response(2.0, feedback, mix, hz.into_iter()).collect();
        for ((hz, got), said) in hz.iter().zip(got).zip(said) {
            if said > -40.0 {
                assert!((got - said).abs() < 0.2, "{hz}: {got}, drawn {said}");
            }
        }
    }
}

#[test]
fn it_goes_round_with_the_song() {
    let set = [
        (F::SYNC, 1.0),
        (F::DIVISION, 5.0),
        (F::MIX, 1.0),
        (F::DEPTH, 10.0),
    ];
    let mut p = flanger(&set);
    let watch = p.watch().unwrap();
    watch.look(true, 0);
    let mut late = Vec::new();
    let mut seen = 0;
    for k in 0..200 {
        let beat = 16.0 + k as f64 * 0.02;
        p.set_song(&[SongPosition {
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
        }]);
        let (mut l, mut r) = (vec![0.3; 480], vec![0.3; 480]);
        p.process(&mut l, &mut r, &[]);
        watch.read(&mut seen, |r| late.push((beat.fract(), r[0])));
    }
    let near = |at: f64| {
        late.iter()
            .skip(40)
            .find(|(b, _)| (b - at).abs() < 0.021)
            .unwrap()
            .1
    };
    assert!(
        near(0.26) > 10.0,
        "a quarter round it is as late as it gets: {}",
        near(0.26)
    );
    assert!(
        near(0.76) < 2.0,
        "and three quarters round as early: {}",
        near(0.76)
    );
}

#[test]
fn silence_is_not_worth_drawing() {
    let mut p = chorus(&[]);
    let watch = p.watch().unwrap();
    watch.look(true, 0);
    let (mut l, mut r) = (noise(24_000, 0.3), noise(24_000, 0.3));
    play(&mut *p, &mut l, &mut r);
    let (mut l, mut r) = (vec![0.0; 48_000], vec![0.0; 48_000]);
    play(&mut *p, &mut l, &mut r);
    let (mut seen, mut all) = (watch.written() - 20, Vec::new());
    watch.read(&mut seen, |r| all.push(r.to_vec()));
    assert!(!all.is_empty() && all.windows(2).all(|w| w[0] == w[1]));
}

#[test]
fn nothing_that_is_turned_clicks() {
    let all = |id: BuiltinId, each: &[(u32, f32)]| {
        for &(knob, v) in each {
            let mut p = ready(id, &[]);
            let mut l = tone(200.0, 0.3, 144_000);
            let mut r = l.clone();
            play(&mut *p, &mut l[..48_128], &mut r[..48_128]);
            p.turn(knob, v);
            play(&mut *p, &mut l[48_128..96_128], &mut r[48_128..96_128]);
            // And back again, to the old loop.
            let back = p.params().iter().find(|i| i.id == knob).unwrap().default;
            p.turn(knob, back);
            play(&mut *p, &mut l[96_128..], &mut r[96_128..]);
            let still = bend(&tone(200.0, 0.3, 4_800));
            let now = bend(&l[40_000..]).max(bend(&r[40_000..]));
            // A voice that is hurrying is a higher note while it does.
            assert!(
                now < still * 6.0,
                "{id:?}, {knob} to {v}: {now} after {still}"
            );
        }
    };
    all(
        BuiltinId::Chorus,
        &[
            (C::RATE, 5.0),
            (C::DEPTH, 10.0),
            (C::MIX, 1.0),
            (C::VOICES, 4.0),
            (C::TIME, 25.0),
            (C::SHAPE, 4.0),
            (C::SHAPE, 2.0),
            (C::APART, 0.0),
            (C::FEEDBACK, 0.8),
            (C::LOW_CUT, 300.0),
            (C::HIGH_CUT, 900.0),
            (C::WIDTH, 2.0),
        ],
    );
    all(
        BuiltinId::Flanger,
        &[
            (F::DEPTH, 0.0),
            (F::FEEDBACK, -0.5),
            (F::MIX, 0.0),
            (F::TIME, 8.0),
            (F::SHAPE, 4.0),
            (F::SYNC, 1.0),
            (F::WIDTH, 0.0),
        ],
    );
}

#[test]
fn a_block_of_one_sample_does_not_throw_it_out_of_what_it_keeps() {
    // A voice still catching up with a knob, and a block that ends a sample
    // after the last time its speed was worked out: at 96 kHz it was sent off
    // at five samples a sample, past the newest there is.
    for id in [BuiltinId::Chorus, BuiltinId::Flanger] {
        for rate in [44_100.0, 96_000.0, 192_000.0] {
            let mut p = applause_dsp::make(id);
            p.prepare(rate, 512);
            let knobs = p.params();
            let mut from = 0;
            let sizes = [256, 512, 64, 1, 333, 480, 128, 17].into_iter().cycle();
            for (k, n) in sizes.take(2_000).enumerate() {
                if k % 3 == 0 {
                    let knob = &knobs[(k / 3 * 7) % knobs.len()];
                    p.turn(knob.id, knob.at((k * 37 % 101) as f32 / 100.0));
                }
                // Following a song too, for when it is turned to the beat.
                let beat = from as f64 / f64::from(rate) * 2.0;
                p.set_song(&[SongPosition {
                    frame: 0,
                    playing: true,
                    recording: false,
                    sample: from as i64,
                    beat,
                    tempo: 120.0,
                    meter: (4, 4),
                    bar: (beat / 4.0) as i32,
                    bar_start: (beat / 4.0).floor() * 4.0,
                    looping: None,
                }]);
                let tone = |k: usize| (k as f32 * 0.05).sin() * 0.5;
                let mut l: Vec<f32> = (from..from + n).map(tone).collect();
                let mut r = l.clone();
                p.process(&mut l, &mut r, &[]);
                from += n;
                let most = l.iter().chain(&r).fold(0.0f32, |m, x| m.max(x.abs()));
                assert!(most < 8.0, "{id:?} at {rate}, block {k}: {most}");
            }
        }
    }
}

#[test]
fn however_much_is_fed_back_it_dies_away() {
    for voices in 1..=4 {
        for back in [-0.8, 0.8] {
            let mut p = chorus(&[
                (C::VOICES, voices as f32),
                (C::FEEDBACK, back),
                (C::DEPTH, 0.0),
                (C::MIX, 1.0),
            ]);
            // A knock, with a push to one side in it, and then nothing.
            let mut l = vec![0.0; 5 * RATE as usize];
            l[..4_800].fill(0.5);
            let mut r = l.clone();
            play(&mut *p, &mut l, &mut r);
            let end = peak(&l[l.len() - 9_600..]);
            assert!(end < 0.05, "{voices} voices, {back} back: {end}");
        }
    }
}

/// `CARGO_PROFILE_TEST_OPT_LEVEL=3 cargo test -p applause-dsp --test chorus --
/// --nocapture cost`.
#[test]
fn what_it_costs() {
    let x = noise(48_000, 0.3);
    for voices in 1..=4 {
        let set = [(C::VOICES, voices as f32), (C::TIME, 15.0)];
        println!(
            "cost: chorus of {voices}: {:.1} ns a sample",
            cost(&mut *chorus(&set), &x)
        );
    }
    let set = [(F::TIME, 2.0)];
    println!(
        "cost: flanger moved: {:.1} ns a sample",
        cost(&mut *flanger(&set), &x)
    );
}
