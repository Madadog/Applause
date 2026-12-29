//! **A spring reverb**: a long tank with two or three springs, a driver that
//! shakes one end and a pickup at the other.
//!
//! A wave on a coiled spring is dispersed. Under the spring's *transition
//! frequency*, near 4.5 kHz, the higher a wave is the slower it goes, so a
//! click comes out as a chirp that rises, again after every trip back and
//! forth, each time more smeared: the drip of a plucked note and the boing of
//! a snare. It is modelled as Välimäki, Parker and Abel do ("Parametric spring
//! reverberation effect", JAES 2010): a cascade of *stretched* all-pass
//! filters, `(a + z^-K) / (1 + a·z^-K)` with `K` the rate over twice the
//! transition frequency, whose delay is least at the bottom and most at the
//! transition, inside a loop that goes back and forth. The pickup hears each
//! trip: one, three, five times the length of the spring.
//!
//! The springs are worked side by side (one lane each, four at a time), each
//! with its own length, so their echoes never line up; their lengths wander a
//! little, as a spring in a moving amplifier does.
//!
//! * **Dwell** is how hard the driver is pushed: a valve and a transformer,
//!   which give way when pushed and make the springs splash (at two and four
//!   times the rate at Good and Best, so that what it makes does not fold).
//! * **Decay** is the time to fall 60 dB, from the short to the long tanks of
//!   the catalogues (1.2 to 4 s; "long" is 2.75 to 4).
//! * **Kick** shakes the tank, as a knock on the amplifier does: each time the
//!   knob is turned up a crash goes into every spring as hard as it was turned.
//!
//! Qualities differ in the dispersion: **Best** is 100 all-pass sections a
//! spring, so the lowest frequencies come 42 ms after those at the transition,
//! and a second, shorter chirp above the transition; **Good** is 60 (25 ms) and
//! the chirp above; **Eco** 30 (13 ms) and no chirp above.

use super::four::{Four, Svfs};
use super::over::{Over, FINE, RUN};
use super::parts::{flush, mix_gains, pc, share, Adaa, Drift, High, Line, Low, Noise, Take, Tanh};
use super::{Knobs, Quality};
use crate::parts::wide::Eight;

const LANES: usize = 4;
type Lanes = [f32; LANES];

/// Each spring's time there and back, seconds (at 1 kHz).
const TRIPS: Lanes = [0.056, 0.0634, 0.0711, 0.05];
/// The spring's transition frequency, Hz.
const TRANSITION: f32 = 4_500.0;
/// Each stretched section's coefficient.
const STRETCH: f32 = 0.62;
/// A steady offset in the springs, 200 dB down (see `run`).
const OFFSET: f32 = 1e-10;
/// The most samples that go through the sections together. Each section waits
/// for the one before it, so one sample leaves a processor idle most of the
/// time; the next few do not wait for it, being at other places in the rings.
/// Fewer than the shortest spring is long.
const TOGETHER: usize = 6;

#[derive(Clone, Copy, Debug)]
pub(super) struct Spring {
    rate: f32,
    /// Sections, and how far each is stretched.
    count: usize,
    k: usize,
    a: f32,
    /// The sections' memory: for each of the `k` places, every section's
    /// input and output in every lane.
    chain: usize,
    at: usize,
    /// The chirp above the transition, Good and Best.
    high_count: usize,
    high: [Lanes; 2 * 24],
    lines: [Line; LANES],
    longs: Lanes,
    back: Lanes,
    loop_low: [Low; LANES],
    by_loop: f32,
    dc: [High; LANES],
    by_dc: f32,
    /// Whether the springs hold their offset yet (see `run`).
    primed: bool,
    wander: [Drift; LANES],
    drive_in: High,
    by_drive: f32,
    adaa: Adaa,
    over: Over,
    tank_low: Svfs,
    tone: Svfs,
    noise: Noise,
    kicked: f32,
    crash: f32,
    thump: f32,
}

