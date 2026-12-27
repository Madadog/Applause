//! **The strings nobody plays**, that ring along with those that are played:
//! the thirteen under a sitar's, the open ones of a guitar, every string of a
//! piano while the pedal is down.
//!
//! They hear what the others do to the bridge, answer, and do not hear one
//! another, so nothing here can feed on itself. What they add is a halo with
//! nothing in it above 9 kHz, so all of them are worked out at a rate of about
//! 24 kHz whatever the sound card's, one and a half milliseconds late: the time
//! sound takes to cross a piano. The low ones are waves going round as any
//! string; of the high ones, whose waves would be a few samples long, only the
//! handful of partials they have is kept, each a pointer that turns.

use super::fit::{Wants, HIGH};
use super::pointers::{self, Eight};
use super::touch::Wall;
use super::wave::{Port, Wave};
use crate::parts::wide::{self, on_path, Path};

/// Samples at the low rate worked out at a time.
const BLOCK: usize = 32;
/// A string higher than this is a few turning pointers.
pub const PARTIALS_FROM: f32 = 76.0;
const PARTIALS: usize = 5;
/// Where they stop, in hertz.
const TOP: f64 = 9_000.0;
/// Samples at the low rate either side that the filters between the rates
/// look at.
const REACH: usize = 8;
const QUIET: f32 = 1e-6;
/// The most that all of them together take up of what shakes the bridge: all
/// there is of it. What a string takes it gives back at once, before it has
/// rung at all, and takes the more the sooner it is to be over; eighty-eight
/// strings of a piano told to ring a twentieth of a second, the pedal down,
/// took eleven times what there was and gave it back as loud. No instrument as
/// it is made comes to an eighth of this.
const ALL: f32 = 1.0;

/// Room for a block and one more, in eights.
const ROOM: usize = (BLOCK + 1).next_multiple_of(8);

/// Each of `sum`, of which there are eights: so much of `x` from so far on as
/// each of `taps` says, one after another, for the first of them and of what
/// comes next for the next.
#[inline(always)]
fn along<E: wide::Eight>(taps: &[(f32, usize)], x: &[f32], sum: &mut [f32]) {
    for (k, sum) in sum.as_chunks_mut().0.iter_mut().enumerate() {
        let mut y = E::all(0.0);
        for (w, from) in taps {
            if let Some(x) = x.get(from + 8 * k..).and_then(<[f32]>::first_chunk) {
                y = y + E::all(*w) * E::of(x);
            }
        }
        y.put(sum);
    }
}

/// How many samples `by` apart a block looks at.
const LONG: usize = BLOCK + 2 * REACH + 1;

/// Each of `x`: what is in the middle of its filter and then what is further
/// and further out on either side. `apart` is first every `by`th sample, then
/// every one that is next to those, and so on, [`LONG`] of each.
#[inline(always)]
fn both_ways<E: wide::Eight>(sinc: &[f32], apart: &[f32], by: usize, x: &mut [f32; BLOCK]) {
    let side = sinc.len() - 1;
    // Samples from `at` of the first one's stretch on, and the same of each of
    // the others'.
    let from = |at: usize| -> [E; BLOCK / 8] {
        let some = apart[at % by * LONG + at / by..][..BLOCK].as_chunks().0;
        std::array::from_fn(|k| E::of(&some[k]))
    };
    let mut y = from(side).map(|mid| E::all(sinc[0]) * mid);
    for (n, w) in sinc.iter().enumerate().skip(1) {
        let (before, after) = (from(side - n), from(side + n));
        for (y, (a, b)) in y.iter_mut().zip(before.into_iter().zip(after)) {
            *y = *y + E::all(*w) * (a + b);
        }
    }
    for (x, y) in x.as_chunks_mut().0.iter_mut().zip(y) {
        y.put(x);
    }
}

/// How one of them is to ring.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Open {
    /// Semitones.
    pub pitch: f32,
    /// Seconds to fall by 60 dB, at its pitch and at 4 kHz.
    pub ring: f32,
    pub high: f32,
    /// How much of what shakes the bridge it takes up.
    pub takes: f32,
    pub heard: [f32; 2],
    /// A buzzing bridge: how hard, and how close, in periods times velocity.
    pub buzz: f32,
    pub gap: f32,
    pub place: f32,
}

struct Low {
    /// One of the strings, or none.
    of: usize,
    wave: Wave,
    wall: Wall,
    port: Port,
    loud: f32,
    awake: bool,
}

