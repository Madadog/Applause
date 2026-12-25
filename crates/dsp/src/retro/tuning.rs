//! **Tuning**: which pitches a chip had.
//!
//! A sound chip has a clock and a number to divide it by, and only whole
//! numbers will do. Low notes have hundreds of divisors to the semitone and are
//! in tune; high ones have one or two, and go off by the tens of cents that
//! make a fast run on one sound the way it does. Others (the SID, the Famicom
//! Disk System) add a whole number to a counter each clock instead, which puts
//! the poor notes at the bottom. [`Chip`] is either, from its clock, its
//! register's size and how many clocks make a cycle.
//!
//! The noise has a clock of its own, and most chips had a short list of them
//! ([`Rates`]).

/// How a chip turns a number into a pitch.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Counter {
    /// Any pitch at all.
    #[default]
    Free,
    /// `clock / (clocks × n)`.
    Divides,
    /// `n × clock / 2^size`.
    Adds,
}

/// A chip's clock and the registers behind it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Chip {
    pub counter: Counter,
    /// Hz.
    pub clock: f64,
    /// How many bits the number has.
    pub bits: u32,
    /// How many bits the counter it is added to has.
    pub size: u32,
    /// How strictly: 1 plays what the chip would, 0 the note as written.
    pub strict: f64,
}

impl Default for Chip {
    fn default() -> Self {
        Self {
            counter: Counter::Free,
            clock: 1_789_773.0,
            bits: 11,
            size: 24,
            strict: 1.0,
        }
    }
}

impl Chip {
    /// The largest number the register holds. A divider counts one more than
    /// it is told, so `n` here is 1 to a power of two.
    fn most(&self) -> f64 {
        f64::from(1u32 << self.bits.clamp(1, 24))
    }

    /// What is in the register for `hz`, at `clocks` a cycle.
    pub fn number(&self, hz: f64, clocks: f64) -> f64 {
        let n = match self.counter {
            Counter::Free => return 0.0,
            Counter::Divides => self.clock / (clocks * hz),
            Counter::Adds => hz * self.size_of() / self.clock,
        };
        n.round().clamp(1.0, self.most())
    }

    fn size_of(&self) -> f64 {
        (self.size.clamp(1, 40) as f64).exp2()
    }

    /// The pitch that comes out when `hz` is asked for.
    pub fn pitch(&self, hz: f64, clocks: f64) -> f64 {
        let n = self.number(hz, clocks);
        let there = match self.counter {
            Counter::Free => return hz,
            Counter::Divides => self.clock / (clocks * n),
            Counter::Adds => n * self.clock / self.size_of(),
        };
        match self.strict {
            s if s >= 1.0 => there,
            s if s <= 0.0 => hz,
            s => hz * (there / hz).powf(s),
        }
    }

    /// Whether `hz` is too low for the register, which is where a sweep that
    /// runs down falls silent.
    pub fn is_under(&self, hz: f64, clocks: f64) -> bool {
        self.counter == Counter::Divides
            && self.strict > 0.0
            && self.clock / (clocks * hz) > self.most() + 0.5
    }
}

/// The clocks a chip's noise could have.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Rates {
    /// Any.
    #[default]
    Any,
    /// The 2A03's sixteen.
    Nes,
    /// The 2A07's, in a PAL machine.
    NesPal,
    /// The Game Boy's eight by fourteen.
    GameBoy,
    /// Five bits of divider after sixteen: the AY and the YM2149.
    Ay,
    /// The SN76489's three.
    Sn,
    /// Five bits after sixty-four, and half of one where they are all set: the
    /// PC Engine.
    Engine,
    /// Whatever the tone's own register can hold, the register being clocked
    /// twice for each cycle of the tone it would have been: the Atari chips.
    Tone,
}

