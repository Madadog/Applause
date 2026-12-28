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
//! # What keeps it clean
//!
//! Such a wave is stretches of a cosine, each gone round evenly, and they meet
//! where the cosine is at its top or its bottom ([`Form`]). In a stretch there is
//! one sine and nothing to fold back; at a join it bends more sharply on one side
//! than on the other, and what a perfect filter would make of that is added for
//! the four samples about it ([`super::joins`]). That costs about as much as the
//! wave does, and it is as clean at the song's own rate as the bare wave is at
//! four times that.
//!
//! No half turn is quicker than a sample and a half ([`LEAST`]): past that there
//! would be nothing left of it but what folds back.

use super::joins::{begins, jump_and_corner, tops, REACH};
use super::kernel::{pushed, Job};
use super::rows::{round, Way, WHOLE};
use crate::parts::wide::{exp2, sine, Eight, EightWhole};

pub const NAMES: [&str; 5] = ["Saw", "Square", "Pulse", "Two humps", "Edge"];
pub const OTHERS: [&str; 6] = ["The same", "Saw", "Square", "Pulse", "Two humps", "Edge"];

const SAW: usize = 0;
const SQUARE: usize = 1;
const PULSE: usize = 2;
const HUMPS: usize = 3;

/// Where the knees of the two waves were at the sample before, and the phase.
/// All are nothing as long as nothing pushes it, and a knee never is otherwise.
pub const KEEPS: usize = 3;

/// The fewest samples there are in half a turn of the cosine, and the least part
/// of a turn of the wave.
const LEAST: f32 = 1.5;
const SHARPEST: f32 = 0.02;
/// How much of a stretch is left when it is bent all the way, less one.
const BENT: f32 = 0.98;
/// Turns a sample below which nothing gets slower.
const SLOWEST: f32 = 1e-6;
/// Turns a sample above which there is no room for a peak.
const ROOM: f32 = 0.4;
/// The quickest a cosine goes at a join, in radians a sample and squared, as
/// far as what is added there is concerned: it is made for no more.
const QUICKEST: f32 = 4.4;

/// Its knobs are the bend and the peak; what stands still is the two waves.
#[inline(always)]
pub fn make<E: Eight>(job: &mut Job<'_, '_>) {
    let [first, second, ..] = job.osc.picks.map(|p| p as usize);
    match (second, first) {
        (0, 0) => all::<E, false>(job, 0, 0),
        (0, 1) => all::<E, false>(job, 1, 1),
        (0, 2) => all::<E, false>(job, 2, 2),
        (0, 3) => all::<E, false>(job, 3, 3),
        (0, _) => all::<E, false>(job, 4, 4),
        (n, _) => all::<E, true>(job, first, n - 1),
    }
}