pub struct Along {
    path: Path,
    rate: f64,
    /// Samples of the sound card's to one here.
    by: usize,
    open: Vec<Option<Open>>,
    /// Which may ring, and which of `lows` or of the partials they have.
    free: Vec<bool>,
    /// How many times as much of the bridge each takes up as it is made to.
    more: Vec<f32>,
    /// What part of what each is told to take it gets: see [`ALL`].
    share: f32,
    lows: Vec<Low>,
    eights: Vec<Eight>,
    /// Which string each pointer is one of, and its turn when it rings.
    turns: Vec<[(usize, [f32; 2]); 8]>,
    /// How much each of them hears, which is all or nothing.
    fed: Vec<[f32; 8]>,
    used: usize,
    /// The filter both ways, the middle first.
    sinc: Vec<f32>,
    past: Vec<f32>,
    /// The part of it a block is made of, sorted.
    apart: Vec<f32>,
    at: usize,
    out: [Vec<f32>; 2],
    out_at: usize,
    count: usize,
    /// Samples yet to be worked out after the last that mattered.
    left: usize,
}

impl Along {
    /// Room for `count` strings, the first `low` of them anything and the
    /// others never lower than their place after those.
    pub fn new(rate: f64, lowest: &[f32]) -> Self {
        let by = ((rate / 24_000.0).round() as usize).max(1);
        let low = rate / by as f64;
        // A window over a sinc that lets through what is under nine in
        // twenty of the low rate.
        let side = REACH * by;
        let sinc: Vec<f64> = (0..=side)
            .map(|n| {
                let x = n as f64 / by as f64;
                let w = 0.5 + 0.5 * (std::f64::consts::PI * n as f64 / (side + 1) as f64).cos();
                let a = std::f64::consts::PI * x * 0.86;
                let s = if n == 0 { 1.0 } else { a.sin() / a };
                0.86 * s * w / by as f64
            })
            .collect();
        let sum: f64 = sinc[0] + 2.0 * sinc[1..].iter().sum::<f64>();
        let lows = lowest
            .iter()
            .enumerate()
            .filter(|(_, p)| **p < PARTIALS_FROM)
            .map(|(of, p)| {
                let longest = 1.1 * low / hertz(*p);
                Low {
                    of,
                    wave: Wave::new(longest as usize + 8),
                    wall: Wall::default(),
                    port: Port::default(),
                    loud: 0.0,
                    awake: false,
                }
            })
            .collect();
        let eights = lowest.len() * PARTIALS / 8 + 1;
        Along {
            path: Path::best(),
            rate: low,
            by,
            open: vec![None; lowest.len()],
            free: vec![false; lowest.len()],
            more: vec![1.0; lowest.len()],
            share: 1.0,
            lows,
            eights: vec![Eight::default(); eights],
            turns: vec![[(usize::MAX, [0.0; 2]); 8]; eights],
            fed: vec![[0.0; 8]; eights],
            used: 0,
            sinc: sinc.iter().map(|x| (x / sum) as f32).collect(),
            past: vec![0.0; (2 * side + BLOCK * by + 1).next_power_of_two()],
            apart: vec![0.0; by * LONG],
            at: 0,
            out: std::array::from_fn(|_| vec![0.0; (4 * REACH + 2 * BLOCK).next_power_of_two()]),
            out_at: 0,
            count: 0,
            left: 0,
        }
    }

    /// What every string is from now on; `None` for one that is not there.
    /// Those that change begin again.
    pub fn set(&mut self, strings: impl Iterator<Item = Option<Open>>) {
        let mut partials = false;
        for (i, s) in strings.enumerate().take(self.open.len()) {
            if self.open[i] == s {
                continue;
            }
            partials |= self.open[i].is_some_and(|o| o.pitch >= PARTIALS_FROM)
                || s.is_some_and(|o| o.pitch >= PARTIALS_FROM);
            self.open[i] = s;
            if let Some(l) = self.lows.iter_mut().find(|l| l.of == i) {
                (l.awake, l.loud) = (false, 0.0);
            }
        }
        let all: f32 = self.open.iter().flatten().map(|o| o.takes).sum();
        let share = if all > ALL { ALL / all } else { 1.0 };
        if share != self.share {
            self.share = share;
            partials = true;
        }
        if partials {
            self.spread();
        }
    }

