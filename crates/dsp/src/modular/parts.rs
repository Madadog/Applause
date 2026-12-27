//! **The small modules**: envelopes, the function generator, LFOs, sample and
//! hold, slew, the ring modulator, the wavefolder, the mixer's overdrive and the
//! VCA. Each is a few numbers and a step per sample.
//!
//! # Where the curves come from
//!
//! - **Envelopes** charge and discharge a capacitor through a resistor, as an
//!   analog ADSR does (the 7400-series-and-op-amp kind, and the CEM3310 and
//!   SSM2050 chips alike). The attack aims at 1.5 and is cut off at 1, so it
//!   is the start of an exponential, nearly straight and still rising when it
//!   stops; decay and release fall towards where they are going and get
//!   there slowly. The times are to 1 for the attack and to within 5% for the
//!   others. A new gate starts the attack from wherever the level is.
//! - **The wavefolder** follows two kinds: a sine (the west-coast folder: a
//!   chain of folding stages comes to a sine of its input) and a triangle (the
//!   Serge kind: what goes past the top comes back down along a straight
//!   line). Both have their antiderivative taken (first order, Parker,
//!   Zavalishin and Le Bihan 2016), and the voice runs at two or four times the
//!   rate at Good and Best.
//! - **The ring modulator**: a diode ring after Parker's model ("A simple
//!   digital model of the diode-based ring-modulator", DAFx 2011), whose
//!   diodes conduct from 0.2 V and are straight from 0.4; and a transistor
//!   (Gilbert cell) multiplier whose two sides are differential pairs, each a
//!   tanh. On a worn machine both let some of each input through.
//! - **The VCA** is an OTA (the CA3080 kind): its input bends as a
//!   differential pair does, and a little of the signal leaks through when it
//!   is shut, more on an old machine.

use crate::parts::whole::fract;
use crate::synth::fast;

/// The coefficient of a one-pole that gets most of the way in `seconds`.
#[inline]
pub fn pole(seconds: f32, rate: f32) -> f32 {
    1.0 - (-1.0 / (seconds.max(1e-5) * rate)).exp()
}

/// An ADSR made of a capacitor.
#[derive(Clone, Debug, Default)]
pub struct Env {
    pub level: f32,
    attacking: bool,
    gate: bool,
    k_attack: f32,
    k_decay: f32,
    k_release: f32,
    sustain: f32,
}

impl Env {
    /// Times in seconds, sustain from 0 to 1.
    pub fn set(&mut self, a: f32, d: f32, s: f32, r: f32, rate: f32) {
        // To 1 on the way to 1.5 is ln 3 time constants; within 5% is three.
        self.k_attack = pole(a / 3f32.ln(), rate);
        self.k_decay = pole(d / 3.0, rate);
        self.k_release = pole(r / 3.0, rate);
        self.sustain = s.clamp(0.0, 1.0);
    }

    #[inline]
    pub fn tick(&mut self, gate: bool) -> f32 {
        if gate && !self.gate {
            self.attacking = true;
        }
        self.gate = gate;
        if !gate {
            self.attacking = false;
            self.level += self.k_release * (0.0 - self.level);
        } else if self.attacking {
            self.level += self.k_attack * (1.5 - self.level);
            if self.level >= 1.0 {
                self.level = 1.0;
                self.attacking = false;
            }
        } else {
            self.level += self.k_decay * (self.sustain - self.level);
        }
        self.level
    }

    pub fn reset(&mut self) {
        *self = Self {
            k_attack: self.k_attack,
            k_decay: self.k_decay,
            k_release: self.k_release,
            sustain: self.sustain,
            ..Self::default()
        };
    }
}

/// A function generator: rises, falls, and if it loops, rises again.
#[derive(Clone, Debug, Default)]
pub struct Func {
    /// Where it is, 0 to 1, before the curve.
    at: f32,
    rising: bool,
    running: bool,
    trig: bool,
    up: f32,
    down: f32,
    shape: f32,
    looping: bool,
}

impl Func {
    pub fn set(&mut self, rise: f32, fall: f32, shape: f32, looping: bool, rate: f32) {
        self.up = 1.0 / (rise.max(1e-4) * rate);
        self.down = 1.0 / (fall.max(1e-4) * rate);
        self.shape = shape.clamp(-1.0, 1.0);
        if looping && !self.looping {
            self.running = true;
            self.rising = true;
        }
        self.looping = looping;
    }

