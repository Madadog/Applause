//! **The whole instrument against itself, four times finer.**
//!
//! Nothing that repeats can be asked of a sweep, an arpeggio, a duty being
//! moved or a noise, so each of the sounds that come with the instrument is
//! played at 44.1 kHz and again at 176.4, and the second is brought down to the
//! first with a filter that leaves nothing to fold. What is in the first and
//! not in the second is aliasing (or a mistake in the timing, which would show
//! here as plainly).
//!
//! The instrument could be wrong in the same way at both, so the noise, which
//! cannot be checked by its harmonics, is also held against a register clocked
//! by hand and averaged over each of 64 parts of a sample.

use applause_plugin::{NoteEvent, Plugin};

use super::super::draw::Drawing;
use super::super::edge::{Kernel, LATE};
use super::super::noise::{Heard, Noise, Register, Shift};
use super::super::params::param as p;
use super::super::presets::SOUNDS;
use super::super::tone::Gain;
use super::super::ChipSynth;
use crate::fft::Fft;

const FINER: usize = 4;
const SR: usize = 44_100;
/// Compared up to here, where every filter in this is still flat.
const TOP: f64 = 16_000.0;

/// Play `notes`, each `(when, how long, key)` in seconds, on `sound`.
pub fn played(
    sr: usize,
    params: &[(u32, f32)],
    drawing: &Drawing,
    notes: &[(f64, f64, u8)],
    secs: f64,
) -> Vec<f32> {
    let mut synth = ChipSynth::new();
    synth.load(params, drawing);
    synth.prepare(sr as f32, 512);
    let at = |t: f64| match sr % SR {
        // The same moments at every multiple of the rate.
        0 => (t * SR as f64).round() as usize * (sr / SR),
        _ => (t * sr as f64).round() as usize,
    };
    let mut events: Vec<(usize, bool, u8)> = notes
        .iter()
        .flat_map(|(t, long, key)| [(at(*t), true, *key), (at(t + long), false, *key)])
        .collect();
    events.sort();
    let n = at(secs);
    let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
    let mut now = 0;
    for (l, r) in l.chunks_mut(512).zip(r.chunks_mut(512)) {
        let due: Vec<NoteEvent> = events
            .iter()
            .filter(|e| (now..now + l.len()).contains(&e.0))
            .map(|e| {
                let frame = (e.0 - now) as u32;
                match e.1 {
                    true => NoteEvent::On {
                        frame,
                        pitch: e.2,
                        velocity: 1.0,
                        channel: 0,
                    },
                    false => NoteEvent::Off { frame, pitch: e.2, channel: 0 },
                }
            })
            .collect();
        synth.process(l, r, &due);
        now += l.len();
    }
    l.iter().zip(&r).map(|(l, r)| l + 0.7 * r).collect()
}

/// One sample in `finer` of `y`, after a filter flat to 17 kHz and 90 dB down by
/// the time anything would fold onto what is compared; and `ahead` of its own
/// samples late, so that it is as late as the same thing at the lower rate.
fn coarser(y: &[f32], finer: usize, ahead: usize) -> Vec<f32> {
    let half = 20 * finer;
    let cut = 22_050.0 / (SR * finer) as f64;
    let taps: Vec<f64> = (0..=2 * half)
        .map(|i| {
            let t = i as f64 - half as f64;
            let x = t / half as f64;
            let turn = std::f64::consts::TAU * cut * t;
            let sinc = if t == 0.0 { 1.0 } else { turn.sin() / turn };
            // Blackman and Harris's window: 92 dB.
            let w = std::f64::consts::PI * (x + 1.0);
            let window =
                0.35875 - 0.48829 * w.cos() + 0.14128 * (2.0 * w).cos() - 0.01168 * (3.0 * w).cos();
            2.0 * cut * sinc * window
        })
        .collect();
    (0..y.len() / finer)
        .map(|n| {
            let middle = (n * finer) as i64 - ahead as i64;
            let sum: f64 = taps
                .iter()
                .enumerate()
                .map(|(i, t)| {
                    let at = middle + i as i64 - half as i64;
                    let y = usize::try_from(at).ok().and_then(|at| y.get(at));
                    t * f64::from(y.copied().unwrap_or(0.0))
                })
                .sum();
            sum as f32
        })
        .collect()
}

