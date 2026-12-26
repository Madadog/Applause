//! **The FM module**: three sines in an oscillator. The last is heard, and the
//! other two push its phase, or one another's; the second pushes itself as
//! well. That is most of what people want of FM without going to the
//! synthesiser that is made for it: electric pianos, bells, growls.

use super::kernel::Job;
use super::rows::{as_phase, as_step, halves, index, there};
use crate::parts::wide::{sine, Eight, EightWhole};

/// Two phases, and the last two samples of the one that is fed back.
pub const KEEPS: usize = 4;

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
            true => sine(halves::<E>(one + as_phase::<E>(by_two))),
            false => sine(halves::<E>(one)),
        };
        let push = y1 * there(by1) * index(d1);
        let push = if BESIDE { push + by_two } else { push };
        let y = sine(halves::<E>(job.phases[t].get::<E>() + as_phase::<E>(push)));
        job.out[t + 2].set(y);
    }
    job.g.keeps[0].set::<E>(one);
    job.g.keeps[1].set::<E>(two);
    job.g.keeps[2].0 = last[0].each().map(f32::to_bits);
    job.g.keeps[3].0 = last[1].each().map(f32::to_bits);
}
