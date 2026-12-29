//! **One moment of a voice taken apart**: so many of its periods, exactly, as a
//! spectrum in which every harmonic is a bin of its own.
//!
//! A Fourier transform of a fixed length cuts a voice wherever it happens to
//! be, and each harmonic smears over its neighbours. Here the pitch is known
//! first, so the piece that is looked at is a whole number of periods long, read
//! at whatever speed makes that a power of two; and where the pitch moves in the
//! meantime the speed moves with it, so that within the piece it stands still.
//! Then harmonic `m` of `q` periods is bin `q·m` and nothing else, and what lies
//! between is what is not periodic: the breath.
//!
//! Two things follow. The throat's own shape, which is to stay when the pitch
//! moves, need not be guessed at from a blur: the harmonics' levels *are* its
//! levels at those places ([`Frame::loud_at`] reads between them). And since
//! all of them belong to one pulse, one number says where in its cycle the
//! voice is ([`Frame::turn`]); once that is known, each harmonic can be put
//! anywhere and still begin with the others, which is what keeps a voice
//! together. A phase vocoder that turns every bin by its own clock loses that,
//! and it is what makes them sound like a corridor.

use std::f64::consts::TAU;

use super::tape::{read_all, Reader, Tape, REACH, RUN};
use crate::fft::{Fft, Real};

/// The harmonics by which one moment is laid against the one before.
const LOW: usize = 24;

/// How the pitch goes about a moment: in cycles a sample, and by how much of
/// itself it grows a sample.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Course {
    pub f: f64,
    pub grows: f64,
}

pub struct Frame {
    /// How many points it has this time: twice what is looked at to either
    /// side, or, for a voice high enough, half of that.
    pub n: usize,
    look: usize,
    ways: [Way; 2],
    /// Both sides at once, the right as the imaginary part: harmonic `m` is at
    /// `q·m` and at `n − q·m`.
    pub re: Vec<f32>,
    pub im: Vec<f32>,
    /// Whether both sides are the same.
    pub one: bool,
    /// Half of a spectrum.
    room: [Vec<f32>; 2],
    /// How many periods it is long.
    pub q: usize,
    pub f: f64,
    /// Where in its cycle the voice is in the middle of the piece, in turns,
    /// counted on from frame to frame.
    pub turn: f64,
    /// How many harmonics there are, and the logarithm of how loud each is.
    /// Harmonic 0 stands for what is under the first.
    pub many: usize,
    pub loud: Vec<f32>,
    /// The same of each as it is in the spectrum, which reading it took a
    /// little off the top of.
    pub had: Vec<f32>,
    /// The low ones as they were in the frame before, turned back by where it
    /// was.
    was: [[f64; 2]; LOW],
    follows: bool,
}

/// A transform of one length, and the window for it, its middle first.
pub struct Way {
    pub fft: Fft,
    /// The same for a sound that is alike on both sides.
    pub real: Real,
    pub window: Vec<f32>,
}

impl Way {
    pub fn new(n: usize) -> Self {
        let w = |k: usize| 0.5 + 0.5 * (TAU * k as f64 / n as f64).cos();
        Self {
            fft: Fft::new(n),
            real: Real::new(n),
            window: (0..=n).map(|k| w(k) as f32).collect(),
        }
    }
}

impl Frame {
    pub fn new(look: usize) -> Self {
        let n = 2 * look;
        Self {
            n,
            look,
            ways: [Way::new(n / 2), Way::new(n)],
            re: vec![0.0; n],
            im: vec![0.0; n],
            one: false,
            room: [vec![0.0; n / 2 + 1], vec![0.0; n / 2 + 1]],
            q: 3,
            f: 0.0,
            turn: 0.0,
            many: 0,
            loud: vec![-30.0; n / 2 + 4],
            had: vec![-30.0; n / 2 + 4],
            was: [[0.0; 2]; LOW],
            follows: false,
        }
    }

    /// The voice stopped: the next frame has nothing to follow.
    pub fn lost(&mut self) {
        self.follows = false;
    }

    /// By how many samples the frame is to be about an earlier moment, for a
    /// voice so low that two periods of it reach further than may be looked.
    fn back(&self, f: f64) -> i64 {
        (1.0 / f).ceil() as i64 + REACH + 2 - self.look as i64
    }

    /// The most periods of `f` there are to be had.
    fn most(&self, f: f64) -> f64 {
        (1.94 * (self.look as f64 - REACH as f64 - 2.0) * f).floor()
    }

