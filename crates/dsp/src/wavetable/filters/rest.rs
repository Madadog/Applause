//! **The others**: combs, a mouth, phasers; and three that take a wave apart
//! instead of filtering it.

use super::{Keeps, Kind, Way, Work};
use crate::parts::wide::{exp2, sine, Eight, EightWhole};
use crate::wavetable::pluck::{angle, LONG};
use crate::wavetable::rows::Row;

/// The first three resonances of a mouth, in Hz, from one vowel to the next.
const VOWELS: [[f32; 3]; 5] = [
    [730.0, 1_090.0, 2_440.0],
    [530.0, 1_840.0, 2_480.0],
    [300.0, 2_250.0, 3_000.0],
    [570.0, 840.0, 2_410.0],
    [310.0, 720.0, 2_240.0],
];
/// The cutoff at which they are where they are.
const MOUTH: f32 = 1_000.0;
/// How loud each of them is.
const LOUD: [f32; 3] = [1.0, 0.7, 0.4];

#[inline(always)]
pub fn run<E: Eight>(kind: Kind, w: &mut Work<'_>, keeps: &mut Keeps) {
    match kind {
        Kind::CombUp => comb::<E, 0>(w, keeps),
        Kind::CombDown => comb::<E, 1>(w, keeps),
        Kind::CombFlat => comb::<E, 2>(w, keeps),
        Kind::Vowel => mouth::<E>(w, keeps),
        Kind::Phaser4 => phaser::<E, 4>(w, keeps),
        Kind::Phaser8 => phaser::<E, 8>(w, keeps),
        Kind::Crush => crush::<E>(w, keeps),
        Kind::Ring => ring::<E>(w, keeps),
        _ => fold::<E>(w, keeps),
    }
}

/// A line as long as a turn of the cutoff. `HOW` is 0 for one that feeds back,
/// 1 for one that feeds back upside down, and 2 for one that mostly feeds
/// forward.
#[inline(always)]
fn comb<E: Eight, const HOW: u8>(w: &mut Work<'_>, keeps: &mut Keeps) {
    let one = E::all(1.0);
    let mut low = keeps[1].get::<E>();
    let base = w.lines.at;
    for t in w.from..w.to {
        let at = base.wrapping_add(t as u32);
        let x = w.x[t].get::<E>();
        // Half a turn for the one that is upside down, so that its lowest peak
        // is at the cutoff as well.
        let step = w.g[t].get::<E>();
        let long = one / step.most(E::all(1.0 / 7_000.0));
        let long = if HOW == 1 { long * E::all(0.5) } else { long };
        let back = w.resonance.at::<E>(t).within(0.0, 1.0);
        let back = back * (E::all(2.0) - back) * E::all(0.995);
        let dull = w.character.at::<E>(t).within(0.0, 1.0);
        let dull = dull * dull * E::all(0.8);
        let double = (step + step).least(E::all(0.45));
        let (sin, cos) = (sine(double), sine(E::all(0.5) - double));
        let late = angle(dull * sin / (one - dull * cos)) / step;
        let y = w
            .lines
            .read::<E>(&w.line, at, (long - late).within(3.0, (LONG - 8) as f32));
        low = y + dull * (low - y);
        let out = match HOW {
            0 => x + back * low,
            1 => x - back * low,
            _ => x + low,
        };
        let round = match HOW {
            2 => x + back * low * E::all(0.9),
            _ => out,
        };
        w.lines.write::<E>(&w.line, at, round.within(-16.0, 16.0));
        // As loud whatever is fed back, between its peaks and its valleys.
        let by = match HOW {
            2 => E::all(0.6) * (one - back * E::all(0.4)),
            _ => (one - back * back + E::all(0.02)).sqrt(),
        };
        w.x[t].set(out * by);
    }
    keeps[1].set(low);
}

/// Where the resonances are at `c`, as octaves over the cutoff.
fn formants(c: f32) -> [f32; 3] {
    let at = c.clamp(0.0, 1.0) * 3.999;
    let (k, part) = (at as usize, at.fract());
    std::array::from_fn(|n| {
        let [a, b] = [VOWELS[k][n], VOWELS[k + 1][n]].map(|hz| (hz / MOUTH).log2());
        a + (b - a) * part
    })
}

