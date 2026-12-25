//! **Breakpoint curves** — a value as a function of musical time.
//!
//! The foundation under automation lanes. A curve is a piecewise function
//! defined by a sorted list of [`Breakpoint`]s, each carrying the [`Interp`] that
//! shapes the segment *starting* at it.
//!
//! # Positions are integers
//!
//! [`MusicalTime`] is an integer: it is always finite, `Ord` is a total order,
//! and "at most one point per position" is enforced by exact equality. No NaN
//! guards, no `total_cmp`, no zero-width segments.
//!
//! Evaluation clamps outside the range and holds, lerps or bends within, which
//! makes a curve *sampled* rather than *consumed* — the engine can locate into
//! the middle of one for free.
//!
//! # Segments have a shape
//!
//! A segment is flat ([`Interp::Hold`]), a line ([`Interp::Linear`]) or an S
//! ([`Interp::Smooth`]), and a breakpoint's `tension` bends the last two: a
//! line into an exponential that starts slow or starts fast, an S into a
//! steeper or a shallower one. [`shape`] is the one statement of what each
//! looks like; a lane's painter, the compiler and [`BreakpointCurve::value_at`]
//! all ask it.
//!
//! Off the audio thread: editing allocates and re-sorts. The engine samples an
//! immutable compiled copy, never this.

use serde::{Deserialize, Serialize};

use applause_time::MusicalTime;

/// How the segment **starting** at a breakpoint reaches the next one.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, Serialize, Deserialize)]
pub enum Interp {
    /// Hold this breakpoint's value flat until the next breakpoint.
    Hold,
    /// Ramp from this breakpoint's value to the next one's: a straight line
    /// with no tension, an exponential bend with some.
    #[default]
    Linear,
    /// An S: leaves this breakpoint level, arrives at the next one level.
    Smooth,
}

/// How far a bend can go. At ±1 a `Linear` segment's midpoint is within a
/// hundredth of one of its ends, which is as square as a curve can usefully
/// get before it should be a [`Interp::Hold`].
const BEND: f64 = 9.2;

/// How far along its **values** a segment is, a fraction `u` of the way along
/// its **time**. `0 → 0` and `1 → 1` whatever the shape; `u` is clamped.
///
/// * `Hold` is 0 until the end.
/// * `Linear` is `u`, bent by `tension` into `(e^(k·u) − 1) / (e^k − 1)`:
///   positive tension starts slow and ends fast (the shape of a filter opening
///   or a riser), negative starts fast and settles (a decay, a duck's
///   recovery).
/// * `Smooth` is `u^p / (u^p + (1−u)^p)` with `p = 2` at rest, steeper with
///   positive tension and, below zero, bulging the other way.
pub fn shape(interp: Interp, tension: f64, u: f64) -> f64 {
    let u = u.clamp(0.0, 1.0);
    let tension = if tension.is_finite() {
        tension.clamp(-1.0, 1.0)
    } else {
        0.0
    };
    match interp {
        Interp::Hold => {
            if u >= 1.0 {
                1.0
            } else {
                0.0
            }
        }
        Interp::Linear => {
            let k = tension * BEND;
            if k.abs() < 1e-6 {
                u
            } else {
                (k * u).exp_m1() / k.exp_m1()
            }
        }
        Interp::Smooth => {
            let p = 2.0 * 4f64.powf(tension);
            let (a, b) = (u.powf(p), (1.0 - u).powf(p));
            if a + b <= 0.0 {
                u
            } else {
                a / (a + b)
            }
        }
    }
}

/// The tension that puts a `Linear` segment's midpoint a fraction `mid` of the
/// way from its first value to its second: what dragging the middle of a
/// segment asks for. `0.5` is a straight line.
pub fn tension_for_midpoint(mid: f64) -> f64 {
    let m = mid.clamp(1e-4, 1.0 - 1e-4);
    // shape(0.5) = 1 / (1 + e^(k/2)), solved for k.
    let k = 2.0 * (1.0 / m - 1.0).ln();
    (k / BEND).clamp(-1.0, 1.0)
}

/// One automation breakpoint: a value pinned at a position, plus the
/// interpolation used to reach the *following* breakpoint.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Breakpoint {
    /// Position on the musical timeline.
    pub at: MusicalTime,
    /// The automated value here.
    pub value: f64,
    /// How the segment from here to the next breakpoint is shaped.
    pub interp: Interp,
    /// How far that segment is bent, −1…1 — see [`shape`]. Zero in every file
    /// written before segments could bend, and left out of a file when zero.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub tension: f64,
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

