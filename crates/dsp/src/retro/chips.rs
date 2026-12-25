//! **The chips**, each as where the parameters stand that were its hardware.
//!
//! A chip here is not a mode. It is the list in [`Chip::sets`], every entry of
//! it an ordinary parameter, and [`worn`] only says which list the parameters
//! happen to agree with. Put another chip on a sound and the notes, the
//! envelope and the drawings stay; its tuning, its volume steps, its duties,
//! its noise and its tick change.
//!
//! # How true each is
//!
//! **Exact**, from the published registers: the clocks, dividers and register
//! sizes (so every pitch, sharp or flat), the duties, the number of levels and
//! the decibels between them, the noise registers with their taps and clocks,
//! the rates the envelopes step at, the order in which a triangle or an added
//! saw goes through its levels.
//!
//! **Approximate**: each machine's output circuit is one gentle filter at
//! either end; the SID's joined waves ([`sid`](super::sid)) and its filter,
//! which is a clean two-pole one; a register written in the middle of a cycle
//! is heard at once, where some chips waited for the counter to come round.
//!
//! **Where the Atari chips' and the PC Engine's registers are from.** The
//! POKEY's: Avery Lee's *Altirra Hardware Reference Manual*, sections 5.3 and
//! 5.5 and appendix A. The TIA's: Eckhard Stolberg's *Frequency and Waveform
//! Guide*, which has what each distortion puts out bit by bit, and for its nine
//! bits the order the Stella emulator's gates are wired in. The PC Engine's has
//! no maker's document that could be found: its taps are the ones that the
//! Mednafen and MAME emulators both have. `tests/published.rs` holds the
//! registers to all of them.
//!
//! **Left out**: the 2A03's and the POKEY's mixers, which push their channels
//! together a little when they are all loud; its sample channel; the SID's envelope bugs; the
//! Disk System's modulator and every FM chip.

use super::draw::Wave;
use super::params::{param as p, rest, Values};

/// One chip.
pub struct Chip {
    pub name: &'static str,
    /// Where it was.
    pub of: &'static str,
    pub sets: &'static [(u32, f32)],
    /// Steps and bits of its wave memory, if it had one.
    pub wave: Option<(usize, u8)>,
}

impl Chip {
    /// What there is to say about where its numbers are from, if they are not
    /// from a document of its maker's or a measurement of one.
    pub fn doubt(&self) -> Option<&'static str> {
        (self.name == "HuC6280")
            .then_some("No document of its noise could be found: that is as two emulators have it")
    }
}

/// Everything a chip has an opinion about. What one does not name rests.
pub const HARDWARE: &[u32] = &[
    p::COUNTER,
    p::CLOCK,
    p::REGISTER,
    p::COUNTER_SIZE,
    p::LEVELS,
    p::LEVEL_STEP,
    p::ONE_SIDED,
    p::OSC_A + p::DUTY_STEPS,
    p::OSC_A + p::HEIGHT,
    p::OSC_A + p::CLOCKS,
    p::OSC_B + p::DUTY_STEPS,
    p::OSC_B + p::HEIGHT,
    p::OSC_B + p::CLOCKS,
    p::NOISE_BITS,
    p::NOISE_TAPS,
    p::NOISE_TABLE,
    p::NOISE_FREE,
    p::CURVE,
    p::ENV_RATE,
    p::TICK,
    p::HARD_PAN,
    p::LOW_CUT,
    p::HIGH_CUT,
];

const A: u32 = p::OSC_A;
const B: u32 = p::OSC_B;
const ADDS: f32 = 2.0;
/// The player's tick, as [`TICKS`](super::params::TICKS) has them.
const PAL: f32 = 0.0;

