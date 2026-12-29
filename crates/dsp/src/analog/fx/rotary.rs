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

use super::over::{Late, Over, FINE, RUN};
use super::parts::{blended, mix_gains, pc, Adaa, Line, Low, Root, Svf, Take};
use super::sums::cos_turns;
use super::{Knobs, Quality};
use crate::parts::whole::fract;
use crate::parts::wide::Eight;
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
    late: [Late; 2],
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
#[inline(always)]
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
            late: [Late::default(); 2],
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
    #[inline(always)]
    pub(super) fn run<E: Eight>(
        &mut self,
        mem: &mut [f32],
        k: &Knobs,
        l: &mut [f32],
        r: &mut [f32],
    ) {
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
        let mix = mix_gains(pc(k[5]));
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
        let root = gain.sqrt();
        for (l, r) in l.chunks_mut(RUN).zip(r.chunks_mut(RUN)) {
            let n = l.len();
            let (mut horn_at, mut drum_at) = ([0.0f32; RUN], [0.0f32; RUN]);
            for (horn, drum) in horn_at[..n].iter_mut().zip(&mut drum_at) {
                self.horn_speed = ease(self.horn_speed, horn_to, horn_by);
                self.drum_speed = ease(self.drum_speed, drum_to, drum_by);
                self.horn_at = fract(self.horn_at + self.horn_speed / rate);
                self.drum_at = fract(self.drum_at - self.drum_speed / rate);
                (*horn, *drum) = (self.horn_at, self.drum_at);
            }
            // The amplifier.
            let mut x = [0.0f32; RUN];
            for ((x, l), r) in x.iter_mut().zip(l.iter()).zip(r.iter()) {
                *x = 0.5 * (*l + *r) * gain;
            }
            let mut fine = [0.0; FINE];
            let y = self.over.up::<E>(&x[..n], &mut fine);
            self.amp.run_all::<Root>(y);
            self.over.down::<E>(y, &mut x[..n]);
            let mut low = [0.0f32; RUN];
            for (x, low) in x[..n].iter_mut().zip(&mut low) {
                let y = *x / root;
                let once = self.cross[0].low(y);
                *low = self.cross[1].low(once);
                *x = y - *low;
            }
            // Every path is longer than a run: all of it can go in first.
            self.horn_line.push_all(mem, &x[..n]);
            self.drum_line.push_all(mem, &low[..n]);
            let mut out = [[0.0f32; RUN]; 2];
            for (m, out) in out.iter_mut().enumerate() {
                let mic = if m == 0 { -half } else { half };
                let (mut h, mut facing) = ([0.0f32; RUN], [0.0f32; RUN]);
                for &(turn, later, loud) in &HORN_PATHS[..horn_paths] {
                    let (mut gain, mut d) = ([0.0f32; RUN], [0.0f32; RUN]);
                    for k in 0..RUN {
                        let c = cos_turns(horn_at[k] - mic - turn);
                        d[k] = base + later * rate - horn_r * c;
                        gain[k] = horn_gain(c);
                    }
                    if later == 0.0 {
                        // The way straight from the horn.
                        facing = gain;
                    }
                    let v = match cubic {
                        true => self.horn_line.cubics(mem, &d, n),
                        false => self.horn_line.lins(mem, &d, n),
                    };
                    for k in 0..RUN {
                        h[k] += loud * gain[k] * v[k];
                    }
                }
                for h in &mut h {
                    *h *= horn_norm;
                }
                if cubic {
                    // Its highs are beamed: duller from the side and behind.
                    let mut by = [0.0f32; RUN];
                    for (by, facing) in by.iter_mut().zip(&facing) {
                        let hz = 2_500.0 + 14_000.0 * facing;
                        let w = TAU * hz / rate;
                        *by = w / (1.0 + w);
                    }
                    for (h, by) in h[..n].iter_mut().zip(&by) {
                        *h = self.beam[m].run(*h, *by);
                    }
                }
                let mut drum = [0.0f32; RUN];
                for &(turn, later, loud) in &DRUM_PATHS[..drum_paths] {
                    let (mut gain, mut d) = ([0.0f32; RUN], [0.0f32; RUN]);
                    for k in 0..RUN {
                        let c = cos_turns(drum_at[k] - mic - turn);
                        d[k] = base + later * rate - drum_r * c;
                        gain[k] = loud * (0.6 + 0.4 * c);
                    }
                    let v = self.drum_line.lins(mem, &d, n);
                    for k in 0..RUN {
                        drum[k] += gain[k] * v[k];
                    }
                }
                for k in 0..RUN {
                    out[k] = 0.8 * (horn_level * h[k] + drum_level * (drum[k] * drum_norm));
                }
            }
            let by = self.over.late();
            for ((dry, out), late) in [l, r].into_iter().zip(&out).zip(&mut self.late) {
                late.run(dry, by);
                blended(dry, &out[..n], mix);
            }
        }
    }
}
