//! **How loud a recording is from one moment to the next**: a line drawn on an audio clip,
//! from point to point in decibels, before everything on the track.
//!
//! The points are moments of the recording itself, in seconds as it was played. So they stay
//! with the word or the note they were drawn at, however the clip is cut, moved, stretched,
//! turned round or had its timing changed, and both halves of a clip that is cut keep the
//! whole line. Before the first and after the last it is level.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

/// The least and the most of a point, in decibels. The least is silence.
pub const LEAST: f32 = -60.0;
pub const MOST: f32 = 24.0;

/// The nearest two points can be to one another, in seconds.
pub const NEAREST: f64 = 0.002;

/// A point of the line.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Level {
    /// Where it is in the recording, in seconds.
    pub at: f64,
    pub db: f32,
}

/// The line, its points in order. With none the recording is as it is.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "Vec<Level>", into = "Vec<Level>")]
pub struct Levels(Arc<[Level]>);

impl From<Vec<Level>> for Levels {
    fn from(points: Vec<Level>) -> Self {
        Self::of(points)
    }
}

impl From<Levels> for Vec<Level> {
    fn from(levels: Levels) -> Self {
        levels.0.to_vec()
    }
}

impl Levels {
    /// These, put in order and within bounds. Of two at one moment the later in the list
    /// counts.
    pub fn of(points: Vec<Level>) -> Self {
        let mut all: Vec<Level> = Vec::with_capacity(points.len());
        let mut points: Vec<Level> =
            points.into_iter().filter(|p| p.at.is_finite() && p.db.is_finite()).collect();
        points.sort_by(|a, b| a.at.total_cmp(&b.at));
        for p in points {
            let p = Level { at: p.at, db: p.db.clamp(LEAST, MOST) };
            match all.last_mut() {
                Some(last) if p.at - last.at < NEAREST => *last = Level { at: last.at, db: p.db },
                _ => all.push(p),
            }
        }
        Self(all.into())
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn points(&self) -> &[Level] {
        &self.0
    }

    /// How much louder or softer it is at a moment, in decibels.
    pub fn db_at(&self, at: f64) -> f32 {
        let next = self.0.partition_point(|p| p.at <= at);
        match (next.checked_sub(1).map(|k| self.0[k]), self.0.get(next)) {
            (None, None) => 0.0,
            (Some(only), None) => only.db,
            (None, Some(only)) => only.db,
            (Some(a), Some(b)) => a.db + (b.db - a.db) * ((at - a.at) / (b.at - a.at)) as f32,
        }
    }

    /// With a point there, in place of any that was.
    pub fn with(&self, at: f64, db: f32) -> Self {
        let mut all = self.without(at).0.to_vec();
        all.push(Level { at, db });
        Self::of(all)
    }

    /// With no point there.
    pub fn without(&self, at: f64) -> Self {
        Self(self.0.iter().filter(|p| (p.at - at).abs() >= NEAREST).copied().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_goes_straight_from_point_to_point_and_is_level_outside() {
        let line = Levels::of(vec![Level { at: 3.0, db: -6.0 }, Level { at: 1.0, db: 2.0 }]);
        let heard = [0.0, 1.0, 2.0, 3.0, 9.0].map(|at| line.db_at(at));
        assert_eq!(heard, [2.0, 2.0, -2.0, -6.0, -6.0]);
        assert_eq!(Levels::default().db_at(1.0), 0.0);
        let line = line.with(2.0, 99.0);
        assert_eq!(line.points()[1], Level { at: 2.0, db: MOST });
        assert_eq!(line.with(2.0, 1.0).points().len(), 3, "one in the place of the other");
        assert_eq!(line.without(2.0).db_at(2.0), -2.0);
        let saved = serde_json::to_string(&line).unwrap();
        assert_eq!(serde_json::from_str::<Levels>(&saved).unwrap(), line);
    }
}
