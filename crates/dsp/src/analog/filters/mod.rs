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
//!
//! Voices that play together are worked out together, up to eight at once
//! ([`Filter::beside`], [`num`]).

mod cascade;
mod curves;
mod cx;
mod diode;
mod gate;
mod key;
mod models;
mod num;
mod over;
mod svf;

pub use models::{MODELS, POLE_MODES, SINGERS};
pub(crate) use curves::{Bend, Shape};

use std::num::Wrapping;

use super::{Quality, MAX_KNOBS};
use cascade::Cascade;
use curves::Hiss;
use cx::Cx;
use diode::Diode;
use gate::Gate;
use key::Key;
pub use num::ABREAST;
use num::{Num, Numbers, Turn};
use over::{Over, MOST};
use svf::Svf;

use crate::parts::wide::{on_path, Eight, EightWhole, Path};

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
struct Looks<T = f32> {
    /// From the cutoff asked for to the circuit's own frequency.
    tune: T,
    /// How far its cutoff's octaves are from octaves, `fc·(fc/1 kHz)^track`.
    track: T,
    /// The feedback at full resonance.
    k_top: T,
    level_in: T,
    level_out: T,
    hiss: T,
    /// How much of the cutoff leaks to the output, per 10 kHz.
    bleed: T,
    /// The feedback at which it starts to sing, and how many octaves its
    /// cutoff is raised for each unit beyond, against the sag of singing.
    sing: T,
    pull: T,
    /// No hiss, no coupling capacitor, never oversampled.
    plain: bool,
}

impl<T: Num> Numbers<T> for Looks<T> {
    type With<U: Num> = Looks<U>;

    #[inline(always)]
    fn turned<U: Num>(&self, by: &mut impl Turn<T, U>) -> Looks<U> {
        Looks {
            tune: by.one(self.tune),
            track: by.one(self.track),
            k_top: by.one(self.k_top),
            level_in: by.one(self.level_in),
            level_out: by.one(self.level_out),
            hiss: by.one(self.hiss),
            bleed: by.one(self.bleed),
            sing: by.one(self.sing),
            pull: by.one(self.pull),
            plain: self.plain,
        }
    }
}

/// One sample of a circuit.
trait Circuit<T: Num>: Numbers<T> {
    /// Whether [`Circuit::steer`] moves the cutoff by itself, so that the
    /// integrators' gain is worked out every sample even when the cutoff it
    /// is asked for has not moved.
    const STEERS: bool = false;

    fn tick<const Q: u8>(&mut self, x: T, g: T, k: T) -> T;

    /// The cutoff it is lit to and its gain, for one asking for `cutoff`.
    #[inline(always)]
    fn steer(&mut self, cutoff: T, _dt: T) -> (T, T) {
        (cutoff, T::all(1.0))
    }
}

macro_rules! circuit {
    ($t:ident) => {
        impl<T: Num> Circuit<T> for $t<T> {
            #[inline(always)]
            fn tick<const Q: u8>(&mut self, x: T, g: T, k: T) -> T {
                <$t<T>>::tick::<Q>(self, x, g, k)
            }
        }
    };
}
circuit!(Svf);
circuit!(Cascade);
circuit!(Diode);
circuit!(Key);

impl<T: Num> Circuit<T> for Gate<T> {
    const STEERS: bool = true;

    #[inline(always)]
    fn tick<const Q: u8>(&mut self, x: T, g: T, k: T) -> T {
        Gate::<T>::tick::<Q>(self, x, g, k)
    }

    #[inline(always)]
    fn steer(&mut self, cutoff: T, dt: T) -> (T, T) {
        Gate::<T>::steer(self, cutoff, dt)
    }
}

