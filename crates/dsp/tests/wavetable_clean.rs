//! **How much whistles**: what comes out of the wavetable synthesiser that is
//! at no harmonic of the note, for every module and every warp, at each of the
//! three qualities.
//!
//! It is a table and a set of limits. Everything is measured up to 15 kHz, as
//! power against the whole, with one note held long enough for lines a hertz
//! apart. A patch of which every part is a harmonic of the note can only have
//! something else in it by folding.
//!
//! ```text
//! cargo test -p applause-dsp --test wavetable_clean -- --nocapture
//! ```

use applause_dsp_shared as _;
mod measure;
mod wavetables;

use applause_dsp::wavetable::params::{self, cell, filter, knob, osc, side, way, Kind, Module, Way};
use applause_dsp::wavetable::tables;
use applause_dsp::wavetable::warps;
use wavetables::*;

type Sets = Vec<(u32, f32)>;

/// Under 15 kHz at each quality, in dB.
fn whistles(sets: &[(u32, f32)], pitch: u8) -> [f64; 3] {
    [0.0, 1.0, 2.0].map(|quality| {
        let sets = [&with(sets)[..], &[(params::QUALITY, quality)]].concat();
        strangers(&held(RATE, &sets, pitch), hz(pitch), 48e3, 15_000.0)
    })
}