impl Spring {
    pub(super) fn new(rate: f32, quality: Quality, seed: u32, take: &mut Take) -> Self {
        let count = match quality {
            Quality::Eco => 30,
            Quality::Good => 60,
            Quality::Best => 100,
        };
        let k = ((rate / (2.0 * TRANSITION)).round() as usize).max(1);
        // Every section alike, as Välimäki, Parker and Abel have them: fewer
        // sections are less spread, not a different shape.
        let a = STRETCH;
        let chain = take.span(2 * count * k * LANES);
        // What the chain takes at 1 kHz: the loop is a trip long there.
        let theta = (std::f32::consts::TAU * 1_000.0 * k as f32 / rate).cos();
        let chain_late = count as f32 * k as f32 * (1.0 - a * a) / (1.0 + 2.0 * a * theta + a * a);
        let mut lines = [Line::default(); LANES];
        let mut longs = [0.0; LANES];
        for (i, line) in lines.iter_mut().enumerate() {
            longs[i] = (TRIPS[i] * rate - chain_late).max(TOGETHER as f32 + 2.0);
            *line = take.line(longs[i] as usize + 64);
        }
        let mut s = Spring {
            rate,
            count,
            k,
            a,
            chain,
            at: 0,
            high_count: match quality {
                Quality::Eco => 0,
                Quality::Good => 12,
                Quality::Best => 24,
            },
            high: [[0.0; LANES]; 48],
            lines,
            longs,
            back: [0.0; LANES],
            loop_low: [Low::default(); LANES],
            by_loop: share(5_000.0, rate),
            dc: [High::default(); LANES],
            by_dc: share(40.0, rate),
            primed: false,
            wander: [
                Drift::new(seed, 0.7, rate),
                Drift::new(seed ^ 0x11, 0.6, rate),
                Drift::new(seed ^ 0x22, 0.9, rate),
                Drift::new(seed ^ 0x33, 0.5, rate),
            ],
            drive_in: High::default(),
            by_drive: share(180.0, rate),
            adaa: Adaa::default(),
            over: Over::new(match quality {
                Quality::Eco => 1,
                Quality::Good => 2,
                Quality::Best => 4,
            }),
            tank_low: Svfs::default(),
            tone: Svfs::default(),
            noise: Noise::new(seed ^ 0x5EED),
            kicked: 0.0,
            crash: 0.0,
            thump: 0.0,
        };
        s.tank_low.set(5_500.0, 0.7, rate);
        s.tone.set(1_500.0, 0.6, rate);
        s
    }

    #[inline(always)]
    pub(super) fn run<E: Eight>(
        &mut self,
        mem: &mut [f32],
        k: &Knobs,
        l: &mut [f32],
        r: &mut [f32],
    ) {
        let springs = if k[0] >= 0.5 { 3 } else { 2 };
        let decay = k[1].clamp(0.5, 8.0);
        let dwell = pc(k[2]).min(1.0);
        let tone = 10f32.powf(k[3].clamp(-12.0, 12.0) / 20.0);
        let mix = pc(k[4]);
        let kick = pc(k[5]).min(1.0);
        if kick > self.kicked + 0.01 {
            self.crash += 2.5 * (kick - self.kicked);
            self.thump = 0.0;
        }
        self.kicked = kick;
        let (rate, kk, a) = (self.rate, self.k, self.a);
        if !self.primed {
            // As if the offset had always been there: everything that holds
            // it at rest, so that it starts no transient of its own.
            mem[self.chain..self.chain + 2 * self.count * LANES * kk].fill(OFFSET);
            self.high.fill([OFFSET; LANES]);
            for i in 0..LANES {
                self.lines[i].fill(mem, OFFSET);
                self.loop_low[i].y = OFFSET;
                self.dc[i].low = OFFSET;
            }
            self.primed = true;
        }
        let drive = 1.0 + 15.0 * dwell * dwell;
        // A trip loses what makes `decay` fall 60 dB.
        let mut keep = [0.0; LANES];
        for (i, keep) in keep.iter_mut().enumerate() {
            *keep = if i < springs {
                10f32.powf(-3.0 * TRIPS[i] / decay)
            } else {
                0.0
            };
        }
        let crash_fall = (-1.0 / (0.03 * rate)).exp();
        let thump_step = std::f32::consts::TAU * 55.0 / rate;
        let (dry, wet) = mix_gains(mix);
        let mut into = [0.0f32; RUN];
        let (mut from, mut ready) = (0, 0);
        while from < l.len() {
            let here = from % RUN;
            if here == 0 {
                ready = RUN.min(l.len() - from);
                let (l, r) = (&l[from..from + ready], &r[from..from + ready]);
                self.driver::<E>(l, r, drive, &mut into[..ready]);
            }
            // As many as are at places of their own in the sections' rings.
            let n = TOGETHER.min(kk - self.at).min(ready - here);
            let (l, r) = (&mut l[from..from + n], &mut r[from..from + n]);
            from += n;
            let mut v = [[0.0; LANES]; TOGETHER];
            // How long each spring is there and back.
            let mut longs = v;
            for (j, x) in into[here..here + n].iter().enumerate() {
                let mut x = *x;
                if self.crash > 1e-4 {
                    self.thump += thump_step;
                    x += self.crash * (0.6 * self.noise.next() + self.thump.sin());
                    self.crash *= crash_fall;
                }
                // Into every spring, with what came back from the far end.
                // With a little steady offset, far under hearing, that the
                // all-passes pass as it is: what they hold never dies away
                // towards the denormals, and nothing in the chain need be
                // flushed. The loop's blocker takes it out of what goes round,
                // and it is taken off what is heard.
                for i in 0..LANES {
                    v[j][i] = x + keep[i] * self.back[i] + OFFSET;
                }
                // What comes back is older than any of these.
                for i in 0..springs {
                    let d = self.longs[i] * (1.0 + 0.002 * self.wander[i].next());
                    let back = self.lines[i].lin_ahead(mem, j + 1, d);
                    let back = self.loop_low[i].run(back, self.by_loop);
                    self.back[i] = self.dc[i].run(back, self.by_dc);
                    longs[j][i] = d;
                }
            }
            // The dispersion: every section at the same place in its ring.
            let long = 2 * self.count * LANES;
            let rows = &mut mem[self.chain + self.at * long..][..n * long];
            match n {
                1 => disperse::<1>(rows, a, &mut v),
                2 => disperse::<2>(rows, a, &mut v),
                3 => disperse::<3>(rows, a, &mut v),
                4 => disperse::<4>(rows, a, &mut v),
                5 => disperse::<5>(rows, a, &mut v),
                _ => disperse::<TOGETHER>(rows, a, &mut v),
            }
            self.at += n;
            if self.at == kk {
                self.at = 0;
            }
            for (j, (l, r)) in l.iter_mut().zip(r.iter_mut()).enumerate() {
                // Above the transition: a chirp of its own, plain sections.
                let v = chirp(&mut self.high[..2 * self.high_count], Four::of(v[j]));
                let v = v.each();
                // Along the spring, to the pickup at the far end.
                let mut out = [0.0f32; LANES];
                for i in 0..springs {
                    self.lines[i].push(mem, v[i]);
                    out[i] = flush(self.lines[i].lin(mem, 0.5 * longs[j][i]) - OFFSET);
                }
                let (wl, wr) = match springs {
                    3 => (out[0] + 0.5 * out[2], out[1] + 0.5 * out[2]),
                    _ => (out[0], out[1]),
                };
                let both = self.tank_low.low(Four::of([wl, wr, 0.0, 0.0]));
                let [wl, wr, ..] = self.tone.shelf_high(both, tone).each();
                *l = dry * *l + wet * (0.8 * wl);
                *r = dry * *r + wet * (0.8 * wr);
            }
        }
    }

