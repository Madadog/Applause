//! **Two chips that spoke in pieces**.
//!
//! The General Instrument SP0256 (1981) holds six resonances in a row, twelve
//! poles, run at ten thousand samples a second and set anew at the beginning of
//! a cycle, with eight-bit numbers off a list that is finer the sharper the
//! resonance. With the AL2 memory it said fifty-nine *allophones*, each a short
//! recording of its own: nothing in one knows what the next will be, and the
//! joins are heard. The list of the numbers is the data sheet's of the SP0250,
//! the same filter on its own.
//!
//! The Votrax SC-01 (1980, R. Gagnon's design) is analogue: one set of four-bit
//! numbers for each of sixty-four *phonemes*, filters of switched capacitors,
//! and everything creeping an eighth of the way to its new place at every tick,
//! which joins the sounds up whether they like it or not. A cycle of its voice is
//! a ladder of nine steps. How it is put together is described in MAME's
//! `votrax.cpp` (BSD-3-Clause, O. Galibert), read from the silicon; none of what
//! was in its memory is here.

use applause_speech::{voice::OWN, Body, Now, Speaks};

use super::heard::{self, ahead, Heard};
use super::mouth::{self, Frame};
use super::source::{answer, ring, Noise, Ring};

/// The allophone chip's own settings.
pub mod allophone {
    pub const RATE: usize = 0;
    /// How far one sound leans towards the next: nothing, as it was.
    pub const JOINS: usize = 1;
    pub const CODED: usize = 2;
    pub const BITS: usize = 3;
}

const SECTIONS: usize = 6;

/// A number of the filter, less than 1 in size, as near as the list has it: in
/// steps of 8 up to 301, of 4 up to 425, of 2 up to 479 and then every one, all
/// of 512.
fn listed(x: f32) -> f32 {
    let q = (x.abs() * 512.0).min(511.0);
    let q = match q {
        q if q < 305.0 => {
            ((q - 1.0) / 8.0).round().max(0.0) * 8.0 + if q < 1.0 { 0.0 } else { 1.0 }
        }
        q if q < 427.0 => 301.0 + ((q - 301.0) / 4.0).round() * 4.0,
        q if q < 480.0 => 425.0 + ((q - 425.0) / 2.0).round() * 2.0,
        q => q.round(),
    };
    q.copysign(x) / 512.0
}

pub struct Allophones {
    frame: Frame,
    /// `b` and `c` of each section, and what it remembers.
    b: [f32; SECTIONS],
    c: [f32; SECTIONS],
    y: [[f32; 2]; SECTIONS],
    loud: f32,
    voiced: bool,
    /// Samples until the next cycle.
    left: f32,
    noise: Noise,
}

impl Allophones {
    pub fn new(seed: u32) -> Self {
        Self {
            frame: Frame::REST,
            b: [0.0; SECTIONS],
            c: [0.0; SECTIONS],
            y: [[0.0; 2]; SECTIONS],
            loud: 0.0,
            voiced: false,
            left: 0.0,
            noise: Noise::new(seed),
        }
    }

    fn tell(&mut self, now: &Now<'_>, rate: f32) {
        let own = now.own;
        let joins = own[allophone::JOINS];
        let hz = now.hz[0].max(20.0);
        self.frame = mouth::frame_joined(now, joins);
        let f = &self.frame;
        let heard = Heard::under(f, &now.body, hz, 0.5 * rate);
        let top = 0.48 * rate;
        let [voice, hiss] = heard.power(60.0, top, 40);
        self.voiced = voice > 0.6 * hiss;
        let mut poles = [(0.0f32, 0.0f32); SECTIONS];
        if self.voiced || heard.breath > heard.fric {
            let (rings, n) = heard::resonances(f, &now.body, 0.0, top);
            for (p, r) in poles.iter_mut().zip(&rings[..n.min(SECTIONS - 1)]) {
                let (_, b, c) = ring(r.0, r.1, rate);
                *p = (b, c);
            }
            if f.nose > 0.3 {
                let (_, b, c) = ring(heard::nose(f, &now.body).1, 110.0, rate);
                poles[0] = (b, c);
            }
            if self.voiced {
                // A click is as bright at the top as at the bottom: the last
                // section makes a voice of it.
                let pole = |hz: f32| (-std::f32::consts::TAU * hz / rate).exp();
                let (p, q) = (pole(0.8 * hz.min(300.0)), pole(heard::bright(&now.body)));
                poles[SECTIONS - 1] = (p + q, -p * q);
            }
        } else {
            let peaks = heard::peaks(&f.noise, &now.body, 0.45 * rate);
            for (p, peak) in poles.iter_mut().zip(peaks) {
                if peak.2 > 0.0 && peak.0 < 0.449 * rate {
                    let (_, b, c) = ring(peak.0, peak.1, rate);
                    *p = (b, c);
                }
            }
            if poles.iter().all(|p| p.0 == 0.0) {
                let (_, b, c) = ring(0.44 * rate, 900.0, rate);
                poles[0] = (b, c);
            }
        }
        if own[allophone::CODED] > 0.5 {
            poles = poles.map(|(b, c)| (2.0 * listed(0.5 * b), listed(c)));
        }
        // How loud that is, for what was wanted.
        let points = 40;
        let wide = top / points as f32;
        let mut made = 0.0;
        for p in 0..points {
            let w = std::f32::consts::TAU * wide * (p as f32 + 0.5) / rate;
            let y: f32 = poles.iter().map(|p| answer((1.0, p.0, p.1), w)).product();
            made += y * y * wide;
        }
        made *= match self.voiced {
            true => 2.0 * hz / (rate * rate),
            false => 2.0 / (3.0 * rate),
        };
        self.loud = ((voice + hiss) / made.max(1e-20)).sqrt();
        if voice + hiss < 1e-8 {
            self.loud = 0.0;
        }
        if own[allophone::CODED] > 0.5 {
            // Five bits and three of shift.
            let shift = 2f32.powi((self.loud.max(1e-9).log2().floor()) as i32 - 4);
            self.loud = (self.loud / shift).round() * shift;
        }
        for (k, (b, c)) in poles.into_iter().enumerate() {
            (self.b[k], self.c[k]) = (b, c);
        }
    }
}

