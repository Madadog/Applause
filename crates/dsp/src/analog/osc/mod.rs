//! **Oscillators** modelled on the cores of particular synthesisers, with no
//! aliasing.
//!
//! [`Osc`] is one oscillator. It can be any of [`MODELS`] and changes between
//! them without allocating. Every sample it is told its pitch, its linear FM,
//! its pulse width and whether a master has just reset ([`Drive`]), and gives
//! five outputs ([`OUTS`] says what each carries for each model: mostly saw,
//! pulse, triangle, sine and a sub-octave square).
//!
//! # What makes each one itself
//!
//! | model | core | particular |
//! |---|---|---|
//! | Saw Core | a capacitor charged by the exponential converter, emptied by a reset transistor | the reset takes 3 µs: a dip below the bottom of every cycle, a spike on the tip of the triangle made from it, and high notes going flat where the trimmer does not quite make up for it |
//! | CEM3340 | the Curtis chip of the polysynths of about 1980 | a 1 µs reset, temperature compensated (little drift), pulse from 0 to 100%, soft sync near the end of a cycle |
//! | DCO | an integrator reset by a counter of an 8 MHz clock | no drift; every period a whole number of clock ticks (the top octave a cent or two off), the frequency taken once a cycle, a sub from a flip-flop, pulse from 50% to 5% |
//! | MS-20 | a discrete saw core | a falling saw, square waves tilted by strong AC coupling, a rounded triangle, poor tracking at the top |
//! | ARP 2600 | a saw core with a sine shaper | the slightly lopsided sine of its shaper; the drift and slow warm-up it is known for |
//! | Triangle Core | a capacitor charged up and down by a switched current | the triangle is the core; the saw made from it by flipping every other half, with a small glitch where it switches; through-zero FM; soft sync reverses it |
//! | Complex | a west-coast complex oscillator, after the Buchla 259 | a modulation oscillator inside, through-zero FM and AM of the principal, whose sine goes through a timbre folder with a symmetry |
//!
//! Every copy is tuned a little differently ([`Osc::set_spread`]), wanders
//! slowly, and warms up: all of it scaled by how worn the machine is. Whatever
//! goes into an exponential converter tracks less well at the extremes: high
//! notes go flat from the converter's bulk resistance, and a saw core's reset
//! time adds to every period.
//!
//! # No aliasing
//!
//! Each wave is made of straight pieces, so all of its spectrum is in its
//! corners, and each corner is band limited where it happens (`edges`): a
//! jump by a band-limited step, a bend by its integral, each placed by the
//! fraction of a sample at which it fell. That covers resets, pulse edges,
//! triangle tips, hard sync and reverse sync. The folder of the complex
//! oscillator has its antiderivative taken (`folder`).
//!
//! What is left is the curve of FM: an oscillator swept fast enough has
//! sidebands past half the rate whatever its corners do. So the oscillator
//! runs at [`times`] the rate it is heard at, 1 at Eco, 2 at Good and 4 at
//! Best, and [`Down`] brings it back. Measured in `tests/analog_osc.rs` at
//! 48 kHz: the loudest thing below 20 kHz that is not a partial, in dB under
//! the loudest partial, over the top octave (1 to 4.2 kHz), plain, hard synced
//! to a master 2.37 times lower, and with linear FM half deep at its own
//! frequency. A Blackman-Harris window sees down to −92.
//!
//! | | plain | hard sync | FM |
//! |---|---|---|---|
//! | Eco, saw and triangle cores | −75 | −65 | −48 |
//! | Good | −92 | −78 | −60 to −62 |
//! | Best | −93 | −92 | −72 to −74 |
//! | Complex, Eco / Good / Best | −93 / −93 / −93 | −76 / −76 / −75 | −51 / −93 / −93 |
//!
//! Eco folds back more: it runs at the rate it is heard, so anything
//! modulated at audio rate does. Except the complex oscillator, which at Eco
//! runs as at Good, at twice the rate, and brings each output it makes back
//! down itself (`down::Halve`): its folder makes partials far past what Eco
//! can hold (a 4 kHz sine three times over has them to 30 kHz), and at the
//! rate itself it folded back 26 dB down plain and as loud as itself synced.
//!
//! The complex oscillator is the hard one. It is a sine, which has corners of
//! every order where a sync cuts it, and a folder after that. Its sine is
//! made from its phase, not shaped from the band-limited triangle, so that a
//! sync's jump is band limited after the folder, not before it (where the
//! folder folds the jump's ripple). The jump's value, slope, curve and the
//! curve's slope are each band limited, the modulator's part in them
//! included, and the phase is moved by the modulator exactly, sample by
//! sample: by the newest value of the modulator alone it was off by an amount
//! that depended on where in the sample the sync fell, which no table puts
//! right. The folder runs at twice the rate at Good (`folder`). Synced at
//! 10 kHz in the top octave that took it from −35 to −76 at Good and from −56
//! to −75 at Best. It costs more for it: 244, 185 and 276 ns a heard sample
//! at Eco, Good and Best, every output wanted (Eco the most, each of its
//! outputs brought down by itself), where it was 63, 119 and 232
//! (`what_each_oscillator_costs`, optimised).

mod down;
mod edges;
mod folder;
pub mod noise;

pub use down::Down;
use down::Halve;
pub use edges::DELAY;

use super::{Knob, Model, Quality, MAX_KNOBS};
use crate::parts::whole::fract;
use crate::synth::fast;
use edges::{Edges, Kernel};
use folder::{Folder, Jump};

/// How many times the rate it is heard at an oscillator runs at, by quality.
pub fn times(q: Quality) -> usize {
    match q {
        Quality::Eco => 1,
        Quality::Good => 2,
        Quality::Best => 4,
    }
}

/// Middle C, which a pitch of 0 is.
pub const MIDDLE_C: f32 = 261.625_58;

/// How much further off than a sample goes anything has to be for it to be
/// certain, however a division would round, that it is not reached in it.
const CLEAR: f32 = 1.000_1;

/// The outputs, by index.
pub const SAW: usize = 0;
pub const PULSE: usize = 1;
pub const TRI: usize = 2;
pub const SINE: usize = 3;
pub const SUB: usize = 4;
/// How many outputs every oscillator has.
pub const N_OUTS: usize = 5;

const COMPLEX_KNOBS: &[Knob] = &[
    Knob::new("Ratio", 0.25, 8.0, 1.0).log(),
    Knob::new("Index", 0.0, 4.0, 0.0),
    Knob::new("Timbre", 0.0, 1.0, 0.0),
    Knob::new("Symmetry", -1.0, 1.0, 0.0),
    Knob::new("AM", 0.0, 1.0, 0.0),
    Knob::switch("Mod wave", &["Sine", "Triangle", "Square"]),
];

