//! **What each way of reading a recording does to it**: tones of which every
//! right answer is known, read at speeds that are not their own.
//!
//! The figures are the ones in `notes/reading.md`, and what the menus say of each
//! has to agree with them:
//!
//! ```text
//! cargo test -p applause-dsp --test reading -- --nocapture
//! cargo test -p applause-dsp --test reading -- --ignored --nocapture
//! ```

use applause_dsp_shared as _;

use std::f64::consts::TAU;

use applause_dsp::parts::care::Care;
use applause_dsp::parts::read::{read, Sound, Way, SPAN};
use applause_dsp::parts::wide::Path;

const RATE: f64 = 44_100.0;
const TONES: [f64; 5] = [1_000.0, 5_000.0, 10_000.0, 15_000.0, 18_000.0];
const SPEEDS: [f64; 5] = [0.5, 0.92, 1.09, 2.0, 3.7];

/// What is looked into at once.
const LONG: usize = 1 << 13;

/// A tone of `hz`, read at `speed` with `care`.
fn tone(care: Care, hz: f64, speed: f64) -> Vec<f64> {
    let long = (LONG as f64 * speed) as usize + 400;
    let x: Vec<f32> = (0..long)
        .map(|i| (TAU * hz / RATE * i as f64).sin() as f32)
        .collect();
    let mut way = Way {
        at: 200.37,
        step: speed,
        more: 0.0,
    };
    let kernel = care.kernel(speed);
    let mut all = Vec::with_capacity(LONG);
    let mut out = [[0.0; SPAN]; 2];
    while all.len() < LONG {
        read(
            kernel,
            Sound::one(&x),
            &mut way,
            SPAN,
            &mut out,
            Path::best(),
        );
        all.extend(out[0].map(f64::from));
    }
    all
}

/// A window with nothing outside its middle that matters here (Blackman and
/// Harris's, of seven terms: 180 dB down).
fn window(i: usize) -> f64 {
    const TERMS: [f64; 7] = [
        0.271_051_400_693_424,
        -0.433_297_939_234_485,
        0.218_122_999_543_110,
        -0.065_925_446_388_031,
        0.010_811_742_098_371,
        -0.000_776_584_825_226,
        0.000_013_887_217_352,
    ];
    let turn = TAU * i as f64 / LONG as f64;
    let each = TERMS.iter().enumerate();
    each.map(|(k, t)| t * (turn * k as f64).cos()).sum()
}

/// How loud `x` is at each of so many frequencies, in parts of the rate.
fn levels(x: &[f64]) -> Vec<f64> {
    let mut re: Vec<f64> = x.iter().enumerate().map(|(i, x)| x * window(i)).collect();
    let mut im = vec![0.0; LONG];
    turned(&mut re, &mut im);
    let all: f64 = (0..LONG).map(window).sum();
    let level = |(re, im): (&f64, &f64)| 2.0 * re.hypot(*im) / all;
    re.iter().zip(&im).take(LONG / 2 + 1).map(level).collect()
}

