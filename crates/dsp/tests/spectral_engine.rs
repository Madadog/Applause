//! **The spectral engine against adding up sines one by one**: the same
//! partials, the same pitch moving the same way, the same amplitudes at the
//! same moments, made both ways, and how far apart they are.
//!
//! The sum is done in double precision, a cosine a partial a sample, with each
//! amplitude a straight line from one frame's value to the next over the hop the
//! engine crossfades over, and each phase the exact sum of the pitch. What is
//! left between them is what the method costs: the kernel's sidelobes, reading
//! a frame between its samples while the pitch moves, and floats.
//!
//! ```text
//! cargo test -p applause-dsp --test spectral_engine -- --nocapture
//! ```

use applause_dsp_shared as _;

#[path = "measure/clock.rs"]
mod clock;
use applause_dsp::spectral::engine::{Engine, Tools, CHUNK};
use applause_dsp::spectral::quality::Quality;

const RATE: f32 = 48_000.0;

/// A component: a multiple of the pitch, how loud left and right.
type Part = (f32, f32, f32);

struct Run {
    made: Vec<[f32; 2]>,
    exact: Vec<[f64; 2]>,
}

impl Run {
    /// How far apart the two are, as the power of the difference over that of
    /// the sum, in dB, after `skip` samples.
    fn db(&self, skip: usize) -> f64 {
        let (mut err, mut sig) = (0.0, 0.0);
        for (m, e) in self.made.iter().zip(&self.exact).skip(skip) {
            for c in 0..2 {
                err += (f64::from(m[c]) - e[c]).powi(2);
                sig += e[c].powi(2);
            }
        }
        10.0 * (err / sig).log10()
    }
}

/// Play `frames` frames of the partials `parts` gives for each, at a pitch
/// that is `pitch(t)` at sample `t`, both ways.
fn run(
    quality: Quality,
    frames: usize,
    pitch: impl Fn(usize) -> f32,
    parts: impl Fn(usize) -> Vec<Part>,
) -> Run {
    let mut tools = Tools::new(quality, RATE);
    let hop = tools.setup.hop;
    let mut e = Engine::new(RATE);
    let start = |c: usize| (c as f32 * 0.618_034).fract();
    e.start(tools.setup, start, 7);
    let mut made = Vec::new();
    let mut exact: Vec<[f64; 2]> = Vec::new();
    // The exact sum's own state: each phase, and the amplitudes either side of
    // the hop.
    let mut phase: Vec<f64> = (0..4096).map(|c| f64::from(start(c))).collect();
    let mut before: Vec<[f64; 2]> = vec![[0.0; 2]; 4096];
    let mut t = 0usize;
    for m in 0..frames {
        let now = parts(m);
        // The pitch the frame is made at: where it is, and where it is going.
        let here = pitch(t);
        let slope = (here - pitch(t.saturating_sub(CHUNK))) / CHUNK as f32;
        let at = (here + slope * hop as f32).max(1.0);
        let reach = ((here + slope.abs() * 2.0 * hop as f32) / at).max(1.0) * 1.02;
        let top = 0.47 * RATE / (at * reach);
        for (c, &(q, l, r)) in now.iter().enumerate() {
            e.ratio[c] = q;
            e.left[c] = l;
            e.right[c] = r;
        }
        e.frame(&mut tools, now.len(), at, reach, None);
        let after: Vec<[f64; 2]> = now
            .iter()
            .map(|&(q, l, r)| match q < top {
                true => [f64::from(l), f64::from(r)],
                false => [0.0; 2],
            })
            .collect();
        if m == 0 {
            before[..after.len()].copy_from_slice(&after);
        }
        let mut left = hop;
        while left > 0 {
            let n = left.min(CHUNK);
            let (f0, f1) = (pitch(t), pitch(t + n));
            let (mut l, mut r) = ([0.0f32; CHUNK], [0.0f32; CHUNK]);
            let (mut nl, mut nr) = ([0.0f32; CHUNK], [0.0f32; CHUNK]);
            e.play(
                &tools,
                f0,
                f1,
                &mut l[..n],
                &mut r[..n],
                &mut nl[..n],
                &mut nr[..n],
            );
            for i in 0..n {
                made.push([l[i], r[i]]);
                let u = (hop - left + i) as f64 / hop as f64;
                let f = f64::from(f0) + (f64::from(f1) - f64::from(f0)) * i as f64 / n as f64;
                let mut s = [0.0f64; 2];
                for (c, &(q, _, _)) in now.iter().enumerate() {
                    let x = (phase[c] * std::f64::consts::TAU).cos();
                    for k in 0..2 {
                        s[k] += (before[c][k] + (after[c][k] - before[c][k]) * u) * x;
                    }
                    phase[c] += f64::from(q) * f / f64::from(RATE);
                }
                exact.push(s);
            }
            left -= n;
            t += n;
        }
        before[..after.len()].copy_from_slice(&after);
    }
    Run { made, exact }
}