/// Every oscillator, in the order the list shows them. A saved patch holds an
/// index into this: add at the end, never reorder.
pub static MODELS: &[Model] = &[
    Model {
        name: "Saw Core",
        after: "A discrete sawtooth core of the 1970s: a capacitor charged by the exponential \
                converter and emptied by a reset transistor. The reset takes a few microseconds, \
                which leaves a dip under every cycle, a spike on the triangle made from it, and \
                high notes a little flat.",
        knobs: &[],
    },
    Model {
        name: "CEM3340",
        after: "The Curtis CEM3340 of the polysynths of about 1980 (Prophet-5 rev 3, OB-Xa, \
                Memorymoog): a fast reset, a temperature-compensated converter that hardly \
                drifts, pulse width all the way from 0 to 100%, linear FM, hard and soft sync.",
        knobs: &[],
    },
    Model {
        name: "DCO",
        after: "A digitally controlled oscillator, as in the Roland Junos of the 1980s: an \
                integrator reset by a counter of an 8 MHz clock. It never drifts; its period is a \
                whole number of clock ticks, it takes a new frequency once a cycle, and its sub \
                is a flip-flop. Pulse from 50% down to 5%.",
        knobs: &[],
    },
    Model {
        name: "MS-20",
        after: "The Korg MS-20's discrete oscillator: a falling saw, squares tilted by strong AC \
                coupling, a rounded triangle, and tracking that goes flat at the top.",
        knobs: &[],
    },
    Model {
        name: "ARP 2600",
        after: "The ARP 2600's oscillator: a saw core whose triangle goes through a shaper to a \
                slightly lopsided sine. It drifts, and takes the longest of all to warm up.",
        knobs: &[],
    },
    Model {
        name: "Triangle Core",
        after: "A triangle core, as in many modular oscillators: a capacitor charged up and down \
                in turn. The saw is made by flipping every other half of the triangle, with a \
                small glitch where it switches. Through-zero FM; soft sync reverses it.",
        knobs: &[],
    },
    Model {
        name: "Complex",
        after: "A west-coast complex oscillator, after the Buchla 259: a modulation oscillator \
                inside it moves the principal by through-zero FM and AM, and the principal's sine \
                goes through a timbre folder with a symmetry control. It works as hard at Eco as \
                at Good, and costs as much there: its folder folds back too much otherwise.",
        knobs: COMPLEX_KNOBS,
    },
];

/// What each output carries, by model, for the face.
pub static OUTS: &[[&str; N_OUTS]] = &[
    ["Saw", "Pulse", "Tri", "Sine", "Sub"],
    ["Saw", "Pulse", "Tri", "Sine", "Sub"],
    ["Saw", "Pulse", "Tri", "Sine", "Sub"],
    ["Saw", "Pulse", "Tri", "Sine", "Sub"],
    ["Saw", "Pulse", "Tri", "Sine", "Sub"],
    ["Saw", "Pulse", "Tri", "Sine", "Sub"],
    ["Timbre", "Mod sq", "Mod tri", "Sine", "Sub"],
];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Core {
    Saw,
    Dco,
    Triangle,
    Complex,
}

/// What a soft sync is, for the model.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Soft {
    /// Resets only if the ramp is past this share of its cycle.
    Window(f32),
    /// Turns the core round.
    Reverse,
}

/// How the sine is made.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Sine {
    /// A differential pair driven by the triangle: `tanh(k (t + offset))`.
    Pair { k: f32, offset: f32 },
    /// A computed sine of the phase.
    True,
}

/// What a model is, in numbers. Times in microseconds, drift in cents at
/// Analog 1.
#[derive(Clone, Copy, Debug)]
struct Character {
    core: Core,
    /// How long the reset takes.
    reset_us: f32,
    /// How far under the bottom of the ramp the reset pulls it.
    dip: f32,
    /// How much of the reset's flattening the high-frequency trimmer makes up.
    trim: f32,
    /// How flat the converter goes at 10 kHz, in cents.
    bulk: f32,
    /// +1 for a rising saw, −1 for a falling one.
    saw_sign: f32,
    /// The corner of the coupling capacitor on the saw, pulse and sub, in Hz.
    coupling: f32,
    /// The narrowest and the widest pulse.
    widths: (f32, f32),
    /// How round the triangle's tips are: 0 sharp, 1 as round as a sine's.
    round: f32,
    sine: Sine,
    /// Slow wander.
    drift: f32,
    /// How far out it is when switched on, and how long it takes to settle, in
    /// seconds.
    warm: (f32, f32),
    /// How far apart two copies are tuned.
    spread: f32,
    soft: Soft,
}

static CHARACTERS: [Character; 7] = [
    // Saw Core
    Character {
        core: Core::Saw,
        reset_us: 3.0,
        dip: 0.06,
        trim: 0.8,
        bulk: 12.0,
        saw_sign: 1.0,
        coupling: 8.0,
        widths: (0.05, 0.95),
        round: 0.1,
        sine: Sine::Pair {
            k: 1.5,
            offset: 0.02,
        },
        drift: 4.0,
        warm: (6.0, 180.0),
        spread: 3.0,
        soft: Soft::Window(0.8),
    },
    // CEM3340
    Character {
        core: Core::Saw,
        reset_us: 1.0,
        dip: 0.02,
        trim: 0.92,
        bulk: 4.0,
        saw_sign: 1.0,
        coupling: 5.0,
        widths: (0.0, 1.0),
        round: 0.05,
        sine: Sine::Pair {
            k: 1.7,
            offset: 0.0,
        },
        drift: 1.0,
        warm: (2.0, 60.0),
        spread: 2.0,
        soft: Soft::Window(0.9),
    },
    // DCO
    Character {
        core: Core::Dco,
        reset_us: 0.0,
        dip: 0.0,
        trim: 1.0,
        bulk: 0.0,
        saw_sign: 1.0,
        coupling: 3.0,
        widths: (0.05, 0.5),
        round: 0.0,
        sine: Sine::Pair {
            k: 1.6,
            offset: 0.0,
        },
        drift: 0.0,
        warm: (0.0, 1.0),
        spread: 0.3,
        soft: Soft::Window(1.0),
    },
    // MS-20
    Character {
        core: Core::Saw,
        reset_us: 4.0,
        dip: 0.08,
        trim: 0.6,
        bulk: 20.0,
        saw_sign: -1.0,
        coupling: 15.0,
        widths: (0.05, 0.5),
        round: 0.6,
        sine: Sine::Pair {
            k: 1.3,
            offset: 0.04,
        },
        drift: 6.0,
        warm: (10.0, 240.0),
        spread: 5.0,
        soft: Soft::Window(0.85),
    },
    // ARP 2600
    Character {
        core: Core::Saw,
        reset_us: 2.5,
        dip: 0.04,
        trim: 0.85,
        bulk: 8.0,
        saw_sign: 1.0,
        coupling: 2.0,
        widths: (0.05, 0.95),
        round: 0.15,
        sine: Sine::Pair {
            k: 1.55,
            offset: 0.03,
        },
        drift: 10.0,
        warm: (25.0, 600.0),
        spread: 4.0,
        soft: Soft::Window(1.0),
    },
    // Triangle Core
    Character {
        core: Core::Triangle,
        reset_us: 0.0,
        dip: 0.02,
        trim: 1.0,
        bulk: 10.0,
        saw_sign: 1.0,
        coupling: 3.0,
        widths: (0.02, 0.98),
        round: 0.0,
        sine: Sine::Pair {
            k: 1.6,
            offset: 0.01,
        },
        drift: 5.0,
        warm: (8.0, 200.0),
        spread: 4.0,
        soft: Soft::Reverse,
    },
    // Complex
    Character {
        core: Core::Complex,
        reset_us: 0.0,
        dip: 0.0,
        trim: 1.0,
        bulk: 8.0,
        saw_sign: 1.0,
        coupling: 0.0,
        widths: (0.5, 0.5),
        round: 0.0,
        sine: Sine::True,
        drift: 4.0,
        warm: (6.0, 240.0),
        spread: 3.0,
        soft: Soft::Window(1.0),
    },
];