impl Breakpoint {
    pub fn new(at: MusicalTime, value: f64, interp: Interp) -> Self {
        Self {
            at,
            value,
            interp,
            tension: 0.0,
        }
    }

    /// The same point with its segment bent.
    pub fn bent(mut self, tension: f64) -> Self {
        self.tension = if tension.is_finite() {
            tension.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        self
    }

    /// The value a fraction `u` of the way to `next`.
    pub fn toward(&self, next: &Breakpoint, u: f64) -> f64 {
        self.value + (next.value - self.value) * shape(self.interp, self.tension, u)
    }
}

/// A piecewise automation curve: breakpoints kept sorted by position, with a
/// `default` used when the curve is empty.
///
/// Invariants, upheld by every mutator and now checkable by inspection:
/// `points` is sorted ascending and holds at most one breakpoint per position.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BreakpointCurve {
    /// Sorted ascending; at most one point per position. Private so the
    /// invariant cannot be broken from outside.
    points: Vec<Breakpoint>,
    /// What [`value_at`](Self::value_at) returns when `points` is empty.
    default: f64,
}

impl BreakpointCurve {
    /// An empty curve, evaluating to `default` everywhere until a breakpoint is
    /// added.
    pub fn new(default: f64) -> Self {
        Self {
            points: Vec::new(),
            default,
        }
    }

    /// A curve that is `value` everywhere.
    ///
    /// Encoded as an *empty* curve whose `default == value`, not as a single
    /// point at position 0: a lone point clamps to its value on both sides, so
    /// the two evaluate identically and this is the cheaper of them. The first
    /// [`set`](Self::set) turns it into a genuine breakpoint curve.
    pub fn constant(value: f64) -> Self {
        Self::new(value)
    }

    /// The breakpoints, sorted ascending.
    pub fn points(&self) -> &[Breakpoint] {
        &self.points
    }

    /// The value used when the curve is empty.
    pub fn default_value(&self) -> f64 {
        self.default
    }

    /// Whether a breakpoint sits exactly at `at`.
    pub fn has_point(&self, at: MusicalTime) -> bool {
        self.points.binary_search_by_key(&at, |p| p.at).is_ok()
    }

    /// The breakpoint at exactly `at`, if there is one.
    pub fn point_at(&self, at: MusicalTime) -> Option<Breakpoint> {
        self.points
            .binary_search_by_key(&at, |p| p.at)
            .ok()
            .map(|i| self.points[i])
    }

    /// Insert a breakpoint, replacing any existing one at the same position, and
    /// keep `points` sorted. Returns the index the point landed at.
    pub fn set(&mut self, at: MusicalTime, value: f64, interp: Interp) -> usize {
        self.put(Breakpoint::new(at, value, interp))
    }

    /// [`set`](Self::set), for a point that may carry a bend.
    pub fn put(&mut self, bp: Breakpoint) -> usize {
        let at = bp.at;
        match self.points.binary_search_by_key(&at, |p| p.at) {
            // Exact match: replace in place, length unchanged.
            Ok(i) => {
                self.points[i] = bp;
                i
            }
            // Nothing here: `i` is the sorted insertion position.
            Err(i) => {
                self.points.insert(i, bp);
                i
            }
        }
    }

    /// Remove the breakpoint at exactly `at`, returning whether one was there.
    pub fn remove_at(&mut self, at: MusicalTime) -> bool {
        match self.points.binary_search_by_key(&at, |p| p.at) {
            Ok(i) => {
                self.points.remove(i);
                true
            }
            Err(_) => false,
        }
    }

    /// Remove every breakpoint (the curve falls back to `default`).
    pub fn clear(&mut self) {
        self.points.clear();
    }

    /// The breakpoints at `from..=to`, in order. Empty for a span that runs
    /// backwards.
    pub fn between(&self, from: MusicalTime, to: MusicalTime) -> &[Breakpoint] {
        let a = self.points.partition_point(|p| p.at < from);
        let b = self.points.partition_point(|p| p.at <= to);
        &self.points[a..b.max(a)]
    }

    /// Remove every breakpoint at `from..=to`, returning how many went.
    pub fn remove_between(&mut self, from: MusicalTime, to: MusicalTime) -> usize {
        let a = self.points.partition_point(|p| p.at < from);
        let b = self.points.partition_point(|p| p.at <= to).max(a);
        self.points.drain(a..b);
        b - a
    }

