//! **The machines**, eight at a time.
//!
//! The circuits are those of [`crate::analog::filters`], with the numbers that
//! make each of them a particular one ([`Paper`]), and they are solved as its
//! *Good* solves them: every curve is taken for the straight line that meets it
//! where it is thought to be now, which is as far past where it was a sample ago
//! as that was past the one before, and with only straight lines the loop has
//! an exact answer. What is said there about why is not said again here.
//!
//! What is left out: a unit's own spread, its hiss, and the coupling capacitor
//! at its output (the instrument has one of its own). Something is added: the
//! bass that a ladder loses as its resonance comes can be put back
//! ([`makes_up`]).

use super::{Keeps, Kind, Work};
use crate::analog::filters::{Bend, Paper, Parts, Shape};
use crate::parts::wide::Eight;

/// A curve for eight: its shape, and its numbers.
#[derive(Clone, Copy)]
struct Curve<E> {
    shape: Shape,
    s: E,
    fb: E,
}

impl<E: Eight> Curve<E> {
    #[inline(always)]
    fn of(bend: &Bend) -> Self {
        let (s, fb) = bend.numbers();
        Self {
            shape: bend.shape,
            s: E::all(s),
            fb: E::all(fb),
        }
    }

    /// The line from nothing to the curve at `v`, as a fraction.
    #[inline(always)]
    fn secant(&self, v: E) -> (E, E) {
        let one = E::all(1.0);
        let x = self.s * v;
        match self.shape {
            Shape::Line => (one, one),
            Shape::Tanh => {
                let (p, q) = tanh_over(x);
                (p, q + x * p * self.fb)
            }
            Shape::Soft => (one, (one + x * x).sqrt()),
            Shape::Hard => (one, (one + (x * x) * (x * x)).sqrt().sqrt()),
        }
    }

    #[inline(always)]
    fn ratio(&self, v: E) -> E {
        let (p, q) = self.secant(v);
        p / q
    }
}

/// `tanh(x) / x` as a fraction: the fit of `analog::filters::curves`, sum for
/// sum.
#[inline(always)]
fn tanh_over<E: Eight>(x: E) -> (E, E) {
    const EDGE: f32 = 7.8;
    let c = |x: f32| E::all(x);
    let a = x.abs();
    let u = a.least(c(EDGE)) * a.least(c(EDGE));
    let one = c(1.0);
    let p = one + u * (c(1.294_240_7e-1) + u * (c(2.969_122_4e-3) + u * c(1.162_767_7e-5)));
    let u2 = u * u;
    let q = (one + u * c(4.627_565_5e-1))
        + u2 * ((c(2.388_925_8e-2) + u * c(2.412_473_9e-4)) + u2 * c(2.523_731_9e-7));
    (p, q * (a * c(1.0 / EDGE)).most(one))
}

/// Where the `k`th curve is thought to be: its argument now and before are kept
/// side by side from `at` on.
#[inline(always)]
fn guess<E: Eight>(now: &[E], before: &[E], k: usize) -> E {
    now[k] + now[k] - before[k]
}

/// How much louder a filter with four poles in a row is made for the bass that
/// its feedback `k` takes away, at a *Bass* of `c`.
pub fn makes_up(c: f32, k: f32, kind: Kind) -> f32 {
    match kind {
        Kind::DiodeLadder => 1.0 + c * k * 0.1,
        _ => 1.0 + c * k * 0.5,
    }
}

#[inline(always)]
pub fn run<E: Eight>(paper: &Paper, kind: Kind, w: &mut Work<'_>, keeps: &mut Keeps) {
    match &paper.parts {
        Parts::Cascade { ladder, bend, taps } => match ladder {
            true => cascade::<E, true>(paper, bend, taps, w, keeps),
            false => cascade::<E, false>(paper, bend, taps, w, keeps),
        },
        Parts::Diode { bend } => diode::<E>(paper, bend, w, keeps),
        Parts::Key { high, band, bend } => match (high, band) {
            (true, _) => key::<E, true, false>(paper, bend, w, keeps),
            (_, true) => key::<E, false, true>(paper, bend, w, keeps),
            _ => key::<E, false, false>(paper, bend, w, keeps),
        },
        Parts::Svf { bend, taps } => svf::<E>(paper, bend, taps, w, keeps),
    }
    let _ = kind;
}