/// One sample's worth of what an oscillator is told.
#[derive(Clone, Copy, Debug)]
pub struct Drive {
    /// Octaves from middle C, through the exponential converter.
    pub pitch: f32,
    /// Linear FM, as a share of the frequency: +1 doubles it, −1 stops it (or,
    /// through zero, more than −1 runs it backwards).
    pub linear: f32,
    /// The pulse's share of the cycle, 0 to 1. Each model keeps it within its
    /// own range.
    pub width: f32,
    /// How many samples ago a master reset, if it did in this one: 0 to 1, or
    /// below 0 for no sync.
    pub sync: f32,
    /// Whether a sync is the model's soft kind, not hard.
    pub soft: bool,
}

impl Default for Drive {
    fn default() -> Self {
        Self {
            pitch: 0.0,
            linear: 0.0,
            width: 0.5,
            sync: -1.0,
            soft: false,
        }
    }
}

/// Which outputs are wanted: bit `i` for output `i`.
pub type Wanted = u8;
pub const ALL: Wanted = 0b11111;

/// A tiny random walk, for drift and jitter.
#[derive(Clone, Copy, Debug)]
struct Dice(u32);

impl Dice {
    #[inline]
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as f32 / u32::MAX as f32 * 2.0 - 1.0
    }
}

/// One oscillator.
#[derive(Clone, Debug)]
pub struct Osc {
    /// The last pitch asked for and its frequency: a held note's pitch does
    /// not change, and working it out is a good part of a sample's cost.
    memo: (f32, f32),
    model: usize,
    ch: Character,
    /// The rate and quality it was prepared for; and the ones it runs at,
    /// which for the complex oscillator at Eco are Good's: twice the rate,
    /// brought back down by `downs`.
    asked: (f32, Quality),
    quality: Quality,
    rate: f32,
    over: usize,
    downs: [Halve; N_OUTS],
    kernel: &'static Kernel,
    knobs: [f32; MAX_KNOBS],
    /// Where in its cycle the core is, 0 to 1.
    phase: f32,
    /// The triangle core's level and which way it is going.
    level: f32,
    up: bool,
    /// The flip-flop of the sub.
    sub: f32,
    high: bool,
    /// Samples until the reset dip ends.
    dip_left: f32,
    /// The counter's step, taken at the last reset (DCO).
    latched: f32,
    /// The complex oscillator's modulator (its phase and value), and its
    /// timbre folder.
    mod_phase: f32,
    mod_value: f32,
    folder: Folder,
    /// The rounded triangle.
    rounded: f32,
    edges: [Edges; N_OUTS],
    /// The coupling capacitors: their last input and output.
    cap: [(f32, f32); N_OUTS],
    coupling: f32,
    /// When the core last reset in the sample just made, samples ago, or −1.
    reset: f32,
    // -- this copy's own --
    analog: f32,
    seed: u32,
    dice: Dice,
    /// Cents this copy is off, for ever.
    off: f32,
    width_off: f32,
    trim_off: f32,
    reset_s: f32,
    dip: f32,
    glitch: f32,
    /// The slow wander now, in octaves, and its two parts.
    wander: f32,
    slow: (f32, f32),
    /// Seconds since it was switched on, and how far out that leaves it.
    age: f32,
    warm: f32,
    count: u32,
    /// What that comes to now, in cents.
    cents: f32,
}

impl Default for Osc {
    fn default() -> Self {
        Self::new()
    }
}

impl Osc {
    pub fn new() -> Self {
        let mut o = Self {
            memo: (f32::NAN, 0.0),
            model: 0,
            ch: CHARACTERS[0],
            asked: (96_000.0, Quality::Good),
            quality: Quality::Good,
            rate: 96_000.0,
            over: 1,
            // From 96 kHz to 48: passes 20 and stops from 28 (68 dB down
            // there, 80 from 30). The voice's own decimator at Good has 79
            // taps and 100 dB; this is as clean in the end for three
            // quarters of them, and 43 taps were 10 dB worse synced.
            downs: [Halve::new(59, 0.1102 * (80.0 - 8.7)); N_OUTS],
            kernel: &edges::kernels()[1],
            knobs: [0.0; MAX_KNOBS],
            phase: 0.0,
            level: -1.0,
            up: true,
            sub: 1.0,
            high: false,
            dip_left: 0.0,
            latched: 0.0,
            mod_phase: 0.0,
            mod_value: 0.0,
            folder: Folder::default(),
            rounded: 0.0,
            edges: Default::default(),
            cap: [(0.0, 0.0); N_OUTS],
            coupling: 1.0,
            reset: -1.0,
            analog: 0.0,
            seed: 1,
            dice: Dice(0x1234_5677),
            off: 0.0,
            width_off: 0.0,
            trim_off: 0.0,
            reset_s: 0.0,
            dip: 0.0,
            glitch: 0.0,
            wander: 0.0,
            slow: (0.0, 0.0),
            age: 0.0,
            warm: 0.0,
            count: 0,
            cents: 0.0,
        };
        o.set_model(0);
        o
    }

