//! **Voices made of bands**: the Voder, and the vocoder that came back the other
//! way.
//!
//! The Voder (H. Dudley, R. R. Riesz and S. S. A. Watkins, "A synthetic
//! speaker", Journal of the Franklin Institute 227, 1939) was played by hand at
//! the World's Fair: a buzz or a hiss, chosen with the wrist, went through ten
//! filters, each under a finger, and three more keys made the stops. The ten
//! bands here are its ten. What the operator's fingers did is taken from the
//! mouth: how loud it is in each band. They could not do it at once, and that is
//! a setting.
//!
//! The vocoder is the same with more bands and anything for a buzz.

use applause_speech::{voice::OWN, Body, Now, Speaks};

use super::heard::{dense, Heard, Looks};
use super::mouth::Frame;
use super::source::Noise;
use crate::retro::edge::{Kernel, Line, MOST as PIECE};

const MOST: usize = 32;

/// The edges of the Voder's ten bands.
pub const VODER: [f32; 11] = [
    60.0, 225.0, 450.0, 700.0, 1000.0, 1400.0, 2000.0, 2700.0, 3800.0, 5400.0, 7500.0,
];

/// The Voder's own settings.
pub mod voder {
    /// Seconds a finger takes.
    pub const FINGERS: usize = 0;
    /// How many depths there are to a key; 0 for any.
    pub const DEPTHS: usize = 1;
    /// Whether buzz and hiss exclude each other, as the wrist had it.
    pub const WRIST: usize = 2;
    /// Whether [ten keys](crate::speech::hand) press the bands and not the words.
    pub const HAND: usize = 3;
    /// What they press, which is nobody's to turn: whether it hisses, and what
    /// each of the ten lets through.
    pub const HISSES: usize = 5;
    pub const FIRST: usize = 6;
    pub const TEN: usize = 10;
}

/// The vocoder's.
pub mod vocoder {
    pub const BANDS: usize = 0;
    pub const CARRIER: usize = 1;
    /// Seconds.
    pub const FOLLOW: usize = 2;
    /// How wide each band is beside the room it has.
    pub const WIDE: usize = 3;
    /// Semitones the bands it speaks in are above those it listens in.
    pub const SHIFT: usize = 4;
    pub const DETUNE: usize = 5;
    pub const HISS: usize = 6;
}

/// Two resonators one after the other for every band, all bands at once.
struct Bank {
    n: usize,
    /// `b` and `c` of the two of them, and their gain.
    b: [[f32; MOST]; 2],
    c: [[f32; MOST]; 2],
    a: [f32; MOST],
    /// The band-pass has a zero at either end: the input two samples ago.
    x: [f32; 2],
    mid: [[f32; MOST]; 2],
    y: [[[f32; MOST]; 2]; 2],
    /// What each band has in it of a buzz and of a hiss: how loud that is to be.
    want: [[f32; MOST]; 2],
    have: [[f32; MOST]; 2],
    edges: [f32; MOST + 1],
    key: (usize, f32, f32, f32),
}

impl Bank {
    fn new() -> Self {
        Self {
            n: 0,
            b: [[0.0; MOST]; 2],
            c: [[0.0; MOST]; 2],
            a: [0.0; MOST],
            x: [0.0; 2],
            mid: [[0.0; MOST]; 2],
            y: [[[0.0; MOST]; 2]; 2],
            want: [[0.0; MOST]; 2],
            have: [[0.0; MOST]; 2],
            edges: [0.0; MOST + 1],
            key: (0, 0.0, 0.0, 0.0),
        }
    }

    fn begin(&mut self) {
        self.x = [0.0; 2];
        self.mid = [[0.0; MOST]; 2];
        self.y = [[[0.0; MOST]; 2]; 2];
        self.have = [[0.0; MOST]; 2];
        self.want = [[0.0; MOST]; 2];
    }