#[inline(always)]
fn mouth<E: Eight>(w: &mut Work<'_>, keeps: &mut Keeps) {
    let one = E::all(1.0);
    // Where each is, from one end of the tick to the other.
    let ends = [w.from, w.to].map(|t| w.character.before(t).0.map(formants));
    let mut to = [Way::default(); 3];
    for (n, to) in to.iter_mut().enumerate() {
        let [a, b] = [0, 1].map(|end| Row(ends[end].map(|f| f[n])));
        *to = Way::new(exp2(a.get::<E>()), exp2(b.get::<E>()), w.from, w.to);
    }
    let mut s = [E::all(0.0); 6];
    for (k, s) in s.iter_mut().enumerate() {
        *s = keeps[k].get();
    }
    for t in w.from..w.to {
        let x = w.x[t].get::<E>();
        let g = w.g[t].get::<E>();
        let k = exp2(w.resonance.at::<E>(t) * E::all(-3.0) - E::all(1.7));
        let mut y = E::all(0.0);
        for n in 0..3 {
            // Near enough: the tangent is its angle, but for the highest.
            let g = (g * to[n].at::<E>(t)).within(0.0, 8.0);
            let (s1, s2) = (s[2 * n], s[2 * n + 1]);
            let a1 = one / (one + g * (g + k));
            let band = (s1 + g * (x - s2)) * a1;
            let low = s2 + g * band;
            s[2 * n] = band + band - s1;
            s[2 * n + 1] = low + low - s2;
            y = match n {
                1 => y - k * band * E::all(LOUD[1]),
                _ => y + k * band * E::all(LOUD[n]),
            };
        }
        w.x[t].set(y * E::all(1.6));
    }
    for (k, s) in s.into_iter().enumerate() {
        keeps[k].set(s);
    }
}

/// `N` all-passes in a row with a feedback round them, and half of what goes in
/// beside them.
#[inline(always)]
fn phaser<E: Eight, const N: usize>(w: &mut Work<'_>, keeps: &mut Keeps) {
    let one = E::all(1.0);
    let mut s = [E::all(0.0); 8];
    for (k, s) in s.iter_mut().enumerate() {
        *s = keeps[k].get();
    }
    for t in w.from..w.to {
        let x = w.x[t].get::<E>();
        let g = w.g[t].get::<E>();
        let back = w.resonance.at::<E>(t).within(0.0, 1.0) * E::all(0.95);
        // How far each pair is from the next, in octaves: none at nothing.
        let apart = exp2(w.character.at::<E>(t) * E::all(1.6));
        let mut stage = g;
        // Each is `a·x + rest`, and so is the whole of them.
        let (mut a, mut rest) = (one, E::all(0.0));
        let mut each = [(one, one); 8];
        let half = N as i32 / 2;
        let down = one / apart;
        for _ in 1..half {
            stage = stage * down.sqrt();
        }
        for n in 0..N {
            if n > 0 && n % 2 == 0 {
                stage = stage * apart;
            }
            let h = one / (one + stage);
            let by = (stage - one) * h;
            each[n] = (by, h);
            // y = by·x + 2·s·h
            rest = by * rest + (s[n] + s[n]) * h;
            a = a * by;
        }
        let into = (x - back * rest) / (one + back * a);
        let mut y = into;
        for n in 0..N {
            let (by, h) = each[n];
            let out = by * y + (s[n] + s[n]) * h;
            // The low pass in it, whose state it is.
            let low = (y + out) * E::all(0.5);
            s[n] = low + low - s[n];
            y = out;
        }
        w.x[t].set((x + y) * E::all(0.5));
    }
    for (k, s) in s.into_iter().enumerate() {
        keeps[k].set(s);
    }
}

/// Held as long as a turn of the cutoff lasts, in steps.
#[inline(always)]
fn crush<E: Eight>(w: &mut Work<'_>, keeps: &mut Keeps) {
    let mut clock = keeps[1].get::<E>();
    let (mut held, mut was) = (keeps[2].get::<E>(), keeps[3].get::<E>());
    for t in w.from..w.to {
        let x = w.x[t].get::<E>();
        let step = w.g[t].get::<E>();
        let before = clock;
        // Twice the cutoff, so that what is under it is what is left.
        clock = (clock + step + step).part();
        let now = clock;
        // From sixteen bits to one and a half.
        let many = exp2(E::all(15.0) - w.resonance.at::<E>(t).within(0.0, 1.0) * E::all(14.5));
        let y = x * many;
        let low = y.within(-1e6, 1e6);
        let whole = (low + E::all(0.5).signed(low)).whole().real() / many;
        was = held.or(was, now, before);
        held = whole.or(held, now, before);
        let smooth = w.character.at::<E>(t).within(0.0, 1.0);
        let line = was + (held - was) * now;
        w.x[t].set(held + (line - held) * smooth);
    }
    keeps[1].set(clock);
    keeps[2].set(held);
    keeps[3].set(was);
}

/// Times a sine at the cutoff.
#[inline(always)]
fn ring<E: Eight>(w: &mut Work<'_>, keeps: &mut Keeps) {
    let one = E::all(1.0);
    let mut turn = keeps[1].get::<E>();
    for t in w.from..w.to {
        turn = (turn + w.g[t].get::<E>()).part();
        let y = sine((turn + turn) - one);
        // Harder at its edges the more there is of the resonance.
        let edge = one + w.resonance.at::<E>(t).within(0.0, 1.0) * E::all(12.0);
        let z = y * edge;
        let y = z / (one + z * z * (one - one / edge)).sqrt();
        let deep = w.character.at::<E>(t).within(0.0, 1.0);
        let x = w.x[t].get::<E>();
        w.x[t].set(x * ((one - deep) + deep * y));
    }
    keeps[1].set(turn);
}