    /// Put a breakpoint at `at` holding what the curve reads there, **without
    /// changing what it reads anywhere**: a held stretch is cut into two held
    /// ones and a bent line into two bent lines that trace the same curve. (An
    /// S is cut into two bends through its own halves' midpoints, which is as
    /// near as two segments come to one S.)
    ///
    /// This is what lets one side of a position be rewritten and the other
    /// left alone. Returns whether a point was added: not on an empty curve,
    /// which reads its default and has no shape to keep, and not where a point
    /// already is.
    pub fn pin(&mut self, at: MusicalTime) -> bool {
        if self.points.is_empty() || self.has_point(at) {
            return false;
        }
        let v = self.value_at(at);
        let i = self.points.partition_point(|p| p.at <= at);
        if i == 0 || i >= self.points.len() {
            // Before the first point or past the last, where the curve is flat.
            self.put(Breakpoint::new(at, v, Interp::Linear));
            return true;
        }
        let (a, b) = (self.points[i - 1], self.points[i]);
        let span = (b.at - a.at).0 as f64;
        let u0 = (at - a.at).0 as f64 / span;
        let pin = match a.interp {
            Interp::Hold => Breakpoint::new(at, a.value, Interp::Hold),
            // e^(k·u) cut anywhere is still e^(k′·u): each part keeps the
            // share of the bend that its share of the time had.
            Interp::Linear => {
                self.points[i - 1].tension = a.tension * u0;
                Breakpoint::new(at, v, Interp::Linear).bent(a.tension * (1.0 - u0))
            }
            Interp::Smooth => {
                let mid = |from: f64, to: f64, lo: f64, hi: f64| {
                    let m = a.toward(&b, (from + to) * 0.5);
                    if (hi - lo).abs() < 1e-12 {
                        0.0
                    } else {
                        tension_for_midpoint((m - lo) / (hi - lo))
                    }
                };
                self.points[i - 1].interp = Interp::Linear;
                self.points[i - 1].tension = mid(0.0, u0, a.value, v);
                Breakpoint::new(at, v, Interp::Linear).bent(mid(u0, 1.0, v, b.value))
            }
        };
        self.points.insert(i, pin);
        true
    }

    /// Replace what is at `from..=to` with `points`, **leaving what the curve
    /// reads before `from` and after `to` as it was.**
    ///
    /// `rest` is what the curve is taken to read while it has no points: a
    /// lane with nothing on it leaves its control where the hand put it, and
    /// only the caller knows where that is.
    ///
    /// The values either side are held by a point one tick outside the span,
    /// since two points cannot share a position; one that turns out to lie on
    /// the line through its neighbours is taken out again, so a ride that
    /// starts where the curve already was leaves no seam. `points` outside the
    /// span are ignored. With no `points` the span is emptied and joined by a
    /// line.
    pub fn overwrite(
        &mut self,
        from: MusicalTime,
        to: MusicalTime,
        points: &[Breakpoint],
        rest: f64,
    ) {
        if to < from {
            return;
        }
        let (before, after) = (MusicalTime(from.0 - 1), MusicalTime(to.0 + 1));
        let was_empty = self.points.is_empty();
        let read = |c: &Self, at: MusicalTime| match was_empty {
            true => rest,
            false => c.value_at(at),
        };
        let (left, right) = (read(self, before), read(self, after));
        let has_left = self.points.first().is_some_and(|p| p.at <= before);
        let has_right = self.points.last().is_some_and(|p| p.at >= after);
        if has_left {
            self.pin(before);
        }
        if has_right {
            self.pin(after);
        }
        self.remove_between(from, to);
        for bp in points.iter().filter(|p| p.at >= from && p.at <= to) {
            self.put(*bp);
        }
        let inner = self.between(from, to);
        let (first, last) = (inner.first().copied(), inner.last().copied());

        // The left edge. A point is already there when the curve had points
        // before the span; otherwise the curve was flat, and stays flat up to
        // the span only if something says so.
        if has_left {
            if let Some(i) = self.index_of(before) {
                // It starts a segment one tick long, or a glide into the
                // first new point: a line either way.
                self.points[i].interp = Interp::Linear;
                self.points[i].tension = 0.0;
                self.drop_if_on_the_line(before);
            }
        } else if let Some(first) = first {
            if from > MusicalTime::ZERO && differs(first.value, left) {
                self.put(Breakpoint::new(before, left, Interp::Linear));
            }
        }
        if has_right {
            self.drop_if_on_the_line(after);
        } else if let Some(last) = last {
            if differs(last.value, right) {
                self.put(Breakpoint::new(after, right, Interp::Linear));
            }
        }
    }

