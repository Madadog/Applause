//! **The noise module**: four ways of being unpredictable, each through a
//! colour and a peak at the note.
//!
//! - *Hiss*: every sample is somewhere else.
//! - *Held*: it stays where it is for a while, as long as a turn of the note or
//!   longer or shorter, and then is somewhere else.
//! - *Crackle*: nothing, and now and then a spark.
//! - *Chaos*: the same sum over and over (`x·(1 − x)`, and that times nearly
//!   four), which is a note at one end of its knob and noise at the other.
//!
//! *Colour* is white in the middle, darker to the left and thinner to the right;
//! *Focus* lets through less and less but what is at the note, so that it can
//! be played.

use super::kernel::{self, Job};
use super::rows::{as_step, chance, round, stir, tangent, Bits, Stretch, Way};
use crate::parts::wide::{exp2, Eight, EightWhole};

pub const NAMES: [&str; 4] = ["Hiss", "Held", "Crackle", "Chaos"];

/// The row of chance; what is held, and what was held before it; how far through
/// that it is; and the filters'.
pub const KEEPS: usize = 7;

/// Its knobs are the colour, the focus and the density; what stands still is
/// which it is, and how long a sample is.
#[inline(always)]
pub fn make<E: Eight>(job: &mut Job<'_, '_>) {
    match job.osc.picks[0] as u32 {
        0 => sort::<E, 0>(job),
        1 => sort::<E, 1>(job),
        2 => sort::<E, 2>(job),
        _ => sort::<E, 3>(job),
    }
}

#[inline(always)]
fn real<E: Eight>(bits: &Bits) -> E {
    bits.get::<E>().bits()
}
#[inline(always)]
fn keep<E: Eight>(bits: &mut Bits, x: E) {
    bits.0 = x.each().map(f32::to_bits);
}

#[inline(always)]
fn sort<E: Eight, const SORT: u8>(job: &mut Job<'_, '_>) {
    let one = E::all(1.0);
    let second = job.osc.picks[1];
    let mut seed = job.g.keeps[0].get::<E>();
    let mut held = real::<E>(&job.g.keeps[1]);
    let mut was = real::<E>(&job.g.keeps[2]);
    let mut clock = job.g.keeps[3].get::<E>();
    let mut filter = Filter {
        low: real::<E>(&job.g.keeps[4]),
        s: [real::<E>(&job.g.keeps[5]), real::<E>(&job.g.keeps[6])],
    };
    for t in job.r.from..job.r.to {
        seed = stir::<E>(seed);
        let white = chance::<E>(seed);
        let step = job.g.step.at::<E>(t);
        let density = job.shared.x[2].at::<E>(t).within(0.0, 1.0);
        let x = match SORT {
            0 => white,
            1 | 3 => {
                let octaves = match SORT {
                    1 => density * E::all(8.0) - E::all(4.0),
                    _ => E::all(1.0),
                };
                let before = round::<E>(clock);
                clock = clock + as_step::<E>(step * exp2(octaves));
                let now = round::<E>(clock);
                let next = match SORT {
                    1 => white,
                    _ => {
                        let by = E::all(3.4) + density * E::all(0.595);
                        (by * held * (one - held)).within(0.01, 0.99)
                    }
                };
                // Come round again: on to the next.
                was = held.or(was, now, before);
                held = next.or(held, now, before);
                match SORT {
                    1 => held,
                    _ => (was + (held - was) * now - E::all(0.6)) * E::all(2.4),
                }
            }
            _ => {
                // So many a second, each a thousandth of one long.
                let often = E::all(2.0 * second) * exp2(density * E::all(11.0));
                let spark = one.where_less(round::<E>(stir::<E>(seed.up(7))), often);
                held = (held * E::all(1.0 - 1_500.0 * second)).most(spark);
                let level = (E::all(300.0 * second) / often).least(one);
                white * held * (one + level * E::all(2.5))
            }
        };
        let colour = job.x::<E>(0, t).within(0.0, 1.0);
        let focus = job.x::<E>(1, t).within(0.0, 1.0);
        let y = filter.colour(x, colour, second);
        job.out[t + 2].set(filter.focus(y, focus, step));
    }
    job.g.keeps[0].set::<E>(seed);
    keep(&mut job.g.keeps[1], held);
    keep(&mut job.g.keeps[2], was);
    job.g.keeps[3].set::<E>(clock);
    filter.settle();
    keep(&mut job.g.keeps[4], filter.low);
    keep(&mut job.g.keeps[5], filter.s[0]);
    keep(&mut job.g.keeps[6], filter.s[1]);
}

