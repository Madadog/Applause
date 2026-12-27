//! **One wave going round one string**: a delay as long as the string's
//! period, with everything it loses on the way gathered in one place.
//!
//! This is Smith's digital waveguide with both directions on one line. What is
//! stored is velocity, going towards the bridge on one half and away from it
//! on the other; a fixed end turns it over, and since there are two ends the
//! turning over is left out:
//!
//! ```text
//!   written here                                           read here
//!   0 ........ near tap ........ bridge ........ far tap ........ delay
//!    \____ from nut to bridge ____/ \____ from bridge to nut ____/
//! ```
//!
//! (The newest sample is at 0 and everything moves to the right.) The middle
//! of the delay is the bridge, so that a point near either end of the string is
//! inside it, with a *tap* on either side. At a point `x` of the way along from
//! the bridge the string moves at what is in one tap less what is in the other,
//! and something that pushes it there adds to one and takes from the other: see
//! [`Port`]. The losses, the stiffness and the fraction of the tuning are where
//! it is read, which is the nut. See [`fit`](super::fit) for those.
//!
//! Because nothing that happens at the bridge comes back for most of a period,
//! a string nobody is touching is worked out many samples at a time.

use super::fit::{Fit, MANY, SECTIONS};
use super::touch::{Held, Hiss};

/// The most samples worked out at once.
pub const CHUNK: usize = 64;
/// How many samples the reading looks at around each one: Lagrange of the
/// fifth order, flat to within a tenth of a decibel up to a third of the rate.
const POINTS: usize = 6;

/// Weights for reading between samples, `whole + at` samples ago.
#[derive(Clone, Copy, Default)]
struct Between {
    whole: usize,
    w: [f32; POINTS],
}

impl Between {
    fn new(delay: f64) -> Self {
        let delay = delay.max(3.0);
        let whole = delay.floor();
        let m = (delay - whole) as f32;
        // Nodes at -2, -1, 0, 1, 2 and 3 from the whole sample.
        let (a, b, c, d, e, f) = (m + 2.0, m + 1.0, m, m - 1.0, m - 2.0, m - 3.0);
        let w = [
            -b * c * d * e * f / 120.0,
            a * c * d * e * f / 24.0,
            -a * b * d * e * f / 12.0,
            a * b * c * e * f / 12.0,
            -a * b * c * d * f / 24.0,
            a * b * c * d * e / 120.0,
        ];
        Between {
            whole: whole as usize,
            w,
        }
    }
}

/// Somewhere along the string that something touches it.
#[derive(Clone, Copy, Default, Debug)]
pub struct Port {
    near: usize,
    far: usize,
    /// Of the next sample, in either tap.
    near_part: f32,
    far_part: f32,
    /// How much of a push comes straight back: half the squares of the
    /// weights, which is what makes this neither give nor take energy.
    pub give: f32,
}

impl Port {
    /// Whether it is further from the bridge.
    pub fn beyond(&self, other: &Port) -> bool {
        self.far > other.far
    }

    fn places(&self) -> [usize; 4] {
        [self.near, self.near + 1, self.far, self.far + 1]
    }

    /// How many samples it takes what was `ago` samples from the nut to come to
    /// the first of the places after that where this looks.
    pub fn after(&self, ago: usize) -> usize {
        let after = self.places().into_iter().filter(|p| *p > ago);
        after.map(|p| p - ago).min().unwrap_or(usize::MAX)
    }

    /// The same from wherever `first` looks: the least of them.
    pub fn after_all_of(&self, first: &Port) -> usize {
        let from = first.places().into_iter();
        from.map(|ago| self.after(ago)).min().unwrap_or(usize::MAX)
    }
}

/// A string changing its length all at once: what it was, until it has gone.
#[derive(Clone, Copy, Default)]
struct Leaving {
    read: Between,
    bridge: usize,
    left: u32,
    over: u32,
}

/// What is still to come off the nut of a string that was let go: the part of
/// the wave that the filters would have had in them.
#[derive(Clone, Copy, Default)]
struct Coming {
    held: Held,
    /// How far from the bridge it is on its way round, in samples.
    at: f32,
    left: u32,
}

/// A finger resting on a node.
#[derive(Clone, Copy, Default)]
struct Finger {
    /// 0 to 1: how much of what moves there it takes each time round.
    depth: f32,
    at: f64,
    short: Between,
    long: Between,
}

pub struct Wave {
    buf: Box<[f32]>,
    mask: usize,
    /// Where the next sample goes.
    now: usize,
    delay: f64,
    read: Between,
    /// Samples more of delay every sample, for `gliding` more of them.
    glide: f64,
    gliding: u32,
    pub bridge: usize,
    leaving: Leaving,
    finger: Finger,
    coming: Coming,

    g: f32,
    p: f32,
    m: f32,
    to: [f32; 3],
    step: [f32; 3],
    stepping: u32,
    lost: f32,

    c: f32,
    sections: usize,
    s: [f32; MANY],
    inside: f64,
}

impl Wave {
    /// With room for `longest` samples of delay.
    pub fn new(longest: usize) -> Self {
        let n = (longest + CHUNK + 16).next_power_of_two();
        Wave {
            buf: vec![0.0; n].into_boxed_slice(),
            mask: n - 1,
            now: 0,
            delay: 100.0,
            read: Between::new(100.0),
            glide: 0.0,
            gliding: 0,
            bridge: 48,
            leaving: Leaving::default(),
            finger: Finger::default(),
            coming: Coming::default(),
            g: 0.99,
            p: 0.1,
            m: 1.0,
            to: [0.99, 0.1, 1.0],
            step: [0.0; 3],
            stepping: 0,
            lost: 0.0,
            c: 0.0,
            sections: 0,
            s: [0.0; MANY],
            inside: 0.0,
        }
    }

