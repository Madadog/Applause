//! **The folds of a real voice**: what they do to the air in one cycle, for
//! every way of using them from pressed to breathed.
//!
//! The wave is the LF model (G. Fant, J. Liljencrants and Q. Lin, "A
//! four-parameter model of glottal flow", STL-QPSR 4, 1985): a sine that grows
//! while the folds open, and a quick return after they have shut. Its four
//! numbers move together when somebody sings softer or harder, and one number
//! says how (G. Fant, "The LF-model revisited", STL-QPSR 2-3, 1995): `Rd`, from
//! 0.3 for a voice that is pressed, over 0.8 to 1.2 for one that talks, to 2.7
//! for one that is nearly all breath.
//!
//! One cycle for each of twenty-five of those is worked out beforehand, and once
//! for every half octave of pitch with only the harmonics that can be heard
//! there. A fold goes through its cycle at whatever speed the pitch asks for,
//! between two shapes and between two samples. So nothing aliases, the voice
//! quality can move all the time, and every cycle can still be longer, weaker or
//! later than the one before it, because at its ends the wave is nothing.

use std::f64::consts::{PI, TAU};
use std::sync::OnceLock;

use crate::fft::Fft;

/// The shapes: `Rd` from 0.3 by tenths.
pub const SHAPES: usize = 25;
pub const LEAST: f32 = 0.3;
pub const APART: f32 = 0.1;
pub const MOST: f32 = LEAST + APART * (SHAPES - 1) as f32;

/// How many harmonics each table has.
const LEVELS: [usize; 13] = [8, 12, 16, 24, 32, 48, 64, 96, 128, 192, 256, 384, 512];
/// Points of the flow.
const FLOW: usize = 64;
const FINE: usize = 8192;

pub struct Folds {
    waves: Vec<f32>,
    /// Where the tables of a level begin, and how many points one cycle has.
    levels: [(usize, usize); LEVELS.len()],
    /// How wide the folds are open, 0 to 1.
    flow: Vec<[f32; FLOW + 1]>,
}

/// One cycle of the rate at which the flow changes, at `n` points: 0 when it
/// begins, -1 where the folds shut.
fn cycle(rd: f64, n: usize) -> Vec<f64> {
    let ra = (-1.0 + 4.8 * rd) / 100.0;
    let rk = (22.4 + 11.8 * rd) / 100.0;
    let rg = rk / (4.0 * (0.11 * rd / (0.5 + 1.2 * rk) - ra));
    let tp = 1.0 / (2.0 * rg);
    let te = (tp * (1.0 + rk)).min(0.97);
    let ta = ra.min(0.9 * (1.0 - te));
    let w = PI / tp;
    let left = 1.0 - te;
    // How fast it returns.
    let mut e = 1.0 / ta;
    for _ in 0..60 {
        e = (1.0 - (-e * left).exp()) / ta;
    }
    let back = -((1.0 - (-e * left).exp()) / e - left * (-e * left).exp()) / (e * ta);
    // How fast it grows, so that what flows in has flowed out again.
    let open = |a: f64| {
        let (s, c) = (w * te).sin_cos();
        let first = -1.0 / ((a * te).exp() * s);
        first * ((a * te).exp() * (a * s - w * c) + w) / (a * a + w * w)
    };
    let (mut lo, mut hi) = (-40.0, 400.0);
    for _ in 0..80 {
        let mid = 0.5 * (lo + hi);
        // The more it grows the less of it there is before the end.
        match open(mid) + back > 0.0 {
            true => lo = mid,
            false => hi = mid,
        }
    }
    let a = 0.5 * (lo + hi);
    let first = -1.0 / ((a * te).exp() * (w * te).sin());
    (0..n)
        .map(|i| {
            let t = i as f64 / n as f64;
            match t < te {
                true => first * (a * t).exp() * (w * t).sin(),
                false => {
                    let x = (-e * (t - te)).exp() - (-e * left).exp();
                    -x / (e * ta)
                }
            }
        })
        .collect()
}