    /// Take apart what was sung about sample `t`, where the pitch goes as
    /// `course` says: `want` periods of it, or as many as there are, and two at
    /// the least. `since` is how many turns the voice has made since the last
    /// frame, near enough.
    pub fn take(&mut self, tapes: [&Tape; 2], t: i64, course: Course, want: f64, since: f64) {
        let Course { f, grows } = course;
        self.f = f;
        self.q = want.round().min(self.most(f)).max(2.0) as usize;
        let short = self.q as f64 / f <= self.look as f64;
        self.n = if short { self.look } else { 2 * self.look };
        let back = if self.q == 2 { self.back(f).max(0) } else { 0 };
        let way = &mut self.ways[usize::from(!short)];
        let per = self.q as f64 / self.n as f64;
        let half = (self.look - 1) as i64;
        let from = t - back - half;
        let [l, r] = tapes.map(|tape| tape.piece(from, 2 * half as usize + 1));
        let rows = Reader::get().at(per / f);
        let middle = (half - (REACH - 1)) as f64;
        let most = 2.0 * middle - 1.0;
        // Many a voice is the same on both sides, and then it is read once.
        let one = l == r;
        let mut at = [0.0f64; RUN];
        for from in (0..self.n).step_by(RUN) {
            let to = self.n.min(from + RUN);
            // The middle first, and what is before it at the end.
            let first = match from < self.n / 2 {
                true => from as i32,
                false => from as i32 - self.n as i32,
            };
            let at = &mut at[..to - from];
            for (k, at) in at.iter_mut().enumerate() {
                let turns = f64::from(first + k as i32) * per;
                // Where that many turns are, the pitch being on the move.
                let x = turns / f;
                let bend = grows * x;
                *at = (middle + x * (1.0 - 0.5 * bend * (1.0 - bend))).clamp(0.0, most);
            }
            let (re, im) = (&mut self.re[from..to], &mut self.im[from..to]);
            match one {
                true => read_all(rows, [l], at, [re]),
                false => read_all(rows, [l, r], at, [re, im]),
            }
        }
        self.one = one;
        let sides = if one { 1 } else { 2 };
        let (n, re, im) = (self.n, &mut self.re[..self.n], &mut self.im[..self.n]);
        for part in [&mut *re, &mut *im].into_iter().take(sides) {
            for (x, w) in part.iter_mut().zip(&way.window) {
                *x *= w;
            }
        }
        if one {
            let [r, i] = &mut self.room;
            let (r, i) = (&mut r[..=n / 2], &mut i[..=n / 2]);
            way.real.forward(re, r, i);
            // What it is as the left and the right at once.
            for k in 0..=n / 2 {
                (re[k], im[k]) = (r[k] - i[k], r[k] + i[k]);
            }
            for k in 1..n / 2 {
                (re[n - k], im[n - k]) = (im[k], re[k]);
            }
        } else {
            way.fft.forward(re, im);
        }
        self.measure(per / f);
        // Where it is now is where it was then, and the turns in between.
        let early = back as f64 * f;
        self.find_turn(since - early);
        self.turn += early;
    }

    fn measure(&mut self, speed: f64) {
        let lost = Reader::get().lost(speed);
        let (n, q) = (self.n, self.q);
        self.many = ((0.499 / self.f) as usize).min((n / 2 - q / 2 - 1) / q);
        let power = |k: usize| {
            let c = (n - k) % n;
            self.re[k] * self.re[k]
                + self.im[k] * self.im[k]
                + self.re[c] * self.re[c]
                + self.im[c] * self.im[c]
        };
        // A Hann window gives a tone three bins, a half, one and a half.
        for m in 1..=self.many {
            let at = q * m;
            let p = match q {
                2 => power(at),
                _ => (power(at - 1) + power(at) + power(at + 1)) / 1.5,
            };
            self.had[m] = 0.5 * (p + 1e-20).ln();
            self.loud[m] = self.had[m] + lost(m as f32 * self.f as f32);
        }
        let many = self.many;
        self.loud[0] = self.loud[1];
        for m in many + 1..(many + 4).min(self.loud.len()) {
            self.loud[m] = self.loud[many];
        }
    }

    /// Harmonic `m` of both sides together.
    fn middle(&self, m: usize) -> [f64; 2] {
        let (k, c) = (self.q * m, self.n - self.q * m);
        // The left is the even part of what both sides came to, and the right
        // the odd.
        let (ar, ai) = (self.re[k] + self.re[c], self.im[k] - self.im[c]);
        let (br, bi) = (self.im[k] + self.im[c], self.re[c] - self.re[k]);
        [f64::from(ar + br), f64::from(ai + bi)]
    }

