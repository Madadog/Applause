//! What the graph inside the synth's notes costs: `cargo run --release -p
//! applause-dsp --example graph_cost`. Nanoseconds a sample, and the share of a
//! core that is at 48 kHz, for one note and for sixteen.

use applause_dsp::synth::graph::{Kind, Sketch, AMP, FILTER, OUT};
use applause_dsp::synth::param;
use applause_dsp::PolySynth;
use applause_plugin::{NoteEvent, Plugin};

fn cost(voices: u8, knobs: &[(u32, f32)], draw: &dyn Fn(&mut Sketch)) -> f64 {
    let mut s = PolySynth::new();
    s.set_param(param::SUSTAIN, 1.0);
    // The newer of its two engines, which is the one that has a graph.
    s.set_param(param::KEY_TRACK, 0.1);
    knobs.iter().for_each(|(id, v)| s.set_param(*id, *v));
    let now = s.params();
    let mut sketch = Sketch::read(|id| now.iter().find(|p| p.id == id).map_or(0.0, |p| p.value));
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
    let say = |name: &str, knobs: &[(u32, f32)], draw: &dyn Fn(&mut Sketch)| {
        let [one, all] = [1, 16].map(|n| cost(n, knobs, draw));
        let share = |ns: f64| ns * 48_000.0 / 1e7;
        println!(
            "{name:34} {one:6.1} ns {:5.2} %   {all:6.0} ns {:5.2} %",
            share(one),
            share(all)
        );
    };
    println!("{:34} {:>17}   {:>17}", "", "one note", "sixteen");
    say("no graph", &[], &|_| {});
    say("a graph with nothing in it", &[], &|s| {
        assert!(s.also(1, AMP));
    });
    for kind in &Kind::ALL[1..] {
        say(kind.name(), &[], &|s| {
            s.insert_before(AMP, *kind).unwrap();
        });
    }
    say("Drive after the amp, and wide", &[(param::WIDTH, 1.0)], &|s| {
        s.insert_before(OUT, Kind::Drive).unwrap();
    });
    say("all six", &[], &|s| {
        for (to, kind) in [
            (FILTER, Kind::Fold),
            (FILTER, Kind::Crush),
            (AMP, Kind::Drive),
            (AMP, Kind::Phaser),
            (AMP, Kind::Filter),
            (OUT, Kind::Comb),
        ] {
            s.insert_before(to, kind).unwrap();
        }
    });
}