    /// The longest delay there is room for.
    pub fn longest(&self) -> f64 {
        (self.buf.len() - CHUNK - 16) as f64
    }

    /// Silent, as `fit` says, and using no more memory than `longest` samples
    /// of delay need: a short string then stays in the processor's cache.
    pub fn begin(&mut self, fit: &Fit, longest: f64) {
        let need = (longest.max(fit.delay) as usize + CHUNK + 16).next_power_of_two();
        self.mask = need.min(self.buf.len()) - 1;
        self.buf[..=self.mask].fill(0.0);
        self.now = 0;
        self.leaving.left = 0;
        self.finger.depth = 0.0;
        self.coming.left = 0;
        self.lost = 0.0;
        self.s = [0.0; MANY];
        self.take(fit);
        self.to = [fit.g, fit.p, fit.m];
        [self.g, self.p, self.m] = self.to;
        self.stepping = 0;
    }

    fn room(&self) -> f64 {
        (self.mask + 1 - CHUNK - 16) as f64
    }

    /// Everything but the losses, at once.
    fn take(&mut self, fit: &Fit) {
        self.delay = fit.delay.min(self.room());
        self.read = Between::new(self.delay);
        self.gliding = 0;
        self.bridge = Self::middle(self.delay + fit.inside, self.delay);
        (self.c, self.sections, self.inside) = (fit.c, fit.sections, fit.inside);
    }

    /// Where the bridge goes: half of the way round, and short of where the
    /// reading begins.
    fn middle(period: f64, delay: f64) -> usize {
        ((0.5 * period) as usize).clamp(1, (delay as usize - 3).max(1))
    }

    /// The string has another length from now on, reached over `over` samples
    /// by one fading into the other, as when a finger comes down on it.
    pub fn jump(&mut self, fit: &Fit, over: u32) {
        self.leaving = Leaving {
            read: self.read,
            bridge: self.bridge,
            left: over.max(1),
            over: over.max(1),
        };
        self.take(fit);
        self.finger_at(self.finger.at, self.finger.depth);
        self.lose(fit, over);
    }

    /// Become `fit` over `over` samples without changing length all at once:
    /// for what makes a string ring longer or shorter at the same pitch.
    pub fn settle(&mut self, fit: &Fit, over: u32) {
        let period = fit.delay + fit.inside;
        (self.c, self.sections, self.inside) = (fit.c, fit.sections, fit.inside);
        self.tune(period, over);
        self.lose(fit, over);
    }

    fn lose(&mut self, fit: &Fit, over: u32) {
        let over = over.max(1);
        self.to = [fit.g, fit.p, fit.m];
        let per = |to: f32, from: f32| (to - from) / over as f32;
        self.step = [per(fit.g, self.g), per(fit.p, self.p), per(fit.m, self.m)];
        self.stepping = over;
    }

    /// Glide to a period of `period` samples over `over` of them.
    pub fn tune(&mut self, period: f64, over: u32) {
        let least = (self.bridge + 4) as f64;
        // A finger too far along for the room there is will be lifted.
        let most = (self.room() / (1.0 + self.finger.at)).max(least);
        let to = (period - self.inside).clamp(least, most);
        self.glide = (to - self.delay) / f64::from(over.max(1));
        self.gliding = over.max(1);
    }

    /// Whether the bridge has been left too far off the middle by gliding for
    /// the string to go on without a [`jump`](Self::jump).
    pub fn lopsided(&self) -> bool {
        let half = 0.5 * (self.delay + self.inside);
        let b = self.bridge as f64;
        b + 5.0 > self.delay || b > half * 1.25 + 1.0 || b < half * 0.75 - 1.0
    }

    pub fn period(&self) -> f64 {
        self.delay + self.inside
    }

    /// Be held aside and let go, all at once: the whole wave is there from the
    /// first sample, the same in both directions, so that the string is still
    /// at rest everywhere and begins to move where it was held. `keep` is how
    /// much is left of what was ringing.
    pub fn let_go(&mut self, held: Held, keep: f32, noise: &mut Hiss) {
        if keep < 1.0 {
            self.leaving.left = 0;
            self.lost *= keep;
            self.s.iter_mut().for_each(|s| *s *= keep);
            self.buf[..=self.mask].iter_mut().for_each(|y| *y *= keep);
        }
        let (bridge, long) = (self.bridge, self.delay as usize);
        // Both ways from the bridge at once, for what is rough about it has to
        // be the same in both too.
        for away in 0..=bridge.max(long - bridge) {
            let y = held.wave(away as f32, noise);
            if away < bridge {
                let at = self.at(bridge - away);
                self.buf[at] += y;
            }
            if away > 0 && bridge + away <= long {
                let at = self.at(bridge + away);
                self.buf[at] += y;
            }
        }
        self.coming = Coming {
            held,
            at: (self.period() - bridge as f64) as f32,
            left: self.inside.ceil() as u32,
        };
    }

    /// Rest a finger `at` of the way along: everything that moves there is
    /// taken, and what has a node there is not. That is `1 - d sin²(nπx)` for
    /// partial `n`, the same each time round, with no change of pitch.
    pub fn finger_at(&mut self, at: f64, depth: f32) {
        let away = at * self.period();
        let fits = self.delay - away > 4.0 && self.delay + away < self.room();
        self.finger = Finger {
            depth: if fits { depth } else { 0.0 },
            at,
            short: Between::new(self.delay - away),
            long: Between::new(self.delay + away),
        };
    }

