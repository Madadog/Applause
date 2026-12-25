//! **Four resonances on a list**: the Philips (and Signetics) MEA8000 of 1982.
//!
//! A sawtooth or a noise goes through four resonances, one after another, at
//! eight thousand samples a second. A frame is thirty-two bits and lasts eight,
//! sixteen, thirty-two or sixty-four milliseconds, over which everything goes in
//! a straight line to where it is told: the first resonance and the second to
//! one of thirty-two frequencies, the third to one of eight, the fourth stays at
//! 3500 hertz; each has one of four widths, and there are sixteen loudnesses,
//! three decibels apart. The lists are the data sheet's, as they stand in
//! MAME's `mea8000.cpp` (BSD-3-Clause, A. Miné).

use std::f32::consts::PI;

use applause_speech::{voice::OWN, Body, Now, Speaks};

use super::heard::{self, ahead, Heard};
use super::mouth::{self, Frame};
use super::source::{Noise, Ring};
use crate::retro::edge::{Kernel, Line, MOST as PIECE};

/// Its own settings.
pub mod own {
    pub const RATE: usize = 0;
    /// 0 to 3: eight milliseconds, and twice that, and so on.
    pub const LONG: usize = 1;
    /// Whether its numbers are on the list.
    pub const CODED: usize = 2;
    pub const SLIDES: usize = 3;
    /// Whether a tooth may begin between two samples.
    pub const CLEAN: usize = 4;
}

#[rustfmt::skip]
const FIRST: [f32; 32] = [
    150., 162., 174., 188., 202., 217., 233., 250., 267., 286., 305., 325., 346., 368., 391., 415.,
    440., 466., 494., 523., 554., 587., 622., 659., 698., 740., 784., 830., 880., 932., 988., 1047.,
];
#[rustfmt::skip]
const SECOND: [f32; 32] = [
    440., 466., 494., 523., 554., 587., 622., 659., 698., 740., 784., 830., 880., 932., 988., 1047.,
    1100., 1179., 1254., 1337., 1428., 1528., 1639., 1761., 1897., 2047., 2214., 2400., 2609., 2842.,
    3105., 3400.,
];
const THIRD: [f32; 8] = [1179., 1337., 1528., 1761., 2047., 2400., 2842., 3400.];
const WIDE: [f32; 4] = [726., 309., 125., 50.];

fn nearest(list: &[f32], x: f32) -> f32 {
    let off = |v: &&f32| (**v / x.max(1.0)).ln().abs();
    let best = list.iter().min_by(|a, b| off(a).total_cmp(&off(b)));
    *best.unwrap_or(&x)
}

/// What its loudest is, beside what is wanted of it.
const FULL: f32 = 0.7;

#[derive(Clone, Copy, Default)]
struct Told {
    f: [f32; 4],
    b: [f32; 4],
    loud: f32,
    noise: bool,
}

pub struct Mea {
    frame: Frame,
    was: Told,
    to: Told,
    /// Samples into the frame.
    at: u32,
    rings: [Ring; 4],
    line: Line,
    t: f32,
    noise: Noise,
}

impl Mea {
    pub fn new(seed: u32) -> Self {
        let _ = Kernel::get();
        Self {
            frame: Frame::REST,
            was: Told::default(),
            to: Told::default(),
            at: 0,
            rings: Default::default(),
            line: Line::SILENT,
            t: 0.0,
            noise: Noise::new(seed),
        }
    }
}

