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
//! the four samples about it ([`crate::parts::joins`]). That costs about as much as
//! the wave does, and it is about as clean at the song's own rate as the bare wave
//! is at four times that.
//!
//! No half turn is quicker than a sample and a half ([`LEAST`]): past that there
//! would be nothing left of it but what folds back.

use super::kernel::{pushed, Job};
use super::rows::{round, Way, WHOLE};
use crate::parts::joins::{begins, jump, side, tops, REACH};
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
    let quick = job.used & (pushed::TURNS | pushed::FASTER | pushed::own(0)) != 0;
    let glides = moves::<E>(&job.g.step);
    let reshaped = quick || glides || moves::<E>(&job.shared.x[0]);
    let peaked = job.used & pushed::own(1) != 0 || job.shared.x[1].reach(r.from, r.to).1 > 0.0;
    let rung = job.used & pushed::own(1) != 0 || glides || moves::<E>(&job.shared.x[1]);

    let fastest = job.g.fastest.get::<E>().most(E::all(SLOWEST));
    let mut by = step_at::<E>(job, r.from);
    let most = |by: E| if quick { fastest } else { by };
    let mut a = Form::new(first, bend_at(job, r.from), by, most(by));
    let mut b = if TWO {
        Form::new(second, bend_at(job, r.from), by, most(by))
    } else {
        a
    };
    let (mut loud, mut times) = if peaked {
        ring_at(job, r.from, most(by))
    } else {
        (zero, one)
    };
    let mut was = [
        job.g.keeps[0].get::<E>().bits(),
        job.g.keeps[1].get::<E>().bits(),
    ];
    let mut before = job.g.keeps[2].get::<E>();
    for t in r.from..r.to {
        let both = job.phases[t].get::<E>();
        let x = round::<E>(both.up(1));
        if reshaped {
            by = step_at::<E>(job, t);
            if quick {
                // A phase goes round once in two turns.
                let gone = (both - before).real().abs() * E::all(2.0 / WHOLE);
                by = gone.within(SLOWEST, 0.5).or(by, zero, was[0]);
                before = both;
            }
            a = Form::new(first, bend_at(job, t), by, most(by));
            if quick {
                a = a.moved(by, was[0]);
                was[0] = a.knee;
            }
            if TWO {
                b = Form::new(second, bend_at(job, t), by, most(by));
                if quick {
                    b = b.moved(by, was[1]);
                    was[1] = b.knee;
                }
            }
        }
        // How far it is from where a turn begins, on this side or that, and
        // whether that is anything to any of them.
        let from = x.or(x - one, x, half);
        let begins = from.abs().any_less(E::all(REACH) * by);

        let mut y = a.bare(x);
        if TWO {
            // Which of the two turns it is in, and how much of both is gone.
            let turn = round::<E>(both);
            let gone = turn + turn;
            y = y.or(b.bare(x), turn, half);
            if a.near(x) {
                y = y + a.inside(gone, two);
            }
            if b.near(x) {
                y = y + b.inside(gone - one, two);
            }
            if begins {
                // From the second to the first at one end, and back at the other.
                let there = a.begins(from, b).or(b.begins(from, a), gone, half);
                y = y + there.or(a.begins(from, b), gone, one + half);
            }
        } else if first == SQUARE {
            y = y + a.halves(x);
        } else {
            if a.near(x) {
                y = y + a.inside(x, one);
            }
            if begins {
                y = y + a.begins(from, a);
            }
        }
        if peaked {
            if rung {
                (loud, times) = ring_at(job, t, most(by));
            }
            let mut ring = whirl(x * times) * (one - x);
            if begins {
                ring = ring + begun(from, times, by, a.per);
            }
            y = (y + ring * loud) * (one - loud * E::all(0.4));
        }
        job.out[t + 2].set(y);
    }
    for (keep, was) in job.g.keeps.iter_mut().zip(was) {
        keep.0 = if quick {
            was.each().map(f32::to_bits)
        } else {
            [0; 8]
        };
    }
    job.g.keeps[2].set::<E>(before);
}

/// Whether any of eight goes anywhere.
#[inline(always)]
fn moves<E: Eight>(way: &Way) -> bool {
    E::all(0.0).any_less(way.by::<E>().abs())
}

/// Turns a sample, as its pitch says.
#[inline(always)]
fn step_at<E: Eight>(job: &Job<'_, '_>, t: usize) -> E {
    job.g.step.at::<E>(t).most(E::all(SLOWEST))
}