    /// The rate it is ticked at and how hard to work. The rate must be
    /// [`times`]`(quality)` times the rate it is heard at, and what it makes
    /// brought down by a [`Down`] of as many. Allocates nothing: it may be
    /// called on the audio thread, though it forgets what it was doing. It
    /// stays as warm as it was ([`Osc::switch_on`] is what makes it cold).
    pub fn prepare(&mut self, rate: f32, quality: Quality) {
        self.asked = (rate, quality);
        self.place();
        self.derive();
        self.reset_state();
    }

    /// The rate and quality it runs at, from those asked for and its model.
    fn place(&mut self) {
        let (rate, quality) = self.asked;
        let up = quality == Quality::Eco && self.ch.core == Core::Complex;
        self.over = if up { 2 } else { 1 };
        self.quality = if up { Quality::Good } else { quality };
        self.rate = rate * self.over as f32;
        self.kernel = &edges::kernels()[self.quality as usize];
    }

    /// Which of [`MODELS`] it is. Its knobs go back to that model's defaults.
    pub fn set_model(&mut self, index: usize) {
        self.model = index.min(MODELS.len() - 1);
        self.ch = CHARACTERS[self.model];
        self.place();
        self.knobs = [0.0; MAX_KNOBS];
        for (k, knob) in self.knobs.iter_mut().zip(MODELS[self.model].knobs) {
            *k = knob.default;
        }
        self.derive();
        self.reset_state();
    }

    pub fn model(&self) -> usize {
        self.model
    }

    /// One of the model's own knobs, by its index in [`Model::knobs`].
    pub fn set_knob(&mut self, index: usize, value: f32) {
        if let Some(k) = self.knobs.get_mut(index) {
            *k = value;
        }
    }

    /// This copy's own parts, as [`Filter::set_spread`] has them: `seed` picks
    /// how far they are from their values on paper, `amount` how far at most
    /// (0 a perfect circuit, 1 an old one). It reaches the tuning, the pulse
    /// width, the reset and its trimmer, the drift and the warm-up.
    ///
    /// [`Filter::set_spread`]: super::filters::Filter::set_spread
    pub fn set_spread(&mut self, seed: u32, amount: f32) {
        self.seed = seed;
        self.analog = amount.clamp(0.0, 1.0);
        self.derive();
    }

    /// Back to switched on and cold: as far out of tune as it gets.
    pub fn switch_on(&mut self) {
        self.memo.0 = f32::NAN;
        self.age = 0.0;
        self.count = 0;
    }

    fn derive(&mut self) {
        self.memo.0 = f32::NAN;
        let mut d = Dice(self.seed.wrapping_mul(0x9E37_79B9) | 1);
        for _ in 0..3 {
            d.next();
        }
        let a = self.analog;
        let ch = &self.ch;
        // Roughly normal: the sum of three.
        let mut normal = || (d.next() + d.next() + d.next()) * 0.6;
        self.off = normal() * ch.spread * a;
        self.width_off = normal() * 0.015 * a;
        self.trim_off = normal() * 0.08 * a;
        self.reset_s = ch.reset_us * 1e-6 * (1.0 + 0.2 * normal() * a);
        self.dip = ch.dip * (1.0 + 0.3 * normal() * a);
        self.glitch = 0.015 * (1.0 + normal() * a).max(0.2);
        self.warm = ch.warm.0 * a * a * (1.0 + 0.3 * normal());
        self.coupling = if ch.coupling > 0.0 {
            (-std::f32::consts::TAU * ch.coupling * (1.0 + 0.2 * normal() * a) / self.rate).exp()
        } else {
            1.0
        };
        self.dice = Dice(self.seed.wrapping_mul(0x85EB_CA6B) | 1);
        self.cents = self.off + self.warm * (-self.age / self.ch.warm.1).exp();
    }

    fn reset_state(&mut self) {
        for d in &mut self.downs {
            d.clear();
        }
        self.phase = 0.0;
        self.level = -1.0;
        self.up = true;
        self.sub = 1.0;
        self.high = false;
        self.dip_left = 0.0;
        self.latched = 0.0;
        self.mod_phase = 0.0;
        self.mod_value = 0.0;
        self.folder.clear();
        self.rounded = 0.0;
        for e in &mut self.edges {
            e.clear();
        }
        self.cap = [(0.0, 0.0); N_OUTS];
        self.reset = -1.0;
    }

    /// Starts its cycle again, as at the beginning of a note on a machine
    /// whose oscillators are reset by the key.
    pub fn restart(&mut self) {
        self.reset_state();
    }

    /// When the core reset in the sample just made, in samples ago (0 to 1),
    /// or below 0 if it did not: what a slave synced to it is told.
    pub fn reset_ago(&self) -> f32 {
        self.reset
    }

    /// The frequency a pitch makes on this copy now, with its converter's
    /// faults, before linear FM.
    pub fn hz(&self, pitch: f32) -> f32 {
        let f = MIDDLE_C * fast::exp2(pitch + self.wander + self.cents / 1200.0);
        let ch = &self.ch;
        let x = f * 1e-4;
        let bulk = fast::exp2(-ch.bulk * (1.0 + self.trim_off) * x * x / 1200.0);
        // The reset adds to every period; the trimmer makes up most of it.
        let lost = self.reset_s * (1.0 - ch.trim - self.trim_off);
        f * bulk / (1.0 + f * lost.max(-0.5 / f.max(1.0)))
    }

    /// Every so often: the slow wander and the warm-up.
    #[inline]
    fn wander(&mut self) {
        self.count = self.count.wrapping_add(1);
        if self.count & 63 != 0 {
            return;
        }
        let dt = 64.0 / self.rate;
        self.age += dt;
        self.memo.0 = f32::NAN;
        self.cents = self.off + self.warm * (-self.age / self.ch.warm.1).exp();
        if self.ch.drift > 0.0 && self.analog > 0.0 {
            // Two slow random walks, at a tenth of a hertz and at one, held
            // in: about 1/f between them.
            let sigma = self.ch.drift * self.analog / 1200.0;
            let (a, b) = &mut self.slow;
            let ka = (dt * std::f32::consts::TAU * 0.1).min(1.0);
            let kb = (dt * std::f32::consts::TAU * 1.0).min(1.0);
            *a += ka * (sigma * 2.5 * self.dice.next() / ka.sqrt() * 0.1 - *a * 0.1);
            *b += kb * (sigma * 0.8 * self.dice.next() / kb.sqrt() * 0.1 - *b * 0.1);
            self.wander = (*a + *b).clamp(-3.0 * sigma, 3.0 * sigma);
        }
    }

