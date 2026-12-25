//! **Voices drawn as waves**: the calculator that spoke, the home computer that
//! did without a chip, and the grains of a song.
//!
//! *The S14001A* (Telesensory Systems, 1975: a calculator for the blind, and
//! then arcade games) plays a waveform of two bits a sample, each saying by how
//! much the next of sixteen levels is higher or lower. To need so few of them,
//! F. S. Mozer (US patents 4,214,125 and 4,433,210) turned the phases of every
//! harmonic until the cycle was the same backwards as forwards and hardly there
//! in one half: a quarter of it is stored, played, played backwards, and then
//! there is silence for half a cycle; and each is used several times over.
//!
//! *Software like that of 1982* on a home computer has three oscillators, two
//! sines and a square, at the three resonances, with sixteen loudnesses each,
//! started over at every cycle of the voice and added up for four bits. That is
//! all it took to be understood, with a little good will. (Written from what is
//! said about such programs; no code or table of any is in here.)
//!
//! *FOF*, the grains of X. Rodet's CHANT (IRCAM; "Time-domain formant-wave-
//! function synthesis", Computer Music Journal 8, 1984), start a small dying
//! wave for each resonance in every cycle, and how gently it starts is how wide
//! the foot of the resonance is. It was made to sing.

use std::f32::consts::{PI, TAU};

use applause_speech::{voice::OWN, Body, Now, Speaks};

use super::heard::{self, ahead, dense, Heard, Looks};
use super::source::{Noise, Ring};

/// The calculator's own settings.
pub mod mozer {
    pub const RATE: usize = 0;
    /// How many times each cycle is used.
    pub const TIMES: usize = 1;
    /// How much of it is silence.
    pub const SILENT: usize = 2;
    /// Whether it is stored in two bits a sample.
    pub const DELTA: usize = 3;
}

const QUARTER: usize = 400;
/// By how much two bits change the level, after the two before them.
const STEP: [[i32; 4]; 4] = [[-3, -1, 0, 1], [-3, -1, 0, 1], [-1, 0, 1, 3], [-1, 0, 1, 3]];
/// What is stored is brighter than what is heard, and the two resistors and the
/// capacitor after the chip put that right, and take the rattle of the bits with
/// it: hertz.
const AFTER: f32 = 700.0;
const PARTIALS: usize = 64;

pub struct Mozer {
    looks: Looks,
    wave: [f32; QUARTER],
    /// Samples of a quarter there are, how far into the cycle it is and how long
    /// that is.
    quarter: usize,
    at: f32,
    period: f32,
    times: u32,
    voiced: bool,
    level: i32,
    hiss: [Ring; 3],
    loud: f32,
    last: usize,
    ways: Box<[[u8; 64]; QUARTER]>,
    out: f32,
    rms: f32,
    noise: Noise,
}

impl Mozer {
    pub fn new(seed: u32) -> Self {
        Self {
            looks: Looks::new(),
            wave: [0.0; QUARTER],
            quarter: 1,
            at: 0.0,
            period: 0.0,
            times: 0,
            voiced: true,
            level: 7,
            hiss: Default::default(),
            loud: 0.0,
            last: 2,
            ways: Box::new([[0; 64]; QUARTER]),
            out: 0.0,
            rms: 0.0,
            noise: Noise::new(seed),
        }
    }

    /// Two bits for the next sample: by how much the level of sixteen goes up or
    /// down, further if it goes on the way it went before.
    fn delta(&mut self, want: f32) -> f32 {
        let to = 7.0 + 8.0 * want;
        let off = |d: i32| ((self.level + d) as f32 - to).abs();
        let best = (0..4)
            .min_by(|a, b| off(STEP[self.last][*a]).total_cmp(&off(STEP[self.last][*b])))
            .unwrap_or(1);
        self.level = (self.level + STEP[self.last][best]).clamp(0, 15);
        self.last = best;
        (self.level as f32 - 7.0) / 8.0
    }

