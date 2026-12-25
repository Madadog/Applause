//! **Noise**: white, pink, red, and the noise of a real noise transistor.
//!
//! Every kind comes out at about the same loudness (an RMS of a third), so
//! that turning the colour knob changes what it sounds like and not how loud.
//!
//! - **White**: the same power at every frequency.
//! - **Pink**: 3 dB less an octave up, from six one-pole low passes of white
//!   noise two octaves apart, each weighted by the root of its corner, which
//!   is within half a dB of 1/f from 20 Hz to 20 kHz.
//! - **Red**: 6 dB less an octave up from 30 Hz: white noise through a leaky
//!   integrator.
//! - **Transistor**: what an analog synth's noise source is, a base-emitter
//!   junction biased backwards into avalanche. Its noise is not quite white:
//!   more of it is low (flicker noise, which rises as 1/f under a few hundred
//!   hertz), now and then it jumps between two levels for a while (burst or
//!   popcorn noise, from a trap in the junction), and the amplifier after it
//!   rolls off the top. The proportions are an estimate from the textbook
//!   descriptions (Motchenbacher and Connelly, *Low-Noise Electronic System
//!   Design*, 1993, chapters on 1/f and burst noise), not a measurement.

/// The kinds, in the order the switch shows them.
pub const KINDS: [&str; 4] = ["White", "Pink", "Red", "Transistor"];

/// Six one-pole corners, two octaves apart.
const PINK_CORNERS: [f32; 6] = [8.0, 32.0, 128.0, 512.0, 2048.0, 8192.0];

#[derive(Clone, Debug)]
pub struct Noise {
    kind: usize,
    rate: f32,
    dice: u32,
    pink: [f32; 6],
    pink_k: [f32; 6],
    pink_g: [f32; 6],
    red: f32,
    red_k: f32,
    /// The transistor's flicker, its burst level and how long it has to stay,
    /// and the amplifier's roll-off.
    flicker: f32,
    flicker_k: f32,
    burst: f32,
    burst_left: u32,
    top: f32,
    top_k: f32,
    dc: f32,
    dc_k: f32,
}

impl Default for Noise {
    fn default() -> Self {
        Self::new(1)
    }
}

impl Noise {
    pub fn new(seed: u32) -> Self {
        let mut n = Self {
            kind: 0,
            rate: 48_000.0,
            dice: seed.wrapping_mul(0x9E37_79B9) | 1,
            pink: [0.0; 6],
            pink_k: [0.0; 6],
            pink_g: [0.0; 6],
            red: 0.0,
            red_k: 0.0,
            flicker: 0.0,
            flicker_k: 0.0,
            burst: 0.0,
            burst_left: 0,
            top: 0.0,
            top_k: 0.0,
            dc: 0.0,
            dc_k: 0.0,
        };
        n.prepare(48_000.0);
        n
    }

    /// The rate it is ticked at. Allocates nothing.
    pub fn prepare(&mut self, rate: f32) {
        self.rate = rate;
        let k = |hz: f32| 1.0 - (-std::f32::consts::TAU * hz / rate).exp();
        // One white noise through all six, each weighted by one over the root
        // of its corner: between two corners the ones above give a flat
        // share and the ones below one falling as 1/f, which adds up to an
        // amplitude falling as one over the root of the frequency.
        for (i, &c) in PINK_CORNERS.iter().enumerate() {
            self.pink_k[i] = k(c);
            self.pink_g[i] = 1.0 / c.sqrt();
        }
        // The power of the sum, from how much each two sections share: a
        // one-pole `y += k (x - y)` is `k` times the sum of `(1 - k)^n` of
        // past inputs.
        let mut power = 0.0;
        for i in 0..6 {
            for j in 0..6 {
                let (ki, kj) = (self.pink_k[i], self.pink_k[j]);
                let shared = ki * kj / (1.0 - (1.0 - ki) * (1.0 - kj));
                power += self.pink_g[i] * self.pink_g[j] * shared / 3.0;
            }
        }
        let norm = 0.33 / power.sqrt();
        for g in &mut self.pink_g {
            *g *= norm;
        }
        self.red_k = k(30.0);
        self.flicker_k = k(300.0);
        self.top_k = k(12_000.0);
        self.dc_k = k(15.0);
    }

    /// Which of [`KINDS`].
    pub fn set_kind(&mut self, kind: usize) {
        self.kind = kind.min(KINDS.len() - 1);
    }

    #[inline]
    fn white(&mut self) -> f32 {
        self.dice ^= self.dice << 13;
        self.dice ^= self.dice >> 17;
        self.dice ^= self.dice << 5;
        // Uniform from −1 to 1, an RMS of 0.577.
        self.dice as f32 * (2.0 / u32::MAX as f32) - 1.0
    }

    #[inline]
    pub fn tick(&mut self) -> f32 {
        let w = self.white();
        match self.kind {
            0 => w * 0.577,
            1 => {
                let mut sum = 0.0;
                for i in 0..6 {
                    self.pink[i] += self.pink_k[i] * (w - self.pink[i]);
                    sum += self.pink[i] * self.pink_g[i];
                }
                sum
            }
            2 => {
                self.red += self.red_k * (w - self.red);
                self.red * 0.33 / (self.red_k / 2.0 / 3.0).sqrt()
            }
            _ => self.transistor(w),
        }
    }

    fn transistor(&mut self, w: f32) -> f32 {
        // Flicker under a few hundred hertz.
        self.flicker += self.flicker_k * (w - self.flicker);
        let flicker = self.flicker / (self.flicker_k / 6.0).sqrt();
        // Bursts: a level held for 2 to 40 ms, now and then.
        if self.burst_left == 0 {
            let r = self.white();
            if r > 0.9995 {
                let len = (0.002 + 0.038 * (0.5 + 0.5 * self.white())) * self.rate;
                self.burst_left = len as u32;
                self.burst = 0.25 * self.white().signum();
            } else {
                self.burst = 0.0;
            }
        } else {
            self.burst_left -= 1;
        }
        let x = 0.8 * w + 0.35 * flicker + self.burst;
        self.top += self.top_k * (x - self.top);
        // The coupling capacitor after it.
        self.dc += self.dc_k * (self.top - self.dc);
        (self.top - self.dc) * 0.55
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rms(kind: usize) -> f32 {
        let mut n = Noise::new(7);
        n.prepare(48_000.0);
        n.set_kind(kind);
        for _ in 0..48_000 {
            n.tick();
        }
        let s: f32 = (0..480_000).map(|_| n.tick().powi(2)).sum();
        (s / 480_000.0).sqrt()
    }

    #[test]
    fn every_colour_is_about_as_loud() {
        for (kind, name) in KINDS.iter().enumerate() {
            let r = rms(kind);
            assert!((0.22..0.48).contains(&r), "{name} {r}");
        }
    }
}
