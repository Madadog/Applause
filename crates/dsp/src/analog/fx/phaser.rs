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

use super::four::Four;
use super::over::{Late, Over, FINE, RUN};
use super::parts::{blended, mix_gains, pc, triangle, Phase};
use super::sums::{exp, tan};
use super::{Knobs, Quality};
use crate::parts::wide::Eight;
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

/// What bends in a stage.
const NOTHING: usize = 0;
const JFET: usize = 1;
const OTA: usize = 2;

#[derive(Clone, Copy, Debug)]
pub(super) struct Phaser {
    quality: Quality,
    rate: f32,
    /// What each stage holds, the two sides in the first two of four, and what came out of the last.
    stages: [Four; 6],
    back: Four,
    over: [Over; 2],
    late: [Late; 2],
    phase: Phase,
    g: [f32; 2],
    count: u32,
}

impl Phaser {
    pub(super) fn new(rate: f32, quality: Quality) -> Self {
        Phaser {
            quality,
            rate,
            stages: [Four::default(); 6],
            back: Four::default(),
            over: [Over::new(if quality == Quality::Best { 2 } else { 1 }); 2],
            late: [Late::default(); 2],
            phase: Phase::default(),
            g: [0.0; 2],
            count: 0,
        }
    }

    /// The corner of the stages at `at` (0..1 along the sweep), Hz.
    #[inline(always)]
    pub(super) fn corner(ota: bool, at: f32) -> f32 {
        let at = at.clamp(0.0, 1.0);
        if ota {
            let (lo, _) = OTA_RANGE;
            // The top over the bottom, to the `at`: by its logarithm.
            const LN_RATIO: f64 = 4.422848629194137;
            lo * exp(f64::from(at) * LN_RATIO) as f32
        } else {
            // The JFET's conductance is even in its gate voltage, which the
            // wave moves evenly; it starts to conduct gently at the bottom.
            let (lo, hi) = JFET_RANGE;
            lo + (hi - lo) * at * at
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
        let mix = mix_gains(pc(k[6]));
        let (times, late) = (self.over[0].times(), self.over[0].late());
        let fine = self.rate * times as f32;
        let quality = self.quality;
        let every = if quality == Quality::Eco { 16 } else { 1 };
        let bend = match (quality, ota) {
            (Quality::Eco, _) => NOTHING,
            (_, false) => JFET,
            (_, true) => OTA,
        };
        for (l, r) in l.chunks_mut(RUN).zip(r.chunks_mut(RUN)) {
            let n = l.len();
            let mut at = [0.0f32; RUN];
            for at in &mut at[..n] {
                *at = self.phase.step(hz, self.rate);
            }
            let mut gs = [[0.0f32; RUN]; 2];
            for (s, gs) in gs.iter_mut().enumerate() {
                let sweep = |p: f32| {
                    let wave = triangle(p + 0.25 * s as f32);
                    let at = manual + 0.5 * depth * wave;
                    let f = Self::corner(ota, at).min(0.4 * fine);
                    tan(PI * f / fine)
                };
                if every == 1 {
                    for (g, p) in gs.iter_mut().zip(&at) {
                        *g = sweep(*p);
                    }
                } else {
                    // Only those that are asked for below.
                    let asked = (self.count as usize..n).step_by(every as usize);
                    for k in asked {
                        gs[k] = sweep(at[k]);
                    }
                }
            }
            let mut g = [Four::default(); RUN];
            for (k, g) in g[..n].iter_mut().enumerate() {
                if self.count == 0 {
                    self.g = [gs[0][k], gs[1][k]];
                    self.count = every;
                }
                self.count -= 1;
                *g = Four::of([self.g[0], self.g[1], 0.0, 0.0]);
            }
            let mut room = [[0.0; FINE]; 2];
            let [a, b] = &mut room;
            let a = self.over[0].up::<E>(l, a);
            let b = self.over[1].up::<E>(r, b);
            let (g, stages) = (&g[..n], &mut self.stages[..stages]);
            match bend {
                NOTHING => through::<NOTHING>(stages, &mut self.back, colour, g, a, b),
                JFET => through::<JFET>(stages, &mut self.back, colour, g, a, b),
                _ => through::<OTA>(stages, &mut self.back, colour, g, a, b),
            }
            let wet = [a, b];
            let each = [l, r].into_iter().zip(wet);
            for ((dry, wet), (over, wait)) in each.zip(self.over.iter_mut().zip(&mut self.late)) {
                let mut y = [0.0; RUN];
                over.down::<E>(wet, &mut y[..n]);
                wait.run(dry, late);
                blended(dry, &y[..n], mix);
            }
        }
    }
}

/// Both sides through every stage: a one-pole all-pass, trapezoidal, whose `g` the
/// bend moves. There is a `g` for as many samples as there are more of the sound.
#[inline(always)]
fn through<const BEND: usize>(
    stages: &mut [Four],
    back: &mut Four,
    colour: f32,
    gs: &[Four],
    a: &mut [f32],
    b: &mut [f32],
) {
    let of = Four::all;
    let one = of(1.0);
    let times = a.len() / gs.len();
    let mut each = [one; 6];
    for ((a, b), g) in a.chunks_mut(times).zip(b.chunks_mut(times)).zip(gs) {
        if BEND != JFET {
            // What a stage passes on moves with nothing but the wave.
            for (each, m) in each.iter_mut().zip(MISMATCH) {
                let g = *g * of(m);
                *each = g / (one + g);
            }
        }
        for (a, b) in a.iter_mut().zip(b) {
            let mut v = Four::of([*a, *b, 0.0, 0.0]) + of(colour) * *back;
            for ((s, m), each) in stages.iter_mut().zip(MISMATCH).zip(&each) {
                if BEND == NOTHING {
                    // The same sums as below, but so that the next stage waits for
                    // two of them and not for five.
                    let twice = *each + *each;
                    let out = (twice - one) * v + (of(2.0) - twice) * *s;
                    *s = ((out + v) - *s).flush();
                    v = out;
                    continue;
                }
                let mut into = v - *s;
                let mut a = *each;
                if BEND == OTA {
                    // The differential pair: what it passes on gives way.
                    let d = into * of(OTA_DRIVE);
                    into = d / ((one + d * d).sqrt() * of(OTA_DRIVE));
                } else if BEND == JFET {
                    // The voltage across the channel lowers its resistance.
                    let bent = one - of(JFET_BEND) * v.least(1.5).most(-1.5);
                    let g = *g * of(m) * bent.most(0.2);
                    a = g / (one + g);
                }
                let step = a * into;
                let lp = step + *s;
                *s = (lp + step).flush();
                v = (lp + lp) - v;
            }
            *back = v.flush();
            [*a, *b, ..] = v.each();
        }
    }
}