    /// One sample. Only the outputs in `want` are made; the others are 0.
    #[inline]
    pub fn tick(&mut self, d: &Drive, want: Wanted) -> [f32; N_OUTS] {
        if self.over == 1 {
            return self.tick_once(d, want);
        }
        // Two at twice the rate, a sync in whichever half it fell in, and
        // back down.
        let (mut first, mut second) = (*d, *d);
        first.sync = if d.sync >= 0.5 {
            2.0 * d.sync - 1.0
        } else {
            -1.0
        };
        second.sync = if (0.0..0.5).contains(&d.sync) {
            2.0 * d.sync
        } else {
            -1.0
        };
        let a = self.tick_once(&first, want);
        let reset_a = self.reset;
        let b = self.tick_once(&second, want);
        self.reset = match (reset_a >= 0.0, self.reset >= 0.0) {
            (_, true) => 0.5 * self.reset,
            (true, false) => 0.5 + 0.5 * reset_a,
            _ => -1.0,
        };
        let mut out = [0.0; N_OUTS];
        for (i, o) in out.iter_mut().enumerate() {
            if want & (1 << i) != 0 {
                *o = self.downs[i].run(a[i], b[i]);
            }
        }
        out
    }

    #[inline]
    fn tick_once(&mut self, d: &Drive, want: Wanted) -> [f32; N_OUTS] {
        self.wander();
        self.reset = -1.0;
        let f = match d.pitch == self.memo.0 {
            true => self.memo.1,
            false => {
                let f = self.hz(d.pitch);
                self.memo = (d.pitch, f);
                f
            }
        };
        let naive = match self.ch.core {
            Core::Saw | Core::Dco => self.saw_core(f, d, want),
            Core::Triangle => self.triangle_core(f, d, want),
            Core::Complex => self.complex(f, d, want),
        };
        let mut out = [0.0; N_OUTS];
        let complex = self.ch.core == Core::Complex;
        let tri_wanted = want & (1 << TRI) != 0 || (!complex && want & (1 << SINE) != 0);
        for (i, o) in out.iter_mut().enumerate() {
            let wanted = want & (1 << i) != 0 || (i == TRI && tri_wanted);
            // The other cores' sine is shaped from their triangle, below.
            let made_after = i == SINE && !complex;
            if wanted && !made_after {
                *o = match i == SAW && complex && self.folds_twice() {
                    // Finished at twice the rate already.
                    true => naive[i],
                    false => self.edges[i].push(naive[i]),
                };
            }
        }
        // What is made from the band-limited triangle. Its tips are rounded
        // by a low pass a few times its frequency, as a slow op-amp rounds
        // them: alike at every pitch, and with nothing new to fold back.
        if tri_wanted && self.ch.round > 0.0 {
            let w = std::f32::consts::TAU * f * (1.0 + 7.0 * (1.0 - self.ch.round)) / self.rate;
            let k = w / (1.0 + w);
            self.rounded += k * (out[TRI] - self.rounded);
            out[TRI] = self.rounded;
        }
        if want & (1 << SINE) != 0 {
            if let Sine::Pair { k, offset } = self.ch.sine {
                out[SINE] = pair(k * (out[TRI] + offset)) / pair(k);
            }
        }
        // The coupling capacitors.
        if self.coupling < 1.0 {
            for i in [SAW, PULSE, SUB] {
                if want & (1 << i) != 0 {
                    let (x1, y1) = &mut self.cap[i];
                    let y = self.coupling * (*y1 + out[i] - *x1);
                    *x1 = out[i];
                    *y1 = y;
                    out[i] = y;
                }
            }
        }
        out[SAW] *= self.ch.saw_sign;
        out
    }

    /// A ramp from −1 to 1 reset at the top: the saw cores and the DCO.
    #[inline]
    fn saw_core(&mut self, f: f32, d: &Drive, want: Wanted) -> [f32; N_OUTS] {
        let k = self.kernel;
        let dco = self.ch.core == Core::Dco;
        let fresh = (f * (1.0 + d.linear)).max(0.0) / self.rate;
        let mut inc = fresh;
        if dco {
            if self.latched == 0.0 {
                self.latched = self.dco_step(fresh);
            }
            inc = self.latched;
        }
        let (lo, hi) = self.ch.widths;
        let width = (d.width + self.width_off).clamp(lo, hi);
        let threshold = 1.0 - width;
        let dip_samples = self.reset_s * self.rate;
        let saw = want & (1 << SAW) != 0;
        let pulse = want & (1 << PULSE) != 0;
        let tri = want & (1 << TRI | 1 << SINE) != 0;
        let sub = want & (1 << SUB) != 0;
        // The comparator may have been moved across the ramp since the last
        // sample.
        let should = self.phase >= threshold && threshold < 1.0;
        if should != self.high {
            self.high = should;
            if pulse {
                self.edges[PULSE].step(k, 0.999, if should { 2.0 } else { -2.0 });
            }
        }
        // In most samples nothing happens, which takes no division to see.
        let p = self.phase;
        let turned = CLEAR * inc;
        let clear = 1.0 - p > turned
            && (p >= 0.5 || 0.5 - p > turned)
            && (self.high || p >= threshold || threshold - p > turned)
            && self.dip_left <= 0.0
            && d.sync < 0.0;
        if clear {
            self.phase += inc;
        }
        let times = if clear { 0 } else { 8 };
        let mut left = 1.0f32;
        let mut sync_in = if d.sync >= 0.0 { 1.0 - d.sync } else { -1.0 };
        for _ in 0..times {
            let p = self.phase;
            let big = f32::MAX;
            let to_top = if inc > 0.0 { (1.0 - p) / inc } else { big };
            let to_mid = if p < 0.5 && inc > 0.0 {
                (0.5 - p) / inc
            } else {
                big
            };
            let to_thr = if !self.high && p < threshold && inc > 0.0 {
                (threshold - p) / inc
            } else {
                big
            };
            let to_dip = if self.dip_left > 0.0 {
                self.dip_left
            } else {
                big
            };
            let to_sync = if sync_in >= 0.0 { sync_in } else { big };
            let dt = to_top.min(to_mid).min(to_thr).min(to_dip).min(to_sync);
            if dt >= left {
                self.phase += inc * left;
                self.dip_left = (self.dip_left - left).max(0.0);
                break;
            }
            self.phase += inc * dt;
            left -= dt;
            if sync_in >= 0.0 {
                sync_in -= dt;
            }
            if self.dip_left > 0.0 {
                self.dip_left = (self.dip_left - dt).max(0.0);
            }
            let ago = left;
            let slope = 4.0 * inc;
            if dt == to_sync {
                sync_in = -1.0;
                let reset = match (d.soft, self.ch.soft) {
                    (false, _) => true,
                    (true, Soft::Window(w)) => self.phase >= w,
                    (true, Soft::Reverse) => false,
                };
                if reset {
                    self.reset_now(ago, inc, dip_samples, dco, saw, pulse, tri, sub);
                    if dco {
                        self.latched = self.dco_step(fresh);
                        inc = self.latched;
                    }
                }
            } else if dt == to_top {
                self.reset_now(ago, inc, dip_samples, dco, saw, pulse, tri, sub);
                if dco {
                    self.latched = self.dco_step(fresh);
                    inc = self.latched;
                }
            } else if dt == to_mid {
                self.phase = 0.5;
                if tri {
                    self.edges[TRI].bend(k, ago, 2.0 * slope);
                }
            } else if dt == to_thr {
                self.phase = threshold;
                self.high = true;
                if pulse {
                    self.edges[PULSE].step(k, ago, 2.0);
                }
            } else {
                // The dip is over.
                self.dip_left = 0.0;
                if saw {
                    self.edges[SAW].step(k, ago, self.dip);
                }
                if tri {
                    self.edges[TRI].step(k, ago, -2.0 * self.dip);
                }
            }
        }
        let dip = if self.dip_left > 0.0 { self.dip } else { 0.0 };
        let r = 2.0 * self.phase - 1.0 - dip;
        [
            r,
            if self.high { 1.0 } else { -1.0 },
            2.0 * r.abs() - 1.0,
            0.0,
            self.sub,
        ]
    }