macro_rules! rows {
    ($keeps:expr, $from:expr, $n:expr) => {{
        let mut out = [E::all(0.0); $n];
        for k in 0..$n {
            out[k] = $keeps[$from + k].get::<E>();
        }
        out
    }};
}
macro_rules! put {
    ($keeps:expr, $from:expr, $rows:expr) => {
        for (k, x) in $rows.into_iter().enumerate() {
            $keeps[$from + k].set::<E>(x);
        }
    };
}

/// Four poles with a feedback round them: what `analog::filters::cascade` does.
#[inline(always)]
fn cascade<E: Eight, const LADDER: bool>(
    paper: &Paper,
    bend: &[Bend; 6],
    taps: &[f32; 5],
    w: &mut Work<'_>,
    keeps: &mut Keeps,
) {
    let one = E::all(1.0);
    let mut s = rows!(keeps, 0, 4);
    let mut now = rows!(keeps, 4, 6);
    let mut before = rows!(keeps, 10, 6);
    let mut curves = [Curve::<E>::of(&bend[0]); 6];
    for (c, b) in curves.iter_mut().zip(bend) {
        *c = Curve::of(b);
    }
    let last = *taps == [0.0, 0.0, 0.0, 0.0, 1.0];
    for t in w.from..w.to {
        let g = w.g[t].get::<E>();
        let k = w.resonance.at::<E>(t).within(0.0, 1.0) * E::all(paper.k_top);
        // The bass its feedback takes is put in beforehand, where the curves
        // are none the wiser.
        let bass = one + w.character.at::<E>(t) * k * E::all(0.5);
        let x = w.x[t].get::<E>();
        let (pi, qi) = curves[0].secant(guess(&now, &before, 0));
        let (pf, qf) = curves[1].secant(guess(&now, &before, 1));
        let none = E::all(0.0);
        let (mut e, mut m, mut ey, mut my) = ([none; 4], [none; 4], [none; 4], [none; 4]);
        for i in 0..4 {
            let (p, q) = curves[2 + i].secant(guess(&now, &before, 2 + i));
            let inv = one / (q + g * p);
            let (pp, qq) = (p * inv, q * inv);
            ey[i] = qq * s[i];
            match LADDER {
                true => {
                    my[i] = qq * g;
                    e[i] = pp * s[i];
                    m[i] = pp * g;
                }
                false => {
                    my[i] = g * pp;
                    e[i] = ey[i];
                    m[i] = my[i];
                }
            }
        }
        let e1s = e[1] + m[1] * e[0];
        let m1s = m[1] * m[0];
        let e2s = (e[2] + m[2] * e[1]) + (m[2] * m[1]) * e[0];
        let m2s = m[2] * m1s;
        let (e3, m3) = (ey[3] + my[3] * e2s, my[3] * m2s);
        let d = (pi * (qf * x - k * pf * e3)) / (qi * qf + k * pi * pf * m3);
        let y = [
            d,
            ey[0] + my[0] * d,
            ey[1] + my[1] * (e[0] + m[0] * d),
            ey[2] + my[2] * (e1s + m1s * d),
            e3 + m3 * d,
        ];
        before = now;
        now[0] = x - k * (pf / qf) * y[4];
        now[1] = y[4];
        for i in 0..4 {
            now[2 + i] = if LADDER { y[1 + i] } else { y[i] - y[1 + i] };
            s[i] = y[i + 1] + y[i + 1] - s[i];
        }
        let out = match last {
            true => y[4],
            false => {
                let mut out = y[0] * E::all(taps[0]);
                for i in 1..5 {
                    out = out + y[i] * E::all(taps[i]);
                }
                out
            }
        };
        w.x[t].set(out * bass);
    }
    put!(keeps, 0, s);
    put!(keeps, 4, now);
    put!(keeps, 10, before);
}

