//! **A signal that says where it jumps**, for whatever it pushes.
//!
//! A saw jumps once in a turn. On its own that is put right where it is made: the
//! jump is spread over a few samples, as a perfect filter would, and there is nothing
//! left to fold back. But let such a saw push the phase of another wave. That one then
//! runs through everything that lies between the two ends of the jump, in the few
//! samples the jump was spread over: a tiny chirp once a turn, which no rate is high
//! enough for. What ought to happen is that it is at one place in its wave and in the
//! next instant at another. That is a jump too, only another one, and it can be put
//! right as exactly as the first if whoever is pushed knows when it is and how far.
//!
//! So a signal that jumps goes to what it pushes as it is, *bare*, and beside it go
//! its [`Jump`]s: how many samples ago the last was, or how many there are to the next,
//! and how much higher the signal is after it. That costs nothing where none is near.
//! It survives whatever is done to a signal on the way:
//!
//! | done to the signal | done to its jumps |
//! |---|---|
//! | made louder, by a knob or an envelope | `by` is made as much louder |
//! | added to another | both lists, one after the other |
//! | multiplied by another that does not jump | `by` times what the other is |
//! | pushes a phase | [`rounded`] |
//!
//! A level or a pitch is better pushed by what is heard, rounded as it is: nothing goes
//! too fast there. `notes/pushes.md` has the numbers.
//!
//! What pushes is taken to go in a straight line between its jumps, or nearly, for the
//! two samples on either side that matter.

use super::joins::{self, corner, side, turned, REACH};
use super::wide::{Eight, EightWhole};

/// A jump near a sample, one for each of eight.
#[derive(Clone, Copy, Debug)]
pub struct Jump<E> {
    /// How many samples ago it was, and less than nothing if it is still to come.
    pub ago: E,
    /// How much higher the signal is after it than before.
    pub by: E,
}

impl<E: Eight> Jump<E> {
    /// Whether it is near enough to any of the eight for anything to be done.
    #[inline(always)]
    pub fn near(&self) -> bool {
        self.ago.abs().any_less(E::all(REACH))
    }
}

/// A saw as it is, `x` of the way round, 0 to 1: it goes down in a straight line from
/// half of `up`, and there is no trace of the jump by `up` that takes it there again.
#[inline(always)]
pub fn bare_saw<E: Eight>(x: E, up: E) -> E {
    (E::all(0.5) - x) * up
}

/// The last jump of such a saw and its next, for one that goes `speed` turns round in
/// a sample. A pulse is two saws, one less the other.
#[inline(always)]
pub fn of_a_saw<E: Eight>(x: E, speed: E, up: E) -> [Jump<E>; 2] {
    let per = E::all(1.0).signed(speed) / speed.abs().most(E::all(1e-9));
    let by = up.signed(up * speed);
    let last = Jump { ago: x * per, by };
    let next = Jump {
        ago: (x - E::all(1.0)) * per,
        by,
    };
    [last, next]
}

/// A wave, for whoever has to know what it is at both ends of a jump.
pub trait Steep<E> {
    /// What it is `x` round, 0 to 1, how steep it is there and how much steeper it gets,
    /// for a turn.
    fn steep(&self, x: E) -> [E; 3];
}

/// What a sample of a wave wants added that is pushed by something that jumps.
///
/// The wave is `at` turns round at that sample, pushes and all, and goes on by `speed`
/// of a turn in one. `jumps` are those of all that pushes it, in turns. The wave is asked
/// only at both ends of what is near.
///
/// There is no wave that goes further than half a turn in a sample, and what is worked
/// out here from how fast it goes would have no end: it counts as no faster than that.
#[inline(always)]
pub fn rounded<E: Eight>(jumps: &[Jump<E>], at: E, speed: E, wave: &impl Steep<E>) -> E {
    let zero = E::all(0.0);
    let goes = speed.within(-0.5, 0.5);
    let mut sum = zero;
    for (k, jump) in jumps.iter().enumerate() {
        if !jump.near() {
            continue;
        }
        let Jump { ago, by } = *jump;
        // What other jumps there are between that moment and this sample.
        let mut between = zero;
        for (other, jump) in jumps.iter().enumerate() {
            if other == k || !jump.near() {
                continue;
            }
            // Of two at the same instant the later in the list is the later.
            let (since, until) = match other > k {
                true => (
                    zero.or(jump.by, ago, jump.ago),
                    jump.by.where_less(ago, jump.ago),
                ),
                false => (
                    jump.by.where_less(jump.ago, ago),
                    zero.or(jump.by, jump.ago, ago),
                ),
            };
            let since = zero.or(since, jump.ago, zero);
            let until = until.where_less(jump.ago, zero);
            between = between + until.or(zero - since, ago, zero);
        }
        let then = at - speed * ago + between;
        let before = wave.steep(round(then - zero.or(by, ago, zero)));
        let after = wave.steep(round(then + by.where_less(ago, zero)));
        let (jumps, steeper) = (after[0] - before[0], after[1] - before[1]);
        let bends = after[2] - before[2];
        let d = ago.abs();
        let turns = jumps * joins::jump(d) + bends * goes * goes * turned(d);
        sum = sum + side(turns, ago) + steeper * goes * corner(d);
    }
    sum
}

