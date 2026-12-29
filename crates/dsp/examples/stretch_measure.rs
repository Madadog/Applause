//! How good and how fast [`applause_dsp::parts::stretch`] is, against sounds of which it
//! is known what they are at any length. `notes/stretch.md` says what came of it.
//!
//! ```text
//! cargo run --release -p applause-dsp --example stretch_measure
//! ```
//!
//! For each sound: how many of its hits were missed, how many were placed more than 2 ms
//! off, and how many were found that are none. Then, at each ratio: how far the spectrum is
//! from the right one in dB, seen through 512, 2048 and 8192 samples; and by how many dB the
//! climb at a hit is off, in the bands it raises.

use std::f64::consts::TAU;
use std::time::Instant;

use applause_dsp::fft::Fft;
use applause_dsp::parts::stretch::Heard;

const SR: f64 = 48_000.0;
/// How long each sound is before it is stretched, in samples.
const LONG: f64 = 6.0 * SR;
const RATIOS: [f64; 3] = [0.8, 1.25, 2.0];

struct Rough(u64);

impl Rough {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
    }
}

/// Add `of` the seconds since `at` to `out`, for as long as `lasts` seconds.
fn add(out: &mut [f32], at: f64, lasts: f64, mut of: impl FnMut(f64) -> f64) {
    let at = (at.round() as usize).min(out.len());
    let some = out[at..].iter_mut().take((lasts * SR) as usize);
    for (i, x) in some.enumerate() {
        *x += of(i as f64 / SR) as f32;
    }
}

fn kick(out: &mut [f32], at: f64, loud: f64) {
    let mut turns = 0.0;
    add(out, at, 0.3, |t| {
        turns += (48.0 + 130.0 * (-t / 0.025).exp()) / SR;
        let click = 0.3 * (-t / 0.0015).exp() * (TAU * 2500.0 * t).sin();
        let body = (TAU * turns).sin() * (-t / 0.09).exp() * (1.0 - (-t / 0.0004).exp());
        loud * (body + click)
    });
}

/// Noise above `hz` that comes in over `rise` seconds and dies away over `dies`.
fn brush(out: &mut [f32], at: f64, loud: f64, [hz, rise, dies]: [f64; 3], seed: u64) {
    let (mut rough, mut low) = (Rough(seed | 1), 0.0);
    let by = 1.0 - (-TAU * hz / SR).exp();
    add(out, at, 7.0 * dies, |t| {
        let x = rough.next();
        low += by * (x - low);
        loud * (x - low) * (-t / dies).exp() * (1.0 - (-t / rise).exp())
    });
}

fn pluck(out: &mut [f32], at: f64, loud: f64, [hz, rise, dies]: [f64; 3]) {
    add(out, at, 6.0 * dies, |t| {
        let partial = |k: i32| {
            let k = f64::from(k);
            let hz = hz * k * (1.0 + 0.0003 * k * k).sqrt();
            (TAU * hz * t + k).sin() / k * (-t * (1.0 + 0.3 * k) / dies).exp()
        };
        loud * (1..14).map(partial).sum::<f64>() * (1.0 - (-t / rise).exp())
    });
}

/// A filtered saw, held for `lasts` seconds.
fn bass(out: &mut [f32], at: f64, lasts: f64, loud: f64, hz: f64) {
    add(out, at, lasts, |t| {
        let cut = 350.0 + 1800.0 * (-t / 0.12).exp();
        let partial = |k: i32| {
            let hz = hz * f64::from(k);
            (TAU * hz * t).sin() / f64::from(k) / (1.0 + (hz / cut).powi(4)).sqrt()
        };
        let held = (1.0 - (-t / 0.004).exp()) * (1.0 - (-(lasts - t) / 0.008).exp());
        loud * held * (1..60).map(partial).sum::<f64>()
    });
}

fn pad(out: &mut [f32], notes: &[f64], loud: f64) {
    for (j, hz) in notes.iter().enumerate() {
        for k in 1..9 {
            let (step, level) = (TAU * hz * f64::from(k) / SR, f64::from(k).powf(-1.3));
            let from = f64::from(k) * j as f64;
            for (i, x) in out.iter_mut().enumerate() {
                *x += (loud * level * (step * i as f64 + from).sin()) as f32;
            }
        }
    }
}

