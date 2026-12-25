//! **The jack field**: every output and input of the panel, what is normalled
//! into each input while nothing is plugged into it, and the patch the cables
//! make, worked out once whenever a cable or a knob changes.
//!
//! An output's value is the newest sample its module made. A module made
//! later in a sample than the one reading it ([`out`] is in the order they
//! are made) has not made this sample's yet, so a cable going back up the
//! chain reads the last one, as a feedback patch does in hardware.
//!
//! A cable into an input takes the place of what is normalled there. Several
//! cables into one input are added; one output may go to any number of
//! inputs. Every cable has an amount, from −1 to 1.
//!
//! The numbers of both lists are saved in projects (as the cables'
//! parameters): add at the end, never reorder.

/// The outputs, in the order the modules are made in a sample.
pub mod out {
    pub const NONE: u8 = 0;
    pub const PITCH: u8 = 1;
    pub const GATE: u8 = 2;
    pub const VELOCITY: u8 = 3;
    pub const PRESSURE: u8 = 4;
    pub const WHEEL: u8 = 5;
    pub const NOTE_MOD: u8 = 6;
    pub const LFO1: u8 = 7;
    pub const LFO2: u8 = 8;
    pub const ENV1: u8 = 9;
    pub const ENV2: u8 = 10;
    pub const FUNC: u8 = 11;
    pub const NOISE: u8 = 12;
    pub const SH: u8 = 13;
    pub const SLEW: u8 = 14;
    pub const ATT_A: u8 = 15;
    pub const ATT_B: u8 = 16;
    pub const MULT: u8 = 17;
    /// The first oscillator's five outputs, then the second's.
    pub const VCO1: u8 = 18;
    pub const VCO2: u8 = 23;
    pub const RING: u8 = 28;
    pub const MIXER: u8 = 29;
    pub const FOLDER: u8 = 30;
    pub const FILTER: u8 = 31;
    pub const VCA: u8 = 32;
    /// A new number for every note.
    pub const CHANCE: u8 = 33;
    pub const COUNT: usize = 34;
}

/// The inputs.
pub mod inp {
    pub const NONE: u8 = 0;
    /// The first oscillator's pitch, linear FM, exponential FM, pulse width
    /// and sync; then the second's.
    pub const VCO1: u8 = 1;
    pub const VCO2: u8 = 6;
    pub const PITCH: u8 = 0;
    pub const LIN_FM: u8 = 1;
    pub const EXP_FM: u8 = 2;
    pub const PWM: u8 = 3;
    pub const SYNC: u8 = 4;
    pub const RING_A: u8 = 11;
    pub const RING_B: u8 = 12;
    /// The mixer's six channels.
    pub const MIX: u8 = 13;
    pub const FOLD_IN: u8 = 19;
    pub const FOLD_CV: u8 = 20;
    pub const FILTER_IN: u8 = 21;
    /// Cutoff from the envelope, from the LFO, and from the key.
    pub const CUTOFF: u8 = 22;
    pub const RESONANCE: u8 = 25;
    pub const VCA_IN: u8 = 26;
    pub const VCA_CV: u8 = 27;
    pub const ENV1_GATE: u8 = 28;
    pub const ENV2_GATE: u8 = 29;
    pub const FUNC_TRIG: u8 = 30;
    pub const LFO1_RATE: u8 = 31;
    pub const LFO2_RATE: u8 = 32;
    pub const SH_IN: u8 = 33;
    pub const SH_CLOCK: u8 = 34;
    pub const SLEW_IN: u8 = 35;
    pub const ATT_A: u8 = 36;
    pub const ATT_B: u8 = 37;
    pub const MULT: u8 = 38;
    /// How much of each effect.
    pub const FX: u8 = 39;
    pub const PAN: u8 = 42;
    pub const COUNT: usize = 43;
}

/// What is plugged into an input while no cable is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Normal {
    Nothing,
    Jack(u8),
    /// An oscillator's wave chosen for the mixer: 0 or 1.
    Main(u8),
    /// The first oscillator's reset, exactly when it happened.
    Reset,
    /// A steady 1, as an attenuverter is given with nothing in it.
    One,
}