    pub fn fingered(&self) -> bool {
        self.finger.depth > 0.0
    }

    /// How many samples may be worked out at once.
    #[inline(always)]
    pub fn at_once(&self) -> usize {
        let mut near = self.read.whole;
        if self.gliding > 0 {
            near -= 1;
        }
        if self.leaving.left > 0 {
            near = near.min(self.leaving.read.whole);
        }
        if self.finger.depth > 0.0 {
            near = near.min(self.finger.short.whole);
        }
        let near = near.saturating_sub(2).max(1);
        let mut most = near.min(self.bridge).min(CHUNK);
        if self.leaving.left > 0 {
            most = most
                .min(self.leaving.bridge.max(1))
                .min(self.leaving.left as usize);
            // What leaves the new bridge must not be read by the old length
            // before it is there, however the blocks fall.
            let old = self.leaving.read.whole - 2;
            if self.bridge > old {
                most = most.min(self.bridge - old);
            }
            // Nor may what is heard at the old bridge, before the new one has
            // done its part to it.
            if self.leaving.bridge > self.bridge {
                most = most.min(self.leaving.bridge - self.bridge);
            }
        }
        for left in [self.gliding, self.stepping] {
            if left > 0 {
                most = most.min(left as usize);
            }
        }
        most
    }

    /// Copy what was written from `ago` samples ago onwards.
    #[inline(always)]
    fn copy(&self, ago: usize, out: &mut [f32]) {
        let from = self.now.wrapping_sub(ago) & self.mask;
        let first = (self.mask + 1 - from).min(out.len());
        let (a, b) = out.split_at_mut(first);
        a.copy_from_slice(&self.buf[from..from + first]);
        b.copy_from_slice(&self.buf[..b.len()]);
    }

    /// `K` of what was written from `ago` samples ago onwards, and what is there
    /// from the time before where that is not written yet. Always as many, for a
    /// processor is much quicker with a number of them that it need not count.
    #[inline(always)]
    fn stretch<const K: usize>(&self, ago: usize) -> [f32; K] {
        let from = self.now.wrapping_sub(ago) & self.mask;
        if let Some(x) = self.buf[from..=self.mask].first_chunk() {
            return *x;
        }
        let mut x = [0.0; K];
        self.copy(ago, &mut x);
        x
    }

    /// Put the first `k` of `x` where the sample of `ago` samples ago is, and
    /// after it.
    #[inline(always)]
    fn put<const K: usize>(&mut self, ago: usize, x: &[f32; K], k: usize) {
        let from = self.now.wrapping_sub(ago) & self.mask;
        if let Some(to) = self.buf[from..=self.mask].first_chunk_mut::<K>() {
            if k == K {
                *to = *x;
                return;
            }
            for (j, (to, x)) in to.iter_mut().zip(x).enumerate() {
                *to = if j < k { *x } else { *to };
            }
            return;
        }
        let first = (self.mask + 1 - from).min(k);
        let (a, b) = x[..k].split_at(first);
        self.buf[from..from + first].copy_from_slice(a);
        self.buf[..b.len()].copy_from_slice(b);
    }

    /// What arrives at the bridge over the next samples: what it pushes the
    /// bridge with. No more than [`at_once`](Self::at_once) of them are any use.
    #[inline(always)]
    pub fn arriving<const K: usize>(&self) -> [f32; K] {
        self.stretch(self.bridge)
    }

    /// While the string changes length, what is heard of it is partly what
    /// arrives at the end of the old one.
    #[inline(always)]
    pub fn fade(&self, out: &mut [f32]) {
        if self.leaving.left > 0 {
            let mut old = [0.0; CHUNK];
            let old = &mut old[..out.len()];
            self.copy(self.leaving.bridge, old);
            let (mut x, d) = self.fading();
            for (y, o) in out.iter_mut().zip(old) {
                *y += (*o - *y) * x;
                x -= d;
            }
        }
    }

    /// How much of the old length is left, and how much less each sample.
    fn fading(&self) -> (f32, f32) {
        let d = 1.0 / self.leaving.over as f32;
        (self.leaving.left as f32 * d, d)
    }

    /// What leaves the bridge again: the first `k` of `x`.
    #[inline(always)]
    pub fn leaving<const K: usize>(&mut self, x: &[f32; K], k: usize) {
        self.put(self.bridge, x, k);
    }

    /// Add to what leaves it, without having asked what arrives.
    #[inline]
    pub fn push(&mut self, x: &[f32]) {
        let from = self.now.wrapping_sub(self.bridge) & self.mask;
        let first = (self.mask + 1 - from).min(x.len());
        let (a, b) = x.split_at(first);
        for (y, x) in self.buf[from..from + first].iter_mut().zip(a) {
            *y += x;
        }
        for (y, x) in self.buf[..b.len()].iter_mut().zip(b) {
            *y += x;
        }
    }

    /// Take the wave round by `k` samples, no more than
    /// [`at_once`](Self::at_once), nor than `K`.
    #[inline]
    pub fn go<const K: usize>(&mut self, k: usize) {
        self.ahead::<K>(k);
        self.now = self.now.wrapping_add(k);
    }

    /// What will come off the nut over the next `k` samples, without going
    /// there. Nothing that is done to the string meanwhile comes to it, if `k`
    /// is no more than [`untouched`](Self::untouched) says.
    #[inline(always)]
    pub fn ahead<const K: usize>(&mut self, k: usize) {
        let mut y = self.read::<K>(k);
        self.filter(&mut y[..k]);
        self.written(&mut y, k);
    }

