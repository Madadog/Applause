//! **The analog effects on the audio thread**: changing model, quality and
//! knobs while they play allocates nothing, silence after a loud note costs no
//! more than the note did, and what each model costs at each quality, with a
//! limit that always runs.
//!
//! Its own binary, because it installs a counting global allocator. The
//! table means most on a machine with nothing else to do:
//!
//! ```text
//! cargo test -p applause-dsp --test analog_fx_realtime -- --nocapture --test-threads=1
//! ```

mod analog;

use analog::*;
use applause_dsp::analog::fx::{Effect, MODELS};
use applause_dsp::analog::Quality;
use applause_rt::alloc::{count_allocs, CountingAllocator};
#[path = "measure/clock.rs"]
mod clock;

#[global_allocator]
static ALLOC: CountingAllocator = CountingAllocator::system();

const BLOCK: usize = 256;

#[test]
fn switching_model_quality_and_knobs_while_playing_allocates_nothing() {
    for rate in [44_100.0, 192_000.0] {
        let mut e = Effect::new();
        e.prepare(rate, Quality::Eco);
        let x = noise(BLOCK, 0.5, 9);
        let (mut l, mut r) = (x.clone(), x.clone());
        let ((), report) = count_allocs(|| {
            for round in 0..3 {
                for (m, model) in MODELS.iter().enumerate() {
                    for q in QUALITIES {
                        e.set_model(m);
                        e.set_quality(q);
                        for (i, k) in model.knobs.iter().enumerate() {
                            e.set_knob(i, if round == 1 { k.max } else { k.default });
                        }
                        for _ in 0..4 {
                            l.copy_from_slice(&x);
                            r.copy_from_slice(&x);
                            e.process(&mut l, &mut r);
                        }
                        e.set_seed(round as u32);
                        e.reset();
                        e.process(&mut l, &mut r);
                    }
                }
            }
        });
        assert_eq!(report.count, 0, "at {rate}: {report}");
        assert!(l.iter().chain(&r).all(|v| v.is_finite()));
    }
}

#[test]
fn the_memory_is_small() {
    let (at48, at192) = (Effect::memory(48_000.0), Effect::memory(192_000.0));
    println!(
        "\nmemory: {} kB at 48 kHz, {} kB at 192 kHz",
        at48 * 4 / 1024,
        at192 * 4 / 1024
    );
    assert!(at48 * 4 <= 512 * 1024, "{at48}");
    assert!(at192 * 4 <= 2 * 1024 * 1024, "{at192}");
}

/// Nanoseconds for one stereo sample, the best of a few runs of a second of
/// sound (noise and a chord, then nothing).
fn cost(model: usize, q: Quality, x: &[f32]) -> (f64, f64) {
    let mut best = (f64::MAX, f64::MAX);
    for _ in 0..3 {
        let mut e = Effect::new();
        e.prepare(RATE, q);
        e.set_model(model);
        let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
        let mut playing = 0.0;
        let mut quiet = 0.0;
        for (k, chunk) in x.chunks(BLOCK).enumerate() {
            l[..chunk.len()].copy_from_slice(chunk);
            r[..chunk.len()].copy_from_slice(chunk);
            let t = clock::now();
            e.process(&mut l[..chunk.len()], &mut r[..chunk.len()]);
            std::hint::black_box((&l, &r));
            let ns = t.elapsed().as_nanos() as f64;
            if k * BLOCK < x.len() / 2 {
                playing += ns;
            } else {
                quiet += ns;
            }
        }
        let half = (x.len() / 2) as f64;
        best = (best.0.min(playing / half), best.1.min(quiet / half));
    }
    best
}

