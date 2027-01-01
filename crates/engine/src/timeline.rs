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
use applause_plugin::{Keys, NoteEvent};

use crate::program::{AutoPoint, ClipPlan, ClipSpec, Event, Span};
use crate::source::Varispeed;

/// The events of a node, and what they have sounding on the way.
#[derive(Clone, Debug)]
pub struct Score {
    pub(crate) events: Arc<[Event]>,
    pub(crate) held: Arc<[Keys]>,
    pub(crate) turned: Turned,
    pub(crate) sorted: bool,
}

impl Score {
    /// Sorted by [`Event::at`]: a program is not built with events that are not.
    pub fn new(events: Vec<Event>) -> Self {
        Self {
            held: held(&events).into(),
            turned: Turned::new(&events),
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

/// The keys that sound after `events`, if `now` did before them.
fn holding(mut now: Keys, events: &[Event]) -> Keys {
    events.iter().for_each(|e| now.hear(&e.ev));
    now
}

/// The keys `events`, which are in order, have sounding before every
/// [`HELD_EVERY`]th of them and at the end.
fn held(events: &[Event]) -> Vec<Keys> {
    let mut out = Vec::with_capacity(events.len() / HELD_EVERY + 2);
    let mut now = Keys::default();
    for some in events.chunks(HELD_EVERY) {
        out.push(now);
        now = holding(now, some);
    }
    out.push(now);
    out
}

/// The keys `events` have sounding at `at`, before anything on it is played,
/// counted from where [`held`] knows them.
pub(crate) fn held_before(events: &[Event], held: &[Keys], at: u64) -> Keys {
    let upto = events.partition_point(|e| e.at < at);
    let from = upto / HELD_EVERY;
    let known = held.get(from).copied().unwrap_or_default();
    holding(known, &events[from * HELD_EVERY..upto])
}

/// Where each controller of a node is said to be, for finding out where they all
/// are in the middle of the song.
#[derive(Clone, Debug)]
pub struct Turned(Arc<[(u32, u32)]>);

/// The most controllers there are to tell of at once, each on each channel.
const TOLD: usize = 256;

impl Turned {
    /// Every event that moves a controller, by which it moves and then by its
    /// place among `events`.
    fn new(events: &[Event]) -> Self {
        let mut all: Vec<_> = (0u32..)
            .zip(events)
            .filter_map(|(i, e)| Some((controller(&e.ev)?, i)))
            .collect();
        all.sort_unstable();
        Self(all.into())
    }

    /// The last word on each controller before `at`, to `tell`, in the order they
    /// were said in. `events` are those this was made of.
    pub(crate) fn before(&self, events: &[Event], at: u64, mut tell: impl FnMut(NoteEvent)) {
        let upto = events.partition_point(|e| e.at < at) as u32;
        let mut last = [0u32; TOLD];
        let mut n = 0;
        let mut left = &self.0[..];
        while let Some(&(which, first)) = left.first() {
            let end = left.partition_point(|(w, _)| *w <= which);
            let said = left[..end].partition_point(|(_, i)| *i < upto);
            if first < upto && n < TOLD {
                last[n] = left[said - 1].1;
                n += 1;
            }
            left = &left[end..];
        }
        last[..n].sort_unstable();
        for i in &last[..n] {
            tell(events[*i as usize].ev.on_frame(0));
        }
    }
}

/// A number for the controller `ev` moves, on the channel it does.
fn controller(ev: &NoteEvent) -> Option<u32> {
    let (kind, channel) = match *ev {
        // From 120 on they are not controllers but orders, given once.
        NoteEvent::Cc { controller, channel, .. } if controller < 120 => {
            (u32::from(controller), channel)
        }
        NoteEvent::PitchBend { channel, .. } => (128, channel),
        NoteEvent::ChannelPressure { channel, .. } => (129, channel),
        NoteEvent::ProgramChange { channel, .. } => (130, channel),
        _ => return None,
    };
    Some(kind << 8 | u32::from(channel))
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
    /// What is heard besides those: see [`crossed`].
    pub(crate) under: Arc<[Span]>,
}

/// How far the fades may be from the length of the overlap for it to be a
/// crossfade: one part in so many of it, and the samples a place is out by for
/// having been counted in ticks.
const NEARLY: (u64, u64) = (50, 4);

/// Where two clips are heard at once: one that goes out over the whole of what
/// they share while the other comes in over the same. Everywhere else the one
/// on top hides the one below, which would be a dip here and nothing gained by
/// it. `spans` are the ones on top; what comes back is the other of the two, in
/// order and never two at a time.
fn crossed(live: &[&ClipSpec], spans: &[Span]) -> Vec<Span> {
    let end = |c: &ClipSpec| c.start.saturating_add(c.len);
    let mut out = Vec::new();
    for (i, a) in live.iter().enumerate().filter(|(_, c)| c.fade_out > 0) {
        for (k, b) in live.iter().enumerate().filter(|(_, c)| c.fade_in > 0) {
            if b.start <= a.start || b.start >= end(a) || end(b) <= end(a) {
                continue;
            }
            let shared = end(a) - b.start;
            let like = |fade: u64| fade.abs_diff(shared) <= shared / NEARLY.0 + NEARLY.1;
            if !like(a.fade_out) || !like(b.fade_in) {
                continue;
            }
            // Nothing else over the two of them.
            let within = |s: &&Span| s.at < end(a) && s.end() > b.start;
            let top = i.max(k) as u32;
            if spans.iter().filter(within).any(|s| s.clip != top) {
                continue;
            }
            let other = if i < k { i } else { k };
            out.push(Span {
                at: b.start,
                len: shared,
                clip: other as u32,
                rel: b.start - live[other].start,
            });
        }
    }
    out.sort_by_key(|s| s.at);
    let mut until = 0;
    out.retain(|s| {
        let free = s.at >= until;
        until = if free { s.end() } else { until };
        free
    });
    out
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

        let under = crossed(&live, &spans);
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
            line: Arc::clone(&c.line),
        };
        Self {
            clips: live.iter().map(plan).collect(),
            spans: spans.into(),
            under: under.into(),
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
            ev: NoteEvent::PitchBend { frame: 0, value: 0, channel: 0 },
        };
        assert!(Score::new(vec![event(1), event(1), event(2)]).sorted);
        assert!(!Score::new(vec![event(2), event(1)]).sorted);
        let at = |at| AutoPoint { at, value: 0.0 };
        assert!(Ride::new(vec![at(1), at(1)]).sorted && !Ride::new(vec![at(2), at(1)]).sorted);
    }
}