    fn index_of(&self, at: MusicalTime) -> Option<usize> {
        self.points.binary_search_by_key(&at, |p| p.at).ok()
    }

    /// Take out the point at `at` if the straight line through its neighbours
    /// already passes through it.
    fn drop_if_on_the_line(&mut self, at: MusicalTime) {
        let Some(i) = self.index_of(at) else { return };
        if i == 0 || i + 1 >= self.points.len() {
            return;
        }
        let (a, p, b) = (self.points[i - 1], self.points[i], self.points[i + 1]);
        let straight = |bp: &Breakpoint| bp.interp == Interp::Linear && bp.tension == 0.0;
        if !straight(&a) || !straight(&p) {
            return;
        }
        let u = (p.at - a.at).0 as f64 / (b.at - a.at).0 as f64;
        if !differs(a.value + (b.value - a.value) * u, p.value) {
            self.points.remove(i);
        }
    }

    /// The segment a position falls in: the breakpoint at or before it and the
    /// one after, when it is strictly between two.
    pub fn segment_at(&self, at: MusicalTime) -> Option<(Breakpoint, Breakpoint)> {
        let i = self.points.partition_point(|p| p.at <= at);
        if i == 0 || i >= self.points.len() {
            return None;
        }
        Some((self.points[i - 1], self.points[i]))
    }

    /// The interpolated value at `at`:
    ///
    /// - empty curve → `default`;
    /// - before the first point → the first point's value;
    /// - after the last point → the last point's value;
    /// - exactly on a point → that point's value;
    /// - between left point `a` and right point `b`: [`Interp::Hold`] holds
    ///   `a.value` across the segment, and the others go from one to the other
    ///   as [`shape`] says, by `(at - a.at) / (b.at - a.at)`.
    ///
    /// Total: every position has an answer, including negative ones.
    pub fn value_at(&self, at: MusicalTime) -> f64 {
        let pts = &self.points;
        match pts.len() {
            0 => return self.default,
            // A lone point is constant everywhere.
            1 => return pts[0].value,
            _ => {}
        }

        let last = pts.len() - 1;
        // Clamp outside the spanned range; the `<=`/`>=` also catch a query
        // exactly on the first or last point.
        if at <= pts[0].at {
            return pts[0].value;
        }
        if at >= pts[last].at {
            return pts[last].value;
        }

        // Strictly inside: `a` is the last point at or before `at`, so it always
        // has a right neighbour.
        let a_idx = self.points.partition_point(|p| p.at <= at) - 1;
        let a = &pts[a_idx];
        let b = &pts[a_idx + 1];

        // Landing exactly on an interior breakpoint returns its value whatever
        // the interpolation.
        if at == a.at {
            return a.value;
        }

        match a.interp {
            Interp::Hold => a.value,
            Interp::Linear if a.tension == 0.0 => {
                // Distinct points cannot share a position (invariant), and `at`
                // is strictly between them, so the span is at least 1 tick.
                let span = (b.at - a.at).0 as f64;
                let t = (at - a.at).0 as f64 / span;
                a.value + (b.value - a.value) * t
            }
            _ => {
                let span = (b.at - a.at).0 as f64;
                a.toward(b, (at - a.at).0 as f64 / span)
            }
        }
    }
}

/// Whether two automation values are different values. They are continuous —
/// a dB, a pan, a hertz — so an exact comparison would call the two ends of
/// one sum different.
pub fn differs(a: f64, b: f64) -> bool {
    (a - b).abs() > 1e-9 * (1.0 + a.abs().max(b.abs()))
}