const NES: [u32; 16] = [
    4, 8, 16, 32, 64, 96, 128, 160, 202, 254, 380, 508, 762, 1016, 2034, 4068,
];
const NES_PAL: [u32; 16] = [
    4, 8, 14, 30, 60, 88, 118, 148, 188, 236, 354, 472, 708, 944, 1890, 3778,
];
const SN: [u32; 3] = [512, 1024, 2048];

impl Rates {
    /// How many there are, if that is a short list.
    pub fn count(self) -> Option<usize> {
        match self {
            Rates::Any | Rates::Tone => None,
            Rates::Nes | Rates::NesPal => Some(16),
            Rates::GameBoy => Some(GAME_BOY.len()),
            Rates::Ay => Some(31),
            Rates::Engine => Some(32),
            Rates::Sn => Some(3),
        }
    }

    /// The chip's clocks in one of the `n`th, from the fastest.
    pub fn clocks(self, n: usize) -> u32 {
        match self {
            Rates::Nes => NES[n.min(15)],
            Rates::NesPal => NES_PAL[n.min(15)],
            Rates::GameBoy => GAME_BOY[n.min(GAME_BOY.len() - 1)],
            Rates::Ay => 16 * (n as u32 + 1).min(31),
            Rates::Sn => SN[n.min(2)],
            Rates::Engine => (64 * n as u32).clamp(32, 64 * 31),
            Rates::Any | Rates::Tone => 1,
        }
    }

    /// Which one is nearest `hz`, by ear.
    pub fn nearest(self, hz: f64, clock: f64) -> Option<usize> {
        let want = (clock / hz.max(1e-3)).ln();
        let off = |n: usize| (f64::from(self.clocks(n)).ln() - want).abs();
        (0..self.count()?).min_by(|a, b| off(*a).total_cmp(&off(*b)))
    }

    /// The clock heard when `hz` is asked for, `along` places higher. `clocks`
    /// is how many the tone takes to go round.
    pub fn rate(self, hz: f64, along: i32, chip: &Chip, clocks: f64) -> f64 {
        match (self, self.nearest(hz, chip.clock)) {
            (_, Some(n)) => {
                let last = self.count().unwrap_or(1) as i32 - 1;
                let n = (n as i32 - along).clamp(0, last) as usize;
                chip.clock / f64::from(self.clocks(n))
            }
            (Rates::Tone, _) => chip.pitch(moved(hz, along) * 0.5, clocks) * 2.0,
            _ => moved(hz, along),
        }
    }
}

fn moved(hz: f64, semitones: i32) -> f64 {
    match semitones {
        0 => hz,
        s => hz * (f64::from(s) / 12.0).exp2(),
    }
}

/// `16 × r × 2^s` clocks at 4.19 MHz for `r` of a half and 1 to 7, and `s` of
/// 0 to 13: in order, once each.
const GAME_BOY: [u32; 60] = {
    let mut out = [0u32; 60];
    let mut at = 0;
    let mut last = 0;
    // The next larger of all there are, over and over.
    while at < out.len() {
        let mut best = u32::MAX;
        let mut s = 0;
        while s < 14 {
            let mut r = 0;
            while r < 8 {
                let n = if r == 0 { 8 } else { 16 * r } << s;
                if n > last && n < best {
                    best = n;
                }
                r += 1;
            }
            s += 1;
        }
        out[at] = best;
        last = best;
        at += 1;
    }
    out
};

#[cfg(test)]
mod tests {
    use super::*;

    fn note(n: u8) -> f64 {
        440.0 * ((f64::from(n) - 69.0) / 12.0).exp2()
    }

    fn nes() -> Chip {
        Chip {
            counter: Counter::Divides,
            ..Chip::default()
        }
    }

    fn cents(a: f64, b: f64) -> f64 {
        1200.0 * (a / b).log2()
    }