    /// What is read at the nut, before anything is lost of it: `k` samples, and
    /// after them anything at all.
    #[inline(always)]
    fn read<const K: usize>(&mut self, k: usize) -> [f32; K] {
        let mut y = match self.gliding > 0 {
            true => self.read_gliding(k),
            false => self.read_at(&self.read),
        };
        if self.finger.depth > 0.0 {
            let a: [f32; K] = self.read_at(&self.finger.short);
            let b: [f32; K] = self.read_at(&self.finger.long);
            let d = self.finger.depth;
            for ((y, a), b) in y.iter_mut().zip(a).zip(b) {
                *y += d * (0.25 * (a + b) - 0.5 * *y);
            }
        }
        if self.leaving.left > 0 {
            let old: [f32; K] = self.read_at(&self.leaving.read);
            let (mut x, d) = self.fading();
            for (y, o) in y[..k].iter_mut().zip(old) {
                *y += (o - *y) * x;
                x -= d;
            }
            self.leaving.left -= k as u32;
        }
        y
    }

    /// What is left of it goes on its way round again: the first `k` of `y`.
    #[inline(always)]
    fn written<const K: usize>(&mut self, y: &mut [f32; K], k: usize) {
        if self.coming.left > 0 {
            let c = &mut self.coming;
            for y in y[..k].iter_mut().take(c.left as usize) {
                // (A `Hiss` of 0 is silent.)
                *y += c.held.wave(c.at, &mut Hiss(0));
                c.at -= 1.0;
            }
            c.left = c.left.saturating_sub(k as u32);
        }
        self.put(0, y, k);
    }

    /// Take as many as four waves round by `k` samples each, as
    /// [`go`](Self::go) would one after another, and to the same bits: what
    /// each loses on the way has to wait for itself from one sample to the
    /// next, and several that wait side by side wait no longer than one.
    #[inline(always)]
    pub fn go_together<const K: usize>(waves: &mut [Wave], k: usize) {
        #[cfg(target_arch = "x86_64")]
        if let Some(sections) = alike(waves) {
            let mut y = [[0.0f32; K]; 4];
            for (w, y) in waves.iter_mut().zip(&mut y) {
                *y = w.read(k);
            }
            match sections {
                0 => lose::<K, 0>(waves, &mut y, k),
                1 => lose::<K, 1>(waves, &mut y, k),
                2 => lose::<K, 2>(waves, &mut y, k),
                4 => lose::<K, 4>(waves, &mut y, k),
                8 => lose::<K, 8>(waves, &mut y, k),
                _ => {
                    // A long chain is in pieces of its own.
                    lose::<K, 0>(waves, &mut y, k);
                    for (w, y) in waves.iter_mut().zip(&mut y) {
                        w.stiffen(&mut y[..k]);
                    }
                }
            }
            for (w, y) in waves.iter_mut().zip(&mut y) {
                w.written(y, k);
                w.now = w.now.wrapping_add(k);
            }
            return;
        }
        for w in waves {
            w.go::<K>(k);
        }
    }

    /// How many samples off the nut can be had before what touches it at `p`
    /// gets there. None while it changes length.
    #[inline]
    pub fn untouched(&self, p: &Port) -> usize {
        if self.leaving.left > 0 {
            return 0;
        }
        let mut read = self.read.whole;
        if self.finger.depth > 0.0 {
            read = read.min(self.finger.short.whole);
        }
        read.saturating_sub(p.far + 6).min(self.at_once())
    }

    /// One sample at the bridge: what arrives, and what is to leave.
    #[inline(always)]
    pub fn arrives(&self) -> f32 {
        self.buf[self.at(self.bridge)]
    }

    #[inline(always)]
    pub fn leaves(&mut self, x: f32) {
        let at = self.at(self.bridge);
        self.buf[at] = x;
    }

    /// To the next sample, once there is something off the nut for it.
    #[inline(always)]
    pub fn step(&mut self) {
        self.on(1);
    }

    /// As many as `k` of them on, or back.
    #[inline(always)]
    pub fn on(&mut self, k: usize) {
        self.now = self.now.wrapping_add(k);
    }

    #[inline(always)]
    pub fn back(&mut self, k: usize) {
        self.now = self.now.wrapping_sub(k);
    }

    /// As it is read by `r`, over the next `K` samples.
    #[inline(always)]
    fn read_at<const K: usize>(&self, r: &Between) -> [f32; K] {
        let from = self.now.wrapping_sub(r.whole + 3) & self.mask;
        let mut round = [0.0f32; CHUNK + POINTS];
        let s = match self.buf[from..=self.mask].get(..K + POINTS - 1) {
            Some(s) => s,
            None => {
                let s = &mut round[..K + POINTS - 1];
                self.copy(r.whole + 3, s);
                s
            }
        };
        let mut y = [0.0; K];
        let [a, b, c, d, e, f] = r.w;
        let [s0, s1, s2, s3, s4, s5] = std::array::from_fn(|n| &s[n..][..K]);
        for j in 0..K {
            y[j] = a * s5[j] + b * s4[j] + c * s3[j] + d * s2[j] + e * s1[j] + f * s0[j];
        }
        y
    }

