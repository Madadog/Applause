//! **Painted speech**: the Pattern Playback of Haskins Laboratories, and three
//! whistles.
//!
//! The Pattern Playback (F. S. Cooper, A. M. Liberman and J. M. Borst, "The
//! interconversion of audible and visible patterns as a basis for research in
//! the perception of speech", PNAS 37, 1951) shone fifty beams of light, each
//! chopped at a harmonic of 120 hertz by a turning wheel, on a spectrogram that
//! was photographed or painted on a belt. What the belt sent back was turned to
//! sound. So it speaks at one pitch, in bars of white paint, and its hisses are
//! speckles.
//!
//! In R. E. Remez, P. E. Rubin, D. B. Pisoni and T. D. Carrell, "Speech
//! perception without traditional speech cues", Science 212 (1981), three sines
//! go where the resonances go, and nothing else is left of the voice. It can be
//! understood, once one has been told that it is speech.

use std::f32::consts::{PI, TAU};

use applause_speech::{voice::OWN, Body, Now, Speaks};

use super::heard::{self, Heard, Looks};
use super::source::Noise;

/// The Pattern Playback's own settings.
pub mod own {
    /// Whether the wheel turns at its own speed or at the note's.
    pub const TONE: usize = 0;
    pub const HZ: usize = 1;
    pub const HARMONICS: usize = 2;
    /// 0: photographed. 1: painted in bars.
    pub const PAINT: usize = 3;
    /// Hertz.
    pub const BRUSH: usize = 4;
    /// Looks a second: how fine the belt is.
    pub const BELT: usize = 5;
}

const MOST: usize = 64;

pub struct Playback {
    looks: Looks,
    noise: Noise,
    /// Every harmonic as a turning arrow.
    re: [f32; MOST],
    im: [f32; MOST],
    have: [f32; MOST],
    want: [f32; MOST],
}

impl Playback {
    pub fn new(seed: u32) -> Self {
        // All from different places, or the wheel would be one click a turn.
        let at = |k: usize| TAU * (k * k) as f32 / 101.0;
        Self {
            looks: Looks::new(),
            noise: Noise::new(seed),
            re: std::array::from_fn(|k| at(k).cos()),
            im: std::array::from_fn(|k| at(k).sin()),
            have: [0.0; MOST],
            want: [0.0; MOST],
        }
    }
}

impl Speaks for Playback {
    fn rate(&self, _: &Body, _: &[f32; OWN]) -> f32 {
        16_000.0
    }

    fn begin(&mut self) {
        self.looks.begin();
        self.have = [0.0; MOST];
        self.want = [0.0; MOST];
    }

    fn speak(&mut self, now: &Now<'_>, out: &mut [f32]) {
        let rate = 16_000.0;
        let n = out.len();
        let own = now.own;
        let hz = match own[own::TONE] > 0.5 {
            true => now.hz[1],
            false => own[own::HZ],
        }
        .max(20.0);
        let many = (own[own::HARMONICS] as usize).clamp(1, MOST);
        let many = many.min((0.47 * rate / hz) as usize).max(1);
        if self
            .looks
            .look(now, n as f32 / rate, 1.0 / own[own::BELT].max(1.0))
        {
            let heard = Heard::new(&self.looks.frame, &now.body, hz);
            let f = &self.looks.frame;
            let (rings, _) = heard::resonances(f, &now.body, 0.0, 8000.0);
            let brush = own[own::BRUSH].max(0.6 * hz);
            for k in 0..MOST {
                let at = hz * (k + 1) as f32;
                self.want[k] = 0.0;
                if k >= many {
                    continue;
                }
                let step = hz / (PI * at);
                let photo = heard.voiced(at) * step;
                let voice = match own[own::PAINT] {
                    p if p > 0.0 && heard.voice > 1e-3 => {
                        // One bar for each resonance, as thick as the brush.
                        let bar = |f: f32, loud: f32| {
                            let off = ((at - f).abs() / (0.5 * brush)).min(2.0);
                            loud * (1.5 - off).clamp(0.0, 1.0)
                        };
                        let loud = [1.0, 0.75, 0.45].map(|l| l * 0.16 * heard.voice);
                        let mut bars = 0.0f32;
                        for ((f, _), l) in rings.iter().zip(loud) {
                            bars = bars.max(bar(*f, l));
                        }
                        photo + (bars - photo) * p
                    }
                    _ => photo,
                };
                // What is in the hiss between this harmonic and the next, as
                // speckles: it is there or it is not.
                let hiss = heard.noisy(at) * (2.0 * hz * 2.0 / (3.0 * 22_050.0)).sqrt();
                let there = self.noise.white() > 0.0;
                let hiss = if there { hiss * 1.41 } else { 0.0 };
                self.want[k] = (voice * voice + hiss * hiss).sqrt();
            }
        }
        // The arrows turn, all at once.
        let (mut co, mut si) = ([0.0; MOST], [0.0; MOST]);
        for k in 0..many {
            (si[k], co[k]) = (TAU * hz * (k + 1) as f32 / rate).sin_cos();
        }
        // Light through a slit is never switched at once.
        let near = (1.0 - (-(n as f32) / (0.003 * rate)).exp()) / n as f32;
        let step: [f32; MOST] = std::array::from_fn(|k| (self.want[k] - self.have[k]) * near);
        for out in out {
            let mut lanes = [0.0f32; 8];
            for at in (0..MOST).step_by(8) {
                if at >= many {
                    break;
                }
                for k in at..at + 8 {
                    let (re, im) = (self.re[k], self.im[k]);
                    self.re[k] = re * co[k] - im * si[k];
                    self.im[k] = re * si[k] + im * co[k];
                    self.have[k] += step[k];
                    lanes[k - at] += self.im[k] * self.have[k];
                }
            }
            *out = lanes.iter().sum();
        }
        for k in 0..MOST {
            if k < many {
                // Rounding makes them longer or shorter in the end.
                let long = 1.5 - 0.5 * (self.re[k].powi(2) + self.im[k].powi(2));
                self.re[k] *= long;
                self.im[k] *= long;
            } else {
                self.have[k] = 0.0;
                let at = TAU * (k * k) as f32 / 101.0;
                (self.im[k], self.re[k]) = at.sin_cos();
            }
        }
    }

