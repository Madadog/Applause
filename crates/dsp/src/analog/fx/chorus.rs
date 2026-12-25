//! **Three bucket-brigade choruses**: the synthesiser's, the studio's and the
//! string machine's. Each is one or more [`Bbd`]s whose clocks a slow wave
//! moves, and what each is is in how many, how far, how fast and how they are
//! mixed.
//!
//! * [`Juno`]: two MN3009s (256 stages), one a side, their clocks moved by
//!   one triangle the right way up on one and upside down on the other. As
//!   measured on a Juno-60 and widely reported: chorus I 0.513 Hz and II 0.863
//!   Hz, both from 1.66 to 5.35 ms; both buttons at once a fast shallow
//!   wobble, 9.75 Hz between 3.3 and 3.7 ms. Its hiss is part of it.
//! * [`Dimension`]: two lines in anti-phase whose outputs are crossed into
//!   the other side upside down, as the four-button studio unit of 1979 does.
//!   It barely moves: the four buttons are more and more depth, the fourth a
//!   little faster as well, and what is heard is width more than wobble. The
//!   rates and depths are round numbers that sound right, not measurements.
//! * [`Ensemble`]: three lines, each moved by a slow wave (0.6 Hz) and a fast
//!   one (6 Hz), each a third of a turn from the last, as the string machines
//!   of the 1970s did: three players that never quite agree.

use super::bbd::{Bbd, Spec};
use super::parts::{blend, mix_gains, pc, share, sine, triangle, Ease, Phase, Take};
use super::{Knobs, Quality};

pub(super) const JUNO: Spec = Spec {
    stages: 256,
    before: (9_500.0, 3),
    after: (9_500.0, 3),
    hiss: 2.5e-4,
    compander: true,
    longest: 0.006,
};

/// Rate, shortest and longest delay (ms), and whether the wave is a sine.
pub(super) const JUNO_MODES: [(f32, f32, f32, bool); 3] = [
    (0.513, 1.66, 5.35, false),
    (0.863, 1.66, 5.35, false),
    (9.75, 3.3, 3.7, true),
];

#[derive(Clone, Copy, Debug)]
pub(super) struct Juno {
    bbd: [Bbd; 2],
    phase: Phase,
    low: Ease,
    high: Ease,
    fresh: bool,
    rate: f32,
    glide: f32,
}

impl Juno {
    pub(super) fn new(rate: f32, q: Quality, seed: u32, take: &mut Take) -> Self {
        Juno {
            bbd: [
                Bbd::new(JUNO, q, rate, seed, take),
                Bbd::new(JUNO, q, rate, seed ^ 0x5555, take),
            ],
            phase: Phase::default(),
            low: Ease { now: 1.66 },
            high: Ease { now: 5.35 },
            fresh: true,
            rate,
            glide: share(8.0, rate),
        }
    }

    pub(super) fn run(&mut self, mem: &mut [f32], k: &Knobs, l: &mut [f32], r: &mut [f32]) {
        let (hz, lo, hi, round) = JUNO_MODES[(k[0] as usize).min(2)];
        let (dry, wet) = mix_gains(pc(k[1]));
        for b in &mut self.bbd {
            b.set_hiss(pc(k[2]));
        }
        let ms = self.rate / 1000.0;
        if self.fresh {
            // Where the mode it starts in is, not a glide from somewhere else.
            (self.low.now, self.high.now, self.fresh) = (lo, hi, false);
        }
        for (l, r) in l.iter_mut().zip(r.iter_mut()) {
            let p = self.phase.step(hz, self.rate);
            let wave = if round { sine(p) } else { triangle(p) };
            let lo = self.low.to(lo, self.glide);
            let hi = self.high.to(hi, self.glide);
            let (mid, half) = (0.5 * (lo + hi), 0.5 * (hi - lo));
            let x = 0.5 * (*l + *r);
            let a = self.bbd[0].run(mem, x, (mid + half * wave) * ms, self.rate);
            let b = self.bbd[1].run(mem, x, (mid - half * wave) * ms, self.rate);
            *l = dry * *l + wet * a;
            *r = dry * *r + wet * b;
        }
    }
}

pub(super) const DIMENSION: Spec = Spec {
    stages: 1024,
    before: (11_000.0, 4),
    after: (11_000.0, 4),
    hiss: 6e-5,
    compander: true,
    longest: 0.008,
};

/// Rate (Hz) and how far either side of the middle (ms), for each button.
pub(super) const DIMENSION_MODES: [(f32, f32); 4] =
    [(0.25, 0.12), (0.25, 0.25), (0.25, 0.4), (0.5, 0.6)];
