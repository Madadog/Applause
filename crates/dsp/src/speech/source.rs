//! **What goes into a throat**: the voice itself, noise, and the resonances that
//! are put on them.

use std::f32::consts::PI;

use applause_speech::Body;

use crate::retro::edge::{Kernel, Line, MOST as PIECE};

/// Noise that is the same every time: xorshift, -1 to 1.
#[derive(Clone, Copy)]
pub struct Noise(u32);

impl Noise {
    pub const fn new(seed: u32) -> Self {
        Self(seed | 1)
    }

    #[inline]
    pub fn bits(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }

    #[inline]
    pub fn white(&mut self) -> f32 {
        self.bits() as i32 as f32 * (1.0 / 2_147_483_648.0)
    }
}

/// The folds of the voice: what they do to the air, as its rate of change,
/// which is what is heard of it outside the mouth.
///
/// In each cycle they open slowly and shut at once (D. H. Klatt and L. C. Klatt,
/// "Analysis, synthesis, and perception of voice quality variations among female
/// and male talkers", JASA 87, 1990: a cubic for the flow, so a parabola here).
/// The jump where they shut is what rings the throat, and is put between the
/// samples, so a high voice does not alias.
pub struct Glottis {
    line: Line,
    /// Samples into this cycle, how long it is, and how much of it is open.
    t: f32,
    period: f32,
    open: f32,
    loud: f32,
    noise: Noise,
    /// Every other cycle of a rough voice is another.
    odd: bool,
    tilt: f32,
}

impl Glottis {
    pub fn new(seed: u32) -> Self {
        let _ = Kernel::get();
        Self {
            line: Line::SILENT,
            t: 0.0,
            period: 100.0,
            open: 60.0,
            loud: 1.0,
            noise: Noise::new(seed),
            odd: false,
            tilt: 0.0,
        }
    }

    pub fn begin(&mut self) {
        self.line = Line::SILENT;
        self.t = 0.0;
        self.period = 1.0;
        self.open = 0.0;
        self.tilt = 0.0;
    }

    fn cycle(&mut self, period: f32, body: &Body) {
        let rough = body.rough;
        self.odd = !self.odd;
        let shake = 0.05 * rough;
        let odd = if self.odd {
            0.12 * (rough - 0.4).max(0.0)
        } else {
            0.0
        };
        self.period = period * (1.0 + shake * self.noise.white() + odd);
        let shut = (0.6 - 0.28 * body.press + 0.12 * body.breath).clamp(0.2, 0.92);
        self.open = self.period * shut;
        self.loud = 1.0 + 0.35 * rough * self.noise.white() - 2.5 * odd;
    }

    /// The next samples, the pitch going from one to the other; and in `gate` how open
    /// the folds are, for a breath that comes through them.
    pub fn run(&mut self, rate: f32, hz: [f32; 2], body: &Body, out: &mut [f32], gate: &mut [f32]) {
        let periods = hz.map(|hz| rate / hz.max(10.0));
        let k = Kernel::get();
        let all = out.len().max(1) as f32;
        // Brighter the harder it is pressed.
        let bright = 1.0 - (-2.0 * PI * super::heard::bright(body) / rate).exp();
        let mut done = 0;
        for (out, gate) in out.chunks_mut(PIECE).zip(gate.chunks_mut(PIECE)) {
            let n = out.len();
            for (i, gate) in gate.iter_mut().enumerate() {
                let x = (done + i) as f32 / all;
                let period = periods[0] + (periods[1] - periods[0]) * x;
                let was = self.t;
                if was < self.open {
                    let x = was / self.open;
                    self.line.level(n)[i] += self.loud * x * (2.0 - 3.0 * x);
                }
                *gate = if was < self.open { 1.0 } else { 0.4 };
                // What happens between this sample and the next.
                self.t += 1.0;
                if was < self.open && self.t >= self.open {
                    let at = 1.0 - (self.t - self.open).min(1.0);
                    self.line.step(k, i, at, self.loud);
                    self.line.corner(k, i, at, 4.0 * self.loud / self.open);
                }
                if self.t >= self.period {
                    let late = (self.t - self.period).min(1.0);
                    self.cycle(period.max(2.0), body);
                    self.t = late;
                    let slope = 2.0 * self.loud / self.open;
                    self.line.corner(k, i, 1.0 - late, slope);
                }
            }
            let tilt = &mut self.tilt;
            self.line.take(n, |i, y| {
                *tilt += (y - *tilt) * bright;
                out[i] = *tilt;
            });
            done += n;
        }
    }
}