/// A sung line that goes from "ah" to "ee" and back, with a throat `by` times as small.
/// `ratio` is how much longer than [`LONG`] it is.
fn voice(out: &mut [f32], hz: f64, loud: f64, by: f64, ratio: f64) {
    const AH: [[f64; 3]; 4] = [
        [730.0, 90.0, 1.0],
        [1090.0, 110.0, 0.6],
        [2440.0, 160.0, 0.25],
        [3400.0, 250.0, 0.15],
    ];
    const EE: [[f64; 3]; 4] = [
        [280.0, 60.0, 1.0],
        [2250.0, 150.0, 0.35],
        [2900.0, 200.0, 0.3],
        [3600.0, 250.0, 0.15],
    ];
    let through = |hz: f64, vowel: &[[f64; 3]]| -> f64 {
        let one = |[at, wide, much]: &[f64; 3]| much / (1.0 + ((hz - at) / wide).powi(2));
        vowel.iter().map(one).sum()
    };
    let (long, mut turns) = (out.len() as f64, 0.0);
    for (i, x) in out.iter_mut().enumerate() {
        let (part, t) = (i as f64 / long, i as f64 / SR);
        let step = (2.0 * ((part * 4.0).floor() % 3.0) / 12.0).exp2();
        let hz = hz * step * (1.0 + 0.007 * (TAU * 5.2 / ratio * t).sin());
        turns += hz / SR;
        let ee = 0.5 - 0.5 * (TAU * part * 2.0).cos();
        let partial = |k: i32| {
            let at = hz * f64::from(k) / by;
            let level = through(at, &AH) * (1.0 - ee) + through(at, &EE) * ee;
            level / (1.0 + at / 1500.0) * (TAU * turns * f64::from(k)).cos()
        };
        let many = (12_000.0 / hz) as i32;
        *x += (loud * (1..=many).map(partial).sum::<f64>()) as f32;
    }
}

type Make = Box<dyn Fn(&mut [f32], &[f64], f64)>;

/// A sound: where it is struck before it is stretched, and what it is at a ratio.
struct Scene {
    name: &'static str,
    hits: Vec<f64>,
    make: Make,
}

impl Scene {
    fn at(&self, ratio: f64) -> Vec<f32> {
        let mut out = vec![0.0; (LONG * ratio) as usize];
        let hits: Vec<f64> = self.hits.iter().map(|h| h * ratio).collect();
        (self.make)(&mut out, &hits, ratio);
        out
    }
}

fn step(i: usize, by: usize, of: usize) -> f64 {
    ((i * by % of) as f64 / 12.0).exp2()
}

fn scenes() -> Vec<Scene> {
    let mut all = Vec::new();
    let mut scene = |name, many: usize, make: Make| {
        let mut rough = Rough(77 + many as u64);
        let place = |i| (i as f64 + 0.5 + 0.15 * rough.next()) * LONG / many as f64;
        let hits = (0..many).map(place).collect();
        all.push(Scene { name, hits, make });
    };
    scene(
        "kicks in a bass",
        20,
        Box::new(|out, hits, ratio| {
            let long = LONG * ratio / 6.0;
            for i in 0..6 {
                let lasts = long / SR - 0.01;
                bass(out, i as f64 * long, lasts, 0.3, 41.0 * step(i, 5, 12));
            }
            hits.iter().for_each(|&h| kick(out, h, 0.5));
        }),
    );
    scene(
        "brush over pad",
        16,
        Box::new(|out, hits, _| {
            pad(out, &[130.8, 164.8, 196.0, 246.9], 0.12);
            for (i, &h) in hits.iter().enumerate() {
                let loud = 0.02 + 0.01 * (i % 4) as f64;
                brush(out, h, loud, [2500.0, 0.003, 0.05], i as u64 + 9);
            }
        }),
    );
    scene(
        "ghost notes over pad",
        16,
        Box::new(|out, hits, _| {
            pad(out, &[110.0, 220.0, 277.2, 329.6], 0.12);
            for (i, &h) in hits.iter().enumerate() {
                let loud = 0.02 + 0.02 * (i % 3) as f64;
                pluck(out, h, loud, [220.0 * step(i, 7, 12), 0.002, 0.25]);
            }
        }),
    );
    scene(
        "soft plucks",
        16,
        Box::new(|out, hits, _| {
            for (i, &h) in hits.iter().enumerate() {
                pluck(out, h, 0.12, [147.0 * step(i, 7, 17), 0.012, 0.9]);
            }
        }),
    );
    scene(
        "drums",
        24,
        Box::new(|out, hits, _| {
            for (i, &h) in hits.iter().enumerate() {
                match i % 4 {
                    0 => kick(out, h, 0.7),
                    2 => brush(out, h, 0.4, [300.0, 0.0003, 0.05], i as u64),
                    _ => brush(out, h, 0.15, [7000.0, 0.0002, 0.02], i as u64),
                }
            }
        }),
    );
    scene(
        "hats over pad",
        24,
        Box::new(|out, hits, _| {
            pad(out, &[146.8, 220.0, 293.7, 370.0], 0.1);
            for (i, &h) in hits.iter().enumerate() {
                brush(out, h, 0.12, [7000.0, 0.0002, 0.025], i as u64);
            }
        }),
    );
    scene(
        "mix",
        24,
        Box::new(|out, hits, ratio| {
            pad(out, &[130.8, 196.0, 311.1], 0.05);
            voice(out, 180.0, 0.075, 1.0, ratio);
            for (i, &h) in hits.iter().enumerate() {
                match i % 4 {
                    0 => {
                        kick(out, h, 0.6);
                        bass(out, h, 0.62 * ratio, 0.2, 49.0 * step(i, 1, 5));
                    }
                    2 => brush(out, h, 0.3, [300.0, 0.0003, 0.05], i as u64),
                    _ => brush(out, h, 0.1, [7000.0, 0.0002, 0.02], i as u64),
                }
            }
        }),
    );
    // Nothing is struck in these.
    scene(
        "chord",
        0,
        Box::new(|out, _, _| pad(out, &[98.0, 196.0, 246.9, 293.7, 392.0], 0.1)),
    );
    scene(
        "voice",
        0,
        Box::new(|out, _, ratio| voice(out, 140.0, 0.15, 1.0, ratio)),
    );
    scene(
        "noise",
        0,
        Box::new(|out, _, _| {
            let mut rough = Rough(1234);
            out.iter_mut()
                .for_each(|x| *x = (0.2 * rough.next()) as f32);
        }),
    );
    scene(
        "tremolo",
        0,
        Box::new(|out, _, ratio| {
            pad(out, &[196.0, 293.7, 392.0], 0.1);
            for (i, x) in out.iter_mut().enumerate() {
                *x *= (0.6 + 0.4 * (TAU * 6.0 / ratio * i as f64 / SR).sin()) as f32;
            }
        }),
    );
    all
}