    /// Lay out the pointers of the high ones.
    fn spread(&mut self) {
        let mut k = 0;
        for (i, o) in self.open.iter().enumerate() {
            let Some(o) = o.filter(|o| o.pitch >= PARTIALS_FROM) else {
                continue;
            };
            let f0 = hertz(o.pitch);
            for n in 1..=PARTIALS {
                let f = n as f64 * f0;
                if f > TOP || k >= 8 * self.eights.len() {
                    break;
                }
                let x = (f * f - f0 * f0) / (HIGH * HIGH);
                let (slow, fast) = (1.0 / f64::from(o.ring), 1.0 / f64::from(o.high));
                let ring = 1.0 / (slow + (fast - slow).max(0.0) * x);
                let shrink = (-6.9 / (ring * self.rate)).exp();
                let w = std::f64::consts::TAU * f / self.rate;
                let e = &mut self.eights[k / 8];
                let g = 2.0 * f0 / self.rate;
                let takes = o.takes * self.share;
                (e.l[k % 8], e.r[k % 8]) = (
                    g as f32 * takes * o.heard[0],
                    g as f32 * takes * o.heard[1],
                );
                (e.re[k % 8], e.im[k % 8]) = (0.0, 0.0);
                let turn = [(shrink * w.cos()) as f32, (shrink * w.sin()) as f32];
                self.turns[k / 8][k % 8] = (i, turn);
                k += 1;
            }
        }
        self.used = k.div_ceil(8);
        for n in k..8 * self.used {
            self.turns[n / 8][n % 8].0 = usize::MAX;
            let e = &mut self.eights[n / 8];
            (e.l[n % 8], e.r[n % 8]) = (0.0, 0.0);
        }
        for i in 0..self.free.len() {
            self.gate(i);
        }
    }

    /// Whether string `i` may ring, or has a hand, a felt or a note on it.
    pub fn free(&mut self, i: usize, free: bool) {
        if self.free[i] != free {
            self.free[i] = free;
            self.gate(i);
        }
    }

    /// String `i` takes up `more` times as much of what shakes the bridge as
    /// it was made to: its key is down, and it is next to what was struck.
    pub fn more(&mut self, i: usize, more: f32) {
        self.more[i] = more;
    }

    fn gate(&mut self, i: usize) {
        if self.open[i].is_none_or(|o| o.pitch < PARTIALS_FROM) {
            return;
        }
        for (e, t) in self.eights[..self.used].iter_mut().zip(&self.turns) {
            for (k, (of, turn)) in t.iter().enumerate() {
                if *of == i {
                    let hold = if self.free[i] { 1.0 } else { 0.995 };
                    (e.c[k], e.s[k]) = (turn[0] * hold, turn[1] * hold);
                }
            }
        }
    }

    /// How loud string `i` is.
    pub fn loud(&self, i: usize) -> f32 {
        if self.left == 0 {
            return 0.0;
        }
        match self.open[i] {
            Some(o) if o.pitch >= PARTIALS_FROM => {
                let all = self.eights[..self.used].iter().zip(&self.turns);
                all.flat_map(|(e, t)| (0..8).map(move |k| (e, t, k)))
                    .filter(|(_, t, k)| t[*k].0 == i)
                    .map(|(e, _, k)| e.re[k].hypot(e.im[k]) * 2.0 * o.takes * self.share)
                    .sum::<f32>()
                    * (hertz(o.pitch) / self.rate) as f32
            }
            _ => self.lows.iter().find(|l| l.of == i).map_or(0.0, |l| l.loud),
        }
    }

    /// Where string `i` is told to sound, if there is one.
    pub fn pitch(&self, i: usize) -> Option<f32> {
        self.open[i].map(|o| o.pitch)
    }

    pub fn clear(&mut self) {
        for l in &mut self.lows {
            (l.awake, l.loud) = (false, 0.0);
        }
        for e in &mut self.eights {
            (e.re, e.im) = ([0.0; 8], [0.0; 8]);
        }
        self.past.fill(0.0);
        self.out.iter_mut().for_each(|o| o.fill(0.0));
        self.left = 0;
    }

    /// Whether any of it can be heard.
    pub fn on(&self) -> bool {
        self.left > 0
    }

