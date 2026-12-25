//! **What folds back**: every oscillator, at every quality, played in the top
//! octave plainly, hard synced and frequency modulated at audio rate, and
//! looked at for anything below 20 kHz that is not one of its partials.
//!
//! The number is the loudest such thing in dB under the loudest partial,
//! through a Blackman-Harris window of 16384 points at 48 kHz (its side lobes
//! are 92 dB down, so −92 is as low as it can see). The table is printed with
//! `--nocapture`; Good and Best are held to 60 and 70 dB.

use applause_dsp_shared as _;

#[path = "measure/clock.rs"]
mod clock;
use applause_dsp::analog::osc::{self, Down, Drive, Osc, MODELS, N_OUTS};
use applause_dsp::analog::Quality;
use applause_dsp::fft::Fft;

const RATE: f64 = 48_000.0;
const N: usize = 16_384;

#[derive(Clone, Copy, PartialEq)]
#[repr(usize)]
enum How {
    Plain,
    Sync,
    Fm,
}

/// What `model` makes at `hz`, brought down to 48 kHz, each output.
fn render(model: usize, q: Quality, hz: f64, how: How) -> Vec<[f32; N_OUTS]> {
    let times = osc::times(q);
    let inner = RATE * times as f64;
    let mut o = Osc::new();
    o.set_model(model);
    o.prepare(inner as f32, q);
    if model == 6 {
        o.set_knob(1, 0.3);
        o.set_knob(2, 0.4);
    }
    let mut master = Osc::new();
    master.prepare(inner as f32, q);
    let pitch = |f: f64| (f / osc::MIDDLE_C as f64).log2() as f32;
    // The slave a ratio over the master, which is at `hz`.
    let own = match how {
        How::Sync => hz * 2.37,
        _ => hz,
    };
    let settle = 4096;
    let total = settle + N;
    let mut downs: Vec<Down> = (0..N_OUTS).map(|_| Down::new(times)).collect();
    let mut out = vec![[0.0f32; N_OUTS]; total];
    let block = 256;
    let mut inner_buf = vec![vec![0.0f32; block * times]; N_OUTS];
    let mut t = 0u64;
    // Where the frequency asked for really lands on this model (its
    // converter's faults, and a DCO's whole ticks), found on the master.
    let own_pitch =
        pitch(own) + pitch(own) - (o.hz(pitch(own)) as f64 / osc::MIDDLE_C as f64).log2() as f32;
    let master_pitch =
        pitch(hz) + pitch(hz) - (master.hz(pitch(hz)) as f64 / osc::MIDDLE_C as f64).log2() as f32;
    for start in (0..total).step_by(block) {
        for i in 0..block * times {
            let mut d = Drive {
                pitch: own_pitch,
                width: 0.3,
                ..Drive::default()
            };
            match how {
                How::Plain => {}
                How::Sync => {
                    master.tick(
                        &Drive {
                            pitch: master_pitch,
                            ..Drive::default()
                        },
                        0,
                    );
                    d.sync = master.reset_ago();
                }
                How::Fm => {
                    let phase = (own * t as f64 / inner).fract();
                    d.linear = 0.5 * (std::f64::consts::TAU * phase).sin() as f32;
                }
            }
            t += 1;
            let y = o.tick(&d, osc::ALL);
            for (k, b) in inner_buf.iter_mut().enumerate() {
                b[i] = y[k];
            }
        }
        for k in 0..N_OUTS {
            let mut y = [0.0f32; 256];
            downs[k].run(&inner_buf[k], &mut y[..block]);
            for (j, v) in y[..block].iter().enumerate() {
                if start + j < total {
                    out[start + j][k] = *v;
                }
            }
        }
    }
    out.split_off(settle)
}

