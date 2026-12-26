//! **The additive module**: up to sixty-four sines, each worked out as it is.
//!
//! What a table cannot do is why it is here: how far the harmonics are apart
//! can be moved while it sounds (*Stretch*), so that they stop being harmonics.
//! Together they are a bell or a gong; twice as far apart, only the odd ones are
//! left. And how many there are, how they fall, whether the odd or the even ones
//! are there and where a hump is among them are each a knob that can move, with
//! nothing between two settings that was not meant to be there.
//!
//! The partials are evenly spaced, so each is the one before it turned by the
//! same angle, and none needs a sine worked out for it. Four go up side by side,
//! four apart. That is eight operations for each partial of eight strands.

use std::sync::LazyLock;

use super::kernel::{pushed, Group, Job, Shared};
use super::rows::{as_phase, as_step, halves, Row, Way};
use crate::parts::wide::{exp2, sine, Eight, EightWhole};

/// The most partials.
pub const MOST: usize = 64;
/// The phase that each partial is ahead of the one before it.
pub const KEEPS: usize = 1;

/// How loud each partial is over a tick, for each of a group, and how many of
/// them there are any of.
#[derive(Clone, Copy)]
pub struct Levels {
    each: [Way; MOST],
    count: usize,
}

/// The partials' numbers, in octaves over the first.
fn octaves() -> &'static [f32; MOST] {
    static OCTAVES: LazyLock<[f32; MOST]> =
        LazyLock::new(|| std::array::from_fn(|k| ((k + 1) as f32).log2()));
    &OCTAVES
}

/// The knobs, at one end of a tick.
#[derive(Clone, Copy)]
struct Knobs<E> {
    peak: E,
    tilt: E,
    odd: E,
    apart: E,
    height: E,
    count: E,
    step: E,
}

/// Work out how loud they are at both ends of a tick.
#[inline(always)]
pub fn ready<E: Eight>(
    group: &Group<'_>,
    shared: &Shared,
    levels: &mut Levels,
    start: usize,
    n: usize,
) {
    let fan = group.off.get::<E>() * shared.fan.get();
    let x = &shared.x;
    let mut ends = [[Row::NONE; MOST]; 2];
    let mut count = 0;
    for (when, to) in [start, n].into_iter().zip(&mut ends) {
        let all: [Row; 6] = std::array::from_fn(|k| x[k].before(when));
        let step = group.step.before(when);
        let knobs = Knobs {
            peak: (all[0].get::<E>() + fan).within(0.0, 1.0),
            tilt: all[1].get::<E>().within(0.0, 1.0),
            odd: all[2].get::<E>().within(-1.0, 1.0),
            apart: (all[3].get::<E>() + E::all(1.0)).within(0.0, 2.0),
            height: all[4].get::<E>().within(0.0, 1.0),
            count: all[5].get::<E>().within(1.0, MOST as f32),
            step: step.get::<E>(),
        };
        count = count.max(at::<E>(&knobs, to));
    }
    for k in 0..count {
        levels.each[k] = Way::new(ends[0][k].get::<E>(), ends[1][k].get::<E>(), start, n);
    }
    levels.count = count;
}