    #[inline]
    pub fn tick(&mut self, trig: bool) -> f32 {
        if trig && !self.trig {
            self.running = true;
            self.rising = true;
        }
        self.trig = trig;
        if self.running {
            if self.rising {
                self.at += self.up;
                if self.at >= 1.0 {
                    self.at = 1.0;
                    self.rising = false;
                }
            } else {
                self.at -= self.down;
                if self.at <= 0.0 {
                    self.at = 0.0;
                    self.rising = self.looping;
                    self.running = self.looping;
                }
            }
        }
        let x = self.at;
        let s = self.shape;
        if s >= 0.0 {
            x + s * (x * x * x - x)
        } else {
            let y = 1.0 - x;
            x - s * (y * y * y - y)
        }
    }

    pub fn reset(&mut self) {
        self.at = 0.0;
        self.running = self.looping;
        self.rising = true;
        self.trig = false;
    }
}

/// A low-frequency oscillator. Not band limited: for sound, use an oscillator.
#[derive(Clone, Debug, Default)]
pub struct Lfo {
    pub phase: f32,
    held: f32,
    dice: u32,
}

impl Lfo {
    pub fn new(seed: u32) -> Self {
        let mut l = Self {
            phase: 0.0,
            held: 0.0,
            dice: seed.wrapping_mul(0x2545_F491) | 1,
        };
        l.phase = (l.chance() * 0.5 + 0.5).fract();
        l
    }

    fn chance(&mut self) -> f32 {
        self.dice ^= self.dice << 13;
        self.dice ^= self.dice >> 17;
        self.dice ^= self.dice << 5;
        self.dice as f32 / u32::MAX as f32 * 2.0 - 1.0
    }

    /// `inc` is its frequency over the rate.
    #[inline]
    pub fn tick(&mut self, inc: f32, shape: u8) -> f32 {
        self.phase += inc;
        if self.phase >= 1.0 {
            self.phase = fract(self.phase);
            if shape == 5 {
                self.held = self.chance();
            }
        }
        let p = self.phase;
        match shape {
            0 => -fast::sin_pi(2.0 * p - 1.0),
            1 => 1.0 - 4.0 * (p - 0.5).abs(),
            2 => 1.0 - 2.0 * p,
            3 => 2.0 * p - 1.0,
            4 => {
                if p < 0.5 {
                    1.0
                } else {
                    -1.0
                }
            }
            _ => self.held,
        }
    }
}

/// Holds its input when the clock rises through 0.
#[derive(Clone, Debug, Default)]
pub struct SampleHold {
    pub held: f32,
    clock: f32,
}

impl SampleHold {
    #[inline]
    pub fn tick(&mut self, input: f32, clock: f32) -> f32 {
        if self.clock <= 0.0 && clock > 0.0 {
            self.held = input;
        }
        self.clock = clock;
        self.held
    }
}

/// A lag: rises and falls at its own speeds.
#[derive(Clone, Debug, Default)]
pub struct Slew {
    pub level: f32,
    pub up: f32,
    pub down: f32,
}

impl Slew {
    #[inline]
    pub fn tick(&mut self, input: f32) -> f32 {
        let k = if input > self.level {
            self.up
        } else {
            self.down
        };
        self.level += k * (input - self.level);
        self.level
    }
}

/// Half of a diode ring: nothing under 0.2, a curve to 0.4, then straight.
#[inline]
fn diode(v: f32) -> f32 {
    const VB: f32 = 0.2;
    const VL: f32 = 0.4;
    const H: f32 = 1.0;
    let v = v.abs();
    if v <= VB {
        0.0
    } else if v <= VL {
        H * (v - VB) * (v - VB) / (2.0 * (VL - VB))
    } else {
        H * (v - VL) + H * (VL - VB) / 2.0
    }
}

/// The ring modulator: `kind` 0 a diode ring, 1 a transistor multiplier.
/// `leak` is how much of each input gets through (0 on a perfect one).
#[inline]
pub fn ring(a: f32, b: f32, kind: u8, leak: f32) -> f32 {
    let y = if kind == 0 {
        // The carrier, b, switches the diodes; a goes through them.
        (diode(b + 0.5 * a) - diode(b - 0.5 * a)) * 1.6
    } else {
        fast::soft(1.3 * a) * fast::soft(1.3 * b) * 1.3
    };
    y + leak * (0.6 * a + 0.4 * b)
}

/// The wavefolder, its antiderivative taken: the last input is in `last`.
#[inline]
pub fn fold(x: f32, last: &mut f32, kind: u8) -> f32 {
    let x0 = std::mem::replace(last, x);
    let dx = x - x0;
    if dx.abs() > 1e-4 {
        (fold_area(x, kind) - fold_area(x0, kind)) / dx
    } else {
        fold_at(0.5 * (x + x0), kind)
    }
}

