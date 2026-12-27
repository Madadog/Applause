//! **Filters** modelled on the circuits of particular synthesisers.
//!
//! [`Filter`] is one voice's filter. It can be any of [`MODELS`] and changes
//! between them without allocating. Its cutoff and resonance come one per
//! sample, so an envelope, an oscillator or a key can move them at audio rate.
//!
//! # How it is built
//!
//! A model is one of five circuits ([`cascade`], [`diode`], [`key`], [`svf`],
//! [`gate`]) with the numbers that make it a particular machine ([`models`]):
//! which of its parts bend and how ([`curves`]), at what level, how far its
//! resonance goes, how much it hisses. Each circuit is solved with zero-delay
//! feedback (Zavalishin, *The Art of VA Filter Design*): every curve is
//! replaced by a straight line, the loop is solved exactly for that, and the
//! qualities differ in which lines, and at what rate:
//!
//! | quality | curves                              | inner rate          |
//! |---------|-------------------------------------|---------------------|
//! | Eco     | the model's main one, by a secant   | as given            |
//! | Good    | all, by secants (one pass)          | ≥ 88.2 or 176.4 kHz |
//! | Best    | all, then Newton steps until close  | ≥ 352.8 kHz         |
//!
//! At Good the gentle models (and the low-pass gate) run at twice a
//! session's rate and the ones with harder curves at four times; the
//! slewing one runs at Best's rate, and at Best at twice that
//! ([`models::wants`] has the fold-back that decided it). It oversamples
//! ([`over`]) only as far as the rate it is given falls short of that: a
//! voice that already runs at twice or four times the session's rate does
//! not pay twice. A cutoff and resonance that hold still from one sample to
//! the next cost nothing to work out again. Played quietly the three are the same linear
//! filter; driven, Eco is the most different, since only one part of it
//! bends. The tests in `tests/analog_filters.rs` measure how far apart.
//!
//! # What every model has
//!
//! - Hiss: each circuit is fed a little noise of its own, so that one that
//!   can sing starts from it, as a real one does, rather than from nothing.
//! - Spread ([`Filter::set_spread`]): cutoff and tracking off by a little,
//!   stages unmatched, curves off centre, resonance starting earlier or
//!   later, and control bleeding through, a thump when the cutoff jumps.
//! - A coupling capacitor at the output (5 Hz), which takes away the DC a
//!   lopsided curve makes and turns bleed into a thump.
//!
//! "Clean" has none of these and is never oversampled.

mod cascade;
mod curves;
mod cx;
mod diode;
mod gate;
mod key;
mod models;
mod over;
mod svf;

pub use models::{MODELS, POLE_MODES, SINGERS};
pub(crate) use curves::{Bend, Shape};

use super::{Quality, MAX_KNOBS};
use cascade::Cascade;
use curves::Hiss;
use cx::Cx;
use diode::Diode;
use gate::Gate;
use key::Key;
use over::{Over, MOST};
use svf::Svf;

/// How hard a circuit is solved, as a const parameter.
const ECO: u8 = 0;
const GOOD: u8 = 1;
const BEST: u8 = 2;

/// The circuit a model is, with its state.
#[derive(Clone, Copy, Debug)]
enum Body {
    Svf(Svf),
    Cascade(Cascade),
    Diode(Diode),
    Key(Key),
    Gate(Gate),
}

/// What every model has beside its circuit.
#[derive(Clone, Copy, Debug)]
struct Looks {
    /// From the cutoff asked for to the circuit's own frequency.
    tune: f32,
    /// How far its cutoff's octaves are from octaves, `fc·(fc/1 kHz)^track`.
    track: f32,
    /// The feedback at full resonance.
    k_top: f32,
    level_in: f32,
    level_out: f32,
    hiss: f32,
    /// How much of the cutoff leaks to the output, per 10 kHz.
    bleed: f32,
    /// The feedback at which it starts to sing, and how many octaves its
    /// cutoff is raised for each unit beyond, against the sag of singing.
    sing: f32,
    pull: f32,
    /// No hiss, no coupling capacitor, never oversampled.
    plain: bool,
}