impl Folds {
    /// The ones there are, made on first asking. Ask off the audio thread.
    pub fn get() -> &'static Folds {
        static FOLDS: OnceLock<Folds> = OnceLock::new();
        FOLDS.get_or_init(Folds::make)
    }

    fn make() -> Folds {
        let mut levels = [(0, 0); LEVELS.len()];
        let mut at = 0;
        for (level, most) in levels.iter_mut().zip(LEVELS) {
            let points = (8 * most).next_power_of_two();
            *level = (at, points);
            at += SHAPES * (points + 1);
        }
        let mut waves = vec![0.0f32; at + Folds::SPARE];
        let mut flow = Vec::with_capacity(SHAPES);
        let mut fine = Fft::new(FINE);
        let mut coarse: Vec<Fft> = levels.iter().map(|l| Fft::new(l.1)).collect();
        for shape in 0..SHAPES {
            let rd = f64::from(LEAST + APART * shape as f32);
            let one = cycle(rd, FINE);
            flow.push(opening(&one));
            let mut re: Vec<f32> = one.iter().map(|y| *y as f32).collect();
            let mut im = vec![0.0f32; FINE];
            fine.forward(&mut re, &mut im);
            for ((start, points), (most, fft)) in levels.iter().zip(LEVELS.iter().zip(&mut coarse))
            {
                let (mut a, mut b) = (vec![0.0f32; *points], vec![0.0f32; *points]);
                for h in 1..=*most {
                    // The last of them fade, or the wave would ring.
                    let x = (h as f64 / (*most + 1) as f64 - 0.8).max(0.0) / 0.2;
                    let fade = (0.5 + 0.5 * (PI * x).cos()) as f32 * 2.0 / FINE as f32;
                    // Backwards, by turning the sign round.
                    (a[h], b[h]) = (re[h] * fade, -im[h] * fade);
                }
                fft.forward(&mut a, &mut b);
                let to = &mut waves[start + shape * (points + 1)..][..points + 1];
                to[..*points].copy_from_slice(&a);
                to[*points] = a[0];
            }
        }
        Folds {
            waves,
            levels,
            flow,
        }
    }

    /// Which tables a voice of `hz` reads at `rate`: all the harmonics there is
    /// room for, and no more.
    pub fn level(&self, hz: f32, rate: f32) -> usize {
        let room = 0.47 * rate / hz.max(1.0);
        LEVELS
            .partition_point(|h| *h as f32 <= room)
            .saturating_sub(1)
    }

    /// How many numbers more than its own a [`wave`](Self::wave) goes on for, so
    /// that four can be taken from anywhere two of its own are wanted.
    pub const SPARE: usize = 2;

    /// One cycle of `shape`, with its first sample again at the end, and
    /// [`SPARE`](Self::SPARE) more that are none of it.
    #[inline]
    pub fn wave(&self, level: usize, shape: usize) -> &[f32] {
        let (start, points) = self.levels[level];
        &self.waves[start + shape.min(SHAPES - 1) * (points + 1)..][..points + 1 + Self::SPARE]
    }

    #[inline]
    pub fn flow(&self, shape: usize) -> &[f32; FLOW + 1] {
        &self.flow[shape.min(SHAPES - 1)]
    }
}

/// How wide the folds are, from how the flow changes: all that has flowed so
/// far, the widest being 1.
fn opening(change: &[f64]) -> [f32; FLOW + 1] {
    let mut out = [0.0f32; FLOW + 1];
    let (mut sum, mut most) = (0.0, 1e-9f64);
    let mut all = Vec::with_capacity(change.len());
    for c in change {
        sum += c;
        most = most.max(sum);
        all.push(sum);
    }
    for (k, out) in out.iter_mut().enumerate() {
        let at = (k * change.len() / FLOW).min(change.len() - 1);
        *out = (all[at] / most).clamp(0.0, 1.0) as f32;
    }
    out
}

/// How loud the first harmonic is beside the second, in decibels, for a shape:
/// what is measured of a real voice to find which it has.
pub fn slope(rd: f32) -> f32 {
    let one = cycle(f64::from(rd), 2048);
    let part = |h: f64| {
        let (mut a, mut b) = (0.0, 0.0);
        for (i, y) in one.iter().enumerate() {
            let (s, c) = (TAU * h * i as f64 / one.len() as f64).sin_cos();
            a += y * s;
            b += y * c;
        }
        a.hypot(b)
    };
    (20.0 * (part(1.0) / part(2.0)).log10()) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cycle_begins_and_ends_at_nothing_and_shuts_at_one() {
        for rd in [0.3, 0.8, 1.3, 2.0, 2.7] {
            let y = cycle(rd, 4096);
            let least = y.iter().copied().fold(0.0, f64::min);
            assert!((least + 1.0).abs() < 0.02, "{rd}: {least}");
            let flows: f64 = y.iter().sum::<f64>() / 4096.0;
            assert!(flows.abs() < 1e-3, "{rd}: {flows}");
            assert!(y[0].abs() < 1e-9 && y[4095].abs() < 0.01, "{rd}");
        }
    }

    #[test]
    fn a_softer_voice_is_more_of_its_lowest_harmonic() {
        // Fant's own measurement: 11.1 Rd less 7.6.
        for rd in [0.4f32, 0.8, 1.2, 1.6, 2.2] {
            let fant = 11.1 * rd - 7.6;
            assert!((slope(rd) - fant).abs() < 2.0, "{rd}: {} {fant}", slope(rd));
        }
    }

    #[test]
    fn a_table_has_no_more_harmonics_than_there_is_room_for() {
        let f = Folds::get();
        for (hz, rate) in [
            (60.0, 48e3),
            (220.0, 48e3),
            (1000.0, 44.1e3),
            (3000.0, 22e3),
        ] {
            let most = LEVELS[f.level(hz, rate)] as f32 * hz;
            assert!(most < 0.5 * rate || LEVELS[f.level(hz, rate)] == 8, "{hz}");
            assert!(
                most > 0.3 * rate || hz * 512.0 < 0.48 * rate,
                "{hz}: {most}"
            );
        }
        let (w, _) = f.wave(6, 8).split_at(LEVELS[6] * 8 + 1);
        assert_eq!(w[0], w[w.len() - 1]);
        let least = w.iter().copied().fold(0.0, f32::min);
        assert!((-1.1..-0.6).contains(&least), "{least}");
    }
}
