//! **Who comes before whom.** The matrix lets any operator push any other, and
//! there is an order to work them out in that makes most of that cheap:
//!
//! - an operator nothing pushes, or that only those before it push, can be
//!   worked out for a whole tick by itself, eight samples at once, and nobody
//!   that waits for it is late;
//! - operators that push themselves, or one another in a ring, have to be worked
//!   out a sample at a time. What goes round in such a loop is one sample late
//!   and is the mean of the last two, as in the machines of the eighties: a
//!   feedback that is turned too high then turns to noise, and not to a whistle
//!   at half the sample rate, which is where it would go otherwise.
//!
//! So [`Plan::new`] finds the loops (which operators can reach themselves, and
//! which of them reach one another), puts everything in order, and leaves out
//! whatever nobody hears.

use super::params::OPS;

/// Operators as bits.
pub type Set = u8;

/// Something to work out, after everything before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// One operator, a whole tick at once.
    Straight(usize),
    /// These together, a sample at a time.
    Round(Set),
}

#[derive(Clone, Copy, Debug)]
pub struct Plan {
    steps: [Step; OPS],
    count: usize,
    /// Those that push each operator from outside any loop it is in, and those
    /// that are in one with it, itself included if it pushes itself.
    pub before: [Set; OPS],
    pub around: [Set; OPS],
    /// Those anybody hears, and those that take part at all.
    pub heard: Set,
    pub used: Set,
}

pub fn has(set: Set, n: usize) -> bool {
    set >> n & 1 == 1
}

/// The members of a set, in order.
#[inline(always)]
pub fn each(set: Set) -> Each {
    Each(set)
}

/// What is left of a set that is being gone through.
#[derive(Clone, Copy)]
pub struct Each(Set);

impl Iterator for Each {
    type Item = usize;
    #[inline(always)]
    fn next(&mut self) -> Option<usize> {
        let n = self.0.trailing_zeros() as usize;
        self.0 &= self.0.wrapping_sub(1);
        (n < OPS).then_some(n)
    }
}

/// Everybody each can be reached from, by however many steps, `into` being who
/// pushes each.
pub fn above(into: [Set; OPS]) -> [Set; OPS] {
    let mut from = into;
    for by in 0..OPS {
        for n in 0..OPS {
            if has(from[n], by) {
                from[n] |= from[by];
            }
        }
    }
    from
}

impl Plan {
    /// `into` is who pushes each operator, `on` which are switched on, and
    /// `heard` which have an output.
    pub fn new(into: [Set; OPS], on: Set, heard: Set) -> Self {
        let heard = heard & on;
        // Whoever is heard, whoever pushes them, and so on back.
        let mut used = heard;
        loop {
            let more = each(used).fold(used, |all, n| all | into[n] & on);
            if more == used {
                break;
            }
            used = more;
        }
        let into = into.map(|from| from & used);
        let from = above(into);
        // Two are in a loop if each can be reached from the other.
        let with = |n: usize| each(from[n]).filter(move |m| has(from[*m], n));
        let with: [Set; OPS] = std::array::from_fn(|n| with(n).fold(0, |all, m| all | 1 << m));
        let mut plan = Self {
            steps: [Step::Round(0); OPS],
            count: 0,
            before: std::array::from_fn(|n| into[n] & !with[n]),
            around: std::array::from_fn(|n| into[n] & with[n]),
            heard,
            used,
        };
        let mut done: Set = 0;
        while done != used {
            let ready = |n: &usize| !has(done, *n) && plan.before[*n] & !done == 0;
            let straight = each(used).find(|n| with[*n] == 0 && ready(n));
            let step = match straight {
                Some(n) => Step::Straight(n),
                None => {
                    // Every loop that waits for nobody, all in one go: a machine
                    // that is waiting for one can be getting on with another.
                    let whole = |n: &usize| with[*n] != 0 && each(with[*n]).all(|m| ready(&m));
                    let all = each(used).filter(|n| !has(done, *n) && whole(n));
                    Step::Round(all.fold(0, |all, n| all | 1 << n))
                }
            };
            done |= match step {
                Step::Straight(n) => 1 << n,
                Step::Round(all) => all,
            };
            plan.steps[plan.count] = step;
            plan.count += 1;
        }
        plan
    }

    pub fn steps(&self) -> &[Step] {
        &self.steps[..self.count]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A plan for cells given as (from, to), counting from 1.
    fn plan(cells: &[(usize, usize)], heard: &[usize]) -> Plan {
        let mut into = [0; OPS];
        for (from, to) in cells {
            into[to - 1] |= 1 << (from - 1);
        }
        Plan::new(
            into,
            0xff,
            heard.iter().fold(0, |all, n| all | 1 << (n - 1)),
        )
    }

    #[test]
    fn a_stack_is_worked_out_from_the_top() {
        let p = plan(&[(4, 3), (3, 2), (2, 1), (7, 8)], &[1]);
        let order = [3, 2, 1, 0].map(Step::Straight);
        assert_eq!(p.steps(), order);
        assert_eq!(p.used, 0b1111);
    }

    #[test]
    fn a_loop_is_one_step_and_what_it_pushes_comes_after_it() {
        // 6 pushes itself; 3 and 4 one another, and 6 pushes 4; 4 pushes 1, and
        // 2 has a loop of its own.
        let p = plan(
            &[(6, 6), (3, 4), (4, 3), (6, 4), (4, 1), (2, 2), (2, 1)],
            &[1],
        );
        let to_be = [
            Step::Round(0b10_0010),
            Step::Round(0b1100),
            Step::Straight(0),
        ];
        assert_eq!(p.steps(), to_be);
        assert_eq!((p.around[3], p.before[3]), (0b100, 0b10_0000));
        assert_eq!((p.around[1], p.before[0]), (0b10, 0b1010));
    }

    #[test]
    fn whatever_the_matrix_everybody_is_worked_out_once_and_after_whoever_is_before_them() {
        let mut seed = 7u64;
        let mut chance = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for k in 0..20_000 {
            // From nearly empty to nearly full.
            let into = std::array::from_fn(|_| match k % 3 {
                0 => (chance() & chance() & chance()) as u8,
                1 => (chance() & chance()) as u8,
                _ => chance() as u8,
            });
            let p = Plan::new(into, chance() as u8 | 1, chance() as u8 | 1);
            let mut done = 0;
            for step in p.steps() {
                let now = match step {
                    Step::Straight(n) => {
                        assert_eq!(p.around[*n], 0);
                        1 << n
                    }
                    Step::Round(all) => *all,
                };
                assert_eq!(done & now, 0);
                for n in each(now) {
                    assert_eq!(p.before[n] & !done, 0);
                    assert_eq!(p.around[n] & !now, 0);
                    assert_eq!(p.before[n] | p.around[n], into[n] & p.used);
                }
                done |= now;
            }
            assert_eq!(done, p.used);
        }
    }
}