/// One sample of a circuit.
trait Circuit {
    /// Whether [`Circuit::steer`] moves the cutoff by itself, so that the
    /// integrators' gain is worked out every sample even when the cutoff it
    /// is asked for has not moved.
    const STEERS: bool = false;

    fn tick<const Q: u8>(&mut self, x: f32, g: f32, k: f32) -> f32;

    /// The cutoff it is lit to and its gain, for one asking for `cutoff`.
    #[inline(always)]
    fn steer(&mut self, cutoff: f32, _dt: f32) -> (f32, f32) {
        (cutoff, 1.0)
    }
}

macro_rules! circuit {
    ($t:ty) => {
        impl Circuit for $t {
            #[inline(always)]
            fn tick<const Q: u8>(&mut self, x: f32, g: f32, k: f32) -> f32 {
                <$t>::tick::<Q>(self, x, g, k)
            }
        }
    };
}
circuit!(Svf);
circuit!(Cascade);
circuit!(Diode);
circuit!(Key);

impl Circuit for Gate {
    const STEERS: bool = true;

    #[inline(always)]
    fn tick<const Q: u8>(&mut self, x: f32, g: f32, k: f32) -> f32 {
        Gate::tick::<Q>(self, x, g, k)
    }

    #[inline(always)]
    fn steer(&mut self, cutoff: f32, dt: f32) -> (f32, f32) {
        Gate::steer(self, cutoff, dt)
    }
}

/// Everything round a circuit while it runs.
#[derive(Clone, Copy, Debug)]
struct Round {
    looks: Looks,
    over: Over,
    rate: f32,
    inner: f32,
    hiss: Hiss,
    /// `g` and `k` of the sample before, to move smoothly between at the
    /// inner rate.
    last: (f32, f32),
    /// The cutoff and resonance last asked for, and the `k`, cutoff and `g`
    /// worked out from them: a cutoff that holds still costs no `tan`.
    held: Held,
    /// The coupling capacitor: what came in and went out a sample ago, and
    /// its pole.
    dc: (f32, f32, f32),
}

#[derive(Clone, Copy, Debug)]
struct Held {
    cutoff: f32,
    resonance: f32,
    k: f32,
    fc: f32,
    g: f32,
}

impl Held {
    /// Nothing a caller asks for, so that the first sample works it out.
    const NONE: Held = Held {
        cutoff: f32::NAN,
        resonance: f32::NAN,
        k: 0.0,
        fc: 0.0,
        g: 0.0,
    };
}

/// A model on paper: its circuit and the numbers in it, for a synthesiser that
/// works out eight of them side by side and has the solving to itself.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Paper {
    pub parts: Parts,
    /// See [`Looks`].
    pub tune: f32,
    pub k_top: f32,
    pub level: f32,
    pub sing: f32,
    pub pull: f32,
}

/// The circuits a [`Paper`] can be of, as [`Cascade`], [`Diode`], [`Key`] and
/// [`Svf`] have them.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Parts {
    Cascade {
        ladder: bool,
        bend: [Bend; 6],
        taps: [f32; 5],
    },
    Diode {
        bend: [Bend; 4],
    },
    Key {
        high: bool,
        band: bool,
        bend: [Bend; 3],
    },
    Svf {
        bend: [Bend; 3],
        taps: [f32; 3],
    },
}

impl Filter {
    /// This model, as it is on paper and set now. A low-pass gate has none.
    pub(crate) fn paper(&self) -> Option<Paper> {
        let l = &self.round.looks;
        let parts = match self.body {
            Body::Cascade(c) => Parts::Cascade {
                ladder: c.ladder,
                bend: c.bend,
                taps: c.taps,
            },
            Body::Diode(d) => Parts::Diode {
                bend: d.bend,
            },
            Body::Key(k) => Parts::Key {
                high: k.high,
                band: k.into_feedback != 0.0,
                bend: k.bend,
            },
            Body::Svf(s) => Parts::Svf {
                bend: s.bend,
                taps: s.taps,
            },
            Body::Gate(_) => return None,
        };
        Some(Paper {
            parts,
            tune: l.tune,
            k_top: l.k_top,
            level: l.level_in,
            sing: l.sing,
            pull: l.pull,
        })
    }
}

