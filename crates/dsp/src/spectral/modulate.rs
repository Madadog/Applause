//! **What moves what**: envelopes, LFOs and a matrix of eight, each a source,
//! one of the spectral controls it moves, and how far.
//!
//! Everything a note is shaped by is one of the [`Dest`]s, so an envelope can
//! sweep the morph, the vowel or how many partials there are as easily as the
//! cutoff. The matrix is read every 32 samples, which is ten times as often as
//! a frame is made; pitch is the one thing that is then drawn as a line between
//! two readings, sample by sample.

use super::rough::{chance, exp2, sin_turns};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Source {
    #[default]
    Off,
    Env2,
    Env3,
    Lfo1,
    Lfo2,
    /// How hard the key was struck.
    Velocity,
    /// How high it is, middle C being nothing and five octaves all of it.
    Key,
    /// The wheel.
    Wheel,
    /// Aftertouch.
    Pressure,
    /// The note's own modulation (a per-note expression).
    NoteMod,
    /// Somewhere new for every note, from −1 to 1.
    Chance,
    AmpEnv,
}

impl Source {
    pub const ALL: [Source; 12] = [
        Source::Off,
        Source::Env2,
        Source::Env3,
        Source::Lfo1,
        Source::Lfo2,
        Source::Velocity,
        Source::Key,
        Source::Wheel,
        Source::Pressure,
        Source::NoteMod,
        Source::Chance,
        Source::AmpEnv,
    ];
    pub const NAMES: [&'static str; 12] = [
        "Off",
        "Envelope 2",
        "Envelope 3",
        "LFO 1",
        "LFO 2",
        "Velocity",
        "Key",
        "Wheel",
        "Pressure",
        "Note mod",
        "Chance",
        "Amp envelope",
    ];

    pub fn at(v: usize) -> Source {
        Self::ALL[v.min(Self::ALL.len() - 1)]
    }
}

/// What can be moved.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Dest {
    #[default]
    Pitch,
    MorphX,
    MorphY,
    Position,
    Shape,
    Partials,
    Tilt,
    OddEven,
    Stretch,
    Shift,
    Formant,
    Vowel,
    Cutoff1,
    Resonance1,
    Cutoff2,
    Detune,
    Damp,
    Blur,
    Air,
    Breath,
    Spread,
    Volume,
    Pan,
    /// How deep the vibrato is.
    Vibrato,
}

impl Dest {
    pub const COUNT: usize = 24;
    pub const ALL: [Dest; Self::COUNT] = [
        Dest::Pitch,
        Dest::MorphX,
        Dest::MorphY,
        Dest::Position,
        Dest::Shape,
        Dest::Partials,
        Dest::Tilt,
        Dest::OddEven,
        Dest::Stretch,
        Dest::Shift,
        Dest::Formant,
        Dest::Vowel,
        Dest::Cutoff1,
        Dest::Resonance1,
        Dest::Cutoff2,
        Dest::Detune,
        Dest::Damp,
        Dest::Blur,
        Dest::Air,
        Dest::Breath,
        Dest::Spread,
        Dest::Volume,
        Dest::Pan,
        Dest::Vibrato,
    ];
    pub const NAMES: [&'static str; Self::COUNT] = [
        "Pitch",
        "Morph across",
        "Morph up",
        "Position",
        "Shape",
        "Partials",
        "Tilt",
        "Odd and even",
        "Stretch",
        "Shift",
        "Formant",
        "Vowel",
        "Cutoff 1",
        "Resonance 1",
        "Cutoff 2",
        "Detune",
        "Highs die faster",
        "Blur",
        "Air",
        "Breath",
        "Spread",
        "Volume",
        "Pan",
        "Vibrato",
    ];

    pub fn at(v: usize) -> Dest {
        Self::ALL[v.min(Self::COUNT - 1)]
    }

    /// How far `amount` (−1 to 1) takes it when its source is all the way up,
    /// in its own measure: semitones, octaves of cutoff, doublings of the
    /// partials, decibels, cents of vibrato, or the knob's own units. A pitch
    /// is finer near nothing, where small bends are.
    pub fn reach(self, amount: f32) -> f32 {
        use Dest::*;
        match self {
            Pitch => 24.0 * amount * amount.abs(),
            Partials => 4.0 * amount,
            Tilt => 12.0 * amount,
            OddEven | Stretch | Shift | Damp => 2.0 * amount,
            Formant => 24.0 * amount,
            Vowel => 4.0 * amount,
            Cutoff1 | Cutoff2 => 8.0 * amount,
            Detune => 50.0 * amount,
            Air => 48.0 * amount,
            Volume => 24.0 * amount,
            Vibrato => 100.0 * amount,
            _ => amount,
        }
    }
}

/// The shapes an LFO can be.
pub const LFO_SHAPES: [&str; 5] = ["Sine", "Triangle", "Saw", "Square", "Random"];

/// An envelope: up in a straight line, then down to the sustain and, let go,
/// to nothing, each of those as a capacitor goes (fast, then slower).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Env {
    pub stage: Stage,
    pub level: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stage {
    #[default]
    Idle,
    Attack,
    Decay,
    Sustain,
    Release,
}

