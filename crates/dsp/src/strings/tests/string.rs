//! One string by itself: its pitch, how it dies, and how stiff it is.

use super::measure::*;
use crate::strings::fit::Wants;
use crate::strings::wave::{Wave, CHUNK};

const RATES: [f64; 4] = [44_100.0, 48_000.0, 96_000.0, 192_000.0];

pub fn wants(rate: f64, pitch: f64) -> Wants {
    Wants {
        rate,
        pitch,
        stiff: 0.0,
        ring: 6.0,
        high: 1.0,
        knee: 0.0,
        sections: 0,
    }
}

/// A string given a tap at the bridge, and what arrives there.
pub fn tapped(w: &Wants, seconds: f64) -> Vec<f32> {
    let fit = w.fit();
    let mut s = Wave::new((2.0 * w.rate / w.pitch) as usize);
    s.begin(&fit, fit.delay);
    let mut out = vec![0.0f32; (seconds * w.rate) as usize];
    let mut done = 0;
    while done < out.len() {
        let k = s.at_once().min(out.len() - done);
        let mut x = [0.0; CHUNK];
        s.arriving(&mut x[..k]);
        for (j, x) in x[..k].iter_mut().enumerate() {
            // Something narrow, with every partial in it.
            let t = (done + j) as f64 / (w.rate / 12_000.0);
            if t < 1.0 {
                *x += (0.5 - 0.5 * (std::f64::consts::TAU * t).cos()) as f32;
            }
        }
        s.leaving(&x[..k]);
        out[done..done + k].copy_from_slice(&x[..k]);
        s.go::<CHUNK>(k);
        done += k;
    }
    out
}

#[test]
fn a_string_is_in_tune_from_the_lowest_to_the_highest() {
    for rate in RATES {
        for note in (21..=108).step_by(3) {
            let f = 440.0 * 2f64.powf((f64::from(note) - 69.0) / 12.0);
            for (stiff, sections) in [(0.0, 0), (1e-4, 4), (2e-3, 8)] {
                let w = Wants {
                    stiff,
                    sections,
                    ..wants(rate, f)
                };
                let x = tapped(&w, 1.0);
                let got = pitch(&x[(0.1 * rate) as usize..], rate, f);
                let off = cents(got, f);
                assert!(
                    off.abs() < 0.8,
                    "{rate} note {note} B {stiff}: {off:.2} cents {:?}",
                    w.fit()
                );
            }
        }
    }
}

#[test]
fn it_rings_as_long_as_it_is_told_to() {
    for rate in RATES {
        for note in [28, 45, 60, 72, 84] {
            let f = 440.0 * 2f64.powf((f64::from(note) - 69.0) / 12.0);
            for (ring_for, high) in [(10.0, 2.0), (3.0, 0.3), (0.4, 0.1)] {
                let w = Wants {
                    ring: ring_for,
                    high,
                    ..wants(rate, f)
                };
                let x = tapped(&w, (ring_for * 0.6).min(3.0));
                let low = ring(&x, rate, f, f);
                assert!(
                    (low / ring_for - 1.0).abs() < 0.05,
                    "{note}: {low} of {ring_for}"
                );
                // The partial nearest to where the second time is given.
                let n = (4000.0 / f).round().max(2.0);
                let to = (1.5 * high * rate) as usize;
                let top = ring(&x[..to.min(x.len())], rate, n * f, f);
                let at = 1.0 / ring_for
                    + (1.0 / high - 1.0 / ring_for) * ((n * f).powi(2) - f * f) / 16e6;
                assert!(
                    (top * at - 1.0).abs() < 0.12,
                    "{rate} {note} partial {n}: {top} of {}",
                    1.0 / at
                );
            }
        }
    }
}

/// Fletcher's law, for the stiffness of real strings: a steel guitar's low E
/// (a core of 0.46 mm under 115 N on 648 mm), a nylon one's G, a piano's
/// lowest C and middle C (Fletcher 1964; Chaigne and Askenfelt 1994).
#[test]
fn the_partials_of_a_stiff_string_are_where_fletcher_put_them() {
    for (what, f, b, sections, upto) in [
        ("steel guitar", 82.41, 8.8e-5, 4, 16),
        ("nylon guitar", 196.0, 1.1e-4, 4, 14),
        ("piano C2", 65.41, 1.5e-4, 8, 16),
        ("piano C4", 261.6, 3.8e-4, 8, 12),
        ("piano C6", 1046.5, 2.5e-3, 4, 4),
    ] {
        let w = Wants {
            stiff: b,
            sections,
            ..wants(48_000.0, f)
        };
        let x = tapped(&w, 1.2);
        let x = &x[4000..];
        for n in 2..=upto {
            let n = f64::from(n);
            let belongs = n * f * ((1.0 + b * n * n) / (1.0 + b)).sqrt();
            let got = partial(x, 48_000.0, belongs, 0.4 * f);
            let off = cents(got, belongs);
            let stretch = cents(belongs, n * f);
            assert!(
                off.abs() < 2.0 + 0.6 * stretch.abs(),
                "{what} partial {n}: {off:.1} cents from where it belongs, stretched {stretch:.1}"
            );
        }
        // And the coefficient read back from them, as it would be measured.
        let n = f64::from(upto) * 0.6;
        let n = n.round();
        let there = n * f * ((1.0 + b * n * n) / (1.0 + b)).sqrt();
        let r = partial(x, 48_000.0, there, 0.4 * f);
        let r = (r / (n * pitch(x, 48_000.0, f))).powi(2);
        let got = (r - 1.0) / (n * n - r);
        assert!(
            (got / b - 1.0).abs() < 0.35,
            "{what}: B of {got:.2e}, not {b:.2e}"
        );
    }
}
