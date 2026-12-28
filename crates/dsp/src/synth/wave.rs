//! **What each wave is**, out of where it is and how many samples a turn takes
//! there: for one sample of one copy, or for eight of anything side by side.
//! [`osc`](super::osc) says what a wave is for, and how its edges are bent.

use crate::parts::wide::{Eight, EightWhole};

pub(super) const TURN: f32 = 4_294_967_296.0;

/// What is left to add to a jump of one, at `d` samples from it, so that it
/// goes over four samples as a band-limited one would. The shape was fitted for
/// what comes back: least where the ear is sharpest, and paid for over 12 kHz.
struct Rest;

impl Rest {
    const C: [f32; 5] = [
        0.044_032_04,
        -0.065_390_34,
        0.121_818_31,
        -0.059_993_97,
        0.008_870_45,
    ];

    #[inline(always)]
    fn step<E: Eight>(d: E) -> E {
        let u = (E::all(2.0) - d).most(E::all(0.0));
        let [a, b, c, d, e] = Self::C.map(E::all);
        u * u * u * (a + u * (b + u * (c + u * (d + u * e))))
    }

    /// The same for a corner: the sum of the one above.
    #[inline(always)]
    fn corner<E: Eight>(d: E) -> E {
        let u = (E::all(2.0) - d).most(E::all(0.0));
        let [a, b, c, d, e] = Self::C;
        let [a, b, c, d, e] = [a / 4.0, b / 5.0, c / 6.0, d / 7.0, e / 8.0].map(E::all);
        let q = u * u;
        q * q * (a + u * (b + u * (c + u * (d + u * e))))
    }
}

/// How far round, from −1 to 1, with the jump half way: a saw going up that
/// nothing has bent.
#[inline(always)]
pub(super) fn round<E: Eight>(at: E::Whole) -> E {
    at.real() * E::all(2.0 / TURN)
}

/// A saw going up, with its jump half way round.
#[inline(always)]
pub(super) fn saw<E: Eight>(at: E::Whole, per: E) -> E {
    let x = round::<E>(at);
    let rest = Rest::step((E::all(1.0) - x.abs()) * E::all(0.5) * per);
    x - (E::all(2.0) * rest).signed(x)
}

/// How far a triangle is from its top, in turns.
#[inline(always)]
fn from_top<E: Eight>(at: E::Whole) -> E {
    ((at - E::Whole::all(1 << 30)).real() * E::all(1.0 / TURN)).abs()
}

/// A triangle that nothing has bent.
#[inline(always)]
pub(super) fn sharp<E: Eight>(at: E::Whole) -> E {
    E::all(1.0) - E::all(4.0) * from_top::<E>(at)
}

#[inline(always)]
pub(super) fn triangle<E: Eight>(at: E::Whole, per: E) -> E {
    let d = from_top::<E>(at);
    let bent = Rest::corner((E::all(0.5) - d) * per) - Rest::corner(d * per);
    E::all(1.0) - E::all(4.0) * d + E::all(8.0) / per * bent
}

#[inline(always)]
pub(super) fn sine<E: Eight>(at: E::Whole) -> E {
    sin_pi(round::<E>(at))
}

/// The sine of `x` half turns, `x` from −1 to 1.
#[inline(always)]
pub(crate) fn sin_pi<E: Eight>(x: E) -> E {
    let z = x.abs() - E::all(0.5);
    let q = z * z;
    let [a, b, c, d, e] = [
        -4.934_802,
        4.058_712,
        -1.335_262_8,
        0.235_330_6,
        0.025_806_9,
    ]
    .map(E::all);
    let y = E::all(1.0) + q * (a + q * (b + q * (c + q * (d - q * e))));
    y.signed(x)
}

/// How many smallest steps `x` turns are, for up to two either way: worked out
/// in quarters of one.
#[inline(always)]
pub(super) fn turned<E: Eight>(x: E) -> E::Whole {
    let x = x.within(-1.999_99, 1.999_99);
    (x * E::all(TURN / 4.0)).whole().up(2)
}