/// An envelope's four numbers, worked out for one sample rate: steps a
/// sample.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Adsr {
    rise: f32,
    fall: f32,
    sustain: f32,
    let_go: f32,
}

/// What is left of a stretch that falls "as a capacitor" after its time:
/// a hundredth, 40 dB.
const LEFT: f32 = 0.01;
/// Under this it is over.
const NOTHING: f32 = 1e-4;

impl Adsr {
    /// Times in seconds, at `rate`; `per` samples a step.
    pub fn new(attack: f32, decay: f32, sustain: f32, release: f32, rate: f32, per: f32) -> Adsr {
        let fall = |t: f32| LEFT.powf(per / (t.max(1e-4) * rate));
        Adsr {
            rise: (per / (attack.max(1e-4) * rate)).min(1.0),
            fall: fall(decay),
            sustain: sustain.clamp(0.0, 1.0),
            let_go: fall(release),
        }
    }
}

impl Env {
    /// Start, from wherever it is.
    pub fn strike(&mut self) {
        self.stage = Stage::Attack;
    }

    pub fn release(&mut self) {
        if !matches!(self.stage, Stage::Idle | Stage::Release) {
            self.stage = Stage::Release;
        }
    }

    pub fn is_idle(&self) -> bool {
        self.stage == Stage::Idle
    }

    /// One step on, and where it then is.
    #[inline]
    pub fn next(&mut self, a: &Adsr) -> f32 {
        match self.stage {
            Stage::Idle => self.level = 0.0,
            Stage::Attack => {
                self.level += a.rise;
                if self.level >= 1.0 {
                    self.level = 1.0;
                    self.stage = Stage::Decay;
                }
            }
            Stage::Decay => {
                self.level = a.sustain + (self.level - a.sustain) * a.fall;
                if (self.level - a.sustain).abs() < NOTHING {
                    self.level = a.sustain;
                    // Down to nothing is over, as a pluck is.
                    self.stage = match a.sustain > 0.0 {
                        true => Stage::Sustain,
                        false => Stage::Idle,
                    };
                }
            }
            Stage::Sustain => self.level = a.sustain,
            Stage::Release => {
                self.level *= a.let_go;
                if self.level < NOTHING {
                    self.level = 0.0;
                    self.stage = Stage::Idle;
                }
            }
        }
        self.level
    }
}

/// An LFO, started again with each note.
#[derive(Clone, Copy, Debug, Default)]
pub struct Lfo {
    phase: f32,
    /// Where a random one was at the beginning of this turn, and where it is
    /// going by the end.
    was: f32,
    held: f32,
    age: f32,
    seed: u32,
}

impl Lfo {
    pub fn start(&mut self, seed: u32) {
        *self = Lfo {
            phase: 0.0,
            was: chance(seed ^ 0x2c1b) * 2.0 - 1.0,
            held: chance(seed) * 2.0 - 1.0,
            age: 0.0,
            seed,
        };
    }

    /// `dt` seconds on at `hz`, its shape `shape`, faded in over `delay`
    /// seconds: −1 to 1.
    #[inline]
    pub fn next(&mut self, shape: usize, hz: f32, delay: f32, dt: f32) -> f32 {
        let p = self.phase;
        let v = match shape {
            0 => sin_turns(p),
            1 => 1.0 - 4.0 * (p - 0.5).abs(),
            2 => 1.0 - 2.0 * p,
            3 => {
                if p < 0.5 {
                    1.0
                } else {
                    -1.0
                }
            }
            // Somewhere new every turn, got to smoothly: a gust, not a step.
            _ => {
                let s = p * p * (3.0 - 2.0 * p);
                self.was + (self.held - self.was) * s
            }
        };
        let next = p + hz * dt;
        if next >= 1.0 {
            self.seed = self.seed.wrapping_add(0x9e37);
            self.was = self.held;
            self.held = chance(self.seed) * 2.0 - 1.0;
        }
        self.phase = next - next.floor();
        self.age += dt;
        let fade = match delay > 0.0 {
            true => (self.age / delay).min(1.0),
            false => 1.0,
        };
        v * fade
    }
}

/// `cents` as a ratio.
#[inline]
pub fn cents(cents: f32) -> f32 {
    exp2(cents / 1200.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_envelope_goes_up_down_and_away() {
        let rate = 48_000.0;
        let a = Adsr::new(0.01, 0.1, 0.5, 0.2, rate, 1.0);
        let mut e = Env::default();
        e.strike();
        let n = |e: &mut Env, k: usize| (0..k).map(|_| e.next(&a)).last().unwrap();
        // Up in 10 ms, in a straight line.
        assert!((n(&mut e, 240) - 0.5).abs() < 0.01);
        assert!((n(&mut e, 240) - 1.0).abs() < 1e-3);
        // Down to the sustain.
        assert!((n(&mut e, 9_600) - 0.5).abs() < 0.01);
        e.release();
        // 40 dB down after the release time, and over soon after.
        let after = n(&mut e, 9_600);
        assert!((after / 0.5 - 0.01).abs() < 0.002, "{after}");
        n(&mut e, 9_600);
        assert!(e.is_idle());
        for d in Dest::ALL {
            assert_eq!(Dest::at(d as usize), d);
        }
        for s in Source::ALL {
            assert_eq!(Source::at(s as usize), s);
        }
    }
}
