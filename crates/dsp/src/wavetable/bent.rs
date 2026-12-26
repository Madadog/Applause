//! **Phase bending**: a cosine that is gone round at an uneven speed. Slow over
//! one half and quick over the other it leans into a saw; quick between its ends
//! and at rest at them it is a square. The bend is a knob, so a note can open and
//! close as it does under a filter, with nothing filtered.
//!
//! On top of that comes a peak: a sine of a whole number of times and a part that
//! is begun again with every turn and dies away in it, as loud as the knob says
//! and higher the further it is turned.
//!
//! Every other turn may be another wave than the first, which puts something an
//! octave down underneath. The phase is therefore counted over two turns.
//!
//! No bend is quicker than three samples: past that there would be nothing left
//! of it but what folds back.

use super::kernel::Job;
use super::rows::{as_phase, halves, round};
use crate::parts::wide::{exp2, sine, Eight, EightWhole};

pub const NAMES: [&str; 5] = ["Saw", "Square", "Pulse", "Two humps", "Edge"];
pub const OTHERS: [&str; 6] = ["The same", "Saw", "Square", "Pulse", "Two humps", "Edge"];

/// Its knobs are the bend and the peak; what stands still is the two waves.
#[inline(always)]
pub fn make<E: Eight>(job: &mut Job<'_, '_>) {
    let [first, second, ..] = job.osc.picks.map(|p| p as usize);
    match second {
        0 => all::<E, false>(job, first, first),
        n => all::<E, true>(job, first, n - 1),
    }
}

#[inline(always)]
fn all<E: Eight, const TWO: bool>(job: &mut Job<'_, '_>, first: usize, second: usize) {
    let one = E::all(1.0);
    for t in job.r.from..job.r.to {
        let both = job.phases[t].get::<E>();
        let x = round::<E>(both.up(1));
        let step = job.g.step.at::<E>(t);
        let bend = job.x::<E>(0, t).within(0.0, 1.0);
        let least = (step + step + step).within(0.02, 0.45);
        let mut y = wave::<E>(first, x, bend, least);
        if TWO {
            // Which of the two turns it is in.
            let turn = round::<E>(both);
            y = y.or(wave::<E>(second, x, bend, least), turn, E::all(0.5));
        }
        let peak = job.x::<E>(1, t).within(0.0, 1.0);
        let loud = (peak * E::all(4.0)).least(one);
        // Up to the sixteenth, or as far as there is room.
        let times = exp2(peak * E::all(4.0)).least(E::all(0.4) / step.most(E::all(1e-6)));
        let ring = whirl(x * times) * (one - x);
        let y = (y + ring * loud) * (one - loud * E::all(0.4));
        job.out[t + 2].set(y);
    }
}

/// The sine of some turns from nothing up.
#[inline(always)]
fn whirl<E: Eight>(x: E) -> E {
    let x = x.part();
    sine((x + x) - E::all(1.0)) * E::all(-1.0)
}

/// The cosine of `x` turns, 0 to 1.
#[inline(always)]
fn cosine<E: Eight>(x: E) -> E {
    sine(halves::<E>(as_phase::<E>(x + E::all(0.25))))
}

/// One turn, `x` from 0 to 1, bent by `bend`, with nothing in it shorter than
/// `least`.
#[inline(always)]
fn wave<E: Eight>(which: usize, x: E, bend: E, least: E) -> E {
    let (half, one) = (E::all(0.5), E::all(1.0));
    // How much is left of a stretch at this bend.
    let left = one - bend * E::all(0.98);
    match which {
        0 => {
            let knee = (half * left).most(least);
            let first = half * x / knee;
            let second = half + half * (x - knee) / (one - knee);
            cosine(first.or(second, x, knee))
        }
        1 => {
            let long = (half * left).most(least);
            let first = half * (x / long).least(one);
            let second = half + half * ((x - half) / long).least(one);
            cosine(first.or(second, x, half))
        }
        2 => {
            let long = left.most(least + least);
            // It rests at the top; what that comes to on average is taken off.
            cosine((x / long).least(one)) - (one - long)
        }
        3 => {
            let knee = (half * left).most(least + least);
            let first = x / knee;
            let second = (x - knee) / (one - knee);
            cosine(first.or(second, x, knee))
        }
        _ => {
            let long = (half * left).most(least);
            let second = half + half * ((x - half) / long).least(one);
            cosine(x.or(second, x, half)) - (half - long)
        }
    }
}

/// What it looks like: one turn at `x`, bent and with a peak.
pub fn drawn(which: usize, x: f32, bend: f32, peak: f32) -> f32 {
    use crate::parts::wide::Loops;
    let [at, bend, least, peak_] =
        [x, bend.clamp(0.0, 1.0), 0.02, peak.clamp(0.0, 1.0)].map(Loops::all);
    let y = wave(which.min(NAMES.len() - 1), at, bend, least).each()[0];
    let loud = (4.0 * peak).clamp(0.0, 1.0);
    let ring = whirl(at * exp2(peak_ * Loops::all(4.0))).each()[0] * (1.0 - x);
    (y + ring * loud) * (1.0 - 0.4 * loud)
}
