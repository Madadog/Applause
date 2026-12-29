//! **Effects** modelled on the circuits of particular machines: what comes
//! after the voices of a synthesiser.
//!
//! [`Effect`] is one slot. It can be any of [`MODELS`]: three bucket-brigade
//! choruses, a BBD flanger and echo, a tape echo, a spring and a plate, a
//! phaser, a rotary speaker, a ring modulator, a frequency shifter and a drive.
//! Why these: they are the effects that were *in* the synthesisers and on the
//! desks beside them in the analog years, each with a sound that comes from
//! what its circuit cannot help doing (a BBD's clock, a tape's hysteresis, a
//! spring's dispersion, a horn going round), which is what is modelled.
//!
//! Every model is stereo in and out. The units that were mono take both sides
//! summed and spread in the way that suits each: two BBDs in anti-phase, a
//! second output further down a line, two microphones on a rotary speaker,
//! the two sides of a frequency shifter going up and down.
//!
//! # Memory
//!
//! [`Effect::prepare`] makes one block of samples, as much as the hungriest
//! model at the hungriest quality needs at that rate (the tape echo's second
//! and a half of tape: 256 kB at 48 kHz, 1 MB at 192), and whichever model is
//! chosen takes its lines from it (`parts::Take`). So changing model or
//! quality on the audio thread allocates nothing: it clears what the new one
//! uses and starts it. What rings is made nothing once it is 300 dB down
//! (`parts::flush`), or, in the springs' long chains of all-passes, kept
//! from dying away by an offset 200 dB down; so nothing sinks into the
//! numbers the processor works slowly (denormals), and silence after a loud
//! note costs no more than the note.
//!
//! # Qualities
//!
//! Each model's file says what each quality does. In short: Eco is the fewest
//! poles, a straight-line read and no oversampling; Good oversamples whatever
//! bends far enough to keep what folds back 60 dB down; Best is the circuit
//! solved as closely as is known how (the clocked BBD of Holters and Parker,
//! the tape's magnetic hysteresis, the diode clipper's equation, more
//! dispersion for the springs, more reflections for the rotary), and keeps
//! what folds back 70 dB down.
//!
//! How far apart they are, played a phrase with nothing dry, on average over
//! third-octave bands where they are heard (`tests/analog_fx_quality.rs`):
//! Good is within half a dB of Best in every model, and within a tenth in
//! those where Best only bends more cleanly (phaser, ring, shifter, drive).
//! Eco is within 1.3 dB: furthest in the tape echo (no tape emphasis, one pole
//! less), the rotary (one path for each rotor) and the plate (no modulation);
//! nearest in the choruses and the shifter. What tells Best from Good most is
//! not in those numbers: a slow bucket brigade's grain, the tape's memory, and
//! what folds back when driven (70 to 125 dB down at Best, 60 to 95 at Good;
//! `tests/analog_fx_alias.rs`).

mod bbd;
mod chorus;
mod drive;
mod echo;
mod flanger;
mod four;
mod over;
mod parts;
mod phaser;
mod reverb;
mod ring;
mod rotary;
mod spring;
mod sums;
mod tape;

use super::{Knob, Model, Quality, MAX_KNOBS};
use crate::parts::wide::{on_path, Eight, Path};
use parts::Take;

/// A model's knobs as set, by index.
pub(super) type Knobs = [f32; MAX_KNOBS];

const MIX: Knob = Knob::new("Mix", 0.0, 100.0, 50.0).unit("%");
const HISS: Knob = Knob::new("Hiss", 0.0, 200.0, 100.0).unit("%");

const fn at(mut k: Knob, default: f32) -> Knob {
    k.default = default;
    k
}