/// `x` less the whole numbers in it, for an `x` that is not under 0.
#[inline(always)]
pub(super) fn part<E: Eight>(x: E) -> E {
    x - x.whole().real()
}

/// A wave that is begun again whenever another goes round.
#[derive(Clone, Copy)]
pub(super) struct Again<E> {
    /// How far round the other is, 0 to 1, and how many samples a turn of it
    /// takes.
    turn: E,
    per: E,
    /// Turns of this one to a turn of that.
    ratio: E,
    /// How far this one is pushed ahead, in turns.
    ahead: E,
}

impl<E: Eight> Again<E> {
    #[inline(always)]
    pub(super) fn new(lead: E::Whole, per: E, ratio: E, ahead: E) -> Self {
        // Half of it has no sign.
        let turn = lead.down(1).real() * E::all(2.0 / TURN);
        Self {
            turn,
            per,
            ratio,
            ahead,
        }
    }

    /// What bends the jump back to the beginning, for a wave that is at `end`
    /// when it comes and at `start` after it.
    #[inline(always)]
    fn beginning(&self, start: E, end: E) -> E {
        let [one, half] = [1.0, 0.5].map(E::all);
        let height = (end - start).or(start - end, self.turn, half);
        let d = self.turn.or(one - self.turn, self.turn, half);
        height * Rest::step(d * self.per)
    }

    /// A saw that jumps at `at`, if it is not pushed.
    #[inline(always)]
    pub(super) fn saw(&self, at: E) -> E {
        let Self {
            turn,
            per,
            ratio,
            ahead,
        } = *self;
        let [none, one, two] = [0.0, 1.0, 2.0].map(E::all);
        // It jumps sooner if it is pushed ahead.
        let at = part(at - ahead + E::all(4.0));
        let naive = |x: E| two * part(x - at + one) - one;
        // Its own jumps come as often as there is room for between two
        // beginnings. The last of them, and the first after a beginning.
        let last = E::Whole::all(63) - (E::all(64.0) + at - ratio).whole();
        let last = last.real() + at;
        let first = at.or(one, none, at);
        let last_on = two.where_less(none, last);
        let first_on = two.where_less(first, ratio);
        let per_own = per / ratio;
        let own = turn * ratio;
        let here = ((own - at + E::all(1.5)).whole() - E::Whole::all(1)).real() + at;
        let comes = two.where_less(none, here).where_less(here, ratio);
        let d = (own - here) * per_own;
        naive(own) + (comes * Rest::step(d.abs())).signed(d)
            // A beginning ago, and a beginning ahead.
            + last_on * Rest::step((ratio - last) * per_own + turn * per)
            - first_on * Rest::step(first * per_own + (one - turn) * per)
            + self.beginning(naive(none), naive(ratio * E::all(0.999_99)))
    }

    /// A triangle. Its corners are left as they are: what they bring back is
    /// far under the jumps'.
    #[inline(always)]
    pub(super) fn triangle(&self) -> E {
        self.smooth(|x| {
            let d = (part(x + E::all(0.25)) - E::all(0.5)).abs();
            E::all(1.0) - E::all(4.0) * d
        })
    }

    #[inline(always)]
    pub(super) fn sine(&self) -> E {
        self.smooth(|x| {
            let x = E::all(2.0) * part(x);
            sin_pi(x.or(x - E::all(2.0), x, E::all(1.0)))
        })
    }

    /// A wave with no jumps but the one back to the beginning.
    #[inline(always)]
    fn smooth(&self, naive: impl Fn(E) -> E) -> E {
        // Up to two turns back.
        let ahead = self.ahead + E::all(2.0);
        let at = |turns: E| naive(turns * self.ratio + ahead);
        at(self.turn) + self.beginning(at(E::all(0.0)), at(E::all(1.0)))
    }
}
