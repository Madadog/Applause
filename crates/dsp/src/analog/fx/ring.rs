//! **A ring modulator and a frequency shifter**: the sound times a sine,
//! and the sound times a sine with one of its two sidebands taken away.
//!
//! # Ring modulator
//!
//! * **Diode**: four diodes in a ring between two transformers. Whichever
//!   pair the carrier turns on passes the signal one way up or the other, so
//!   at its heart it is the signal times the sign of the carrier, smoothed
//!   where the diodes are half on. Each diode is Parker's piecewise curve
//!   ("A simple digital model of the diode-based ring-modulator", DAFx 2011):
//!   nothing under 0.2 V, a parabola to 0.4 V, a line above. **Leak** makes
//!   one pair a little unlike the other, as real diodes are, so that the
//!   carrier and the signal come through a little.
//! * **Transistor**: the four-quadrant multiplier of the 1970s, two pairs of
//!   transistors, each giving a `tanh` of what it is given.
//! * **Multiplier**: the arithmetic.
//!
//! What a ring makes goes far above what goes in, so the diode and the
//! transistor run at twice the rate at Good and four times at Best, the
//! carrier worked out there too: what folds back is 94 and 108 dB down. At
//! Eco they run at the rate and fold.
//!
//! # Frequency shifter
//!
//! The Bode kind: the sound through two chains of all-pass sections whose
//! outputs are a quarter turn apart at every frequency (a Hilbert pair), one
//! times a cosine and the other times a sine. Their sum is the sound moved up
//! by the carrier's frequency and their difference moved down: every partial by
//! the same number of hertz, so harmonics stop being harmonic. The left side
//! is up and the right down, as the unit's two outputs were.
//!
//! The sections are this file's own design (minimax, for 15 Hz to 100 kHz of
//! the bilinear transform's warped axis, which holds 20 Hz to 20 kHz at any
//! rate from 44.1 kHz up): six a chain at Eco (the unwanted sideband 44 dB
//! down), eight at Good (61 dB), eleven at Best (86 dB).

use super::four::Four;
use super::over::{Late, Over, FINE, RUN};
use super::parts::{blended, flush, mix_gains, pc, rail, share, Curve, High, Tanh};
use super::{Knobs, Quality};
use crate::parts::wide::Eight;
use std::f32::consts::TAU;

/// A carrier that is always a sine: a turning pair, set right every block.
#[derive(Clone, Copy, Debug)]
struct Carrier {
    c: f32,
    s: f32,
    phase: f64,
}

impl Default for Carrier {
    fn default() -> Self {
        Carrier {
            c: 1.0,
            s: 0.0,
            phase: 0.0,
        }
    }
}

impl Carrier {
    /// Back onto the circle, where the phase says, every block.
    fn renew(&mut self) {
        let (s, c) = (TAU as f64 * self.phase).sin_cos();
        (self.c, self.s) = (c as f32, s as f32);
    }

    /// The turn a sample makes at `hz` for a rate.
    fn step(hz: f32, rate: f32) -> (f32, f32) {
        let w = TAU * hz / rate;
        (w.cos(), w.sin())
    }

    #[inline]
    fn next(&mut self, (cw, sw): (f32, f32)) -> (f32, f32) {
        let out = (self.c, self.s);
        (self.c, self.s) = (self.c * cw - self.s * sw, self.c * sw + self.s * cw);
        out
    }
}