/// Every effect, in the order the list shows them. A saved patch holds an
/// index into this: add at the end, never reorder.
pub static MODELS: &[Model] = &[
    Model {
        name: "Off",
        after: "Nothing: the sound goes through as it came.",
        knobs: &[],
    },
    Model {
        name: "Juno Chorus",
        after: "The chorus of the Juno-60: two 256-stage bucket brigades swept in opposite \
                directions by one triangle (I 0.5 Hz, II 0.86 Hz, both at once a fast \
                shallow wobble), with the hiss of its buckets breathing under what is played.",
        knobs: &[Knob::switch("Mode", &["I", "II", "I+II"]), MIX, HISS],
    },
    Model {
        name: "Dimension",
        after: "A four-button studio chorus of 1979: two bucket brigades in opposite phase, \
                each crossed into the other side upside down, so that it widens more than it \
                wobbles.",
        knobs: &[Knob::switch("Mode", &["1", "2", "3", "4"]), MIX, HISS],
    },
    Model {
        name: "String Ensemble",
        after: "The three-phase chorus of the string machines of the 1970s: three bucket \
                brigades, each moved by a slow and a fast wave a third of a turn from the \
                next.",
        knobs: &[
            Knob::new("Chorus", 0.0, 100.0, 100.0).unit("%"),
            Knob::new("Vibrato", 0.0, 100.0, 100.0).unit("%"),
            Knob::new("Slow", 0.2, 2.0, 0.6).unit("Hz").log(),
            Knob::new("Fast", 3.0, 10.0, 6.0).unit("Hz").log(),
            at(MIX, 70.0),
            Knob::new("Width", 0.0, 100.0, 100.0).unit("%"),
            HISS,
        ],
    },
    Model {
        name: "BBD Flanger",
        after: "A bucket-brigade flanger pedal of the late 1970s: one short BBD swept evenly \
                in pitch from a third of a millisecond up, fed back either way up for the jet.",
        knobs: &[
            Knob::new("Manual", flanger::SHORTEST, flanger::LONGEST, 1.0)
                .unit("ms")
                .log(),
            Knob::new("Depth", 0.0, 100.0, 70.0).unit("%"),
            Knob::new("Rate", 0.05, 5.0, 0.25).unit("Hz").log(),
            Knob::new("Feedback", -95.0, 95.0, 50.0).unit("%"),
            MIX,
            HISS,
        ],
    },
    Model {
        name: "BBD Delay",
        after: "A compact bucket-brigade echo of around 1980: one 4096-stage BBD, 20 to 300 \
                ms, darker and grainier as it gets longer, its hiss pumping with the \
                compander, its repeats saturating into a howl past one.",
        knobs: &[
            Knob::new("Time", 20.0, 300.0, 180.0).unit("ms").log(),
            Knob::new("Repeat", 0.0, 120.0, 40.0).unit("%"),
            at(MIX, 40.0),
            Knob::new("Wobble", 0.0, 100.0, 0.0).unit("%"),
            Knob::new("Spread", 0.0, 100.0, 30.0).unit("%"),
            HISS,
        ],
    },
    Model {
        name: "Tape Echo",
        after: "A tape echo with three playback heads, of the Space Echo kind: wow and \
                flutter, the tape's saturation and hysteresis, its head bump, highs lost as \
                it slows, the pitch sliding when the speed is moved, and a howl past one.",
        knobs: &[
            Knob::new("Time", 50.0, 250.0, 120.0).unit("ms").log(),
            at(Knob::switch("Heads", tape::HEAD_NAMES), 3.0),
            Knob::new("Intensity", 0.0, 130.0, 45.0).unit("%"),
            at(MIX, 40.0),
            Knob::new("Wow", 0.0, 100.0, 30.0).unit("%"),
            Knob::new("Drive", -12.0, 18.0, 0.0).unit("dB"),
            Knob::new("Bass", -12.0, 12.0, 0.0).unit("dB"),
            Knob::new("Treble", -12.0, 12.0, 0.0).unit("dB"),
        ],
    },
    Model {
        name: "Spring Reverb",
        after: "A long tank of two or three springs: chirps that rise as they disperse, the \
                drip of a pluck, the driver pushed into its own sound, and the crash of the \
                tank being kicked.",
        knobs: &[
            Knob::switch("Springs", &["2", "3"]),
            Knob::new("Decay", 1.0, 5.0, 2.75).unit("s").log(),
            Knob::new("Dwell", 0.0, 100.0, 40.0).unit("%"),
            Knob::new("Tone", -12.0, 12.0, 0.0).unit("dB"),
            at(MIX, 30.0),
            Knob::new("Kick", 0.0, 100.0, 0.0).unit("%"),
        ],
    },
    Model {
        name: "Plate Reverb",
        after: "A steel plate of the EMT 140 kind, after Dattorro's figure-of-eight network: \
                dense from the first moment, bright, its damper setting the decay from half a \
                second to six.",
        knobs: &[
            Knob::new("Decay", 0.5, 6.0, 2.5).unit("s").log(),
            Knob::new("Pre-delay", 0.0, 150.0, 10.0).unit("ms"),
            Knob::new("Damping", 0.0, 100.0, 40.0).unit("%"),
            at(MIX, 30.0),
            Knob::new("Width", 0.0, 100.0, 100.0).unit("%"),
        ],
    },
    Model {
        name: "Phaser",
        after: "Four or six all-pass stages swept by a slow wave, as the phaser pedals of \
                the 1970s did: JFETs whose resistance bends with the signal across them, or \
                OTAs that saturate, and a colour switch that feeds the output back.",
        knobs: &[
            Knob::switch("Stages", &["4", "6"]),
            Knob::switch("Parts", &["JFET", "OTA"]),
            Knob::switch("Colour", &["Off", "On"]),
            Knob::new("Rate", 0.05, 10.0, 0.5).unit("Hz").log(),
            Knob::new("Depth", 0.0, 100.0, 100.0).unit("%"),
            Knob::new("Manual", 0.0, 100.0, 50.0).unit("%"),
            MIX,
        ],
    },
    Model {
        name: "Rotary Speaker",
        after: "A rotary speaker cabinet of the Leslie 122 kind: a horn and a drum turning at \
                their own speeds, each taking its own time to speed up and slow down, heard by \
                two microphones, with its valve amplifier.",
        knobs: &[
            at(Knob::switch("Speed", &["Stop", "Slow", "Fast"]), 1.0),
            Knob::new("Drive", 0.0, 100.0, 20.0).unit("%"),
            Knob::new("Balance", -100.0, 100.0, 0.0).unit("%"),
            Knob::new("Spread", 0.0, 180.0, 120.0),
            Knob::new("Ramp", 0.5, 2.0, 1.0).log(),
            at(MIX, 100.0),
        ],
    },
    Model {
        name: "Ring Modulator",
        after: "A ring of four diodes between two transformers, or a transistor multiplier: \
                the sound times a sine, with the carrier leaking through as a real one's does.",
        knobs: &[
            Knob::new("Frequency", 1.0, 5000.0, 440.0).unit("Hz").log(),
            Knob::switch("Kind", &["Diode", "Transistor", "Multiplier"]),
            Knob::new("Leak", 0.0, 100.0, 20.0).unit("%"),
            Knob::new("Drive", 0.0, 100.0, 50.0).unit("%"),
            at(MIX, 100.0),
        ],
    },
    Model {
        name: "Frequency Shifter",
        after: "A frequency shifter of the Bode kind: two networks of all-pass sections a \
                quarter turn apart, times a sine and a cosine, every partial moved by the same \
                number of hertz; up on the left and down on the right.",
        knobs: &[
            Knob::new("Shift", -2000.0, 2000.0, 7.0).unit("Hz"),
            at(Knob::switch("Out", &["Up", "Down", "Both"]), 2.0),
            Knob::new("Feedback", 0.0, 95.0, 0.0).unit("%"),
            at(MIX, 100.0),
        ],
    },
    Model {
        name: "Drive",
        after: "Four ways to push a signal past what it fits in: a triode with its grid \
                current, a transistor pair, tape, and a pair of silicon diodes after a \
                resistor.",
        knobs: &[
            Knob::switch("Kind", drive::KINDS),
            Knob::new("Drive", 0.0, 40.0, 12.0).unit("dB"),
            Knob::new("Tone", -100.0, 100.0, 0.0).unit("%"),
            Knob::new("Bias", 0.0, 100.0, 20.0).unit("%"),
            Knob::new("Level", -24.0, 6.0, -6.0).unit("dB"),
            at(MIX, 100.0),
        ],
    },
];

