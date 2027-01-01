//! What the graph inside a synth's notes costs: `cargo run --release -p
//! applause-dsp --example graph_cost -- [poly | wavetable | fm]`. Nanoseconds a sample, and the share of a
//! core that is at 48 kHz, for one note and for sixteen.

use applause_dsp::fm::{self, FmSynth};
use applause_dsp::parts::graph::{Kind, Sketch};
use applause_dsp::synth::{self, param};
use applause_dsp::wavetable::{self, WavetableSynth};
use applause_dsp::PolySynth;
use applause_plugin::{NoteEvent, Plugin};

/// A synthesiser, and how its graph is read off its knobs.
struct Of {
    name: &'static str,
    new: fn() -> Box<dyn Plugin>,
    sketch: fn(&dyn Fn(u32) -> f32) -> Sketch,
}

const ALL: [Of; 3] = [
    Of {
        name: "poly",
        new: || {
            let mut s = PolySynth::new();
            s.set_param(param::SUSTAIN, 1.0);
            // The newer of its two engines, which is the one that has a graph.
            s.set_param(param::KEY_TRACK, 0.1);
            Box::new(s)
        },
        sketch: |at| synth::graph::sketch(at),
    },
    Of {
        name: "wavetable",
        new: || Box::new(WavetableSynth::new()),
        sketch: |at| wavetable::graph::sketch(at),
    },
    Of {
        name: "fm",
        new: || Box::new(FmSynth::new()),
        sketch: |at| fm::graph::sketch(at),
    },
];

fn cost(of: &Of, voices: u8, draw: &dyn Fn(&mut Sketch)) -> f64 {
    let mut s = (of.new)();
    let now = s.params();
    let at = |id: u32| now.iter().find(|p| p.id == id).map_or(0.0, |p| p.value);
    let mut sketch = (of.sketch)(&at);
    draw(&mut sketch);
    let changes = sketch.changes();
    changes.iter().for_each(|(id, v)| s.set_param(*id, *v));
    s.prepare(48_000.0, 256);
    let (mut l, mut r) = ([0.0f32; 256], [0.0f32; 256]);
    let on: Vec<NoteEvent> = (0..voices)
        .map(|n| NoteEvent::On {
            frame: 0,
            pitch: 36 + 3 * n,
            velocity: 0.8,
            channel: 0,
        })
        .collect();
    s.process(&mut l, &mut r, &on);
    let mut best = f64::MAX;
    for _ in 0..40 {
        let began = std::time::Instant::now();
        for _ in 0..20 {
            s.process(&mut l, &mut r, &[]);
        }
        best = best.min(began.elapsed().as_nanos() as f64 / (20.0 * 256.0));
    }
    std::hint::black_box(&l);
    best
}

fn main() {
    let which = std::env::args().nth(1);
    for of in ALL.iter().filter(|o| which.as_ref().is_none_or(|w| w == o.name)) {
        let say = |name: &str, draw: &dyn Fn(&mut Sketch)| {
            let [one, all] = [1, 16].map(|n| cost(of, n, draw));
            let share = |ns: f64| ns * 48_000.0 / 1e7;
            println!(
                "{name:34} {one:6.1} ns {:5.2} %   {all:6.0} ns {:5.2} %",
                share(one),
                share(all)
            );
        };
        let shape = (of.sketch)(&|_| 0.0).plan().shape;
        let (first, amp, out) = (shape.filter(0), shape.amp(), shape.out());
        println!("\n{:34} {:>17}   {:>17}", of.name, "one note", "sixteen");
        say("no graph", &|_| {});
        say("a graph with nothing in it", &|s| {
            assert!(s.also(1, amp));
        });
        for kind in &Kind::ALL[1..] {
            say(kind.name(), &|s| {
                s.insert_before(amp, *kind).unwrap();
            });
        }
        say("all six", &|s| {
            for (to, kind) in [
                (first, Kind::Fold),
                (first, Kind::Crush),
                (amp, Kind::Drive),
                (amp, Kind::Phaser),
                (amp, Kind::Filter),
                (out, Kind::Comb),
            ] {
                s.insert_before(to, kind).unwrap();
            }
        });
    }
}