/// The chips, in the order they are offered.
pub static CHIPS: &[Chip] = &[
    Chip {
        name: "2A03",
        of: "NES, Famicom",
        sets: &[
            (p::CLOCK, 1_789_773.0),
            (B + p::CLOCKS, 32.0),
            (p::NOISE_TABLE, 1.0),
            (p::ENV_RATE, 240.0),
            (p::LOW_CUT, 90.0),
            (p::HIGH_CUT, 14_000.0),
        ],
        wave: None,
    },
    Chip {
        name: "2A07",
        of: "NES, PAL",
        sets: &[
            (p::CLOCK, 1_662_607.0),
            (B + p::CLOCKS, 32.0),
            (p::NOISE_TABLE, 2.0),
            (p::ENV_RATE, 200.0),
            (p::TICK, PAL),
            (p::LOW_CUT, 90.0),
            (p::HIGH_CUT, 14_000.0),
        ],
        wave: None,
    },
    Chip {
        name: "VRC6",
        of: "Famicom cartridge",
        sets: &[
            (p::CLOCK, 1_789_773.0),
            (p::REGISTER, 12.0),
            (A + p::DUTY_STEPS, 16.0),
            (B + p::DUTY_STEPS, 16.0),
            (B + p::CLOCKS, 14.0),
            (p::NOISE_TABLE, 1.0),
            (p::LOW_CUT, 90.0),
            (p::HIGH_CUT, 14_000.0),
        ],
        wave: None,
    },
    Chip {
        name: "N163",
        of: "Famicom cartridge",
        sets: &[
            (p::COUNTER, ADDS),
            (p::CLOCK, 119_318.2),
            (p::REGISTER, 18.0),
            (p::COUNTER_SIZE, 21.0),
            (p::NOISE_TABLE, 1.0),
            (p::ONE_SIDED, 0.0),
            (p::HIGH_CUT, 14_000.0),
        ],
        wave: Some((16, 4)),
    },
    Chip {
        name: "2C33",
        of: "Famicom Disk System",
        sets: &[
            (p::COUNTER, ADDS),
            (p::CLOCK, 1_789_773.0),
            (p::REGISTER, 12.0),
            (p::COUNTER_SIZE, 22.0),
            (p::LEVELS, 33.0),
            (p::NOISE_TABLE, 1.0),
            (p::HIGH_CUT, 2_000.0),
        ],
        wave: Some((64, 6)),
    },
    Chip {
        name: "Game Boy",
        of: "LR35902",
        sets: &[
            (p::CLOCK, 4_194_304.0),
            (A + p::CLOCKS, 32.0),
            (B + p::CLOCKS, 64.0),
            (p::NOISE_TABLE, 3.0),
            (p::ENV_RATE, 64.0),
            (p::HARD_PAN, 1.0),
            (p::LOW_CUT, 28.0),
        ],
        wave: Some((32, 4)),
    },
    Chip {
        name: "SID",
        of: "Commodore 64",
        sets: &[
            (p::COUNTER, ADDS),
            (p::CLOCK, 985_248.0),
            (p::REGISTER, 16.0),
            (p::COUNTER_SIZE, 24.0),
            (p::LEVELS, 256.0),
            (A + p::DUTY_STEPS, 0.0),
            (A + p::HEIGHT, 0.0),
            (B + p::DUTY_STEPS, 0.0),
            (B + p::HEIGHT, 0.0),
            (p::NOISE_BITS, 23.0),
            (p::NOISE_TAPS, 33.0),
            (p::CURVE, 2.0),
            (p::TICK, PAL),
            (p::ONE_SIDED, 0.0),
            (p::HIGH_CUT, 16_000.0),
        ],
        wave: None,
    },
    Chip {
        name: "AY-3-8910",
        of: "ZX Spectrum 128, Amstrad",
        sets: &[
            (p::CLOCK, 1_773_400.0),
            (p::REGISTER, 12.0),
            (p::LEVEL_STEP, 3.0),
            (A + p::DUTY_STEPS, 2.0),
            (B + p::CLOCKS, 256.0),
            (p::NOISE_BITS, 17.0),
            (p::NOISE_TAPS, 9.0),
            (p::NOISE_TABLE, 4.0),
            (p::TICK, PAL),
        ],
        wave: None,
    },
    Chip {
        name: "YM2149",
        of: "Atari ST",
        sets: &[
            (p::CLOCK, 2_000_000.0),
            (p::REGISTER, 12.0),
            (p::LEVELS, 32.0),
            (p::LEVEL_STEP, 1.5),
            (A + p::DUTY_STEPS, 2.0),
            (A + p::HEIGHT, 32.0),
            (B + p::HEIGHT, 32.0),
            (B + p::CLOCKS, 256.0),
            (p::NOISE_BITS, 17.0),
            (p::NOISE_TAPS, 9.0),
            (p::NOISE_TABLE, 4.0),
            (p::TICK, PAL),
        ],
        wave: None,
    },
    Chip {
        name: "SN76489",
        of: "Master System, Game Gear",
        sets: &[
            (p::CLOCK, 3_579_545.0),
            (p::REGISTER, 10.0),
            (p::LEVEL_STEP, 2.0),
            (A + p::DUTY_STEPS, 2.0),
            (A + p::CLOCKS, 32.0),
            (B + p::DUTY_STEPS, 2.0),
            (B + p::CLOCKS, 32.0),
            (p::NOISE_BITS, 16.0),
            (p::NOISE_TAPS, 9.0),
            (p::NOISE_TABLE, 5.0),
        ],
        wave: None,
    },
    Chip {
        name: "HuC6280",
        of: "PC Engine, TurboGrafx",
        sets: &[
            (p::CLOCK, 3_579_545.0),
            (p::REGISTER, 12.0),
            (p::LEVELS, 32.0),
            (p::LEVEL_STEP, 1.5),
            (A + p::CLOCKS, 32.0),
            (B + p::CLOCKS, 32.0),
            (p::NOISE_BITS, 18.0),
            (p::NOISE_TAPS, 137_219.0),
            (p::NOISE_TABLE, 6.0),
            (p::ONE_SIDED, 0.0),
        ],
        wave: Some((32, 5)),
    },
    Chip {
        name: "SCC",
        of: "Konami MSX cartridge",
        sets: &[
            (p::CLOCK, 3_579_545.0),
            (p::REGISTER, 12.0),
            (A + p::CLOCKS, 32.0),
            (B + p::CLOCKS, 32.0),
            (p::NOISE_BITS, 17.0),
            (p::NOISE_TAPS, 9.0),
            (p::ONE_SIDED, 0.0),
        ],
        wave: Some((32, 8)),
    },
    Chip {
        name: "Namco WSG",
        of: "arcade, 1980",
        sets: &[
            (p::COUNTER, ADDS),
            (p::CLOCK, 96_000.0),
            (p::REGISTER, 20.0),
            (p::COUNTER_SIZE, 20.0),
            (p::ONE_SIDED, 0.0),
        ],
        wave: Some((32, 4)),
    },
    Chip {
        name: "Paula",
        of: "Amiga",
        sets: &[
            (p::CLOCK, 3_546_895.0),
            (p::REGISTER, 16.0),
            (p::LEVELS, 65.0),
            (A + p::DUTY_STEPS, 32.0),
            (A + p::CLOCKS, 32.0),
            (B + p::DUTY_STEPS, 32.0),
            (B + p::CLOCKS, 32.0),
            (p::TICK, PAL),
            (p::ONE_SIDED, 0.0),
            (p::HIGH_CUT, 4_900.0),
        ],
        wave: Some((32, 8)),
    },
    Chip {
        name: "POKEY",
        of: "Atari 8-bit, arcade",
        sets: &[
            (p::CLOCK, 1_789_773.0),
            (p::REGISTER, 8.0),
            (A + p::DUTY_STEPS, 2.0),
            (A + p::CLOCKS, 56.0),
            (B + p::DUTY_STEPS, 2.0),
            (B + p::CLOCKS, 56.0),
            (p::NOISE_BITS, 17.0),
            (p::NOISE_TAPS, 33.0),
            (p::NOISE_TABLE, 7.0),
            (p::NOISE_FREE, 1.0),
        ],
        wave: None,
    },
    Chip {
        name: "TIA",
        of: "Atari 2600",
        sets: &[
            (p::CLOCK, 31_399.5),
            (p::REGISTER, 5.0),
            (A + p::DUTY_STEPS, 2.0),
            (A + p::CLOCKS, 2.0),
            (B + p::DUTY_STEPS, 2.0),
            (B + p::CLOCKS, 6.0),
            (p::NOISE_BITS, 9.0),
            (p::NOISE_TAPS, 17.0),
            (p::NOISE_TABLE, 7.0),
        ],
        wave: None,
    },
    Chip {
        name: "Beeper",
        of: "one wire: ZX Spectrum, PC",
        sets: &[
            (p::COUNTER, 0.0),
            (p::LEVELS, 2.0),
            (A + p::DUTY_STEPS, 0.0),
            (B + p::DUTY_STEPS, 0.0),
            (p::TICK, PAL),
            (p::LOW_CUT, 60.0),
            (p::HIGH_CUT, 12_000.0),
        ],
        wave: None,
    },
    Chip {
        name: "No chip",
        of: "in tune, smooth, unbound",
        sets: &[
            (p::COUNTER, 0.0),
            (p::LEVELS, 0.0),
            (A + p::DUTY_STEPS, 0.0),
            (A + p::HEIGHT, 0.0),
            (B + p::DUTY_STEPS, 0.0),
            (B + p::HEIGHT, 0.0),
            (p::CURVE, 1.0),
            (p::ONE_SIDED, 0.0),
        ],
        wave: None,
    },
];