    #[test]
    fn each_chip_plays_the_pitches_its_documents_say() {
        // A4, from the published period tables.
        let nes = nes();
        assert_eq!(nes.number(440.0, 16.0), 254.0); // t = 253
        assert!((nes.pitch(440.0, 16.0) - 440.397).abs() < 0.01);
        // The triangle is an octave under a pulse with the same number.
        assert!((nes.pitch(220.0, 32.0) - 220.198).abs() < 0.01);
        let gb = Chip {
            clock: 4_194_304.0,
            ..nes
        };
        // x = 1750: 131072 / 298.
        assert_eq!(2048.0 - gb.number(440.0, 32.0), 1750.0);
        assert!((gb.pitch(440.0, 32.0) - 131_072.0 / 298.0).abs() < 1e-6);
        let sid = Chip {
            counter: Counter::Adds,
            clock: 985_248.0,
            bits: 16,
            size: 24,
            strict: 1.0,
        };
        assert_eq!(sid.number(440.0, 0.0), 7493.0); // $1D45, the PAL table's A4
        let sn = Chip {
            clock: 3_579_545.0,
            bits: 10,
            ..nes
        };
        assert_eq!(sn.number(440.0, 32.0), 254.0); // $0FE
        assert!((sn.pitch(440.0, 32.0) - 440.4).abs() < 0.01);
        let ay = Chip {
            clock: 1_773_400.0,
            bits: 12,
            ..nes
        };
        assert_eq!(ay.number(440.0, 16.0), 252.0);
    }

    #[test]
    fn high_notes_go_out_of_tune_and_the_switch_brings_them_back() {
        let nes = nes();
        // C8 is off by more than ten cents, C3 by less than one.
        assert!(cents(nes.pitch(note(108), 16.0), note(108)).abs() > 3.0);
        assert!(cents(nes.pitch(note(48), 16.0), note(48)).abs() < 1.0);
        let worst = (84..=108)
            .map(|n| cents(nes.pitch(note(n), 16.0), note(n)).abs())
            .fold(0.0, f64::max);
        assert!(worst > 10.0, "{worst}");
        for strict in [0.0, 0.5] {
            let c = Chip { strict, ..nes };
            let off = cents(c.pitch(note(107), 16.0), note(107));
            let full = cents(nes.pitch(note(107), 16.0), note(107));
            assert!((off - full * strict).abs() < 1e-6);
        }
        // Under the lowest it can play, it plays the lowest.
        assert!((nes.pitch(20.0, 16.0) - 1_789_773.0 / 32768.0).abs() < 1e-6);
        assert!(nes.is_under(20.0, 16.0) && !nes.is_under(60.0, 16.0));
    }

    #[test]
    fn noise_is_clocked_as_the_tables_say() {
        let nes = nes();
        let near = |a: f64, b: f64| (a / b - 1.0).abs() < 1e-4;
        assert!(near(Rates::Nes.rate(1e9, 0, &nes, 16.0), 447_443.2));
        assert!(near(Rates::Nes.rate(1e9, 0, &nes, 16.0) / 93.0, 4811.2));
        assert!(near(
            Rates::Nes.rate(1.0, 0, &nes, 16.0),
            1_789_773.0 / 4068.0
        ));
        // One place along is the next in the table.
        assert!(near(
            Rates::Nes.rate(1.0, 1, &nes, 16.0),
            1_789_773.0 / 2034.0
        ));
        let gb = Chip {
            clock: 4_194_304.0,
            ..nes
        };
        assert!(near(Rates::GameBoy.rate(1e9, 0, &gb, 16.0), 524_288.0));
        assert!(near(Rates::GameBoy.rate(1e-3, 0, &gb, 16.0), 4.571_428));
        assert!(GAME_BOY.windows(2).all(|w| w[0] < w[1]));
        let ay = Chip {
            clock: 1_773_400.0,
            ..nes
        };
        assert!(near(Rates::Ay.rate(1e9, 0, &ay, 16.0), 110_837.5));
        let sn = Chip {
            clock: 3_579_545.0,
            ..nes
        };
        assert!(near(Rates::Sn.rate(7000.0, 0, &sn, 16.0), 6991.3));
    }
}
