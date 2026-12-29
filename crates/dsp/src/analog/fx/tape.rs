//! **A tape echo** of the Space Echo kind: a loop of tape past one record
//! head and three playback heads, a motor whose speed is the time, and the
//! sound of the tape itself.
//!
//! * **Heads.** The playback heads sit one, two and three spacings from the
//!   record head, so they repeat at one, two and three times the first head's
//!   delay; a switch picks which are heard (seven ways). What is fed back is
//!   what is heard.
//! * **The motor.** The time knob sets the motor's speed, which takes a few
//!   tenths of a second to follow, and while it moves the tape under the heads
//!   moves faster or slower than it was written: the echoes slide in pitch, down
//!   as it slows.
//! * **Wow and flutter.** The capstan and the pinch roller are never quite
//!   round and the tape never quite even: a slow wander under a hertz, a
//!   flutter near eight and a faint one near twenty-five, each part regular and
//!   part chance. At 100% the slow wander moves the pitch by 1% at most and the
//!   flutter by 0.3%; a machine in good order is about 0.1 to 0.2%.
//! * **The tape.** Recording bends what is loud: magnetisation is a
//!   hysteresis, not a curve. Highs are lifted before the tape and lowered after,
//!   as machines do, so they saturate first. What comes back is lower in the
//!   highs the slower the tape goes (the gap of the head against the length of
//!   a wave on the tape), with a lift in the lows, the *head bump*, whose place
//!   moves with the speed. A little hiss.
//! * **The loop.** Turned past 100% the repeats grow until the tape will not
//!   take more, and hold there, ringing at whatever the loop likes best: the
//!   howl.
//!
//! Qualities differ in the tape. **Best** is the Jiles-Atherton model of
//! magnetic hysteresis at four times the rate (the equations as Chowdhury
//! gives them for tape, "Real-time physical modelling for analog tape
//! machines", DAFx 2019, with the field of the magnetisation on itself, α,
//! taken as nothing; the constants are this file's). Its pinned part follows
//! the curve the tape would follow had it no memory over a field change of
//! `k`, and each step of it is solved exactly, as if that curve stood still
//! over the step: a Runge-Kutta step there is unstable at the knee, and
//! smaller steps cost more and fold more. What is heard is that curve,
//! averaged between samples, read where the solved magnetisation says the
//! field effectively is: a saturated tape is all but square, and read sample
//! by sample it would fold like one. **Good** is the
//! curve that hysteresis traces on average, averaged between samples at twice
//! the rate. **Eco** is that curve averaged between samples at the rate, with
//! a straight-line read of the tape and one pole less in the filters.

use super::over::{Over, FINE, RUN};
use super::parts::{
    cubic_soft, mix_gains, pc, share, sine, Adaa, Drift, Ease, High, Line, Noise, Phase, Root, Svf,
    Take,
};
use super::sums::{exp, ln};
use super::{Knobs, Quality};
use crate::parts::wide::Eight;

pub(super) const HEAD_NAMES: &[&str] = &["1", "2", "3", "1+2", "2+3", "1+3", "1+2+3"];
/// Which heads each position plays.
const HEADS: [[bool; 3]; 7] = [
    [true, false, false],
    [false, true, false],
    [false, false, true],
    [true, true, false],
    [false, true, true],
    [true, false, true],
    [true, true, true],
];

/// The first head's delay at the slowest the motor goes, seconds: the most
/// tape the line must hold is three of it, and the wow.
const SLOWEST: f32 = 0.25;
/// The speed (as the first head's delay, s) at which the head bump and the
/// highs are where the numbers below say.
const NOMINAL: f32 = 0.12;
/// Head bump at nominal speed, Hz, and how much.
const BUMP_HZ: f32 = 85.0;
const BUMP_DB: f32 = 3.5;
/// Where the highs fall away at nominal speed, Hz.
const GAP_HZ: f32 = 7_000.0;

/// Wow and flutter at 100%, as the most the pitch moves (a fraction).
pub(super) const WOW: f32 = 0.01;
pub(super) const FLUTTER: f32 = 0.003;
pub(super) const WOW_HZ: f32 = 0.6;
pub(super) const FLUTTER_HZ: f32 = 8.0;

// The magnetisation of the tape, in units of saturation (Jiles-Atherton).
const JA_A: f64 = 0.33;
const JA_K: f64 = 0.01;
const JA_C: f64 = 0.9;

