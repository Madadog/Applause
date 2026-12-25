//! **What there is to hear in a mouth**: the loudness of a [`Frame`] at any
//! frequency.
//!
//! The machines after the formant voice were given numbers that somebody had got
//! out of a recording. Here there is none. What an analysis would have found in
//! one is worked out from the resonances themselves, and each machine then
//! takes from it what it had: ten bands, fifty harmonics, ten reflections, four
//! resonances on a list of thirty-two.

use std::f32::consts::PI;

use applause_speech::{Body, Now};

use super::mouth::{self, Frame, Hiss, FORMANTS, PEAKS};
use super::source::{answer, ring};

/// The most resonances a throat is given.
pub const MOST_RINGS: usize = 14;
/// The fourth resonance and those over it.
const HIGH: [(f32, f32); 3] = [(3400.0, 220.0), (4300.0, 260.0), (5200.0, 400.0)];
/// The rate all loudnesses are for.
const RATE: f32 = 22_050.0;

/// The resonances of the throat as it stands: `(hertz, how wide)`, lowest first,
/// up to `top` hertz. `ring` draws the third, fourth and fifth together, which
/// is what carries a singer over an orchestra.
pub fn resonances(
    f: &Frame,
    body: &Body,
    ring: f32,
    top: f32,
) -> ([(f32, f32); MOST_RINGS], usize) {
    let mut out = [(0.0, 0.0); MOST_RINGS];
    let size = 1.0 / body.size.clamp(0.4, 2.5);
    let mut n = 0;
    let mut put = |hz: f32, wide: f32| {
        let hz = hz * size;
        if n < MOST_RINGS && hz < top {
            out[n] = (hz, wide * (0.6 + 0.4 * size));
            n += 1;
        }
    };
    // Breath through open folds is lost down the windpipe.
    let loss = 1.0 + 0.8 * body.breath;
    for k in 0..FORMANTS {
        match k {
            0 => put(f.f[0], f.b[0] * loss),
            2 => put(
                f.f[2] + (2650.0 - f.f[2]) * 0.6 * ring,
                f.b[2] * (1.0 - 0.5 * ring),
            ),
            _ => put(f.f[k], f.b[k]),
        }
    }
    let close = [(2950.0, 110.0), (3350.0, 130.0), (5000.0, 400.0)];
    for ((hz, wide), (hz2, wide2)) in HIGH.into_iter().zip(close) {
        put(hz + (hz2 - hz) * ring, wide + (wide2 - wide) * ring);
    }
    for k in 0..MOST_RINGS {
        put(6200.0 + 1000.0 * k as f32, 600.0 + 100.0 * k as f32);
    }
    (out, n)
}

/// The zero and the pole the nose puts beside the first resonance: `(zero,
/// pole)` in hertz, each a hundred wide.
pub fn nose(f: &Frame, body: &Body) -> (f32, f32) {
    let size = 1.0 / body.size.clamp(0.4, 2.5);
    let pole = 270.0 * size;
    (pole + 260.0 * f.nose * size, pole)
}

/// Where the peaks of a hiss are for a mouth of this size and up to what can be
/// heard of them, and how loud: `(hertz, wide, loud)`.
pub fn peaks(h: &Hiss, body: &Body, top: f32) -> [(f32, f32, f32); PEAKS] {
    let size = 1.0 / body.size.clamp(0.4, 2.5);
    h.peaks.map(|(hz, wide, loud)| {
        let loud = loud * (wide / 300.0).sqrt().recip() * 3.2;
        ((hz * (0.5 + 0.5 * size)).min(top), wide, loud)
    })
}

/// What goes through the throat: voice, breath, and the hiss in front of it.
pub fn through(f: &Frame, body: &Body) -> [f32; 3] {
    let voice = f.voice * (1.0 - body.whisper);
    let breath = f.breath + f.voice * (0.16 * body.breath + 0.75 * body.whisper + 0.004);
    [voice, breath, f.hiss]
}

/// How bright the folds are: hertz over which they fall off twice as fast.
pub fn bright(body: &Body) -> f32 {
    3380.0 * 3f32.powf(body.press) * (1.0 - 0.5 * body.breath)
}

/// How much is left of the treble through a shut mouth: hertz, for two poles.
pub fn dull(f: &Frame) -> f32 {
    8000.0 * (220.0f32 / 8000.0).powf(f.dull)
}

/// How loud a mouth is, at any frequency.
pub struct Heard {
    rings: [(f32, f32, f32); MOST_RINGS],
    n: usize,
    nose: Option<[(f32, f32, f32); 2]>,
    hiss: [((f32, f32, f32), f32); PEAKS],
    flat: f32,
    pub voice: f32,
    pub breath: f32,
    pub fric: f32,
    bright: f32,
    dull: f32,
    hz: f32,
}

impl Heard {
    /// `hz` is the pitch.
    pub fn new(f: &Frame, body: &Body, hz: f32) -> Self {
        Self::under(f, body, hz, 0.5 * RATE)
    }