impl Speaks for Allophones {
    fn rate(&self, _: &Body, own: &[f32; OWN]) -> f32 {
        own[allophone::RATE]
    }

    fn begin(&mut self) {
        self.y = [[0.0; 2]; SECTIONS];
        self.left = 0.0;
        self.loud = 0.0;
    }

    fn speak(&mut self, now: &Now<'_>, out: &mut [f32]) {
        let rate = now.own[allophone::RATE];
        let half = 2f32.powf(now.own[allophone::BITS].clamp(2.0, 16.0) - 1.0);
        let all = out.len().max(1) as f32;
        for (i, out) in out.iter_mut().enumerate() {
            let mut x = 0.0;
            if self.left <= 0.0 {
                let at = i as f32 / all;
                let hz = now.hz[0] + (now.hz[1] - now.hz[0]) * at;
                self.tell(&ahead(now, i as f32 / rate), rate);
                self.left += match self.voiced {
                    true => rate / hz.max(20.0),
                    false => 64.0,
                };
                x = if self.voiced { self.loud } else { 0.0 };
            }
            self.left -= 1.0;
            if !self.voiced {
                x = self.noise.white() * self.loud;
            }
            for k in 0..SECTIONS {
                let [y1, y2] = self.y[k];
                let y = x + self.b[k] * y1 + self.c[k] * y2;
                self.y[k] = [y, y1];
                x = y;
            }
            *out = ((x * half).round() / half).clamp(-1.0, 1.0);
        }
        for y in &mut self.y {
            if y[0].abs() + y[1].abs() < 1e-12 {
                *y = [0.0; 2];
            }
        }
    }

    fn show(&self, to: &mut [f32]) -> usize {
        super::show(&self.frame, self.frame.voice, to)
    }
}

/// The phoneme chip's own settings.
pub mod phoneme {
    pub const RATE: usize = 0;
    /// How fast it creeps, beside the original.
    pub const CREEP: usize = 1;
    /// Places each resonance has; 0 for any.
    pub const PLACES: usize = 2;
    /// Whether it has only four pitches, a small third apart.
    pub const FOUR: usize = 3;
    pub const LADDER: usize = 4;
}

/// A cycle of its voice, an eighth of a millisecond a step or so.
const LADDER: [f32; 9] = [0.0, -0.571, 1.0, 0.857, 0.714, 0.571, 0.429, 0.286, 0.143];

pub struct Phonemes {
    /// What everything creeps to.
    to: Frame,
    frame: Frame,
    due: f32,
    fresh: bool,
    rings: [Ring; 5],
    hiss: [Ring; 2],
    /// Samples into the cycle.
    t: f32,
    noise: Noise,
    voice: f32,
    base: f32,
}

impl Phonemes {
    pub fn new(seed: u32) -> Self {
        Self {
            to: Frame::REST,
            frame: Frame::REST,
            due: 0.0,
            fresh: true,
            rings: Default::default(),
            hiss: Default::default(),
            t: 0.0,
            noise: Noise::new(seed),
            voice: 0.0,
            base: 100.0,
        }
    }
}

/// One of so many places between two frequencies, evenly spread for the ear.
fn place(hz: f32, from: f32, to: f32, places: f32) -> f32 {
    if places < 1.5 {
        return hz;
    }
    let x = ((hz / from).ln() / (to / from).ln()).clamp(0.0, 1.0);
    from * (to / from).powf((x * (places - 1.0)).round() / (places - 1.0))
}

impl Speaks for Phonemes {
    fn rate(&self, _: &Body, own: &[f32; OWN]) -> f32 {
        own[phoneme::RATE]
    }

    fn begin(&mut self) {
        self.fresh = true;
        self.due = 0.0;
        self.rings.iter_mut().for_each(Ring::clear);
        self.hiss.iter_mut().for_each(Ring::clear);
        (self.to, self.frame) = (Frame::REST, Frame::REST);
        self.t = 0.0;
        self.voice = 0.0;
    }

