//! **The graph inside a note of the wavetable and the FM synthesiser**: that with
//! nothing in it they sound as they did, and that what is in it is done to every note
//! by itself. PolySynth's own is in `synth_graph.rs`.

use applause_dsp_shared as _;

use applause_dsp::fm;
use applause_dsp::parts::graph::{Kind, Shape, Sketch, FX, WIRES};
use applause_dsp::wavetable::{self, params as wt};
use applause_plugin::{NoteEvent, Plugin};

const RATE: f32 = 48_000.0;

struct Of {
    name: &'static str,
    make: fn() -> Box<dyn Plugin>,
    shape: &'static Shape,
    sketch: fn(&dyn Fn(u32) -> f32) -> Sketch,
    /// A sound in which every box has something to do, and the same each time.
    rich: Vec<(u32, f32)>,
    /// What makes it wide.
    wide: Vec<(u32, f32)>,
    /// A short note.
    short: Vec<(u32, f32)>,
    quality: u32,
}

fn all() -> [Of; 2] {
    use applause_dsp::fm::params as f;
    use wt::{hiss, knob, side, sub};
    let op = |n: usize, what: u32| f::op(n, what);
    let env = applause_dsp::parts::env::knob::RELEASE;
    use applause_dsp::parts::env::knob as e;
    let low = 2.0;
    [
        Of {
            name: "wavetable",
            make: wavetable::make,
            shape: &wavetable::graph::SHAPE,
            sketch: |at| wavetable::graph::sketch(at),
            rich: vec![
                (wt::osc(0, knob::CHANCE), 0.0),
                (wt::osc(1, knob::CHANCE), 0.0),
                (wt::osc(1, knob::ON), 1.0),
                (wt::osc(1, knob::COARSE), 7.0),
                (wt::osc(1, knob::TO), 0.4),
                (wt::osc(1, knob::PAST), 0.2),
                (wt::SUB + sub::ON, 1.0),
                (wt::SUB + sub::PAST, 1.0),
                (wt::filter(0, side::KIND), low),
                (wt::filter(1, side::KIND), low + 1.0),
                (wt::SERIES, 0.3),
                (wt::envelope(0) + env, 0.02),
            ],
            wide: vec![
                (wt::osc(0, knob::PAN), -0.4),
                (wt::osc(1, knob::COPIES), 3.0),
                (wt::filter(0, side::SPREAD), 0.5),
                (wt::NOISE + hiss::ON, 0.0),
            ],
            short: vec![
                (wt::envelope(0) + e::DECAY, 0.03),
                (wt::envelope(0) + e::MIDDLE, 0.0),
                (wt::envelope(0) + e::SUSTAIN, 0.0),
                (wt::envelope(0) + e::RELEASE, 0.01),
            ],
            quality: wt::QUALITY,
        },
        Of {
            name: "FM",
            make: fm::make,
            shape: &fm::graph::SHAPE,
            sketch: |at| fm::graph::sketch(at),
            rich: vec![
                (op(2, f::knob::OUTPUT), 0.6),
                (op(2, f::knob::COARSE), 2.0),
                (op(3, f::knob::OUTPUT), 0.4),
                (f::FILTER, 2.0),
                (f::CUTOFF, 1_500.0),
                (op(0, f::knob::ENVELOPE + env), 0.02),
                (op(2, f::knob::ENVELOPE + env), 0.02),
                (op(3, f::knob::ENVELOPE + env), 0.02),
            ],
            wide: vec![(op(0, f::knob::PAN), -0.4), (f::COPIES, 3.0), (f::SPREAD, 0.0)],
            short: [0, 2, 3]
                .into_iter()
                .flat_map(|n| {
                    let at = op(n, f::knob::ENVELOPE);
                    [
                        (at + e::DECAY, 0.03),
                        (at + e::MIDDLE, 0.0),
                        (at + e::FALL, 0.01),
                        (at + e::SUSTAIN, 0.0),
                        (at + e::RELEASE, 0.01),
                    ]
                })
                .collect(),
            quality: f::QUALITY,
        },
    ]
}