    #[inline(always)]
    fn read_gliding<const K: usize>(&mut self, k: usize) -> [f32; K] {
        let far = self.glide * k as f64;
        let mut out;
        if k > 4 && far.abs() < 0.1 {
            // It hardly moves, as in a vibrato: from where it is to where it
            // will be, one fading into the other, need not be worked out anew
            // for every sample. What that is off by is (w d)^2 / 8 for a wave
            // of w radians a sample and a move of d: at most a thousandth at
            // 8 kHz, and less than that for what is lower or moves less.
            self.delay += far;
            let to = Between::new(self.delay);
            out = self.read_at(&self.read);
            let then: [f32; K] = self.read_at(&to);
            let per = 1.0 / k as f32;
            for (j, (y, to)) in out.iter_mut().zip(then).enumerate() {
                *y += (to - *y) * ((j + 1) as f32 * per);
            }
        } else {
            out = [0.0; K];
            for (j, y) in out[..k].iter_mut().enumerate() {
                self.delay += self.glide;
                let r = Between::new(self.delay);
                let at = self.now.wrapping_add(j).wrapping_sub(r.whole);
                *y = (0..POINTS)
                    .map(|n| r.w[n] * self.buf[at.wrapping_add(2).wrapping_sub(n) & self.mask])
                    .sum();
            }
        }
        self.gliding -= k as u32;
        self.read = Between::new(self.delay);
        if self.finger.depth > 0.0 {
            self.finger_at(self.finger.at, self.finger.depth);
        }
        out
    }

    #[inline(always)]
    fn filter(&mut self, y: &mut [f32]) {
        let mut lost = self.lost;
        if self.stepping > 0 {
            for y in y.iter_mut() {
                self.g += self.step[0];
                self.p += self.step[1];
                self.m += self.step[2];
                lost = self.g * (1.0 - self.p) * *y + self.p * lost;
                *y = self.g * (1.0 - self.m) * *y + self.m * lost;
            }
            self.stepping -= y.len() as u32;
            if self.stepping == 0 {
                [self.g, self.p, self.m] = self.to;
            }
        } else if self.m < 1.0 {
            // Some of it goes past the filter.
            let (g, p) = (self.g * (1.0 - self.p), self.p);
            let (by, m) = (self.g * (1.0 - self.m), self.m);
            for y in y.iter_mut() {
                lost = g * *y + p * lost;
                *y = by * *y + m * lost;
            }
        } else {
            let (g, p) = (self.g * (1.0 - self.p), self.p);
            for y in y.iter_mut() {
                lost = g * *y + p * lost;
                *y = lost;
            }
        }
        self.lost = lost;
        self.stiffen(y);
    }

    /// The highs run ahead, as on a stiff string.
    #[inline]
    fn stiffen(&mut self, y: &mut [f32]) {
        let c = self.c;
        // A whole stretch through one section and then the next: each waits for
        // itself, so the processor has several on the go.
        match self.sections {
            0 => {}
            1 => run::<1>(c, &mut self.s, y),
            2 => run::<2>(c, &mut self.s, y),
            3 | 4 => run::<4>(c, &mut self.s, y),
            5..=SECTIONS => run::<SECTIONS>(c, &mut self.s, y),
            9..=16 => run::<16>(c, &mut self.s, y),
            _ => run::<MANY>(c, &mut self.s, y),
        }
    }

    /// Touching the string `x` of the way along from the bridge.
    ///
    /// It has to be where the wave still comes by when a glide that has begun
    /// is over: what pushes at a string that has got shorter than that pushes
    /// at nothing, and is told that it does not move, and pushes harder.
    pub fn port(&self, x: f64) -> Port {
        let away = 0.5 * x * self.period();
        let b = self.bridge as f64;
        let near = (b - away).max(1.0);
        let shortest = self.delay + (self.glide * f64::from(self.gliding)).min(0.0);
        let far = (b + away).min(shortest - 5.0).max(b);
        let (n, f) = (near.floor(), far.floor());
        let (np, fp) = ((near - n) as f32, (far - f) as f32);
        let square = |p: f32| p * p + (1.0 - p) * (1.0 - p);
        Port {
            near: n as usize,
            far: f as usize,
            near_part: np,
            far_part: fp,
            give: 0.5 * (square(np) + square(fp)),
        }
    }

    /// How far from the bridge that is, in samples.
    pub fn from_bridge(&self, p: &Port) -> f32 {
        (p.far - self.bridge) as f32 + p.far_part
    }

    #[inline(always)]
    fn at(&self, ago: usize) -> usize {
        self.now.wrapping_sub(ago) & self.mask
    }

    /// How fast the string moves there before anything is done about it.
    #[inline(always)]
    pub fn feel(&self, p: &Port) -> f32 {
        // What is on its way to the bridge has not reached it: it is the
        // older, further along the delay than nothing and short of it.
        let a = self.buf[self.at(p.near)] * (1.0 - p.near_part)
            + self.buf[self.at(p.near + 1)] * p.near_part;
        let b = self.buf[self.at(p.far)] * (1.0 - p.far_part)
            + self.buf[self.at(p.far + 1)] * p.far_part;
        a - b
    }

    /// Push it there with `f`, in the velocity a push makes by itself.
    #[inline(always)]
    pub fn touch(&mut self, p: &Port, f: f32) {
        let i = [
            self.at(p.near),
            self.at(p.near + 1),
            self.at(p.far),
            self.at(p.far + 1),
        ];
        self.buf[i[0]] += f * (1.0 - p.near_part);
        self.buf[i[1]] += f * p.near_part;
        self.buf[i[2]] -= f * (1.0 - p.far_part);
        self.buf[i[3]] -= f * p.far_part;
    }