impl Chip {
    /// Where it has each of [`HARDWARE`].
    pub fn at(&self, id: u32) -> f32 {
        let named = self.sets.iter().find(|(i, _)| *i == id);
        named.map_or_else(|| rest(id), |(_, v)| *v)
    }

    pub fn named(name: &str) -> Option<&'static Chip> {
        CHIPS.iter().find(|c| c.name == name)
    }
}

/// Which chip these are the parameters of, if they are all of one.
pub fn worn(value: impl Fn(u32) -> f32) -> Option<&'static Chip> {
    CHIPS.iter().find(|c| {
        (HARDWARE.iter()).all(|&id| (value(id) - c.at(id)).abs() <= c.at(id).abs() * 1e-6)
    })
}

/// The same, of a whole set.
pub fn worn_by(values: &Values) -> Option<&'static Chip> {
    worn(|id| values.get(id))
}

/// The sizes waves came in, for a list to pick from.
pub const FORMATS: &[(&str, usize, u8)] = &[
    ("32 x 4: Game Boy, Namco", 32, 4),
    ("32 x 5: PC Engine", 32, 5),
    ("32 x 8: SCC, Amiga", 32, 8),
    ("64 x 6: Disk System", 64, 6),
    ("16 x 4: N163", 16, 4),
    ("128 x 4: N163, long", 128, 4),
    ("8 x 4", 8, 4),
    ("64 x 8: Amiga", 64, 8),
    ("128 x 8: Amiga", 128, 8),
    ("256 x 8", 256, 8),
    ("32 x 1: one bit", 32, 1),
    ("16 x 2", 16, 2),
];