/// Whichever model a slot is, with what it needs to sound. Kept inline, not
/// boxed, however large a model is: a box would be made on the audio thread.
#[derive(Clone, Debug)]
#[allow(clippy::large_enum_variant)]
enum Unit {
    Off,
    Juno(chorus::Juno),
    Dimension(chorus::Dimension),
    Ensemble(chorus::Ensemble),
    Flanger(flanger::Flanger),
    Echo(echo::Echo),
    Tape(tape::Tape),
    Spring(spring::Spring),
    Plate(reverb::Plate),
    Phaser(phaser::Phaser),
    Rotary(rotary::Rotary),
    Ring(ring::Ring),
    Shifter(ring::Shifter),
    Drive(drive::Drive),
}

impl Unit {
    fn build(model: usize, rate: f32, q: Quality, seed: u32, take: &mut Take) -> Unit {
        match model {
            1 => Unit::Juno(chorus::Juno::new(rate, q, seed, take)),
            2 => Unit::Dimension(chorus::Dimension::new(rate, q, seed, take)),
            3 => Unit::Ensemble(chorus::Ensemble::new(rate, q, seed, take)),
            4 => Unit::Flanger(flanger::Flanger::new(rate, q, seed, take)),
            5 => Unit::Echo(echo::Echo::new(rate, q, seed, take)),
            6 => Unit::Tape(tape::Tape::new(rate, q, seed, take)),
            7 => Unit::Spring(spring::Spring::new(rate, q, seed, take)),
            8 => Unit::Plate(reverb::Plate::new(rate, q, seed, take)),
            9 => Unit::Phaser(phaser::Phaser::new(rate, q)),
            10 => Unit::Rotary(rotary::Rotary::new(rate, q, seed, take)),
            11 => Unit::Ring(ring::Ring::new(rate, q)),
            12 => Unit::Shifter(ring::Shifter::new(rate, q)),
            13 => Unit::Drive(drive::Drive::new(rate, q)),
            _ => Unit::Off,
        }
    }
}

