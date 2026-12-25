//! **Noise**: a shift register being clocked, which is what every chip's noise
//! is.
//!
//! A register of so many bits moves along by one each clock; what falls off the
//! end is the sound, and what comes in at the top is some of its bits added
//! together. Which bits ([`Register::taps`]) and how many it has decide how long
//! it is before it repeats: 32767 clocks for the 2A03's, 93 for the same
//! register with one wire moved, which is short enough to be a note.
//!
//! | | bits | taps | repeats after |
//! |---|---|---|---|
//! | 2A03 | 15 | 0, 1 | 32767 |
//! | 2A03, short | 15 | 0, 6 | 93 (or 31, by where it was) |
//! | Game Boy | 15 or 7 | 0, 1 | 32767, 127 |
//! | AY, YM2149 | 17 | 0, 3 | 131071 |
//! | SN76489 (Sega) | 16 | 0, 3 | 57337 |
//! | SN76489 (BBC, Coleco) | 15 | 0, 1 | 32767 |
//! | either, "periodic" | 16 or 15 | 0 | 16 or 15: a thin pulse |
//! | HuC6280 | 18 | 0, 1, 11, 12, 17 | 131071 |
//! | SID | 23 | 0, 5 | 8388607, and eight bits of it are heard |
//! | POKEY, TIA | 4 and 5 | 0, 1 and 0, 2 | 15 and 31 |
//! | TIA | 9 | 0, 4 | 511 |
//! | POKEY | 9 or 17 | 0, 5 | 511, 131071 |
//!
//! The POKEY's are built the other way up, with a nought for every one here,
//! which is the same sound.
//!
//! The Atari chips go further. A second register of five bits can say which
//! clocks the first one hears ([`Gate`]), and the POKEY's registers run at the
//! chip's own clock all the time and a note only looks at them now and then
//! ([`Register::stride`]), so the pattern depends on the note.

use super::edge::{Edges, Kernel, Line, TAPS};
use super::tone::Gain;

/// What is heard of the register.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Heard {
    /// The bit that falls off the end.
    #[default]
    Bit,
    /// Eight of its bits as a level, the way the SID picks them.
    Eight,
    /// A new level each clock that owes nothing to the last: sample and hold.
    Levels,
}

/// What says which clocks the register hears.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Gate {
    #[default]
    Open,
    /// The 5-bit register: 16 clocks of 31, scattered.
    Five,
    /// Two clocks in 31, 18 and 13 apart: the TIA's divide by 31.
    Thirty,
}

/// How the register is wired.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Register {
    /// 2 to 24.
    pub bits: u32,
    /// Bit `n` set: the `n`th bit from the end is added into what comes in.
    pub taps: u32,
    pub heard: Heard,
    pub gate: Gate,
    /// How many times the register moves for each clock that is heard. 1,
    /// except for a register that runs free.
    pub stride: u32,
}

impl Default for Register {
    fn default() -> Self {
        Self {
            bits: 15,
            taps: 0b11,
            heard: Heard::Bit,
            gate: Gate::Open,
            stride: 1,
        }
    }
}

impl Register {
    pub fn mask(&self) -> u32 {
        (1u32 << self.bits.clamp(2, 24)) - 1
    }

    /// The register moved along by one.
    #[inline]
    pub fn moved(&self, state: u32) -> u32 {
        let into = (state & self.taps).count_ones() & 1;
        (state >> 1) | (into << (self.bits.clamp(2, 24) - 1))
    }

    /// The register as a chip has it when it is switched on. One bit, at the
    /// top, which is what makes a "periodic" register a thin pulse.
    pub fn start(&self) -> u32 {
        1 << (self.bits.clamp(2, 24) - 1)
    }

    /// Clocks before it repeats, from its start, if that is fewer than
    /// `most`: how long one cycle of the note it plays is.
    pub fn repeats(&self, most: u32) -> Option<u32> {
        let mut at = Shift::new(self);
        let begin = at;
        // It may wander before it comes round (the short 2A03 does not, and
        // nothing here does, as the bit that falls off is always tapped); a
        // register wired otherwise is given up on.
        (1..=most).find(|_| {
            at.clock(self, None);
            (at.state, at.five, at.beat) == (begin.state, begin.five, begin.beat)
        })
    }
}

