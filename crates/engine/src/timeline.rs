//! **What is on a node's timeline**, worked out: its events, its clips, and
//! where a lane goes.
//!
//! These are what is long in a [`Program`](crate::Program), and a program is
//! built with every edit, many times a second while something is dragged. So
//! each is a handle on what was worked out once: the next program can have the
//! same one, and whoever compiles a song keeps those of what has not changed.
//! None of them can be written to, and nothing here depends on the rest of the
//! graph.

use std::sync::Arc;

use applause_dsp::db_to_lin;
use applause_plugin::NoteEvent;

use crate::program::{AutoPoint, ClipPlan, ClipSpec, Event, Span};
use crate::source::Varispeed;

/// The events of a node, and what they have sounding on the way.
#[derive(Clone, Debug)]
pub struct Score {
    pub(crate) events: Arc<[Event]>,
    pub(crate) held: Arc<[u128]>,
    pub(crate) sorted: bool,
}

impl Score {
    /// Sorted by [`Event::at`]: a program is not built with events that are not.
    pub fn new(events: Vec<Event>) -> Self {
        Self {
            held: held(&events).into(),
            sorted: events.is_sorted_by_key(|e| e.at),
            events: events.into(),
        }
    }

    pub fn events(&self) -> &[Event] {
        &self.events
    }
}

impl Default for Score {
    fn default() -> Self {
        Self::new(Vec::new())
    }
}

/// From one entry of [`held`] to the next, in events: few enough to go through
/// on the audio thread, and enough that a long song's notes are not all written
/// down twice.
const HELD_EVERY: usize = 64;

/// The pitches that sound after `events`, if `now` did before them.
fn holding(now: u128, events: &[Event]) -> u128 {
    events.iter().fold(now, |now, e| match e.ev {
        NoteEvent::On { pitch, .. } => now | 1 << (pitch & 127),
        NoteEvent::Off { pitch, .. } => now & !(1 << (pitch & 127)),
        _ => now,
    })
}

/// The pitches `events`, which are in order, have sounding before every
/// [`HELD_EVERY`]th of them and at the end, a bit each.
fn held(events: &[Event]) -> Vec<u128> {
    let mut out = Vec::with_capacity(events.len() / HELD_EVERY + 2);
    let mut now = 0;
    for some in events.chunks(HELD_EVERY) {
        out.push(now);
        now = holding(now, some);
    }
    out.push(now);
    out
}

/// The pitches `events` have sounding at `at`, before anything on it is played,
/// counted from where [`held`] knows them.
pub(crate) fn held_before(events: &[Event], held: &[u128], at: u64) -> u128 {
    let upto = events.partition_point(|e| e.at < at);
    let from = upto / HELD_EVERY;
    let known = held.get(from).copied().unwrap_or(0);
    holding(known, &events[from * HELD_EVERY..upto])
}

/// The corners of an automation lane, and where it is on the move.
#[derive(Clone, Debug)]
pub struct Ride {
    pub(crate) points: Arc<[AutoPoint]>,
    pub(crate) moving: Arc<[(u64, u64)]>,
    pub(crate) sorted: bool,
}

impl Ride {
    /// Sorted by [`AutoPoint::at`]: a program is not built with corners that are
    /// not.
    pub fn new(points: Vec<AutoPoint>) -> Self {
        Self {
            moving: moving(&points).into(),
            sorted: points.is_sorted_by_key(|p| p.at),
            points: points.into(),
        }
    }

    pub fn points(&self) -> &[AutoPoint] {
        &self.points
    }
}

/// Where a lane's value is changing: `(from, to)` in samples for every
/// stretch between two corners that differ, and `(at, at)` for a step. Those
/// that meet are one.
fn moving(points: &[AutoPoint]) -> Vec<(u64, u64)> {
    let mut out: Vec<(u64, u64)> = Vec::new();
    for w in points.windows(2) {
        if w[0].value == w[1].value {
            continue;
        }
        match out.last_mut() {
            Some(last) if last.1 == w[0].at => last.1 = w[1].at,
            _ => out.push((w[0].at, w[1].at)),
        }
    }
    out
}

