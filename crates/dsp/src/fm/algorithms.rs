//! **Somewhere to begin**: the patterns that FM machines had printed on their
//! lids, as amounts in the matrix.
//!
//! Choosing one empties the matrix, fills in these and says who is heard. What
//! the operators are tuned to and how they rise and fall is left alone, so the
//! same eight can be tried one way and another. Nothing remembers which was
//! chosen: from there on it is a matrix like any other.

use super::params::{cell, knob, op, OPS};

pub struct Algorithm {
    pub name: &'static str,
    pub about: &'static str,
    /// Who pushes whom, both from 1 as they are called in the window; one that
    /// pushes itself is fed back.
    pub pushes: &'static [(u8, u8)],
    pub heard: &'static [u8],
}

pub static ALGORITHMS: [Algorithm; 12] = [
    Algorithm {
        name: "One pair",
        about: "2 on 1: as little as FM can be",
        pushes: &[(2, 1)],
        heard: &[1],
    },
    Algorithm {
        name: "Four pairs",
        about: "Four sounds laid over one another, the last fed back",
        pushes: &[(2, 1), (4, 3), (6, 5), (8, 7), (8, 8)],
        heard: &[1, 3, 5, 7],
    },
    Algorithm {
        name: "Stack of eight",
        about: "Each on the one before it, all the way down",
        pushes: &[
            (2, 1),
            (3, 2),
            (4, 3),
            (5, 4),
            (6, 5),
            (7, 6),
            (8, 7),
            (8, 8),
        ],
        heard: &[1],
    },
    Algorithm {
        name: "Two stacks of four",
        about: "A body and something else over it",
        pushes: &[(2, 1), (3, 2), (4, 3), (6, 5), (7, 6), (8, 7), (8, 8)],
        heard: &[1, 5],
    },
    Algorithm {
        name: "Threes and a pair",
        about: "Two stacks of three, and a pair",
        pushes: &[(2, 1), (3, 2), (5, 4), (6, 5), (8, 7), (6, 6)],
        heard: &[1, 4, 7],
    },
    Algorithm {
        name: "Many on one",
        about: "Seven on 1: thick, and all of it follows one envelope",
        pushes: &[
            (2, 1),
            (3, 1),
            (4, 1),
            (5, 1),
            (6, 1),
            (7, 1),
            (8, 1),
            (8, 8),
        ],
        heard: &[1],
    },
    Algorithm {
        name: "One on many",
        about: "8 on all the others: seven notes that brighten together",
        pushes: &[
            (8, 1),
            (8, 2),
            (8, 3),
            (8, 4),
            (8, 5),
            (8, 6),
            (8, 7),
            (8, 8),
        ],
        heard: &[1, 2, 3, 4, 5, 6, 7],
    },
    Algorithm {
        name: "Tree",
        about: "Two on one, two on each of those, and one more",
        pushes: &[
            (2, 1),
            (3, 1),
            (4, 2),
            (5, 2),
            (6, 3),
            (7, 3),
            (8, 4),
            (8, 8),
        ],
        heard: &[1],
    },
    Algorithm {
        name: "Diamond",
        about: "One splits in two, and they meet again; and the same again",
        pushes: &[
            (2, 1),
            (3, 1),
            (4, 2),
            (4, 3),
            (6, 5),
            (7, 5),
            (8, 6),
            (8, 7),
        ],
        heard: &[1, 5],
    },
    Algorithm {
        name: "Three pairs, two alone",
        about: "What an electric piano or a drawbar organ wants",
        pushes: &[(2, 1), (4, 3), (6, 5), (6, 6)],
        heard: &[1, 3, 5, 7, 8],
    },
    Algorithm {
        name: "All alone",
        about: "Nobody pushes anybody: eight to add up",
        pushes: &[],
        heard: &[1, 2, 3, 4, 5, 6, 7, 8],
    },
    Algorithm {
        name: "Ring",
        about: "Round and round: a little is a texture, more is noise",
        pushes: &[(2, 1), (3, 2), (4, 3), (1, 4), (6, 5), (5, 6)],
        heard: &[1, 5],
    },
];

/// How far one pushes another to begin with, and itself.
const PUSH: f32 = 0.35;
const FEEDBACK: f32 = 0.2;

impl Algorithm {
    /// Every knob it is, what it empties included.
    pub fn sets(&self) -> Vec<(u32, f32)> {
        let mut out = Vec::with_capacity(OPS * OPS + OPS);
        for to in 0..OPS {
            for from in 0..OPS {
                let one = (from as u8 + 1, to as u8 + 1);
                let amount = match self.pushes.contains(&one) {
                    true if from == to => FEEDBACK,
                    true => PUSH,
                    false => 0.0,
                };
                out.push((cell(to, from), amount));
            }
        }
        // As loud together as one would be.
        let each = 0.8 / (self.heard.len() as f32).powf(0.25);
        for n in 0..OPS {
            let heard = self.heard.contains(&(n as u8 + 1));
            out.push((op(n, knob::OUTPUT), if heard { each } else { 0.0 }));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everybody_named_is_there_and_does_something() {
        for a in &ALGORITHMS {
            let mut reach: Vec<u8> = a.heard.to_vec();
            for _ in 0..OPS {
                let more = a.pushes.iter().filter(|p| reach.contains(&p.1));
                let more: Vec<u8> = more.map(|p| p.0).filter(|n| !reach.contains(n)).collect();
                reach.extend(more);
            }
            for (from, to) in a.pushes {
                assert!((1..=8).contains(from) && (1..=8).contains(to));
                assert!(reach.contains(from), "{}: {from} for nothing", a.name);
            }
            assert_eq!(a.sets().len(), OPS * OPS + OPS);
        }
    }
}