    /// The core goes back to the bottom of its ramp `ago` samples ago.
    #[allow(clippy::too_many_arguments)]
    #[inline]
    fn reset_now(
        &mut self,
        ago: f32,
        inc: f32,
        dip_samples: f32,
        dco: bool,
        saw: bool,
        pulse: bool,
        tri: bool,
        sub: bool,
    ) {
        let k = self.kernel;
        let before =
            2.0 * self.phase.min(1.0) - 1.0 - if self.dip_left > 0.0 { self.dip } else { 0.0 };
        let dip = if dco { 0.0 } else { self.dip };
        let after = -1.0 - dip;
        self.phase = 0.0;
        self.reset = self.reset.max(ago);
        if saw {
            self.edges[SAW].step(k, ago, after - before);
        }
        if tri {
            let slope = 4.0 * inc;
            self.edges[TRI].step(k, ago, 2.0 * (after.abs() - before.abs()));
            let was = if before >= 0.0 { slope } else { -slope };
            self.edges[TRI].bend(k, ago, -slope - was);
        }
        if self.high {
            self.high = false;
            if pulse {
                self.edges[PULSE].step(k, ago, -2.0);
            }
        }
        self.sub = -self.sub;
        if sub {
            self.edges[SUB].step(k, ago, 2.0 * self.sub);
        }
        if dco {
            self.dip_left = 0.0;
        } else if dip > 0.0 {
            self.dip_left = dip_samples;
        }
    }

    /// The DCO's step for the next cycle: a whole number of ticks of its clock,
    /// sometimes one more or one less as it jitters.
    fn dco_step(&mut self, inc: f32) -> f32 {
        const CLOCK: f32 = 8.0e6;
        if inc <= 0.0 {
            return 0.0;
        }
        let f = inc * self.rate;
        let mut ticks = (CLOCK / f).round().max(2.0);
        if self.analog > 0.0 {
            let j = self.dice.next();
            if j.abs() > 1.0 - 0.3 * self.analog {
                ticks += j.signum();
            }
        }
        CLOCK / ticks / self.rate
    }

    /// A capacitor charged up and down in turn.
    #[inline]
    fn triangle_core(&mut self, f: f32, d: &Drive, want: Wanted) -> [f32; N_OUTS] {
        let k = self.kernel;
        // 4 units a cycle: from −1 to 1 and back.
        let speed = 4.0 * f * (1.0 + d.linear) / self.rate;
        let (lo, hi) = self.ch.widths;
        let width = (d.width + self.width_off).clamp(lo, hi);
        let threshold = 1.0 - 2.0 * width;
        let saw = want & (1 << SAW) != 0;
        let pulse = want & (1 << PULSE) != 0;
        let tri = want & (1 << TRI | 1 << SINE) != 0;
        let sub = want & (1 << SUB) != 0;
        let g = self.glitch;
        let saw_of = |v: f32, up: bool| {
            if up {
                v - 1.0 + g
            } else {
                1.0 - v - g
            }
        };
        let should = self.level > threshold;
        if should != self.high {
            self.high = should;
            if pulse {
                self.edges[PULSE].step(k, 0.999, if should { 2.0 } else { -2.0 });
            }
        }
        // In most samples nothing happens, which takes no division to see.
        let v = self.level;
        let slope = if self.up { speed } else { -speed };
        let moved = CLEAR * slope.abs();
        let clear = (if slope > 0.0 { 1.0 - v } else { 1.0 + v }) > moved
            && ((threshold - v) * slope <= 0.0 || (threshold - v).abs() > moved)
            && d.sync < 0.0;
        if clear {
            self.level = (v + slope).clamp(-1.0, 1.0);
        }
        let times = if clear { 0 } else { 8 };
        let mut left = 1.0f32;
        let mut sync_in = if d.sync >= 0.0 { 1.0 - d.sync } else { -1.0 };
        for _ in 0..times {
            let v = self.level;
            let slope = if self.up { speed } else { -speed };
            let big = f32::MAX;
            // When it reaches the rail it is heading for.
            let to_rail = if slope > 0.0 {
                (1.0 - v) / slope
            } else if slope < 0.0 {
                (-1.0 - v) / slope
            } else {
                big
            };
            let to_thr = if slope != 0.0 && (threshold - v) * slope > 0.0 {
                (threshold - v) / slope
            } else {
                big
            };
            let to_sync = if sync_in >= 0.0 { sync_in } else { big };
            let dt = to_rail.min(to_thr).min(to_sync);
            if dt >= left {
                self.level = (v + slope * left).clamp(-1.0, 1.0);
                break;
            }
            self.level = v + slope * dt;
            left -= dt;
            if sync_in >= 0.0 {
                sync_in -= dt;
            }
            let ago = left;
            if dt == to_sync {
                sync_in = -1.0;
                let saw_before = saw_of(self.level, self.up);
                if d.soft && self.ch.soft == Soft::Reverse {
                    self.up = !self.up;
                    if tri {
                        self.edges[TRI].bend(k, ago, -2.0 * slope);
                    }
                } else {
                    let before = self.level;
                    self.level = -1.0;
                    self.up = speed >= 0.0;
                    let now = if self.up { speed } else { -speed };
                    if tri {
                        self.edges[TRI].step(k, ago, -1.0 - before);
                        self.edges[TRI].bend(k, ago, now - slope);
                    }
                    self.reset = self.reset.max(ago);
                    self.sub = -self.sub;
                    if sub {
                        self.edges[SUB].step(k, ago, 2.0 * self.sub);
                    }
                }
                if saw {
                    let after = saw_of(self.level, self.up);
                    self.edges[SAW].step(k, ago, after - saw_before);
                }
                let should = self.level > threshold;
                if should != self.high {
                    self.high = should;
                    if pulse {
                        self.edges[PULSE].step(k, ago, if should { 2.0 } else { -2.0 });
                    }
                }
            } else if dt == to_rail {
                let top = slope > 0.0;
                self.level = if top { 1.0 } else { -1.0 };
                let saw_before = saw_of(self.level, self.up);
                self.up = !self.up;
                if tri {
                    self.edges[TRI].bend(k, ago, -2.0 * slope);
                }
                if saw {
                    self.edges[SAW].step(k, ago, saw_of(self.level, self.up) - saw_before);
                }
                // A cycle begins at the bottom when it runs forwards.
                if !top {
                    self.reset = self.reset.max(ago);
                    self.sub = -self.sub;
                    if sub {
                        self.edges[SUB].step(k, ago, 2.0 * self.sub);
                    }
                }
            } else {
                self.level = threshold;
                self.high = slope > 0.0;
                if pulse {
                    self.edges[PULSE].step(k, ago, if self.high { 2.0 } else { -2.0 });
                }
            }
        }
        [
            saw_of(self.level, self.up),
            if self.high { 1.0 } else { -1.0 },
            self.level,
            0.0,
            self.sub,
        ]
    }