    /// The stored quarter in two bits a sample, as near to what it was as any
    /// row of them can be.
    fn store(&mut self) {
        const STATES: usize = 64;
        let n = self.quarter;
        // The level and the last step are one state: the best way to each.
        let mut cost = [f32::MAX; STATES];
        cost[7 * 4 + 2] = 0.0;
        for (i, w) in self.wave[..n].iter().enumerate() {
            let to = 7.0 + 8.0 * w;
            let mut next = [f32::MAX; STATES];
            let from = &mut self.ways[i];
            for (s, c) in cost.iter().enumerate().filter(|c| *c.1 < f32::MAX) {
                for (d, by) in STEP[s & 3].iter().enumerate() {
                    let level = ((s >> 2) as i32 + by).clamp(0, 15);
                    let c = c + (level as f32 - to).powi(2);
                    let at = level as usize * 4 + d;
                    if c < next[at] {
                        next[at] = c;
                        from[at] = s as u8;
                    }
                }
            }
            cost = next;
        }
        let best = (0..STATES).min_by(|a, b| cost[*a].total_cmp(&cost[*b]));
        let mut at = best.unwrap_or(0);
        for i in (0..n).rev() {
            self.wave[i] = ((at >> 2) as f32 - 7.0) / 8.0;
            at = usize::from(self.ways[i][at]);
        }
    }

    /// Draw the next cycle: every harmonic as a cosine about the middle of its
    /// loud half, so that it is the same from there in both directions.
    fn draw(&mut self, now: &Now<'_>, rate: f32) {
        self.looks.look(now, 1.0, 0.0);
        let hz = now.hz[0].clamp(20.0, 0.2 * rate);
        self.period = rate / hz;
        let heard = Heard::new(&self.looks.frame, &now.body, hz);
        let [voice, noise] = heard.power(60.0, 0.48 * rate, 32);
        self.voiced = voice > 0.6 * noise;
        if !self.voiced {
            self.loud = (20.0 * noise.sqrt()).min(1.0).sqrt();
            if noise < 1e-8 {
                self.loud = 0.0;
            }
            let peaks = heard::peaks(&self.looks.frame.noise, &now.body, 0.45 * rate);
            if heard.fric > heard.breath {
                for (r, p) in self.hiss.iter_mut().zip(peaks) {
                    r.tune_band(p.0, p.1, rate);
                    let bright = (p.0 / AFTER).hypot(1.0);
                    r.a *= p.2 * 0.5 * heard.fric * dense(rate) * bright;
                }
            } else {
                let (rings, _) = heard::resonances(&self.looks.frame, &now.body, 0.0, 0.48 * rate);
                for (r, p) in self.hiss.iter_mut().zip(rings) {
                    r.tune_band(p.0, p.1, rate);
                    let bright = (p.0 / AFTER).hypot(1.0);
                    r.a *= heard.noisy(p.0) * 0.6 * (100.0 / p.1).min(1.0) * dense(rate) * bright;
                }
            }
            self.period = 128.0;
            return;
        }
        let silent = now.own[mozer::SILENT].clamp(0.0, 0.9);
        let half = 0.5 * (1.0 - silent) * self.period;
        self.quarter = (half as usize).clamp(1, QUARTER);
        self.wave[..self.quarter].fill(0.0);
        let many = ((0.48 * rate / hz) as usize).min(PARTIALS);
        let f = self.looks.frame.f;
        let size = now.body.size;
        for k in 1..=many {
            let at = hz * k as f32;
            // Up for one resonance and down for the next: the same backwards,
            // and not all of them on one heap.
            let side = match at * size {
                x if x < 0.5 * (f[0] + f[1]) => 1.0,
                x if x < 0.5 * (f[1] + f[2]) => -1.0,
                x if x < 3000.0 => 1.0,
                _ => -1.0,
            };
            let loud = side * heard.voiced(at) * hz / (PI * at) * (at / AFTER).hypot(1.0);
            // By a wheel: no cosine for every point.
            let (s, c) = (TAU * k as f32 / self.period).sin_cos();
            let (s0, c0) = (0.5 * TAU * k as f32 / self.period).sin_cos();
            let (mut x, mut y) = (c0 * loud, s0 * loud);
            for w in &mut self.wave[..self.quarter] {
                *w += x;
                (x, y) = (x * c - y * s, x * s + y * c);
            }
        }
        // Down to nothing where the silence begins, and as loud as sixteen
        // levels have room for.
        let q = self.quarter as f32;
        let wave = &mut self.wave[..self.quarter];
        let most = wave.iter().fold(0.0f32, |m, w| m.max(w.abs()));
        // What is quiet is not let be so quiet that nothing is left of it.
        let fits = 0.9 * most.min(1.0).sqrt() / most.max(1e-6);
        for (n, w) in wave.iter_mut().enumerate() {
            *w *= (1.0 - (n as f32 / q).powi(4)) * fits;
        }
        if now.own[mozer::DELTA] > 0.5 {
            self.store();
        }
    }
}