    fn show(&self, to: &mut [f32]) -> usize {
        let n = super::show(&self.looks.frame, self.looks.frame.voice, to);
        let more = 28.min(to.len().saturating_sub(n));
        for k in 0..more {
            to[n + k] = self.have[2 * k].max(self.have[2 * k + 1]) * 4.0;
        }
        n + more
    }
}

/// The whistles' own settings.
pub mod whistle {
    pub const MANY: usize = 0;
    pub const WAVE: usize = 1;
    /// How far they are cut up into the cycles of a voice.
    pub const CUT: usize = 2;
    pub const FRAMES: usize = 3;
}

const WHISTLES: usize = 5;

pub struct Whistles {
    looks: Looks,
    t: [f32; WHISTLES],
    hz: [f32; WHISTLES],
    loud: [f32; WHISTLES],
    beat: f32,
}

impl Default for Whistles {
    fn default() -> Self {
        Self::new()
    }
}

impl Whistles {
    pub fn new() -> Self {
        Self {
            looks: Looks::new(),
            t: [0.0; WHISTLES],
            hz: [0.0; WHISTLES],
            loud: [0.0; WHISTLES],
            beat: 0.0,
        }
    }
}

impl Speaks for Whistles {
    fn rate(&self, _: &Body, _: &[f32; OWN]) -> f32 {
        24_000.0
    }

    fn begin(&mut self) {
        self.looks.begin();
        self.loud = [0.0; WHISTLES];
        self.hz = [0.0; WHISTLES];
        self.beat = 0.0;
    }

    fn speak(&mut self, now: &Now<'_>, out: &mut [f32]) {
        let rate = 24_000.0;
        let n = out.len() as f32;
        let own = now.own;
        let every = match own[whistle::FRAMES] {
            f if f >= 1.0 => 1.0 / f,
            _ => 0.0,
        };
        let new = self.looks.look(now, n / rate, every);
        let many = (own[whistle::MANY] as usize).clamp(1, WHISTLES);
        let (mut to, mut loud) = (self.hz, self.loud);
        if new || every == 0.0 {
            let f = &self.looks.frame;
            let heard = Heard::new(f, &now.body, now.hz[1]);
            let (rings, _) = heard::resonances(f, &now.body, 0.0, 10_000.0);
            for k in 0..many {
                let hz = rings[k].0;
                to[k] = hz;
                loud[k] =
                    (heard.voiced(hz) * 150.0 / (PI * hz) * 1.6).hypot(heard.noisy(hz) * 0.12);
            }
            // The highest one does the hissing too.
            if heard.fric > 0.02 && many > 1 {
                let peak = heard::peaks(&f.noise, &now.body, 9000.0)
                    .into_iter()
                    .max_by(|a, b| a.2.total_cmp(&b.2));
                if let Some((hz, _, _)) = peak {
                    to[many - 1] = hz;
                    loud[many - 1] = 0.22 * heard.fric;
                }
            }
        }
        loud[many..].fill(0.0);
        let fresh = self.loud.iter().all(|l| *l < 1e-4);
        let by = 1.0 / n;
        let (from, was) = (if fresh { to } else { self.hz }, self.loud);
        let wave = own[whistle::WAVE] as u32;
        let cut = own[whistle::CUT];
        for (i, out) in out.iter_mut().enumerate() {
            let x = i as f32 * by;
            self.beat = (self.beat + now.hz[1] / rate).fract();
            let gate = 1.0 - cut * (0.5 + 0.5 * (TAU * self.beat).cos()).powi(2);
            let mut sum = 0.0;
            for k in 0..many {
                let hz = from[k] + (to[k] - from[k]) * x;
                self.t[k] = (self.t[k] + hz / rate).fract();
                let s = (TAU * self.t[k]).sin();
                let y = match wave {
                    0 => s,
                    // Folded over, once and a half: odd harmonics, and few.
                    _ => (1.8 * s * (1.0 - 0.3 * s * s)).clamp(-1.2, 1.2),
                };
                sum += y * (was[k] + (loud[k] - was[k]) * x);
            }
            *out = 0.5 * sum * gate;
        }
        (self.hz, self.loud) = (to, loud);
    }

    fn show(&self, to: &mut [f32]) -> usize {
        super::show(&self.looks.frame, self.looks.frame.voice, to)
    }
}