    fn speak(&mut self, now: &Now<'_>, out: &mut [f32]) {
        let own = now.own;
        let rate = own[phoneme::RATE];
        let n = out.len();
        self.due -= n as f32 / rate;
        // It ticks some two hundred times a second.
        let mut ticks = 0;
        while self.due <= 0.0 && ticks < 4 {
            self.due += 0.0048;
            ticks += 1;
        }
        self.due = self.due.max(0.0);
        if ticks > 0 {
            let mut to = mouth::frame_joined(now, 0.0);
            let size = 1.0 / now.body.size.clamp(0.4, 2.5);
            let places = own[phoneme::PLACES];
            to.f[0] = place(to.f[0] * size, 200.0 * size, 950.0 * size, places);
            to.f[1] = place(to.f[1] * size, 560.0 * size, 2500.0 * size, places);
            to.f[2] = place(to.f[2] * size, 1400.0 * size, 3200.0 * size, places);
            if to.is_silent() {
                // Nothing moves while nothing is heard.
                (to.f, to.b) = (self.frame.f, self.frame.b);
            }
            self.to = to;
            let f = &mut self.frame;
            if self.fresh {
                *f = to;
                (f.voice, f.breath, f.hiss) = (0.0, 0.0, 0.0);
                self.fresh = false;
            }
            for _ in 0..ticks {
                let by = (0.125 * own[phoneme::CREEP]).clamp(0.01, 1.0);
                let creep = |is: &mut f32, to: f32, by: f32| *is += (to - *is) * by;
                for k in 0..3 {
                    creep(&mut f.f[k], to.f[k], by);
                    creep(&mut f.b[k], to.b[k], by);
                }
                creep(&mut f.nose, to.nose, by);
                // Loudness has no time to lose.
                let by = (2.5 * by).min(1.0);
                creep(&mut f.voice, to.voice, by);
                creep(&mut f.breath, to.breath, by);
                let by_hiss = if to.hiss > f.hiss {
                    1.0
                } else {
                    (2.0 * by).min(1.0)
                };
                creep(&mut f.hiss, to.hiss, by_hiss);
                creep(&mut f.dull, to.dull, by);
            }
            if to.hiss > 0.0 {
                f.noise = to.noise;
            }
            f.lips = to.lips;
            for k in 0..3 {
                self.rings[k].tune(f.f[k], f.b[k] * 1.2, rate);
            }
            self.rings[3].tune(3400.0 * size, 250.0, rate);
            let (_, pole) = heard::nose(f, &now.body);
            self.rings[4].tune(pole, 120.0, rate);
            // The hiss has one filter, and some of it goes through the throat.
            let mut peaks = heard::peaks(&f.noise, &now.body, 0.45 * rate);
            peaks.sort_by(|a, b| b.2.total_cmp(&a.2));
            for (r, p) in self.hiss.iter_mut().zip(peaks) {
                r.tune_band(p.0, 1.5 * p.1.max(100.0), rate);
                r.a *= p.2 * 1.2;
            }
        }
        let f = &self.frame;
        let [voice, breath, hiss] = heard::through(f, &now.body);
        let mut hz = now.hz[1].max(20.0);
        if own[phoneme::FOUR] > 0.5 {
            // Four of them, a small third apart, from the pitch it began at.
            if now.at == 0 && now.into < 0.01 || (hz / self.base).log2().abs() > 0.6 {
                self.base = hz;
            }
            let k = (12.0 * (hz / self.base).log2() / 3.0)
                .round()
                .clamp(-2.0, 1.0);
            hz = self.base * 2f32.powf(k / 4.0);
        }
        let period = rate / hz;
        let step = rate / 5000.0 * own[phoneme::LADDER].max(0.1);
        let dull = 1.0 - (-std::f32::consts::TAU * (heard::dull(f) / rate).min(0.45)).exp();
        let white = heard::dense(rate);
        let mut low = self.voice;
        for out in out {
            let at = (self.t / step) as usize;
            // The steps of the ladder, each as much of a sample as it lasts.
            let x = LADDER.get(at).copied().unwrap_or(0.0);
            self.t += 1.0;
            if self.t >= period {
                self.t = (self.t - period).min(1.0);
            }
            let mut y = (x - 0.38) * 0.42 * voice;
            low += (y - low) * dull;
            y = if f.dull > 0.05 { low } else { y };
            let noise = self.noise.white() * white;
            y += noise * breath * 0.3;
            if f.nose > 0.3 {
                y = y * (1.0 - f.nose) + self.rings[4].run(y) * f.nose;
            }
            for r in &mut self.rings[..4] {
                y = r.run(y);
            }
            let mut h = noise * f.noise.flat * 1.6;
            for r in &mut self.hiss {
                h += r.run(noise);
            }
            *out = 0.9 * y + 0.5 * hiss * h;
        }
        self.voice = if low.abs() < 1e-12 { 0.0 } else { low };
        self.rings.iter_mut().for_each(Ring::settle);
        self.hiss.iter_mut().for_each(Ring::settle);
    }

    fn show(&self, to: &mut [f32]) -> usize {
        super::show(&self.frame, self.frame.voice, to)
    }
}
