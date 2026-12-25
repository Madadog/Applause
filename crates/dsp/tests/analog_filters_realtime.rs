//! **The analog filters do not allocate on the audio thread**, and say what
//! they cost.
//!
//! Its own binary, because it installs a counting global allocator. Every
//! model is switched to, at every quality and rate, with its knobs turned and
//! its parts spread, from inside the callback, which is everything a voice
//! does to one.
//!
//! The cost is a table to read and a loose limit that always runs.
//! `applause-dsp` is optimised in every build of the program, so the table
//! means something as it is; on a machine with nothing else to do it means
//! more:
//!
//! ```text
//! cargo test -p applause-dsp --test analog_filters_realtime -- --nocapture --test-threads=1
//! ```

#[path = "measure/clock.rs"]
mod clock;

use applause_dsp::analog::filters::{Filter, MODELS};
use applause_dsp::analog::Quality;
use applause_rt::alloc::{count_allocs, CountingAllocator};

#[global_allocator]
static ALLOC: CountingAllocator = CountingAllocator::system();

const BLOCK: usize = 256;

fn saw(n: usize, hz: f32, rate: f32) -> Vec<f32> {
    (0..n)
        .map(|i| 2.0 * (i as f32 * hz / rate).fract() - 1.0)
        .collect()
}

#[test]
fn switching_and_playing_allocate_nothing() {
    let mut f = Filter::new();
    f.prepare(48_000.0, Quality::Good);
    let x = saw(BLOCK, 110.0, 48_000.0);
    let cut: Vec<f32> = (0..BLOCK).map(|i| 200.0 + 30.0 * i as f32).collect();
    let res = [0.8f32; BLOCK];
    let mut io = x.clone();
    let ((), report) = count_allocs(|| {
        for rate in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            for q in Quality::ALL {
                f.prepare(rate, q);
                for (m, model) in MODELS.iter().enumerate() {
                    f.set_model(m);
                    f.set_spread(m as u32, 0.7);
                    for (k, knob) in model.knobs.iter().enumerate() {
                        f.set_knob(k, knob.max);
                        io.copy_from_slice(&x);
                        f.process(&mut io, &cut, &res, 4.0);
                    }
                    for q2 in Quality::ALL {
                        f.set_quality(q2);
                        io.copy_from_slice(&x);
                        f.process(&mut io, &cut, &res, 4.0);
                    }
                    f.set_quality(q);
                    let _ = f.response(1000.0, 0.5, 2000.0);
                }
            }
        }
    });
    assert_eq!(report.count, 0, "{report}");
    assert!(io.iter().all(|v| v.is_finite()));
}

/// Nanoseconds per sample of `model` at `quality`, given `rate`, playing a
/// saw through a cutoff an envelope moves, resonance 0.7, drive 2: in the
/// time this thread was given, and as many times less as the machine was slow
/// while it was measured (`measure/clock.rs`), which is what it would have
/// been with the machine at rest.
fn cost(model: usize, quality: Quality, rate: f32) -> f64 {
    let mut f = Filter::new();
    f.set_model(model);
    f.prepare(rate, quality);
    f.set_spread(3, 0.5);
    let n = (rate * 0.25) as usize / BLOCK * BLOCK;
    let x = saw(n, 110.0, rate);
    let cut: Vec<f32> = (0..n)
        .map(|i| 300.0 + 3000.0 * (-((i % 12_000) as f32) / 3000.0).exp())
        .collect();
    let res = vec![0.7f32; n];
    let mut io = x.clone();
    // Warm, then the best of three.
    f.process(&mut io[..BLOCK], &cut[..BLOCK], &res[..BLOCK], 2.0);
    let mut best = f64::MAX;
    let mut pace = clock::Pace::new();
    for _ in 0..3 {
        io.copy_from_slice(&x);
        pace.look();
        let t = clock::now();
        for ((io, c), r) in io
            .chunks_mut(BLOCK)
            .zip(cut.chunks(BLOCK))
            .zip(res.chunks(BLOCK))
        {
            f.process(io, c, r, 2.0);
        }
        best = best.min(t.elapsed().as_secs_f64() * 1e9 / n as f64);
        assert!(io.iter().all(|v| v.is_finite()));
    }
    best / pace.slow()
}

/// Every model at every quality, at the rate the semi-modular runs it (48 kHz
/// at Eco, 96 at Good, 192 at Best), costs less than this many nanoseconds a
/// sample of its own rate. On the machine these were written on (a Ryzen 7
/// 5800X) the dearest were 47, 151 and 255: this is 1.7 times that, so that a
/// filter that has become twice as dear is over it. A machine with other work
/// to do is not: [`cost`] is in the thread's own time and against the pace of
/// the machine as it was measured.
const LIMIT_NS: [f64; 3] = [80.0, 255.0, 430.0];