/// The 5-bit register both Atari chips have, moved along by one: x⁵ + x³ + 1.
fn five(state: u8) -> u8 {
    let into = (state ^ (state >> 2)) & 1;
    (state >> 1) | (into << 4)
}

/// A register `stride` moves further on in one go: which bits of the old make
/// each bit of the new. Worked out when the stride changes, not when it moves.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Leap {
    of: (u32, u32, u32),
    rows: [u32; 24],
}

impl Leap {
    pub fn new(r: &Register) -> Leap {
        let bits = r.bits.clamp(2, 24) as usize;
        // A register as a matrix over bits: row `n` is the mask of the old bits
        // that add up to new bit `n`.
        let mut once = [0u32; 24];
        for (n, row) in once.iter_mut().enumerate().take(bits) {
            *row = if n + 1 == bits { r.taps } else { 1 << (n + 1) };
        }
        let times = |a: &[u32; 24], b: &[u32; 24]| {
            // `a` after `b`.
            let mut out = [0u32; 24];
            for n in 0..bits {
                let mut left = a[n] & r.mask();
                while left != 0 {
                    out[n] ^= b[left.trailing_zeros() as usize];
                    left &= left - 1;
                }
            }
            out
        };
        let mut rows = [0u32; 24];
        for (n, row) in rows.iter_mut().enumerate().take(bits) {
            *row = 1 << n;
        }
        let mut left = r.stride;
        while left != 0 {
            if left & 1 == 1 {
                rows = times(&once, &rows);
            }
            once = times(&once, &once);
            left >>= 1;
        }
        Leap {
            of: (r.bits, r.taps, r.stride),
            rows,
        }
    }

    pub fn is_of(&self, r: &Register) -> bool {
        self.of == (r.bits, r.taps, r.stride)
    }

    fn moved(&self, state: u32) -> u32 {
        (0..self.of.0.clamp(2, 24) as usize).fold(0, |new, n| {
            new | (((state & self.rows[n]).count_ones() & 1) << n)
        })
    }
}

/// The registers themselves, as they stand.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Shift {
    state: u32,
    five: u8,
    /// Where the divide by 31 has got to.
    beat: u8,
    /// Where [`Heard::Levels`] has got to.
    dice: u32,
}

impl Shift {
    pub fn new(r: &Register) -> Shift {
        Shift {
            state: r.start(),
            five: 0b10000,
            beat: 0,
            dice: 0x2545_f491,
        }
    }

    /// One clock.
    #[inline]
    pub fn clock(&mut self, r: &Register, leap: Option<&Leap>) {
        match r.gate {
            Gate::Open => {}
            Gate::Five => {
                // A register that runs free has a gate that does too.
                for _ in 0..if r.stride > 1 { r.stride % 31 } else { 1 } {
                    self.five = five(self.five);
                }
                if self.five & 1 == 0 {
                    return;
                }
            }
            Gate::Thirty => {
                self.beat = (self.beat + 1) % 31;
                if self.beat != 0 && self.beat != 18 {
                    return;
                }
            }
        }
        self.state = match leap {
            Some(leap) if r.stride > 1 => leap.moved(self.state),
            _ => r.moved(self.state),
        } & r.mask();
        if self.state == 0 {
            // Nothing can come of nothing: a register wired again while it ran.
            self.state = r.start();
        }
        if r.heard == Heard::Levels {
            self.dice ^= self.dice << 13;
            self.dice ^= self.dice >> 17;
            self.dice ^= self.dice << 5;
        }
    }

    /// What is heard, -1 to 1.
    #[inline]
    pub fn level(&self, r: &Register) -> f32 {
        match r.heard {
            Heard::Bit => (self.state & 1) as f32 * 2.0 - 1.0,
            Heard::Eight => {
                // The SID's eight, counted from the end the bits fall off, and
                // the same places along a register of another length.
                const SID: [u32; 8] = [2, 4, 8, 11, 13, 17, 20, 22];
                let mut byte = 0;
                for at in SID {
                    let at = if r.bits == 23 { at } else { at * r.bits / 23 };
                    byte = (byte << 1) | ((self.state >> at) & 1);
                }
                byte as f32 * (2.0 / 255.0) - 1.0
            }
            Heard::Levels => (self.dice >> 8) as f32 * (2.0 / 16_777_215.0) - 1.0,
        }
    }
}