/// `TWO` is whether every other turn is another wave.
#[inline(always)]
fn all<E: Eight, const TWO: bool>(job: &mut Job<'_, '_>, first: usize, second: usize) {
    let (zero, half, one, two) = (E::all(0.0), E::all(0.5), E::all(1.0), E::all(2.0));
    let r = job.r;
    // Whether anything moves it as quickly as sound goes: then the joins come
    // sooner or later than its pitch says.
    let quick = job.used & (pushed::TURNS | pushed::FASTER | pushed::SHAPE) != 0;
    let moves = |way: &Way| zero.any_less(way.by::<E>().abs());
    let reshaped = quick || moves(&job.g.step) || moves(&job.shared.x[0]);
    let peaked = job.used & pushed::SECOND != 0 || job.shared.x[1].reach(r.from, r.to).1 > 0.0;
    let rung = job.used & pushed::SECOND != 0 || moves(&job.g.step) || moves(&job.shared.x[1]);

    let fastest = job.g.fastest.get::<E>().most(E::all(SLOWEST));
    let step = |job: &Job<'_, '_>, t: usize| job.g.step.at::<E>(t).most(E::all(SLOWEST));
    let forms = |job: &Job<'_, '_>, t: usize, step: E| {
        let bend = job.x::<E>(0, t).within(0.0, 1.0);
        let most = if quick { fastest } else { step };
        let a = Form::new(first, bend, step, most);
        let b = if TWO { Form::new(second, bend, step, most) } else { a };
        (a, b)
    };
    let ring = |job: &Job<'_, '_>, t: usize, step: E| {
        let peak = job.x::<E>(1, t).within(0.0, 1.0);
        let most = if quick { fastest } else { step };
        // Up to the sixteenth, or as far as there is room.
        let times = exp2(peak * E::all(4.0)).least(E::all(ROOM) / most);
        ((peak * E::all(4.0)).least(one), times)
    };

    let mut by = step(job, r.from);
    let (mut a, mut b) = forms(job, r.from, by);
    let (mut loud, mut times) = if peaked { ring(job, r.from, by) } else { (zero, one) };
    let mut was = [job.g.keeps[0], job.g.keeps[1]].map(|k| k.get::<E>().bits());
    let mut before = job.g.keeps[2].get::<E>();
    for t in r.from..r.to {
        let both = job.phases[t].get::<E>();
        let x = round::<E>(both.up(1));
        if reshaped {
            by = step(job, t);
            if quick {
                // A phase goes round once in two turns.
                let gone = (both - before).real().abs() * E::all(2.0 / WHOLE);
                by = gone.within(SLOWEST, 0.5).or(by, zero, was[0]);
                before = both;
            }
            (a, b) = forms(job, t, by);
            if quick {
                for (form, was) in [&mut a, &mut b].into_iter().zip(&mut was) {
                    let knee = form.knee;
                    form.moved(by, knee - was.or(knee, zero, *was));
                    *was = knee;
                }
            }
        }
        // How far it is from where a turn begins, on this side or that.
        let from = x.or(x - one, x, half);
        let near = from.abs().least(a.away(x));
        let near = if TWO { near.least(b.away(x)) } else { near };
        let near = near.any_less(E::all(REACH) * a.reach.most(b.reach));

        let mut y = a.bare(x);
        if TWO {
            // Which of the two turns it is in, and how much of both is gone.
            let turn = round::<E>(both);
            let gone = turn + turn;
            y = y.or(b.bare(x), turn, half);
            if near {
                // From the second to the first at one end, and back at the other.
                let there = a.begins(from, &b).or(b.begins(from, &a), gone, half);
                let there = there.or(a.begins(from, &b), gone, one + half);
                y = y + a.inside(gone, two) + b.inside(gone - one, two) + there;
            }
        } else if near {
            y = y + match first {
                SQUARE => a.halves(x),
                _ => a.inside(x, one) + a.begins(from, &a),
            };
        }
        if peaked {
            if rung {
                (loud, times) = ring(job, t, by);
            }
            let mut ring = whirl(x * times) * (one - x);
            if near {
                ring = ring + begun(from, times, by, a.per);
            }
            y = (y + ring * loud) * (one - loud * E::all(0.4));
        }
        job.out[t + 2].set(y);
    }
    let [a, b] = if quick { was } else { [zero; 2] };
    job.g.keeps[0].0 = a.each().map(f32::to_bits);
    job.g.keeps[1].0 = b.each().map(f32::to_bits);
    job.g.keeps[2].set::<E>(before);
}

/// What there is to add to a peak about where it begins, `from` turns away: it
/// is a sine that has died away, and sets off again.
#[inline(always)]
fn begun<E: Eight>(from: E, times: E, step: E, per: E) -> E {
    let one = E::all(1.0);
    let w = E::all(std::f32::consts::TAU) * times * step;
    // Where it was when it was cut off, which it still went towards nothing from.
    let (end, level) = (whirl(times), whirl(times + E::all(0.25)));
    let d = from.abs() * per;
    let bends = (w + w) * step * (one - level) * tops(d, E::all(0.0));
    (w + step * end) * begins(d, w) - side(bends, from)
}

/// `x` before a join and the other way up after it.
#[inline(always)]
fn side<E: Eight>(x: E, from: E) -> E {
    x.or(E::all(0.0) - x, from, E::all(0.0))
}

/// The sine of some turns from nothing up.
#[inline(always)]
fn whirl<E: Eight>(x: E) -> E {
    let x = x.part();
    sine((x + x) - E::all(1.0)) * E::all(-1.0)
}