    /// Put the filters where they belong: `shift` is a factor on where they let
    /// through, `wide` on how much.
    fn tune(&mut self, n: usize, edge: impl Fn(usize) -> f32, rate: f32, wide: f32, shift: f32) {
        let key = (n, rate, wide, shift);
        if self.key == key {
            return;
        }
        self.key = key;
        self.n = n;
        for (k, e) in self.edges.iter_mut().take(n + 1).enumerate() {
            *e = edge(k);
        }
        for k in 0..n {
            let (lo, hi) = (self.edges[k] * shift, self.edges[k + 1] * shift);
            let top = 0.46 * rate;
            let (mid, w) = ((lo * hi).sqrt(), (hi - lo) * wide);
            // Two, a little apart, for a flat top.
            let w2 = std::f32::consts::TAU / rate;
            let mut gain = 1.0f32;
            let mut at = [(0.0, 0.0); 2];
            for (s, at) in at.iter_mut().enumerate() {
                let side = if s == 0 { -0.354 } else { 0.354 };
                let f = (mid + side * w).max(20.0).min(top);
                let r = (-std::f32::consts::PI * 0.707 * w / rate).exp();
                *at = (2.0 * r * (w2 * f).cos(), -r * r);
                self.b[s][k] = at.0;
                self.c[s][k] = at.1;
            }
            // What they come to in the middle of the band, with the zeros.
            let f = w2 * mid.min(top);
            for at in at {
                gain *= super::source::answer((1.0, at.0, at.1), f);
            }
            gain *= 2.0 * f.sin().abs();
            let gone = ((0.5 * rate - mid) / (0.04 * rate)).clamp(0.0, 1.0);
            self.a[k] = gone / gain.max(1e-9);
        }
    }

    /// What every band is to be, by what is heard.
    fn listen(&mut self, heard: &Heard) {
        for k in 0..self.n {
            let (lo, hi) = (self.edges[k], self.edges[k + 1]);
            let points = if hi - lo > 250.0 { 4 } else { 3 };
            let (mut voice, mut noise) = (0.0, 0.0);
            for p in 0..points {
                let hz = lo + (hi - lo) * (p as f32 + 0.5) / points as f32;
                voice += heard.voiced(hz).powi(2);
                noise += heard.noisy(hz).powi(2);
            }
            self.want[0][k] = (voice / points as f32).sqrt();
            self.want[1][k] = (noise / points as f32).sqrt();
        }
    }

    /// `x` is the buzz and then the hiss, and `near` how fast a finger is.
    fn run(&mut self, buzz: &[f32], hiss: &[f32], near: f32, out: &mut [f32]) {
        let near = 1.0 - (1.0 - near).powi(out.len() as i32);
        let by = 1.0 / out.len() as f32;
        let mut step = [[0.0; MOST]; 2];
        for s in 0..2 {
            for k in 0..MOST {
                step[s][k] = (self.want[s][k] - self.have[s][k]) * near * by;
            }
        }
        let n = self.n.next_multiple_of(4).min(MOST);
        for ((out, v), h) in out.iter_mut().zip(buzz).zip(hiss) {
            let mut sum = 0.0;
            let mut lanes = [0.0f32; 4];
            let [m1, m2] = &mut self.mid;
            let [[y1, y2], [z1, z2]] = &mut self.y;
            for at in (0..n).step_by(4) {
                for k in at..at + 4 {
                    self.have[0][k] += step[0][k];
                    self.have[1][k] += step[1][k];
                    // The loudness is put on first, so one set of filters does.
                    let x = (v * self.have[0][k] + h * self.have[1][k]) * self.a[k];
                    let y = x - m2[k] + self.b[0][k] * y1[k] + self.c[0][k] * y2[k];
                    m2[k] = m1[k];
                    m1[k] = x;
                    y2[k] = y1[k];
                    y1[k] = y;
                    let z = y + self.b[1][k] * z1[k] + self.c[1][k] * z2[k];
                    z2[k] = z1[k];
                    z1[k] = z;
                    lanes[k - at] += if k & 1 == 0 { z } else { -z };
                }
            }
            for l in lanes {
                sum += l;
            }
            *out = sum;
        }
        for k in 0..self.n {
            let left = self.y[1][0][k].abs() + self.y[0][0][k].abs();
            if left < 1e-12 {
                for y in self.y.iter_mut().flatten() {
                    y[k] = 0.0;
                }
            }
        }
    }
}