    /// How fast the string moves there over the next samples: what a pickup
    /// hears. No more at once than [`clear`](Self::clear) says. `near` is what is
    /// [on its way to the bridge](Self::nearer).
    #[inline(always)]
    pub fn hear<const K: usize>(&self, p: &Port, level: f32, near: &[f32; K]) -> [f32; K] {
        let (a, b): ([f32; K], [f32; K]) = (self.stretch(p.far), self.stretch(p.far + 1));
        let mut y = [0.0; K];
        for j in 0..K {
            let far = a[j] + (b[j] - a[j]) * p.far_part;
            y[j] = level * (near[j] - far);
        }
        y
    }

    /// What of it is on its way to the bridge.
    #[inline(always)]
    pub fn nearer<const K: usize>(&self, p: &Port) -> [f32; K] {
        let (a, b): ([f32; K], [f32; K]) = (self.stretch(p.near), self.stretch(p.near + 1));
        std::array::from_fn(|j| a[j] + (b[j] - a[j]) * p.near_part)
    }

    /// Whether what is heard there on its way to the bridge is as good as at it.
    #[inline]
    pub fn is_at_bridge(&self, p: &Port) -> bool {
        p.near + 1 >= self.bridge
    }

    /// How many samples can be heard at once at a port.
    pub fn clear(&self, p: &Port) -> usize {
        p.near.max(1)
    }

    /// The shape of the string at `x` of the way along, for a picture: how far
    /// it is from rest, in samples of velocity. Costs a walk along the delay.
    pub fn shape(&self, out: &mut [f32]) {
        let half = 0.5 * self.period();
        let steps = 64.0f64.min(half);
        let by = half / steps;
        // The slope is the sum of the two directions.
        let mut y = 0.0f32;
        let mut done = 0.0;
        let n = out.len() as f64;
        for (i, o) in out.iter_mut().enumerate() {
            let to = half * (i as f64 + 1.0) / (n + 1.0);
            while done + by <= to {
                done += by;
                let p = self.port(done / half);
                let (a, b) = (self.buf[self.at(p.near)], self.buf[self.at(p.far)]);
                y += (a + b) * by as f32;
            }
            *o = y;
        }
    }
}

/// How many sections each of a few waves has, if they are few and alike
/// enough to lose what they lose side by side: none of them on its way from
/// one loss to another, all with one kind of loss, and as many sections each.
#[cfg(target_arch = "x86_64")]
#[inline]
fn alike(waves: &[Wave]) -> Option<usize> {
    let sections = waves.first()?.sections;
    let plain = |w: &Wave| w.stepping == 0 && w.m >= 1.0 && w.sections == sections;
    let whole = matches!(sections, 0 | 1 | 2 | 4 | 8 | 16 | 32);
    ((2..=4).contains(&waves.len()) && whole && waves.iter().all(plain)).then_some(sections)
}

/// What [`Wave::filter`] does, to as many as four waves at once and a wave to
/// each lane: the loss, and `N` sections of allpass after it.
#[cfg(target_arch = "x86_64")]
#[inline(always)]
fn lose<const K: usize, const N: usize>(waves: &mut [Wave], y: &mut [[f32; K]; 4], k: usize) {
    use std::arch::x86_64::*;
    /// SAFETY, for every use of it: sums of values, and fours of numbers
    /// taken for four numbers, with nothing but SSE, which is part of x86-64.
    macro_rules! sse {
        ($e:expr) => {
            unsafe { $e }
        };
    }
    let four = |f: &dyn Fn(&Wave) -> f32| -> __m128 {
        let each: [f32; 4] = std::array::from_fn(|i| waves.get(i).map_or(0.0, f));
        sse!(std::mem::transmute::<[f32; 4], __m128>(each))
    };
    let g = four(&|w| w.g * (1.0 - w.p));
    let p = four(&|w| w.p);
    let c = four(&|w| w.c);
    let mut lost = four(&|w| w.lost);
    let mut t: [__m128; N] = std::array::from_fn(|j| four(&|w| w.s[j]));
    let [a, b, cc, d] = y;
    let all = a[..k].iter_mut().zip(&mut b[..k]).zip(&mut cc[..k]).zip(&mut d[..k]);
    for (((a, b), cc), d) in all {
        let x = sse!(std::mem::transmute::<[f32; 4], __m128>([*a, *b, *cc, *d]));
        lost = sse!(_mm_add_ps(_mm_mul_ps(g, x), _mm_mul_ps(p, lost)));
        let mut x = lost;
        for t in &mut t {
            let out = sse!(_mm_add_ps(_mm_mul_ps(c, x), *t));
            *t = sse!(_mm_sub_ps(x, _mm_mul_ps(c, out)));
            x = out;
        }
        [*a, *b, *cc, *d] = sse!(std::mem::transmute::<__m128, [f32; 4]>(x));
    }
    let lost = sse!(std::mem::transmute::<__m128, [f32; 4]>(lost));
    let t = t.map(|t| sse!(std::mem::transmute::<__m128, [f32; 4]>(t)));
    for (i, w) in waves.iter_mut().enumerate() {
        w.lost = lost[i];
        for (s, t) in w.s.iter_mut().zip(&t) {
            *s = t[i];
        }
    }
}

/// `N` sections of allpass one after another, a sample at a time.
#[inline]
fn run<const N: usize>(c: f32, s: &mut [f32; MANY], y: &mut [f32]) {
    #[cfg(target_arch = "x86_64")]
    match N {
        // Measured: thirty-two sections cost 33 ns a sample one after
        // another and 10 in eight pieces, sixteen 10 and 6, and eight or
        // fewer are as quick as they are.
        16 | 32 => return abreast::<N, 8, 2>(c, s, y),
        _ => {}
    }
    plain::<N>(c, s, y)
}

