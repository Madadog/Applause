//! **The bucket brigade**: a row of capacitors a clock passes a charge along,
//! which is how a chorus, a flanger or a delay of around 1980 was late.
//!
//! A BBD of `N` stages takes one sample a clock and gives it back `N / 2`
//! clocks later, so its delay is `N / (2 f_clock)` (the MN3009's datasheet:
//! 256 stages, 0.64 to 12.8 ms for clocks of 200 down to 10 kHz). To make it
//! longer the clock is slowed, and then what it samples folds round half the
//! clock: that is why a long BBD echo is darker (its filters are set for its
//! longest time) and grainier. Around it are a filter before, against that
//! folding, a filter after, to smooth its steps, and often a compander (NE570)
//! that squeezes what goes in and opens it out again after, so that the hiss of
//! the buckets is heard only under what is played, and rises and falls with
//! it: the *breathing*.
//!
//! Three ways to do it:
//!
//! * **Best** is the clocked model of Holters and Parker ("A combined model for
//!   a bucket brigade device and its input and output filters", DAFx 2018).
//!   Both filters are kept as continuous-time poles, each a complex number
//!   that turns and shrinks. The filter before is read at the very moment of
//!   each clock tick, however that falls between samples; the BBD's steps go
//!   into the filter after at the moment they happen, and it is read at each
//!   sample. So the clock really samples, folds what it should, holds its
//!   steps, and goes as fast or slow as asked, at any rate. How the poles are
//!   carried from one moment to the next (multiplying by a turn a tick, renewed
//!   exactly every few samples) is this file's own.
//! * **Good** is a delay line read between its samples by a cubic, the same two
//!   filters as pairs of poles at the sample rate, and a pole that follows
//!   the clock, for the darkening (but not the folding) of a slow clock: what
//!   a sample held for a clock loses.
//! * **Eco** reads in a straight line, has two poles a side, and does not
//!   follow the clock.
//!
//! All three have the hiss and the compander.

use super::four::{Four, Lows, Noises, Svfs};
use super::over::RUN;
use super::parts::{butterworth_q, flush, rail, share, Line, Noise, Take};
use super::Quality;
use std::f32::consts::TAU;

/// What a particular BBD and its circuit are.
#[derive(Clone, Copy, Debug)]
pub(super) struct Spec {
    pub(super) stages: usize,
    /// Corner of the filter before it, Hz, and its order (2, 3 or 4).
    pub(super) before: (f32, usize),
    /// And after it.
    pub(super) after: (f32, usize),
    /// The hiss of the buckets, as a part of full level (rms).
    pub(super) hiss: f32,
    pub(super) compander: bool,
    /// The longest it is asked to be, seconds: how much line Good and Eco need.
    pub(super) longest: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct C {
    re: f32,
    im: f32,
}

impl C {
    const ZERO: C = C { re: 0.0, im: 0.0 };
    /// Each part [`flush`]ed.
    #[inline]
    fn flushed(self) -> C {
        C {
            re: flush(self.re),
            im: flush(self.im),
        }
    }
    #[inline]
    fn mul(self, o: C) -> C {
        C {
            re: self.re * o.re - self.im * o.im,
            im: self.re * o.im + self.im * o.re,
        }
    }
    #[inline]
    fn scale(self, k: f32) -> C {
        C {
            re: self.re * k,
            im: self.im * k,
        }
    }
    #[inline]
    fn add(self, o: C) -> C {
        C {
            re: self.re + o.re,
            im: self.im + o.im,
        }
    }
    /// `e` to the power `self · t`.
    fn exp(self, t: f32) -> C {
        let m = (self.re * t).exp();
        let (s, c) = (self.im * t).sin_cos();
        C {
            re: m * c,
            im: m * s,
        }
    }
}

/// A Butterworth filter of `order` at `w` radians a sample, as sums of single
/// poles: the poles on and above the real line, and what each is multiplied
/// by (twice over for a pole with a twin below the line, which is never kept).
fn poles(w: f32, order: usize) -> ([C; 2], [C; 2], usize) {
    let n = order.clamp(1, 4);
    let mut all = [(0.0f64, 0.0f64); 4];
    for (k, pole) in all.iter_mut().enumerate().take(n) {
        let th = std::f64::consts::PI * (0.5 + (2 * k + 1) as f64 / (2 * n) as f64);
        *pole = (f64::from(w) * th.cos(), f64::from(w) * th.sin());
    }
    let (mut p, mut r, mut count) = ([C::ZERO; 2], [C::ZERO; 2], 0);
    // A pole on the real axis is given as exactly real: the sine of π is not
    // quite nothing, and the turns of a pole a hair off the axis keep parts
    // so small that two of them multiplied are denormals.
    let tiny = 1e-9 * f64::from(w).max(1.0);
    for (m, &(pr, pi)) in all.iter().enumerate().take(n) {
        if pi < -tiny {
            continue;
        }
        let real = pi.abs() <= tiny;
        let pi = if real { 0.0 } else { pi };
        // ω^n / Π (p_m − p_j)
        let (mut nr, mut ni) = (f64::from(w).powi(n as i32), 0.0);
        for (j, &(qr, qi)) in all.iter().enumerate().take(n) {
            if j != m {
                let (dr, di) = (pr - qr, pi - qi);
                let d = dr * dr + di * di;
                (nr, ni) = ((nr * dr + ni * di) / d, (ni * dr - nr * di) / d);
            }
        }
        let twice = if real { 1.0 } else { 2.0 };
        let ni = if real { 0.0 } else { ni };
        p[count] = C {
            re: pr as f32,
            im: pi as f32,
        };
        r[count] = C {
            re: (twice * nr) as f32,
            im: (twice * ni) as f32,
        };
        count += 1;
    }
    (p, r, count)
}

/// How often (in samples) Best works its turns out again exactly.
const RENEW: u32 = 8;

/// The NE570's two halves: the one before squares the level's root, the one
/// after squares it back. Each follows the mean of what it is given over about
/// 10 ms (its rectifier's capacitor, as the datasheet has it).
#[derive(Clone, Copy, Debug, Default)]
struct Companders {
    before: Lows,
    after: Lows,
    by: f32,
}

/// The level the two halves agree on.
const MEET: f32 = 0.3;
/// Under this the one before stops opening up: 35 dB at most.
const FLOOR: f32 = 1e-4;

impl Companders {
    #[inline(always)]
    fn squeeze(&mut self, x: Four) -> Four {
        let level = self.before.run(x.abs(), Four::all(self.by));
        x * (Four::all(MEET) / level.most(FLOOR)).sqrt()
    }

