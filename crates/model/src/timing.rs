//! **When what is in a recording is heard**, where that is not as it was played: a hit
//! that came late brought back to the beat, and what lies about it stretched to fit.
//!
//! Some places in the recording are held ([`Held`]): each is a moment in it, and the
//! moment it is heard at. Between two of them the recording is stretched evenly, before
//! the first and after the last it goes by as it was played. Both moments are in seconds
//! of the recording, as if the clip played it at its own speed: what that makes is a
//! recording like any other, and where a clip reads in it, how fast, and which way round,
//! is what it was. So a clip that is cut, stretched or moved needs nothing done to this.
//!
//! **And at what pitch**, for the notes of a voice that were moved or steadied
//! ([`Sung`]): they belong to the recording as well, so they go where the rest goes.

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

/// The furthest a note is moved, in semitones.
pub const FURTHEST: f32 = 24.0;

/// A note of a recording that is sung otherwise than it was.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sung {
    /// From when to when in the recording, in seconds.
    pub from: f64,
    pub to: f64,
    /// Semitones up or down.
    pub by: f32,
    /// How much of its wavering is taken out, 0 to 1.
    #[serde(default)]
    pub steady: f32,
}

/// What is held of a recording, and the notes of it that are changed, both in order.
/// With none of either it is as it was played.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "Written", into = "Written")]
pub struct Timing {
    held: Arc<[Held]>,
    sung: Arc<[Sung]>,
}

/// How it is saved: only what is held, as it always was, where no note is changed.
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Written {
    Held(Vec<Held>),
    Both { held: Vec<Held>, sung: Vec<Sung> },
}

impl From<Written> for Timing {
    fn from(written: Written) -> Self {
        match written {
            Written::Held(held) => Self::of(held),
            Written::Both { held, sung } => Self::of(held).singing(sung),
        }
    }
}

impl From<Timing> for Written {
    fn from(timing: Timing) -> Self {
        let held = timing.held.to_vec();
        match timing.sung.is_empty() {
            true => Self::Held(held),
            false => Self::Both { held, sung: timing.sung.to_vec() },
        }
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
        Self { held: kept.into(), sung: Arc::default() }
    }

    /// The same, with these notes changed and no others. One that is changed in nothing,
    /// or that is not a note, is left out, and none begins before the last one is over.
    pub fn singing(self, mut sung: Vec<Sung>) -> Self {
        sung.retain(|s| [s.from, s.to, s.by.into(), s.steady.into()].iter().all(|x| x.is_finite()));
        sung.sort_by(|a, b| a.from.total_cmp(&b.from));
        let mut kept: Vec<Sung> = Vec::with_capacity(sung.len());
        for mut s in sung {
            s.from = kept.last().map_or(s.from, |last| s.from.max(last.to));
            (s.by, s.steady) = (s.by.clamp(-FURTHEST, FURTHEST), s.steady.clamp(0.0, 1.0));
            if s.to - s.from >= NEAREST && (s.by != 0.0 || s.steady != 0.0) {
                kept.push(s);
            }
        }
        Self { sung: kept.into(), ..self }
    }

    /// Other moments held, and the same notes changed.
    pub fn holding(&self, held: Vec<Held>) -> Self {
        Self { sung: Arc::clone(&self.sung), ..Self::of(held) }
    }

    /// The notes that are changed.
    pub fn sung(&self) -> &[Sung] {
        &self.sung
    }

    pub fn held(&self) -> &[Held] {
        &self.held
    }

    /// Whether nothing is held and no note changed.
    pub fn is_empty(&self) -> bool {
        self.held.is_empty() && self.sung.is_empty()
    }

    /// Whether the recording is heard just as it was played.
    pub fn is_plain(&self) -> bool {
        self.in_time() && self.sung.is_empty()
    }

    /// Whether everything is heard when it was played.
    pub fn in_time(&self) -> bool {
        self.held.iter().all(|h| h.at == h.to)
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
        let next = self.held.partition_point(|h| way(h).0 <= x);
        let by = |h: &Held| x + way(h).1 - way(h).0;
        match (next.checked_sub(1).map(|i| &self.held[i]), self.held.get(next)) {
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

    #[test]
    fn the_notes_that_are_changed_are_in_order_and_go_along() {
        let s = |from, to, by, steady| Sung { from, to, by, steady };
        let notes = vec![s(2.0, 3.0, 1.0, 0.0), s(0.0, 1.0, 0.0, 0.0), s(1.0, 2.5, 90.0, -1.0)];
        let t = Timing::default().singing(notes);
        assert_eq!(t.sung(), [s(1.0, 2.5, FURTHEST, 0.0), s(2.5, 3.0, 1.0, 0.0)]);
        assert!(t.in_time() && !t.is_plain() && !t.is_empty());
        let moved = t.holding(vec![held(1.0, 1.25)]);
        assert_eq!(moved.sung(), t.sung());
        let text = serde_json::to_string(&moved).unwrap();
        assert_eq!(serde_json::from_str::<Timing>(&text).unwrap(), moved);
    }
}