#[inline]
fn plain<const N: usize>(c: f32, s: &mut [f32; MANY], y: &mut [f32]) {
    let mut t = [0.0f32; N];
    t.copy_from_slice(&s[..N]);
    for y in y.iter_mut() {
        let mut x = *y;
        for s in &mut t {
            let out = c * x + *s;
            *s = x - c * out;
            x = out;
        }
        *y = x;
    }
    s[..N].copy_from_slice(&t);
}

/// The same, with the chain in `P` pieces that are each a sample behind the
/// one before, four of them to each of `R` registers, so that all are worked
/// out side by side.
///
/// A section has to wait for the one before it, and thirty-two of them one
/// after another are thirty-two waits for every sample: the processor has the
/// arithmetic done long before, and stands idle. A piece that works on the
/// sample the piece before it finished last time waits for nobody but itself.
/// Every section still does to every sample what it did, in the same order,
/// and not a bit of what comes out is different: a test holds it to that.
///
/// At either end of a stretch some pieces have no sample: those are worked
/// out with the others and what they make is thrown away.
#[cfg(target_arch = "x86_64")]
#[inline]
fn abreast<const N: usize, const P: usize, const R: usize>(
    c: f32,
    s: &mut [f32; MANY],
    y: &mut [f32],
) {
    use std::arch::x86_64::*;
    /// SAFETY, for every use of it: sums and shuffles of values, with no
    /// pointers but to arrays of four that are right here, and nothing but
    /// SSE, which is part of x86-64 itself.
    macro_rules! sse {
        ($e:expr) => {
            unsafe { $e }
        };
    }
    debug_assert!(P == 4 * R && N % P == 0);
    let each = N / P;
    let n = y.len();
    if n < P {
        // Too few for the pieces to get going: one section after another,
        // from where the pieces keep them.
        for y in y.iter_mut() {
            let mut x = *y;
            for p in 0..P {
                for j in 0..each {
                    let s = &mut s[4 * (j * R + p / 4) + p % 4];
                    let out = c * x + *s;
                    *s = x - c * out;
                    x = out;
                }
            }
            *y = x;
        }
        return;
    }
    // Section `j` of piece `4 r + k` is lane `k` of `[j][r]`, and is kept so
    // from one stretch to the next: where what a section holds is put away is
    // nobody's business but this.
    let mut t = [[sse!(_mm_setzero_ps()); R]; MANY];
    for (j, t) in t[..each].iter_mut().enumerate() {
        for (r, t) in t.iter_mut().enumerate() {
            let at = 4 * (j * R + r);
            // (By value: a load through a pointer is checked in a debug build.)
            let four = [s[at], s[at + 1], s[at + 2], s[at + 3]];
            *t = sse!(std::mem::transmute::<[f32; 4], __m128>(four));
        }
    }
    let t = &mut t[..each];
    let cs = sse!(_mm_set1_ps(c));
    // What each piece made of the sample it had last.
    let mut made = [sse!(_mm_setzero_ps()); R];
    for i in 0..n + P - 1 {
        // Every piece takes what the one before it made, and the first the
        // next sample.
        let mut carry = sse!(_mm_set_ss(if i < n { y[i] } else { 0.0 }));
        let mut x = made;
        for x in &mut x {
            let turned = sse!(_mm_shuffle_ps::<0b10_01_00_11>(*x, *x));
            *x = sse!(_mm_move_ss(turned, carry));
            carry = turned;
        }
        if i >= P - 1 && i < n {
            for t in t.iter_mut() {
                for (x, t) in x.iter_mut().zip(t.iter_mut()) {
                    let out = sse!(_mm_add_ps(_mm_mul_ps(cs, *x), *t));
                    *t = sse!(_mm_sub_ps(*x, _mm_mul_ps(cs, out)));
                    *x = out;
                }
            }
        } else {
            // Piece `p` has sample `i - p`, if there is one: if `p` is no
            // more than `i` and more than `i - n`.
            let (to, from) = (i as f32, i as f32 - n as f32);
            let has: [__m128; R] = std::array::from_fn(|r| {
                let p = 4.0 * r as f32;
                let p = sse!(_mm_set_ps(p + 3.0, p + 2.0, p + 1.0, p));
                sse!(_mm_and_ps(
                    _mm_cmple_ps(p, _mm_set1_ps(to)),
                    _mm_cmpgt_ps(p, _mm_set1_ps(from))
                ))
            });
            for t in t.iter_mut() {
                for ((x, t), has) in x.iter_mut().zip(t.iter_mut()).zip(&has) {
                    let out = sse!(_mm_add_ps(_mm_mul_ps(cs, *x), *t));
                    let to = sse!(_mm_sub_ps(*x, _mm_mul_ps(cs, out)));
                    *t = sse!(_mm_or_ps(_mm_and_ps(*has, to), _mm_andnot_ps(*has, *t)));
                    // Nothing that is not a sample goes on to the next piece
                    // as anything but nothing.
                    *x = sse!(_mm_and_ps(*has, out));
                }
            }
        }
        made = x;
        if i >= P - 1 {
            let last = made[R - 1];
            y[i - (P - 1)] = sse!(_mm_cvtss_f32(_mm_shuffle_ps::<0b11_11_11_11>(last, last)));
        }
    }
    for (j, t) in t.iter().enumerate() {
        for (r, t) in t.iter().enumerate() {
            let four = sse!(std::mem::transmute::<__m128, [f32; 4]>(*t));
            let at = 4 * (j * R + r);
            [s[at], s[at + 1], s[at + 2], s[at + 3]] = four;
        }
    }
}

#[cfg(test)]
mod abreast_tests {
    use super::*;

