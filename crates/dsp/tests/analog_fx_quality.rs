//! **How far apart the qualities of each analog effect are**, as a number.
//!
//! Each model is played a phrase (noise and a chord, then nothing) with
//! nothing of the dry mixed in, at each quality; what comes out is measured
//! in third-octave bands from 40 Hz to 16 kHz, and the distance between two
//! qualities is how far apart their bands are on average, in dB, where they
//! are within 40 dB of the loudest (what is further down is covered). It
//! hears the
//! colour of an effect and what it adds, not its timing: an Eco that is late
//! by a sample, or whose wobble is at another place in its turn, is not the
//! further for it.
//!
//! ```text
//! cargo test -p applause-dsp --test analog_fx_quality -- --nocapture
//! ```

mod analog;

use applause_dsp_shared as _;

use analog::*;
use applause_dsp::analog::fx::{Effect, MODELS};
use applause_dsp::analog::Quality;

const SIZE: usize = 4096;

/// A Fourier transform in place, of a power of two.
fn fft(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let turn = -std::f64::consts::TAU / len as f64;
        for start in (0..n).step_by(len) {
            for k in 0..len / 2 {
                let (s, c) = (turn * k as f64).sin_cos();
                let (a, b) = (start + k, start + k + len / 2);
                let (tr, ti) = (re[b] * c - im[b] * s, re[b] * s + im[b] * c);
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
            }
        }
        len <<= 1;
    }
}

/// Power in each third-octave band, dB, averaged over half-overlapping frames
/// of both sides.
fn bands(sides: [&[f32]; 2]) -> Vec<f64> {
    let mut power = vec![0.0f64; SIZE / 2];
    for x in sides {
        for start in (0..x.len().saturating_sub(SIZE)).step_by(SIZE / 2) {
            let mut re: Vec<f64> = (0..SIZE)
                .map(|i| {
                    let w = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / SIZE as f64).cos();
                    f64::from(x[start + i]) * w
                })
                .collect();
            let mut im = vec![0.0; SIZE];
            fft(&mut re, &mut im);
            for (k, p) in power.iter_mut().enumerate() {
                *p += re[k] * re[k] + im[k] * im[k];
            }
        }
    }
    let hz = f64::from(RATE) / SIZE as f64;
    (0..27)
        .map(|b| {
            let mid = 40.0 * 2f64.powf(b as f64 / 3.0);
            let (lo, hi) = (mid / 2f64.powf(1.0 / 6.0), mid * 2f64.powf(1.0 / 6.0));
            let sum: f64 = (0..SIZE / 2)
                .filter(|k| (*k as f64 * hz) >= lo && (*k as f64 * hz) < hi)
                .map(|k| power[k])
                .sum();
            10.0 * (sum + 1e-12).log10()
        })
        .collect()
}

fn phrase() -> Vec<f32> {
    let n = (1.5 * RATE) as usize;
    let mut x = noise(n, 0.12, 21);
    for (hz, level) in [(110.0, 0.2), (164.8, 0.15), (277.2, 0.12), (440.0, 0.1)] {
        for (v, t) in x.iter_mut().zip(tone(hz, level, n, RATE)) {
            *v += t;
        }
    }
    x.extend(silence(RATE as usize / 2));
    x
}

fn heard(model: usize, q: Quality, x: &[f32]) -> Vec<f64> {
    let mut e = Effect::new();
    e.prepare(RATE, q);
    e.set_model(model);
    if let Some(i) = MODELS[model].knobs.iter().position(|k| k.name == "Mix") {
        e.set_knob(i, 100.0);
    }
    let (l, r) = play(&mut e, x);
    bands([&l, &r])
}

/// How far apart two sets of bands are, on average, where either is heard:
/// what is 40 dB under the loudest band of the two is taken as at that floor,
/// as what is beside it covers it.
fn apart(a: &[f64], b: &[f64]) -> f64 {
    let floor = a.iter().chain(b).fold(f64::MIN, |m, v| m.max(*v)) - 40.0;
    a.iter()
        .zip(b)
        .map(|(a, b)| (a.max(floor) - b.max(floor)).abs())
        .sum::<f64>()
        / a.len() as f64
}

#[test]
fn good_is_nearer_best_than_eco_is() {
    let x = phrase();
    println!("\nhow far each quality is from Best, dB on average over third-octave bands:");
    println!("{:18} {:>6} {:>6}", "", "Eco", "Good");
    let mut wrong = Vec::new();
    for (m, model) in MODELS.iter().enumerate().skip(1) {
        let [eco, good, best] = Quality::ALL.map(|q| heard(m, q, &x));
        let (eco, good) = (apart(&eco, &best), apart(&good, &best));
        println!("{:18} {eco:6.2} {good:6.2}", model.name);
        assert!(eco.is_finite() && good.is_finite(), "{}", model.name);
        if good > eco + 0.25 {
            wrong.push(format!(
                "{}: Good {good:.2} dB from Best, Eco {eco:.2}",
                model.name
            ));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