/// The colour, and the peak at the note.
#[derive(Clone, Copy)]
struct Filter<E> {
    low: E,
    s: [E; 2],
}

impl<E: Eight> Filter<E> {
    /// Darker or thinner. `second` is how much of one a sample is.
    #[inline(always)]
    fn colour(&mut self, x: E, colour: E, second: f32) -> E {
        let (one, half) = (E::all(1.0), E::all(0.5));
        // How far from the middle, 0 to 1, and where that puts the corner:
        // from the top of what can be heard down, or from the bottom up.
        let dark = ((half - colour) * E::all(2.0)).most(E::all(0.0));
        let thin = ((colour - half) * E::all(2.0)).most(E::all(0.0));
        let hz = E::all(20_000.0) * exp2(dark * E::all(-8.0));
        let hz = (E::all(30.0) * exp2(thin * E::all(8.5))).or(hz, half, colour);
        let g = tangent((hz * E::all(second)).least(E::all(0.45)));
        let g = g / (one + g);
        let v = (x - self.low) * g;
        let low = v + self.low;
        self.low = low + v;
        let y = (x - low).or(low, half, colour);
        // As loud as it was, up to a point.
        let by = (one / g).sqrt().least(E::all(6.0));
        y * one.or(by, half, colour)
    }

    /// Less and less but what is at the note.
    #[inline(always)]
    fn focus(&mut self, y: E, focus: E, step: E) -> E {
        let one = E::all(1.0);
        let k = exp2(focus * E::all(-8.0));
        let g = tangent(step.least(E::all(0.45)));
        let a1 = one / (one + g * (g + k));
        let v1 = (self.s[0] + g * (y - self.s[1])) * a1;
        let v2 = self.s[1] + g * v1;
        self.s = [v1 + v1 - self.s[0], v2 + v2 - self.s[1]];
        // A narrow peak lets little through: that is made up for.
        let up = (one / (k * g.least(one) + E::all(1e-3))).sqrt();
        let peak = v1 * k * up * E::all(0.5);
        y + (peak - y) * (focus * E::all(4.0)).least(one)
    }

    /// Let go of what is too little to hear.
    #[inline(always)]
    fn settle(&mut self) {
        let (none, least) = (E::all(0.0), E::all(1e-15));
        self.low = none.or(self.low, self.low.abs(), least);
        self.s[0] = none.or(self.s[0], self.s[0].abs(), least);
        self.s[1] = none.or(self.s[1], self.s[1].abs(), least);
    }
}

/// The noise that is there beside the oscillators: hiss with a colour, `x`,
/// from −1 to 1.
#[inline(always)]
pub fn under<E: Eight>(
    second: f32,
    x: &Way,
    keeps: &mut [Bits],
    r: Stretch,
    out: &mut kernel::Made,
) {
    let mut seed = keeps[0].get::<E>();
    let mut filter = Filter {
        low: real::<E>(&keeps[1]),
        s: [E::all(0.0); 2],
    };
    for t in r.from..r.to {
        seed = stir::<E>(seed);
        let colour = (x.at::<E>(t) * E::all(0.5) + E::all(0.5)).within(0.0, 1.0);
        out[t + 2].set(filter.colour(chance::<E>(seed), colour, second));
    }
    filter.settle();
    keeps[0].set::<E>(seed);
    keep(&mut keeps[1], filter.low);
}