/// A sawtooth's partials, every other one a little to the left.
fn saw(count: usize) -> Vec<Part> {
    (1..=count)
        .map(|k| {
            let a = 0.3 / k as f32;
            let pan = if k % 2 == 0 { 0.4 } else { 0.6 };
            (k as f32, a * pan, a * (1.0 - pan))
        })
        .collect()
}

fn vibrato(base: f32, cents: f32, hz: f32) -> impl Fn(usize) -> f32 {
    move |t| {
        let s = (std::f32::consts::TAU * hz * t as f32 / RATE).sin();
        base * (cents / 1200.0 * s).exp2()
    }
}

#[test]
fn steady_partials_are_the_partials() {
    let mut table = Vec::new();
    for quality in Quality::ALL {
        for count in [16, 64, 256] {
            let run = run(quality, 40, |_| 110.0, |_| saw(count));
            let db = run.db(0);
            table.push(format!("{quality:?} {count}: {db:.1} dB"));
            let most = match quality {
                Quality::Eco => -60.0,
                _ => -80.0,
            };
            assert!(db < most, "{quality:?}, {count} partials: {db:.1} dB");
        }
    }
    println!("steady, against the exact sum:\n  {}", table.join("\n  "));
}

#[test]
fn a_low_note_is_as_exact_as_a_high_one() {
    for quality in Quality::ALL {
        let run = run(quality, 40, |_| 27.5, |_| saw(256));
        let db = run.db(0);
        println!("{quality:?} at 27.5 Hz: {db:.1} dB");
        assert!(
            db < if quality == Quality::Eco {
                -60.0
            } else {
                -80.0
            }
        );
    }
}

#[test]
fn vibrato_inside_a_frame_follows_the_pitch() {
    for quality in Quality::ALL {
        for count in [16, 64] {
            let run = run(quality, 100, vibrato(220.0, 50.0, 6.0), |_| saw(count));
            let db = run.db(0);
            println!("{quality:?}, vibrato, {count} partials: {db:.1} dB");
            let most = match quality {
                Quality::Eco => -40.0,
                _ => -60.0,
            };
            assert!(db < most, "{quality:?}, {count}: {db:.1} dB");
        }
    }
}

#[test]
fn a_fast_bend_is_one_sine_all_the_way() {
    // An octave in 50 ms, and back.
    let bend = |t: usize| {
        let s = t as f32 / RATE;
        let up = ((s - 0.05) / 0.05).clamp(0.0, 1.0) - ((s - 0.2) / 0.05).clamp(0.0, 1.0);
        220.0 * up.exp2()
    };
    for quality in Quality::ALL {
        let run = run(quality, 150, bend, |_| saw(32));
        let db = run.db(0);
        println!("{quality:?}, an octave in 50 ms: {db:.1} dB");
        let most = match quality {
            Quality::Eco => -35.0,
            _ => -50.0,
        };
        assert!(db < most, "{quality:?}: {db:.1} dB");
    }
}