/// Say what there is, and which are over what they may be at the middle quality
/// and at the best.
fn table(cases: Vec<(String, u8, Sets, [f64; 2])>) {
    println!("{:46}{:>8}{:>8}{:>8}", "whistling under 15 kHz, dB", "eco", "good", "best");
    let mut wrong = Vec::new();
    for (name, pitch, sets, most) in cases {
        let is = whistles(&sets, pitch);
        println!("{name:46}{:8.1}{:8.1}{:8.1}", is[0], is[1], is[2]);
        if is[1] > most[0] || is[2] > most[1] {
            wrong.push((name, is, most));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

fn named(name: &str) -> f32 {
    let at = tables::names().iter().position(|n| *n == name);
    at.unwrap_or_else(|| panic!("there is no table called {name}")) as f32
}

/// The table whose last frame has the most edge.
fn saw() -> [(u32, f32); 2] {
    [(osc(0, knob::TABLE), named("Soft saw")), (osc(0, knob::POSITION), 1.0)]
}

#[test]
fn modules() {
    let is = |m: Module, more: &[(u32, f32)]| [&[module(m)], more].concat();
    let k = |what: u32, v: f32| (osc(0, what), v);
    let mut all = Vec::new();
    let mut case = |name: &str, sets: Sets, most: [f64; 2]| {
        for (note, pitch) in [("C5", 72), ("C7", 96)] {
            all.push((format!("{name}, {note}"), pitch, sets.clone(), most));
        }
    };
    case("a table, a saw", saw().to_vec(), [-80.0, -80.0]);
    let away = |x: f32| [&saw()[..], &[k(knob::POSITION, x)]].concat();
    case("a table, between two frames", away(0.37), [-80.0, -80.0]);
    case("analog, saw", is(Module::Analog, &[]), [-80.0, -80.0]);
    case("analog, pulse of a fifth", is(Module::Analog, &[k(knob::SHAPE, 1.0), k(knob::PULSE, 0.2)]), [-70.0, -70.0]);
    case("analog, between saw and pulse", is(Module::Analog, &[k(knob::SHAPE, 0.8)]), [-70.0, -70.0]);
    case("analog, saw, synced", is(Module::Analog, &[k(knob::SYNC, 0.4)]), [-45.0, -55.0]);
    case("FM stack, depth a half", is(Module::Stack, &[k(knob::DEPTH_1, 0.5)]), [-70.0, -80.0]);
    case(
        "FM stack, both, fed back",
        is(Module::Stack, &[k(knob::DEPTH_1, 0.5), k(knob::DEPTH_2, 0.4), k(knob::FEEDBACK, 0.4)]),
        [-35.0, -50.0],
    );
    case("phase bend, half", is(Module::Bent, &[k(knob::BEND, 0.5)]), [-55.0, -65.0]);
    case("phase bend, all the way", is(Module::Bent, &[k(knob::BEND, 1.0)]), [-40.0, -50.0]);
    case(
        "phase bend, peak",
        is(Module::Bent, &[k(knob::FIRST, 5.0), k(knob::BEND, 0.5), k(knob::RESONANCE, 0.5)]),
        [-40.0, -50.0],
    );
    case("harmonics, all of them", is(Module::Harmonics, &[k(knob::COUNT, 64.0), k(knob::TILT, 0.8)]), [-75.0, -75.0]);
    case("pluck", is(Module::Pluck, &[]), [-60.0, -60.0]);
    table(all);
}

#[test]
fn warps() {
    let mut all = Vec::new();
    for (n, kind) in warps::Kind::ALL.into_iter().enumerate().skip(1) {
        for (wave, sets) in [("sine", Sets::new()), ("saw", saw().to_vec())] {
            // There is only the one harmonic to cut.
            if kind == warps::Kind::LowCut && wave == "sine" {
                continue;
            }
            for amount in [0.3f32, 0.8] {
                let sets = [&sets[..], &[(osc(0, knob::WARP_A), n as f32), (osc(0, knob::AMOUNT_A), amount)]].concat();
                // A saw that is bent has no end to its harmonics where it is
                // bent most, and steps are edges.
                let most = match (kind.spectral(), wave) {
                    (true, _) => [-68.0, -68.0],
                    (_, "sine") => [-40.0, -46.0],
                    _ => [-26.0, -32.0],
                };
                all.push((format!("{} {amount} of a {wave}, C5", kind.name()), 72, sets, most));
            }
        }
    }
    table(all);
}

/// One pushing another, and filters that bend what goes through them.
#[test]
fn pushes_and_filters() {
    let push = |how: Way, amount: f32| {
        vec![
            (osc(1, knob::ON), 1.0),
            (osc(1, knob::LEVEL), 0.0),
            (osc(1, knob::COARSE), 12.0),
            (cell(0, 1), amount),
            (way(0, 1), how as u8 as f32),
        ]
    };
    let more = |a: Sets, b: &[(u32, f32)]| [&a[..], b].concat();
    let through = |kind: Kind, cutoff: f32, drive: f32| {
        let sets = more(saw().to_vec(), &filtered(kind, cutoff, 0.6));
        more(sets, &[(filter(0, side::DRIVE), drive)])
    };
    table(vec![
        ("a sine by a sine, phase, C5".into(), 72, push(Way::Phase, 0.45), [-80.0, -80.0]),
        ("a sine by a sine, phase, C7".into(), 96, push(Way::Phase, 0.45), [-70.0, -80.0]),
        ("a sine by a sine, frequency, C5".into(), 72, push(Way::Frequency, 0.4), [-80.0, -80.0]),
        ("a saw by a sine, ring, C5".into(), 72, more(push(Way::Ring, 1.0), &saw()), [-60.0, -60.0]),
        ("a saw by a sine, phase, C5".into(), 72, more(push(Way::Phase, 0.45), &saw()), [-32.0, -38.0]),
        ("a sine fed back, C5".into(), 72, vec![(cell(0, 0), 0.4)], [-60.0, -70.0]),
        ("a saw through a clean filter, C5".into(), 72, through(Kind::Low24, 2_000.0, 0.0), [-75.0, -75.0]),
        ("the same, driven hard".into(), 72, through(Kind::Low24, 2_000.0, 0.8), [-50.0, -65.0]),
        ("a saw through a ladder, C5".into(), 72, through(Kind::Ladder, 2_000.0, 0.3), [-44.0, -48.0]),
        ("through a folder, C5".into(), 72, through(Kind::Fold, 2_000.0, 0.5), [-25.0, -35.0]),
    ]);
}