impl Speaks for Mozer {
    fn rate(&self, _: &Body, own: &[f32; OWN]) -> f32 {
        own[mozer::RATE]
    }

    fn begin(&mut self) {
        self.looks.begin();
        self.at = 0.0;
        self.period = 0.0;
        self.times = 0;
        self.level = 7;
        self.last = 2;
        self.hiss.iter_mut().for_each(Ring::clear);
    }

    fn speak(&mut self, now: &Now<'_>, out: &mut [f32]) {
        let rate = now.own[mozer::RATE];
        let delta = now.own[mozer::DELTA] > 0.5;
        let after = 1.0 - (-TAU * AFTER / rate).exp();
        for (i, out) in out.iter_mut().enumerate() {
            if self.at >= self.period {
                self.at = (self.at - self.period).clamp(0.0, 1.0);
                if self.times == 0 {
                    self.draw(&ahead(now, i as f32 / rate), rate);
                    self.times = match self.voiced {
                        true => now.own[mozer::TIMES].max(1.0) as u32,
                        false => 1,
                    };
                } else {
                    self.period = rate / now.hz[0].clamp(20.0, 0.2 * rate);
                }
                self.times -= 1;
                (self.level, self.last) = (7, 2);
            }
            let k = self.at as usize;
            self.at += 1.0;
            let y = if self.voiced {
                // The quarter that is stored, backwards and then forwards.
                let q = self.quarter;
                match k {
                    k if k < q => self.wave[q - 1 - k],
                    k if k < 2 * q => self.wave[k - q],
                    _ => 0.0,
                }
            } else {
                let x = self.noise.white() * self.loud;
                let want: f32 = self.hiss.iter_mut().map(|r| r.run(x)).sum();
                match delta {
                    // As much as two bits can follow so high up.
                    true => {
                        self.rms += (want * want - self.rms) * 0.01;
                        let loud = self.loud * 0.28 / self.rms.sqrt().max(1e-4);
                        self.delta(want * loud)
                    }
                    false => want.clamp(-1.0, 1.0),
                }
            };
            self.out += (y - self.out) * after;
            *out = self.out;
        }
        self.out = if self.out.abs() < 1e-9 { 0.0 } else { self.out };
        self.hiss.iter_mut().for_each(Ring::settle);
    }

    fn show(&self, to: &mut [f32]) -> usize {
        super::show(&self.looks.frame, self.looks.frame.voice, to)
    }
}

/// The home computer's own settings.
pub mod home {
    pub const RATE: usize = 0;
    pub const FRAMES: usize = 1;
    pub const BITS: usize = 2;
    /// What the third one is: 0 a square, 1 a sine.
    pub const THIRD: usize = 3;
    /// Whether every cycle starts them over.
    pub const OVER: usize = 4;
    /// Whether a hiss is one bit.
    pub const BIT: usize = 5;
}

pub struct Home {
    looks: Looks,
    noise: Noise,
    t: [f32; 3],
    f: [f32; 3],
    loud: [f32; 3],
    hiss: [Ring; 3],
    fric: f32,
    beat: f32,
}

impl Home {
    pub fn new(seed: u32) -> Self {
        Self {
            looks: Looks::new(),
            noise: Noise::new(seed),
            t: [0.0; 3],
            f: [500.0, 1500.0, 2500.0],
            loud: [0.0; 3],
            hiss: Default::default(),
            fric: 0.0,
            beat: 0.0,
        }
    }
}

impl Speaks for Home {
    fn rate(&self, _: &Body, own: &[f32; OWN]) -> f32 {
        own[home::RATE]
    }

    fn begin(&mut self) {
        self.looks.begin();
        self.loud = [0.0; 3];
        self.fric = 0.0;
        self.t = [0.0; 3];
        self.beat = 0.0;
        self.hiss.iter_mut().for_each(Ring::clear);
    }