/// One resonance: Klatt's, whose gain at nothing hertz is 1.
#[derive(Clone, Copy, Default, Debug)]
pub struct Ring {
    pub a: f32,
    pub b: f32,
    pub c: f32,
    y1: f32,
    y2: f32,
}

/// The three numbers of a resonance at `f` hertz, `b` wide.
#[inline]
pub fn ring(f: f32, b: f32, rate: f32) -> (f32, f32, f32) {
    let r = (-PI * b / rate).exp();
    let c = -r * r;
    let b = 2.0 * r * (2.0 * PI * (f / rate).min(0.499)).cos();
    (1.0 - b - c, b, c)
}

impl Ring {
    #[inline]
    pub fn tune(&mut self, f: f32, b: f32, rate: f32) {
        (self.a, self.b, self.c) = ring(f, b, rate);
    }

    /// With the same loudness at its peak however wide it is, and nothing at
    /// nothing hertz: for a hiss.
    #[inline]
    pub fn tune_band(&mut self, f: f32, b: f32, rate: f32) {
        let (_, p, q) = ring(f, b, rate);
        (self.a, self.b, self.c) = ((1.0 + q) * 0.5, p, q);
    }

    #[inline]
    pub fn run(&mut self, x: f32) -> f32 {
        let y = self.a * x + self.b * self.y1 + self.c * self.y2;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }

    pub fn clear(&mut self) {
        (self.y1, self.y2) = (0.0, 0.0);
    }

    /// To nothing, while it is still a number the processor is quick with.
    #[inline]
    pub fn settle(&mut self) {
        if self.y1.abs() + self.y2.abs() < 1e-12 {
            self.clear();
        }
    }
}

/// A resonance the other way up, for the nose.
#[derive(Clone, Copy, Default, Debug)]
pub struct Notch {
    a: f32,
    b: f32,
    c: f32,
    x1: f32,
    x2: f32,
}

impl Notch {
    pub fn tune(&mut self, f: f32, b: f32, rate: f32) {
        let (a, p, q) = ring(f, b, rate);
        (self.a, self.b, self.c) = (1.0 / a, -p / a, -q / a);
    }

    #[inline]
    pub fn run(&mut self, x: f32) -> f32 {
        let y = self.a * x + self.b * self.x1 + self.c * self.x2;
        self.x2 = self.x1;
        self.x1 = x;
        y
    }

    pub fn clear(&mut self) {
        (self.x1, self.x2) = (0.0, 0.0);
    }
}

/// How strongly a resonance answers at `w` radians a sample.
#[inline]
pub fn answer((a, b, c): (f32, f32, f32), w: f32) -> f32 {
    let (s, d) = w.sin_cos();
    // 1 - b z^-1 - c z^-2
    let re = 1.0 - b * d - c * (2.0 * d * d - 1.0);
    let im = b * s + c * 2.0 * s * d;
    a / (re * re + im * im).sqrt().max(1e-9)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cycle_comes_as_often_as_it_is_asked_to() {
        let mut g = Glottis::new(1);
        let (mut out, mut gate) = (vec![0.0; 20_000], vec![0.0; 20_000]);
        for (o, g2) in out.chunks_mut(50).zip(gate.chunks_mut(50)) {
            g.run(22_050.0, [22_050.0 / 87.3; 2], &Body::default(), o, g2);
        }
        // Counted where the folds shut.
        let shut = gate.windows(2).filter(|g| g[0] > g[1]).count() as f32;
        assert!((shut - 20_000.0 / 87.3).abs() < 3.0, "{shut}");
        let mean = out.iter().sum::<f32>() / out.len() as f32;
        assert!(mean.abs() < 0.01, "{mean}");
    }

    #[test]
    fn a_resonance_is_where_it_is_put() {
        let r = ring(1000.0, 80.0, 16_000.0);
        let at = |f: f32| answer(r, 2.0 * PI * f / 16_000.0);
        assert!((at(0.0) - 1.0).abs() < 1e-3);
        assert!(at(1000.0) > 4.0 * at(700.0) && at(1000.0) > at(1050.0));
        let mut ring = Ring::default();
        ring.tune(1000.0, 80.0, 16_000.0);
        let mut most = 0.0f32;
        for n in 0..8000 {
            let y = ring.run((2.0 * PI * 1000.0 * n as f32 / 16_000.0).sin());
            most = if n > 4000 { most.max(y.abs()) } else { 0.0 };
        }
        assert!((most / at(1000.0) - 1.0).abs() < 0.01, "{most}");
    }
}