/// A wave at one bend: its first stretch goes to the knee, and what is after that
/// depends on the wave.
#[derive(Clone, Copy)]
struct Form<E> {
    which: usize,
    /// How long the first stretch is, in turns, and one over that, and one over
    /// what is left of the turn, where that is a stretch.
    knee: E,
    first: E,
    second: E,
    /// How quickly the cosine is gone round in them, in radians a sample,
    /// squared.
    p: E,
    q: E,
    /// Samples to a turn.
    per: E,
    /// The same three as seen from the knee, which may be going too.
    p_there: E,
    q_there: E,
    per_there: E,
    /// How much of a turn goes by at most in a sample.
    reach: E,
    /// What it is on average, for one that rests at its top.
    less: E,
}

impl<E: Eight> Form<E> {
    /// At `step` turns a sample, and `most` lately.
    #[inline(always)]
    fn new(which: usize, bend: E, step: E, most: E) -> Self {
        let (zero, half, one) = (E::all(0.0), E::all(0.5), E::all(1.0));
        let left = one - bend * E::all(BENT);
        let least = (most * E::all(LEAST)).within(SHARPEST, 0.45);
        let knee = match which {
            PULSE => left.most(least + least),
            HUMPS => (half * left).most(least + least),
            _ => (half * left).most(least),
        };
        let (first, second) = match which {
            SAW | HUMPS => {
                let both = one / (knee * (one - knee));
                ((one - knee) * both, knee * both)
            }
            _ => (one / knee, zero),
        };
        // Half a turn of the cosine to a stretch, or all of one.
        let whole = step * E::all(std::f32::consts::TAU);
        let speed = match which {
            PULSE | HUMPS => whole,
            _ => whole * half,
        };
        let (p, q) = match which {
            SAW | HUMPS => (speed * first, speed * second),
            SQUARE | PULSE => (speed * first, zero),
            _ => (speed * first, whole),
        };
        let (p, q, per) = (p * p, q * q, one / step);
        let less = match which {
            SAW | SQUARE | HUMPS => zero,
            PULSE => one - knee,
            _ => half - knee,
        };
        Self {
            which,
            knee,
            first,
            second,
            p,
            q,
            per,
            p_there: p,
            q_there: q,
            per_there: per,
            reach: step,
            less,
        }
    }

    /// Its knee goes `on` turns in this sample, and the wave `step`: so it goes
    /// by quicker or slower than it would, and so does all that is about it.
    #[inline(always)]
    fn moved(&mut self, step: E, on: E) {
        let past = (step - on).abs().within(SLOWEST, 0.5);
        let times = past * self.per;
        let times = times * times;
        let most = E::all(QUICKEST);
        self.p_there = (self.p * times).least(most);
        self.q_there = (self.q * times).least(most);
        self.per_there = E::all(1.0) / past;
        self.reach = step.most(past);
    }

    /// How far `x` is from the nearest of its joins, but for where a turn begins.
    #[inline(always)]
    fn away(&self, x: E) -> E {
        let (half, one) = (E::all(0.5), E::all(1.0));
        let to = |knee: E| wrapped(x - knee, one).abs();
        match self.which {
            SAW | PULSE | HUMPS => to(self.knee),
            SQUARE => (x - half).abs().least(to(self.knee)).least(to(self.knee + half)),
            _ => (x - half).abs().least(to(self.knee + half)),
        }
    }

    /// The wave, as if a sample had no length.
    #[inline(always)]
    fn bare(&self, x: E) -> E {
        let (half, one) = (E::all(0.5), E::all(1.0));
        let from = x - self.knee;
        match self.which {
            SAW => sine((half - x * self.first).or(from * self.second - half, x, self.knee)),
            SQUARE => {
                let turn = x.or(x - half, x, half);
                let y = sine(half - (turn * self.first).least(one));
                y.or(E::all(0.0) - y, x, half)
            }
            PULSE => whole((x * self.first).least(one)) - self.less,
            HUMPS => whole((x * self.first).or(from * self.second, x, self.knee)),
            _ => {
                let second = ((x - half) * self.first).least(one) - half;
                sine((half - (x + x)).or(second, x, half)) - self.less
            }
        }
    }