/// How loud each third of an octave is, `hop` samples at a time.
fn thirds(x: &[f32], n: usize, hop: usize) -> Vec<Vec<f64>> {
    let mut fft = Fft::new(n);
    let hann = |i: usize| (0.5 - 0.5 * (TAU * i as f64 / n as f64).cos()) as f32;
    let window: Vec<f32> = (0..n).map(hann).collect();
    let mut edges: Vec<usize> = (0..25)
        .map(|i| (60.0 * (f64::from(i) / 3.0).exp2() * n as f64 / SR).ceil() as usize)
        .collect();
    edges.dedup();
    x.windows(n)
        .step_by(hop)
        .map(|x| {
            let mut re: Vec<f32> = x.iter().zip(&window).map(|(x, w)| x * w).collect();
            let mut im = vec![0.0; n];
            fft.forward(&mut re, &mut im);
            let power = |k: usize| f64::from(re[k] * re[k] + im[k] * im[k]);
            let band = |two: &[usize]| (two[0]..two[1]).map(power).sum();
            edges.windows(2).map(band).collect()
        })
        .collect()
}

/// How far `out` is from `right` in dB, what is louder counting for more.
fn off(out: &[f32], right: &[f32], n: usize) -> f64 {
    let [out, right] = [out, right].map(|x| thirds(x, n, n / 4));
    let top = right.iter().flatten().fold(1e-30f64, |m, &x| m.max(x));
    let floor = top * 1e-6;
    let (mut sum, mut all) = (0.0, 0.0);
    for (a, b) in out.iter().flatten().zip(right.iter().flatten()) {
        let weight = ((a.max(*b) + floor) / top).powf(0.25);
        sum += weight * (10.0 * ((a + floor) / (b + floor)).log10()).abs();
        all += weight;
    }
    sum / all
}