#[inline(always)]
fn bend_at<E: Eight>(job: &Job<'_, '_>, t: usize) -> E {
    job.x::<E>(0, t).within(0.0, 1.0)
}

/// How loud the peak is, and how many times it goes round in a turn that is no
/// quicker than `most`: up to sixteen, or as far as there is room.
#[inline(always)]
fn ring_at<E: Eight>(job: &Job<'_, '_>, t: usize, most: E) -> (E, E) {
    let four = job.x::<E>(1, t).within(0.0, 1.0) * E::all(4.0);
    (
        four.least(E::all(1.0)),
        exp2(four).least(E::all(ROOM) / most),
    )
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

    /// Its knee `was` somewhere else a sample ago, if that is known, and the wave
    /// goes `step`: so it goes by quicker or slower than it would, and so does
    /// all that is about it.
    #[inline(always)]
    fn moved(mut self, step: E, was: E) -> Self {
        let on = (self.knee - was).where_less(E::all(0.0), was);
        let past = (step - on).abs().within(SLOWEST, 0.5);
        let times = past * self.per;
        let times = times * times;
        let most = E::all(QUICKEST);
        self.p_there = (self.p * times).least(most);
        self.q_there = (self.q * times).least(most);
        self.per_there = E::all(1.0) / past;
        self.reach = step.most(past);
        self
    }

    /// How far `x` is from the knee, or from the one `on` turns after it.
    #[inline(always)]
    fn past(self, x: E, on: f32) -> E {
        wrapped(x - (self.knee + E::all(on)), E::all(1.0)).abs()
    }

    /// Whether `x` is near one of its joins, but for where a turn begins, in any
    /// of the eight.
    #[inline(always)]
    fn near(self, x: E) -> bool {
        let middle = (x - E::all(0.5)).abs();
        let far = match self.which {
            SAW | PULSE | HUMPS => self.past(x, 0.0),
            SQUARE => middle.least(self.past(x, 0.0)).least(self.past(x, 0.5)),
            _ => middle.least(self.past(x, 0.5)),
        };
        far.any_less(E::all(REACH) * self.reach)
    }

    /// The wave, as if a sample had no length.
    #[inline(always)]
    fn bare(self, x: E) -> E {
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
    fn ends(self) -> (E, E) {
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
    fn begins(self, from: E, last: Self) -> E {
        let d = from.abs() * self.per;
        let y = join(from, d, last.ends().1, self.ends().0);
        // Those that rest at the top do not all rest at the same height.
        if last.which == self.which {
            return y;
        }
        y + side((last.less - self.less) * jump(d), from)
    }

    /// And about the joins inside a turn, that has begun `x` turns ago and comes
    /// again every `long`.
    #[inline(always)]
    fn inside(self, x: E, long: E) -> E {
        let (zero, half) = (E::all(0.0), E::all(0.5));
        let (p, q) = (self.p_there, self.q_there);
        let knee = wrapped(x - self.knee, long);
        let late = wrapped(x - (self.knee + half), long);
        let middle = wrapped(x - half, long);
        let there = self.per_there;
        match self.which {
            SAW => join(knee, knee.abs() * there, q, p),
            SQUARE => {
                let y = join(late, late.abs() * there, p, zero);
                let y = y - join(knee, knee.abs() * there, p, zero);
                y - join(middle, middle.abs() * self.per, zero, self.p)
            }
            PULSE => join(knee, knee.abs() * there, p, zero),
            HUMPS => join(knee, knee.abs() * there, p, q),
            _ => {
                let y = join(late, late.abs() * there, p, zero);
                y - join(middle, middle.abs() * self.per, self.q, self.p)
            }
        }
    }

    /// All of the joins of a square, whose second half is its first the other way
    /// up.
    #[inline(always)]
    fn halves(self, x: E) -> E {
        let (zero, half, one) = (E::all(0.0), E::all(0.5), E::all(1.0));
        let turn = x.or(x - half, x, half);
        let ends = self.p * tops(turn.least(half - turn) * self.per, self.p);
        // The nearest knee may be the one of the half before, or after.
        let from = turn - self.knee;
        let other = (from * E::all(4.0)).whole().real();
        let from = from - other * half;
        let knee = side(
            self.p_there * tops(from.abs() * self.per_there, self.p_there),
            from,
        );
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