#[inline]
fn fold_at(x: f32, kind: u8) -> f32 {
    if kind == 0 {
        // sin(πx/2): what passes 1 comes back round.
        let t = x * 0.25;
        sin_turn(t - t.floor())
    } else {
        // A triangle of slope 1 through 0, folding at ±1.
        let t = (x + 1.0) * 0.25;
        let f = t - t.floor();
        if f < 0.5 {
            4.0 * f - 1.0
        } else {
            3.0 - 4.0 * f
        }
    }
}

#[inline]
fn fold_area(x: f32, kind: u8) -> f32 {
    if kind == 0 {
        let t = x * 0.25 + 0.25;
        -sin_turn(t - t.floor()) * (2.0 / std::f32::consts::PI)
    } else {
        // Each period of 4 adds nothing, so only where in it counts.
        let t = (x + 1.0) * 0.25;
        let f = t - t.floor();
        // The integral from the start of the period, in x: 4 f is how far in.
        let u = 4.0 * f;
        if u < 2.0 {
            u * u / 2.0 - u
        } else {
            let v = u - 2.0;
            -v * v / 2.0 + v
        }
    }
}

#[inline]
fn sin_turn(t: f32) -> f32 {
    let x = 2.0 * t;
    let x = if x > 1.0 { x - 2.0 } else { x };
    fast::sin_pi(x)
}

/// A mixer pushed past where it is clean: a transistor's lopsided limit,
/// as loud at the knee as it went in.
#[inline]
pub fn overdrive(x: f32, drive: f32) -> f32 {
    if drive <= 0.0 {
        return x;
    }
    let g = 1.0 + 8.0 * drive;
    let bias = 0.15 * drive;
    (fast::soft(g * x + bias) - fast::soft(bias)) / g.sqrt()
}

/// The VCA: `gain` from 0 to 1 already shaped; the OTA bends what goes in and
/// leaks a little when shut.
#[inline]
pub fn vca(x: f32, gain: f32, leak: f32) -> f32 {
    fast::soft(0.7 * x) / 0.7 * gain + leak * x
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_attack_rises_nearly_straight_and_is_at_the_top_on_time() {
        let rate = 48_000.0;
        let mut e = Env::default();
        e.set(0.1, 0.2, 0.5, 0.3, rate);
        let mut t = 0;
        let mut half = 0;
        while e.tick(true) < 1.0 {
            t += 1;
            if e.level < 0.5 {
                half = t;
            }
        }
        let secs = t as f32 / rate;
        assert!((secs - 0.1).abs() < 0.002, "{secs}");
        // Aimed at 1.5, it is past half way well before half the time is
        // gone (a straight line would be at 0.5 of it, an RC to 1 at 0.07).
        let at_half = half as f32 / t as f32;
        assert!(at_half > 0.3 && at_half < 0.45, "{at_half}");
        // Decay to within 5% of the sustain in its time.
        for _ in 0..(0.2 * rate) as usize {
            e.tick(true);
        }
        assert!((e.level - 0.5).abs() < 0.03, "{}", e.level);
    }

    #[test]
    fn a_function_loops_when_told_and_stops_when_not() {
        let mut f = Func::default();
        f.set(0.01, 0.01, 0.0, false, 1000.0);
        let ys: Vec<f32> = (0..100).map(|i| f.tick(i < 2)).collect();
        assert!(ys[8..12].iter().any(|&y| y > 0.95) && ys[50] == 0.0);
        f.set(0.01, 0.01, 0.0, true, 1000.0);
        let ys: Vec<f32> = (0..100).map(|_| f.tick(false)).collect();
        assert!(ys.iter().filter(|&&y| y > 0.85).count() >= 8);
        assert!(ys[60..].iter().any(|&y| y < 0.1));
    }

    #[test]
    fn the_folders_antiderivatives_are_their_integrals() {
        for kind in 0..2 {
            let n = 4000;
            let mut sum = 0.0;
            let (a, b) = (-3.7f32, 5.1f32);
            for i in 0..n {
                let x = a + (b - a) * (i as f32 + 0.5) / n as f32;
                sum += fold_at(x, kind) * (b - a) / n as f32;
            }
            let area = fold_area(b, kind) - fold_area(a, kind);
            assert!((sum - area).abs() < 1e-2, "{kind}: {sum} {area}");
        }
    }

    #[test]
    fn a_ring_multiplies_what_is_small_and_leaks_on_an_old_one() {
        for kind in 0..2 {
            assert_eq!(ring(0.5, 0.0, kind, 0.0), 0.0);
            assert_eq!(ring(0.0, 0.5, kind, 0.0), 0.0);
            assert!(ring(0.5, 0.0, kind, 0.01) != 0.0);
            assert!(ring(0.5, 0.5, kind, 0.0) > 0.0);
            assert!(ring(-0.5, 0.5, kind, 0.0) < 0.0);
        }
    }
}