#[test]
fn every_model_costs_what_it_should() {
    println!("ns a sample      Eco@48   Good@48  Good@96  Best@48  Best@192");
    let mut over = Vec::new();
    for (m, model) in MODELS.iter().enumerate() {
        let row = [
            cost(m, Quality::Eco, 48_000.0),
            cost(m, Quality::Good, 48_000.0),
            cost(m, Quality::Good, 96_000.0),
            cost(m, Quality::Best, 48_000.0),
            cost(m, Quality::Best, 192_000.0),
        ];
        println!(
            "{:14} {:8.1} {:8.1} {:8.1} {:8.1} {:8.1}",
            model.name, row[0], row[1], row[2], row[3], row[4]
        );
        for (q, ns) in [(0usize, row[0]), (1, row[2]), (2, row[4])] {
            if ns > LIMIT_NS[q] {
                over.push(format!(
                    "{} {:?}: {ns:.0} ns",
                    MODELS[m].name,
                    Quality::ALL[q]
                ));
            }
        }
    }
    assert!(over.is_empty(), "{over:?}");
}

/// Nanoseconds per sample of each of eight filters of `model` at Good given
/// 96 kHz, as eight voices of the semi-modular use them: 64 samples at a
/// time, a chord of saws, resonance 0.2, drive 1.12, and the cutoff either
/// moved every sample by an envelope or `held`.
fn voice_cost(model: usize, held: bool) -> f64 {
    const RATE: f32 = 96_000.0;
    const STRETCH: usize = 64;
    let n = (RATE * 0.5) as usize / STRETCH * STRETCH;
    let mut filters: Vec<Filter> = (0..8)
        .map(|_| {
            let mut f = Filter::new();
            f.set_model(model);
            f.prepare(RATE, Quality::Good);
            f
        })
        .collect();
    let notes = [130.8f32, 164.8, 196.0, 246.9, 293.7, 349.2, 440.0, 523.3];
    let x: Vec<Vec<f32>> = notes.iter().map(|&hz| saw(n, hz, RATE)).collect();
    let cut: Vec<f32> = (0..n)
        .map(|i| {
            if held {
                2000.0
            } else {
                let env = (-(i as f32) / (0.15 * RATE)).exp();
                2000.0 * (2.4 * env).exp2()
            }
        })
        .collect();
    let res = vec![0.2f32; n];
    let mut best = f64::MAX;
    let mut pace = clock::Pace::new();
    for _ in 0..5 {
        let mut io = x.clone();
        pace.look();
        let t = clock::now();
        for at in (0..n).step_by(STRETCH) {
            let span = at..at + STRETCH;
            for (f, io) in filters.iter_mut().zip(&mut io) {
                f.process(
                    &mut io[span.clone()],
                    &cut[span.clone()],
                    &res[span.clone()],
                    1.12,
                );
            }
        }
        best = best.min(t.elapsed().as_secs_f64() * 1e9 / (8 * n) as f64);
        assert!(io.iter().flatten().all(|v| v.is_finite()));
    }
    best / pace.slow()
}

/// What each model may cost as eight voices of the semi-modular use it
/// ([`voice_cost`], the cutoff moving), in ns a sample given 96 kHz at Good:
/// 1.7 times what it cost on the machine these were written on, in the order
/// of [`MODELS`], so that one that has become twice as dear is over it. Those that run at twice a 48 kHz session
/// (all but the diode ladder, the SSM2040, Diode pairs, the slewing one and
/// CMOS) cost 13 to 47 there; the rest, which oversample again, 53 to 123.
const VOICE_LIMIT_NS: [f64; 13] = [
    19.0, 80.0, 170.0, 83.0, 72.0, 158.0, 72.0, 54.0, 97.0, 38.0, 205.0, 120.0, 44.0,
];

#[test]
fn eight_voices_at_good_cost_what_they_should() {
    println!("ns a sample at Good given 96 kHz, as a voice: cutoff moving / held");
    let mut over = Vec::new();
    for (m, model) in MODELS.iter().enumerate() {
        let (moving, held) = (voice_cost(m, false), voice_cost(m, true));
        println!("{:14} {moving:7.1} {held:7.1}", model.name);
        if moving > VOICE_LIMIT_NS[m] {
            over.push(format!("{}: {moving:.0} ns", model.name));
        }
    }
    assert!(over.is_empty(), "{over:?}");
}
