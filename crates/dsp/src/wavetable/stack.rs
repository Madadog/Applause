//! **The FM module**: three sines in an oscillator. The last is heard, and the
//! other two push its phase, or one another's; the second pushes itself as
//! well. That is most of what people want of FM without going to the
//! synthesiser that is made for it: electric pianos, bells, growls.
//!
//! # What keeps it clean
//!
//! A sine that is pushed hard goes, for a moment, faster than there are samples
//! to show it, and what it does then comes back as tones that are in no chord
//! with the note. So the one that is heard, and the one that is pushed on the
//! way to it, are not read at each sample: they are [`over`] the time since the
//! one before. Where they go slowly that is as good as the same, and the faster
//! they go the less is left of them.

use super::kernel::Job;
use super::rows::{as_phase, as_step, halves, index, there};
use crate::parts::wide::{left_of_sine, sine, Eight, EightWhole};

/// Two phases, the last two samples of the one that is fed back, and of the
/// sample before: how far round the oscillator was, and how far each of the
/// other two sines was pushed.
pub const KEEPS: usize = 7;

/// Its knobs are the two depths and the feedback; what stands still is the
/// ratios of the two and how they are wired.
#[inline(always)]
pub fn make<E: Eight>(job: &mut Job<'_, '_>) {
    match job.osc.picks[2] as u32 {
        0 => wired::<E, true, false>(job),
        1 => wired::<E, false, true>(job),
        _ => wired::<E, true, true>(job),
    }
}

/// `ROW` is whether the second pushes the first, and `BESIDE` whether it pushes
/// the one that is heard.
#[inline(always)]
fn wired<E: Eight, const ROW: bool, const BESIDE: bool>(job: &mut Job<'_, '_>) {
    let ratio = [job.osc.picks[0], job.osc.picks[1]].map(E::all);
    let mut one = job.g.keeps[0].get::<E>();
    let mut two = job.g.keeps[1].get::<E>();
    let mut last = [
        job.g.keeps[2].get::<E>().bits(),
        job.g.keeps[3].get::<E>().bits(),
    ];
    let mut before = job.g.keeps[4].get::<E>();
    let mut pushed = [job.g.keeps[5].get::<E>().bits(), job.g.keeps[6].get::<E>().bits()];
    for t in job.r.from..job.r.to {
        let step = job.g.step.at::<E>(t);
        let (by1, by2) = (step * ratio[0], step * ratio[1]);
        one = one + as_step::<E>(by1);
        two = two + as_step::<E>(by2);
        let [d1, d2, back] = [
            job.x::<E>(0, t),
            job.x::<E>(1, t),
            job.shared.x[2].at::<E>(t),
        ];
        let back = (last[0] + last[1]) * E::all(0.25) * back * back.abs();
        let y2 = sine(halves::<E>(two + as_phase::<E>(back))) * there(by2);
        last = [y2, last[0]];
        let by_two = y2 * index(d2);
        let y1 = match ROW {
            true => {
                let more = by_two - pushed[1];
                pushed[1] = by_two;
                over::<E>(one + as_phase::<E>(by_two), more, by1)
            }
            false => sine(halves::<E>(one)),
        };
        let push = y1 * there(by1) * index(d1);
        let push = if BESIDE { push + by_two } else { push };
        let now = job.phases[t].get::<E>();
        // What pushes the oscillator from outside is in its phase already.
        let more = halves::<E>(now - before) * E::all(0.5) - step + (push - pushed[0]);
        (before, pushed[0]) = (now, push);
        job.out[t + 2].set(over::<E>(now + as_phase::<E>(push), more, step));
    }
    job.g.keeps[0].set::<E>(one);
    job.g.keeps[1].set::<E>(two);
    job.g.keeps[2].0 = last[0].each().map(f32::to_bits);
    job.g.keeps[3].0 = last[1].each().map(f32::to_bits);
    job.g.keeps[4].set::<E>(before);
    job.g.keeps[5].0 = pushed[0].each().map(f32::to_bits);
    job.g.keeps[6].0 = pushed[1].each().map(f32::to_bits);
}

/// What a sine comes to on the average over the last sample, in which it has been
/// pushed `more` turns further than it was, besides the `step` that it goes by
/// itself. By itself it is on time; how far it is pushed is half a sample old.
#[inline(always)]
fn over<E: Eight>(now: E::Whole, more: E, step: E) -> E {
    let middle = now - as_phase::<E>(more * E::all(0.5));
    sine(halves::<E>(middle)) * left_of_sine(step + more)
}