    #[inline(always)]
    fn open(&mut self, y: Four) -> Four {
        let level = self.after.run(y.abs(), Four::all(self.by));
        (y * (level / Four::all(MEET)).least(30.0)).rail()
    }
}

/// `N` BBDs alike, no more than four, each with its filters, its hiss and its
/// compander, and what it is given and how late it is its own. What they do alike
/// they do side by side.
#[derive(Clone, Copy, Debug)]
pub(super) struct Bbds<const N: usize> {
    spec: Spec,
    quality: Quality,
    hiss: f32,
    comp: Companders,
    /// What came out of the buckets last, for what is fed back.
    fed: Four,
    each: [Clocked; N],
    // Good and Eco
    noise: Noises,
    lines: [Line; N],
    before: [Svfs; 2],
    after: [Svfs; 2],
    odd_before: Lows,
    odd_after: Lows,
    pairs_before: usize,
    pairs_after: usize,
    by_before: f32,
    by_after: f32,
    clock: Lows,
    clock_by: Four,
    clock_hz: Four,
}

impl<const N: usize> Bbds<N> {
    pub(super) fn new(
        spec: Spec,
        quality: Quality,
        rate: f32,
        seeds: [u32; N],
        take: &mut Take,
    ) -> Self {
        let mut lines = [Line::default(); N];
        let each = seeds.map(|seed| Clocked::new(spec, rate, seed));
        let mut b = Bbds {
            spec,
            quality,
            hiss: spec.hiss,
            comp: Companders {
                by: share(16.0, rate),
                ..Default::default()
            },
            fed: Four::default(),
            each,
            noise: Noises::new(std::array::from_fn(|k| {
                Noise::new(seeds.get(k).copied().unwrap_or(0))
            })),
            lines,
            before: [Svfs::default(); 2],
            after: [Svfs::default(); 2],
            odd_before: Lows::default(),
            odd_after: Lows::default(),
            pairs_before: 0,
            pairs_after: 0,
            by_before: share(spec.before.0, rate),
            by_after: share(spec.after.0, rate),
            clock: Lows::default(),
            clock_by: Four::all(1.0),
            clock_hz: Four::default(),
        };
        match quality {
            Quality::Best => {
                for each in &mut b.each {
                    each.len = spec.stages / 2;
                    each.fifo = take.span(each.len);
                }
            }
            _ => {
                for line in &mut lines {
                    *line = take.line((spec.longest * rate) as usize + 8);
                }
                b.lines = lines;
            }
        }
        // Eco keeps one pair a side whatever the circuit had.
        let pairs = |order: usize| match quality {
            Quality::Eco => 1,
            _ => (order / 2).max(1),
        };
        (b.pairs_before, b.pairs_after) = (pairs(spec.before.1), pairs(spec.after.1));
        // Eco's one pair is a Butterworth pair of its own: a pair taken from a
        // higher order would ring.
        let pair_q = |order: usize, i| match quality {
            Quality::Eco => std::f32::consts::FRAC_1_SQRT_2,
            _ => butterworth_q(order.max(2), i),
        };
        for (i, f) in b.before.iter_mut().enumerate().take(b.pairs_before) {
            f.set(spec.before.0, pair_q(spec.before.1, i), rate);
        }
        for (i, f) in b.after.iter_mut().enumerate().take(b.pairs_after) {
            f.set(spec.after.0, pair_q(spec.after.1, i), rate);
        }
        b
    }