/// How far round `x` turns are, 0 to just under 1, either way.
#[inline(always)]
fn round<E: Eight>(x: E) -> E {
    (x - x.whole().real()).part()
}

#[cfg(test)]
mod tests {
    use super::super::wide::Loops;
    use super::*;
    use crate::fft::Fft;
    use std::f64::consts::TAU;

    struct Sine;

    impl Steep<Loops> for Sine {
        fn steep(&self, x: Loops) -> [Loops; 3] {
            let (s, c) = (TAU * one(x)).sin_cos();
            [s, TAU * c, -TAU * TAU * s].map(|x| Loops::all(x as f32))
        }
    }

    fn one(x: Loops) -> f64 {
        f64::from(x.each()[0])
    }

    /// Of a sine that saws push by `depths`, each going round `steps` of a turn in a
    /// sample, in dB: what there is under a third of the rate that is no harmonic. `bare`
    /// is whether the jumps are told, or spread before they push.
    fn strangers(step: f64, depths: &[(f64, f64)], told: bool) -> f64 {
        const N: usize = 4_096;
        // So that the whole of it comes round once in all the samples.
        let step = (step * N as f64).round() / N as f64;
        let all = |x: f64| Loops::all(x as f32);
        let mut out = vec![0.0; N];
        for (t, out) in out.iter_mut().enumerate() {
            let round = |times: f64| (step * times * t as f64 + 0.137).fract();
            let (mut at, mut speed, mut jumps) = (round(1.0), step, Vec::new());
            for (times, depth) in depths {
                let (x, v) = (round(*times), step * times);
                at += one(bare_saw(all(x), all(*depth)));
                speed -= v * depth;
                for jump in of_a_saw(all(x), all(v), all(*depth)) {
                    match told {
                        true => jumps.push(jump),
                        false => {
                            let spread = side(joins::jump(jump.ago.abs()), jump.ago);
                            at += depth * one(spread);
                        }
                    }
                }
            }
            let more = rounded(&jumps, all(at), all(speed), &Sine);
            *out = (TAU * at).sin() + one(more);
        }
        let k = (step * N as f64) as usize;
        let (mut re, mut im): (Vec<f32>, _) =
            (out.iter().map(|y| *y as f32).collect(), vec![0.0; N]);
        Fft::new(N).forward(&mut re, &mut im);
        let level = |f: usize| f64::from(re[f]).powi(2) + f64::from(im[f]).powi(2);
        let sum = |own: bool| {
            let all = (1..N / 3).filter(|f| (f % k == 0) == own);
            all.map(level).sum::<f64>()
        };
        10.0 * (sum(false) / sum(true)).log10()
    }

    #[test]
    fn a_sine_that_a_saw_pushes_is_as_clean_as_if_it_jumped_itself() {
        for (step, depth, most) in [
            (0.0055, 0.4, -70.0),
            (0.0055, 1.7, -70.0),
            (0.0217, 0.4, -65.0),
            (0.0217, 1.7, -62.0),
        ] {
            let was = strangers(step, &[(1.0, depth)], false);
            let is = strangers(step, &[(1.0, depth)], true);
            println!("{step} {depth}: {was:.1} dB spread before it pushes, {is:.1} dB told");
            assert!(is < most && is < was - 20.0, "{step} {depth}: {is:.1} dB");
        }
    }

    /// Two that jump now a little before one another and now a little after.
    #[test]
    fn so_is_one_that_two_push_whose_jumps_come_close() {
        let both = [(1.0, 0.7), (3.0, 0.45)];
        let (was, is) = (
            strangers(0.0217, &both, false),
            strangers(0.0217, &both, true),
        );
        println!("{was:.1} dB spread before they push, {is:.1} dB told");
        assert!(is < -55.0 && is < was - 30.0, "{is:.1} dB");
        // Or at the very same instant.
        let both = [(1.0, 0.7), (1.0, 0.45)];
        let is = strangers(0.0217, &both, true);
        let as_one = strangers(0.0217, &[(1.0, 1.15)], true);
        assert!(
            (is - as_one).abs() < 1.0,
            "{is:.1} dB, and as one {as_one:.1} dB"
        );
    }

    #[test]
    fn a_saw_that_goes_backwards_jumps_down() {
        let all = Loops::all;
        let [last, next] = of_a_saw(all(0.25), all(-0.1), all(2.0));
        assert_eq!((one(last.ago), one(last.by)), (-2.5, -2.0));
        assert_eq!((one(next.ago), one(next.by)), (7.5, -2.0));
        // And one that stands still jumps never.
        assert!(!of_a_saw(all(0.25), all(0.0), all(2.0))[0].near());
    }
}