    /// Have them hear `bus` and add what they make of it to the two sides.
    pub fn run(&mut self, bus: Option<&[f32]>, l: &mut [f32], r: &mut [f32]) {
        if let Some(bus) = bus {
            if bus.iter().any(|x| x.abs() > 1e-4) {
                self.left = (3.0 * self.rate) as usize;
            }
        }
        if self.left == 0 {
            return;
        }
        let mask = self.past.len() - 1;
        let mut j = 0;
        while j < l.len() {
            // Up to the sample with which a block is full, which is worked out
            // before that sample is read.
            let full = BLOCK * self.by - self.count;
            let n = (l.len() - j).min(full);
            for k in j..j + n {
                self.past[self.at & mask] = bus.map_or(0.0, |b| b[k]);
                self.at = self.at.wrapping_add(1);
            }
            let before = if n == full { n - 1 } else { n };
            self.read(&mut l[j..j + before], &mut r[j..j + before]);
            self.count += n;
            if n == full {
                self.count = 0;
                self.block();
                let last = j + n - 1;
                self.read_from(0, &mut l[last..=last], &mut r[last..=last]);
            }
            j += n;
        }
    }

    /// Add what comes between the samples that were worked out, a block and
    /// half a filter ago, from the next place on.
    fn read(&self, l: &mut [f32], r: &mut [f32]) {
        self.read_from(self.count + 1, l, r);
    }

    /// The same from `count` on, all before the next block. Those that lie
    /// alike between two samples are the same sums a sample apart, and are
    /// added up side by side, each in the order it would be by itself.
    fn read_from(&self, count: usize, l: &mut [f32], r: &mut [f32]) {
        if l.is_empty() {
            return;
        }
        let by = self.by;
        let out_mask = self.out[0].len() - 1;
        let first = count / by;
        let many = (count + l.len() - 1) / by - first + 1;
        let start = (self.out_at.wrapping_add(first)).wrapping_sub(BLOCK + 2 * REACH);
        for (out, y) in self.out.iter().zip([l, r]) {
            // Everything any of them looks at, in one piece.
            let mut near = [0.0f32; ROOM + 2 * REACH];
            for (k, x) in near[..many + 2 * REACH].iter_mut().enumerate() {
                *x = out[start.wrapping_add(k) & out_mask];
            }
            for part in 0..by {
                // How much of which, from the middle out.
                let mut taps = [(0.0, 0); 2 * REACH + 1];
                taps[0] = (self.sinc[part], REACH);
                let mut used = 1;
                for n in 1..=REACH {
                    let before = self.sinc.get(n * by + part).map(|w| (*w, REACH - n));
                    let after = (self.sinc[n * by - part], REACH + n);
                    for tap in before.into_iter().chain([after]) {
                        taps[used] = tap;
                        used += 1;
                    }
                }
                let mut sum = [0.0f32; ROOM];
                let to = &mut sum[..many.next_multiple_of(8)];
                let (path, taps, near) = (self.path, &taps[..used], &near[..]);
                on_path!(
                    path,
                    along(taps: &[(f32, usize)], near: &[f32], to: &mut [f32])
                );
                // The first of these that is wanted at all.
                let skip = usize::from(part < count % by);
                let from = skip * by + part - count % by;
                let y = y.iter_mut().skip(from).step_by(by);
                for (y, sum) in y.zip(&sum[skip..many]) {
                    *y += sum * by as f32;
                }
            }
        }
    }

    /// What was heard, at the low rate. They are added up side by side, each
    /// from the middle of its filter out.
    fn gather(&mut self, x: &mut [f32; BLOCK]) {
        let (by, mask) = (self.by, self.past.len() - 1);
        let side = self.sinc.len() - 1;
        // The first sample any of them looks at; and from there on one of every
        // `by` samples next to the other, for each place they can begin.
        let start = (self.at)
            .wrapping_sub((BLOCK - 1) * by + 1)
            .wrapping_sub(2 * side);
        for (k, x) in self.apart.iter_mut().enumerate() {
            let (place, nth) = (k / LONG, k % LONG);
            *x = self.past[start.wrapping_add(nth * by + place) & mask];
        }
        let (path, sinc, apart) = (self.path, &self.sinc[..], &self.apart[..]);
        on_path!(
            path,
            both_ways(sinc: &[f32], apart: &[f32], by: usize, x: &mut [f32; BLOCK])
        );
    }