/// A buzz: so many saws, with steps between the samples.
pub(super) struct Saws {
    line: Line,
    t: [f32; Saws::MOST],
}

impl Saws {
    const MOST: usize = 7;

    pub(super) fn new() -> Self {
        let _ = Kernel::get();
        Self {
            line: Line::SILENT,
            t: std::array::from_fn(|k| (k as f32 * 0.618).fract()),
        }
    }

    /// Add `many` of them to `out`, `apart` semitones from end to end. `square`
    /// makes them squares.
    pub(super) fn run(
        &mut self,
        hz: [f32; 2],
        rate: f32,
        many: usize,
        apart: f32,
        square: bool,
        out: &mut [f32],
    ) {
        let k = Kernel::get();
        let all = out.len().max(1) as f32;
        let loud = (many as f32).sqrt().recip();
        let tune: [f32; Self::MOST] = std::array::from_fn(|s| match many {
            0 | 1 => 1.0,
            _ => 2f32.powf(apart * (s as f32 / (many - 1) as f32 - 0.5) / 12.0),
        });
        let mut done = 0;
        for out in out.chunks_mut(PIECE) {
            let n = out.len();
            for (t, tune) in self.t.iter_mut().zip(tune).take(many) {
                for i in 0..n {
                    let x = (done + i) as f32 / all;
                    let by = ((hz[0] + (hz[1] - hz[0]) * x) * tune / rate).min(0.45);
                    let was = *t;
                    self.line.level(n)[i] += loud
                        * match (square, was < 0.5) {
                            (false, _) => 0.5 - was,
                            (true, true) => 0.5,
                            (true, false) => -0.5,
                        };
                    *t += by;
                    if square && was < 0.5 && *t >= 0.5 {
                        self.line.step(k, i, (0.5 - was) / by, -loud);
                    }
                    if *t >= 1.0 {
                        *t -= 1.0;
                        self.line.step(k, i, (1.0 - was) / by, loud);
                    }
                }
            }
            self.line.take(n, |i, y| out[i] = y);
            done += n;
        }
    }
}

pub struct Voder {
    bank: Bank,
    saws: Saws,
    noise: Noise,
    looks: Looks,
    /// Which of the two this is.
    vocoder: bool,
}

impl Voder {
    pub fn new(seed: u32, vocoder: bool) -> Self {
        Self {
            bank: Bank::new(),
            saws: Saws::new(),
            noise: Noise::new(seed),
            looks: Looks::new(),
            vocoder,
        }
    }
}

impl Voder {
    /// Ten fingers on the bands.
    fn pressed(&mut self, own: &[f32; OWN]) {
        let hisses = own[voder::HISSES] > 0.5;
        let fingers = &own[voder::FIRST..];
        let [voice, noise] = &mut self.bank.want;
        let (on, off) = if hisses {
            (noise, voice)
        } else {
            (voice, noise)
        };
        off.fill(0.0);
        on[..voder::TEN].copy_from_slice(&fingers[..voder::TEN]);
        // What mouth would have done it, near enough to draw.
        let strongest = |from: usize, to: usize| {
            let all = (from..to).map(|k| (fingers[k], 0.5 * (VODER[k] + VODER[k + 1])));
            all.max_by(|a, b| a.0.total_cmp(&b.0)).filter(|b| b.0 > 0.0)
        };
        let sum = fingers[..voder::TEN].iter().sum::<f32>();
        let f = &mut self.looks.frame;
        *f = Frame::REST;
        if let Some((_, hz)) = strongest(0, 4) {
            f.f[0] = hz;
        }
        if let Some((_, hz)) = strongest(4, 8) {
            f.f[1] = hz;
        }
        (f.voice, f.hiss) = if hisses { (0.0, 5.0 * sum) } else { (sum, 0.0) };
        (f.voice, f.hiss) = (f.voice.min(1.0), f.hiss.min(1.0));
        f.lips = ((f.f[0] - 220.0) / 520.0).clamp(0.1, 1.0);
    }
}