    /// How loud the hiss is, against what the circuit has (1).
    pub(super) fn set_hiss(&mut self, much: f32) {
        self.hiss = self.spec.hiss * much;
    }

    /// `n` samples of `x` through each, `late` samples late (at least 2).
    ///
    /// With `feed` of what comes out of the buckets put back into them inside the
    /// compander, held under full level by [`cubic_soft`]. Around the compander, a
    /// loop would go on singing once played: the compander's detectors lag, and as
    /// the loop dies away the one after opens it more than the one before closed it.
    /// Inside, what dies away dies twice as fast in decibels once opened out, so a
    /// loop of echoes wants the root of what each should be of the last.
    ///
    /// [`cubic_soft`]: super::parts::cubic_soft
    #[inline(always)]
    pub(super) fn run(
        &mut self,
        mem: &mut [f32],
        x: [&[f32; RUN]; N],
        late: &[[f32; RUN]; N],
        n: usize,
        rate: f32,
        feed: Option<f32>,
    ) -> [[f32; RUN]; N] {
        if self.quality == Quality::Best {
            return self.clocked(mem, x, late, n, feed);
        }
        // Everything that comes out of the buckets for as long as the shortest of
        // them is went into them before any of it: so much of it can be read, and
        // what follows the buckets done, before what is in front of them.
        let nearest = late
            .iter()
            .flat_map(|l| &l[..n])
            .fold(f32::MAX, |a, b| if *b < a { *b } else { a });
        let long = (nearest.max(2.0) as usize - 1).min(RUN);
        let mut out = [[0.0f32; RUN]; N];
        for from in (0..n).step_by(long) {
            let to = (from + long).min(n);
            match self.quality {
                Quality::Good => self.sampled::<true>(mem, x, late, from..to, rate, feed, &mut out),
                _ => self.sampled::<false>(mem, x, late, from..to, rate, feed, &mut out),
            }
        }
        out
    }

    /// What goes into the filters before the buckets.
    #[inline(always)]
    fn enter(&mut self, mut v: Four, feed: Option<f32>) -> Four {
        if self.spec.compander {
            v = self.comp.squeeze(v);
        }
        if let Some(feed) = feed {
            // Held where, opened out again, it is about full level.
            let hold = if self.spec.compander { 0.7 } else { 1.0 };
            let back = (self.fed / Four::all(hold)).cubic_soft();
            v = v + Four::all(feed * hold) * back;
        }
        v
    }

    #[inline(always)]
    fn clocked(
        &mut self,
        mem: &mut [f32],
        x: [&[f32; RUN]; N],
        late: &[[f32; RUN]; N],
        n: usize,
        feed: Option<f32>,
    ) -> [[f32; RUN]; N] {
        let mut out = [[0.0f32; RUN]; N];
        for k in 0..n {
            let v = self.enter(lanes(|i| x[i][k], N), feed).each();
            let mut y = [0.0; 4];
            for (i, each) in self.each.iter_mut().enumerate() {
                y[i] = each.run(mem, v[i], late[i][k], self.hiss);
            }
            let mut y = Four::of(y);
            self.fed = y.flush();
            if self.spec.compander {
                y = self.comp.open(y);
            }
            for (out, y) in out.iter_mut().zip(y.each()) {
                out[k] = y;
            }
        }
        out
    }