fn analyse(f: &Frame, now: &Now<'_>, rate: f32) -> Told {
    let hz = now.hz[1].max(20.0);
    let heard = Heard::under(f, &now.body, hz, 0.5 * rate);
    let coded = now.own[own::CODED] > 0.5;
    let top = 0.5 * rate;
    let [voice, hiss] = heard.power(60.0, top, 40);
    let noise = hiss > 1.6 * voice;
    let mut told = Told {
        noise,
        ..Told::default()
    };
    if noise && heard.fric > heard.breath {
        // The peaks of the hiss, as far as they can be reached, the strongest
        // twice.
        let mut peaks = heard::peaks(&f.noise, &now.body, 3400.0);
        peaks.sort_by(|a, b| a.0.total_cmp(&b.0));
        let strong = peaks
            .iter()
            .fold(peaks[0], |m, p| if p.2 > m.2 { *p } else { m });
        // Two are put out of the way below, where they make the others quieter:
        // those are far too loud so high up.
        told.f = [740.0, 1047.0, strong.0.max(1179.0), 3500.0];
        told.b = [726.0, 726.0, 309.0, 726.0];
    } else {
        let (rings, _) = heard::resonances(f, &now.body, 0.0, 1e5);
        for k in 0..4 {
            (told.f[k], told.b[k]) = rings[k];
        }
        if f.nose > 0.3 {
            told.f[0] = heard::nose(f, &now.body).1;
            told.b[0] = 125.0;
        }
    }
    if coded {
        told.f[0] = nearest(&FIRST, told.f[0]);
        told.f[1] = nearest(&SECOND, told.f[1]);
        told.f[2] = nearest(&THIRD, told.f[2]);
        told.f[3] = 3500.0;
        told.b = told.b.map(|b| nearest(&WIDE, b));
    }
    told.f = told.f.map(|f| f.min(0.48 * rate));
    // How loud that comes out, for as much as was wanted.
    let rings = std::array::from_fn::<_, 4, _>(|k| super::source::ring(told.f[k], told.b[k], rate));
    let points = 40;
    let wide = top / points as f32;
    let mut made = 0.0;
    for p in 0..points {
        let at = wide * (p as f32 + 0.5);
        let w = 2.0 * PI * at / rate;
        let through: f32 = (rings.iter())
            .map(|r| super::source::answer(*r, w))
            .product();
        made += wide
            * through.powi(2)
            * match noise {
                true => 2.0 / (3.0 * rate),
                // The sawtooth: one down in every cycle, and nothing dulls it.
                false if at > 0.6 * hz => hz / (2.0 * PI * PI * at * at),
                false => 0.0,
            };
    }
    told.loud = ((voice + hiss) / made.max(1e-12)).sqrt();
    if voice + hiss < 1e-8 {
        told.loud = 0.0;
    }
    if coded {
        let db = 20.0 * (told.loud / FULL).max(1e-6).log10();
        let step = (db / 3.01).round();
        told.loud = match step {
            s if s < -14.5 => 0.0,
            s => FULL * 10f32.powf(s.min(0.0) * 3.01 / 20.0),
        };
    }
    told
}

impl Speaks for Mea {
    fn rate(&self, _: &Body, own: &[f32; OWN]) -> f32 {
        own[own::RATE]
    }

    fn begin(&mut self) {
        (self.was, self.to) = Default::default();
        self.at = 0;
        self.rings.iter_mut().for_each(Ring::clear);
        self.line = Line::SILENT;
        self.t = 0.0;
    }

    fn speak(&mut self, now: &Now<'_>, out: &mut [f32]) {
        let own = now.own;
        let rate = own[own::RATE];
        let long = (0.008 * rate * 2f32.powf(own[own::LONG].round())).max(16.0) as u32;
        let slides = own[own::SLIDES] > 0.5;
        let clean = own[own::CLEAN] > 0.5;
        let k = Kernel::get();
        let all = out.len().max(1) as f32;
        let mut done = 0;
        for out in out.chunks_mut(16.min(PIECE)) {
            let n = out.len();
            if self.at >= long || self.at == 0 {
                self.at = 0;
                self.was = self.to;
                let later = ahead(now, (done as f32 + long as f32) / rate);
                self.frame = mouth::frame(&later);
                self.to = analyse(&self.frame, now, rate);
                let other = self.was.noise != self.to.noise;
                if self.was.f[0] == 0.0 || other || !slides {
                    // From buzz to hiss there is no way but through nothing.
                    let loud = if other { 0.0 } else { self.was.loud };
                    self.was = self.to;
                    self.was.loud = if slides { loud } else { self.to.loud };
                }
            }
            let part = |i: usize| ((self.at as usize + i) as f32 / long as f32).min(1.0);
            let x = part(n / 2);
            for r in 0..4 {
                let f = self.was.f[r] + (self.to.f[r] - self.was.f[r]) * x;
                let b = self.was.b[r] + (self.to.b[r] - self.was.b[r]) * x;
                self.rings[r].tune(f, b, rate);
            }
            let noise = self.to.noise;
            for i in 0..n {
                let by = now.hz[0] + (now.hz[1] - now.hz[0]) * (done + i) as f32 / all;
                let by = (by / rate).min(0.45);
                let was = self.t;
                self.line.level(n)[i] += match noise {
                    true => self.noise.white(),
                    false => 0.5 - was,
                };
                self.t += by;
                if self.t >= 1.0 {
                    self.t -= 1.0;
                    if clean && !noise {
                        self.line.step(k, i, (1.0 - was) / by, 1.0);
                    }
                }
            }
            let rings = &mut self.rings;
            let (a, b) = (self.was.loud, self.to.loud);
            self.line.take(n, |i, x| {
                let mut y = x * (a + (b - a) * part(i));
                for r in rings.iter_mut() {
                    y = r.run(y);
                }
                // Eight bits, turned into the width of a pulse.
                out[i] = ((y * 128.0).round() / 128.0).clamp(-1.5, 1.5);
            });
            self.at += n as u32;
            done += n;
        }
        self.rings.iter_mut().for_each(Ring::settle);
    }

    fn show(&self, to: &mut [f32]) -> usize {
        super::show(&self.frame, self.to.loud.min(1.0), to)
    }
}