/// Langevin's function `coth x − 1/x`, its slope, and the area under it from
/// nothing (`ln(sinh x / x)`): from one exponential, and a logarithm for the
/// area. Near nothing, where they would cancel, from their series.
#[inline(always)]
fn langevin(x: f64) -> (f64, f64, f64) {
    let a = x.abs().min(300.0);
    let a2 = a * a;
    let near = (
        a * (1.0 / 3.0 - a2 / 45.0 + 2.0 * a2 * a2 / 945.0),
        1.0 / 3.0 - a2 / 15.0 + 2.0 * a2 * a2 / 189.0,
        a2 / 6.0 - a2 * a2 / 180.0,
    );
    // Both are worked out, for a loop to do several at once: this one from
    // nothing under where it is used.
    let small = a < 1e-2;
    let a = if small { 1e-2 } else { a };
    let e = exp(a);
    let (over_e, over_a) = (1.0 / e, 1.0 / a);
    // Twice the sinh, and one over it.
    let s = e - over_e;
    let over_s = 1.0 / s;
    let far = (
        (e + over_e) * over_s - over_a,
        over_a * over_a - 4.0 * over_s * over_s,
        ln(0.5 * s * over_a),
    );
    (
        (if small { near.0 } else { far.0 }).copysign(x),
        if small { near.1 } else { far.1 },
        if small { near.2 } else { far.2 },
    )
}

/// The tape's magnetisation following the field of the record head.
///
/// Read at each sample, a saturated tape is all but square and folds as a
/// square does; so what is given is the anhysteretic curve (Langevin's
/// function of `h / a`, what the tape would follow had it no memory)
/// averaged between samples, as [`Adaa`] does, read where the solved
/// magnetisation says the field effectively is.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Hysteresis {
    /// The pinned part of the magnetisation, which only moves when the
    /// field pulls it towards the curve.
    pinned: f64,
    h: f64,
    smooth: Svf,
    /// Where the curve was read last, and the area under it there.
    read: f64,
    area: f64,
}

impl Hysteresis {
    /// At `rate`, the rate it runs at.
    pub(super) fn new(rate: f32) -> Self {
        let mut h = Hysteresis::default();
        h.smooth.set(3_000.0, 0.6, rate);
        h
    }

    /// `x` in place. Only what is pinned and what is smoothed go a sample at a
    /// time; the curves, which are most of it, are worked out eight at once.
    #[inline(always)]
    pub(super) fn run(&mut self, x: &mut [f32]) {
        for x in x.chunks_mut(8) {
            let n = x.len();
            let mut h = [0.0f64; 9];
            h[0] = self.h;
            for (h, x) in h[1..].iter_mut().zip(x.iter()) {
                *h = f64::from(*x).clamp(-50.0, 50.0);
            }
            self.h = h[n];
            let (mut free, mut steep, mut fall) = ([0.0f64; 8], [0.0f64; 8], [0.0f64; 8]);
            for k in 0..8 {
                (free[k], steep[k], _) = langevin(h[k + 1] / JA_A);
                fall[k] = exp(-((h[k + 1] - h[k]).abs() / JA_K).min(700.0));
            }
            let mut pinned = [0.0f64; 8];
            for k in 0..n {
                // dM_irr/dH = (M_an − M_irr) / k while the field pulls it on:
                // over a step that falls by e^(−|dH|/k), whatever the step.
                if (free[k] - self.pinned) * (h[k + 1] - h[k]) > 0.0 {
                    self.pinned = free[k] + (self.pinned - free[k]) * fall[k];
                }
                pinned[k] = self.pinned;
            }
            let mut memory = [0.0f32; 8];
            for k in 0..8 {
                let m = (1.0 - JA_C) * pinned[k] + JA_C * free[k];
                // The memory as a field: how far behind the anhysteretic curve
                // the magnetisation is, along it (Cohen's inverse of Langevin's
                // function). On a branch of the loop that is all but constant,
                // where the gap between the magnetisation and the curve is a
                // spike every time the field crosses the knee.
                let m = m.clamp(-0.995, 0.995);
                let along = JA_A * m * (3.0 - m * m) / (1.0 - m * m);
                // Where the curve is flat it does not matter where on it the
                // field is, and the inverse there is too steep to trust: weighed
                // by the slope.
                memory[k] = ((h[k + 1] - along).clamp(-0.3, 0.3) * 3.0 * steep[k]) as f32;
            }
            // The curve, averaged from where it was read last to here.
            let (mut read, mut area) = ([0.0f64; 9], [0.0f64; 9]);
            (read[0], area[0]) = (self.read, self.area);
            for k in 0..n {
                // Smoothed, so that it cannot jump when the field turns round:
                // it moves the curve, and nothing in it is quicker than a few
                // kHz.
                read[k + 1] = f64::from(h[k + 1] as f32 - self.smooth.low(memory[k]));
            }
            for k in 1..9 {
                area[k] = JA_A * langevin(read[k] / JA_A).2;
            }
            let mut y = [0.0f32; 8];
            for k in 0..8 {
                let step = read[k + 1] - read[k];
                let mean = (area[k + 1] - area[k]) / step;
                let here = langevin(0.5 * (read[k + 1] + read[k]) / JA_A).0;
                y[k] = (if step.abs() > 1e-5 { mean } else { here }) as f32;
            }
            (self.read, self.area) = (read[n], area[n]);
            x.copy_from_slice(&y[..n]);
        }
    }
}

