//! What each oscillator's waves look like, against what is known of the
//! circuits. The spectra and aliasing are in `tests/analog_osc.rs`.

use super::*;

const RATE: f32 = 96_000.0;

fn made(model: usize, pitch: f32, d: impl Fn(usize) -> Drive, n: usize) -> Vec<[f32; N_OUTS]> {
    let mut o = Osc::new();
    o.set_model(model);
    o.prepare(RATE, Quality::Good);
    (0..n)
        .map(|i| {
            let mut dr = d(i);
            dr.pitch = pitch;
            o.tick(&dr, ALL)
        })
        .collect()
}

fn plain(_: usize) -> Drive {
    Drive::default()
}

#[test]
fn every_model_sounds_at_the_pitch_asked_for() {
    for (m, model) in MODELS.iter().enumerate() {
        // A4: 440 Hz, counted by the saw's (or the sine's) upward crossings.
        let out = made(m, 0.75, plain, 96_000);
        let w = if m == 6 { SINE } else { SAW };
        let sign = if m == 3 { -1.0 } else { 1.0 };
        let mut crossings = 0;
        for i in 1..out.len() {
            let (a, b) = (out[i - 1][w] * sign, out[i][w] * sign);
            if a < 0.0 && b >= 0.0 {
                crossings += 1;
            }
        }
        let hz = 440.0;
        assert!(
            (crossings as f32 - hz).abs() <= 2.0,
            "{}: {crossings}",
            model.name
        );
    }
}

#[test]
fn a_saw_cores_reset_dips_under_the_bottom() {
    // At 110 Hz on the Saw Core the 3 us reset is a third of a sample at 96
    // kHz: what is left of the dip after band limiting is still under −1.
    let out = made(0, -1.25, plain, 9600);
    let low = out.iter().map(|o| o[SAW]).fold(0.0f32, f32::min);
    assert!(low < -1.0, "{low}");
}

#[test]
fn the_ms20s_saw_falls() {
    let out = made(3, 0.0, plain, 2000);
    let rising = out.windows(2).filter(|w| w[1][SAW] > w[0][SAW]).count();
    assert!(rising < 1000 / 3, "{rising}");
}

#[test]
fn its_squares_tilt_as_coupling_capacitors_make_them() {
    // A 50 Hz square on the MS-20: each half droops towards the middle.
    let out = made(3, -2.385, plain, 96_000);
    let half = (RATE / 50.0 / 2.0) as usize;
    let start = 48_000;
    let first = out[start..start + half]
        .iter()
        .position(|o| o[PULSE] > 0.5)
        .unwrap()
        + start;
    let early = out[first + 50][PULSE];
    let late = out[first + half - 200][PULSE];
    assert!(early > late + 0.05, "{early} {late}");
}

#[test]
fn the_dco_never_drifts_and_the_others_do() {
    let wander = |m: usize| {
        let mut o = Osc::new();
        o.set_model(m);
        o.prepare(RATE, Quality::Good);
        o.set_spread(9, 1.0);
        let start = o.hz(0.0);
        let mut most = 0.0f32;
        for _ in 0..(RATE as usize * 4) {
            o.tick(&Drive::default(), 0);
            most = most.max((1200.0 * (o.hz(0.0) / start).log2()).abs());
        }
        most
    };
    assert_eq!(wander(2), 0.0);
    assert!(wander(4) > 0.3, "{}", wander(4));
}

#[test]
fn two_copies_are_tuned_apart_and_a_perfect_one_is_not() {
    let hz = |seed, amount| {
        let mut o = Osc::new();
        o.set_model(0);
        o.prepare(RATE, Quality::Good);
        o.set_spread(seed, amount);
        o.hz(0.0)
    };
    assert_eq!(hz(1, 0.0), hz(2, 0.0));
    let cents = 1200.0 * (hz(1, 1.0) / hz(2, 1.0)).log2();
    assert!(cents.abs() > 0.1 && cents.abs() < 20.0, "{cents}");
}

#[test]
fn high_notes_go_flat_on_a_saw_core_and_not_on_the_dco() {
    let cents = |m: usize, pitch: f32| {
        let mut o = Osc::new();
        o.set_model(m);
        o.prepare(RATE, Quality::Good);
        let want = MIDDLE_C * 2f32.powf(pitch);
        1200.0 * (o.hz(pitch) / want).log2()
    };
    assert!(cents(0, 0.0).abs() < 0.5);
    // C8, 4186 Hz.
    assert!(cents(0, 4.0) < -3.0, "{}", cents(0, 4.0));
    assert!(cents(3, 4.0) < cents(1, 4.0));
    assert!(cents(2, 4.0).abs() < 0.01);
}

#[test]
fn a_dcos_period_is_a_whole_number_of_clock_ticks() {
    let mut o = Osc::new();
    o.set_model(2);
    o.prepare(RATE, Quality::Good);
    let step = o.dco_step(4186.0 / RATE);
    let ticks = 8.0e6 / (step * RATE);
    assert!((ticks - ticks.round()).abs() < 1e-2, "{ticks}");
}

#[test]
fn linear_fm_runs_a_triangle_core_backwards_and_stalls_a_saw_core() {
    let back = |m: usize| {
        let out = made(
            m,
            0.0,
            |_| Drive {
                linear: -2.0,
                ..Drive::default()
            },
            2000,
        );
        // Rounded or not, a triangle that moves at all moves by more than this.
        out.windows(2)
            .filter(|w| (w[1][TRI] - w[0][TRI]).abs() > 2e-3)
            .count()
    };
    assert!(back(5) > 1500);
    assert!(back(1) < 50);
}

#[test]
fn hard_sync_makes_the_slave_repeat_at_the_masters_rate() {
    let mut master = Osc::new();
    let mut slave = Osc::new();
    for o in [&mut master, &mut slave] {
        o.set_model(1);
        o.prepare(RATE, Quality::Good);
    }
    let mut out = Vec::new();
    for _ in 0..19_200 {
        master.tick(&Drive::default(), 1);
        let d = Drive {
            pitch: 0.83,
            sync: master.reset_ago(),
            ..Drive::default()
        };
        out.push(slave.tick(&d, 1)[SAW]);
    }
    // One period of the master later, the slave is where it was.
    let period = RATE / MIDDLE_C;
    let a = &out[9600..9700];
    let shift = period.round() as usize;
    let b = &out[9600 + shift..9700 + shift];
    let err: f32 = a.iter().zip(b).map(|(x, y)| (x - y).abs()).sum::<f32>() / 100.0;
    // The period is not a whole number of samples: allow for the fraction.
    assert!(err < 0.08, "{err}");
}

#[test]
fn the_complex_oscillators_timbre_adds_partials() {
    let bright = |timbre: f32| {
        let mut o = Osc::new();
        o.set_model(6);
        o.prepare(RATE, Quality::Good);
        o.set_knob(2, timbre);
        let out: Vec<f32> = (0..9600)
            .map(|_| o.tick(&Drive::default(), 1)[SAW])
            .collect();
        // How much the wave changes from sample to sample: its brightness.
        out.windows(2).map(|w| (w[1] - w[0]).abs()).sum::<f32>()
    };
    assert!(bright(0.8) > 2.0 * bright(0.0));
}

#[test]
fn nothing_is_made_that_is_not_wanted() {
    let mut o = Osc::new();
    o.prepare(RATE, Quality::Good);
    for _ in 0..1000 {
        let out = o.tick(&Drive::default(), 1 << SAW);
        assert_eq!(out[PULSE], 0.0);
        assert_eq!(out[SUB], 0.0);
    }
}