impl Of {
    /// It with these knobs, and a graph drawn on it.
    fn with(&self, knobs: &[(u32, f32)], draw: impl FnOnce(&mut Sketch)) -> Box<dyn Plugin> {
        let mut s = (self.make)();
        for (id, v) in self.rich.iter().chain(knobs) {
            s.set_param(*id, *v);
        }
        let now = s.params();
        let at = |id: u32| now.iter().find(|p| p.id == id).unwrap().value;
        let mut sketch = (self.sketch)(&at);
        draw(&mut sketch);
        for (id, v) in sketch.changes() {
            s.set_param(id, v);
        }
        s.prepare(RATE, 512);
        s
    }

    /// The boxes an effect is put before.
    fn places(&self) -> Vec<u8> {
        let mut all = vec![self.shape.filter(0), self.shape.out()];
        if self.shape.amp {
            all.push(self.shape.amp());
        }
        all
    }
}

/// Keys down at the beginning, up after `held` seconds, and `seconds` in all.
fn play(s: &mut dyn Plugin, keys: &[u8], held: f32, seconds: f32, block: usize) -> [Vec<f32>; 2] {
    let (many, up) = ((seconds * RATE) as usize, (held * RATE) as usize);
    let mut out = [vec![0.0; many], vec![0.0; many]];
    let mut from = 0;
    while from < many {
        let to = (from + block).min(many);
        let mut notes = Vec::new();
        for &pitch in keys {
            if from == 0 {
                notes.push(NoteEvent::On { frame: 0, pitch, velocity: 1.0, channel: 0 });
            }
            if (from..to).contains(&up) {
                notes.push(NoteEvent::Off { frame: (up - from) as u32, pitch, channel: 0 });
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

#[test]
fn an_effect_with_nothing_of_it_mixed_in_changes_nothing() {
    for of in all() {
        for wide in [false, true] {
            let knobs = if wide { of.wide.clone() } else { Vec::new() };
            let without = play(&mut *of.with(&knobs, |_| {}), &[45, 52], 0.2, 0.3, 256);
            for to in of.places() {
                let mut with = of.with(&knobs, |s| {
                    s.insert_before(to, Kind::Fold).unwrap();
                });
                with.set_param(of.shape.fx_knob(0, 3), 0.0);
                with.prepare(RATE, 512);
                let with = play(&mut *with, &[45, 52], 0.2, 0.3, 256);
                for (a, b) in with.iter().zip(&without) {
                    let d = apart(a, b);
                    println!("{} wide {wide}, before {to}: {d:.0} dB", of.name);
                    assert!(d < -60.0, "{} {wide} {to}: {d}", of.name);
                }
            }
        }
    }
}

/// The point of it all: three notes that are driven are the three driven notes.
#[test]
fn a_chord_is_its_notes_whatever_is_in_the_graph() {
    for of in all() {
        for kind in &Kind::ALL[1..] {
            for to in of.places() {
                let make = || {
                    of.with(&[], |s| {
                        s.insert_before(to, *kind).unwrap();
                    })
                };
                let chord = play(&mut *make(), &[45, 52, 61], 0.15, 0.2, 256);
                let mut sum = vec![0.0; chord[0].len()];
                for key in [45, 52, 61] {
                    let one = play(&mut *make(), &[key], 0.15, 0.2, 256);
                    sum.iter_mut().zip(&one[0]).for_each(|(a, b)| *a += b);
                }
                let apart = apart(&chord[0], &sum);
                assert!(apart < -60.0, "{} {kind:?} before {to}: {apart}", of.name);
            }
        }
    }
}

#[test]
fn every_effect_is_heard_and_none_is_far_louder() {
    for of in all() {
        let plain = play(&mut *of.with(&[], |_| {}), &[45], 0.3, 0.3, 256);
        for kind in &Kind::ALL[1..] {
            for to in of.places() {
                let mut s = of.with(&[], |s| {
                    s.insert_before(to, *kind).unwrap();
                });
                let with = play(&mut *s, &[45], 0.3, 0.3, 256);
                let louder = 20.0 * (level(&with[0]) / level(&plain[0])).log10();
                println!("{} {kind:?} before {to}: {louder:.1} dB", of.name);
                let other = apart(&with[0], &plain[0]);
                assert!(other > -26.0, "{} {kind:?} {to}: {other}", of.name);
                assert!((-14.0..10.0).contains(&louder), "{} {kind:?} {to}: {louder}", of.name);
            }
        }
    }
}

#[test]
fn it_is_the_same_whatever_the_blocks_are() {
    for of in all() {
        let make = || {
            of.with(&of.wide, |s| {
                s.insert_before(of.shape.filter(0), Kind::Phaser).unwrap();
                s.insert_before(of.shape.out(), Kind::Comb).unwrap();
                assert!(s.also(2, of.shape.amp()));
            })
        };
        let a = play(&mut *make(), &[45, 57], 0.1, 0.3, 512);
        let b = play(&mut *make(), &[45, 57], 0.1, 0.3, 37);
        assert!(a == b, "{}", of.name);
    }
}

/// A resonator at the end rings on when the note is over, and then it is silent; and
/// something that goes round the amplifier is over with the note.
#[test]
fn what_is_last_rings_on_and_then_is_over() {
    for of in all() {
        let mut s = of.with(&of.short, |s| {
            s.insert_before(of.shape.out(), Kind::Comb).unwrap();
        });
        let out = play(&mut *s, &[57], 0.1, 3.0, 256);
        let at = |s: f32| level(&out[0][(s * RATE) as usize..][..2_400]);
        println!("{}: {} {} {}", of.name, at(0.3), at(0.6), at(2.9));
        assert!(at(0.3) > 1e-4, "{} {}", of.name, at(0.3));
        assert!(at(0.6) < at(0.3));
        assert_eq!(at(2.9), 0.0, "{}", of.name);
        let mut s = of.with(&of.short, |s| {
            assert!(s.send(1, of.shape.out()));
        });
        let out = play(&mut *s, &[57], 0.1, 1.5, 256);
        assert_eq!(level(&out[0][(1.4 * RATE) as usize..]), 0.0, "{}", of.name);
    }
}

/// An envelope on the first knob is every note's own.
#[test]
fn an_effect_is_moved_by_what_moves_everything_else() {
    for of in all() {
        let (board, velocity) = match of.name {
            "FM" => (fm::board(), fm::source::VELOCITY),
            _ => (wavetable::board(), wavetable::source::VELOCITY),
        };
        for k in [0, 3] {
            let to = board.moves(of.shape.fx_knob(0, k)).expect("it can be moved");
            let make = |amount: f32| {
                let knobs = [
                    (board.source(0), velocity as f32),
                    (board.dest(0), to as f32),
                    (board.amount(0), amount),
                ];
                let mut s = of.with(&knobs, |s| {
                    s.insert_before(of.shape.out(), Kind::Fold).unwrap();
                });
                s.set_param(of.shape.fx_knob(0, 3), 0.5);
                s.prepare(RATE, 512);
                play(&mut *s, &[45], 0.2, 0.2, 256)
            };
            let moved = apart(&make(0.5)[0], &make(0.0)[0]);
            assert!(moved > -30.0, "{} knob {k}: {moved}", of.name);
        }
    }
}

/// Anything at all wired to anything, turned about while it plays; more notes than
/// there are voices, and at every quality.
#[test]
fn no_graph_gets_out_of_hand() {
    let mut seed = 3u32;
    let mut any = |n: usize| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 16) as usize % n
    };
    for of in all() {
        for round in 0..24 {
            let mut s = of.with(&[(of.quality, (round % 3) as f32)], |_| {});
            let shape = of.shape;
            for part in 0..10 {
                for _ in 0..8 {
                    let (wire, n) = (any(WIRES), any(FX));
                    s.turn(shape.wire_from(wire), any(shape.boxes()) as f32);
                    s.turn(shape.wire_to(wire), any(shape.boxes()) as f32);
                    s.turn(shape.fx_kind(n), any(Kind::COUNT) as f32);
                    s.turn(shape.fx_knob(n, any(4)), any(11) as f32 / 10.0);
                    let (id, v) = of.wide[any(of.wide.len())];
                    s.turn(id, if any(2) == 0 { v } else { of_rest(&*s, id) });
                }
                if any(4) == 0 {
                    s.turn(of.quality, any(3) as f32);
                }
                let keys: Vec<u8> = (0..1 + any(20)).map(|k| 30 + 2 * k as u8 + part).collect();
                let out = play(&mut *s, &keys, 0.02, 0.03, 128);
                let most = out.iter().flatten().fold(0.0f32, |m, x| m.max(x.abs()));
                assert!(most.is_finite() && most < 60.0, "{} {round}: {most}", of.name);
            }
        }
    }
}

fn of_rest(s: &dyn Plugin, id: u32) -> f32 {
    s.params().iter().find(|p| p.id == id).map_or(0.0, |p| p.default)
}