    /// The same for a machine that has nothing over `top` hertz: what hisses
    /// higher up than that is brought down to where it can be heard, as whoever
    /// made the recordings for one saw to.
    pub fn under(f: &Frame, body: &Body, hz: f32, top: f32) -> Self {
        let (rings, n) = resonances(f, body, 0.0, 0.49 * RATE);
        let [voice, breath, fric] = through(f, body);
        let nose = (f.nose > 0.01).then(|| {
            let (zero, pole) = nose(f, body);
            [ring(zero, 100.0, RATE), ring(pole, 100.0, RATE)]
        });
        Self {
            rings: rings.map(|(f, b)| ring(f, b.max(1.0), RATE)),
            n,
            nose,
            hiss: peaks(&f.noise, body, (0.9 * top).min(0.47 * RATE)).map(|(f, b, loud)| {
                let (_, b, c) = ring(f, b, RATE);
                (((1.0 + c) * 0.5, b, c), loud)
            }),
            flat: f.noise.flat * 1.6,
            voice,
            breath,
            fric,
            bright: bright(body),
            dull: dull(f),
            hz: hz.max(20.0),
        }
    }

    fn throat(&self, hz: f32) -> f32 {
        let w = 2.0 * PI * (hz / RATE).min(0.49);
        let mut y = 1.0;
        for r in &self.rings[..self.n] {
            y *= answer(*r, w);
        }
        if let Some([zero, pole]) = self.nose {
            y *= answer(pole, w) / answer(zero, w).max(1e-3);
        }
        y
    }

    /// The voice, beside what a step down once in every cycle has there, whose
    /// harmonics are as loud as `pitch / (pi * hz)`. At full it is about 1.
    pub fn voiced(&self, hz: f32) -> f32 {
        if self.voice <= 1e-4 {
            return 0.0;
        }
        let x = hz / (0.7 * self.hz);
        let folds = x / (1.0 + x * x).sqrt() / (1.0 + (hz / self.bright).powi(2)).sqrt();
        let dull = 1.0 / (1.0 + (hz / self.dull).powi(2));
        0.42 * self.voice * folds * dull * self.throat(hz)
    }

    /// The breath and the hiss, beside a noise of numbers between -1 and 1 at
    /// 22,050 a second.
    pub fn noisy(&self, hz: f32) -> f32 {
        let mut power = 0.0;
        if self.breath > 1e-4 {
            power += (0.42 * 0.32 * 0.8 * self.breath * self.throat(hz)).powi(2);
        }
        if self.fric > 1e-4 {
            let w = 2.0 * PI * (hz / RATE).min(0.49);
            let mut y = self.flat.powi(2);
            for (r, loud) in self.hiss {
                y += (loud * answer(r, w)).powi(2);
            }
            power += y * (0.5 * self.fric).powi(2);
        }
        power.sqrt()
    }

    /// The power of each between two frequencies: of the voice, and of the
    /// noise.
    pub fn power(&self, from: f32, to: f32, points: usize) -> [f32; 2] {
        let wide = (to - from) / points as f32;
        let mut sum = [0.0; 2];
        for k in 0..points {
            let hz = from + wide * (k as f32 + 0.5);
            sum[0] += self.voiced(hz).powi(2) * self.hz / (2.0 * PI * PI * hz * hz);
            sum[1] += self.noisy(hz).powi(2) * 2.0 / (3.0 * RATE);
        }
        sum.map(|s| s * wide)
    }
}

/// What a noise of numbers between -1 and 1 at `rate` has to be multiplied by to
/// be as dense as one at the rate the loudnesses are for.
pub fn dense(rate: f32) -> f32 {
    (rate / RATE).sqrt()
}

/// The same line a little later.
pub fn ahead<'a>(now: &Now<'a>, by: f32) -> Now<'a> {
    let mut n = *now;
    let mut by = by;
    while by >= n.left && n.at + 1 < n.phones.len() {
        by -= n.left.max(0.0);
        n.at += 1;
        n.into = 0.0;
        n.left = n.phones[n.at].long;
    }
    let by = by.min(n.left.max(0.0));
    n.into += by;
    n.left -= by;
    n
}

/// Looks at the mouth every so often, and keeps what it saw.
pub struct Looks {
    pub frame: Frame,
    due: f32,
}

impl Default for Looks {
    fn default() -> Self {
        Self::new()
    }
}

impl Looks {
    pub fn new() -> Self {
        Self {
            frame: Frame::REST,
            due: 0.0,
        }
    }

    pub fn begin(&mut self) {
        *self = Self::new();
    }

    /// `seconds` is how long this piece lasts, `every` how far apart the looks
    /// are. Whether there is a new one.
    pub fn look(&mut self, now: &Now<'_>, seconds: f32, every: f32) -> bool {
        self.due -= seconds;
        let new = self.due <= 0.0;
        if new {
            self.frame = mouth::frame(now);
            self.due = (self.due + every).max(0.0);
        }
        new
    }
}
