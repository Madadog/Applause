//! **A bucket-brigade echo** of the compact pedals of around 1980: one
//! 4096-stage BBD (MN3005) clocked from about 100 kHz down to 6.8, for 20 to
//! 300 ms (the range such pedals give; the chip's datasheet only goes to 205 ms,
//! and past it the clock is slower than the chip was made for).
//!
//! What it is known for follows from that: the filters are set for the longest
//! time, so every echo is dark, and as the time grows the clock slows until
//! half of it is under what the filters let through, and the echoes fold and
//! grain ([`super::bbd`] at Best does it; Good only darkens). The longer each
//! charge waits in its bucket the more it leaks, so it is noisier as well. The
//! compander pumps the hiss with the echoes. What is fed back goes through the
//! buckets again, inside the compander ([`Bbd::run_fed`]: around it, whose
//! detectors lag, the echoes would go on for ever at 95%), and is held by a
//! soft curve, so that turned past one the echoes build into a steady,
//! saturated howl instead of a runaway.
//!
//! A slow wobble can move the clock (as the deluxe pedals' chorus did). For
//! two sides the echo is heard a little later on the right, as from a second
//! output further down the line.

use super::bbd::{Bbds, Spec};
use super::over::RUN;
use super::parts::{mix_gains, pc, share, sine, Ease, Line, Phase, Take};
use super::{Knobs, Quality};
use crate::parts::wide::Eight;

pub(super) const ECHO: Spec = Spec {
    stages: 4096,
    before: (4_000.0, 4),
    after: (4_000.0, 4),
    hiss: 3e-4,
    compander: true,
    longest: 0.32,
};

/// The most the right side is later, ms.
const SPREAD: f32 = 18.0;

#[derive(Clone, Copy, Debug)]
pub(super) struct Echo {
    bbd: Bbds<1>,
    right: Line,
    time: Ease,
    wobble: Phase,
    rate: f32,
    glide: f32,
}

impl Echo {
    pub(super) fn new(rate: f32, q: Quality, seed: u32, take: &mut Take) -> Self {
        Echo {
            bbd: Bbds::new(ECHO, q, rate, [seed], take),
            right: take.line((SPREAD * 0.001 * rate) as usize + 8),
            time: Ease { now: 0.0 },
            wobble: Phase::default(),
            rate,
            // The time knob moves the clock, which slides: a few tenths of a
            // second to get there, and the echoes bend in pitch on the way.
            glide: share(3.0, rate),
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
        let ms = k[0].clamp(20.0, 300.0);
        let feed = pc(k[1]).min(1.2);
        // Each echo `feed` of the last, once the compander has opened it out.
        let inside = feed.sqrt();
        let (dry, wet) = mix_gains(pc(k[2]));
        let depth = pc(k[3]).min(1.0) * 0.006;
        let spread = pc(k[4]).min(1.0) * SPREAD * 0.001 * self.rate;
        // Leakage: a charge held twice as long leaks more.
        self.bbd
            .set_hiss(pc(k[5]) * (0.5 + 0.5 * (ms / 100.0).sqrt()));
        if self.time.now == 0.0 {
            self.time.now = ms;
        }
        let per_ms = self.rate / 1000.0;
        for (l, r) in l.chunks_mut(RUN).zip(r.chunks_mut(RUN)) {
            let n = l.len();
            let (mut x, mut late) = ([0.0f32; RUN], [0.0f32; RUN]);
            for k in 0..n {
                let t = self.time.to(ms, self.glide);
                let wob = 1.0 + depth * sine(self.wobble.step(0.6, self.rate));
                x[k] = 0.5 * (l[k] + r[k]);
                late[k] = t * wob * per_ms;
            }
            let [y] = self.bbd.run(mem, [&x], &[late], n, self.rate, Some(inside));
            for ((l, r), y) in l.iter_mut().zip(r.iter_mut()).zip(y) {
                self.right.push(mem, y);
                let yr = if spread > 0.5 {
                    self.right.lin(mem, spread)
                } else {
                    y
                };
                *l = dry * *l + wet * y;
                *r = dry * *r + wet * yr;
            }
        }
    }

    pub(super) fn tail(k: &Knobs) -> f32 {
        let feed = pc(k[1]).min(1.2);
        if feed >= 0.999 {
            return f32::INFINITY;
        }
        let t = 0.001 * k[0].clamp(20.0, 300.0);
        t * (1.0 + (1e-3f32).ln() / feed.max(1e-3).ln()) + 0.001 * SPREAD
    }
}
