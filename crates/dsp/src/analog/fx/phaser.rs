//! **A phaser**: four or six all-pass stages, each a capacitor against a
//! resistance a slow wave moves, mixed half and half with what went in, so that
//! wherever the stages have turned the sound half round it cancels: two
//! notches for four stages, three for six, sweeping.
//!
//! What the resistance is decides how it sounds (Eichas, Möller and Zölzer,
//! "Physical modeling of the MXR Phase 90 guitar effect pedal", DAFx 2014,
//! for the first):
//!
//! * **JFET**, as in the small orange pedal: the channel of a field-effect
//!   transistor, whose conductance follows the voltage on its gate, so the sweep
//!   is even in hertz rather than in octaves (more time at the top) — and also
//!   the voltage across it, which is the signal: loud notes move the notches
//!   (`R = R₀ / (1 − v / 2V)`, the triode region of the JFET).
//! * **OTA**, as in the grey pedal of 1974: a transconductance amplifier whose
//!   current comes through an exponential converter, so the sweep is even in
//!   octaves, and whose input is a differential pair that saturates (a `tanh`)
//!   when it is pushed.
//!
//! **Colour** feeds the output back to the input, which deepens the notches
//! into peaks between them. For stereo there are two, a quarter of a turn
//! apart.
//!
//! Qualities: **Eco** works the stages out every 16 samples and has neither
//! bend; **Good** works them out every sample with both bends; **Best** does it
//! at twice the rate, where the bends fold back nothing that is heard.

use super::parts::{blend, flush, pc, triangle, Late, Over, Phase};
use super::{Knobs, Quality};
use std::f32::consts::PI;

/// The stages' corners at the bottom and top of the sweep, Hz, for each kind.
pub(super) const JFET_RANGE: (f32, f32) = (90.0, 2_600.0);
pub(super) const OTA_RANGE: (f32, f32) = (60.0, 5_000.0);
/// How far the stages are from one another (their capacitors are not equal).
const MISMATCH: [f32; 6] = [1.0, 1.04, 0.97, 1.02, 0.98, 1.03];
/// How much the signal across a JFET moves its resistance, and how hard an
/// OTA's input is.
const JFET_BEND: f32 = 0.25;
const OTA_DRIVE: f32 = 0.7;

#[derive(Clone, Copy, Debug, Default)]
struct Side {
    s: [f32; 6],
    back: f32,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Phaser {
    quality: Quality,
    rate: f32,
    sides: [Side; 2],
    over: Over,
    late: Late,
    phase: Phase,
    g: [f32; 2],
    count: u32,
}

impl Phaser {
    pub(super) fn new(rate: f32, quality: Quality) -> Self {
        Phaser {
            quality,
            rate,
            sides: [Side::default(); 2],
            over: Over::new(if quality == Quality::Best { 2 } else { 1 }),
            late: Late::default(),
            phase: Phase::default(),
            g: [0.0; 2],
            count: 0,
        }
    }

    /// The corner of the stages at `at` (0..1 along the sweep), Hz.
    pub(super) fn corner(ota: bool, at: f32) -> f32 {
        let at = at.clamp(0.0, 1.0);
        if ota {
            let (lo, hi) = OTA_RANGE;
            lo * (hi / lo).powf(at)
        } else {
            // The JFET's conductance is even in its gate voltage, which the
            // wave moves evenly; it starts to conduct gently at the bottom.
            let (lo, hi) = JFET_RANGE;
            lo + (hi - lo) * at * at
        }
    }

    pub(super) fn run(&mut self, k: &Knobs, l: &mut [f32], r: &mut [f32]) {
        let stages = if k[0] >= 0.5 { 6 } else { 4 };
        let ota = k[1] >= 0.5;
        let colour = if k[2] >= 0.5 {
            if stages == 4 {
                0.55
            } else {
                0.45
            }
        } else {
            0.0
        };
        let hz = k[3].clamp(0.01, 20.0);
        let depth = pc(k[4]).min(1.0);
        let manual = pc(k[5]).min(1.0);
        let mix = pc(k[6]);
        let times = self.over.times();
        let fine = self.rate * times as f32;
        let quality = self.quality;
        let every = if quality == Quality::Eco { 16 } else { 1 };
        for (l, r) in l.iter_mut().zip(r.iter_mut()) {
            let p = self.phase.step(hz, self.rate);
            if self.count == 0 {
                for (s, g) in self.g.iter_mut().enumerate() {
                    let wave = triangle(p + 0.25 * s as f32);
                    let at = manual + 0.5 * depth * wave;
                    let f = Self::corner(ota, at).min(0.4 * fine);
                    *g = (PI * f / fine).tan();
                }
                self.count = every;
            }
            self.count -= 1;
            let (g, sides) = (self.g, &mut self.sides);
            let wet = self.over.run([*l, *r], |x| {
                let mut y = [0.0; 2];
                for (s, side) in sides.iter_mut().enumerate() {
                    y[s] = side.run(x[s] + colour * side.back, g[s], stages, ota, quality);
                }
                y
            });
            let dry = self.late.run([*l, *r], self.over.late());
            *l = blend(dry[0], wet[0], mix);
            *r = blend(dry[1], wet[1], mix);
        }
        for side in &mut self.sides {
            for s in &mut side.s {
                if s.abs() < 1e-20 {
                    *s = 0.0;
                }
            }
        }
    }
}

impl Side {
    /// Through every stage: a one-pole all-pass, trapezoidal, whose `g` the
    /// bend moves.
    #[inline]
    fn run(&mut self, x: f32, g: f32, stages: usize, ota: bool, quality: Quality) -> f32 {
        let mut v = x;
        let bends = quality != Quality::Eco;
        for (s, m) in self.s[..stages].iter_mut().zip(MISMATCH) {
            let mut gi = g * m;
            let mut into = v - *s;
            if bends {
                if ota {
                    // The differential pair: what it passes on gives way.
                    let d = into * OTA_DRIVE;
                    into = d / (1.0 + d * d).sqrt() / OTA_DRIVE;
                } else {
                    // The voltage across the channel lowers its resistance.
                    gi *= (1.0 - JFET_BEND * v.clamp(-1.5, 1.5)).max(0.2);
                }
            }
            let a = gi / (1.0 + gi);
            let lp = a * into + *s;
            *s = flush(lp + a * into);
            v = 2.0 * lp - v;
        }
        self.back = flush(v);
        v
    }
}