    /// The samples of `part`, none of which comes out again within it.
    #[inline(always)]
    #[allow(clippy::too_many_arguments)]
    fn sampled<const GOOD: bool>(
        &mut self,
        mem: &mut [f32],
        x: [&[f32; RUN]; N],
        late: &[[f32; RUN]; N],
        part: std::ops::Range<usize>,
        rate: f32,
        feed: Option<f32>,
        out: &mut [[f32; RUN]; N],
    ) {
        let of = Four::all;
        let n = part.len();
        let most = self.lines[0].most();
        let (mut lates, mut read) = ([[0.0f32; RUN]; N], [[0.0f32; RUN]; N]);
        for i in 0..N {
            for (to, late) in lates[i].iter_mut().zip(&late[i][part.clone()]) {
                *to = late.clamp(2.0, most);
            }
            let line = self.lines[i].ahead(n);
            read[i] = match GOOD {
                true => line.cubics(mem, &lates[i], n),
                false => line.lins(mem, &lates[i], n),
            };
        }
        // After the buckets. What is fed back is what came out a sample ago.
        let mut fed = [self.fed; RUN + 1];
        for k in 0..n {
            let mut y = lanes(|i| read[i][k], N);
            for f in &mut self.after[..self.pairs_after] {
                y = f.low(y);
            }
            if GOOD && self.spec.after.1 % 2 == 1 {
                y = self.odd_after.run(y, of(self.by_after));
            }
            fed[k + 1] = y.flush();
            if self.spec.compander {
                y = self.comp.open(y);
            }
            for (out, y) in out.iter_mut().zip(y.each()) {
                out[part.start + k] = y;
            }
        }
        // Before them.
        let mut into = [[0.0f32; RUN]; N];
        for k in 0..n {
            self.fed = fed[k];
            let mut v = self.enter(lanes(|i| x[i][part.start + k], N), feed);
            for f in &mut self.before[..self.pairs_before] {
                v = f.low(v);
            }
            if GOOD {
                if self.spec.before.1 % 2 == 1 {
                    v = self.odd_before.run(v, of(self.by_before));
                }
                // A sample held for a clock loses highs as a one-pole at 0.41 of
                // the clock does, near enough up to half of it (3.9 dB down
                // there): darker as it slows. Moved only when the clock has.
                // One that is not there is as late as the first.
                let late = Four::of(std::array::from_fn(|i| lates[if i < N { i } else { 0 }][k]));
                let clock = of(self.spec.stages as f32 * rate) / (of(2.0) * late);
                if (of(0.02) * self.clock_hz).any_less((clock - self.clock_hz).abs()) {
                    let (clock, mut hz, mut by) =
                        (clock.each(), self.clock_hz.each(), self.clock_by.each());
                    for i in 0..4 {
                        if (clock[i] - hz[i]).abs() > 0.02 * hz[i] {
                            (hz[i], by[i]) = (clock[i], share(0.41 * clock[i], rate));
                        }
                    }
                    (self.clock_hz, self.clock_by) = (Four::of(hz), Four::of(by));
                }
                // One that goes too fast to be heard does nothing, and stays.
                let (at, top) = (of(0.41) * clock, of(0.45 * rate));
                let held = self.clock.y;
                let through = self.clock.run(v, self.clock_by);
                self.clock.y = through.or(held, at, top);
                v = through.or(v, at, top);
            }
            let v = (v + of(self.hiss) * self.noise.hiss()).rail();
            for (into, v) in into.iter_mut().zip(v.each()) {
                into[k] = v;
            }
        }
        self.fed = fed[n];
        for (line, into) in self.lines.iter_mut().zip(&into) {
            line.push_all(mem, &into[..n]);
        }
    }
}

/// Four numbers, of which there are `n`, and nothing for the rest.
#[inline(always)]
fn lanes(of: impl Fn(usize) -> f32, n: usize) -> Four {
    Four::of(std::array::from_fn(|k| if k < n { of(k) } else { 0.0 }))
}

/// The clocked model, and its filters: one BBD at Best.
#[derive(Clone, Copy, Debug)]
struct Clocked {
    stages: usize,
    noise: Noise,
    fifo: usize,
    len: usize,
    at: usize,
    p: [C; 2],
    r: [C; 2],
    np: usize,
    q: [C; 2],
    k: [C; 2],
    nq: usize,
    x: [C; 2],
    z: [C; 2],
    s: [C; 2],
    w: [C; 2],
    tick_in: [C; 2],
    tick_out: [C; 2],
    step_in: [C; 2],
    back_in: [C; 2],
    step_out: [C; 2],
    next: f32,
    gap: f32,
    held: f32,
    count: u32,
}

impl Clocked {
    /// Its buckets are still to be given it.
    fn new(spec: Spec, rate: f32, seed: u32) -> Self {
        let w = |hz: f32| TAU * hz.min(0.45 * rate) / rate;
        let (p, r, np) = poles(w(spec.before.0), spec.before.1);
        let (q, rq, nq) = poles(w(spec.after.0), spec.after.1);
        // What a step's response is made of: r / q for each pole.
        let mut k = [C::ZERO; 2];
        for i in 0..nq {
            let d = q[i].re * q[i].re + q[i].im * q[i].im;
            k[i] = C {
                re: (rq[i].re * q[i].re + rq[i].im * q[i].im) / d,
                im: (rq[i].im * q[i].re - rq[i].re * q[i].im) / d,
            };
        }
        let mut b = Clocked {
            stages: spec.stages,
            noise: Noise::new(seed),
            fifo: 0,
            len: 0,
            at: 0,
            p,
            r,
            np,
            q,
            k,
            nq,
            x: [C::ZERO; 2],
            z: [C::ZERO; 2],
            s: [C::ZERO; 2],
            w: [C::ZERO; 2],
            tick_in: [C::ZERO; 2],
            tick_out: [C::ZERO; 2],
            step_in: [C::ZERO; 2],
            back_in: [C::ZERO; 2],
            step_out: [C::ZERO; 2],
            next: 1.0,
            gap: 1.0,
            held: 0.0,
            count: 0,
        };
        for i in 0..np {
            b.step_in[i] = p[i].exp(1.0);
            b.back_in[i] = p[i].exp(-1.0);
        }
        for i in 0..nq {
            b.step_out[i] = q[i].exp(1.0);
        }
        b
    }