/// A jack, for the panel.
#[derive(Clone, Copy, Debug)]
pub struct Jack {
    pub name: &'static str,
    /// The module it is on.
    pub module: &'static str,
}

const fn j(module: &'static str, name: &'static str) -> Jack {
    Jack { name, module }
}

/// Every output, by number.
pub const OUTS: [Jack; out::COUNT] = [
    j("", "None"),
    j("Keys", "Pitch"),
    j("Keys", "Gate"),
    j("Keys", "Velocity"),
    j("Keys", "Pressure"),
    j("Keys", "Wheel"),
    j("Keys", "Note mod"),
    j("LFO 1", "Out"),
    j("LFO 2", "Out"),
    j("Env 1", "Out"),
    j("Env 2", "Out"),
    j("Function", "Out"),
    j("Noise", "Out"),
    j("S&H", "Out"),
    j("Slew", "Out"),
    j("Utility", "A"),
    j("Utility", "B"),
    j("Utility", "Mult"),
    j("VCO 1", "Saw"),
    j("VCO 1", "Pulse"),
    j("VCO 1", "Tri"),
    j("VCO 1", "Sine"),
    j("VCO 1", "Sub"),
    j("VCO 2", "Saw"),
    j("VCO 2", "Pulse"),
    j("VCO 2", "Tri"),
    j("VCO 2", "Sine"),
    j("VCO 2", "Sub"),
    j("Ring", "Out"),
    j("Mixer", "Out"),
    j("Folder", "Out"),
    j("Filter", "Out"),
    j("VCA", "Out"),
    j("Keys", "Chance"),
];

/// Every input, by number.
pub const INS: [Jack; inp::COUNT] = [
    j("", "None"),
    j("VCO 1", "Pitch"),
    j("VCO 1", "Lin FM"),
    j("VCO 1", "Exp FM"),
    j("VCO 1", "PWM"),
    j("VCO 1", "Sync"),
    j("VCO 2", "Pitch"),
    j("VCO 2", "Lin FM"),
    j("VCO 2", "Exp FM"),
    j("VCO 2", "PWM"),
    j("VCO 2", "Sync"),
    j("Ring", "A"),
    j("Ring", "B"),
    j("Mixer", "1"),
    j("Mixer", "2"),
    j("Mixer", "3"),
    j("Mixer", "4"),
    j("Mixer", "5"),
    j("Mixer", "6"),
    j("Folder", "In"),
    j("Folder", "Fold"),
    j("Filter", "In"),
    j("Filter", "Cut 1"),
    j("Filter", "Cut 2"),
    j("Filter", "Cut 3"),
    j("Filter", "Res"),
    j("VCA", "In"),
    j("VCA", "CV"),
    j("Env 1", "Gate"),
    j("Env 2", "Gate"),
    j("Function", "Trig"),
    j("LFO 1", "Rate"),
    j("LFO 2", "Rate"),
    j("S&H", "In"),
    j("S&H", "Clock"),
    j("Slew", "In"),
    j("Utility", "A"),
    j("Utility", "B"),
    j("Utility", "Mult"),
    j("Effects", "FX 1"),
    j("Effects", "FX 2"),
    j("Effects", "FX 3"),
    j("Effects", "Pan"),
];

/// What is normalled into each input.
pub fn normal(input: u8) -> Normal {
    use Normal::*;
    match input {
        // Both oscillators follow the keys.
        1 | 6 => Jack(out::PITCH),
        // Each one's linear FM from the other.
        2 => Main(1),
        7 => Main(0),
        // Exponential FM from the first envelope, pulse width from the first
        // LFO.
        3 | 8 => Jack(out::ENV1),
        4 | 9 => Jack(out::LFO1),
        // The second oscillator synced to the first.
        10 => Reset,
        inp::RING_A => Main(0),
        inp::RING_B => Main(1),
        13 => Main(0),
        14 => Main(1),
        15 => Jack(out::VCO1 + 4),
        16 => Jack(out::NOISE),
        17 => Jack(out::RING),
        // The output, fed back into the mixer.
        18 => Jack(out::VCA),
        inp::FOLD_IN => Jack(out::MIXER),
        inp::FILTER_IN => Jack(out::FOLDER),
        22 => Jack(out::ENV1),
        23 => Jack(out::LFO1),
        24 => Jack(out::PITCH),
        inp::VCA_IN => Jack(out::FILTER),
        inp::VCA_CV => Jack(out::ENV2),
        inp::ENV1_GATE | inp::ENV2_GATE | inp::FUNC_TRIG => Jack(out::GATE),
        inp::SH_IN => Jack(out::NOISE),
        inp::SH_CLOCK => Jack(out::LFO1),
        inp::SLEW_IN => Jack(out::SH),
        inp::ATT_A | inp::ATT_B => One,
        _ => Nothing,
    }
}