    fn noise(n: usize, seed: u32) -> Vec<f32> {
        let mut x = seed | 1;
        (0..n)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                (x >> 8) as f32 / (1u32 << 23) as f32 - 1.0
            })
            .collect()
    }

    /// However many pieces the chain is worked out in, and however the time is
    /// cut up, every bit is what one section after another makes.
    #[test]
    fn a_chain_in_pieces_is_the_chain_to_the_bit() {
        for long in [1, 3, 7, 8, 11, 12, 15, 16, 23, 24, 25, 31, 32, 33, 64] {
            let x = noise(4 * long, long as u32);
            let s0 = [0.0f32; MANY];
            macro_rules! same {
                ($n:literal) => {{
                    let (mut a, mut b) = (x.clone(), x.clone());
                    let (mut sa, mut sb) = (s0, s0);
                    for (a, b) in a.chunks_mut(long).zip(b.chunks_mut(long)) {
                        plain::<$n>(-0.71, &mut sa, a);
                        run::<$n>(-0.71, &mut sb, b);
                    }
                    let bits = |v: &[f32]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
                    assert_eq!(bits(&a), bits(&b), "{} sections, {long} at a time", $n);
                }};
            }
            same!(4);
            same!(8);
            same!(16);
            same!(32);
        }
    }

    /// A few waves taken round side by side are the same waves taken round
    /// one after another, to the bit: with no stiffness, a little, and a
    /// chain that is long enough to be in pieces of its own.
    #[test]
    fn waves_side_by_side_are_waves_one_after_another() {
        for sections in [0usize, 1, 2, 4, 8, 16, 32] {
            for count in 2..=4 {
                let make = || -> Vec<Wave> {
                    (0..count)
                        .map(|n| {
                            let fit = Fit {
                                g: 0.995 - 0.001 * n as f32,
                                p: 0.2 + 0.05 * n as f32,
                                m: 1.0,
                                c: if sections > 0 { -0.6 - 0.02 * n as f32 } else { 0.0 },
                                sections,
                                delay: 181.3 + 0.7 * n as f64,
                                inside: 3.0,
                            };
                            let mut w = Wave::new(400);
                            w.begin(&fit, 300.0);
                            w.push(&noise(64, 5 + n as u32));
                            w
                        })
                        .collect()
                };
                let (mut a, mut b) = (make(), make());
                assert_eq!(alike(&a), Some(sections));
                for round in 0..60 {
                    let k = [64, 1, 7, 32, 13][round % 5];
                    for w in &mut a {
                        w.go::<CHUNK>(k);
                    }
                    Wave::go_together::<CHUNK>(&mut b, k);
                    for (a, b) in a.iter().zip(&b) {
                        let (x, y): ([f32; 32], [f32; 32]) = (a.arriving(), b.arriving());
                        assert_eq!(x.map(f32::to_bits), y.map(f32::to_bits), "{sections} {count}");
                        assert_eq!(a.lost.to_bits(), b.lost.to_bits());
                        assert_eq!(a.s.map(f32::to_bits), b.s.map(f32::to_bits));
                    }
                }
            }
        }
    }

    /// `cargo test -p applause-dsp --lib abreast -- --ignored --nocapture`:
    /// each in turn, again and again, and the best of each, for whatever else
    /// the machine is doing comes and goes.
    #[test]
    #[ignore = "a measurement"]
    fn what_a_chain_costs_in_so_many_pieces() {
        type Chain = (&'static str, fn(&mut [f32; MANY], &mut [f32]));
        let all: &[Chain] = &[
            ("32 plain", |s, y| plain::<32>(-0.7, s, y)),
            ("32 in 4", |s, y| abreast::<32, 4, 1>(-0.7, s, y)),
            ("32 in 8", |s, y| abreast::<32, 8, 2>(-0.7, s, y)),
            ("32 in 16", |s, y| abreast::<32, 16, 4>(-0.7, s, y)),
            ("16 plain", |s, y| plain::<16>(-0.7, s, y)),
            ("16 in 4", |s, y| abreast::<16, 4, 1>(-0.7, s, y)),
            ("16 in 8", |s, y| abreast::<16, 8, 2>(-0.7, s, y)),
            ("8 plain", |s, y| plain::<8>(-0.7, s, y)),
            ("8 in 4", |s, y| abreast::<8, 4, 1>(-0.7, s, y)),
            ("8 in 8", |s, y| abreast::<8, 8, 2>(-0.7, s, y)),
            ("4 plain", |s, y| plain::<4>(-0.7, s, y)),
            ("4 in 4", |s, y| abreast::<4, 4, 1>(-0.7, s, y)),
            ("2 plain", |s, y| plain::<2>(-0.7, s, y)),
        ];
        for long in [64usize, 32, 16, 8] {
            let x = noise(long, 7);
            let mut best = vec![f64::MAX; all.len()];
            for _ in 0..40 {
                for ((_, f), best) in all.iter().zip(&mut best) {
                    let mut s = [0.0f32; MANY];
                    let mut y = x.clone();
                    let times = 16_000 / long;
                    let t = std::time::Instant::now();
                    for _ in 0..times {
                        f(&mut s, &mut y);
                        std::hint::black_box(&y);
                    }
                    *best = best.min(t.elapsed().as_nanos() as f64 / (times * long) as f64);
                }
            }
            let said: Vec<String> = all
                .iter()
                .zip(&best)
                .map(|((name, _), b)| format!("{name} {b:.2}"))
                .collect();
            println!("{long:3} at a time, ns a sample: {}", said.join(", "));
        }
    }
}