    /// The next [`BLOCK`] samples at the low rate.
    fn block(&mut self) {
        let mut x = [0.0f32; BLOCK];
        self.gather(&mut x);
        let fed = x.iter().any(|x| x.abs() > 3e-5);
        let (mut l, mut r) = ([0.0f32; BLOCK], [0.0f32; BLOCK]);
        let mut loud = 0.0f32;
        for s in &mut self.lows {
            let Some(o) = self.open[s.of].filter(|o| o.pitch < PARTIALS_FROM) else {
                continue;
            };
            let free = self.free[s.of];
            if !s.awake {
                if !(free && fed) {
                    continue;
                }
                s.begin(&o, self.rate);
            }
            let o = Open {
                takes: o.takes * self.more[s.of] * self.share,
                ..o
            };
            s.ring(&o, free, &x, &mut l, &mut r);
            loud = loud.max(s.loud);
        }
        for (fed, t) in self.fed[..self.used].iter_mut().zip(&self.turns) {
            // One that is held is not fed either.
            *fed = t.map(|(of, _)| f32::from(u8::from(of != usize::MAX && self.free[of])));
        }
        let (path, eights) = (self.path, &mut self.eights[..self.used]);
        pointers::some(path, eights, &self.fed[..self.used], &x, [&mut l, &mut r]);
        for e in &self.eights[..self.used] {
            let most =
                e.re.iter()
                    .zip(&e.im)
                    .fold(0.0f32, |a, (x, y)| a.max(x.abs() + y.abs()));
            loud = loud.max(0.1 * most);
        }
        let out_mask = self.out[0].len() - 1;
        for j in 0..BLOCK {
            let at = self.out_at.wrapping_add(j) & out_mask;
            (self.out[0][at], self.out[1][at]) = (l[j], r[j]);
        }
        self.out_at = self.out_at.wrapping_add(BLOCK);
        if !fed && loud < QUIET {
            self.left = self.left.saturating_sub(BLOCK);
            if self.left == 0 {
                self.clear();
            }
        }
    }
}

fn hertz(pitch: f32) -> f64 {
    440.0 * ((f64::from(pitch) - 69.0) / 12.0).exp2()
}

impl Low {
    fn begin(&mut self, o: &Open, rate: f64) {
        let pitch = hertz(o.pitch);
        let fit = Wants {
            rate,
            pitch,
            stiff: 0.0,
            ring: f64::from(o.ring),
            high: f64::from(o.high.min(o.ring)),
            knee: 0.0,
            sections: 0,
        }
        .fit();
        self.wave.begin(&fit, fit.delay + 2.0);
        self.port = self.wave.port(f64::from(o.place));
        let period = (rate / pitch) as f32;
        self.wall = Wall::default();
        (self.wall.gap, self.wall.hard) = (o.gap * period, o.buzz);
        self.wall.drift = 0.125 / period;
        (self.awake, self.loud) = (true, 0.0);
    }

    fn ring(
        &mut self,
        o: &Open,
        free: bool,
        x: &[f32; BLOCK],
        l: &mut [f32; BLOCK],
        r: &mut [f32; BLOCK],
    ) {
        let takes = if free { o.takes } else { 0.0 };
        // A hand on it, or a felt: gone in a tenth of a second.
        let keep = if free { 1.0 } else { 0.93 };
        let touches = o.buzz > 0.0 && 2.0 * self.loud * o.place > o.gap;
        let mut peak = 0.0f32;
        let mut at = 0;
        while at < BLOCK {
            let mut k = self.wave.at_once().min(BLOCK - at);
            let mut y = self.wave.arriving::<BLOCK>();
            if touches {
                k = k.min(self.wave.untouched(&self.port)).max(1);
                self.wave.ahead::<BLOCK>(k);
                for (y, x) in y[..k].iter_mut().zip(&x[at..]) {
                    let f = self.wall.push(self.wave.feel(&self.port), self.port.give);
                    self.wave.touch(&self.port, f);
                    *y = self.wave.arrives() * keep + takes * x;
                    self.wave.leaves(*y);
                    self.wave.step();
                }
            } else {
                for (y, x) in y.iter_mut().zip(&x[at..]) {
                    *y = *y * keep + takes * x;
                }
                self.wave.leaving(&y, k);
                self.wave.go::<BLOCK>(k);
            }
            for (j, y) in y[..k].iter().enumerate() {
                peak = peak.max(y.abs());
                l[at + j] += o.heard[0] * y;
                r[at + j] += o.heard[1] * y;
            }
            at += k;
        }
        self.loud = peak.max(0.9 * self.loud);
        if self.loud < QUIET {
            self.awake = false;
        }
    }
}