    /// Find where in its cycle the voice is.
    ///
    /// From one frame to the next, by the turn that best lays the low harmonics
    /// on those of the frame before: that is as steady as the voice, whatever
    /// the measured pitch does. And very slowly towards where the pulse itself
    /// is, which is where neighbouring harmonics agree the best: so that a
    /// harmonic may stand in for its neighbour.
    fn find_turn(&mut self, since: f64) {
        let many = self.many.clamp(1, LOW);
        let mut now = [[0.0f64; 2]; LOW];
        for (m, to) in now.iter_mut().enumerate().take(many) {
            *to = if m < self.many {
                self.middle(m + 1)
            } else {
                [0.0; 2]
            };
        }
        let guess = self.turn + since;
        if self.follows {
            let mut against = [[0.0f64; 2]; LOW];
            for m in 0..many {
                let x = turned(now[m], -guess * (m + 1) as f64);
                against[m] = times(x, [self.was[m][0], -self.was[m][1]]);
            }
            let first = between(&against[..many]);
            let (mut off, mut weight) = (0.0, 0.0);
            for (m, x) in against[..many].iter().enumerate() {
                let h = (m + 1) as f64;
                let x = turned(*x, -first * h);
                let loud = x[0].hypot(x[1]);
                off += loud * h * x[1].atan2(x[0]);
                weight += loud * h * h;
            }
            let more = off / (TAU * weight.max(1e-30));
            self.turn = guess + (first + more).clamp(-0.12, 0.12);
        } else {
            self.turn = guess.floor() + between(&now[..many]);
        }
        for (m, x) in now.iter_mut().enumerate().take(many) {
            *x = turned(*x, -self.turn * (m + 1) as f64);
        }
        if self.follows {
            let by = (0.04 * between(&now[..many])).clamp(-0.001, 0.001);
            self.turn += by;
            for (m, x) in now.iter_mut().enumerate().take(many) {
                *x = turned(*x, -by * (m + 1) as f64);
            }
        }
        self.was = now;
        self.follows = true;
    }

    /// How loud the throat is at `x` times the pitch: the harmonics' levels, and
    /// a smooth curve in decibels between them.
    #[inline]
    pub fn loud_at(&self, x: f32) -> f32 {
        let x = x.clamp(1.0, self.many as f32);
        let k = (x as usize).min(self.many.max(1));
        let t = x - k as f32;
        let b = self.loud[k];
        if t == 0.0 {
            return b;
        }
        let (a, c, d) = (self.loud[k - 1], self.loud[k + 1], self.loud[k + 2]);
        let c1 = 0.5 * (c - a);
        let c2 = a - 2.5 * b + 2.0 * c - 0.5 * d;
        let c3 = 0.5 * (d - a) + 1.5 * (b - c);
        // Between the two it is between, or a deep gap would be overshot.
        let y = ((c3 * t + c2) * t + c1) * t + b;
        y.clamp(b.min(c) - 0.7, b.max(c) + 0.7)
    }
}

#[inline]
fn times(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0] * b[0] - a[1] * b[1], a[0] * b[1] + a[1] * b[0]]
}

#[inline]
fn turned(a: [f64; 2], turns: f64) -> [f64; 2] {
    let (s, c) = (TAU * turns.fract()).sin_cos();
    times(a, [c, s])
}

/// By how many turns each is on from the one before it, on the whole; the first
/// is on from nothing at all.
fn between(all: &[[f64; 2]]) -> f64 {
    let mut sum = [0.0; 2];
    for w in all.windows(2) {
        let x = times(w[1], [w[0][0], -w[0][1]]);
        sum = [sum[0] + x[0], sum[1] + x[1]];
    }
    if all.len() < 2 || sum == [0.0; 2] {
        let x = all.first().copied().unwrap_or([1.0, 0.0]);
        return x[1].atan2(x[0]) / TAU;
    }
    sum[1].atan2(sum[0]) / TAU
}

/// Turn a whole spectrum back into sound, in place, for something that then
/// reads `re` as the left and `im` as the right.
pub fn back(fft: &mut Fft, re: &mut [f32], im: &mut [f32]) {
    // The same transform with the two parts changed over is the way back.
    fft.forward(im, re);
}

/// The same where the two sides are alike: only `re` is made, and only half of the
/// spectrum looked at.
pub fn back_alike(real: &mut Real, room: &mut [Vec<f32>; 2], re: &mut [f32], im: &[f32]) {
    let half = re.len() / 2;
    let [r, i] = room;
    let (r, i) = (&mut r[..=half], &mut i[..=half]);
    for k in 0..=half {
        (r[k], i[k]) = (0.5 * (re[k] + im[k]), 0.5 * (im[k] - re[k]));
    }
    real.back(r, i, re);
}