    /// How quickly it is gone round as a turn begins, and as it ends.
    #[inline(always)]
    fn ends(&self) -> (E, E) {
        let zero = E::all(0.0);
        match self.which {
            SAW | HUMPS => (self.p, self.q),
            SQUARE | PULSE => (self.p, zero),
            _ => (self.q, zero),
        }
    }

    /// What there is to add `from` turns from where one of its turns begins,
    /// after one of `last`.
    #[inline(always)]
    fn begins(&self, from: E, last: &Self) -> E {
        let d = from.abs() * self.per;
        let y = join(from, d, last.ends().1, self.ends().0);
        // Those that rest at the top do not all rest at the same height.
        if last.which == self.which {
            return y;
        }
        y + side((last.less - self.less) * jump_and_corner(d).0, from)
    }

    /// And about the joins inside a turn, that has begun `x` turns ago and comes
    /// again every `long`.
    #[inline(always)]
    fn inside(&self, x: E, long: E) -> E {
        let (zero, half) = (E::all(0.0), E::all(0.5));
        let at = |to: E, a: E, b: E| {
            let from = wrapped(x - to, long);
            join(from, from.abs() * self.per_there, a, b)
        };
        let middle = |a: E, b: E| {
            let from = wrapped(x - half, long);
            join(from, from.abs() * self.per, a, b)
        };
        let (knee, p, q) = (self.knee, self.p_there, self.q_there);
        match self.which {
            SAW => at(knee, q, p),
            SQUARE => at(knee + half, p, zero) - at(knee, p, zero) - middle(zero, self.p),
            PULSE => at(knee, p, zero),
            HUMPS => at(knee, p, q),
            _ => at(knee + half, p, zero) - middle(self.q, self.p),
        }
    }

    /// All of the joins of a square, whose second half is its first the other way
    /// up.
    #[inline(always)]
    fn halves(&self, x: E) -> E {
        let (zero, half, one) = (E::all(0.0), E::all(0.5), E::all(1.0));
        let turn = x.or(x - half, x, half);
        let ends = self.p * tops(turn.least(half - turn) * self.per, self.p);
        // The nearest knee may be the one of the half before, or after.
        let from = turn - self.knee;
        let other = (from * E::all(4.0)).whole().real();
        let from = from - other * half;
        let knee = side(self.p_there * tops(from.abs() * self.per_there, self.p_there), from);
        let y = ends + knee * ((other + other).abs() - one);
        y.or(zero - y, x, half)
    }
}

/// What there is to add where a cosine at its top goes from the speed `a` to `b`,
/// both squared, `from` being how far that is and `d` the same in samples.
#[inline(always)]
fn join<E: Eight>(from: E, d: E, a: E, b: E) -> E {
    side((a - b) * tops(d, a + b), from)
}

/// `x` from the nearest of what comes again every `long`; it is less than that
/// away.
#[inline(always)]
fn wrapped<E: Eight>(x: E, long: E) -> E {
    x - long * (x * (E::all(2.0) / long)).whole().real()
}

/// The cosine of `x` turns, 0 to 1.
#[inline(always)]
fn whole<E: Eight>(x: E) -> E {
    let x = (x - E::all(0.5)).abs();
    sine((x + x) - E::all(0.5))
}

/// What it looks like: one turn at `x`, bent and with a peak.
pub fn drawn(which: usize, x: f32, bend: f32, peak: f32) -> f32 {
    use crate::parts::wide::Loops;
    let [at, bend, step, peak_] =
        [x, bend.clamp(0.0, 1.0), 1e-3, peak.clamp(0.0, 1.0)].map(Loops::all);
    let form = Form::new(which.min(NAMES.len() - 1), bend, step, step);
    let y = form.bare(at).each()[0];
    let loud = (4.0 * peak).clamp(0.0, 1.0);
    let ring = whirl(at * exp2(peak_ * Loops::all(4.0))).each()[0] * (1.0 - x);
    (y + ring * loud) * (1.0 - 0.4 * loud)
}
