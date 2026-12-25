//! **The low-pass gate**: a filter and a VCA in one, both opened by the light
//! of a lamp on a photoresistor (a vactrol), after Buchla's 292.
//!
//! The control does not reach the circuit directly: it lights an LED, and the
//! cell's conductance follows the light, quickly as it brightens and slowly,
//! and ever more slowly, as it darkens. That lag is the sound: a short pulse
//! gives a pluck whose brightness and loudness die away together, with a tail.
//! Parker and D'Angelo (DAFx 2013) measured and modelled it; here the
//! conductance `G` (as a share of fully open) follows its target with
//!
//! ```text
//! rising:   dG/dt = (G* − G) / τ_on
//! falling:  dG/dt = (G* − G) · G / (τ_off · G_k)
//! ```
//!
//! so that it closes as `1/t`: from bright it is at half in a few
//! milliseconds, and after that each halving takes twice as long as the one
//! before, the long tail of a pluck. `τ_off` is the knob "Decay".
//!
//! The filter is two poles with a little resonance of their own, at a cutoff
//! in proportion to `G`; the gain rises with `G^1.5` until it is fully open at
//! 5 kHz. Modes: low pass only, VCA only, or both, as on the 292. Its one
//! curve is the transistor at its input; it bends little.

use super::curves::Bend;
use super::cx::Cx;
use super::svf::Svf;
use super::ECO;

/// The cutoff with the cell fully lit.
pub const OPEN: f32 = 20_000.0;
/// Where the gain stops rising, as a share of [`OPEN`].
const FULL: f32 = 5_000.0 / OPEN;
/// The cell darkens as `1/t`, halving its cutoff each time the time since
/// it was lit doubles: from fully lit it has fallen to half in this share of
/// "Decay" (2.5 ms at the default), and to 200 Hz in "Decay".
const KNEE: f32 = 0.01;
/// So that it does reach its target in the end.
const FLOOR: f32 = 1e-4;
const RISE: f32 = 0.004;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Lowpass,
    Vca,
    Both,
}

#[derive(Clone, Copy, Debug)]
pub struct Gate {
    pub mode: Mode,
    pub core: Svf,
    pub input: Bend,
    /// Seconds.
    pub decay: f32,
    /// The conductance, as a share of fully open.
    lit: f32,
}

impl Gate {
    pub fn new() -> Self {
        Self {
            mode: Mode::Both,
            core: Svf::new(),
            input: Bend::LINE,
            decay: 0.25,
            lit: 0.0,
        }
    }

    pub fn clear(&mut self) {
        self.core.clear();
        self.lit = 0.0;
    }

    /// The cell after one sample of `dt` seconds lit for `cutoff`: the
    /// cutoff it gives, and the gain.
    #[inline(always)]
    pub fn steer(&mut self, cutoff: f32, dt: f32) -> (f32, f32) {
        let want = cutoff / OPEN;
        let g = self.lit;
        let step = if want > g {
            dt / RISE
        } else {
            dt * (g + FLOOR) / (self.decay * KNEE)
        };
        self.lit = g + (want - g) * step.min(1.0);
        (self.lit * OPEN, self.gain())
    }

    fn gain(&self) -> f32 {
        match self.mode {
            Mode::Lowpass => 1.0,
            _ => {
                let t = (self.lit / FULL).min(1.0);
                t * t.sqrt()
            }
        }
    }

    /// The cell is a resistor and does not bend, so the core is solved alike
    /// at every quality; only the rate it runs at differs.
    #[inline(always)]
    pub fn tick<const Q: u8>(&mut self, x: f32, g: f32, k: f32) -> f32 {
        let x = self.input.at(x);
        match self.mode {
            Mode::Vca => x,
            _ => self.core.tick::<ECO>(x, g, 0.25 + k),
        }
    }

    /// Settled at `cutoff`: `s` is in units of it.
    pub fn response(&self, cutoff: f32, s: Cx, k: f64) -> Cx {
        let mut settled = *self;
        settled.lit = cutoff / OPEN;
        let gain = f64::from(settled.gain());
        match self.mode {
            Mode::Vca => Cx::re(gain),
            _ => self.core.response(s, 0.25 + k) * gain,
        }
    }
}