/// One voice's filter.
#[derive(Clone, Debug)]
pub struct Filter {
    model: usize,
    rate: f32,
    quality: Quality,
    knobs: [f32; MAX_KNOBS],
    /// How far this copy's parts are from their values on paper.
    spread: f32,
    seed: u32,
    body: Body,
    round: Round,
}

impl Default for Filter {
    fn default() -> Self {
        Self::new()
    }
}

impl Filter {
    pub fn new() -> Self {
        let mut f = Self {
            model: 0,
            rate: 48_000.0,
            quality: Quality::default(),
            knobs: [0.0; MAX_KNOBS],
            spread: 0.0,
            seed: 0,
            body: Body::Svf(Svf::new()),
            round: Round {
                looks: Looks {
                    tune: 1.0,
                    track: 0.0,
                    k_top: 1.0,
                    level_in: 1.0,
                    level_out: 1.0,
                    hiss: 0.0,
                    bleed: 0.0,
                    sing: 0.0,
                    pull: 0.0,
                    plain: true,
                },
                over: Over::new(),
                rate: 48_000.0,
                inner: 48_000.0,
                hiss: Hiss::new(1),
                last: (0.0, 0.0),
                held: Held::NONE,
                dc: (0.0, 0.0, 1.0),
            },
        };
        f.set_model(0);
        f
    }

    /// The sample rate and how hard to work. It may forget what it was doing,
    /// and it **allocates nothing**: a voice calls it on the audio thread when
    /// the rate it runs at changes.
    ///
    /// A filter oversamples by itself only as far as its model needs at
    /// `quality` beyond the `rate` it is given: a voice that already runs at
    /// twice or four times the session's rate does not pay for it twice.
    pub fn prepare(&mut self, rate: f32, quality: Quality) {
        self.rate = rate;
        self.quality = quality;
        self.configure();
        self.reset();
    }

    /// How hard to work, on the audio thread: allocates nothing, and may
    /// clear the state.
    pub fn set_quality(&mut self, quality: Quality) {
        if quality != self.quality {
            self.quality = quality;
            self.configure();
            self.reset();
        }
    }

    pub fn quality(&self) -> Quality {
        self.quality
    }

    /// Which of [`MODELS`] it is. Its knobs go back to that model's defaults
    /// and its state is cleared; nothing is allocated.
    pub fn set_model(&mut self, index: usize) {
        self.model = index.min(MODELS.len() - 1);
        self.knobs = [0.0; MAX_KNOBS];
        for (k, knob) in self.knobs.iter_mut().zip(MODELS[self.model].knobs) {
            *k = knob.default;
        }
        self.configure();
        self.reset();
    }

    pub fn model(&self) -> usize {
        self.model
    }

    /// This copy's own parts: `seed` picks how far its components are from
    /// their values on paper, `amount` how far at most (0 a textbook circuit,
    /// 1 a worn old unit). Two voices with different seeds sound a little
    /// different, as two cards of one machine do.
    pub fn set_spread(&mut self, seed: u32, amount: f32) {
        self.seed = seed;
        self.spread = amount.clamp(0.0, 1.0);
        self.round.hiss = Hiss::new(seed.wrapping_mul(0x9e37_79b9) ^ 0x5bd1_e995);
        self.configure();
    }

    /// One of the model's own knobs, by its index in
    /// [`Model::knobs`](crate::analog::Model). Keeps the state: it may be
    /// turned while it plays.
    pub fn set_knob(&mut self, index: usize, value: f32) {
        if let Some(k) = self.knobs.get_mut(index) {
            *k = value;
            self.configure();
        }
    }