/// The middle of its delay, ms.
const DIMENSION_MIDDLE: f32 = 3.5;
/// How much of each line is crossed into the other side, upside down.
const CROSS: f32 = 0.5;

#[derive(Clone, Copy, Debug)]
pub(super) struct Dimension {
    bbd: [Bbd; 2],
    phase: Phase,
    depth: Ease,
    rate: f32,
    glide: f32,
}

impl Dimension {
    pub(super) fn new(rate: f32, q: Quality, seed: u32, take: &mut Take) -> Self {
        Dimension {
            bbd: [
                Bbd::new(DIMENSION, q, rate, seed, take),
                Bbd::new(DIMENSION, q, rate, seed ^ 0x3333, take),
            ],
            phase: Phase::default(),
            depth: Ease { now: 0.12 },
            rate,
            glide: share(4.0, rate),
        }
    }

    pub(super) fn run(&mut self, mem: &mut [f32], k: &Knobs, l: &mut [f32], r: &mut [f32]) {
        let (hz, depth) = DIMENSION_MODES[(k[0] as usize).min(3)];
        let mix = pc(k[1]);
        for b in &mut self.bbd {
            b.set_hiss(pc(k[2]));
        }
        let ms = self.rate / 1000.0;
        for (l, r) in l.iter_mut().zip(r.iter_mut()) {
            let wave = triangle(self.phase.step(hz, self.rate));
            let d = self.depth.to(depth, self.glide);
            let a = self.bbd[0].run(mem, *l, (DIMENSION_MIDDLE + d * wave) * ms, self.rate);
            let b = self.bbd[1].run(mem, *r, (DIMENSION_MIDDLE - d * wave) * ms, self.rate);
            let (wl, wr) = (a - CROSS * b, b - CROSS * a);
            *l = blend(*l, wl, mix);
            *r = blend(*r, wr, mix);
        }
    }
}

pub(super) const ENSEMBLE: Spec = Spec {
    stages: 512,
    before: (8_000.0, 3),
    after: (8_000.0, 3),
    hiss: 2e-4,
    compander: true,
    longest: 0.012,
};

/// The middle of each line's delay, ms, and the most the slow and the fast
/// wave move it either way at 100%.
pub(super) const ENSEMBLE_MIDDLE: f32 = 6.0;
pub(super) const ENSEMBLE_SLOW: f32 = 1.6;
pub(super) const ENSEMBLE_FAST: f32 = 0.16;

#[derive(Clone, Copy, Debug)]
pub(super) struct Ensemble {
    bbd: [Bbd; 3],
    slow: Phase,
    fast: Phase,
    rate: f32,
}

impl Ensemble {
    pub(super) fn new(rate: f32, q: Quality, seed: u32, take: &mut Take) -> Self {
        Ensemble {
            bbd: [
                Bbd::new(ENSEMBLE, q, rate, seed, take),
                Bbd::new(ENSEMBLE, q, rate, seed ^ 0x1111, take),
                Bbd::new(ENSEMBLE, q, rate, seed ^ 0x2222, take),
            ],
            slow: Phase::default(),
            fast: Phase::default(),
            rate,
        }
    }

    pub(super) fn run(&mut self, mem: &mut [f32], k: &Knobs, l: &mut [f32], r: &mut [f32]) {
        let (slow, fast) = (pc(k[0]) * ENSEMBLE_SLOW, pc(k[1]) * ENSEMBLE_FAST);
        let (slow_hz, fast_hz) = (k[2], k[3]);
        let mix = pc(k[4]);
        let width = pc(k[5]).min(1.0);
        for b in &mut self.bbd {
            b.set_hiss(pc(k[6]));
        }
        let ms = self.rate / 1000.0;
        // Where the outer lines are heard from: hard to each side at full width.
        let (near, far) = (0.5 + 0.5 * width, 0.5 - 0.5 * width);
        for (l, r) in l.iter_mut().zip(r.iter_mut()) {
            let ps = self.slow.step(slow_hz, self.rate);
            let pf = self.fast.step(fast_hz, self.rate);
            let x = 0.5 * (*l + *r);
            let mut y = [0.0f32; 3];
            for (i, (b, y)) in self.bbd.iter_mut().zip(&mut y).enumerate() {
                let third = i as f32 / 3.0;
                let d = ENSEMBLE_MIDDLE + slow * sine(ps + third) + fast * sine(pf + third);
                *y = b.run(mem, x, d * ms, self.rate);
            }
            let wl = 0.6 * (near * y[0] + 0.7 * y[1] + far * y[2]);
            let wr = 0.6 * (far * y[0] + 0.7 * y[1] + near * y[2]);
            *l = blend(*l, wl, mix);
            *r = blend(*r, wr, mix);
        }
    }
}