    /// A modulation oscillator and a principal one, and the timbre folder.
    #[inline]
    fn complex(&mut self, f: f32, d: &Drive, want: Wanted) -> [f32; N_OUTS] {
        let k = self.kernel;
        let ratio = self.knobs[0].max(0.01);
        let index = self.knobs[1];
        let am = self.knobs[4];
        let mod_wave = self.knobs[5] as u32;
        // The modulator follows the pitch, not what it does to the principal.
        let minc = f * ratio / self.rate;
        let square = want & (1 << PULSE) != 0;
        let tri = want & (1 << TRI) != 0;
        let mtri = |m: f32| 1.0 - 4.0 * (m - 0.5).abs();
        let msq = |m: f32| if m < 0.5 { 1.0 } else { -1.0 };
        let modv = |m: f32| match mod_wave {
            0 => -fast::sin_pi(2.0 * m - 1.0),
            1 => mtri(m),
            _ => msq(m),
        };
        let hard = d.sync >= 0.0 && !d.soft;
        let mut m0 = self.mod_phase;
        let (m_start, p_start) = (self.mod_phase, self.phase);
        // What the modulator was just before a sync.
        let mut was = 0.0;
        let mut was_at = 0.0;
        if hard {
            // A sync starts the whole oscillator again, its modulator too.
            let ago = d.sync;
            let at = m0 + minc * (1.0 - ago);
            let at = fract(at);
            was = modv(at);
            was_at = at;
            if square {
                self.edges[PULSE].step(k, ago, 1.0 - msq(at));
            }
            if tri {
                let slope = if at < 0.5 { 4.0 * minc } else { -4.0 * minc };
                self.edges[TRI].step(k, ago, -1.0 - mtri(at));
                self.edges[TRI].bend(k, ago, 4.0 * minc - slope);
            }
            m0 = -minc * (1.0 - ago);
        }
        let mut m = m0 + minc;
        // The modulator's corners: its square's edges and its triangle's tips.
        if (0.0..0.5).contains(&m0) && m >= 0.5 {
            let ago = (m - 0.5) / minc;
            if square {
                self.edges[PULSE].step(k, ago, -2.0);
            }
            if tri {
                self.edges[TRI].bend(k, ago, -8.0 * minc);
            }
        }
        if m >= 1.0 {
            m -= 1.0;
            let ago = m / minc;
            if square {
                self.edges[PULSE].step(k, ago, 2.0);
            }
            if tri {
                self.edges[TRI].bend(k, ago, 8.0 * minc);
            }
        }
        self.mod_phase = m;
        let modulator = modv(m);
        let start = std::mem::replace(&mut self.mod_value, modulator);
        let gain = |v: f32| 1.0 - am + am * 0.5 * (v + 1.0);
        // The principal, a sine whose phase runs either way: through-zero FM
        // from the modulator and from outside.
        // How fast it turns between two values of the modulator: by their
        // mean, not by the newest alone. A sync makes that worth having: the
        // newest alone puts the phase off by an amount that depends on where
        // in the sample the sync fell, so differently every cycle, and that
        // folds back. Where the folder runs twice, the modulator halfway is
        // there too, and Simpson's rule is closer still.
        let base = f / self.rate;
        let turn = |a: f32, b: f32| base * (1.0 + index * 0.5 * (a + b) + d.linear);
        let twice = self.folds_twice() && want & (1 << SAW) != 0;
        let halfway = match twice && !hard {
            true => {
                let mm = m_start + 0.5 * minc;
                modv(fract(mm))
            }
            false => 0.0,
        };
        let inc = match twice && !hard {
            true => base * (1.0 + index * (start + 4.0 * halfway + modulator) / 6.0 + d.linear),
            false => turn(start, modulator),
        };
        // The same over a part of the sample `dt` long from the modulator's
        // phase `m0` and value `v0` to `v1`, as a rate: by Simpson's rule too
        // where the rest of the sample is, so that every cycle is alike.
        let part = |m0: f32, v0: f32, v1: f32, dt: f32| match twice && dt > 1e-4 {
            true => {
                let mm = m0 + 0.5 * dt * minc;
                let v = modv(fract(mm));
                base * (1.0 + index * (v0 + 4.0 * v + v1) / 6.0 + d.linear)
            }
            false => turn(v0, v1),
        };
        let sub = want & (1 << SUB) != 0;
        let drive = 1.0 + 5.0 * self.knobs[2];
        let symmetry = self.knobs[3] * 0.8;
        // Where the folder's input jumped in this sample, if it did: samples
        // ago, and from what to what (its value, slope and curve).
        let mut jump = None;
        if hard {
            // Back to the start of the cycle where the master reset.
            // Up to it the modulator was where it was before it was reset.
            let before = part(m_start, start, was, 1.0 - d.sync);
            let at = 1.0 - d.sync;
            self.principal(before, 0.0, at, sub);
            let p = self.phase;
            let ago = d.sync;
            // The sine jumps to 0 and goes on as it now turns: a jump in its
            // value and in each of its slopes, the modulator's moving its
            // pitch and its level included.
            let tau = std::f32::consts::TAU;
            let slopes = |p: f32, m: f32| {
                // The modulator and its slopes, per sample.
                let w = tau * minc;
                let md = match mod_wave {
                    0 => {
                        let (s, c) = (sin_turn(m), cos_turn(m));
                        [s, w * c, -w * w * s, -w * w * w * c]
                    }
                    1 => [mtri(m), if m < 0.5 { 4.0 } else { -4.0 } * minc, 0.0, 0.0],
                    _ => [msq(m), 0.0, 0.0, 0.0],
                };
                // The principal's phase's slopes, in radians.
                let r = [
                    tau * base * (1.0 + index * md[0] + d.linear),
                    tau * base * index * md[1],
                    tau * base * index * md[2],
                ];
                let (s, c) = (sin_turn(p), cos_turn(p));
                let sine = [
                    s,
                    c * r[0],
                    -s * r[0] * r[0] + c * r[1],
                    -c * r[0] * r[0] * r[0] - 3.0 * s * r[0] * r[1] + c * r[2],
                ];
                let h = 0.5 * am;
                let g = [gain(md[0]), h * md[1], h * md[2], h * md[3]];
                [
                    g[0] * sine[0],
                    g[1] * sine[0] + g[0] * sine[1],
                    g[2] * sine[0] + 2.0 * g[1] * sine[1] + g[0] * sine[2],
                    g[3] * sine[0] + 3.0 * g[2] * sine[1] + 3.0 * g[1] * sine[2] + g[0] * sine[3],
                ]
            };
            let (from, to) = (slopes(p, was_at), slopes(0.0, 0.0));
            if want & (1 << SINE) != 0 {
                let e = &mut self.edges[SINE];
                e.step(k, ago, to[0] - from[0]);
                e.bend(k, ago, to[1] - from[1]);
                e.curve(k, ago, to[2] - from[2]);
                e.third(k, ago, to[3] - from[3]);
            }
            let input = |s: [f32; 4]| [drive * s[0] + symmetry, drive * s[1], drive * s[2]];
            jump = Some((ago, input(from), input(to)));
            self.phase = 0.0;
            self.reset = ago;
            let after = part(0.0, modv(0.0), modulator, d.sync);
            self.principal(after, at, 1.0, sub);
        } else {
            self.principal(inc, 0.0, 1.0, sub);
        }
        let sine = gain(modulator) * sin_turn(self.phase);
        let x = drive * sine + symmetry;
        let timbre = match want & (1 << SAW) != 0 {
            false => 0.0,
            true if !twice => self.folder.once(&mut self.edges[SAW], k, x, jump),
            true => {
                // Half a sample ago too, and the jump in whichever half it
                // fell, its slopes per half sample.
                let (at_mid, p) = if !hard {
                    // The quadratic through the modulator's three values,
                    // over the first half.
                    let swept = (5.0 * start + 8.0 * halfway - modulator) / 24.0;
                    (
                        halfway,
                        p_start + base * (0.5 * (1.0 + d.linear) + index * swept),
                    )
                } else {
                    // How long it has run up to the middle, from the sync or
                    // the start of the sample, and from where.
                    let after = d.sync >= 0.5;
                    let (dt, p, m0, v0) = match after {
                        true => (d.sync - 0.5, 0.0, 0.0, modv(0.0)),
                        false => (0.5, p_start, m_start, start),
                    };
                    let mm = m0 + dt * minc;
                    let at_mid = modv(fract(mm));
                    (at_mid, p + dt * part(m0, v0, at_mid, dt))
                };
                let mid = drive * gain(at_mid) * sin_turn(fract(p)) + symmetry;
                let half = |(_, from, to): Jump, ago: f32| {
                    let per = |s: [f32; 3]| [s[0], 0.5 * s[1], 0.25 * s[2]];
                    (ago, per(from), per(to))
                };
                let (j1, j2) = match jump {
                    Some(j) if j.0 >= 0.5 => (Some(half(j, 2.0 * j.0 - 1.0)), None),
                    Some(j) => (None, Some(half(j, 2.0 * j.0))),
                    None => (None, None),
                };
                self.folder.twice(
                    &edges::kernels()[Quality::Best as usize],
                    (mid, j1),
                    (x, j2),
                )
            }
        };
        [timbre, msq(m), mtri(m), sine, self.sub]
    }

