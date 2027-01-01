//! **The graph inside a note of the synth**: what it does to a sound, and that
//! it is done to every note by itself.

use applause_dsp_shared as _;

use applause_dsp::synth::graph::{
    fx, sketch, Kind, Sketch, AMP, BOXES, FILTER, FX, NOISE, OSC_1, OSC_2, OUT, WIRES,
};
use applause_dsp::synth::matrix::{Dest, Source};
use applause_dsp::synth::param;
use applause_dsp::PolySynth;
use applause_plugin::{NoteEvent, Plugin};

const RATE: f32 = 48_000.0;

/// The synth with these knobs, and a graph drawn on it.
fn synth(knobs: &[(u32, f32)], draw: impl FnOnce(&mut Sketch)) -> PolySynth {
    let mut s = PolySynth::new();
    for (id, v) in knobs {
        s.set_param(*id, *v);
    }
    let now = s.params();
    let at = |id: u32| now.iter().find(|p| p.id == id).unwrap().value;
    let mut sketch = sketch(at);
    draw(&mut sketch);
    for (id, v) in sketch.changes() {
        s.set_param(id, v);
    }
    s.prepare(RATE, 512);
    s
}

/// Keys down at the beginning, up after `held` seconds, and `seconds` in all.
fn play(s: &mut PolySynth, keys: &[u8], held: f32, seconds: f32, block: usize) -> [Vec<f32>; 2] {
    let (many, up) = ((seconds * RATE) as usize, (held * RATE) as usize);
    let mut out = [vec![0.0; many], vec![0.0; many]];
    let mut from = 0;
    while from < many {
        let to = (from + block).min(many);
        let mut notes = Vec::new();
        for &pitch in keys {
            if from == 0 {
                notes.push(NoteEvent::On {
                    frame: 0,
                    pitch,
                    velocity: 1.0,
                    channel: 0,
                });
            }
            if (from..to).contains(&up) {
                notes.push(NoteEvent::Off {
                    frame: (up - from) as u32,
                    pitch,
                    channel: 0,
                });
            }
        }
        let [l, r] = &mut out;
        s.process(&mut l[from..to], &mut r[from..to], &notes);
        from = to;
    }
    out
}

fn level(x: &[f32]) -> f32 {
    (x.iter().map(|x| x * x).sum::<f32>() / x.len() as f32).sqrt()
}

/// How far `a` is from `b`, in decibels under `b`.
fn apart(a: &[f32], b: &[f32]) -> f32 {
    let less: Vec<f32> = a.iter().zip(b).map(|(a, b)| a - b).collect();
    20.0 * (level(&less) / level(b)).log10()
}

const RICH: [(u32, f32); 6] = [
    (param::OSC_LEVEL_2, 0.6),
    (param::SEMI_2, 7.0),
    (param::SUB_LEVEL, 0.4),
    (param::CUTOFF, 1_500.0),
    (param::ENV_AMOUNT, 2.0),
    (param::DRIVE, 0.3),
];

#[test]
fn an_effect_with_nothing_of_it_mixed_in_changes_nothing() {
    for wide in [0.0, 1.0] {
        let mut knobs = RICH.to_vec();
        knobs.extend([(param::WIDTH, wide), (param::UNISON, 1.0 + 2.0 * wide)]);
        let without = play(&mut synth(&knobs, |_| {}), &[45, 52], 0.3, 0.6, 256);
        for to in [FILTER, AMP, OUT] {
            let mut with = synth(&knobs, |s| {
                s.insert_before(to, Kind::Fold).unwrap();
            });
            with.set_param(param::fx_knob(0, 3), 0.0);
            let with = play(&mut with, &[45, 52], 0.3, 0.6, 256);
            for (a, b) in with.iter().zip(&without) {
                assert!(apart(a, b) < -60.0, "{wide} {to}: {}", apart(a, b));
            }
        }
    }
}

/// The point of it all: three notes that are driven are the three driven notes.
#[test]
fn a_chord_is_its_notes_whatever_is_in_the_graph() {
    for kind in &Kind::ALL[1..] {
        for to in [FILTER, AMP, OUT] {
            let make = || {
                synth(&RICH, |s| {
                    s.insert_before(to, *kind).unwrap();
                })
            };
            let chord = play(&mut make(), &[45, 52, 61], 0.3, 0.5, 256);
            let mut sum = vec![0.0; chord[0].len()];
            for key in [45, 52, 61] {
                let one = play(&mut make(), &[key], 0.3, 0.5, 256);
                sum.iter_mut().zip(&one[0]).for_each(|(a, b)| *a += b);
            }
            let apart = apart(&chord[0], &sum);
            assert!(apart < -60.0, "{kind:?} before {to}: {apart}");
        }
    }
}