/// From how many clocks a sample, in 32 bits, it is quicker to do many of them
/// at once. It goes by the rate alone, so that the sound does not depend on how
/// it is cut into blocks.
const DENSE: u64 = 3 << 31;

/// A plain register's wires, for many clocks at once. As long as none of the
/// bits that are added together is one that came in since, they can all be
/// added at a time.
struct Wires {
    bits: u32,
    taps: u32,
    /// How many clocks that is.
    most: u32,
    start: u32,
}

impl Wires {
    /// Whether `r` is plain: what falls off the end is what is heard, at every
    /// clock. And that bit is tapped, so that it cannot run empty.
    fn fit(r: &Register) -> bool {
        r.heard == Heard::Bit && r.gate == Gate::Open && r.stride <= 1 && r.taps & 1 == 1
    }

    fn new(r: &Register) -> Wires {
        let (bits, taps) = (r.bits.clamp(2, 24), r.taps & r.mask());
        Wires {
            bits,
            taps,
            most: bits - taps.ilog2(),
            start: r.start(),
        }
    }

    /// `n` clocks, 1 to [`most`](Self::most). The bits that were at the end, the
    /// one that was there before first.
    #[inline]
    fn run(&mut self, state: &mut u32, n: u32) -> u64 {
        let mask = (1 << self.bits) - 1;
        if *state & mask == 0 {
            // Wired again while it ran.
            *state = self.start;
        }
        let was = *state & mask;
        let (mut into, mut left) = (0, self.taps);
        while left != 0 {
            into ^= was >> left.trailing_zeros();
            left &= left - 1;
        }
        let into = u64::from(into & ((1 << n) - 1));
        let all = u64::from(was) | into << self.bits;
        *state = (all >> n) as u32 & mask;
        all
    }
}

/// The fastest a register is clocked here, in hertz: twice as fast as any
/// chip's was.
pub const FASTEST: f64 = 1_000_000.0;

/// A clocked register, its own [`Line`], and what it last left there.
#[derive(Clone)]
pub struct Noise {
    pub shift: Shift,
    pub line: Line,
    /// How far into the present clock it is, in 32 bits.
    part: u32,
    /// The level held, before the gain.
    held: f32,
    level: f32,
    sounding: bool,
    /// Samples until the line is certainly empty.
    left: usize,
    leap: Leap,
}

impl Noise {
    pub fn silent() -> Noise {
        let r = Register::default();
        Noise {
            shift: Shift::new(&r),
            line: Line::SILENT,
            part: 0,
            held: 0.0,
            level: 0.0,
            sounding: false,
            left: 0,
            leap: Leap::new(&r),
        }
    }

    /// Back to how it is when the chip is switched on.
    pub fn restart(&mut self, r: &Register) {
        self.shift = Shift::new(r);
        self.part = 0;
    }

    /// Whether there is nothing left of it to hear.
    pub fn is_clear(&self) -> bool {
        self.left == 0
    }

    /// Add the next `n` samples of it to `out`.
    pub fn take(&mut self, n: usize, out: &mut [f32]) {
        self.line.take(n, |i, y| out[i] += y);
        self.left = match self.sounding {
            true => TAPS,
            false => self.left.saturating_sub(n),
        };
    }

    /// Say how the register is wired, if that has changed.
    pub fn wire(&mut self, r: &Register) {
        if r.stride > 1 && !self.leap.is_of(r) {
            self.leap = Leap::new(r);
        }
    }