/// Clips laid over one another: each of them, and which is heard where.
#[derive(Clone, Debug)]
pub struct Layout {
    pub(crate) clips: Arc<[ClipPlan]>,
    pub(crate) spans: Arc<[Span]>,
}

impl Layout {
    /// Flatten a stack of clips, the lowest first, into spans that do not
    /// overlap, topmost wins.
    ///
    /// The stack is the arrangement the user edited; the spans are what the block
    /// executor can walk without deciding anything. Muted and empty clips are
    /// dropped first, so a clip beneath a muted one shows through — mute means "as
    /// though it were not there", which is the only reading under which stacking
    /// and muting compose.
    ///
    /// Quadratic in the clip count (a scan per boundary), which for a few
    /// hundred clips a track is tens of thousands of comparisons.
    pub fn new(specs: &[ClipSpec]) -> Self {
        let live: Vec<&ClipSpec> = specs.iter().filter(|c| !c.muted && c.len > 0).collect();

        // Every position where the winner could change is the start or the end of
        // some clip, so those are the only boundaries worth considering.
        let mut edges: Vec<u64> = Vec::with_capacity(live.len() * 2);
        for c in &live {
            edges.push(c.start);
            edges.push(c.start.saturating_add(c.len));
        }
        edges.sort_unstable();
        edges.dedup();

        let mut spans: Vec<Span> = Vec::new();
        for w in edges.windows(2) {
            let (a, b) = (w[0], w[1]);
            // Topmost covering clip wins — `rposition`, because the stack is
            // bottom-first.
            let Some(k) = live
                .iter()
                .rposition(|c| c.start <= a && a < c.start.saturating_add(c.len))
            else {
                continue; // a gap between clips
            };
            let rel = a - live[k].start;
            // A boundary introduced by some *other* clip that then didn't win
            // leaves two spans of the same clip meeting flush. Merging them keeps
            // the list as short as the arrangement allows, which is what the
            // per-block binary search searches.
            if let Some(prev) = spans.last_mut() {
                if prev.clip == k as u32 && prev.end() == a && prev.rel + prev.len == rel {
                    prev.len += b - a;
                    continue;
                }
            }
            spans.push(Span {
                at: a,
                len: b - a,
                clip: k as u32,
                rel,
            });
        }

        let plan = |c: &&ClipSpec| ClipPlan {
            source: Arc::clone(&c.source),
            len: c.len,
            offset: c.offset,
            gain: db_to_lin(c.gain_db),
            fade_in: c.fade_in,
            fade_out: c.fade_out,
            rate: c.rate,
            varispeed: ((c.rate - 1.0).abs() >= 1e-9).then(|| Varispeed::new(c.rate, c.care)),
            reversed: c.reversed,
        };
        Self {
            clips: live.iter().map(plan).collect(),
            spans: spans.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn where_a_lane_moves_is_one_stretch_for_as_long_as_it_does() {
        let at = |at: u64, value: f64| AutoPoint { at, value };
        let points = [
            at(0, 1.0),
            at(10, 2.0),
            at(20, 3.0),
            at(30, 3.0),
            at(40, 1.0),
        ];
        assert_eq!(moving(&points), [(0, 20), (30, 40)]);
        // A step on its own, and one that a ramp runs into.
        let steps = [at(5, 0.0), at(5, 1.0), at(9, 1.0), at(12, 2.0), at(12, 0.0)];
        assert_eq!(moving(&steps), [(5, 5), (9, 12)]);
        assert!(moving(&points[2..4]).is_empty());
    }

    #[test]
    fn what_is_out_of_order_says_so() {
        let event = |at| Event {
            at,
            ev: NoteEvent::PitchBend { frame: 0, value: 0 },
        };
        assert!(Score::new(vec![event(1), event(1), event(2)]).sorted);
        assert!(!Score::new(vec![event(2), event(1)]).sorted);
        let at = |at| AutoPoint { at, value: 0.0 };
        assert!(Ride::new(vec![at(1), at(1)]).sorted && !Ride::new(vec![at(2), at(1)]).sorted);
    }
}