/// How loud each is with the knobs like this, and one past the last there is.
#[inline(always)]
fn at<E: Eight>(x: &Knobs<E>, to: &mut [Row; MOST]) -> usize {
    let (one, none) = (E::all(1.0), E::all(0.0));
    let falls = x.tilt * E::all(2.6) - E::all(2.4);
    let (odd, even) = ((one + x.odd).least(one), (one - x.odd).least(one));
    let centre = x.peak * E::all(5.5);
    let flat = one - x.height * E::all(0.6);
    let hump = x.height * E::all(1.5);
    let last = x.count + one;
    let mut power = none;
    let most = (x.count.top() + 1.0) as usize;
    for (k, to) in to.iter_mut().enumerate().take(most.min(MOST)) {
        let octave = E::all(octaves()[k]);
        let d = (octave - centre) * E::all(2.0);
        let y = exp2(octave * falls) * flat + hump * exp2(none - d * d);
        // The first of all is there however few of the odd ones are.
        let y = match k {
            0 => y,
            k if k % 2 == 0 => y * odd,
            _ => y * even,
        };
        let number = E::all((k + 1) as i32 as f32);
        let y = y * (last - number).within(0.0, 1.0);
        let turns = x.step * (one + E::all(k as i32 as f32) * x.apart);
        let y = y * super::rows::there(turns);
        power = power + y * y;
        to.set(y);
    }
    // As loud together, whatever they are.
    let by = one / (power + E::all(1e-4)).sqrt();
    let mut count = 1;
    for (k, to) in to.iter_mut().enumerate().take(most.min(MOST)) {
        let y = to.get::<E>() * by;
        if none.any_less(y) {
            count = k + 1;
        }
        to.set(y);
    }
    count
}

/// Its knobs are where the hump is, how they fall, odd or even, how far apart
/// they are, how high the hump is, and how many there are.
#[inline(always)]
pub fn make<E: Eight>(job: &mut Job<'_, '_>) {
    let levels = job.levels;
    let mut apart = job.g.keeps[0].get::<E>();
    let fours = levels.count.div_ceil(4);
    for t in job.r.from..job.r.to {
        let times = (job.shared.x[3].at::<E>(t) + E::all(1.0)).within(0.0, 2.0);
        // What pushes the note pushes each partial as far as it is from it.
        apart = apart + as_step::<E>(job.g.step.at::<E>(t) * times);
        if job.used & pushed::FASTER != 0 {
            let by = job.push.faster[t].get::<E>().within(-25.0, 25.0);
            apart = apart + as_phase::<E>(by * times);
        }
        let mut now = apart;
        if job.used & pushed::TURNS != 0 {
            let by = job.push.turns[t].get::<E>().within(-25.0, 25.0);
            now = now + as_phase::<E>(by * times);
        }
        let quarter = E::Whole::all(1 << 30);
        let first = job.phases[t].get::<E>();
        let mut s = [E::all(0.0); 4];
        let mut c = [E::all(0.0); 4];
        let mut phase = first;
        for k in 0..4 {
            s[k] = sine(halves::<E>(phase));
            c[k] = sine(halves::<E>(phase + quarter));
            phase = phase + now;
        }
        let by = now.up(2);
        let (cos, sin) = (
            sine(halves::<E>(by + quarter)),
            sine(halves::<E>(by)),
        );
        let mut sum = [E::all(0.0); 4];
        let at = E::all((t + 1) as i32 as f32);
        for four in levels.each[..4 * fours].as_chunks::<4>().0 {
            for k in 0..4 {
                sum[k] = sum[k] + s[k] * four[k].by_now(at);
                let next = c[k] * cos - s[k] * sin;
                s[k] = s[k] * cos + c[k] * sin;
                c[k] = next;
            }
        }
        job.out[t + 2].set((sum[0] + sum[1]) + (sum[2] + sum[3]));
    }
    job.g.keeps[0].set::<E>(apart);
}

/// How loud each partial is, for whoever draws it, the knobs being at `x`.
pub fn drawn(x: &[f32; 6]) -> Vec<f32> {
    use crate::parts::wide::Loops;
    let [peak, tilt, odd, apart, height, count] = *x;
    let one = |x: f32, low: f32, high: f32| Loops::all(x.clamp(low, high));
    let knobs = Knobs {
        peak: one(peak, 0.0, 1.0),
        tilt: one(tilt, 0.0, 1.0),
        odd: one(odd, -1.0, 1.0),
        apart: one(apart + 1.0, 0.0, 2.0),
        height: one(height, 0.0, 1.0),
        count: one(count, 1.0, MOST as f32),
        step: Loops::all(0.0),
    };
    let mut to = [Row::NONE; MOST];
    let count = at(&knobs, &mut to);
    to[..count].iter().map(|row| row.0[0]).collect()
}