/// One effect slot, stereo.
#[derive(Clone, Debug)]
pub struct Effect {
    model: usize,
    rate: f32,
    quality: Quality,
    knobs: Knobs,
    seed: u32,
    mem: Vec<f32>,
    /// How much of `mem` the unit uses.
    used: usize,
    unit: Unit,
}

impl Default for Effect {
    fn default() -> Self {
        Self::new()
    }
}

impl Effect {
    /// With no memory yet: [`prepare`](Self::prepare) makes it.
    pub fn new() -> Self {
        Self {
            model: 0,
            rate: 48_000.0,
            quality: Quality::default(),
            knobs: [0.0; MAX_KNOBS],
            seed: 1,
            mem: Vec::new(),
            used: 0,
            unit: Unit::Off,
        }
    }

    /// How many samples of memory the hungriest model at the hungriest
    /// quality takes at `rate`: what [`prepare`](Self::prepare) makes.
    pub fn memory(rate: f32) -> usize {
        let mut most = 0;
        for model in 0..MODELS.len() {
            for q in Quality::ALL {
                let mut take = Take::default();
                Unit::build(model, rate, q, 1, &mut take);
                most = most.max(take.used);
            }
        }
        most
    }

    /// The sample rate and how hard to work. Off the audio thread: this is
    /// where the memory is made, as much as any model at any quality needs,
    /// so that [`set_model`](Self::set_model) and
    /// [`set_quality`](Self::set_quality) never make more.
    pub fn prepare(&mut self, rate: f32, quality: Quality) {
        self.rate = rate;
        self.quality = quality;
        let need = Self::memory(rate);
        if self.mem.len() != need {
            self.mem = vec![0.0; need];
        }
        self.reset();
    }

    /// How hard to work, on the audio thread: allocates nothing, and may
    /// clear the memory.
    pub fn set_quality(&mut self, quality: Quality) {
        if quality != self.quality {
            self.quality = quality;
            self.reset();
        }
    }

    pub fn quality(&self) -> Quality {
        self.quality
    }

    /// Which of [`MODELS`] it is. Its knobs go back to that model's defaults
    /// and its memory is cleared; nothing is allocated.
    pub fn set_model(&mut self, index: usize) {
        self.model = index.min(MODELS.len() - 1);
        self.knobs = [0.0; MAX_KNOBS];
        for (k, knob) in self.knobs.iter_mut().zip(MODELS[self.model].knobs) {
            *k = knob.default;
        }
        self.reset();
    }

    pub fn model(&self) -> usize {
        self.model
    }