/// Everything round a circuit while it runs.
#[derive(Clone, Copy, Debug)]
struct Round<T: Num = f32> {
    looks: Looks<T>,
    over: Over<T>,
    rate: f32,
    inner: f32,
    hiss: Hiss<T>,
    /// `g` and `k` of the sample before, to move smoothly between at the
    /// inner rate.
    last: [T; 2],
    /// The cutoff and resonance last asked for, and the `k`, cutoff and `g`
    /// worked out from them: a cutoff that holds still costs no `tan`.
    held: Held<T>,
    /// The coupling capacitor: what came in and went out a sample ago, and
    /// its pole.
    dc: [T; 3],
}

impl<T: Num> Round<T> {
    /// As [`Numbers::turned`], with what hisses in it given: a seed is no
    /// number.
    #[inline(always)]
    fn turned<U: Num>(&self, hiss: Hiss<U>, by: &mut impl Turn<T, U>) -> Round<U> {
        let h = &self.held;
        Round {
            looks: self.looks.turned(by),
            over: self.over.turned(by),
            rate: self.rate,
            inner: self.inner,
            hiss,
            last: by.each(&self.last),
            held: Held {
                cutoff: by.one(h.cutoff),
                resonance: by.one(h.resonance),
                k: by.one(h.k),
                fc: by.one(h.fc),
                g: by.one(h.g),
            },
            dc: by.each(&self.dc),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Held<T = f32> {
    cutoff: T,
    resonance: T,
    k: T,
    fc: T,
    g: T,
}

impl Held {
    /// Nothing a caller asks for, so that the first sample works it out.
    const NONE: Held = Held {
        cutoff: f32::NEG_INFINITY,
        resonance: f32::NEG_INFINITY,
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
                last: [0.0; 2],
                held: Held::NONE,
                dc: [0.0, 0.0, 1.0],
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
        r.last = [0.0; 2];
        r.held = Held::NONE;
        (r.dc[0], r.dc[1]) = (0.0, 0.0);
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
        r.dc[2] = 1.0 - std::f32::consts::TAU * 5.0 / self.rate;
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
        let r = &mut self.round;
        let q = self.quality;
        match &mut self.body {
            Body::Svf(b) => run(b, q, r, io, cutoff, resonance, drive),
            Body::Cascade(b) => run(b, q, r, io, cutoff, resonance, drive),
            Body::Diode(b) => run(b, q, r, io, cutoff, resonance, drive),
            Body::Key(b) => run(b, q, r, io, cutoff, resonance, drive),
            Body::Gate(b) => run(b, q, r, io, cutoff, resonance, drive),
        }
    }

    /// Up to eight voices' filters at once, each with samples of its own and
    /// all as many: what [`process`](Self::process) does to each, to the bit,
    /// in little more than the time of one. Voices of one instrument, that
    /// is: filters of another model, quality or rate are done one by one.
    pub fn beside(all: [Option<Job<'_>>; ABREAST], drive: f32) {
        Self::beside_by(Path::best(), all, drive);
    }

    fn beside_by(path: Path, mut all: [Option<Job<'_>>; ABREAST], drive: f32) {
        let mut each = all.iter().flatten().map(|job| &*job.filter);
        let Some(first) = each.next() else { return };
        let alone = all.iter().flatten().count() == 1;
        if alone || !each.all(|f| f.is_like(first)) {
            for job in all.into_iter().flatten() {
                let (io, cutoff, resonance) = (job.io, job.cutoff, job.resonance);
                job.filter.process(io, cutoff, resonance, drive);
            }
            return;
        }
        let all = &mut all;
        on_path!(path, abreast(all: &mut [Option<Job<'_>>; ABREAST], drive: f32));
    }

    /// Whether the two are worked out in the same way, with other numbers.
    fn is_like(&self, o: &Self) -> bool {
        fn bends<const N: usize>(a: &[Bend; N], b: &[Bend; N]) -> bool {
            a.iter().zip(b).all(|(a, b)| a.is_like(b))
        }
        let circuit = match (&self.body, &o.body) {
            (Body::Svf(a), Body::Svf(b)) => bends(&a.bend, &b.bend),
            (Body::Cascade(a), Body::Cascade(b)) => {
                (a.ladder, a.main) == (b.ladder, b.main) && bends(&a.bend, &b.bend)
            }
            (Body::Diode(a), Body::Diode(b)) => bends(&a.bend, &b.bend),
            (Body::Key(a), Body::Key(b)) => a.high == b.high && bends(&a.bend, &b.bend),
            (Body::Gate(a), Body::Gate(b)) => {
                a.mode == b.mode && a.input.is_like(&b.input) && bends(&a.core.bend, &b.core.bend)
            }
            _ => false,
        };
        let round = |f: &Self| {
            let r = &f.round;
            (f.quality, r.looks.plain, r.over.factor(), r.rate)
        };
        circuit && round(self) == round(o)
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

/// Whether there is nothing in `x`, nor in any of it.
#[inline(always)]
fn is_none<T: Num>(x: T) -> bool {
    !differ(x, T::all(0.0))
}

#[inline(always)]
fn differ<T: Num>(a: T, b: T) -> bool {
    a.any_less(b) || b.any_less(a)
}

/// The cutoff a model is asked for, kept where it can be, with its tracking
/// error.
#[inline(always)]
fn aim<T: Num>(l: &Looks<T>, cutoff: T, rate: f32) -> T {
    let top = (0.45 * rate).min(22_000.0);
    let fc = cutoff.most(T::all(5.0)).least(T::all(top));
    if is_none(l.track) {
        fc
    } else {
        let octaves = (fc * T::all(1e-3)).each_by(curves::log2);
        fc * curves::exp2_small(l.track * octaves)
    }
}

/// Where the output's supply holds it, 12 dB over full scale, and how far
/// beyond that it can go at most.
const RAIL: f32 = 4.0;

/// The output, held under `2·RAIL` as a circuit's supply holds it. Nothing
/// played at a sane drive reaches it.
#[inline(always)]
fn rail<T: Num>(y: T) -> T {
    let (top, size) = (T::all(RAIL), y.abs());
    if !top.any_less(size) {
        return y;
    }
    let held = top + top * curves::tanh((size - top) / top);
    held.signed(y).or(y, top, size)
}

/// How much a cutoff is raised at feedback `k` against the sag of singing:
/// at most a tenth of an octave.
#[inline(always)]
fn lift<T: Num>(l: &Looks<T>, k: T) -> T {
    if is_none(l.pull) {
        T::all(1.0)
    } else {
        curves::exp2_small(l.pull * (k - l.sing).most(T::all(0.0)))
    }
}

/// One voice's stretch, in a loop for each way of running it, so that none asks
/// inside it which.
fn run<C: Circuit<f32>>(
    c: &mut C,
    quality: Quality,
    r: &mut Round,
    io: &mut [f32],
    cutoff: &[f32],
    resonance: &[f32],
    drive: f32,
) {
    macro_rules! at {
        ($q:ident) => {
            match r.factor() {
                0 => stretch::<_, _, $q>(c, r, 0, io, cutoff, resonance, drive),
                1 => stretch::<_, _, $q>(c, r, 1, io, cutoff, resonance, drive),
                2 => stretch::<_, _, $q>(c, r, 2, io, cutoff, resonance, drive),
                4 => stretch::<_, _, $q>(c, r, 4, io, cutoff, resonance, drive),
                _ => stretch::<_, _, $q>(c, r, MOST, io, cutoff, resonance, drive),
            }
        };
    }
    match quality {
        Quality::Eco => at!(ECO),
        Quality::Good => at!(GOOD),
        Quality::Best => at!(BEST),
    }
}

impl<T: Num> Round<T> {
    /// How many times it runs for a sample: 0 is once and plain, with no hiss,
    /// no coupling capacitor and nothing bending.
    fn factor(&self) -> usize {
        match self.looks.plain {
            true => 0,
            false => self.over.factor(),
        }
    }
}

/// The samples of `io`, of one voice or of eight, for a circuit that runs
/// `factor` times for each ([`Round::factor`]).
#[inline(always)]
fn stretch<T: Num, C: Circuit<T>, const Q: u8>(
    c: &mut C,
    r: &mut Round<T>,
    factor: usize,
    io: &mut [T],
    cutoff: &[T],
    resonance: &[T],
    drive: f32,
) {
    let n = T::all;
    let l = r.looks;
    let to_g = n(std::f32::consts::PI / r.inner);
    let dt = n(1.0 / r.rate);
    let input = n(drive) * l.level_in;
    // The integrators' gain stops short of where `tan` turns over.
    let g_top = n(curves::tan(1.45));
    let mut held = r.held;
    for ((x, &cut), &res) in io.iter_mut().zip(cutoff).zip(resonance) {
        if differ(cut, held.cutoff) || differ(res, held.resonance) {
            let k = l.k_top * res.most(n(0.0)).least(n(1.0));
            let fc = aim(&l, cut, r.rate) * l.tune * lift(&l, k);
            held = Held {
                cutoff: cut,
                resonance: res,
                k,
                fc,
                g: curves::tan((fc * to_g).least(n(1.45))).least(g_top),
            };
        }
        let k = held.k;
        let (fc, gain) = c.steer(held.fc, dt);
        let g = match C::STEERS {
            true => curves::tan((fc * to_g).least(n(1.45))).least(g_top),
            false => held.g,
        };
        if factor == 0 {
            *x = c.tick::<Q>(*x, g, k);
            continue;
        }
        // The hiss goes in with the signal, white to the given rate.
        let v = *x * input + l.hiss * r.hiss.next();
        let y = if factor == 1 {
            c.tick::<Q>(v, g, k)
        } else {
            let mut buf = [n(0.0); MOST];
            r.over.up(v, &mut buf);
            inner::<T, C, Q>(c, factor, &mut buf, r.last, [g, k]);
            r.over.down(&mut buf)
        };
        r.last = [g, k];
        let out = y * l.level_out * gain + l.bleed * fc * n(1e-4);
        let [x1, y1, pole] = r.dc;
        let held = out - x1 + pole * y1;
        r.dc = [out, held, pole];
        *x = rail(held);
    }
    r.held = held;
}

/// The samples between two of the given rate, the cutoff and the feedback on
/// their way in a straight line. One voice's are laid out one after another
/// rather than looped over, which costs the circuits that oversample a tenth
/// less; for eight that would only be a lot of code.
#[inline(always)]
fn inner<T: Num, C: Circuit<T>, const Q: u8>(
    c: &mut C,
    factor: usize,
    buf: &mut [T; MOST],
    [g0, k0]: [T; 2],
    [g, k]: [T; 2],
) {
    let n = T::all;
    let times = n(factor as f32);
    let (dg, dk) = ((g - g0) / times, (k - k0) / times);
    if factor == 2 && !T::SEVERAL {
        buf[0] = c.tick::<Q>(buf[0], g0 + dg, k0 + dk);
        buf[1] = c.tick::<Q>(buf[1], g, k);
    } else if factor == 4 && !T::SEVERAL {
        buf[0] = c.tick::<Q>(buf[0], g0 + dg, k0 + dk);
        buf[1] = c.tick::<Q>(buf[1], g0 + n(2.0) * dg, k0 + n(2.0) * dk);
        buf[2] = c.tick::<Q>(buf[2], g0 + n(3.0) * dg, k0 + n(3.0) * dk);
        buf[3] = c.tick::<Q>(buf[3], g, k);
    } else {
        for (j, v) in buf[..factor].iter_mut().enumerate() {
            let t = n((j + 1) as f32);
            let (gj, kj) = match j + 1 == factor && factor < MOST {
                true => (g, k),
                false => (g0 + dg * t, k0 + dk * t),
            };
            *v = c.tick::<Q>(*v, gj, kj);
        }
    }
}

/// A voice's filter, and what it is to do to a stretch of samples: see
/// [`Filter::process`].
pub struct Job<'a> {
    pub filter: &'a mut Filter,
    pub io: &'a mut [f32],
    pub cutoff: &'a [f32],
    pub resonance: &'a [f32],
}

/// The most numbers a circuit and what is round it are made of.
const NUMBERS: usize = 224;
/// How many samples are laid side by side at once.
const PIECE: usize = 64;

/// The numbers of eight voices, each number's eight together.
struct Table {
    rows: [[f32; ABREAST]; NUMBERS],
    /// Which number is next.
    at: usize,
}

/// One voice's numbers into its place in the table.
struct Write<'a>(&'a mut Table, usize);
/// Everybody's numbers out of it.
struct Read<'a>(&'a mut Table);
/// And back into it.
struct Keep<'a>(&'a mut Table);
/// One voice's out of it.
struct Back<'a>(&'a mut Table, usize);

impl Table {
    #[inline(always)]
    fn next(&mut self) -> &mut [f32; ABREAST] {
        self.at += 1;
        &mut self.rows[self.at - 1]
    }

    /// From its beginning again.
    fn again(&mut self) -> &mut Self {
        self.at = 0;
        self
    }
}

impl Turn<f32, f32> for Write<'_> {
    #[inline(always)]
    fn one(&mut self, x: f32) -> f32 {
        self.0.next()[self.1] = x;
        x
    }
}

impl<E: Eight> Turn<f32, E> for Read<'_> {
    #[inline(always)]
    fn one(&mut self, _: f32) -> E {
        E::of(self.0.next())
    }
}

impl<E: Eight> Turn<E, f32> for Keep<'_> {
    #[inline(always)]
    fn one(&mut self, x: E) -> f32 {
        x.put(self.0.next());
        0.0
    }
}

impl Turn<f32, f32> for Back<'_> {
    #[inline(always)]
    fn one(&mut self, _: f32) -> f32 {
        self.0.next()[self.1]
    }
}

/// What [`Filter::beside`] does: the voices' numbers laid side by side, their
/// samples too, all of them worked out as one voice is, and the numbers put
/// back.
#[inline(always)]
fn abreast<E: Eight>(all: &mut [Option<Job<'_>>; ABREAST], drive: f32) {
    // In the place of a voice there is not, the first one again, for nobody.
    let first = all.iter().position(Option::is_some).unwrap_or(0);
    let mut who = [first; ABREAST];
    for (k, who) in who.iter_mut().enumerate() {
        if all[k].is_some() {
            *who = k;
        }
    }
    let Some(one) = &all[first] else { return };
    let quality = one.filter.quality;
    let mut table = Table {
        rows: [[0.0; ABREAST]; NUMBERS],
        at: 0,
    };
    let mut seeds = [0u32; ABREAST];
    macro_rules! as_a {
        ($body:ident, $like:expr) => {{
            for (k, &who) in who.iter().enumerate() {
                let Some(job) = &all[who] else { continue };
                let (Body::$body(b), r) = (&job.filter.body, &job.filter.round) else {
                    continue;
                };
                let mut write = Write(table.again(), k);
                b.turned(&mut write);
                r.turned(r.hiss, &mut write);
                Wrapping(seeds[k]) = r.hiss.0;
            }
            let mut read = Read(table.again());
            let mut c = $like.turned(&mut read);
            let mut r = one.filter.round.turned(Hiss(E::Whole::of(&seeds)), &mut read);
            match quality {
                Quality::Eco => pieces::<E, _, ECO>(&mut c, &mut r, all, &who, drive),
                Quality::Good => pieces::<E, _, GOOD>(&mut c, &mut r, all, &who, drive),
                Quality::Best => pieces::<E, _, BEST>(&mut c, &mut r, all, &who, drive),
            }
            let mut keep = Keep(table.again());
            c.turned(&mut keep);
            r.turned(Hiss::new(1), &mut keep);
            let seeds = r.hiss.0.each();
            for (k, job) in all.iter_mut().enumerate() {
                let Some(job) = job else { continue };
                let mut back = Back(table.again(), k);
                if let Body::$body(b) = &mut job.filter.body {
                    *b = b.turned(&mut back);
                }
                let r = &mut job.filter.round;
                *r = r.turned(Hiss(Wrapping(seeds[k])), &mut back);
            }
        }};
    }
    match &one.filter.body {
        Body::Svf(b) => as_a!(Svf, b),
        Body::Cascade(b) => as_a!(Cascade, b),
        Body::Diode(b) => as_a!(Diode, b),
        Body::Key(b) => as_a!(Key, b),
        Body::Gate(b) => as_a!(Gate, b),
    }
}

/// Everybody's samples, [`PIECE`] at a time.
#[inline(always)]
fn pieces<E: Eight, C: Circuit<E>, const Q: u8>(
    c: &mut C,
    r: &mut Round<E>,
    all: &mut [Option<Job<'_>>; ABREAST],
    who: &[usize; ABREAST],
    drive: f32,
) {
    let long = (all.iter().flatten().map(|job| job.io.len()).min()).unwrap_or(0);
    let factor = r.factor();
    for from in (0..long).step_by(PIECE) {
        let n = PIECE.min(long - from);
        let mut io = [E::all(0.0); PIECE];
        let (mut cutoff, mut resonance) = (io, io);
        for (which, to) in [&mut io, &mut cutoff, &mut resonance].into_iter().enumerate() {
            let of = |k: usize| -> &[f32] {
                match &all[who[k]] {
                    Some(job) => match which {
                        0 => &job.io[from..from + n],
                        1 => &job.cutoff[from..from + n],
                        _ => &job.resonance[from..from + n],
                    },
                    None => &[],
                }
            };
            side_by_side(std::array::from_fn(of), &mut to[..n]);
        }
        stretch::<E, C, Q>(c, r, factor, &mut io[..n], &cutoff[..n], &resonance[..n], drive);
        for (at, eight) in io[..n].chunks(8).enumerate() {
            let mut rows = [E::all(0.0); 8];
            rows[..eight.len()].copy_from_slice(eight);
            let turned = E::turned(rows);
            for (job, row) in all.iter_mut().zip(turned) {
                let Some(job) = job else { continue };
                let to = &mut job.io[from + 8 * at..from + n];
                match to.first_chunk_mut::<8>() {
                    Some(to) => row.put(to),
                    None => to.copy_from_slice(&row.each()[..to.len()]),
                }
            }
        }
    }
}

/// Eight stretches of samples, turned to samples of eight.
#[inline(always)]
fn side_by_side<E: Eight>(of: [&[f32]; ABREAST], to: &mut [E]) {
    for (at, to) in to.chunks_mut(8).enumerate() {
        let mut rows = [E::all(0.0); 8];
        for (row, x) in rows.iter_mut().zip(of) {
            let x = &x[8 * at..];
            *row = match x.first_chunk::<8>() {
                Some(x) => E::of(x),
                None => {
                    let mut last = [0.0; 8];
                    last[..x.len()].copy_from_slice(x);
                    E::of(&last)
                }
            };
        }
        to.copy_from_slice(&E::turned(rows)[..to.len()]);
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

    /// Eight voices of `model`, each its own copy, its notes and its knobs
    /// turned in its own way: the filter, what it is given, and where its
    /// cutoff and resonance go.
    fn voices(model: usize, quality: Quality, rate: f32) -> Vec<(Filter, [Vec<f32>; 3])> {
        const LONG: usize = 700;
        let voice = |k: usize| {
            let mut f = Filter::new();
            f.set_model(model);
            f.set_spread(k as u32 + 1, 0.12 * k as f32);
            f.prepare(rate, quality);
            let hz = 55.0 * (1.0 + k as f32);
            let ramp = |t: usize| (hz * t as f32 / rate).fract() * 2.0 - 1.0;
            let io = (0..LONG).map(|t| ramp(t) * [0.2, 1.0, 4.0, 0.0][k % 4]);
            // Some move all the time, some now and then, some never.
            let still = [1, 1, 50, LONG][k / 2];
            let moved = |t: usize| (t / still) as f32 / LONG as f32;
            let cutoff = (0..LONG).map(|t| 60.0 * 300f32.powf(moved(t)) * (1.0 + k as f32));
            let resonance = (0..LONG).map(|t| (0.15 * k as f32 + moved(t)).min(1.0));
            (f, [io.collect(), cutoff.collect(), resonance.collect()])
        };
        (0..ABREAST).map(voice).collect()
    }

    #[test]
    fn voices_beside_each_other_are_what_they_are_alone_to_the_bit() {
        for model in 0..MODELS.len() {
            for (quality, rate) in [
                (Quality::Eco, 48_000.0),
                (Quality::Good, 48_000.0),
                (Quality::Best, 48_000.0),
                (Quality::Best, 96_000.0),
                (Quality::Good, 192_000.0),
            ] {
                let mut alone = voices(model, quality, rate);
                for (f, [io, cutoff, resonance]) in &mut alone {
                    f.process(io, cutoff, resonance, 1.5);
                }
                // All eight; and two with gaps before and between them.
                for here in [0xffu8, 0b0100_0100] {
                    for path in Path::all() {
                        let mut together = voices(model, quality, rate);
                        // In pieces that no eight goes into.
                        for at in (0..700).step_by(100) {
                            let mut each = together.iter_mut();
                            let jobs = std::array::from_fn(|k| {
                                let (f, [io, cutoff, resonance]) = each.next()?;
                                (here >> k & 1 == 1).then(|| Job {
                                    filter: f,
                                    io: &mut io[at..at + 100],
                                    cutoff: &cutoff[at..at + 100],
                                    resonance: &resonance[at..at + 100],
                                })
                            });
                            Filter::beside_by(path, jobs, 1.5);
                        }
                        for (k, (a, b)) in alone.iter().zip(&together).enumerate() {
                            if here >> k & 1 == 0 {
                                continue;
                            }
                            let differs = (a.1[0].iter().zip(&b.1[0]))
                                .position(|(a, b)| a.to_bits() != b.to_bits());
                            let name = MODELS[model].name;
                            assert_eq!(
                                differs, None,
                                "{name} {quality:?} {rate} {path:?} voice {k}"
                            );
                        }
                    }
                }
            }
        }
    }

    struct Count(usize);

    impl Turn<f32, f32> for Count {
        fn one(&mut self, x: f32) -> f32 {
            self.0 += 1;
            x
        }
    }

    #[test]
    fn there_is_room_for_the_numbers_of_every_circuit() {
        let mut most = (0, "");
        for model in 0..MODELS.len() {
            let mut f = Filter::new();
            f.set_model(model);
            f.prepare(8_000.0, Quality::Best);
            let mut count = Count(0);
            f.round.turned(f.round.hiss, &mut count);
            match f.body {
                Body::Svf(b) => drop(b.turned(&mut count)),
                Body::Cascade(b) => drop(b.turned(&mut count)),
                Body::Diode(b) => drop(b.turned(&mut count)),
                Body::Key(b) => drop(b.turned(&mut count)),
                Body::Gate(b) => drop(b.turned(&mut count)),
            }
            most = most.max((count.0, MODELS[model].name));
        }
        assert!(most.0 <= NUMBERS, "{most:?}");
    }
}