/// Thin a dense `(position, value)` sample sequence with the Ramer–Douglas–
/// Peucker algorithm, keeping only the points needed to reproduce the curve
/// within `epsilon` of **value** deviation.
///
/// This is what a live automation pass is reduced to before it is written out as
/// breakpoints: a fader move sampled every block is thousands of points, and the
/// shape a person actually made is a handful.
///
/// The metric is the *vertical* (value) distance from the chord, not the
/// geometric perpendicular: positions and values are different units, and what
/// matters is the value error at each position. The first and last samples are
/// always kept, so a straight ramp collapses to its two endpoints, a plateau to
/// two points, and a corner keeps the corner. Input is assumed ordered;
/// `epsilon <= 0` keeps everything. Iterative, so a long pass cannot overflow
/// the stack.
pub fn thin_rdp(points: &[(MusicalTime, f64)], epsilon: f64) -> Vec<(MusicalTime, f64)> {
    let n = points.len();
    if n <= 2 || epsilon <= 0.0 {
        return points.to_vec();
    }
    // `keep[i]` marks a retained sample. Endpoints are always kept.
    let mut keep = vec![false; n];
    keep[0] = true;
    keep[n - 1] = true;
    // Each stack entry is a segment `[lo, hi]` (inclusive) still to split.
    let mut stack = vec![(0usize, n - 1)];
    while let Some((lo, hi)) = stack.pop() {
        if hi <= lo + 1 {
            continue; // no interior point between the endpoints
        }
        let (ax, ay) = points[lo];
        let (bx, by) = points[hi];
        let dx = (bx - ax).0 as f64;
        let mut max_dev = 0.0;
        let mut max_i = lo;
        for (offset, &(px, py)) in points[lo + 1..hi].iter().enumerate() {
            // Chord value at this position (a zero-width chord is flat at `ay`).
            let chord = if dx != 0.0 {
                ay + (by - ay) * (px - ax).0 as f64 / dx
            } else {
                ay
            };
            let dev = (py - chord).abs();
            if dev > max_dev {
                max_dev = dev;
                max_i = lo + 1 + offset;
            }
        }
        if max_dev > epsilon {
            keep[max_i] = true;
            stack.push((lo, max_i));
            stack.push((max_i, hi));
        }
    }
    points
        .iter()
        .zip(keep)
        .filter_map(|(p, k)| k.then_some(*p))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-9, "expected {b}, got {a}");
    }

    fn t(beats: i64) -> MusicalTime {
        MusicalTime::BEAT * beats
    }

    /// Build a curve from `(beat, value, interp)` triples.
    fn curve(default: f64, pts: &[(i64, f64, Interp)]) -> BreakpointCurve {
        let mut c = BreakpointCurve::new(default);
        for &(beat, value, interp) in pts {
            c.set(t(beat), value, interp);
        }
        c
    }

    #[test]
    fn an_empty_curve_is_its_default_everywhere() {
        let c = BreakpointCurve::new(0.25);
        assert!(c.points().is_empty());
        for at in [t(-100), MusicalTime::ZERO, t(7), MusicalTime(1_000_000)] {
            approx(c.value_at(at), 0.25);
        }
    }

    #[test]
    fn constant_is_stored_as_empty_with_a_default() {
        let c = BreakpointCurve::constant(0.7);
        assert!(
            c.points().is_empty(),
            "the documented cheaper encoding of the two"
        );
        approx(c.value_at(t(5)), 0.7);
    }

    #[test]
    fn a_lone_point_is_constant_on_both_sides() {
        let c = curve(0.0, &[(4, 0.9, Interp::Linear)]);
        approx(c.value_at(t(0)), 0.9);
        approx(c.value_at(t(4)), 0.9);
        approx(c.value_at(t(400)), 0.9);
    }

    #[test]
    fn linear_lerps_and_hold_steps() {
        let ramp = curve(0.0, &[(0, 0.0, Interp::Linear), (4, 1.0, Interp::Linear)]);
        approx(ramp.value_at(t(2)), 0.5);
        // An eighth-note past beat 1 — the kind of off-grid position an f64
        // curve could only answer approximately.
        approx(
            ramp.value_at(MusicalTime::BEAT + MusicalTime::note(8)),
            0.375,
        );

        let step = curve(0.0, &[(0, 0.0, Interp::Hold), (4, 1.0, Interp::Linear)]);
        approx(step.value_at(t(2)), 0.0);
        approx(step.value_at(t(4)), 1.0);
    }

    #[test]
    fn the_curve_clamps_outside_its_span() {
        let c = curve(0.0, &[(4, 0.2, Interp::Linear), (8, 0.8, Interp::Linear)]);
        approx(c.value_at(t(-9)), 0.2);
        approx(c.value_at(t(0)), 0.2);
        approx(c.value_at(t(99)), 0.8);
    }

    #[test]
    fn set_upserts_by_position_and_keeps_the_list_sorted() {
        let mut c = curve(0.0, &[(8, 1.0, Interp::Linear), (2, 2.0, Interp::Linear)]);
        assert_eq!(
            c.points().iter().map(|p| p.at).collect::<Vec<_>>(),
            vec![t(2), t(8)]
        );
        c.set(t(2), 9.0, Interp::Hold);
        assert_eq!(
            c.points().len(),
            2,
            "same position replaces rather than appends"
        );
        assert_eq!(c.point_at(t(2)).unwrap().value, 9.0);
    }

    #[test]
    fn remove_reports_whether_a_point_was_there() {
        let mut c = curve(0.0, &[(2, 1.0, Interp::Linear)]);
        assert!(c.remove_at(t(2)));
        assert!(
            !c.remove_at(t(2)),
            "removing the same position twice finds nothing"
        );
        assert!(c.points().is_empty());
    }

    /// The invariant ticks make cheap: no epsilon decides whether two authored
    /// positions are "the same". A sixteenth-note grid is exact, so sixteen
    /// sixteenths in a bar are sixteen distinct points and never seventeen.
    #[test]
    fn positions_on_a_grid_are_distinct_by_construction() {
        let mut c = BreakpointCurve::new(0.0);
        let sixteenth = MusicalTime::note(16);
        for k in 0..16 {
            c.set(sixteenth * k, k as f64, Interp::Linear);
        }
        assert_eq!(c.points().len(), 16);
        // And the sixteenth grid closes exactly on the bar.
        assert_eq!(sixteenth * 16, MusicalTime::BEAT * 4);
    }

    #[test]
    fn thinning_collapses_a_ramp_to_its_endpoints_but_keeps_a_corner() {
        let ramp: Vec<(MusicalTime, f64)> = (0..=100)
            .map(|k| (MusicalTime(k * 10), k as f64 / 100.0))
            .collect();
        assert_eq!(
            thin_rdp(&ramp, 1e-3).len(),
            2,
            "a straight line needs two points"
        );

        let mut corner = ramp.clone();
        corner.push((MusicalTime(1010), 0.0)); // a sharp turn back down
        let thinned = thin_rdp(&corner, 1e-3);
        assert!(thinned.len() >= 3, "the corner survives: {thinned:?}");
        assert_eq!(thinned.first().unwrap().0, MusicalTime(0));
        assert_eq!(thinned.last().unwrap().0, MusicalTime(1010));
    }

    #[test]
    fn every_shape_starts_at_its_first_value_and_ends_at_its_second() {
        for interp in [Interp::Linear, Interp::Smooth] {
            for tension in [-1.0, -0.4, 0.0, 0.4, 1.0] {
                approx(shape(interp, tension, 0.0), 0.0);
                approx(shape(interp, tension, 1.0), 1.0);
                // And never leaves the two it runs between, nor turns back.
                let mut last = 0.0;
                for i in 0..=100 {
                    let v = shape(interp, tension, i as f64 / 100.0);
                    assert!(
                        (0.0..=1.0).contains(&v) && v >= last - 1e-12,
                        "{interp:?} at tension {tension} went {last} → {v}"
                    );
                    last = v;
                }
            }
        }
        approx(shape(Interp::Hold, 0.7, 0.999), 0.0);
        approx(shape(Interp::Hold, 0.7, 1.0), 1.0);
        // Out of range, and not a number: no panic, no NaN.
        approx(shape(Interp::Linear, f64::NAN, 0.5), 0.5);
        approx(shape(Interp::Linear, 40.0, 2.0), 1.0);
        approx(shape(Interp::Smooth, -40.0, -1.0), 0.0);
    }

    #[test]
    fn tension_bends_a_line_and_no_tension_leaves_it_straight() {
        approx(shape(Interp::Linear, 0.0, 0.25), 0.25);
        assert!(shape(Interp::Linear, 0.5, 0.5) < 0.2, "starts slow");
        assert!(shape(Interp::Linear, -0.5, 0.5) > 0.8, "starts fast");
        // An S is level at both ends and steepest in the middle.
        approx(shape(Interp::Smooth, 0.0, 0.5), 0.5);
        assert!(shape(Interp::Smooth, 0.0, 0.1) < 0.05);
        assert!(shape(Interp::Smooth, 0.0, 0.9) > 0.95);
    }

    #[test]
    fn a_midpoint_asked_for_is_the_midpoint_got() {
        for mid in [0.02, 0.1, 0.3, 0.5, 0.7, 0.9, 0.98] {
            let t = tension_for_midpoint(mid);
            let got = shape(Interp::Linear, t, 0.5);
            assert!((got - mid).abs() < 1e-6, "asked {mid}, got {got}");
        }
        // Past what a bend can do, it stops at the most it can.
        assert_eq!(tension_for_midpoint(0.0), 1.0);
        assert_eq!(tension_for_midpoint(1.0), -1.0);
    }

    #[test]
    fn a_bent_segment_is_read_through_its_shape() {
        let mut c = BreakpointCurve::new(0.0);
        c.put(Breakpoint::new(t(0), 0.0, Interp::Linear).bent(0.6));
        c.set(t(4), 10.0, Interp::Linear);
        approx(c.value_at(t(0)), 0.0);
        approx(c.value_at(t(4)), 10.0);
        approx(c.value_at(t(2)), 10.0 * shape(Interp::Linear, 0.6, 0.5));
        // A file written before segments could bend reads as it did.
        let old: Breakpoint =
            serde_json::from_str(r#"{"at":480,"value":0.5,"interp":"Linear"}"#).unwrap();
        assert_eq!(old.tension, 0.0);
        let json = serde_json::to_string(&old).unwrap();
        assert!(!json.contains("tension"), "{json}");
    }

    #[test]
    fn a_span_of_points_is_found_and_removed_whole() {
        let mut c = curve(
            0.0,
            &[
                (0, 0.0, Interp::Linear),
                (2, 1.0, Interp::Linear),
                (4, 2.0, Interp::Linear),
                (6, 3.0, Interp::Linear),
            ],
        );
        assert_eq!(c.between(t(2), t(4)).len(), 2, "both ends are in");
        assert_eq!(c.between(t(3), t(3)).len(), 0);
        assert!(c.between(t(5), t(1)).is_empty(), "a span run backwards");
        assert_eq!(c.segment_at(t(3)).map(|(a, b)| (a.at, b.at)), Some((t(2), t(4))));
        assert_eq!(c.segment_at(t(9)), None, "past the last point");
        assert_eq!(c.remove_between(t(1), t(5)), 2);
        assert_eq!(c.points().len(), 2);
        assert_eq!(c.remove_between(t(9), t(1)), 0);
    }

    /// Every tick of `c`, read. Small spans only.
    fn read(c: &BreakpointCurve, from: i64, to: i64) -> Vec<f64> {
        (from..=to).map(|k| c.value_at(MusicalTime(k))).collect()
    }

    fn same(a: &[f64], b: &[f64], why: &str) {
        for (i, (x, y)) in a.iter().zip(b).enumerate() {
            assert!((x - y).abs() < 1e-9, "{why}: tick {i} read {x}, was {y}");
        }
    }

    #[test]
    fn a_pin_changes_nothing_the_curve_reads() {
        for (interp, tension) in [
            (Interp::Hold, 0.0),
            (Interp::Linear, 0.0),
            (Interp::Linear, 0.7),
            (Interp::Linear, -0.35),
        ] {
            let mut c = BreakpointCurve::new(0.0);
            c.put(Breakpoint::new(MusicalTime(0), 1.0, interp).bent(tension));
            c.put(Breakpoint::new(MusicalTime(400), 9.0, Interp::Linear));
            let was = read(&c, -10, 420);
            assert!(c.pin(MusicalTime(130)));
            assert!(!c.pin(MusicalTime(130)), "a point is already there");
            assert_eq!(c.points().len(), 3);
            same(&read(&c, -10, 420), &was, &format!("{interp:?} {tension}"));
        }
        // An S cannot be cut into two of anything exactly; it is cut into two
        // bends that stay near it.
        let mut c = curve(0.0, &[(0, 0.0, Interp::Smooth), (4, 1.0, Interp::Linear)]);
        let was = c.value_at(t(1));
        c.pin(t(2));
        approx(c.value_at(t(2)), 0.5);
        assert!((c.value_at(t(1)) - was).abs() < 0.03);
        // Nothing to pin on an empty curve, and outside the points it is flat.
        assert!(!BreakpointCurve::new(3.0).pin(t(1)));
        let mut c = curve(0.0, &[(2, 5.0, Interp::Linear)]);
        assert!(c.pin(t(9)) && c.pin(t(-3)));
        same(&read(&c, -9000, 20000), &vec![5.0; 29001], "flat");
    }

    #[test]
    fn an_overwrite_leaves_everything_outside_its_span_as_it_was() {
        let bent = Breakpoint::new(MusicalTime(0), 0.0, Interp::Linear).bent(0.5);
        let mut c = BreakpointCurve::new(0.0);
        c.put(bent);
        c.set(MusicalTime(1000), 10.0, Interp::Linear);
        c.set(MusicalTime(2000), 4.0, Interp::Hold);
        c.set(MusicalTime(3000), 6.0, Interp::Linear);
        let (left, right) = (read(&c, -5, 399), read(&c, 2501, 3100));
        let ride = [
            Breakpoint::new(MusicalTime(400), -3.0, Interp::Linear),
            Breakpoint::new(MusicalTime(2500), -1.0, Interp::Linear),
        ];
        c.overwrite(MusicalTime(400), MusicalTime(2500), &ride, 0.0);
        same(&read(&c, -5, 399), &left, "before the span");
        same(&read(&c, 2501, 3100), &right, "after it");
        approx(c.value_at(MusicalTime(400)), -3.0);
        approx(c.value_at(MusicalTime(2500)), -1.0);
        assert!(
            c.between(MusicalTime(401), MusicalTime(2499)).is_empty(),
            "what was in the span is gone"
        );
    }

    #[test]
    fn a_ride_that_starts_where_the_curve_was_leaves_no_seam() {
        let mut c = curve(0.0, &[(0, 0.0, Interp::Linear), (8, 8.0, Interp::Linear)]);
        // From the curve's own value at beat 2, up, and back to its value at 6.
        let ride = [
            Breakpoint::new(t(2), 2.0, Interp::Linear),
            Breakpoint::new(t(4), 9.0, Interp::Linear),
            Breakpoint::new(t(6), 6.0, Interp::Linear),
        ];
        c.overwrite(t(2), t(6), &ride, 0.0);
        assert_eq!(
            c.points().iter().map(|p| p.at).collect::<Vec<_>>(),
            vec![t(0), t(2), t(4), t(6), t(8)],
            "no pins were needed, so none were left"
        );
    }

    #[test]
    fn an_overwrite_on_an_empty_curve_rests_where_it_is_told() {
        // A lane with nothing on it leaves its control alone, at −6 say. A
        // ride over bars 2–3 must not move bars 1 and 4.
        let mut c = BreakpointCurve::new(0.0);
        let ride = [
            Breakpoint::new(t(4), -2.0, Interp::Linear),
            Breakpoint::new(t(8), -9.0, Interp::Linear),
        ];
        c.overwrite(t(4), t(8), &ride, -6.0);
        approx(c.value_at(t(0)), -6.0);
        approx(c.value_at(t(4)), -2.0);
        approx(c.value_at(t(8)), -9.0);
        approx(c.value_at(t(12)), -6.0);
        // One that starts and ends at rest needs nothing either side.
        let mut c = BreakpointCurve::new(0.0);
        let ride = [
            Breakpoint::new(t(4), -6.0, Interp::Linear),
            Breakpoint::new(t(6), 0.0, Interp::Linear),
            Breakpoint::new(t(8), -6.0, Interp::Linear),
        ];
        c.overwrite(t(4), t(8), &ride, -6.0);
        assert_eq!(c.points().len(), 3);
    }

    #[test]
    fn an_overwrite_with_nothing_empties_the_span_and_joins_it() {
        let mut c = curve(
            0.0,
            &[
                (0, 0.0, Interp::Linear),
                (2, 7.0, Interp::Linear),
                (3, -7.0, Interp::Linear),
                (8, 8.0, Interp::Linear),
            ],
        );
        c.overwrite(t(1), t(4), &[], 0.0);
        assert!(c.between(t(1), t(4)).is_empty());
        approx(c.value_at(t(0)), 0.0);
        approx(c.value_at(t(8)), 8.0);
        // A span run backwards is nothing.
        let was = c.clone();
        c.overwrite(t(4), t(1), &[], 0.0);
        assert_eq!(c, was);
    }

    #[test]
    fn thinning_with_a_non_positive_epsilon_keeps_everything() {
        let pts: Vec<(MusicalTime, f64)> = (0..10)
            .map(|k| (MusicalTime(k * 7), (k % 3) as f64))
            .collect();
        assert_eq!(thin_rdp(&pts, 0.0), pts);
    }
}