/// Ways of wiring the noise, for a list to pick from: its name, the bits, the
/// taps, what is heard of it (as the parameter has it) and its gate.
pub const NOISES: &[(&str, u32, u32, u32, u32)] = &[
    ("2A03 long, Game Boy 15-bit", 15, 0b11, 1, 0),
    ("2A03 short (93 steps)", 15, 0b100_0001, 1, 0),
    ("Game Boy 7-bit", 7, 0b11, 1, 0),
    ("AY, YM2149 17-bit", 17, 0b1001, 1, 0),
    ("SN76489 white (Sega)", 16, 0b1001, 1, 0),
    ("SN76489 periodic (Sega)", 16, 1, 1, 0),
    ("SN76489 periodic (15)", 15, 1, 1, 0),
    ("PC Engine 18-bit", 18, 137_219, 1, 0),
    ("SID 23-bit", 23, 0b10_0001, 2, 0),
    ("Atari 4-bit", 4, 0b11, 1, 0),
    ("Atari 5-bit", 5, 0b101, 1, 0),
    ("TIA 9-bit", 9, 0b1_0001, 1, 0),
    ("POKEY 9-bit", 9, 0b10_0001, 1, 0),
    ("POKEY 17-bit", 17, 0b10_0001, 1, 0),
    ("Atari 5 into 4", 4, 0b11, 1, 1),
    ("Atari 5 into a square", 2, 1, 1, 1),
    ("POKEY 5 into 17", 17, 0b10_0001, 1, 1),
    ("TIA 31 into 4", 4, 0b11, 1, 2),
    ("TIA 31 into a square", 2, 1, 1, 2),
    ("Sample and hold", 15, 0b11, 3, 0),
];

/// A wave the size this chip had, if it had a size.
pub fn fitted(chip: &Chip, w: &Wave) -> Wave {
    match chip.wave {
        Some((steps, bits)) => w.regrid(steps, bits),
        None => w.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_chip_is_made_of_things_a_chip_decides_and_is_known_by_them() {
        for c in CHIPS {
            let mut v = Values::default();
            for &(id, value) in c.sets {
                assert!(HARDWARE.contains(&id), "{}: {id}", c.name);
                v.set(id, value);
                assert_eq!(v.get(id), value, "{}: {id} does not reach {value}", c.name);
            }
            assert_eq!(worn_by(&v).map(|c| c.name), Some(c.name));
            v.set(p::REGISTER, 7.0);
            assert!(worn_by(&v).is_none(), "{}", c.name);
        }
    }
}
