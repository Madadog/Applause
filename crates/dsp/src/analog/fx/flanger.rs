//! **A bucket-brigade flanger** of the late 1970s pedal kind: one short BBD
//! (512 stages here) swept by a slow triangle from a few hundred microseconds
//! to ten milliseconds, with what comes out fed back in, either way up, for the
//! jet. The sweep is even in pitch: the delay is multiplied, not added to, so
//! the comb's teeth move as fast at the top as at the bottom.
//!
//! Its hiss and its compander are the BBD's ([`super::bbd`]); what is fed back
//! goes round inside the compander ([`Bbd::run_fed`]), held under full level
//! by a curve that only makes a third harmonic until it is very loud, so it
//! can ring but not run away, and stops when nothing is played. A mono pedal;
//! for two sides there are two of it, a quarter of a turn apart.

use super::bbd::{Bbds, Spec};
use super::over::RUN;
use super::parts::{blended, mix_gains, pc, share, triangle, Ease, Phase, Take};
use super::sums::exp;
use super::{Knobs, Quality};
use crate::parts::wide::Eight;

pub(super) const FLANGER: Spec = Spec {
    stages: 512,
    before: (12_000.0, 3),
    after: (12_000.0, 3),
    hiss: 1.5e-4,
    compander: true,
    longest: 0.016,
};

/// The shortest and longest it sweeps to, ms.
pub(super) const SHORTEST: f32 = 0.35;
pub(super) const LONGEST: f32 = 15.0;

#[derive(Clone, Copy, Debug)]
pub(super) struct Flanger {
    bbd: Bbds<2>,
    phase: Phase,
    manual: Ease,
    rate: f32,
    glide: f32,
}

impl Flanger {
    pub(super) fn new(rate: f32, q: Quality, seed: u32, take: &mut Take) -> Self {
        Flanger {
            bbd: Bbds::new(FLANGER, q, rate, [seed, seed ^ 0x7777], take),
            phase: Phase::default(),
            manual: Ease { now: 0.0 },
            rate,
            glide: share(6.0, rate),
        }
    }

    /// The delay at the top of the sweep, ms, for these knobs.
    pub(super) fn sweep(k: &Knobs) -> (f32, f32) {
        let low = k[0].clamp(SHORTEST, LONGEST);
        let high = (low * (1.0 + 9.0 * pc(k[1]).min(1.0))).min(LONGEST);
        (low, high)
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
        let (low, high) = Self::sweep(k);
        let ratio = (high / low).ln();
        let hz = k[2];
        let feed = (k[3] * 0.01).clamp(-0.98, 0.98);
        let mix = mix_gains(pc(k[4]));
        self.bbd.set_hiss(pc(k[5]));
        if self.manual.now == 0.0 {
            self.manual.now = low;
        }
        let ms = self.rate / 1000.0;
        for (l, r) in l.chunks_mut(RUN).zip(r.chunks_mut(RUN)) {
            let n = l.len();
            let mut x = [[0.0f32; RUN]; 2];
            let (mut p, mut lows) = ([0.0f32; RUN], [0.0f32; RUN]);
            for k in 0..n {
                p[k] = self.phase.step(hz, self.rate);
                lows[k] = self.manual.to(low, self.glide);
                (x[0][k], x[1][k]) = (l[k], r[k]);
            }
            let mut late = [[0.0f32; RUN]; 2];
            for (s, late) in late.iter_mut().enumerate() {
                for ((late, p), low) in late.iter_mut().zip(&p).zip(&lows) {
                    let wave = 0.5 + 0.5 * triangle(p + 0.25 * s as f32);
                    *late = low * exp(f64::from(ratio * wave)) as f32 * ms;
                }
            }
            let [x, y] = &x;
            let [a, b] = self.bbd.run(mem, [x, y], &late, n, self.rate, Some(feed));
            blended(l, &a[..n], mix);
            blended(r, &b[..n], mix);
        }
    }

    pub(super) fn tail(k: &Knobs) -> f32 {
        let feed = (k[3] * 0.01).clamp(-0.98, 0.98).abs().max(1e-3);
        let (_, high) = Self::sweep(k);
        0.001 * high * (1.0 + (1e-3f32).ln() / feed.ln())
    }
}
