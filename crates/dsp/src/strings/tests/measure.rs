//! Measuring what comes out: a partial's pitch, its level and how it dies.

use std::f64::consts::TAU;

/// One partial of `x` at `f`, as a complex number, through a Hann window.
pub fn at(x: &[f32], rate: f64, f: f64) -> (f64, f64) {
    let n = x.len() as f64;
    let w = TAU * f / rate;
    let (mut re, mut im) = (0.0, 0.0);
    // A turning pointer, set right again now and then.
    for (block, part) in x.chunks(256).enumerate() {
        let from = (block * 256) as f64;
        let (mut s, mut c) = (w * from).sin_cos();
        let (ds, dc) = w.sin_cos();
        for (i, v) in part.iter().enumerate() {
            let t = (from + i as f64 + 0.5) / n;
            let v = f64::from(*v) * (0.5 - 0.5 * (TAU * t).cos());
            re += v * c;
            im -= v * s;
            (s, c) = (s * dc + c * ds, c * dc - s * ds);
        }
    }
    (4.0 * re / n, 4.0 * im / n)
}

/// How loud the partial at `f` is, 1 being a sine of amplitude 1... twice.
pub fn level(x: &[f32], rate: f64, f: f64) -> f64 {
    let (a, b) = at(x, rate, f);
    a.hypot(b) / 2.0
}

pub fn db(x: f64) -> f64 {
    20.0 * x.max(1e-12).log10()
}

/// The frequency of the partial near `f`: found by looking, then by how far
/// its phase moves between two halves.
pub fn pitch(x: &[f32], rate: f64, f: f64) -> f64 {
    partial(x, rate, f, 0.06 * f)
}

/// The same for one that has others as near as twice `reach`.
pub fn partial(x: &[f32], rate: f64, f: f64, reach: f64) -> f64 {
    // Look through a window just long enough to tell them apart.
    let n = ((4.0 * rate / reach) as usize).min(x.len() / 2);
    let mut best = (0.0, f);
    for step in 0..=32 {
        let g = f - reach + reach * f64::from(step) / 16.0;
        let l = level(&x[..n], rate, g);
        if l > best.0 {
            best = (l, g);
        }
    }
    // Then by how far its phase has moved, over longer and longer times.
    let mut f = best.1;
    let mut apart = n / 2;
    while apart + n <= x.len() {
        let (a, b) = (at(&x[..n], rate, f), at(&x[apart..apart + n], rate, f));
        let turned = b.1.atan2(b.0) - a.1.atan2(a.0);
        // The pointer starts again at 0 in the second.
        let off = turned - TAU * f * apart as f64 / rate;
        f += (off / TAU - (off / TAU).round()) * rate / apart as f64;
        apart = match apart {
            a if a + n == x.len() => break,
            a => (2 * a).min(x.len() - n),
        };
    }
    f
}

pub fn cents(a: f64, b: f64) -> f64 {
    1200.0 * (a / b).log2()
}

/// Seconds for the partial at `f` to fall by 60 dB, from a line through its
/// level over `x`, with other partials `apart` from it.
pub fn ring(x: &[f32], rate: f64, f: f64, apart: f64) -> f64 {
    let width = ((6.0 * rate / apart) as usize).max(512).min(x.len() / 3);
    let points: Vec<(f64, f64)> = (0..24)
        .map(|n| {
            let from = (x.len() - width) * n / 23;
            let l = level(&x[from..from + width], rate, f);
            (from as f64 / rate, db(l))
        })
        .collect();
    let n = points.len() as f64;
    let (mx, my) = points
        .iter()
        .fold((0.0, 0.0), |a, p| (a.0 + p.0 / n, a.1 + p.1 / n));
    let (xy, xx) = points.iter().fold((0.0, 0.0), |a, p| {
        (a.0 + (p.0 - mx) * (p.1 - my), a.1 + (p.0 - mx).powi(2))
    });
    -60.0 * xx / xy
}

pub fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0, |m, v| m.max(v.abs()))
}

pub fn rms(x: &[f32]) -> f64 {
    (x.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>() / x.len().max(1) as f64).sqrt()
}
