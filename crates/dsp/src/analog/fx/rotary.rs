//! **A rotary speaker** of the kind built for organs: a valve amplifier, a
//! crossover at 800 Hz, a horn turning above for the highs and a drum turning
//! below for the lows, in opposite directions, at their own speeds.
//!
//! As the horn comes towards a microphone it is nearer and louder and its
//! highs are beamed at it; going away it is further, duller and quieter. Being
//! nearer is being earlier, so the pitch goes up and down with it (Doppler):
//! it is a delay that a circle moves, and so it is modelled (Smith, Serafin,
//! Abel and Berners, "Doppler simulation and the Leslie", DAFx 2002), the
//! horn heard straight and, from the walls of the cabinet, again a little
//! later from other angles. The drum is a baffle round a woofer: mostly louder
//! and quieter, and less Doppler.
//!
//! Speeds are as usually given for the Leslie 122: the horn about 48 turns a
//! minute slow (0.8 Hz) and 400 fast (6.7 Hz), the drum 40 and 342 (0.67 and
//! 5.7 Hz). The horn is light and comes up to speed in under a second; the
//! drum is heavy and takes several, and both take longer to slow than to speed
//! up. **Ramp** scales those times.
//!
//! Qualities: **Eco** hears one path for each rotor and reads in a straight
//! line, with the amplifier at the rate; **Good** adds two reflections for the
//! horn, its highs beamed, cubic reads, and the amplifier at twice the rate;
//! **Best** four reflections of the horn and one of the drum, and the
//! amplifier at four times.

use super::parts::{blend, pc, Adaa, Late, Line, Low, Over, Root, Svf, Take};
use super::{Knobs, Quality};
use std::f32::consts::TAU;

/// Turns a second: horn slow and fast, drum slow and fast.
pub(super) const HORN: (f32, f32) = (0.8, 6.7);
pub(super) const DRUM: (f32, f32) = (0.67, 5.7);
/// Seconds to cover two thirds of the way: speeding up, slowing down.
pub(super) const HORN_TIMES: (f32, f32) = (0.18, 0.45);
pub(super) const DRUM_TIMES: (f32, f32) = (1.3, 1.8);
/// The radius each turns on, as seconds of sound.
const HORN_RADIUS: f32 = 0.15 / 343.0;
const DRUM_RADIUS: f32 = 0.10 / 343.0;
/// The horn's paths: angle from straight, later by (s), and how loud.
const HORN_PATHS: [(f32, f32, f32); 5] = [
    (0.0, 0.0, 1.0),
    (0.5, 0.000_6, 0.45),
    (0.25, 0.000_35, 0.3),
    (0.75, 0.000_42, 0.3),
    (0.5, 0.001_1, 0.2),
];
const DRUM_PATHS: [(f32, f32, f32); 2] = [(0.0, 0.0, 1.0), (0.5, 0.000_8, 0.35)];
/// Where every path starts: a little behind, so that the circle can come
/// nearer.
const BASE: f32 = 0.001;

#[derive(Clone, Copy, Debug)]
pub(super) struct Rotary {
    quality: Quality,
    rate: f32,
    over: Over,
    late: Late,
    amp: Adaa,
    cross: [Svf; 2],
    horn_line: Line,
    drum_line: Line,
    horn_speed: f32,
    drum_speed: f32,
    horn_at: f32,
    drum_at: f32,
    beam: [Low; 2],
}

/// How loud the horn is from an angle off its mouth, of which this is the
/// cosine.
#[inline]
fn horn_gain(cos: f32) -> f32 {
    let c = 0.5 + 0.5 * cos;
    0.25 + 0.75 * c * c
}