/// The most cables there can be.
pub const CABLES: usize = 32;

/// One cable: from an output to an input, and how much.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cable {
    pub from: u8,
    pub to: u8,
    pub amount: f32,
}

impl Cable {
    pub fn plugged(&self) -> bool {
        self.from != out::NONE
            && self.to != inp::NONE
            && (self.from as usize) < out::COUNT
            && (self.to as usize) < inp::COUNT
    }
}

/// What feeds one input, worked out from the cables.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Feed {
    Normal(Normal),
    /// Cables `start..start + len` of [`Patch::cables`].
    Cables {
        start: u8,
        len: u8,
    },
}

/// The cables, sorted by where they go, and what each input is fed by.
#[derive(Clone, Debug)]
pub struct Patch {
    pub feeds: [Feed; inp::COUNT],
    /// `(output, amount)`, grouped by input.
    pub cables: [(u8, f32); CABLES],
}

impl Default for Patch {
    fn default() -> Self {
        Self::new(&[])
    }
}

impl Patch {
    /// From the cables as they are. Allocates nothing.
    pub fn new(cables: &[Cable]) -> Self {
        let mut p = Self {
            feeds: [Feed::Normal(Normal::Nothing); inp::COUNT],
            cables: [(0, 0.0); CABLES],
        };
        let mut n = 0usize;
        for i in 0..inp::COUNT {
            let start = n;
            for c in cables.iter().filter(|c| c.plugged() && c.to as usize == i) {
                if n < CABLES {
                    p.cables[n] = (c.from, c.amount);
                    n += 1;
                }
            }
            p.feeds[i] = if n > start {
                Feed::Cables {
                    start: start as u8,
                    len: (n - start) as u8,
                }
            } else {
                Feed::Normal(normal(i as u8))
            };
        }
        p
    }

    /// Whether a cable is plugged into `input`.
    pub fn patched(&self, input: u8) -> bool {
        matches!(self.feeds[input as usize], Feed::Cables { .. })
    }

    /// The outputs `input` reads, by cable or normal.
    pub fn reads(&self, input: u8, mut each: impl FnMut(u8)) {
        match self.feeds[input as usize] {
            Feed::Normal(Normal::Jack(o)) => each(o),
            Feed::Normal(Normal::Main(v)) => {
                // Whichever wave is chosen: all five, to be safe.
                let first = if v == 0 { out::VCO1 } else { out::VCO2 };
                (first..first + 5).for_each(&mut each);
            }
            Feed::Normal(Normal::Reset) => each(out::VCO1),
            Feed::Normal(_) => {}
            Feed::Cables { start, len } => {
                for c in &self.cables[start as usize..(start + len) as usize] {
                    each(c.0);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_jack_has_a_name_of_its_own_on_its_module() {
        for list in [&OUTS[..], &INS[..]] {
            for (i, a) in list.iter().enumerate() {
                for b in &list[i + 1..] {
                    assert!(a.module != b.module || a.name != b.name, "{}", a.name);
                }
            }
        }
    }

    #[test]
    fn a_cable_takes_the_place_of_what_is_normalled() {
        let p = Patch::new(&[]);
        assert_eq!(
            p.feeds[inp::VCA_CV as usize],
            Feed::Normal(Normal::Jack(out::ENV2))
        );
        let p = Patch::new(&[Cable {
            from: out::LFO1,
            to: inp::VCA_CV,
            amount: 0.5,
        }]);
        assert!(p.patched(inp::VCA_CV));
        let mut read = Vec::new();
        p.reads(inp::VCA_CV, |o| read.push(o));
        assert_eq!(read, vec![out::LFO1]);
    }
}
