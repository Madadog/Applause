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

use super::four::{Four, Lows, Svfs};
use super::over::{Late, Over, FINE, RUN};
use super::parts::{
    blended, flush, flush64, mix_gains, pc, rail, share, Adaa, Curve, Knee, Low, Root, Tanh,
};
use super::tape::Hysteresis;
use super::{Knobs, Quality};
use crate::parts::wide::Eight;

pub(super) const KINDS: &[&str] = &["Valve", "Transistor", "Tape", "Diode"];

/// A triode: harder towards the grid drawing current (up), softer towards
/// cut-off (down).
struct Triode;
const UP: f64 = 1.6;
const DOWN: f64 = 0.8;
impl Curve for Triode {
    #[inline(always)]
    fn f(x: f64) -> f64 {
        let k = if x > 0.0 { UP } else { DOWN };
        x / (1.0 + k * k * x * x).sqrt()
    }
    #[inline(always)]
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
    over: [Over; 2],
    late: [Late; 2],
    sides: [Side; 2],
    // The two sides, in the first two of four.
    tilt_low: Svfs,
    tilt_high: Svfs,
    emphasis: Svfs,
    deemphasis: Svfs,
    dc: Lows,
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
            over: [Over::new(times); 2],
            late: [Late::default(); 2],
            sides: [Side::new(rate * times as f32); 2],
            tilt_low: Svfs::default(),
            tilt_high: Svfs::default(),
            emphasis: Svfs::default(),
            deemphasis: Svfs::default(),
            dc: Lows::default(),
            by_dc: share(12.0, rate),
            by_grid: share(8.0, rate * times as f32),
            by_cap: share(
                1.0 / (std::f32::consts::TAU * 2.2e3 * 10e-9),
                rate * times as f32,
            ),
        };
        for f in [&mut d.tilt_low, &mut d.tilt_high] {
            f.set(700.0, 0.6, rate);
        }
        for f in [&mut d.emphasis, &mut d.deemphasis] {
            f.set(2_500.0, 0.6, rate);
        }
        d
    }
    #[inline(always)]
    pub(super) fn run<E: Eight>(
        &mut self,
        _mem: &mut [f32],
        k: &Knobs,
        l: &mut [f32],
        r: &mut [f32],
    ) {
        let kind = (k[0].max(0.0) as usize).min(3);
        let gain = 10f32.powf(k[1].clamp(0.0, 40.0) / 20.0);
        let tilt = 10f32.powf(0.06 * k[2].clamp(-100.0, 100.0) / 20.0);
        let bias = 0.5 * pc(k[3]).min(1.0);
        let level = 10f32.powf(k[4].clamp(-60.0, 12.0) / 20.0);
        let mix = mix_gains(pc(k[5]));
        let (late, times) = (self.over[0].late(), self.over[0].times());
        let step = 1.0 / (f64::from(self.rate) * times as f64);
        let (by_grid, by_cap) = (self.by_grid, self.by_cap);
        let best = self.quality == Quality::Best;
        // Where the bias moves the resting point to, taken off again so that
        // silence stays silent.
        let rest_knee = Knee::f(f64::from(bias)) as f32;
        for (l, r) in l.chunks_mut(RUN).zip(r.chunks_mut(RUN)) {
            let n = l.len();
            let dry = [l, r];
            let mut x = [[0.0f32; RUN]; 2];
            for k in 0..n {
                let mut v = Four::of([dry[0][k], dry[1][k], 0.0, 0.0]);
                // The tone: lows down and highs up, or the other way. In the middle
                // these add nothing, but they go on, for when it is turned.
                v = self.tilt_low.shelf_low(v, 1.0 / tilt);
                v = self.tilt_high.shelf_high(v, tilt);
                if kind == 2 {
                    v = self.emphasis.shelf_high(v, 2.0);
                }
                [x[0][k], x[1][k], ..] = (v * Four::all(gain)).each();
            }
            let mut fine = [[0.0; FINE]; 2];
            for ((x, over), fine) in x.iter().zip(&mut self.over).zip(&mut fine) {
                over.up::<E>(&x[..n], fine);
            }
            // Where the valve rests, taken off again; it moves no quicker than
            // the grid's capacitor, so once a sample is enough.
            let mut rests = [[0.0f32; RUN]; 2];
            if kind == 0 {
                let mut shift = [self.sides[0].shift, self.sides[1].shift];
                let (keep, take) = (1.0 - by_grid, 0.3 * by_grid);
                // Both sides in one loop: nearly all of it is waiting for the
                // sample before.
                let [a, b] = &mut fine;
                let (a, b) = (&mut a[..n * times], &mut b[..n * times]);
                let each = a.chunks_exact_mut(times).zip(b.chunks_exact_mut(times));
                for (k, (a, b)) in each.enumerate() {
                    for s in 0..2 {
                        rests[s][k] = bias - shift[s];
                    }
                    for (a, b) in a.iter_mut().zip(b) {
                        for (v, shift) in [a, b].into_iter().zip(&mut shift) {
                            *v = *v + bias - *shift;
                            // The grid draws current on what goes past it.
                            *shift = *shift * keep + take * v.max(0.0);
                        }
                    }
                }
                for (side, shift) in self.sides.iter_mut().zip(shift) {
                    side.shift = flush(shift);
                }
                for rest in rests.as_flattened_mut() {
                    *rest = Triode::f(f64::from(*rest)) as f32;
                }
            }
            for (s, side) in self.sides.iter_mut().enumerate() {
                let v = &mut fine[s][..n * times];
                match kind {
                    0 => {
                        side.adaa.run_all::<Triode>(v);
                        for (v, rest) in v.chunks_exact_mut(times).zip(&rests[s]) {
                            for v in v {
                                *v -= rest;
                            }
                        }
                    }
                    1 => {
                        for v in v.iter_mut() {
                            *v += bias;
                        }
                        side.adaa.run_all::<Knee>(v);
                        for v in v.iter_mut() {
                            *v -= rest_knee;
                        }
                    }
                    2 if best => side.ja.run(v),
                    2 => {
                        for v in v.iter_mut() {
                            *v /= 0.9;
                        }
                        side.adaa.run_all::<Tanh>(v);
                        for v in v.iter_mut() {
                            *v *= 0.9;
                        }
                    }
                    _ if best => {
                        for v in v.iter_mut() {
                            *v = (side.clip.run(f64::from(*v), step) / 0.7) as f32;
                        }
                    }
                    _ => {
                        for v in v.iter_mut() {
                            *v /= DIODE_KNEE;
                        }
                        side.adaa.run_all::<Root>(v);
                        for v in v.iter_mut() {
                            *v = side.cap.run(DIODE_KNEE * *v, by_cap);
                        }
                    }
                }
                self.over[s].down::<E>(v, &mut x[s][..n]);
            }
            for k in 0..n {
                let mut y = Four::of([x[0][k], x[1][k], 0.0, 0.0]);
                if kind == 2 {
                    y = self.deemphasis.shelf_high(y, 0.5);
                }
                let y = self.dc.rest(y, Four::all(self.by_dc));
                [x[0][k], x[1][k], ..] = (y * Four::all(level)).each();
            }
            for ((dry, x), wait) in dry.into_iter().zip(&x).zip(&mut self.late) {
                wait.run(dry, late);
                blended(dry, &x[..n], mix);
            }
        }
    }
}