#[test]
fn levels_go_in_straight_lines_from_frame_to_frame() {
    // Every partial dying away at its own speed, the high ones fastest.
    let dying = |m: usize| {
        saw(64)
            .into_iter()
            .enumerate()
            .map(|(k, (q, l, r))| {
                let fade = (-(m as f32) * 0.02 * (1.0 + k as f32 * 0.3)).exp();
                (q, l * fade, r * fade)
            })
            .collect()
    };
    for quality in Quality::ALL {
        let run = run(quality, 60, |_| 196.0, dying);
        let db = run.db(0);
        println!("{quality:?}, dying away: {db:.1} dB");
        assert!(
            db < if quality == Quality::Eco {
                -60.0
            } else {
                -80.0
            }
        );
    }
}

#[test]
fn a_note_is_at_its_height_from_its_first_sample() {
    for quality in Quality::ALL {
        let run = run(quality, 4, |_| 440.0, |_| saw(8));
        // Ten samples in, it is already the sum, to the quality's own accuracy
        // (the sum is some 0.5 high).
        let first: f64 = run.made[..10]
            .iter()
            .zip(&run.exact)
            .map(|(m, e)| (f64::from(m[0]) - e[0]).abs())
            .fold(0.0, f64::max);
        assert!(first < 5e-4, "{quality:?}: {first}");
        let many = run_bigger(quality);
        assert!(many < 5e-4, "{quality:?}: {many}");
    }
}

/// The same, through the transform rather than the bank.
fn run_bigger(quality: Quality) -> f64 {
    let run = run(quality, 4, |_| 440.0, |_| saw(40));
    run.made[..10]
        .iter()
        .zip(&run.exact)
        .map(|(m, e)| (f64::from(m[0]) - e[0]).abs())
        .fold(0.0, f64::max)
}

/// What a voice costs, a sample, by how many partials it has, at each quality,
/// with its pitch still and with vibrato. Only partials, no noise, nothing of
/// the synthesiser around them. `CARGO_PROFILE_TEST_OPT_LEVEL=3 cargo test -p
/// applause-dsp --test spectral_engine cost -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement"]
fn cost() {
    for quality in Quality::ALL {
        for count in [16, 64, 256, 1024] {
            let mut line = format!("{quality:?} {count:>5}:");
            for (name, cents) in [("still", 0.0), ("vibrato", 40.0)] {
                let mut tools = Tools::new(quality, RATE);
                let hop = tools.setup.hop;
                let mut e = Engine::new(RATE);
                e.start(tools.setup, |c| c as f32 * 0.37, 1);
                let base = 20.0;
                let pitch = vibrato(base, cents, 5.5);
                let parts = saw(count);
                let samples = 48_000 * 2;
                let (mut l, mut r) = ([0.0f32; CHUNK], [0.0f32; CHUNK]);
                let (mut nl, mut nr) = ([0.0f32; CHUNK], [0.0f32; CHUNK]);
                let mut best = f64::MAX;
                let mut framing = std::time::Duration::ZERO;
                for _ in 0..3 {
                    let began = clock::now();
                    let mut t = 0;
                    framing = std::time::Duration::ZERO;
                    while t < samples {
                        if e.due() {
                            let f = clock::now();
                            for (c, &(q, a, b)) in parts.iter().enumerate() {
                                e.ratio[c] = q;
                                e.left[c] = a;
                                e.right[c] = b;
                            }
                            e.frame(&mut tools, count, pitch(t), 1.03, None);
                            framing += f.elapsed();
                        }
                        let n = e.left_in_hop().min(CHUNK);
                        e.play(
                            &tools,
                            pitch(t),
                            pitch(t + n),
                            &mut l[..n],
                            &mut r[..n],
                            &mut nl[..n],
                            &mut nr[..n],
                        );
                        std::hint::black_box(&l);
                        t += n;
                    }
                    best = best.min(began.elapsed().as_nanos() as f64 / samples as f64);
                }
                let _ = hop;
                let framed = framing.as_nanos() as f64 / samples as f64;
                line += &format!("  {name} {best:6.1} ns ({framed:5.1} in frames)");
            }
            println!("{line}");
        }
    }
}