/// A transform of a length that is a power of two, in place.
fn turned(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    let bits = n.trailing_zeros();
    for i in 0..n {
        let j = i.reverse_bits() >> (usize::BITS - bits);
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut half = 1;
    while half < n {
        for k in 0..half {
            let (s, c) = (-TAU * k as f64 / (2 * half) as f64).sin_cos();
            for a in (k..n).step_by(2 * half) {
                let b = a + half;
                let (x, y) = (re[b] * c - im[b] * s, re[b] * s + im[b] * c);
                (re[b], im[b]) = (re[a] - x, im[a] - y);
                (re[a], im[a]) = (re[a] + x, im[a] + y);
            }
        }
        half *= 2;
    }
}

fn db(x: f64) -> f64 {
    20.0 * x.max(1e-9).log10()
}

/// How loud a tone comes out that went in at nought, if there is room for it, and
/// the loudest of what was not there, both in dB.
fn figures(care: Care, hz: f64, speed: f64) -> (Option<f64>, f64) {
    let all = levels(&tone(care, hz, speed));
    let near = hz * speed / RATE * LONG as f64;
    let its = |k: usize| (k as f64 - near).abs() < 9.0;
    let loudest = |own: bool| {
        let those = all.iter().enumerate().filter(|(k, _)| its(*k) == own);
        those.map(|(_, x)| *x).fold(0.0, f64::max)
    };
    if hz * speed > RATE / 2.0 {
        return (None, db(loudest(false)));
    }
    // Between two of the frequencies looked at it seems a little quieter.
    let x = tone(care, hz, speed);
    let (mut re, mut im) = (0.0, 0.0);
    for (i, x) in x.iter().enumerate() {
        let (s, c) = (TAU * hz * speed / RATE * i as f64).sin_cos();
        (re, im) = (re + window(i) * x * c, im + window(i) * x * s);
    }
    let all: f64 = (0..LONG).map(window).sum();
    (Some(db(2.0 * re.hypot(im) / all)), db(loudest(false)))
}

/// What one of them has to do, all in dB.
struct Held {
    care: Care,
    /// How loud a tone at each of [`TONES`] has to be at least and at most, read at or
    /// near its own speed.
    least: [f64; 5],
    most: [f64; 5],
    /// How loud what is false may be beside it.
    falses: [f64; 5],
    /// And how loud read at twice its speed and more, when some of the tones are too
    /// high to be heard any longer.
    folds: f64,
}

const HELD: [Held; 6] = [
    Held {
        care: Care::Vintage,
        least: [-0.1, -0.3, -0.8, -1.8, -2.7],
        most: [0.0, 0.0, -0.5, -1.2, -1.8],
        falses: [-28.0, -14.0, -8.0, -5.0, -4.0],
        folds: 0.1,
    },
    Held {
        care: Care::LoFi,
        least: [-0.1, -0.5, -1.8, -4.0, -5.8],
        most: [0.0, -0.3, -1.4, -3.3, -5.0],
        falses: [-50.0, -34.0, -22.0, -14.0, -11.0],
        folds: -17.0,
    },
    Held {
        care: Care::Dull,
        least: [-0.1, -1.4, -4.6, -11.1, -19.0],
        most: [0.0, -1.1, -4.0, -9.4, -15.6],
        falses: [-70.0, -63.0, -71.0, -66.0, -67.0],
        folds: -67.0,
    },
    Held {
        care: Care::Eco,
        least: [-0.02, -0.02, -0.02, -0.02, -1.4],
        most: [0.15; 5],
        falses: [-83.0, -89.0, -85.0, -68.0, -47.0],
        folds: -79.0,
    },
    Held {
        care: Care::Good,
        least: [-0.02, -0.02, -0.02, -0.02, -0.5],
        most: [0.05; 5],
        falses: [-97.0, -95.0, -102.0, -88.0, -95.0],
        folds: -86.0,
    },
    Held {
        care: Care::Best,
        least: [-0.02, -0.02, -0.02, -0.02, -0.15],
        most: [0.02; 5],
        falses: [-104.0, -102.0, -103.0, -106.0, -95.0],
        folds: -102.0,
    },
];

#[test]
fn each_way_of_reading_does_to_a_tone_what_its_line_says() {
    for held in HELD {
        let name = held.care.name();
        for speed in SPEEDS {
            print!("| {name} | {speed} |");
            for (k, hz) in TONES.into_iter().enumerate() {
                let (level, falses) = figures(held.care, hz, speed);
                match level {
                    Some(level) => print!(" {level:.1} / {falses:.0} |"),
                    None => print!(" – / {falses:.0} |"),
                }
                let what = format!("{name}, {hz} Hz at {speed}: {level:?} and {falses}");
                if speed < 2.0 {
                    let level = level.expect("there is room for it");
                    assert!(level >= held.least[k] && level <= held.most[k], "{what}");
                    assert!(falses <= held.falses[k], "{what}");
                } else {
                    assert!(falses <= held.folds, "{what}");
                }
            }
            println!();
        }
    }
}

#[test]
#[ignore = "a measurement: prints, proves nothing"]
fn what_each_costs() {
    const N: usize = 48_000;
    let x: Vec<f32> = (0..4 * N + 400).map(|i| (i as f32 * 0.03).sin()).collect();
    let sound = Sound {
        channels: [&x, &x],
        stereo: true,
    };
    for care in Care::LISTED {
        print!("| {} |", care.name());
        for speed in SPEEDS {
            let kernel = care.kernel(speed);
            let once = || {
                let mut way = Way {
                    at: 200.37,
                    step: speed,
                    more: 0.0,
                };
                let mut out = [[0.0; SPAN]; 2];
                let begun = std::time::Instant::now();
                for _ in 0..N / SPAN {
                    read(kernel, sound, &mut way, SPAN, &mut out, Path::best());
                    std::hint::black_box(&out);
                }
                begun.elapsed().as_secs_f64() * 1e9 / N as f64
            };
            let least = (0..60).map(|_| once()).fold(f64::MAX, f64::min);
            print!(" {least:.1} |");
        }
        println!();
    }
}