    /// One of the model's own knobs, by its index in [`Model::knobs`], in its
    /// own units (a switch's value is the index of its position).
    pub fn set_knob(&mut self, index: usize, value: f32) {
        if let Some(k) = self.knobs.get_mut(index) {
            *k = if value.is_finite() { value } else { 0.0 };
        }
    }

    pub fn knob(&self, index: usize) -> f32 {
        self.knobs.get(index).copied().unwrap_or(0.0)
    }

    /// Where this slot's chance starts: two slots, or two copies of one
    /// instrument, given different seeds hiss and wobble differently. Takes
    /// effect at the next [`reset`](Self::reset).
    pub fn set_seed(&mut self, seed: u32) {
        self.seed = seed;
    }

    /// Silence, at once. Allocates nothing.
    pub fn reset(&mut self) {
        let mut take = Take::default();
        self.unit = Unit::build(self.model, self.rate, self.quality, self.seed, &mut take);
        self.used = take.used;
        if self.used <= self.mem.len() {
            self.mem[..self.used].fill(0.0);
        }
    }

    /// Works on a block in place. Both sides are as long as each other.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        debug_assert_eq!(left.len(), right.len());
        let n = left.len().min(right.len());
        let (l, r) = (&mut left[..n], &mut right[..n]);
        // Not prepared for this model: let it through rather than read memory
        // that is not there.
        if self.used > self.mem.len() {
            return;
        }
        let (mem, k) = (&mut self.mem[..], &self.knobs);
        let path = Path::best();
        /// Compiled for whatever the machine has: see [`on_path!`].
        macro_rules! run {
            ($unit:ident: $of:ty) => {{
                #[inline(always)]
                fn work<E: Eight>(
                    unit: &mut $of,
                    mem: &mut [f32],
                    k: &Knobs,
                    l: &mut [f32],
                    r: &mut [f32],
                ) {
                    unit.run::<E>(mem, k, l, r)
                }
                on_path!(
                    path,
                    work($unit: &mut $of, mem: &mut [f32], k: &Knobs, l: &mut [f32], r: &mut [f32])
                )
            }};
        }
        match &mut self.unit {
            Unit::Off => {}
            Unit::Juno(u) => run!(u: chorus::Juno),
            Unit::Dimension(u) => run!(u: chorus::Dimension),
            Unit::Ensemble(u) => run!(u: chorus::Ensemble),
            Unit::Flanger(u) => run!(u: flanger::Flanger),
            Unit::Echo(u) => run!(u: echo::Echo),
            Unit::Tape(u) => run!(u: tape::Tape),
            Unit::Spring(u) => run!(u: spring::Spring),
            Unit::Plate(u) => run!(u: reverb::Plate),
            Unit::Phaser(u) => run!(u: phaser::Phaser),
            Unit::Rotary(u) => run!(u: rotary::Rotary),
            Unit::Ring(u) => run!(u: ring::Ring),
            Unit::Shifter(u) => run!(u: ring::Shifter),
            Unit::Drive(u) => run!(u: drive::Drive),
        }
    }

    /// How long it goes on sounding after its input stops, in seconds:
    /// infinite while an echo is turned up past where it feeds itself.
    pub fn tail(&self) -> f32 {
        let k = &self.knobs;
        match &self.unit {
            Unit::Off => 0.0,
            // How late the oversampling makes it.
            Unit::Ring(_) => 0.01,
            Unit::Juno(_) | Unit::Dimension(_) | Unit::Ensemble(_) => 0.02,
            Unit::Flanger(_) => flanger::Flanger::tail(k),
            Unit::Echo(_) => echo::Echo::tail(k),
            Unit::Tape(_) => tape::Tape::tail(k),
            Unit::Spring(_) => spring::Spring::tail(k),
            Unit::Plate(_) => reverb::Plate::tail(k),
            Unit::Phaser(_) => 0.05,
            Unit::Rotary(_) => 0.05,
            Unit::Shifter(_) => ring::Shifter::tail(k),
            // The blocker of what is steady, at 12 Hz, and the valve's grid
            // coming back after it was pushed.
            Unit::Drive(_) => 0.1,
        }
    }
}

#[cfg(test)]
mod tests;
