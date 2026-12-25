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

use super::parts::{
    cubic_soft, mix_gains, pc, share, sine, Adaa, Drift, Ease, High, Line, Noise, Over, Phase,
    Root, Svf, Take,
};
use super::{Knobs, Quality};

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

/// Langevin's function `coth x − 1/x` and its slope, from one exponential.
#[inline]
fn langevin(x: f64) -> (f64, f64) {
    let (l, dl, _) = langevin_area(x, false);
    (l, dl)
}

/// Langevin's function, its slope, and, if `area`, the area under it from
/// nothing (`ln(sinh x / x)`): from one exponential, and a logarithm for the
/// area. Near nothing, where they would cancel, from their series.
#[inline]
fn langevin_area(x: f64, area: bool) -> (f64, f64, f64) {
    let a = x.abs();
    if a < 1e-2 {
        let a2 = a * a;
        return (
            x * (1.0 / 3.0 - a2 / 45.0 + 2.0 * a2 * a2 / 945.0),
            1.0 / 3.0 - a2 / 15.0 + 2.0 * a2 * a2 / 189.0,
            a2 / 6.0 - a2 * a2 / 180.0,
        );
    }
    let a = a.min(300.0);
    let e = a.exp();
    let (over_e, over_a) = (1.0 / e, 1.0 / a);
    // Twice the sinh, and one over it.
    let s = e - over_e;
    let over_s = 1.0 / s;
    let l = (e + over_e) * over_s - over_a;
    let dl = over_a * over_a - 4.0 * over_s * over_s;
    let under = if area { (0.5 * s * over_a).ln() } else { 0.0 };
    (l.copysign(x), dl, under)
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

    #[inline]
    pub(super) fn run(&mut self, x: f32) -> f32 {
        let h = f64::from(x).clamp(-50.0, 50.0);
        let dh = h - self.h;
        self.h = h;
        let (free, steep, _) = langevin_area(h / JA_A, false);
        // dM_irr/dH = (M_an − M_irr) / k while the field pulls it on: over a
        // step that falls by e^(−|dH|/k), whatever the step.
        if (free - self.pinned) * dh > 0.0 {
            self.pinned = free + (self.pinned - free) * (-dh.abs() / JA_K).exp();
        }
        let m = (1.0 - JA_C) * self.pinned + JA_C * free;
        // The memory as a field: how far behind the anhysteretic curve the
        // magnetisation is, along it (Cohen's inverse of Langevin's
        // function). On a branch of the loop that is all but constant, where
        // the gap between the magnetisation and the curve is a spike every
        // time the field crosses the knee.
        let m = m.clamp(-0.995, 0.995);
        let along = JA_A * m * (3.0 - m * m) / (1.0 - m * m);
        // Where the curve is flat it does not matter where on it the field is,
        // and the inverse there is too steep to trust: weighed by the slope.
        let memory = ((h - along).clamp(-0.3, 0.3) * 3.0 * steep) as f32;
        // Smoothed, so that it cannot jump when the field turns round: it
        // moves the curve, and nothing in it is quicker than a few kHz.
        let memory = self.smooth.low(memory);
        // The curve, averaged from where it was read last to here.
        let read = f64::from(h as f32 - memory);
        let area = JA_A * langevin_area(read / JA_A, true).2;
        let step = read - self.read;
        let y = if step.abs() > 1e-5 {
            (area - self.area) / step
        } else {
            langevin(0.5 * (read + self.read) / JA_A).0
        };
        (self.read, self.area) = (read, area);
        y as f32
    }
}

/// The average of the hysteresis: level for what is quiet, giving way to
/// 0.9 of saturation.
#[inline]
fn bend_good(adaa: &mut Adaa, x: f32) -> f32 {
    0.9 * adaa.run::<Root>(x / 0.9)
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

    pub(super) fn run(&mut self, mem: &mut [f32], k: &Knobs, l: &mut [f32], r: &mut [f32]) {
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
        for (l, r) in l.iter_mut().zip(r.iter_mut()) {
            let t = self.speed.to(first, self.by_motor);
            if (t - self.set_for).abs() > 0.01 * self.set_for {
                self.follow(t);
            }
            // Where the tape is, against where it should be.
            let wander = 0.75 * sine(self.wow.step(WOW_HZ, rate)) + 0.12 * self.wander.next();
            let shake = sine(self.flutter.step(FLUTTER_HZ, rate));
            let off = wow_s * wander + flutter_s * shake + jitter_s * self.jitter.next();
            // Record: what comes in and what is fed back, lifted in the highs,
            // onto the tape.
            let x = 0.5 * (*l + *r) * drive;
            let mut into = x + feed * self.back;
            if !eco {
                into = self.emphasis.shelf_high(into, 2.0);
            }
            let (over, ja, adaa) = (&mut self.over, &mut self.ja, &mut self.adaa);
            let rec = over.run([into, 0.0], |[v, _]| {
                let y = match quality {
                    Quality::Best => ja.run(v),
                    _ => bend_good(adaa, v),
                };
                [y, 0.0]
            })[0];
            let rec = if eco {
                rec
            } else {
                self.deemphasis.shelf_high(rec, 0.5)
            };
            self.tape.push(mem, rec + 3e-5 * self.noise.hiss());
            // Play: each head the tape has reached.
            let mut echo = 0.0;
            for (h, on) in heads.iter().enumerate() {
                if *on {
                    let d = ((h + 1) as f32 * t * rate + off - late).max(2.0);
                    echo += if eco {
                        self.tape.lin(mem, d)
                    } else {
                        self.tape.cubic(mem, d)
                    };
                }
            }
            echo = self.bump.bell(echo, bump);
            echo = self.gap[0].low(echo);
            if !eco {
                echo = self.gap[1].low(echo);
            }
            echo = self.dc.run(echo, self.by_dc);
            echo = self.bass.shelf_low(echo, bass);
            echo = self.treble.shelf_high(echo, treble);
            // The loop is held by the tape; this only stops a wild knob.
            self.back = 1.5 * cubic_soft(back * echo / 1.5);
            let out = echo / drive;
            *l = dry * *l + wet * out;
            *r = dry * *r + wet * out;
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