/// Folded back whenever it goes too far, as far as it is driven, and then
/// through a low pass.
#[inline(always)]
fn fold<E: Eight>(w: &mut Work<'_>, keeps: &mut Keeps) {
    let one = E::all(1.0);
    let (mut s1, mut s2) = (keeps[0].get::<E>(), keeps[1].get::<E>());
    let mut last = keeps[2].get::<E>();
    // The sine of any number of half turns, the other way up.
    let turned = |x: E| {
        let turns = (x * E::all(0.5) + E::all(64.0)).part();
        sine(turns + turns - one)
    };
    for t in w.from..w.to {
        let lean = (w.character.at::<E>(t) - E::all(0.5)) * E::all(0.9);
        let x = w.x[t].get::<E>() * E::all(0.35) + lean * E::all(0.5);
        let x = x.within(-60.0, 60.0);
        // The mean of the sine between the last sample and this one, which
        // folds much less over than the sine at each.
        let (middle, half) = ((x + last) * E::all(0.5), (x - last) * E::all(0.5));
        last = x;
        let round = turned(half) / (half * E::all(std::f32::consts::PI));
        let round = (E::all(0.0) - one).or(round, half.abs(), E::all(1e-3));
        let y = turned(middle) * round;
        let g = w.g[t].get::<E>();
        let k = exp2(w.resonance.at::<E>(t) * E::all(-6.3) + one);
        let a1 = one / (one + g * (g + k));
        let band = (s1 + g * (y - s2)) * a1;
        let low = s2 + g * band;
        s1 = band + band - s1;
        s2 = low + low - s2;
        w.x[t].set(low);
    }
    keeps[0].set(s1);
    keeps[1].set(s2);
    keeps[2].set(last);
}

/// How much of a wave at `r` times the cutoff gets through.
pub fn response(kind: Kind, r: f64, resonance: f32, character: f32) -> f64 {
    use std::f64::consts::TAU;
    let (back, c) = (f64::from(resonance), f64::from(character));
    match kind {
        Kind::CombUp | Kind::CombDown | Kind::CombFlat => {
            let back = back * (2.0 - back) * 0.995;
            let dull = c * c * 0.8;
            // Dull once round, at a sample of a hundredth of the cutoff's turn.
            let w = TAU * r * 0.01;
            let low = (1.0 - dull) / (1.0 + dull * dull - 2.0 * dull * w.cos()).sqrt();
            let long = if kind == Kind::CombDown { 0.5 } else { 1.0 };
            let (cos, sin) = ((TAU * r * long).cos(), (TAU * r * long).sin());
            let of = |by: f64| ((1.0 - by * low * cos).powi(2) + (by * low * sin).powi(2)).sqrt();
            match kind {
                Kind::CombUp => (1.02 - back * back).sqrt() / of(back),
                Kind::CombDown => (1.02 - back * back).sqrt() / of(-back),
                _ => {
                    let softer = 0.6 * (1.0 - 0.4 * back);
                    let back = back * 0.9;
                    // One, and one that is late, over the feedback.
                    let up = ((1.0 + (1.0 - back) * low * cos).powi(2)
                        + ((1.0 - back) * low * sin).powi(2))
                    .sqrt();
                    softer * up / of(back)
                }
            }
        }
        Kind::Vowel => {
            let k = (-3.0 * back - 1.7).exp2();
            let (mut re, mut im) = (0.0, 0.0);
            for (n, octave) in formants(character).into_iter().enumerate() {
                let r = r / f64::from(octave).exp2();
                let (a, b) = (1.0 - r * r, k * r);
                let by = f64::from(LOUD[n]) * k * r / (a * a + b * b);
                let sign = if n == 1 { -1.0 } else { 1.0 };
                (re, im) = (re + sign * by * b, im + sign * by * a);
            }
            1.6 * (re * re + im * im).sqrt()
        }
        Kind::Phaser4 | Kind::Phaser8 => {
            let n = if kind == Kind::Phaser4 { 4 } else { 8 };
            let apart = 1.6 * c;
            let turn: f64 = (0..n)
                .map(|k| {
                    let octave = ((k / 2) as f64 - 0.25 * (n - 2) as f64) * apart;
                    -2.0 * (r / octave.exp2()).atan() + std::f64::consts::PI
                })
                .sum();
            // All of it is turned and nothing is softer; then the feedback.
            let (cos, sin) = (turn.cos(), turn.sin());
            let back = back * 0.95;
            let (a, b) = (1.0 + back * cos, back * sin);
            let over = a * a + b * b;
            let (re, im) = ((cos * a + sin * b) / over, (sin * a - cos * b) / over);
            0.5 * ((1.0 + re).powi(2) + im * im).sqrt()
        }
        Kind::Fold => {
            let k = (1.0 - 6.3 * back).exp2();
            1.0 / ((1.0 - r * r).powi(2) + (k * r).powi(2)).sqrt()
        }
        // What these do is not to one frequency at a time.
        _ => 1.0,
    }
}