    fn speak(&mut self, now: &Now<'_>, out: &mut [f32]) {
        let own = now.own;
        let rate = own[home::RATE];
        let n = out.len() as f32;
        if self
            .looks
            .look(now, n / rate, 1.0 / own[home::FRAMES].max(1.0))
        {
            let f = &self.looks.frame;
            let heard = Heard::new(f, &now.body, now.hz[1]);
            let (rings, _) = heard::resonances(f, &now.body, 0.0, 1e5);
            for k in 0..3 {
                self.f[k] = rings[k].0.min(0.45 * rate);
                // How high the peak stands, and the sines have to do for all of
                // it.
                let at = self.f[k].max(80.0);
                let loud = heard.voiced(at) * 120.0 / (PI * at) * 2.2
                    + heard.breath * heard.noisy(at) * 0.35;
                // Sixteen of them, and not evenly spread.
                // What is quiet would be lost in four bits, so it is not let be
                // as quiet as it was.
                self.loud[k] = (15.0 * (loud * 1.2).min(1.0).powf(0.6)).round() / 15.0;
            }
            self.fric = heard.fric.max(0.0);
            for (r, p) in self
                .hiss
                .iter_mut()
                .zip(heard::peaks(&f.noise, &now.body, 0.45 * rate))
            {
                r.tune_band(p.0, p.1, rate);
                r.a *= p.2;
            }
        }
        let half = 2f32.powf(own[home::BITS].clamp(1.0, 16.0) - 1.0);
        let square = own[home::THIRD] < 0.5;
        let over = own[home::OVER] > 0.5;
        let bit = own[home::BIT] > 0.5;
        let whisper = now.body.whisper;
        for (i, out) in out.iter_mut().enumerate() {
            let hz = now.hz[0] + (now.hz[1] - now.hz[0]) * i as f32 / n;
            self.beat += hz / rate;
            if self.beat >= 1.0 {
                self.beat -= 1.0;
                if over {
                    self.t = [0.0; 3];
                }
            }
            // The wave of a cycle dies away towards its end.
            let dies = if over { 1.0 - 0.75 * self.beat } else { 1.0 };
            let mut y = 0.0;
            for k in 0..3 {
                let s = match square && k == 2 {
                    true => 1.0 - 2.0 * f32::from(u8::from(self.t[k] >= 0.5)),
                    false => (TAU * self.t[k]).sin(),
                };
                y += s * self.loud[k] * if k == 2 { 0.6 } else { 1.0 };
                self.t[k] = (self.t[k] + self.f[k] / rate).fract();
            }
            y *= dies * (1.0 - 0.6 * whisper);
            if self.fric > 0.0 {
                let x = self.noise.white();
                let h: f32 = self.hiss.iter_mut().map(|r| r.run(x)).sum();
                y += self.fric
                    * match bit {
                        true => 0.35 * h.signum(),
                        false => 0.5 * h,
                    };
            }
            *out = 0.55 * ((y * half).round() / half).clamp(-1.0, 1.0);
        }
        self.hiss.iter_mut().for_each(Ring::settle);
    }

    fn show(&self, to: &mut [f32]) -> usize {
        super::show(&self.looks.frame, self.loud[0], to)
    }
}

/// The grains' own settings.
pub mod grains {
    pub const RATE: usize = 0;
    /// How many resonances there are.
    pub const MANY: usize = 1;
    /// Seconds a grain takes to begin.
    pub const FOOT: usize = 2;
    /// How long it goes on, beside what the throat would have.
    pub const LONG: usize = 3;
    /// How much quieter every other one is: an octave down, when it is gone.
    pub const OCTAVE: usize = 4;
    pub const RING: usize = 5;
}

const GRAINS: usize = 8;

pub struct Grains {
    looks: Looks,
    noise: Noise,
    rings: [Ring; GRAINS],
    hiss: [Ring; 3],
    loud: [f32; GRAINS],
    /// Seconds into the cycle, and whether this is one of the others.
    t: f32,
    odd: bool,
    /// Where each wave is while it is being pushed.
    turn: [(f32, f32); GRAINS],
    breath: f32,
    fric: f32,
}

impl Grains {
    pub fn new(seed: u32) -> Self {
        Self {
            looks: Looks::new(),
            noise: Noise::new(seed),
            rings: Default::default(),
            hiss: Default::default(),
            loud: [0.0; GRAINS],
            t: 1.0,
            odd: false,
            turn: [(1.0, 0.0); GRAINS],
            breath: 0.0,
            fric: 0.0,
        }
    }
}

impl Speaks for Grains {
    fn rate(&self, _: &Body, own: &[f32; OWN]) -> f32 {
        own[grains::RATE]
    }