/// How much of `a` is not in `b`, stretch by stretch, in decibels under `b`.
/// Only how strong each frequency is counts, not when in the stretch.
fn excess(a: &[f32], b: &[f32]) -> f64 {
    const N: usize = 4096;
    let mut fft = Fft::new(N);
    let mut strengths = |y: &[f32]| {
        let mut re: Vec<f32> = (0..N)
            .map(|i| {
                let w = std::f64::consts::TAU * i as f64 / N as f64;
                let window = 0.35875 - 0.48829 * w.cos() + 0.14128 * (2.0 * w).cos()
                    - 0.01168 * (3.0 * w).cos();
                y[i] * window as f32
            })
            .collect();
        let mut im = vec![0.0; N];
        fft.forward(&mut re, &mut im);
        let last = (TOP / SR as f64 * N as f64) as usize;
        (1..last)
            .map(|k| f64::from(re[k]).hypot(f64::from(im[k])))
            .collect::<Vec<f64>>()
    };
    let (mut off, mut all) = (0.0, 0.0);
    let mut at = 0;
    while at + N <= a.len().min(b.len()) {
        let (x, y) = (strengths(&a[at..at + N]), strengths(&b[at..at + N]));
        for (x, y) in x.iter().zip(&y) {
            off += (x - y).powi(2);
            all += y * y;
        }
        at += N / 2;
    }
    10.0 * ((off + 1e-30) / (all + 1e-30)).log10()
}

/// A sound without the filters at the end of it, which are linear and cannot
/// fold anything, but are not the same filters at another rate.
fn bare(params: &[(u32, f32)]) -> Vec<(u32, f32)> {
    let mut out = params.to_vec();
    out.retain(|(id, _)| ![p::FILTER, p::HIGH_CUT, p::LOW_CUT].contains(id));
    out.extend([(p::HIGH_CUT, 22_000.0), (p::LOW_CUT, 5.0)]);
    out
}

#[test]
fn every_sound_is_the_same_at_four_times_the_rate() {
    // Low to high, and two at once for the sounds that play chords.
    let notes = [
        (0.0, 0.2, 33),
        (0.25, 0.2, 52),
        (0.5, 0.2, 69),
        (0.55, 0.15, 76),
        (0.75, 0.15, 88),
        (0.95, 0.1, 100),
    ];
    let mut worst = (f64::MIN, "");
    for s in SOUNDS {
        let (params, drawing) = (bare(&s.params()), s.drawing());
        let a = played(SR, &params, &drawing, &notes, 1.1);
        let b = played(SR * FINER, &params, &drawing, &notes, 1.1);
        let b = coarser(&b, FINER, LATE * (FINER - 1));
        let db = excess(&a, &b);
        println!("{:28}{db:7.1}", s.name);
        if db > worst.0 {
            worst = (db, s.name);
        }
    }
    assert!(worst.0 < -70.0, "{worst:?}");
}

#[test]
fn noise_is_what_a_register_clocked_by_hand_would_be() {
    const PARTS: usize = 64;
    let gain = Gain {
        base: 1.0,
        ..Gain::default()
    };
    // The 2A03's fastest, one that is nearly as fast, and two for drums; the
    // Game Boy's short one; and the SID's eight bits.
    let wired = |bits, taps, heard| Register {
        bits,
        taps,
        heard,
        ..Register::default()
    };
    let long = wired(15, 0b11, Heard::Bit);
    let mut worst = f64::MIN;
    for (hz, r) in [
        (447_443.25, long),
        (223_721.6, long),
        (55_930.4, long),
        (14_091.0, long),
        (524_288.0, wired(7, 0b11, Heard::Bit)),
        (62_000.0, wired(23, 0b10_0001, Heard::Eight)),
        (1_000_000.0, long),
    ] {
        let secs = 0.4;
        let n = (secs * SR as f64) as usize / 32 * 32;
        let mut noise = Noise::silent();
        noise.restart(&r);
        let mut a = vec![0.0; n];
        for out in a.chunks_mut(32) {
            noise.run(Kernel::get(), 32, hz / SR as f64, &r, gain);
            noise.take(32, out);
        }
        // By hand: how much of each part of a sample was spent at each level.
        let mut shift = Shift::new(&r);
        let step = hz / (SR * PARTS) as f64;
        let (mut at, mut b) = (0.0f64, Vec::with_capacity(n * PARTS));
        for _ in 0..n * PARTS {
            let (mut left, mut sum) = (step, 0.0);
            while at + left >= 1.0 {
                sum += (1.0 - at) * f64::from(shift.level(&r));
                left -= 1.0 - at;
                at = 0.0;
                shift.clock(&r, None);
            }
            sum += left * f64::from(shift.level(&r));
            at += left;
            b.push((sum / step) as f32);
        }
        let b = coarser(&b, PARTS, LATE * PARTS);
        let db = excess(&a, &b);
        println!("noise at {hz:9.1} Hz {db:7.1}");
        worst = worst.max(db);
    }
    assert!(worst < -70.0, "{worst}");
}