/// By how many dB the climb over the ten milliseconds before each of `hits` is off, on average
/// over the bands that it raises.
fn climb(out: &[f32], right: &[f32], hits: &[f64]) -> f64 {
    const N: usize = 512;
    let (mut sum, mut all) = (0.0, 0.0);
    for &hit in hits {
        let (from, to) = (hit as usize - 2400, hit as usize + 1728);
        if to >= right.len() {
            continue;
        }
        // Long before it, just before it and after it, in milliseconds.
        let levels = |x: &[f32]| -> Vec<[f64; 3]> {
            let seen = thirds(&x[from..to], N, 64);
            let mean = |band: usize, [first, last]: [f64; 2]| {
                let at = |i: usize| ((from + i * 64 + N / 2) as f64 - hit) / SR * 1000.0;
                let inside = (0..seen.len()).filter(|&i| at(i) >= first && at(i) <= last);
                let levels: Vec<f64> = inside.map(|i| seen[i][band]).collect();
                10.0 * (levels.iter().sum::<f64>() / levels.len() as f64 + 1e-9).log10()
            };
            (0..seen[0].len())
                .map(|band| [[-40.0, -12.0], [-11.0, -6.0], [6.0, 30.0]].map(|m| mean(band, m)))
                .collect()
        };
        let (out, right) = (levels(out), levels(right));
        let top = right.iter().fold(f64::MIN, |m, r| m.max(r[2]));
        for (o, r) in out.iter().zip(&right) {
            let floor = |x: f64| x.max(top - 50.0);
            let raised = (r[2] - floor(r[0])).min(12.0);
            if raised > 2.0 && r[2] > top - 40.0 {
                sum += raised * ((o[2] - floor(o[1])) - (r[2] - floor(r[1]))).abs();
                all += raised;
            }
        }
    }
    sum / f64::max(all, 1e-9)
}

fn main() {
    for scene in scenes() {
        let x = scene.at(1.0);
        let mut heard = Heard::new(&[&x], SR as f32);
        let found: Vec<f64> = heard.hits().iter().map(|&h| h as f64).collect();
        let nearest =
            |from: &[f64], h: f64| from.iter().fold(f64::MAX, |m, f| m.min((f - h).abs()));
        let far: Vec<f64> = scene.hits.iter().map(|&h| nearest(&found, h)).collect();
        let missed = far.iter().filter(|&&d| d > 480.0).count();
        let astray = far.iter().filter(|&&d| d > 96.0 && d <= 480.0).count();
        let none = found.iter().filter(|&&f| nearest(&scene.hits, f) > 480.0);
        print!(
            "{:21} {:2} hits, {missed:2} missed, {astray} astray, {} too many",
            scene.name,
            scene.hits.len(),
            none.count(),
        );
        for ratio in RATIOS {
            let right = scene.at(ratio);
            let out = heard.stretched(right.len()).remove(0);
            let far = [512, 2048, 8192].map(|n| off(&out, &right, n));
            print!(" | {ratio}: {:.1} {:.1} {:.1}", far[0], far[1], far[2]);
            if !scene.hits.is_empty() {
                let hits: Vec<f64> = scene.hits.iter().map(|h| h * ratio).collect();
                print!(", climb {:.1}", climb(&out, &right, &hits));
            }
        }
        println!();
    }

    println!("\nA voice moved by so many semitones, as it is before it is read faster:");
    for hz in [90.0, 140.0, 220.0, 330.0] {
        let mut x = vec![0.0; LONG as usize];
        voice(&mut x, hz, 0.15, 1.0, 1.0);
        let mut heard = Heard::new(&[&x], SR as f32);
        print!("{hz:3} Hz");
        for semitones in [-5.0, -3.0, 3.0, 5.0, 7.0f64] {
            let speed = (semitones / 12.0).exp2();
            let mut right = vec![0.0; (LONG * speed) as usize];
            // Read faster it goes up; so its throat has to be further down until then.
            voice(&mut right, hz, 0.15, 1.0 / speed, speed);
            let of = |speed: f32, heard: &mut Heard| {
                off(&heard.to_be_read(right.len(), speed)[0], &right, 2048)
            };
            let (moved, kept) = (of(1.0, &mut heard), of(speed as f32, &mut heard));
            print!(" | {semitones:+}: throat moved {moved:.1}, kept {kept:.1}");
        }
        println!();
    }

    println!("\nMilliseconds for a second of the mix, of stereo, the least of seven:");
    let scene = scenes().into_iter().find(|s| s.name == "mix");
    let mix = scene.expect("it is there").at(1.0);
    let other: Vec<f32> = mix.iter().rev().copied().collect();
    let least = |work: &mut dyn FnMut()| {
        let once = |_| {
            let from = Instant::now();
            work();
            from.elapsed().as_secs_f64() * 1000.0 / (LONG / SR)
        };
        (0..7).map(once).fold(f64::MAX, f64::min)
    };
    let sides: [&[f32]; 2] = [&mix, &other];
    let mut heard = Heard::new(&sides, SR as f32);
    let listening = least(&mut || heard = Heard::new(&sides, SR as f32));
    print!("listening {listening:.1}");
    for ratio in RATIOS {
        let long = (LONG * ratio) as usize;
        let took = least(&mut || drop(heard.stretched(long)));
        let voice = least(&mut || drop(heard.to_be_read(long, 1.2)));
        print!(" | {ratio}: {took:.1}, with the throat kept {voice:.1}");
    }
    println!();
}
