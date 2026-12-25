//! **Drive**: four ways a circuit gives way when pushed past what it holds.
//!
//! * **Valve**: a triode stage. It gives way sooner on one side, where its grid
//!   starts to draw current, than on the other, where it is cut off, so it
//!   makes even harmonics as well as odd; and the current its grid draws
//!   charges the coupling capacitor in front of it, which moves it further
//!   towards cut-off the harder it is played, for a fiftieth of a second
//!   after (the "blocking" that makes a pushed valve sag and then recover).
//! * **Transistor**: a pair whose knee comes slowly and late, as in the fuzz
//!   and overdrive pedals; Bias makes it lean as a germanium one does.
//! * **Tape**: the highs lifted before and lowered after, as a recorder does,
//!   so they saturate first; at Best the tape's hysteresis of the tape echo.
//! * **Diode**: two silicon diodes back to back after a resistor, with a
//!   capacitor across them: the clipper of the overdrive pedals. At Best it is
//!   the circuit's own equation (Yeh, Abel and Smith, "Simulation of the diode
//!   limiter in guitar distortion circuits by numerical solution of ordinary
//!   differential equations", DAFx 2007: 2.2 kΩ, 10 nF, 1N4148s), solved by
//!   the backward Euler rule and Newton's method each sample; at Good and Eco
//!   a curve that clips as it does, and its capacitor's pole.
//!
//! Every curve is averaged between samples ([`Adaa`]) and, at Good and Best,
//! run at four and eight times the rate: what folds back is 70 to 90 dB down.
//! At Eco it runs at the rate.

use super::parts::{
    blend, flush, flush64, pc, rail, share, Adaa, Curve, High, Knee, Late, Low, Over, Root, Svf,
    Tanh,
};
use super::tape::Hysteresis;
use super::{Knobs, Quality};

pub(super) const KINDS: &[&str] = &["Valve", "Transistor", "Tape", "Diode"];

/// A triode: harder towards the grid drawing current (up), softer towards
/// cut-off (down).
struct Triode;
const UP: f64 = 1.6;
const DOWN: f64 = 0.8;
impl Curve for Triode {
    #[inline]
    fn f(x: f64) -> f64 {
        let k = if x > 0.0 { UP } else { DOWN };
        x / (1.0 + k * k * x * x).sqrt()
    }
    #[inline]
    fn area(x: f64) -> f64 {
        let (k, over) = if x > 0.0 {
            (UP, 1.0 / (UP * UP))
        } else {
            (DOWN, 1.0 / (DOWN * DOWN))
        };
        ((1.0 + k * k * x * x).sqrt() - 1.0) * over
    }
}

/// Where the diodes clip, as a part of full level.
const DIODE_KNEE: f32 = 0.65;

/// The diode clipper's capacitor voltage, solved.
#[derive(Clone, Copy, Debug, Default)]
struct Clipper {
    v: f64,
}

impl Clipper {
    const R: f64 = 2.2e3;
    const C: f64 = 10e-9;
    const IS: f64 = 2.52e-9;
    /// Thermal voltage times the 1N4148's ideality.
    const NVT: f64 = 0.025_85 * 1.752;

    /// One step of the backward Euler rule, which a circuit this stiff (the
    /// diodes, conducting, are a hundred times quicker than a sample) needs:
    /// the trapezoidal rule rings at half the rate there. Newton's method,
    /// kept inside a bracket that is halved whenever it would leave it.
    #[inline]
    fn run(&mut self, vin: f64, step: f64) -> f64 {
        // The op-amp before the diodes runs on ±4.5 V and gives way at them.
        let vin = 4.5 * f64::from(rail((vin / 4.5) as f32));
        let h = step / Self::C;
        let (mut lo, mut hi) = (-1.2f64, 1.2f64);
        let mut v = self.v.clamp(lo, hi);
        for _ in 0..12 {
            let e = (v / Self::NVT).exp();
            let g = v - self.v - h * ((vin - v) / Self::R - Self::IS * (e - 1.0 / e));
            if g > 0.0 {
                hi = v;
            } else {
                lo = v;
            }
            let dg = 1.0 + h * (1.0 / Self::R + Self::IS * (e + 1.0 / e) / Self::NVT);
            let mut next = v - g / dg;
            if next <= lo || next >= hi {
                next = 0.5 * (lo + hi);
            }
            let done = (next - v).abs() < 1e-7;
            v = next;
            if done {
                break;
            }
        }
        self.v = flush64(v);
        v
    }
}

#[derive(Clone, Copy, Debug)]
struct Side {
    adaa: Adaa,
    shift: f32,
    ja: Hysteresis,
    clip: Clipper,
    cap: Low,
}