#[test]
fn every_effect_is_heard_and_none_is_far_louder() {
    let plain = play(&mut synth(&RICH, |_| {}), &[45], 0.5, 0.5, 256);
    for kind in &Kind::ALL[1..] {
        for to in [FILTER, AMP, OUT] {
            let mut s = synth(&RICH, |s| {
                s.insert_before(to, *kind).unwrap();
            });
            let with = play(&mut s, &[45], 0.5, 0.5, 256);
            let louder = 20.0 * (level(&with[0]) / level(&plain[0])).log10();
            println!("{kind:?} before {to}: {louder:.1} dB");
            assert!(apart(&with[0], &plain[0]) > -20.0, "{kind:?} {to}");
            assert!((-14.0..9.0).contains(&louder), "{kind:?} {to}: {louder}");
        }
    }
}

#[test]
fn it_is_the_same_whatever_the_blocks_are() {
    let make = || {
        synth(&RICH, |s| {
            s.insert_before(AMP, Kind::Phaser).unwrap();
            s.insert_before(OUT, Kind::Comb).unwrap();
            assert!(s.also(OSC_2, AMP));
        })
    };
    let a = play(&mut make(), &[45, 57], 0.1, 0.4, 512);
    let b = play(&mut make(), &[45, 57], 0.1, 0.4, 37);
    assert_eq!(a, b);
}

#[test]
fn what_goes_straight_out_ends_with_the_note() {
    let mut s = synth(&RICH, |s| {
        assert!(s.send(OSC_2, OUT) && s.send(NOISE, OUT));
    });
    let out = play(&mut s, &[45], 0.2, 0.6, 256);
    assert!(level(&out[0][4_800..9_600]) > 0.02);
    assert_eq!(level(&out[0][24_000..]), 0.0);
}

#[test]
fn a_resonator_after_the_amplifier_rings_on_and_then_is_over() {
    let knobs = [(param::DECAY, 0.02), (param::SUSTAIN, 0.0), (param::RELEASE, 0.01)];
    let mut s = synth(&knobs, |s| {
        s.insert_before(OUT, Kind::Comb).unwrap();
    });
    let out = play(&mut s, &[57], 0.1, 3.0, 256);
    let at = |s: f32| level(&out[0][(s * RATE) as usize..][..2_400]);
    assert!(at(0.3) > 1e-3, "{}", at(0.3));
    assert!(at(0.6) < at(0.3));
    assert_eq!(at(2.9), 0.0);
    // Before the amplifier it is over when the note is.
    let mut s = synth(&knobs, |s| {
        s.insert_before(AMP, Kind::Comb).unwrap();
    });
    assert_eq!(level(&play(&mut s, &[57], 0.1, 1.0, 256)[0][24_000..]), 0.0);
}

/// An envelope on the first knob is every note's own, and so is an oscillator.
#[test]
fn an_effect_is_moved_by_what_moves_everything_else() {
    for from in [Source::FreeEnv, Source::Velocity, Source::Osc2, Source::Lfo2] {
        for to in [Dest::FX[0], Dest::MIX[0]] {
            let make = |amount: f32| {
                let knobs = [
                    (param::source(0), from as u8 as f32),
                    (param::dest(0), to as u8 as f32),
                    (param::amount(0), amount),
                ];
                let mut s = synth(&knobs, |s| {
                    s.insert_before(AMP, Kind::Fold).unwrap();
                });
                s.set_param(param::fx_knob(0, 3), 0.5);
                play(&mut s, &[45], 0.3, 0.3, 256)
            };
            let moved = apart(&make(0.5)[0], &make(0.0)[0]);
            assert!(moved > -30.0, "{from:?} {to:?}: {moved}");
        }
    }
}

/// Anything at all wired to anything, turned about while it plays.
#[test]
fn no_graph_gets_out_of_hand() {
    let mut seed = 3u32;
    let mut any = |n: usize| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 16) as usize % n
    };
    for _ in 0..60 {
        let mut s = synth(&RICH, |_| {});
        for part in 0..12 {
            for _ in 0..8 {
                let (wire, n) = (any(WIRES), any(FX));
                s.set_param(param::wire_from(wire), any(BOXES) as f32);
                s.set_param(param::wire_to(wire), any(BOXES) as f32);
                s.set_param(param::fx_kind(n), any(Kind::COUNT) as f32);
                s.turn(param::fx_knob(n, any(4)), any(11) as f32 / 10.0);
                s.turn(param::WIDTH, any(2) as f32);
                s.turn(param::UNISON, 1.0 + any(3) as f32);
            }
            let out = play(&mut s, &[30 + any(60) as u8, 40 + part], 0.03, 0.04, 128);
            let most = out.iter().flatten().fold(0.0f32, |m, x| m.max(x.abs()));
            assert!(most.is_finite() && most < 30.0, "{most}");
        }
    }
    let _ = (OSC_1, fx(0));
}