/// The diode ladder: what `analog::filters::diode` does.
#[inline(always)]
fn diode<E: Eight>(paper: &Paper, bend: &[Bend; 4], w: &mut Work<'_>, keeps: &mut Keeps) {
    let one = E::all(1.0);
    let mut s = rows!(keeps, 0, 4);
    let mut now = rows!(keeps, 4, 4);
    let mut before = rows!(keeps, 8, 4);
    let mut high = keeps[12].get::<E>();
    let curves = [
        Curve::<E>::of(&bend[0]),
        Curve::of(&bend[1]),
        Curve::of(&bend[2]),
        Curve::of(&bend[3]),
    ];
    // The coupling capacitor in the feedback, a high pass that stays where it
    // is: the cutoff's tangent has nothing to say about it.
    let gh = E::all(COUPLING);
    let h = one / (one + gh);
    for t in w.from..w.to {
        let g = w.g[t].get::<E>();
        let k = w.resonance.at::<E>(t).within(0.0, 1.0) * E::all(paper.k_top);
        let x = w.x[t].get::<E>();
        let bass = one + w.character.at::<E>(t) * k * E::all(0.1);
        let a1 = curves[0].ratio(guess(&now, &before, 0));
        let a2 = curves[1].ratio(guess(&now, &before, 1));
        let a3 = curves[2].ratio(guess(&now, &before, 2));
        let a4 = curves[3].ratio(guess(&now, &before, 3));
        let top = g + g;
        let n4 = one + top * a4;
        let n3 = n4 * (one + g * (a3 + a4)) - g * top * a4 * a4;
        let n2 = n3 * (one + g * (a2 + a3)) - g * g * a3 * a3 * n4;
        let n1 = n2 * (one + g * (a1 + a2)) - g * g * a2 * a2 * n3;
        let u4 = s[3];
        let u3 = s[2] * n4 + g * a4 * u4;
        let u2 = s[1] * n3 + g * a3 * u3;
        let u1 = s[0] * n2 + g * a2 * u2;
        let (i4, i3, i2, i1) = (one / n4, one / n3, one / n2, one / n1);
        let (al1, be1) = (u1 * i1, g * a1 * n2 * i1);
        let t2 = g * a2 * n3 * i2;
        let (al2, be2) = (u2 * i2 + t2 * al1, t2 * be1);
        let t3 = g * a3 * n4 * i3;
        let (al3, be3) = (u3 * i3 + t3 * al2, t3 * be2);
        let t4 = top * a4 * i4;
        let (al4, be4) = (u4 * i4 + t4 * al3, t4 * be3);
        let y0 = (x - k * h * (al4 - high)) / (one + k * h * be4);
        let y = [
            al1 + be1 * y0,
            al2 + be2 * y0,
            al3 + be3 * y0,
            al4 + be4 * y0,
        ];
        before = now;
        now = [y0 - y[0], y[0] - y[1], y[1] - y[2], y[2] - y[3]];
        for i in 0..4 {
            s[i] = y[i] + y[i] - s[i];
        }
        let low = (high + gh * y[3]) * h;
        high = low + low - high;
        w.x[t].set(y[3] * bass);
    }
    put!(keeps, 0, s);
    put!(keeps, 4, now);
    put!(keeps, 8, before);
    keeps[12].set(high);
}

/// `tan(π · 50 Hz / 96 kHz)`: at another rate it is another frequency, as low.
const COUPLING: f32 = 0.001_636_2;