impl Side {
    fn new(fine: f32) -> Self {
        Side {
            adaa: Adaa::default(),
            shift: 0.0,
            ja: Hysteresis::new(fine),
            clip: Clipper::default(),
            cap: Low::default(),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Drive {
    quality: Quality,
    rate: f32,
    over: Over,
    late: Late,
    sides: [Side; 2],
    tilt_low: [Svf; 2],
    tilt_high: [Svf; 2],
    emphasis: [Svf; 2],
    deemphasis: [Svf; 2],
    dc: [High; 2],
    by_dc: f32,
    by_grid: f32,
    by_cap: f32,
}

impl Drive {
    pub(super) fn new(rate: f32, quality: Quality) -> Self {
        let times = match quality {
            Quality::Eco => 1,
            Quality::Good => 4,
            Quality::Best => 8,
        };
        let mut d = Drive {
            quality,
            rate,
            over: Over::new(times),
            late: Late::default(),
            sides: [Side::new(rate * times as f32); 2],
            tilt_low: [Svf::default(); 2],
            tilt_high: [Svf::default(); 2],
            emphasis: [Svf::default(); 2],
            deemphasis: [Svf::default(); 2],
            dc: [High::default(); 2],
            by_dc: share(12.0, rate),
            by_grid: share(8.0, rate * times as f32),
            by_cap: share(
                1.0 / (std::f32::consts::TAU * 2.2e3 * 10e-9),
                rate * times as f32,
            ),
        };
        for f in d.tilt_low.iter_mut().chain(d.tilt_high.iter_mut()) {
            f.set(700.0, 0.6, rate);
        }
        for f in d.emphasis.iter_mut().chain(d.deemphasis.iter_mut()) {
            f.set(2_500.0, 0.6, rate);
        }
        d
    }
    pub(super) fn run(&mut self, k: &Knobs, l: &mut [f32], r: &mut [f32]) {
        let kind = (k[0].max(0.0) as usize).min(3);
        let gain = 10f32.powf(k[1].clamp(0.0, 40.0) / 20.0);
        let tilt = 10f32.powf(0.06 * k[2].clamp(-100.0, 100.0) / 20.0);
        let bias = 0.5 * pc(k[3]).min(1.0);
        let level = 10f32.powf(k[4].clamp(-60.0, 12.0) / 20.0);
        let mix = pc(k[5]);
        let late = self.over.late();
        let fine = f64::from(self.rate) * self.over.times() as f64;
        let (by_grid, by_cap) = (self.by_grid, self.by_cap);
        let best = self.quality == Quality::Best;
        // Where the bias moves the resting point to, taken off again so that
        // silence stays silent.
        let rest_knee = Knee::f(f64::from(bias)) as f32;
        for (l, r) in l.iter_mut().zip(r.iter_mut()) {
            let dry = [*l, *r];
            let mut x = dry;
            for s in 0..2 {
                // The tone: lows down and highs up, or the other way.
                let v = self.tilt_low[s].shelf_low(x[s], 1.0 / tilt);
                let v = self.tilt_high[s].shelf_high(v, tilt);
                x[s] = if kind == 2 {
                    self.emphasis[s].shelf_high(v, 2.0)
                } else {
                    v
                } * gain;
            }
            // Where the valve rests, taken off again; it moves no quicker
            // than the grid's capacitor, so once a sample is enough.
            let rest = if kind == 0 {
                self.sides
                    .map(|side| Triode::f(f64::from(bias - side.shift)) as f32)
            } else {
                [0.0; 2]
            };
            let sides = &mut self.sides;
            let mut y = self.over.run(x, |v| {
                let mut y = [0.0f32; 2];
                for (s, side) in sides.iter_mut().enumerate() {
                    y[s] = match kind {
                        0 => {
                            let u = v[s] + bias - side.shift;
                            let out = side.adaa.run::<Triode>(u);
                            // The grid draws current on what goes past it.
                            side.shift =
                                flush(side.shift + by_grid * (0.3 * u.max(0.0) - side.shift));
                            out - rest[s]
                        }
                        1 => side.adaa.run::<Knee>(v[s] + bias) - rest_knee,
                        2 => {
                            if best {
                                side.ja.run(v[s])
                            } else {
                                0.9 * side.adaa.run::<Tanh>(v[s] / 0.9)
                            }
                        }
                        _ => {
                            if best {
                                (side.clip.run(f64::from(v[s]), 1.0 / fine) / 0.7) as f32
                            } else {
                                let c = DIODE_KNEE * side.adaa.run::<Root>(v[s] / DIODE_KNEE);
                                side.cap.run(c, by_cap)
                            }
                        }
                    };
                }
                y
            });
            for s in 0..2 {
                if kind == 2 {
                    y[s] = self.deemphasis[s].shelf_high(y[s], 0.5);
                }
                y[s] = self.dc[s].run(y[s], self.by_dc) * level;
            }
            let dry = self.late.run(dry, late);
            *l = blend(dry[0], y[0], mix);
            *r = blend(dry[1], y[1], mix);
        }
    }
}