    /// How many times faster than it is given it runs now.
    pub fn oversampling(&self) -> usize {
        self.round.over.factor()
    }

    /// Silence, at once.
    pub fn reset(&mut self) {
        match &mut self.body {
            Body::Svf(b) => b.clear(),
            Body::Cascade(b) => b.clear(),
            Body::Diode(b) => b.clear(),
            Body::Key(b) => b.clear(),
            Body::Gate(b) => b.clear(),
        }
        let r = &mut self.round;
        r.over.clear();
        r.last = (0.0, 0.0);
        r.held = Held::NONE;
        r.dc.0 = 0.0;
        r.dc.1 = 0.0;
    }

    fn configure(&mut self) {
        let (good, best) = models::wants(self.model);
        let want = match self.quality {
            Quality::Eco => 0.0,
            Quality::Good => good,
            Quality::Best => best,
        };
        let mut factor = 1;
        while self.rate * (factor as f32) < want * 0.99 && factor < MOST {
            factor *= 2;
        }
        let r = &mut self.round;
        let inner = self.rate * factor as f32;
        if inner != r.inner || factor != r.over.factor() {
            r.over.set(self.rate, factor);
        }
        r.rate = self.rate;
        r.inner = inner;
        r.held = Held::NONE;
        r.dc.2 = 1.0 - std::f32::consts::TAU * 5.0 / self.rate;
        models::configure(
            self.model,
            self.quality,
            &self.knobs,
            self.seed,
            self.spread,
            inner,
            &mut self.body,
            &mut r.looks,
        );
    }

    /// Filters `io` in place.
    ///
    /// `cutoff` is in hertz, one per sample. `resonance` is one per sample from
    /// 0 to 1: near 1 a circuit that can sing by itself does. `drive` is how
    /// hard the input is pushed in, 1 being a signal of ±1 at the level the
    /// circuit was made for; up to 16 or so is a circuit overdriven as hard
    /// as one can be. Both slices are as long as `io`.
    pub fn process(&mut self, io: &mut [f32], cutoff: &[f32], resonance: &[f32], drive: f32) {
        debug_assert!(cutoff.len() >= io.len() && resonance.len() >= io.len());
        let job = Job {
            io,
            cutoff,
            resonance,
        };
        Self::beside([(self, job)], drive);
    }