    /// Draw `n` samples, the register clocked `rate` times in each.
    pub fn run(&mut self, k: &Kernel, n: usize, rate: f64, r: &Register, gain: Gain) {
        let inc = (rate.clamp(0.0, 64.0) * 4_294_967_296.0) as u64;
        if gain.silent() {
            // A real register goes on being clocked; nobody could tell.
            self.meet(k, 0.0);
            self.level = 0.0;
            if std::mem::take(&mut self.sounding) {
                self.left = TAPS * 2;
            }
            return;
        }
        self.sounding = true;
        self.held = self.shift.level(r);
        self.meet(k, (self.held + gain.lift) * gain.at(0.0));
        self.clocks(k, n, inc, r, gain);
        self.level = (self.held + gain.lift) * gain.at(n as f32);
    }

    fn meet(&mut self, k: &Kernel, level: f32) {
        let by = level - self.level;
        if by.abs() > 1e-6 {
            self.line.jump(k, by);
        }
    }

    /// The same as [`clocks`](Self::clocks) for a register that is only a
    /// register and is clocked more often than there are samples, as the 2A03's
    /// is nine times over. Many clocks are worked out at once and their edges
    /// drawn together, in two fifths of the time.
    fn bits(&mut self, k: &Kernel, n: usize, inc: u64, r: &Register, gain: Gain) {
        let each = 1.0 / inc.max(1) as f32;
        let mut wires = Wires::new(r);
        let mut edges = Edges::default();
        for i in 0..n {
            let x = i as f32;
            self.line.level(n)[i] += (self.held + gain.lift) * gain.at(x);
            let next = u64::from(self.part) + inc;
            let clocks = (next >> 32) as u32;
            let mut done = 0;
            while done < clocks {
                let m = (clocks - done).min(wires.most);
                let run = wires.run(&mut self.shift.state, m);
                let mut left = (run ^ (run >> 1)) & ((1 << m) - 1);
                while left != 0 {
                    let at = left.trailing_zeros();
                    left &= left - 1;
                    let clock = u64::from(done + at + 1);
                    let t = ((clock << 32) - u64::from(self.part)) as f32 * each;
                    let up = (run >> (at + 1) & 1) as f32 * 4.0 - 2.0;
                    edges.add(t, up * gain.at(x + t));
                }
                done += m;
            }
            if !edges.is_empty() {
                self.held = self.shift.level(r);
                self.line.steps(k, i, &mut edges);
            }
            self.part = next as u32;
        }
    }

    fn clocks(&mut self, k: &Kernel, n: usize, inc: u64, r: &Register, gain: Gain) {
        if inc >= DENSE && Wires::fit(r) {
            return self.bits(k, n, inc, r, gain);
        }
        let each = 1.0 / inc.max(1) as f32;
        for i in 0..n {
            let x = i as f32;
            self.line.level(n)[i] += (self.held + gain.lift) * gain.at(x);
            let next = u64::from(self.part) + inc;
            for clock in 1..=next >> 32 {
                self.shift.clock(r, Some(&self.leap));
                let to = self.shift.level(r);
                if to != self.held {
                    let t = ((clock << 32) - u64::from(self.part)) as f32 * each;
                    self.line.step(k, i, t, (to - self.held) * gain.at(x + t));
                    self.held = to;
                }
            }
            self.part = next as u32;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn many_clocks_at_once_are_the_same_as_one_after_another() {
        for (bits, taps) in [
            (15, 0b11),
            (15, 0b100_0001),
            (7, 0b11),
            (17, 0b1001),
            (16, 1),
            (18, 137_219),
            (9, 0b1_0001),
            (2, 1),
            (24, 0b1000_0111),
        ] {
            let r = Register {
                bits,
                taps,
                ..Register::default()
            };
            assert!(Wires::fit(&r));
            let mut wires = Wires::new(&r);
            let mut slow = Shift::new(&r);
            let mut quick = slow.state;
            for k in 0..500u32 {
                let n = 1 + k * 7 % wires.most;
                let run = wires.run(&mut quick, n);
                assert_eq!(run as u32 & 1, slow.state & 1);
                for at in 1..=n {
                    slow.clock(&r, None);
                    assert_eq!((run >> at) as u32 & 1, slow.state & 1, "{bits} bits");
                }
                assert_eq!(quick, slow.state);
            }
        }
    }
}