    fn renew(&mut self) {
        for i in 0..self.np {
            self.tick_in[i] = self.p[i].exp(self.gap);
            self.z[i] = self.p[i].exp(self.next);
        }
        for i in 0..self.nq {
            self.tick_out[i] = self.q[i].exp(-self.gap);
            self.w[i] = self.q[i].exp(1.0 - self.next);
        }
    }

    /// One sample.
    fn run(&mut self, mem: &mut [f32], x: f32, late: f32, hiss: f32) -> f32 {
        // Samples from one tick to the next, for a delay of `late`; held for
        // a few samples at a time, and the turns worked out again exactly then.
        if self.count == 0 {
            self.gap = (2.0 * late / self.stages as f32).max(0.02);
            self.next = self.next.min(self.gap);
            self.renew();
            self.count = RENEW;
        }
        self.count -= 1;
        for i in 0..self.nq {
            self.s[i] = self.s[i].mul(self.step_out[i]).flushed();
        }
        // Every tick between the last sample and this one.
        let buckets = &mut mem[self.fifo..self.fifo + self.len];
        while self.next <= 1.0 {
            let mut v = 0.0;
            for i in 0..self.np {
                v += self.x[i].mul(self.z[i]).re;
                self.z[i] = self.z[i].mul(self.tick_in[i]);
            }
            let out = buckets[self.at];
            buckets[self.at] = rail(v) + hiss * self.noise.hiss();
            self.at += 1;
            if self.at == self.len {
                self.at = 0;
            }
            // Two near-equal held charges leave a step so small that times a
            // small turn it is a denormal.
            let step = flush(out - self.held);
            self.held = out;
            for i in 0..self.nq {
                self.s[i] = self.s[i].add(self.w[i].scale(step)).flushed();
                self.w[i] = self.w[i].mul(self.tick_out[i]);
            }
            self.next += self.gap;
        }
        self.next -= 1.0;
        for i in 0..self.np {
            self.z[i] = self.z[i].mul(self.back_in[i]);
            self.x[i] = self.x[i]
                .mul(self.step_in[i])
                .add(self.r[i].scale(x))
                .flushed();
        }
        let mut y = self.held;
        for i in 0..self.nq {
            self.w[i] = self.w[i].mul(self.step_out[i]);
            y += self.k[i].mul(self.s[i]).re;
        }
        y
    }
}