    /// Several filters of one model at once, each with samples of its own and
    /// all as many: what [`process`](Self::process) does to each, to the bit.
    ///
    /// A filter spends most of its time waiting for its own last sample. Two
    /// that take turns do their waiting together, and cost little more than
    /// one.
    pub fn beside<const N: usize>(mut all: [(&mut Filter, Job<'_>); N], drive: f32) {
        let (model, quality) = (all[0].0.model, all[0].0.quality);
        let ways = |f: &Filter| (f.round.looks.plain, f.round.over.factor());
        let way = ways(all[0].0);
        let alike = |f: &Filter| f.model == model && f.quality == quality && ways(f) == way;
        if !all.iter().all(|(f, _)| alike(f)) {
            for (f, job) in all {
                Self::beside([(f, job)], drive);
            }
            return;
        }
        macro_rules! run_as {
            ($body:ident) => {{
                let lanes = all.each_mut().map(|(f, job)| match &mut f.body {
                    Body::$body(b) => Lane::new(b, &mut f.round, job, drive),
                    _ => unreachable!("one model is one circuit"),
                });
                match quality {
                    Quality::Eco => run::<_, ECO, N>(lanes),
                    Quality::Good => run::<_, GOOD, N>(lanes),
                    Quality::Best => run::<_, BEST, N>(lanes),
                }
            }};
        }
        match &all[0].0.body {
            Body::Svf(_) => run_as!(Svf),
            Body::Cascade(_) => run_as!(Cascade),
            Body::Diode(_) => run_as!(Diode),
            Body::Key(_) => run_as!(Key),
            Body::Gate(_) => run_as!(Gate),
        }
    }

    /// Its response at `hz`, in dB, at a level where nothing bends: for
    /// drawing. A low-pass gate's is the one it settles to.
    pub fn response(&self, cutoff: f32, resonance: f32, hz: f32) -> f32 {
        let l = &self.round.looks;
        let k = l.k_top * resonance.clamp(0.0, 1.0);
        let fc = aim(l, cutoff, self.rate) * l.tune * lift(l, k);
        let s = Cx::j(f64::from(hz) / f64::from(fc));
        let k = f64::from(k);
        let h = match &self.body {
            Body::Svf(b) => b.response(s, k),
            Body::Cascade(b) => b.response(s, k),
            Body::Diode(b) => b.response(s, k, f64::from(fc)),
            Body::Key(b) => b.response(s, k),
            Body::Gate(b) => b.response(fc, s, k),
        };
        h.db()
    }
}

/// The cutoff a model is asked for, kept where it can be, with its tracking
/// error.
#[inline(always)]
fn aim(l: &Looks, cutoff: f32, rate: f32) -> f32 {
    let top = (0.45 * rate).min(22_000.0);
    let fc = cutoff.clamp(5.0, top);
    if l.track == 0.0 {
        fc
    } else {
        fc * curves::exp2_small(l.track * curves::log2(fc * 1e-3))
    }
}

/// Where the output's supply holds it, 12 dB over full scale, and how far
/// beyond that it can go at most.
const RAIL: f32 = 4.0;

/// The output, held under `2·RAIL` as a circuit's supply holds it. Nothing
/// played at a sane drive reaches it.
#[inline(always)]
fn rail(y: f32) -> f32 {
    if y.abs() <= RAIL {
        y
    } else {
        y.signum() * (RAIL + RAIL * curves::tanh((y.abs() - RAIL) / RAIL))
    }
}

/// How much a cutoff is raised at feedback `k` against the sag of singing:
/// at most a tenth of an octave.
#[inline(always)]
fn lift(l: &Looks, k: f32) -> f32 {
    if l.pull == 0.0 {
        1.0
    } else {
        curves::exp2_small(l.pull * (k - l.sing).max(0.0))
    }
}

/// What a filter is to do to a stretch of samples: see [`Filter::process`].
pub struct Job<'a> {
    pub io: &'a mut [f32],
    pub cutoff: &'a [f32],
    pub resonance: &'a [f32],
}

/// A filter at work on its samples, and what does not change while it is.
struct Lane<'a, C> {
    c: &'a mut C,
    r: &'a mut Round,
    io: &'a mut [f32],
    cutoff: &'a [f32],
    resonance: &'a [f32],
    looks: Looks,
    held: Held,
    to_g: f32,
    dt: f32,
    input: f32,
    /// The integrators' gain stops short of where `tan` turns over.
    g_top: f32,
}

impl<'a, C: Circuit> Lane<'a, C> {
    #[inline(always)]
    fn new(c: &'a mut C, r: &'a mut Round, job: &'a mut Job<'_>, drive: f32) -> Self {
        let looks = r.looks;
        let n = job.io.len();
        Lane {
            looks,
            held: r.held,
            to_g: std::f32::consts::PI / r.inner,
            dt: 1.0 / r.rate,
            input: drive * looks.level_in,
            g_top: curves::tan(1.45),
            c,
            r,
            io: &mut *job.io,
            cutoff: &job.cutoff[..n],
            resonance: &job.resonance[..n],
        }
    }