/// Parker's diode: off under `VB`, a parabola to `VL`, a line above.
#[inline(always)]
fn diode(v: f32, vb: f32) -> f32 {
    const VL: f32 = 0.4;
    // All three worked out and one taken: nothing for a loop to branch on.
    let (bent, straight) = (
        (v - vb) * (v - vb) / (2.0 * (VL - vb)),
        v - VL + (VL - vb) * 0.5,
    );
    let on = if v <= VL { bent } else { straight };
    if v <= vb {
        0.0
    } else {
        on
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Ring {
    rate: f32,
    over: [Over; 2],
    late: [Late; 2],
    carrier: Carrier,
}

impl Ring {
    pub(super) fn new(rate: f32, quality: Quality) -> Self {
        let times = match quality {
            Quality::Eco => 1,
            Quality::Good => 2,
            Quality::Best => 4,
        };
        Ring {
            rate,
            over: [Over::new(times); 2],
            late: [Late::default(); 2],
            carrier: Carrier::default(),
        }
    }

    #[inline(always)]
    pub(super) fn run<E: Eight>(
        &mut self,
        _mem: &mut [f32],
        k: &Knobs,
        l: &mut [f32],
        r: &mut [f32],
    ) {
        let hz = k[0].clamp(0.0, 0.45 * self.rate);
        let kind = (k[1].max(0.0) as usize).min(2);
        let leak = pc(k[2]).min(1.0);
        let drive = 0.25 + 1.5 * pc(k[3]).min(1.0);
        let mix = mix_gains(pc(k[4]));
        let (times, late) = (self.over[0].times(), self.over[0].late());
        let turn = Carrier::step(hz, self.rate * times as f32);
        self.carrier.renew();
        self.carrier.phase =
            (self.carrier.phase + f64::from(hz) * l.len() as f64 / f64::from(self.rate)).fract();
        // One pair of diodes a little unlike the other.
        let (vb1, vb2) = (0.2 * (1.0 - 0.15 * leak), 0.2 * (1.0 + 0.15 * leak));
        for (l, r) in l.chunks_mut(RUN).zip(r.chunks_mut(RUN)) {
            let n = l.len();
            let mut carrier = [0.0f32; FINE];
            for c in &mut carrier[..times * n] {
                *c = self.carrier.next(turn).0;
            }
            for ((dry, over), wait) in [l, r].into_iter().zip(&mut self.over).zip(&mut self.late) {
                let (mut fine, mut y) = ([0.0; FINE], [0.0; RUN]);
                let x = over.up::<E>(dry, &mut fine);
                let each = x.iter_mut().zip(&carrier);
                match kind {
                    0 => {
                        for (x, c) in each {
                            let (a, b) = (0.5 * (*x * drive), 1.2 * c);
                            *x = (diode(b + a, vb1) - diode(b - a, vb2) - diode(-b + a, vb1)
                                + diode(-b - a, vb2))
                                / drive;
                        }
                    }
                    1 => {
                        let whole = (2.0f32).tanh();
                        for (x, c) in each {
                            let v = *x * drive;
                            let g = tanh(1.5 * v) / 1.5;
                            *x = (g * tanh(2.0 * c) / whole + 0.02 * leak * (c + v)) / drive;
                        }
                    }
                    _ => {
                        for (x, c) in each {
                            *x = *x * c + 0.02 * leak * (c + *x);
                        }
                    }
                }
                over.down::<E>(x, &mut y[..n]);
                wait.run(dry, late);
                blended(dry, &y[..n], mix);
            }
        }
    }
}

#[inline(always)]
fn tanh(x: f32) -> f32 {
    Tanh::f(f64::from(x)) as f32
}

/// The poles of each chain, Hz on the warped axis, for six, eight and eleven
/// sections.
const ECO_A: [f32; 6] = [
    6.562_518, 61.783_18, 342.443_6, 1_872.813, 10_262.76, 60_698.85,
];
const ECO_B: [f32; 6] = [
    24.712_17, 146.159_5, 800.934_2, 4_380.283, 24_278.45, 228_570.8,
];
const GOOD_A: [f32; 8] = [
    4.858_184, 35.339_12, 131.358, 470.981_4, 1_684.146, 6_025.523, 21_772.56, 90_290.22,
];
const GOOD_B: [f32; 8] = [
    16.613_09, 68.894_04, 248.941, 890.659_3, 3_184.839, 11_419.17, 42_445.88, 308_757.3,
];
const BEST_A: [f32; 11] = [
    3.505_335, 21.522_84, 59.374_99, 151.942_5, 384.529_7, 971.492_5, 2_454.022, 6_202.899,
    15_747.27, 41_134.4, 132_957.8,
];
const BEST_B: [f32; 11] = [
    11.281_78, 36.465_83, 95.254_61, 241.822_4, 611.241_4, 1_544.016, 3_900.87, 9_872.157,
    25_263.16, 69_693.39, 427_919.1,
];

/// The most sections a chain has.
const MOST: usize = 11;

/// The two chains, side by side: the first two of each four.
#[derive(Clone, Copy, Debug)]
struct Chains {
    a: [Four; MOST],
    x1: [Four; MOST],
    y1: [Four; MOST],
    n: usize,
}

impl Chains {
    fn new(i: &[f32], q: &[f32], rate: f32) -> Self {
        let of = |p: f32| {
            let k = std::f32::consts::PI * p / rate;
            (1.0 - k) / (1.0 + k)
        };
        let mut a = [Four::all(0.0); MOST];
        for ((a, i), q) in a.iter_mut().zip(i).zip(q) {
            *a = Four::of([of(*i), of(*q), 0.0, 0.0]);
        }
        // At rest on the offset (see `Shifter::shift`).
        Chains {
            a,
            x1: [Four::all(OFFSET); MOST],
            y1: [Four::all(OFFSET); MOST],
            n: i.len(),
        }
    }

    #[inline(always)]
    fn run(&mut self, x: f32) -> (f32, f32) {
        let mut x = Four::all(x);
        for ((a, x1), y1) in (self.a.iter().zip(&mut self.x1).zip(&mut self.y1)).take(self.n) {
            // What does not wait for the section before, first.
            let y = (*x1 + *a * *y1) - *a * x;
            (*x1, *y1) = (x, y);
            x = y;
        }
        let [i, q, ..] = x.each();
        (i, q)
    }
}

/// The steady offset in the shifter's all-passes (see `Shifter::shift`).
const OFFSET: f32 = 1e-10;

#[derive(Clone, Copy, Debug)]
pub(super) struct Shifter {
    rate: f32,
    chains: Chains,
    carrier: Carrier,
    back: [f32; 2],
    lows: [High; 2],
    by_lows: f32,
}

impl Shifter {
    pub(super) fn new(rate: f32, quality: Quality) -> Self {
        let (a, b): (&[f32], &[f32]) = match quality {
            Quality::Eco => (&ECO_A, &ECO_B),
            Quality::Good => (&GOOD_A, &GOOD_B),
            Quality::Best => (&BEST_A, &BEST_B),
        };
        Shifter {
            rate,
            chains: Chains::new(a, b, rate),
            carrier: Carrier::default(),
            back: [0.0; 2],
            lows: [High::default(); 2],
            by_lows: share(30.0, rate),
        }
    }

    /// The sound, moved up and moved down by `hz`.
    #[inline]
    fn shift(&mut self, x: f32, turn: (f32, f32)) -> (f32, f32) {
        // Through the all-passes with a steady offset 200 dB down, which they
        // pass as it is and is taken off again: what they hold never dies
        // away towards the denormals, and nothing in them need be flushed.
        let (i, q) = self.chains.run(x + OFFSET);
        let (i, q) = (flush(i - OFFSET), flush(q - OFFSET));
        let (c, s) = self.carrier.next(turn);
        // The second chain is a quarter turn behind the first.
        (i * c + q * s, i * c - q * s)
    }

    // `E` says which machine this copy is for.
    #[allow(clippy::extra_unused_type_parameters)]
    #[inline(always)]
    pub(super) fn run<E: Eight>(
        &mut self,
        _mem: &mut [f32],
        k: &Knobs,
        l: &mut [f32],
        r: &mut [f32],
    ) {
        let hz = k[0].clamp(-0.45 * self.rate, 0.45 * self.rate);
        let out = (k[1].max(0.0) as usize).min(2);
        let feed = pc(k[2]).min(0.95);
        let (dry, wet) = mix_gains(pc(k[3]));
        let turn = Carrier::step(hz, self.rate);
        self.carrier.renew();
        self.carrier.phase = (self.carrier.phase
            + f64::from(hz) * l.len() as f64 / f64::from(self.rate))
        .rem_euclid(1.0);
        for (l, r) in l.iter_mut().zip(r.iter_mut()) {
            let x = 0.5 * (*l + *r);
            // Fed back from whichever side it is heard on: up goes on going up.
            let back = match out {
                1 => self.back[1],
                _ => self.back[0],
            };
            // Under 30 Hz the pair is not a quarter turn apart, and what is fed
            // back there could grow: it is not fed back, and the loop has rails.
            let back = self.lows[0].run(back, self.by_lows);
            let back = self.lows[1].run(back, self.by_lows);
            let (up, down) = self.shift(x + rail(feed * back), turn);
            self.back = [flush(up), flush(down)];
            let (wl, wr) = match out {
                0 => (up, up),
                1 => (down, down),
                _ => (up, down),
            };
            *l = dry * *l + wet * wl;
            *r = dry * *r + wet * wr;
        }
    }

    pub(super) fn tail(k: &Knobs) -> f32 {
        // The all-passes ring for a fifth of a second at the bottom, where
        // their poles are; each time round the loop takes ten milliseconds.
        let feed = pc(k[2]).clamp(1e-3, 0.95);
        0.2 + 0.01 * (1e-3f32).ln() / feed.ln()
    }
}
