//! **What is drawn by hand**: a treatment and an amount for each of up to 32
//! steps, and the lane of levels that moves other things. Together they are the
//! processor's state ([`Plugin::takes_state`](applause_plugin::Plugin::takes_state)):
//! saved with the project and undone a stroke at a time, while how many steps
//! there are and how long each is are parameters, which can be automated.
//!
//! In a project it is a hundred bytes.

use super::treat::{Kind, KINDS};

/// The most steps there are, in the pattern and in the lane.
pub const STEPS: usize = 32;

const MAGIC: &[u8; 4] = b"GLI1";
/// Set in a step's first byte where it goes on from the one before.
const TIED: u8 = 0x80;

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Step {
    pub kind: Kind,
    /// From 0 to 1; what of is each treatment's own.
    pub amount: f32,
    /// Part of the slice before it, rather than one of its own.
    pub tied: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pattern {
    pub steps: [Step; STEPS],
    /// From −1 to 1.
    pub lane: [f32; STEPS],
}

impl Default for Pattern {
    fn default() -> Self {
        Pattern::plain()
    }
}

impl Pattern {
    /// Nothing anywhere.
    pub const fn empty() -> Self {
        Pattern {
            steps: [Step {
                kind: Kind::Nothing,
                amount: 0.0,
                tied: false,
            }; STEPS],
            lane: [0.0; STEPS],
        }
    }

    /// What is there before anything is drawn: something to hear.
    fn plain() -> Self {
        let mut p = Pattern::empty();
        for (n, kind, amount) in [
            (3, Kind::Reverse, 1.0),
            (6, Kind::Repeat, 0.3),
            (11, Kind::Crush, 0.7),
            (14, Kind::Repeat, 0.45),
            (15, Kind::Gate, 0.3),
        ] {
            p.set(n, kind, amount);
            p.set(n + 16, kind, amount);
        }
        for (k, v) in p.lane.iter_mut().enumerate() {
            *v = [0.0, 0.25, 0.5, 1.0][k % 4];
        }
        p
    }

    pub fn set(&mut self, n: usize, kind: Kind, amount: f32) {
        self.steps[n] = Step {
            kind,
            amount,
            tied: false,
        };
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = MAGIC.to_vec();
        for s in &self.steps {
            out.push(s.kind as u8 | if s.tied { TIED } else { 0 });
            out.push((s.amount.clamp(0.0, 1.0) * 255.0).round() as u8);
        }
        let level = |v: f32| (v.clamp(-1.0, 1.0) * 127.0).round() as i8 as u8;
        out.extend(self.lane.iter().map(|&v| level(v)));
        out
    }

    /// What `to_bytes` made, or nothing for what it could not have.
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let rest = bytes.strip_prefix(MAGIC)?;
        if rest.len() != 3 * STEPS {
            return None;
        }
        let (steps, lane) = rest.split_at(2 * STEPS);
        let mut p = Pattern::empty();
        for (s, b) in p.steps.iter_mut().zip(steps.chunks_exact(2)) {
            let kind = usize::from(b[0] & !TIED);
            if kind >= KINDS {
                return None;
            }
            *s = Step {
                kind: Kind::at(kind),
                amount: f32::from(b[1]) / 255.0,
                tied: b[0] & TIED != 0,
            };
        }
        for (v, b) in p.lane.iter_mut().zip(lane) {
            *v = (f32::from(*b as i8) / 127.0).max(-1.0);
        }
        Some(p)
    }

    /// The step a slice at step `n` of `count` belongs to: itself, or the one
    /// it is tied to. The first of them is tied to nothing.
    pub fn head(&self, n: usize, count: usize) -> usize {
        let count = count.clamp(1, STEPS);
        (0..=n.min(count - 1))
            .rev()
            .find(|k| !self.steps[*k].tied || *k == 0)
            .unwrap_or(0)
    }

    /// Whether step `n` begins a slice.
    pub fn begins(&self, n: usize) -> bool {
        n == 0 || self.steps.get(n).is_none_or(|s| !s.tied)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pattern_comes_back_from_its_bytes_and_a_damaged_one_does_not() {
        let mut p = Pattern::default();
        p.set(5, Kind::Silence, 0.6);
        p.steps[6].tied = true;
        p.lane[3] = -0.5;
        let bytes = p.to_bytes();
        assert_eq!(bytes.len(), 100);
        let back = Pattern::from_bytes(&bytes).unwrap();
        for (a, b) in back.steps.iter().zip(&p.steps) {
            assert_eq!((a.kind, a.tied), (b.kind, b.tied));
            assert!((a.amount - b.amount).abs() < 0.002);
        }
        assert!((back.lane[3] + 0.5).abs() < 0.004);
        assert_eq!(Pattern::from_bytes(&back.to_bytes()), Some(back));
        assert!(Pattern::from_bytes(&bytes[..99]).is_none());
        assert!(Pattern::from_bytes(b"nonsense").is_none());
        let mut odd = bytes;
        odd[4] = 99;
        assert!(Pattern::from_bytes(&odd).is_none());
    }

    #[test]
    fn a_tied_step_is_part_of_the_one_before() {
        let mut p = Pattern::empty();
        p.steps[0].tied = true;
        p.steps[2].tied = true;
        p.steps[3].tied = true;
        let heads: Vec<usize> = (0..5).map(|n| p.head(n, 16)).collect();
        assert_eq!(heads, [0, 1, 1, 1, 4]);
    }
}