/// Two poles with a feedback between them: what `analog::filters::key` does.
/// `BAND` is whether what goes in goes into the feedback.
#[inline(always)]
fn key<E: Eight, const HIGH: bool, const BAND: bool>(
    paper: &Paper,
    bend: &[Bend; 3],
    w: &mut Work<'_>,
    keeps: &mut Keeps,
) {
    let one = E::all(1.0);
    let mut s = rows!(keeps, 0, 3);
    let mut now = rows!(keeps, 3, 3);
    let mut before = rows!(keeps, 6, 3);
    let curves = [
        Curve::<E>::of(&bend[0]),
        Curve::of(&bend[1]),
        Curve::of(&bend[2]),
    ];
    for t in w.from..w.to {
        let g = w.g[t].get::<E>();
        let k = w.resonance.at::<E>(t).within(0.0, 1.0) * E::all(paper.k_top);
        let x = w.x[t].get::<E>();
        let (p1, q1) = curves[0].secant(guess(&now, &before, 0));
        let (p2, q2) = curves[1].secant(guess(&now, &before, 1));
        let ad = curves[2].ratio(guess(&now, &before, 2));
        let h = one / (one + g);
        let i1 = one / (q1 + g * p1);
        let y;
        let fb;
        if !HIGH {
            let none = E::all(0.0);
            let (xa, xc) = if BAND { (none, x) } else { (x, none) };
            let y1 = (q1 * s[0] + g * p1 * xa) * i1;
            let i2 = one / (q2 + g * p2 * (one - ad * k * h));
            let from = q2 * s[1] + g * p2 * (xc - s[2]) * h;
            y = (from + g * p2 * y1) * i2;
            fb = ad * k * y + xc;
            let to = y1 + (fb - s[2]) * h;
            before = now;
            now = [xa - y1, to - y, k * y];
            s[0] = y1 + y1 - s[0];
            s[1] = y + y - s[1];
        } else {
            let low1 = (q1 * s[0] + g * p1 * x) * i1;
            let high1 = x - low1;
            let i2 = one / (q2 + g * p2);
            let rest = q2 * i2;
            let p = q2 * s[1] * i2;
            let over = one / (one - rest * g * ad * k * h);
            y = (rest * (high1 + s[2] * h) - p) * over;
            fb = ad * k * y;
            let to = high1 + (s[2] + g * fb) * h;
            let low2 = to - y;
            before = now;
            now = [x - low1, to - low2, k * y];
            s[0] = low1 + low1 - s[0];
            s[1] = low2 + low2 - s[1];
        }
        let low = (s[2] + g * fb) * h;
        s[2] = low + low - s[2];
        w.x[t].set(y);
    }
    put!(keeps, 0, s);
    put!(keeps, 3, now);
    put!(keeps, 6, before);
}

/// Two integrators in a loop: what `analog::filters::svf` does.
#[inline(always)]
fn svf<E: Eight>(
    paper: &Paper,
    bend: &[Bend; 3],
    taps: &[f32; 3],
    w: &mut Work<'_>,
    keeps: &mut Keeps,
) {
    let one = E::all(1.0);
    let mut s = rows!(keeps, 0, 2);
    let mut now = rows!(keeps, 2, 2);
    let mut before = rows!(keeps, 4, 2);
    let curves = [
        Curve::<E>::of(&bend[0]),
        Curve::of(&bend[1]),
        Curve::of(&bend[2]),
    ];
    let taps = [E::all(taps[0]), E::all(taps[1]), E::all(taps[2])];
    for t in w.from..w.to {
        let g = w.g[t].get::<E>();
        let k = w.resonance.at::<E>(t).within(0.0, 1.0) * E::all(paper.k_top);
        let x = w.x[t].get::<E>();
        let a1 = curves[0].ratio(guess(&now, &before, 0));
        let band = guess(&now, &before, 1);
        let (a2, ar) = (curves[1].ratio(band), curves[2].ratio(band));
        let damp = E::all(2.0) - (k + k) * ar + g * a2;
        let bp = (s[0] + g * a1 * (x - s[1])) / (one + g * a1 * damp);
        let hp = x - s[1] - damp * bp;
        let lp = s[1] + g * a2 * bp;
        before = now;
        now = [hp, bp];
        s[0] = bp + bp - s[0];
        s[1] = lp + lp - s[1];
        w.x[t].set(taps[0] * lp + taps[1] * bp + taps[2] * hp);
    }
    put!(keeps, 0, s);
    put!(keeps, 2, now);
    put!(keeps, 4, before);
}