/// The average of the hysteresis: level for what is quiet, giving way to
/// 0.9 of saturation.
#[inline(always)]
fn bend_good(adaa: &mut Adaa, x: &mut [f32]) {
    for x in x.iter_mut() {
        *x /= 0.9;
    }
    adaa.run_all::<Root>(x);
    for x in x {
        *x *= 0.9;
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Tape {
    quality: Quality,
    rate: f32,
    tape: Line,
    over: Over,
    ja: Hysteresis,
    adaa: Adaa,
    speed: Ease,
    by_motor: f32,
    wow: Phase,
    flutter: Phase,
    wander: Drift,
    jitter: Drift,
    emphasis: Svf,
    deemphasis: Svf,
    bump: Svf,
    gap: [Svf; 2],
    bass: Svf,
    treble: Svf,
    dc: High,
    by_dc: f32,
    noise: Noise,
    back: f32,
    set_for: f32,
}

impl Tape {
    pub(super) fn new(rate: f32, quality: Quality, seed: u32, take: &mut Take) -> Self {
        let times = match quality {
            Quality::Eco => 1,
            Quality::Good => 2,
            Quality::Best => 4,
        };
        let longest = 3.0 * SLOWEST + 0.01 + 0.004;
        let mut t = Tape {
            quality,
            rate,
            tape: take.line((longest * rate) as usize + 64),
            over: Over::new(times),
            ja: Hysteresis::new(rate * times as f32),
            adaa: Adaa::default(),
            speed: Ease { now: 0.0 },
            by_motor: share(1.2, rate),
            wow: Phase::default(),
            flutter: Phase(0.3),
            wander: Drift::new(seed, 0.8, rate),
            jitter: Drift::new(seed ^ 0xABCD, 25.0, rate),
            emphasis: Svf::default(),
            deemphasis: Svf::default(),
            bump: Svf::default(),
            gap: [Svf::default(); 2],
            bass: Svf::default(),
            treble: Svf::default(),
            dc: High::default(),
            by_dc: share(25.0, rate),
            noise: Noise::new(seed ^ 0x1234),
            back: 0.0,
            set_for: 0.0,
        };
        t.emphasis.set(3_000.0, 0.6, rate);
        t.deemphasis.set(3_000.0, 0.6, rate);
        t.bass.set(150.0, 0.6, rate);
        t.treble.set(4_000.0, 0.6, rate);
        t
    }

    /// The filters that move with the speed: worked out again when it has
    /// moved by more than a hundredth.
    fn follow(&mut self, first: f32) {
        let ratio = NOMINAL / first;
        self.bump.set(BUMP_HZ * ratio, 1.2, self.rate);
        let gap = (GAP_HZ * ratio).min(0.45 * self.rate);
        self.gap[0].set(gap, 0.54, self.rate);
        self.gap[1].set(gap, 1.31, self.rate);
        self.set_for = first;
    }

    #[inline(always)]
    pub(super) fn run<E: Eight>(
        &mut self,
        mem: &mut [f32],
        k: &Knobs,
        l: &mut [f32],
        r: &mut [f32],
    ) {
        let first = k[0].clamp(50.0, 1000.0 * SLOWEST) * 0.001;
        let heads = HEADS[(k[1].max(0.0) as usize).min(6)];
        let feed = pc(k[2]).min(1.3);
        let (dry, wet) = mix_gains(pc(k[3]));
        let wow = pc(k[4]).min(1.0);
        let drive = 10f32.powf(k[5].clamp(-12.0, 18.0) / 20.0);
        let bass = 10f32.powf(k[6].clamp(-12.0, 12.0) / 20.0);
        let treble = 10f32.powf(k[7].clamp(-12.0, 12.0) / 20.0);
        if self.speed.now == 0.0 {
            self.speed.now = first;
        }
        let eco = self.quality == Quality::Eco;
        let rate = self.rate;
        // Wow and flutter as how far the tape is from where it should be, in
        // samples: a pitch that moves by `d` at `f` Hz is a delay that moves
        // by d / (2π f) seconds.
        let wow_s = wow * WOW / (std::f32::consts::TAU * WOW_HZ) * rate;
        let flutter_s = wow * FLUTTER / (std::f32::consts::TAU * FLUTTER_HZ) * rate;
        let jitter_s = wow * 0.3 * FLUTTER / (std::f32::consts::TAU * 25.0) * rate;
        let late = self.over.late() as f32;
        let bump = 10f32.powf(BUMP_DB / 20.0);
        let quality = self.quality;
        let count = heads.iter().filter(|h| **h).count() as f32;
        // So that 100% is where the loop gives back what it was given, at
        // the frequency it likes best.
        let back = 1.0 / (count * bump);
        for (l, r) in l.chunks_mut(RUN).zip(r.chunks_mut(RUN)) {
            let n = l.len();
            // Every head is much further along the tape than a run is long, so
            // what they play all of it is there before any of it is recorded.
            let mut echo = [0.0f32; RUN];
            for (k, echo) in echo[..n].iter_mut().enumerate() {
                let t = self.speed.to(first, self.by_motor);
                if (t - self.set_for).abs() > 0.01 * self.set_for {
                    self.follow(t);
                }
                // Where the tape is, against where it should be.
                let wander = 0.75 * sine(self.wow.step(WOW_HZ, rate)) + 0.12 * self.wander.next();
                let shake = sine(self.flutter.step(FLUTTER_HZ, rate));
                let off = wow_s * wander + flutter_s * shake + jitter_s * self.jitter.next();
                // Play: each head the tape has reached.
                let tape = self.tape.ahead(k + 1);
                let mut y = 0.0;
                for (h, on) in heads.iter().enumerate() {
                    if *on {
                        let d = ((h + 1) as f32 * t * rate + off - late).max(RUN as f32 + 2.0);
                        y += if eco {
                            tape.lin(mem, d)
                        } else {
                            tape.cubic(mem, d)
                        };
                    }
                }
                y = self.bump.bell(y, bump);
                y = self.gap[0].low(y);
                if !eco {
                    y = self.gap[1].low(y);
                }
                y = self.dc.run(y, self.by_dc);
                y = self.bass.shelf_low(y, bass);
                *echo = self.treble.shelf_high(y, treble);
            }
            // Record: what comes in and what is fed back, lifted in the highs,
            // onto the tape.
            let mut into = [0.0f32; RUN];
            for (k, into) in into[..n].iter_mut().enumerate() {
                let x = 0.5 * (l[k] + r[k]) * drive;
                *into = x + feed * self.back;
                // The loop is held by the tape; this only stops a wild knob.
                self.back = 1.5 * cubic_soft(back * echo[k] / 1.5);
                if !eco {
                    *into = self.emphasis.shelf_high(*into, 2.0);
                }
            }
            let into = &mut into[..n];
            let mut fine = [0.0; FINE];
            let v = self.over.up::<E>(into, &mut fine);
            match quality {
                Quality::Best => self.ja.run(v),
                _ => bend_good(&mut self.adaa, v),
            }
            self.over.down::<E>(v, into);
            for x in into.iter_mut() {
                if !eco {
                    *x = self.deemphasis.shelf_high(*x, 0.5);
                }
                *x += 3e-5 * self.noise.hiss();
            }
            self.tape.push_all(mem, into);
            for ((l, r), echo) in l.iter_mut().zip(r.iter_mut()).zip(&echo) {
                let out = echo / drive;
                *l = dry * *l + wet * out;
                *r = dry * *r + wet * out;
            }
        }
    }

    pub(super) fn tail(k: &Knobs) -> f32 {
        // The loop gives back `feed` of what it is given at best.
        let feed = pc(k[2]).min(1.3);
        if feed >= 0.99 {
            return f32::INFINITY;
        }
        let first = k[0].clamp(50.0, 250.0) * 0.001;
        let heads = HEADS[(k[1].max(0.0) as usize).min(6)];
        let last = heads.iter().rposition(|h| *h).unwrap_or(0) as f32 + 1.0;
        last * first * (1.0 + (1e-3f32).ln() / feed.max(1e-3).ln())
    }
}