impl Rotary {
    pub(super) fn new(rate: f32, quality: Quality, _seed: u32, take: &mut Take) -> Self {
        let times = match quality {
            Quality::Eco => 1,
            Quality::Good => 2,
            Quality::Best => 4,
        };
        let mut cross = [Svf::default(); 2];
        for c in &mut cross {
            c.set(800.0, std::f32::consts::FRAC_1_SQRT_2, rate);
        }
        Rotary {
            quality,
            rate,
            over: Over::new(times),
            late: Late::default(),
            amp: Adaa::default(),
            cross,
            horn_line: take.line((0.006 * rate) as usize),
            drum_line: take.line((0.006 * rate) as usize),
            horn_speed: HORN.0,
            drum_speed: DRUM.0,
            horn_at: 0.0,
            drum_at: 0.3,
            beam: [Low::default(); 2],
        }
    }
    pub(super) fn run(&mut self, mem: &mut [f32], k: &Knobs, l: &mut [f32], r: &mut [f32]) {
        let speed = (k[0].max(0.0) as usize).min(2);
        let (horn_to, drum_to) = match speed {
            0 => (0.0, 0.0),
            1 => (HORN.0, DRUM.0),
            _ => (HORN.1, DRUM.1),
        };
        let drive = pc(k[1]).min(1.0);
        let gain = 1.0 + 15.0 * drive * drive;
        let balance = (k[2] * 0.01).clamp(-1.0, 1.0);
        let (horn_level, drum_level) = ((1.0 + balance).min(1.0), (1.0 - balance).min(1.0));
        let half = k[3].clamp(0.0, 180.0) / 720.0; // each microphone's angle, turns
        let ramp = k[4].clamp(0.25, 4.0);
        let mix = pc(k[5]);
        let rate = self.rate;
        // By how much a sample each gets faster, and slower.
        let by = |t: f32| 1.0 - (-1.0 / (t * ramp * rate)).exp();
        let horn_by = (by(HORN_TIMES.0), by(HORN_TIMES.1));
        let drum_by = (by(DRUM_TIMES.0), by(DRUM_TIMES.1));
        let ease = |now: f32, to: f32, (up, down): (f32, f32)| {
            now + (to - now) * if to > now { up } else { down }
        };
        let horn_paths = match self.quality {
            Quality::Eco => 1,
            Quality::Good => 3,
            Quality::Best => 5,
        };
        let drum_paths = if self.quality == Quality::Best { 2 } else { 1 };
        let horn_norm = 1.0
            / HORN_PATHS[..horn_paths]
                .iter()
                .map(|p| p.2 * p.2)
                .sum::<f32>()
                .sqrt();
        let drum_norm = 1.0
            / DRUM_PATHS[..drum_paths]
                .iter()
                .map(|p| p.2 * p.2)
                .sum::<f32>()
                .sqrt();
        let cubic = self.quality != Quality::Eco;
        let base = BASE * rate;
        let (horn_r, drum_r) = (HORN_RADIUS * rate, DRUM_RADIUS * rate);
        for (l, r) in l.iter_mut().zip(r.iter_mut()) {
            self.horn_speed = ease(self.horn_speed, horn_to, horn_by);
            self.drum_speed = ease(self.drum_speed, drum_to, drum_by);
            self.horn_at = (self.horn_at + self.horn_speed / rate).fract();
            self.drum_at = (self.drum_at - self.drum_speed / rate).rem_euclid(1.0);
            // The amplifier.
            let x = 0.5 * (*l + *r);
            let amp = &mut self.amp;
            let y = self
                .over
                .run([x * gain, 0.0], |[v, _]| [amp.run::<Root>(v), 0.0])[0];
            let y = y / gain.sqrt();
            let low = self.cross[0].low(y);
            let low = self.cross[1].low(low);
            let high = y - low;
            self.horn_line.push(mem, high);
            self.drum_line.push(mem, low);
            let mut out = [0.0f32; 2];
            for (m, out) in out.iter_mut().enumerate() {
                let mic = if m == 0 { -half } else { half };
                let (mut h, mut facing) = (0.0, 0.0);
                for &(turn, later, loud) in &HORN_PATHS[..horn_paths] {
                    let a = self.horn_at - mic - turn;
                    let c = (TAU * a).cos();
                    let d = base + later * rate - horn_r * c;
                    let v = if cubic {
                        self.horn_line.cubic(mem, d)
                    } else {
                        self.horn_line.lin(mem, d)
                    };
                    let gain = horn_gain(c);
                    if later == 0.0 {
                        // The way straight from the horn.
                        facing = gain;
                    }
                    h += loud * gain * v;
                }
                h *= horn_norm;
                if cubic {
                    // Its highs are beamed: duller from the side and behind.
                    let hz = 2_500.0 + 14_000.0 * facing;
                    let w = TAU * hz / rate;
                    h = self.beam[m].run(h, w / (1.0 + w));
                }
                let mut d = 0.0;
                for &(turn, later, loud) in &DRUM_PATHS[..drum_paths] {
                    let a = self.drum_at - mic - turn;
                    let c = (TAU * a).cos();
                    let late = base + later * rate - drum_r * c;
                    d += loud * (0.6 + 0.4 * c) * self.drum_line.lin(mem, late);
                }
                d *= drum_norm;
                *out = 0.8 * (horn_level * h + drum_level * d);
            }
            let dry = self.late.run([*l, *r], self.over.late());
            *l = blend(dry[0], out[0], mix);
            *r = blend(dry[1], out[1], mix);
        }
    }
}
