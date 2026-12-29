//! **A wave that has nothing to do with the others**: a table or an analog wave that
//! is not warped, that nothing pushes at the speed of sound and that pushes nobody.
//! Most are.
//!
//! What pushes or is pushed has to lie sample by sample, eight strands abreast, for
//! the others to find. This one is only heard. So it is worked out strand after
//! strand, eight *samples* of one abreast, and goes straight to where the copies of
//! its note are added up. A strand reads one or two frames all through a tick, so
//! that where they are is looked up once and not for every sample; nothing has to be
//! turned from samples into strands and back; and a group that is not full costs only
//! what is in it.
//!
//! It comes to the same, to the bit: a phase is a whole number, and where it is after
//! `t` samples can be said without going there. `notes/strands.md` has what it is worth.

use super::kernel::{Group, Osc, Shared, Stage, TOGETHER};
use super::quick::NOBODY;
use super::rows::{as_phase, Bits, Line, Row, Slope, GROUP, LONGEST};
use super::table;
use crate::parts::wide::{Eight, EightWhole};

/// Whether oscillator `o` is one, as far as that can be told for a whole tick.
pub fn is(s: &Stage<'_>, o: usize, used: u16) -> bool {
    let brings = |by: u8| by != NOBODY && usize::from(by) == o;
    used == 0
        && s.start % 8 == 0
        && table::plain(&s.common.osc[o])
        && (0..super::params::OSCS).all(|to| {
            let mut wires = s.common.wires.to(to).iter();
            !wires.any(|w| brings(w.from) || brings(w.and))
        })
}

/// How loud each copy of a note is, left and right, at both ends of a tick.
pub type Loud = [[[f32; super::params::COPIES]; 2]; 2];

/// The number of each sample of a tick, from one, as a line counts them.
const NUMBERS: [Row; LONGEST / 8] = {
    let mut all = [Row::NONE; LONGEST / 8];
    let mut t = 0;
    while t < LONGEST {
        all[t / 8].0[t % 8] = (t + 1) as f32;
        t += 1;
    }
    all
};

/// The strands of a group over the samples from `start` to `n`, added to `mixed`;
/// `count` is how many of them there are. Whether that was possible: it is not for a
/// wave that is going through its frames, and then nothing has been done.
#[inline(always)]
pub fn run<E: Eight>(
    osc: &Osc,
    group: &mut Group<'_>,
    shared: &Shared,
    count: usize,
    (start, n): (usize, usize),
    loud: &[&Loud; TOGETHER],
    sides: usize,
    mixed: &mut [[Line; 2]; TOGETHER],
) -> bool {
    let Some(held) = group.ready.held::<E>(osc, shared) else {
        return false;
    };
    let (first, last) = (start / 8, n / 8);
    for l in 0..count {
        let (note, copy) = (group.note[l], group.copy[l]);
        let frame = held.frames.one(l);
        let along = held.along.as_ref().map_or((0.0, 0.0), |way| way.one(l));
        let along = (E::all(along.0), E::all(along.1));
        let mut slopes = [Slope::<E>::new(0.0, 0.0, start, n); 2];
        for (side, slope) in slopes.iter_mut().enumerate().take(sides) {
            let (from, to) = (loud[note][0][side][copy], loud[note][1][side][copy]);
            *slope = Slope::new(from, to, start, n);
        }
        let (mut phase, mut step, more) = eights(group.phase.0[l], group.inc.0[l], group.more.0[l]);
        for k in first..last {
            let at = phase.get::<E>();
            let now = NUMBERS[k % 8].get::<E>();
            let mut y = match held.along.is_some() {
                true => frame.between::<E>(along.0 + along.1 * now, at),
                false => frame.first::<E>(at),
            };
            if let Some((saw, much, ahead)) = &held.less {
                let (a, by) = ahead.one(l);
                let ahead = (E::all(a) + E::all(by) * now).within(0.02, 0.98);
                let less = saw.one(l).first::<E>(at + as_phase::<E>(ahead));
                y = y - E::all(much.0[l]) * less;
            }
            phase.set::<E>(at + step.get::<E>());
            step.set::<E>(step.get::<E>() + E::Whole::all(more));
            for (slope, line) in slopes.iter().zip(&mut mixed[note]).take(sides) {
                let y = y * slope.at(k);
                line.set(k, if copy == 0 { y } else { line.get::<E>(k) + y });
            }
        }
    }
    let gone = (n - start) as u32;
    for l in 0..GROUP {
        let (inc, more) = (group.inc.0[l], group.more.0[l]);
        let far = inc.wrapping_mul(gone);
        let faster = more.wrapping_mul(gone * (gone - 1) / 2);
        group.phase.0[l] = group.phase.0[l].wrapping_add(far).wrapping_add(faster);
    }
    group.was = group.phase;
    group.known = Row::ONES;
    true
}

/// The next eight phases of a strand that is at `phase` and goes on by `inc`, and by
/// `more` more each time; how much further on the eight after those are, and how much
/// that grows with every eight.
#[inline(always)]
fn eights(phase: u32, inc: u32, more: u32) -> (Bits, Bits, u32) {
    let (mut at, mut on) = (Bits::default(), Bits::default());
    let (mut now, mut by) = (phase, inc);
    for t in 0..8u32 {
        now = now.wrapping_add(by);
        by = by.wrapping_add(more);
        at.0[t as usize] = now;
        let faster = more.wrapping_mul(8 * t + 36);
        on.0[t as usize] = inc.wrapping_mul(8).wrapping_add(faster);
    }
    (at, on, more.wrapping_mul(64))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eight_phases_at_once_are_those_that_come_one_by_one() {
        for (phase, inc, more) in [(7, 90_000_000, 1_234), (u32::MAX - 5, 3, u32::MAX - 700)] {
            let (mut at, mut on, faster) = eights(phase, inc, more);
            let (mut now, mut by) = (phase, inc);
            for t in 0..64 {
                now = u32::wrapping_add(now, by);
                by = u32::wrapping_add(by, more);
                assert_eq!(at.0[t % 8], now, "sample {t}");
                if t % 8 == 7 {
                    for l in 0..8 {
                        at.0[l] = at.0[l].wrapping_add(on.0[l]);
                        on.0[l] = on.0[l].wrapping_add(faster);
                    }
                }
            }
        }
    }
}