    fn begin(&mut self) {
        self.looks.begin();
        self.rings.iter_mut().for_each(Ring::clear);
        self.hiss.iter_mut().for_each(Ring::clear);
        self.loud = [0.0; GRAINS];
        self.t = 1.0;
        (self.breath, self.fric) = (0.0, 0.0);
    }

    fn speak(&mut self, now: &Now<'_>, out: &mut [f32]) {
        let own = now.own;
        let rate = own[grains::RATE];
        let n = out.len() as f32;
        self.looks.look(now, n / rate, 0.0);
        let f = &self.looks.frame;
        let many = (own[grains::MANY] as usize).clamp(1, GRAINS);
        let hz = now.hz[1].max(10.0);
        let heard = Heard::new(f, &now.body, hz);
        let (rings, have) = heard::resonances(f, &now.body, own[grains::RING], 0.46 * rate);
        let mut loud = [0.0; GRAINS];
        let long = own[grains::LONG].max(0.05);
        // No longer than a cycle: one at a time.
        let foot = own[grains::FOOT].clamp(0.0001, 0.02).min(0.95 / hz);
        let mut turn = [(1.0, 0.0); GRAINS];
        for k in 0..many.min(have) {
            let (at, wide) = rings[k];
            self.rings[k].tune_band(at, (wide / long).max(8.0), rate);
            let w = TAU * at / rate;
            turn[k] = (w.cos(), w.sin());
            // One push in every cycle, half of it at this frequency; as loud as
            // the throat would have it there.
            let r = &self.rings[k];
            let peak = super::source::answer((r.a, r.b, r.c), w);
            let want = heard.voiced(at) * hz / (PI * at);
            loud[k] = want * rate / hz / peak.max(1e-6);
        }
        let breath = heard.breath;
        for (r, p) in self
            .hiss
            .iter_mut()
            .zip(heard::peaks(&f.noise, &now.body, 0.45 * rate))
        {
            r.tune_band(p.0, p.1, rate);
            r.a *= p.2;
        }
        let by = 1.0 / n;
        let white = dense(rate);
        let step: [f32; GRAINS] = std::array::from_fn(|k| (loud[k] - self.loud[k]) * by);
        let (breath_by, fric_by) = ((breath - self.breath) * by, (heard.fric - self.fric) * by);
        let quiet = 1.0 - own[grains::OCTAVE].clamp(0.0, 1.0);
        for (i, out) in out.iter_mut().enumerate() {
            let hz = (now.hz[0] + (now.hz[1] - now.hz[0]) * i as f32 * by).max(10.0);
            self.t += 1.0 / rate;
            if self.t * hz >= 1.0 {
                self.t = (self.t - 1.0 / hz).min(1.0 / rate);
                self.odd = !self.odd;
                // Each begins where its wave is at its top, as far before this
                // sample as the cycle began.
                for k in 0..many.min(have) {
                    let w = TAU * rings[k].0 * (self.t - 0.5 * foot);
                    (self.turn[k].1, self.turn[k].0) = w.sin_cos();
                }
            }
            let x = match self.t < foot {
                true => (1.0 - (TAU * self.t / foot).cos()) / (foot * rate),
                false => 0.0,
            };
            let x = if self.odd { x * quiet } else { x };
            self.breath += breath_by;
            self.fric += fric_by;
            let air = self.noise.white() * white;
            let mut y = 0.0;
            for k in 0..many {
                self.loud[k] += step[k];
                let side = if k & 1 == 0 { 1.0 } else { -1.0 };
                let mut push = 0.05 * air * self.breath;
                if x != 0.0 {
                    let (re, im) = self.turn[k];
                    push += x * re * self.loud[k];
                    let (c, s) = turn[k];
                    self.turn[k] = (re * c - im * s, re * s + im * c);
                }
                y += side * self.rings[k].run(push);
            }
            let air = air * self.fric;
            let mut h = air * f.noise.flat * 1.6;
            for r in &mut self.hiss {
                h += r.run(air);
            }
            *out = y + 0.5 * h;
        }
        self.rings.iter_mut().for_each(Ring::settle);
        self.hiss.iter_mut().for_each(Ring::settle);
    }

    fn show(&self, to: &mut [f32]) -> usize {
        super::show(&self.looks.frame, self.looks.frame.voice, to)
    }
}