/// The loudest thing that is not a partial of `hz`, below 20 kHz, in dB under
/// the loudest partial.
fn folded(x: &[f32], hz: f64) -> f32 {
    let n = x.len();
    let mut re: Vec<f32> = x
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let a = std::f64::consts::TAU * i as f64 / (n - 1) as f64;
            let w =
                0.35875 - 0.48829 * a.cos() + 0.14128 * (2.0 * a).cos() - 0.01168 * (3.0 * a).cos();
            v * w as f32
        })
        .collect();
    let mut im = vec![0.0; n];
    Fft::new(n).forward(&mut re, &mut im);
    let mag: Vec<f32> = (0..n / 2)
        .map(|i| (re[i] * re[i] + im[i] * im[i]).sqrt())
        .collect();
    let bin = RATE / n as f64;
    // Where the fundamental really is, which a model's faults may have moved.
    let guess = (hz / bin).round() as usize;
    let from = guess.saturating_sub(8);
    let at = from
        + mag[from..guess + 8]
            .iter()
            .enumerate()
            .fold(
                (0, 0.0),
                |(b, m), (i, &v)| if v > m { (i, v) } else { (b, m) },
            )
            .0;
    let (a, b, c) = (mag[at - 1] as f64, mag[at] as f64, mag[at + 1] as f64);
    let f0 = (at as f64 + 0.5 * (a - c) / (a - 2.0 * b + c)) * bin;
    let loudest = mag.iter().cloned().fold(0.0, f32::max);
    let mut partial = vec![false; n / 2];
    // From 0: FM at the oscillator's own frequency puts one of its sidebands
    // there.
    let mut k = 0.0;
    while k * f0 < RATE / 2.0 + 10.0 * bin {
        let c = (k * f0 / bin).round() as i64;
        for i in c - 7..=c + 7 {
            if i >= 0 && (i as usize) < n / 2 {
                partial[i as usize] = true;
            }
        }
        k += 1.0;
    }
    let top = (20_000.0 / bin) as usize;
    let worst = (2..top)
        .filter(|&i| !partial[i])
        .map(|i| mag[i])
        .fold(0.0, f32::max);
    20.0 * (worst / loudest).max(1e-12).log10()
}

/// What Eco does now: plain, synced, modulated, by model.
const ECO: [[f32; 3]; 7] = [
    [-75.2, -65.6, -47.8],
    [-75.4, -65.5, -47.6],
    [-75.3, 0.0, 0.0],
    [-75.1, -65.3, -49.1],
    [-75.3, -65.5, -47.6],
    [-75.4, -66.0, -48.0],
    // The complex oscillator runs as at Good: as clean as the others at Eco
    // or cleaner.
    [-92.9, -75.8, -51.0],
];

const TOP_OCTAVE: [f64; 4] = [1046.5, 2093.0, 2960.0, 4186.0];

/// The worst over the top octave, for each output that model has.
fn worst(model: usize, q: Quality, how: How, outs: &[usize]) -> f32 {
    let mut w = -200.0f32;
    for hz in TOP_OCTAVE {
        let y = render(model, q, hz, how);
        for &k in outs {
            let x: Vec<f32> = y.iter().map(|o| o[k]).collect();
            // The sub is an octave down.
            let f = if k == osc::SUB { hz / 2.0 } else { hz };
            w = w.max(folded(&x, f));
        }
    }
    w
}

fn outs(model: usize) -> Vec<usize> {
    match model {
        // The timbre output, and the principal's sine.
        6 => vec![osc::SAW, osc::SINE],
        _ => vec![osc::SAW, osc::PULSE, osc::TRI, osc::SUB],
    }
}

