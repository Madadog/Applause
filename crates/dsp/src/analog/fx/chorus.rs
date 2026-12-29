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

use super::bbd::{Bbds, Spec};
use super::over::RUN;
use super::parts::{blended, mix_gains, pc, share, sine, triangle, Ease, Phase, Take};
use super::{Knobs, Quality};
use crate::parts::wide::Eight;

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
    bbd: Bbds<2>,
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
            bbd: Bbds::new(JUNO, q, rate, [seed, seed ^ 0x5555], take),
            phase: Phase::default(),
            low: Ease { now: 1.66 },
            high: Ease { now: 5.35 },
            fresh: true,
            rate,
            glide: share(8.0, rate),
        }
    }

    // `E` says which machine this copy is for.
    #[allow(clippy::extra_unused_type_parameters)]
    #[inline(always)]
    pub(super) fn run<E: Eight>(
        &mut self,
        mem: &mut [f32],
        k: &Knobs,
        l: &mut [f32],
        r: &mut [f32],
    ) {
        let (hz, lo, hi, round) = JUNO_MODES[(k[0] as usize).min(2)];
        let mix = mix_gains(pc(k[1]));
        self.bbd.set_hiss(pc(k[2]));
        let ms = self.rate / 1000.0;
        if self.fresh {
            // Where the mode it starts in is, not a glide from somewhere else.
            (self.low.now, self.high.now, self.fresh) = (lo, hi, false);
        }
        for (l, r) in l.chunks_mut(RUN).zip(r.chunks_mut(RUN)) {
            let n = l.len();
            let (mut x, mut late) = ([0.0f32; RUN], [[0.0f32; RUN]; 2]);
            for (k, (l, r)) in l.iter().zip(r.iter()).enumerate() {
                let p = self.phase.step(hz, self.rate);
                let wave = if round { sine(p) } else { triangle(p) };
                let lo = self.low.to(lo, self.glide);
                let hi = self.high.to(hi, self.glide);
                let (mid, half) = (0.5 * (lo + hi), 0.5 * (hi - lo));
                x[k] = 0.5 * (*l + *r);
                late[0][k] = (mid + half * wave) * ms;
                late[1][k] = (mid - half * wave) * ms;
            }
            let [a, b] = self.bbd.run(mem, [&x; 2], &late, n, self.rate, None);
            blended(l, &a[..n], mix);
            blended(r, &b[..n], mix);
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
    bbd: Bbds<2>,
    phase: Phase,
    depth: Ease,
    rate: f32,
    glide: f32,
}

impl Dimension {
    pub(super) fn new(rate: f32, q: Quality, seed: u32, take: &mut Take) -> Self {
        Dimension {
            bbd: Bbds::new(DIMENSION, q, rate, [seed, seed ^ 0x3333], take),
            phase: Phase::default(),
            depth: Ease { now: 0.12 },
            rate,
            glide: share(4.0, rate),
        }
    }

    // `E` says which machine this copy is for.
    #[allow(clippy::extra_unused_type_parameters)]
    #[inline(always)]
    pub(super) fn run<E: Eight>(
        &mut self,
        mem: &mut [f32],
        k: &Knobs,
        l: &mut [f32],
        r: &mut [f32],
    ) {
        let (hz, depth) = DIMENSION_MODES[(k[0] as usize).min(3)];
        let mix = mix_gains(pc(k[1]));
        self.bbd.set_hiss(pc(k[2]));
        let ms = self.rate / 1000.0;
        for (l, r) in l.chunks_mut(RUN).zip(r.chunks_mut(RUN)) {
            let n = l.len();
            let (mut x, mut late) = ([[0.0f32; RUN]; 2], [[0.0f32; RUN]; 2]);
            for k in 0..n {
                let wave = triangle(self.phase.step(hz, self.rate));
                let d = self.depth.to(depth, self.glide);
                (x[0][k], x[1][k]) = (l[k], r[k]);
                late[0][k] = (DIMENSION_MIDDLE + d * wave) * ms;
                late[1][k] = (DIMENSION_MIDDLE - d * wave) * ms;
            }
            let [x, y] = &x;
            let [mut a, mut b] = self.bbd.run(mem, [x, y], &late, n, self.rate, None);
            for (a, b) in a.iter_mut().zip(&mut b) {
                (*a, *b) = (*a - CROSS * *b, *b - CROSS * *a);
            }
            blended(l, &a[..n], mix);
            blended(r, &b[..n], mix);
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
    bbd: Bbds<3>,
    slow: Phase,
    fast: Phase,
    rate: f32,
}

impl Ensemble {
    pub(super) fn new(rate: f32, q: Quality, seed: u32, take: &mut Take) -> Self {
        Ensemble {
            bbd: Bbds::new(
                ENSEMBLE,
                q,
                rate,
                [seed, seed ^ 0x1111, seed ^ 0x2222],
                take,
            ),
            slow: Phase::default(),
            fast: Phase::default(),
            rate,
        }
    }

    // `E` says which machine this copy is for.
    #[allow(clippy::extra_unused_type_parameters)]
    #[inline(always)]
    pub(super) fn run<E: Eight>(
        &mut self,
        mem: &mut [f32],
        k: &Knobs,
        l: &mut [f32],
        r: &mut [f32],
    ) {
        let (slow, fast) = (pc(k[0]) * ENSEMBLE_SLOW, pc(k[1]) * ENSEMBLE_FAST);
        let (slow_hz, fast_hz) = (k[2], k[3]);
        let mix = mix_gains(pc(k[4]));
        let width = pc(k[5]).min(1.0);
        self.bbd.set_hiss(pc(k[6]));
        let ms = self.rate / 1000.0;
        // Where the outer lines are heard from: hard to each side at full width.
        let (near, far) = (0.5 + 0.5 * width, 0.5 - 0.5 * width);
        for (l, r) in l.chunks_mut(RUN).zip(r.chunks_mut(RUN)) {
            let n = l.len();
            let mut x = [0.0f32; RUN];
            let (mut ps, mut pf) = ([0.0f32; RUN], [0.0f32; RUN]);
            for k in 0..n {
                ps[k] = self.slow.step(slow_hz, self.rate);
                pf[k] = self.fast.step(fast_hz, self.rate);
                x[k] = 0.5 * (l[k] + r[k]);
            }
            let mut late = [[0.0f32; RUN]; 3];
            for (i, late) in late.iter_mut().enumerate() {
                let third = i as f32 / 3.0;
                for ((late, ps), pf) in late.iter_mut().zip(&ps).zip(&pf) {
                    let d = ENSEMBLE_MIDDLE + slow * sine(ps + third) + fast * sine(pf + third);
                    *late = d * ms;
                }
            }
            let y = self.bbd.run(mem, [&x; 3], &late, n, self.rate, None);
            let mut wets = [[0.0f32; RUN]; 2];
            for k in 0..RUN {
                wets[0][k] = 0.6 * (near * y[0][k] + 0.7 * y[1][k] + far * y[2][k]);
                wets[1][k] = 0.6 * (far * y[0][k] + 0.7 * y[1][k] + near * y[2][k]);
            }
            blended(l, &wets[0][..n], mix);
            blended(r, &wets[1][..n], mix);
        }
    }
}