impl Speaks for Voder {
    fn rate(&self, _: &Body, _: &[f32; OWN]) -> f32 {
        18_000.0
    }

    fn begin(&mut self) {
        self.bank.begin();
        self.saws.line = Line::SILENT;
        self.looks.begin();
    }

    fn speak(&mut self, now: &Now<'_>, out: &mut [f32]) {
        let rate = 18_000.0;
        let n = out.len();
        let own = now.own;
        if self.vocoder {
            let many = own[vocoder::BANDS].clamp(2.0, MOST as f32);
            let edge = |k: usize| 90.0 * (8000.0f32 / 90.0).powf(k as f32 / many);
            let shift = 2f32.powf(own[vocoder::SHIFT] / 12.0);
            self.bank
                .tune(many as usize, edge, rate, own[vocoder::WIDE], shift);
        } else {
            self.bank.tune(10, |k| VODER[k], rate, 1.0, 1.0);
        }
        if !self.vocoder && own[voder::HAND] > 0.5 {
            self.pressed(own);
        } else if self.looks.look(now, n as f32 / rate, 0.004) {
            let heard = Heard::new(&self.looks.frame, &now.body, now.hz[1]);
            self.bank.listen(&heard);
            if !self.vocoder {
                let depths = own[voder::DEPTHS].round();
                let [voice, noise] = &mut self.bank.want;
                if own[voder::WRIST] > 0.5 {
                    let sum = |w: &[f32; MOST]| w[..10].iter().map(|w| w * w).sum::<f32>();
                    // The buzz is the louder for the same number.
                    match sum(voice) * 0.02 > sum(noise) {
                        true => noise.fill(0.0),
                        false => voice.fill(0.0),
                    }
                }
                if depths >= 1.0 {
                    for w in voice.iter_mut().chain(noise) {
                        // So many, three decibels or more apart.
                        let db = 20.0 * w.max(1e-5).log10();
                        let step = 45.0 / depths;
                        let db = (db / step).round() * step;
                        *w = if db < -48.0 {
                            0.0
                        } else {
                            10f32.powf(db / 20.0)
                        };
                    }
                }
            }
        }
        let mut buzz = [0.0; applause_speech::voice::MOST];
        let mut hiss = [0.0; applause_speech::voice::MOST];
        let (buzz, hiss) = (&mut buzz[..n], &mut hiss[..n]);
        let white = dense(rate);
        hiss.iter_mut()
            .for_each(|h| *h = self.noise.white() * white);
        let lag = match self.vocoder {
            true => {
                let carrier = own[vocoder::CARRIER] as u32;
                match carrier {
                    0 => self.saws.run(now.hz, rate, 1, 0.0, false, buzz),
                    1 => self
                        .saws
                        .run(now.hz, rate, Saws::MOST, own[vocoder::DETUNE], false, buzz),
                    2 => self.saws.run(now.hz, rate, 1, 0.0, true, buzz),
                    _ => buzz.iter_mut().zip(&*hiss).for_each(|(b, h)| *b = 0.3 * h),
                }
                hiss.iter_mut().for_each(|h| *h *= own[vocoder::HISS]);
                own[vocoder::FOLLOW]
            }
            false => {
                self.saws.run(now.hz, rate, 1, 0.0, false, buzz);
                own[voder::FINGERS]
            }
        };
        let near = 1.0 - (-1.0 / (lag.max(0.0005) * rate)).exp();
        self.bank.run(buzz, hiss, near, out);
    }

    fn show(&self, to: &mut [f32]) -> usize {
        let n = super::show(&self.looks.frame, self.looks.frame.voice, to);
        let more = self.bank.n.min(to.len().saturating_sub(n));
        for k in 0..more {
            to[n + k] = self.bank.have[0][k].max(0.3 * self.bank.have[1][k]);
        }
        n + more
    }
}