    /// Whether the timbre folder runs at twice the rate (at Good).
    #[inline]
    fn folds_twice(&self) -> bool {
        self.quality == Quality::Good
    }

    /// The principal's phase from `t0` to `t1` of this sample, and its sub.
    #[inline]
    fn principal(&mut self, inc: f32, t0: f32, t1: f32, sub: bool) {
        let k = self.kernel;
        let p0 = self.phase;
        let p1 = p0 + inc * (t1 - t0);
        let (lo, hi) = if p1 >= p0 { (p0, p1) } else { (p1, p0) };
        // A cycle begins where it passes 0, either way.
        for c in [0.0f32, 1.0] {
            if lo < c && c <= hi {
                let at = t0 + (c - p0) / inc;
                self.reset = self.reset.max(1.0 - at);
                self.sub = -self.sub;
                if sub {
                    self.edges[SUB].step(k, 1.0 - at, 2.0 * self.sub);
                }
            }
        }
        self.phase = fract(p1);
    }
}

/// The sine of `t` turns.
#[inline]
pub(super) fn sin_turn(t: f32) -> f32 {
    // sin_pi takes −1 to 1 half turns.
    let x = 2.0 * t;
    let x = if x > 1.0 { x - 2.0 } else { x };
    fast::sin_pi(x)
}

#[inline]
pub(super) fn cos_turn(t: f32) -> f32 {
    let t = t + 0.25;
    sin_turn(fract(t))
}

/// A differential pair: a smooth limit, a rational fit of tanh.
#[inline]
fn pair(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    let q = x * x;
    x * (27.0 + q) / (27.0 + 9.0 * q)
}

#[cfg(test)]
mod tests;
