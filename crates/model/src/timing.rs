//! **When what is in a recording is heard**, where that is not as it was played: a hit
//! that came late brought back to the beat, and what lies about it stretched to fit.
//!
//! Some places in the recording are held ([`Held`]): each is a moment in it, and the
//! moment it is heard at. Between two of them the recording is stretched evenly, before
//! the first and after the last it goes by as it was played. Both moments are in seconds
//! of the recording, as if the clip played it at its own speed: what that makes is a
//! recording like any other, and where a clip reads in it, how fast, and which way round,
//! is what it was. So a clip that is cut, stretched or moved needs nothing done to this.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

/// The nearest two places can be to one another, in seconds.
pub const NEAREST: f64 = 0.002;

/// One moment of a recording, and when it is heard.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Held {
    /// Where it is in the recording, in seconds.
    pub at: f64,
    /// When it is heard, counted from where the recording would begin.
    pub to: f64,
}

/// What is held of a recording, in order. With nothing held it is as it was played.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "Vec<Held>", into = "Vec<Held>")]
pub struct Timing(Arc<[Held]>);

impl From<Vec<Held>> for Timing {
    fn from(held: Vec<Held>) -> Self {
        Self::of(held)
    }
}

impl From<Timing> for Vec<Held> {
    fn from(timing: Timing) -> Self {
        timing.0.to_vec()
    }
}

impl Timing {
    /// From places in any order. One that is not a number, or that is not after the one
    /// before it both in the recording and when it is heard, is left out.
    pub fn of(mut held: Vec<Held>) -> Self {
        held.retain(|h| h.at.is_finite() && h.to.is_finite());
        held.sort_by(|a, b| a.at.total_cmp(&b.at));
        let mut kept: Vec<Held> = Vec::with_capacity(held.len());
        for h in held {
            let after = |last: &Held| h.at - last.at >= NEAREST && h.to - last.to >= NEAREST;
            if kept.last().is_none_or(after) {
                kept.push(h);
            }
        }
        Self(kept.into())
    }

    pub fn held(&self) -> &[Held] {
        &self.0
    }

    /// Whether nothing is held.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Whether everything is heard when it was played.
    pub fn is_plain(&self) -> bool {
        self.0.iter().all(|h| h.at == h.to)
    }

    /// When the moment `at` of the recording is heard.
    pub fn heard(&self, at: f64) -> f64 {
        self.across(at, |h| (h.at, h.to))
    }

    /// Which moment of the recording is heard at `to`.
    pub fn played(&self, to: f64) -> f64 {
        self.across(to, |h| (h.to, h.at))
    }

    fn across(&self, x: f64, way: impl Fn(&Held) -> (f64, f64)) -> f64 {
        let next = self.0.partition_point(|h| way(h).0 <= x);
        let by = |h: &Held| x + way(h).1 - way(h).0;
        match (next.checked_sub(1).map(|i| &self.0[i]), self.0.get(next)) {
            (Some(a), Some(b)) => {
                let ((a, from), (b, to)) = (way(a), way(b));
                from + (x - a) / (b - a) * (to - from)
            }
            (Some(one), None) | (None, Some(one)) => by(one),
            (None, None) => x,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(at: f64, to: f64) -> Held {
        Held { at, to }
    }

    #[test]
    fn between_two_places_it_is_stretched_and_outside_them_it_is_only_moved() {
        let t = Timing::of(vec![held(1.0, 1.5), held(3.0, 2.5)]);
        for (at, to) in [(0.0, 0.5), (1.0, 1.5), (2.0, 2.0), (3.0, 2.5), (4.0, 3.5)] {
            assert_eq!(t.heard(at), to);
            assert_eq!(t.played(to), at);
        }
        assert!(!t.is_plain());
        assert_eq!(Timing::default().heard(3.0), 3.0);
        assert!(Timing::default().is_plain());
    }

    #[test]
    fn nothing_is_ever_heard_backwards() {
        let t = Timing::of(vec![
            held(2.0, 2.0),
            held(1.0, 1.0),
            held(1.5, 0.5),
            held(f64::NAN, 1.0),
            held(2.0005, 2.5),
        ]);
        assert_eq!(t.held(), [held(1.0, 1.0), held(2.0, 2.0)]);
    }

    #[test]
    fn it_is_written_as_what_is_held() {
        let t = Timing::of(vec![held(1.0, 1.25)]);
        let text = serde_json::to_string(&t).unwrap();
        assert_eq!(text, r#"[{"at":1.0,"to":1.25}]"#);
        assert_eq!(serde_json::from_str::<Timing>(&text).unwrap(), t);
    }
}
