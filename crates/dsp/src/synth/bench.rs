//! What each piece of a voice costs, for whoever makes it faster. Run it with
//! `CARGO_PROFILE_TEST_OPT_LEVEL=3 cargo test -p applause-dsp --lib
//! synth::bench -- --ignored --nocapture`.

use super::filter::{Channel, Kind, Lanes, Tuned, ABREAST};
use super::osc::{Form, Phases, Ramp, TICK};
use std::hint::black_box;

fn time(name: &str, mut f: impl FnMut()) {
    let mut best = f64::MAX;
    for _ in 0..20 {
        let began = std::time::Instant::now();
        for _ in 0..5_000 {
            f();
        }
        best = best.min(began.elapsed().as_nanos() as f64 / (5_000 * TICK) as f64);
    }
    println!("{name}: {best:.2} ns a sample");
}

#[test]
#[ignore = "a measurement"]
fn what_each_piece_costs() {
    let width = Ramp::new(0.3, 0.31, 0);
    for (name, place) in [
        ("sine", 0.0),
        ("sine and triangle", 0.5),
        ("triangle and saw", 1.5),
        ("saw", 2.0),
        ("saw and square", 2.5),
        ("pulse", 4.0),
    ] {
        let form = Form::new(place, place, width, 0, 0.01);
        let mut at = 0u32;
        time(name, || {
            at = at.wrapping_add(black_box(123_456_789));
            let w = form.wave(&Phases::steady(black_box(at), 40_000_000));
            black_box(w);
        });
        time(&format!("{name}, synced"), || {
            at = at.wrapping_add(black_box(123_456_789));
            let w = form.synced(&Phases::steady(black_box(at), 40_000_000), 1.5);
            black_box(w);
        });
    }
    let push = [0.1; TICK];
    time("pushing", || {
        let p = Phases::steady(black_box(77), 40_000_000);
        black_box(p.pushed(black_box(&push), &mut 0, None));
    });
    for kind in Kind::ALL {
        let a = Tuned::new(kind, 900.0, 2.0, 48_000.0);
        let b = Tuned::new(kind, 950.0, 2.0, 48_000.0);
        let mut x = [0.1; TICK];
        let mut ch = [Channel::default(); ABREAST];
        time(&format!("{kind:?}, four channels"), || {
            let mut lanes = Lanes::of([0, 1, 2, 3].map(|n: usize| (black_box(&x), &ch[n], a, b)));
            lanes.run(kind, 0);
            x = lanes.out()[1];
            for (n, ch) in ch.iter_mut().enumerate() {
                lanes.leave(n, ch);
            }
            black_box(&x);
            x = [0.1; TICK];
        });
    }
    let mut ch = Channel::default();
    let mut x = [0.3; TICK];
    for drive in [0.0, 0.5] {
        time(&format!("drive {drive}"), || {
            ch.drive(black_box(&mut x), Ramp::new(drive, drive, 0));
        });
    }
}

#[test]
#[ignore = "a measurement"]
fn what_a_voice_costs_before_it_makes_a_sound() {
    use super::{param, PolySynth};
    use applause_plugin::{NoteEvent, Plugin};
    let mut p = PolySynth::new();
    p.prepare(48_000.0, 512);
    p.set_param(param::MENV_DECAY, 1.0);
    p.set_param(param::SUSTAIN, 1.0);
    let on = NoteEvent::On {
        frame: 0,
        pitch: 50,
        velocity: 1.0,
        channel: 0,
    };
    p.process(&mut [0.0; 512], &mut [0.0; 512], &[on]);
    let (set, hands) = (p.set, p.hands);
    let mut v = p.voices[0];
    super::voice::pieces(&mut v, &set, &hands, &mut |name, f| time(name, f));
}