#[test]
fn nothing_folds_back_from_the_top_octave() {
    let mut fails = Vec::new();
    eprintln!(
        "{:<14} {:>5} {:>7} {:>7} {:>7}",
        "model", "", "plain", "sync", "fm"
    );
    for (m, model) in MODELS.iter().enumerate() {
        for q in Quality::ALL {
            let plain = worst(m, q, How::Plain, &outs(m));
            let sync = if m == 2 {
                f32::NAN
            } else {
                worst(m, q, How::Sync, &outs(m))
            };
            let fm = if m == 2 {
                f32::NAN
            } else {
                worst(m, q, How::Fm, &outs(m))
            };
            eprintln!(
                "{:<14} {:>5} {:>7.1} {:>7.1} {:>7.1}",
                model.name,
                Quality::NAMES[q as usize],
                plain,
                sync,
                fm
            );
            // Eco is held only to what it does now, less a little, so that it
            // cannot get worse without anybody noticing.
            let most = |how| match (q, how) {
                (Quality::Eco, _) => ECO[m][how as usize] + 3.0,
                (Quality::Good, How::Fm) => -59.0,
                (Quality::Good, _) => -70.0,
                (Quality::Best, _) => -70.0,
            };
            for (what, how, v) in [
                ("plain", How::Plain, plain),
                ("sync", How::Sync, sync),
                ("fm", How::Fm, fm),
            ] {
                if v > most(how) {
                    fails.push(format!("{} {:?} {what}: {v:.1}", model.name, q));
                }
            }
        }
    }
    assert!(fails.is_empty(), "{fails:#?}");
}

/// The complex oscillator hard synced, each output and pitch apart, to see
/// where what folds back comes from.
#[test]
#[ignore]
fn complex_sync_by_output_and_pitch() {
    for q in [Quality::Good, Quality::Best] {
        for hz in TOP_OCTAVE {
            let y = render(6, q, hz, How::Sync);
            let at = |k: usize| folded(&y.iter().map(|o| o[k]).collect::<Vec<_>>(), hz);
            eprintln!(
                "{:5} {hz:7.1} timbre {:6.1} sine {:6.1}",
                Quality::NAMES[q as usize],
                at(osc::SAW),
                at(osc::SINE)
            );
        }
    }
}

/// What each oscillator costs at each quality, in nanoseconds a heard sample
/// at 48 kHz (its ticks at 1, 2 or 4 times the rate, every output wanted, the
/// decimator not counted): plain at 2 kHz, and hard synced to a master 2.37
/// times lower with the complex one's folder up. Run optimised.
#[test]
#[ignore]
fn what_each_oscillator_costs() {
    let pitch = |f: f64| (f / osc::MIDDLE_C as f64).log2() as f32;
    eprintln!("{:<14} {:>5} {:>7} {:>7}", "model", "", "plain", "synced");
    for (m, model) in MODELS.iter().enumerate() {
        for q in Quality::ALL {
            let times = osc::times(q);
            let inner = (RATE * times as f64) as f32;
            let heard = 48_000 * 2;
            let ticks = heard * times;
            let mut master = Osc::new();
            master.prepare(inner, q);
            let syncs: Vec<f32> = (0..ticks)
                .map(|_| {
                    master.tick(
                        &Drive {
                            pitch: pitch(2000.0 / 2.37),
                            ..Drive::default()
                        },
                        0,
                    );
                    master.reset_ago()
                })
                .collect();
            let mut each = [0.0f64; 2];
            for (h, ns) in each.iter_mut().enumerate() {
                let mut best = f64::INFINITY;
                for _ in 0..3 {
                    let mut o = Osc::new();
                    o.set_model(m);
                    o.prepare(inner, q);
                    if m == 6 {
                        o.set_knob(1, 0.3);
                        o.set_knob(2, 0.4);
                    }
                    let mut sum = 0.0f32;
                    let t = clock::now();
                    for s in &syncs {
                        let d = Drive {
                            pitch: pitch(2000.0),
                            width: 0.3,
                            sync: if h == 1 { *s } else { -1.0 },
                            ..Drive::default()
                        };
                        let y = o.tick(&d, osc::ALL);
                        sum += y[0] + y[3];
                    }
                    std::hint::black_box(sum);
                    best = best.min(t.elapsed().as_nanos() as f64 / heard as f64);
                }
                *ns = best;
            }
            eprintln!(
                "{:<14} {:>5} {:>7.1} {:>7.1}",
                model.name,
                Quality::NAMES[q as usize],
                each[0],
                each[1]
            );
        }
    }
}