    /// What goes into the springs: no more than [`RUN`] of it.
    #[inline(always)]
    fn driver<E: Eight>(&mut self, l: &[f32], r: &[f32], drive: f32, out: &mut [f32]) {
        for ((x, l), r) in out.iter_mut().zip(l).zip(r) {
            *x = self.drive_in.run(0.5 * (l + r), self.by_drive) * drive;
        }
        let mut fine = [0.0; FINE];
        let x = self.over.up::<E>(out, &mut fine);
        self.adaa.run_all::<Tanh>(x);
        self.over.down::<E>(x, out);
        let root = drive.sqrt();
        out.iter_mut().for_each(|x| *x /= root);
    }

    pub(super) fn tail(k: &Knobs) -> f32 {
        k[1].clamp(0.5, 8.0) + 0.1
    }
}

/// One sample in every lane through the plain sections, each of which has what
/// went in and what came out.
#[inline(always)]
fn chirp(sections: &mut [Lanes], v: Four) -> Four {
    let a = Four::all(0.6);
    let mut v = v;
    for [xs, ys] in sections.as_chunks_mut::<2>().0 {
        let y = a * v + (Four::of(*xs) - a * Four::of(*ys));
        (*xs, *ys) = (v.each(), y.each());
        v = y;
    }
    v
}

/// `N` samples, one after another, through all the sections, whose rings have
/// a row for each of them in `rows`.
#[inline(always)]
fn disperse<const N: usize>(rows: &mut [f32], a: f32, v: &mut [Lanes; TOGETHER]) {
    let row = rows.len() / N / (2 * LANES);
    let mut rows = rows.as_chunks_mut::<{ 2 * LANES }>().0;
    let each: [&mut [[f32; 2 * LANES]]; N] = std::array::from_fn(|_| {
        let (first, rest) = std::mem::take(&mut rows).split_at_mut(row);
        rows = rest;
        first
    });
    let a = Four::all(a);
    let mut now: [Four; N] = std::array::from_fn(|j| Four::of(v[j]));
    #[allow(clippy::needless_range_loop)]
    for s in 0..row {
        for j in 0..N {
            let (xs, ys) = each[j][s].split_at_mut(LANES);
            let xs: &mut Lanes = xs.first_chunk_mut().unwrap();
            let ys: &mut Lanes = ys.first_chunk_mut().unwrap();
            // What does not wait for the section before, first.
            let y = a * now[j] + (Four::of(*xs) - a * Four::of(*ys));
            (*xs, *ys) = (now[j].each(), y.each());
            now[j] = y;
        }
    }
    for (v, now) in v.iter_mut().zip(now) {
        *v = now.each();
    }
}