#[test]
fn each_model_is_a_small_part_of_a_core_and_silence_is_no_dearer() {
    let n = RATE as usize;
    let mut x = noise(n / 2, 0.3, 4);
    for (k, v) in x.iter_mut().enumerate() {
        let t = k as f32 / RATE;
        *v += 0.3 * (std::f32::consts::TAU * 220.0 * t).sin()
            + 0.2 * (std::f32::consts::TAU * 330.0 * t).sin();
    }
    x.extend(silence(n / 2));
    println!("\nns per stereo sample at 48 kHz, playing (and in silence after):");
    let mut over = Vec::new();
    for (m, model) in MODELS.iter().enumerate().skip(1) {
        let mut line = format!("{:18}", model.name);
        for q in QUALITIES {
            let (playing, quiet) = cost(m, q, &x);
            line += &format!("  {q:?} {playing:6.0} ({quiet:5.0})");
            // Generous: these hold in a busy debug run of the whole suite.
            let most = match q {
                Quality::Eco => 1_500.0,
                Quality::Good => 3_000.0,
                Quality::Best => 6_000.0,
            };
            if playing > most {
                over.push(format!("{} {q:?}: {playing:.0} ns", model.name));
            }
            if quiet > 3.0 * playing + 200.0 {
                over.push(format!(
                    "{} {q:?}: silence costs {quiet:.0} ns against {playing:.0}",
                    model.name
                ));
            }
        }
        println!("{line}");
    }
    assert!(over.is_empty(), "{over:#?}");
}

/// Whether the processor met a number too small for its usual form since this
/// was last asked, forgetting it if `clear`.
#[cfg(target_arch = "x86_64")]
fn met_denormal(clear: bool) -> bool {
    let mut flags = 0u32;
    // Safety: reads and writes this thread's floating-point flags, and leaves
    // the rounding and the masks as they were.
    unsafe {
        std::arch::asm!("stmxcsr [{}]", in(reg) &mut flags);
        let seen = flags & 0b10 != 0;
        if clear {
            flags &= !0b11_1111;
            std::arch::asm!("ldmxcsr [{}]", in(reg) &flags);
        }
        seen
    }
}

/// Settings for each model under which everything it holds dies away
/// quickly, so that a test of a few seconds sees all of it pass through the
/// smallest numbers; and some that work its other parts.
const QUICK: [(&str, &[(&str, f32)]); 19] = [
    ("Juno Chorus", &[]),
    ("Dimension", &[]),
    ("String Ensemble", &[]),
    ("BBD Flanger", &[]),
    ("BBD Delay", &[("Repeat", 20.0)]),
    ("Tape Echo", &[("Intensity", 20.0)]),
    ("Spring Reverb", &[("Decay", 1.0)]),
    ("Plate Reverb", &[("Decay", 0.5)]),
    ("Phaser", &[("Colour", 1.0)]),
    ("Rotary Speaker", &[]),
    ("Rotary Speaker", &[("Speed", 0.0)]),
    ("Ring Modulator", &[]),
    ("Ring Modulator", &[("Kind", 1.0)]),
    ("Frequency Shifter", &[("Feedback", 50.0)]),
    ("Drive", &[]),
    ("Drive", &[("Kind", 1.0)]),
    ("Drive", &[("Kind", 2.0)]),
    ("Drive", &[("Kind", 3.0)]),
    ("Plate Reverb", &[("Decay", 0.5), ("Damping", 100.0)]),
];

#[cfg(target_arch = "x86_64")]
#[test]
fn nothing_fades_into_denormals() {
    let loud = noise(12_000, 0.8, 3);
    let mut met = Vec::new();
    for (name, knobs) in QUICK {
        for q in QUALITIES {
            let mut e = fx(name, q, RATE, knobs);
            let (mut l, mut r) = (loud.clone(), loud.clone());
            e.process(&mut l, &mut r);
            met_denormal(true);
            // Twelve seconds of nothing: long enough for the slowest of these
            // to fall from full level past the smallest normal number, 760 dB.
            let (mut l, mut r) = (vec![0.0f32; 4_800], vec![0.0f32; 4_800]);
            for tenth in 0..120 {
                l.fill(0.0);
                r.fill(0.0);
                e.process(&mut l, &mut r);
                if met_denormal(true) {
                    met.push(format!(
                        "{name} {knobs:?} {q:?} after {:.1} s",
                        tenth as f32 / 10.0
                    ));
                    break;
                }
            }
        }
    }
    assert!(met.is_empty(), "{met:#?}");
}