    /// Sample `i`, for a circuit oversampled `F` times, or plain (no hiss, no
    /// coupling capacitor, nothing bending) for `F = 0`. The inner samples are
    /// laid out one after another rather than looped over, which costs the
    /// circuits that oversample a tenth less.
    #[inline(always)]
    fn one<const Q: u8, const F: usize>(&mut self, i: usize) {
        let (c, r, l) = (&mut *self.c, &mut *self.r, &self.looks);
        let (x, cut, res) = (&mut self.io[i], self.cutoff[i], self.resonance[i]);
        if cut != self.held.cutoff || res != self.held.resonance {
            let k = l.k_top * res.clamp(0.0, 1.0);
            let fc = aim(l, cut, r.rate) * l.tune * lift(l, k);
            let g = curves::tan((fc * self.to_g).min(1.45)).min(self.g_top);
            self.held = Held {
                cutoff: cut,
                resonance: res,
                k,
                fc,
                g,
            };
        }
        let h = &self.held;
        let k = h.k;
        let (fc, gain) = c.steer(h.fc, self.dt);
        let g = if C::STEERS {
            curves::tan((fc * self.to_g).min(1.45)).min(self.g_top)
        } else {
            h.g
        };
        if F == 0 {
            *x = c.tick::<Q>(*x, g, k);
            return;
        }
        // The hiss goes in with the signal, white to the given rate.
        let v = *x * self.input + l.hiss * r.hiss.next();
        let y = if F == 1 {
            c.tick::<Q>(v, g, k)
        } else {
            let mut buf = [0.0f32; MOST];
            r.over.up(v, &mut buf);
            let (g0, k0) = r.last;
            let (dg, dk) = ((g - g0) / F as f32, (k - k0) / F as f32);
            if F == 2 {
                buf[0] = c.tick::<Q>(buf[0], g0 + dg, k0 + dk);
                buf[1] = c.tick::<Q>(buf[1], g, k);
            } else if F == 4 {
                buf[0] = c.tick::<Q>(buf[0], g0 + dg, k0 + dk);
                buf[1] = c.tick::<Q>(buf[1], g0 + 2.0 * dg, k0 + 2.0 * dk);
                buf[2] = c.tick::<Q>(buf[2], g0 + 3.0 * dg, k0 + 3.0 * dk);
                buf[3] = c.tick::<Q>(buf[3], g, k);
            } else {
                for (j, v) in buf[..F].iter_mut().enumerate() {
                    let t = (j + 1) as f32;
                    *v = c.tick::<Q>(*v, g0 + dg * t, k0 + dk * t);
                }
            }
            r.over.down(&mut buf)
        };
        r.last = (g, k);
        let out = y * l.level_out * gain + l.bleed * fc * 1e-4;
        let (x1, y1, pole) = r.dc;
        let held = out - x1 + pole * y1;
        r.dc = (out, held, pole);
        *x = rail(held);
    }
}

#[inline(always)]
fn run<C: Circuit, const Q: u8, const N: usize>(lanes: [Lane<'_, C>; N]) {
    // A loop for each way of running, so that none asks inside it which.
    let r = &lanes[0].r;
    match (r.looks.plain, r.over.factor()) {
        (true, _) => run_at::<C, Q, 0, N>(lanes),
        (_, 1) => run_at::<C, Q, 1, N>(lanes),
        (_, 2) => run_at::<C, Q, 2, N>(lanes),
        (_, 4) => run_at::<C, Q, 4, N>(lanes),
        _ => run_at::<C, Q, MOST, N>(lanes),
    }
}

#[inline(always)]
fn run_at<C: Circuit, const Q: u8, const F: usize, const N: usize>(mut lanes: [Lane<'_, C>; N]) {
    let n = lanes.iter().map(|l| l.io.len()).min().unwrap_or(0);
    for i in 0..n {
        for lane in &mut lanes {
            lane.one::<Q, F>(i);
        }
    }
    for lane in lanes {
        lane.r.held = lane.held;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clean_one_passes_the_bass_and_stops_the_treble() {
        let mut f = Filter::new();
        f.prepare(48_000.0, Quality::Good);
        assert!(f.response(1000.0, 0.0, 100.0).abs() < 0.5);
        assert!(f.response(1000.0, 0.0, 10_000.0) < -30.0);
    }
}
