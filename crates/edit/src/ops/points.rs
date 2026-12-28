//! Automation editing: the gesture ops for a point selection and for a
//! stretch of a lane.
//!
//! # A point is a position, not an id
//!
//! [`Breakpoint`] has no identity — a curve is a sorted list of positions.
//! Everything about points here follows from that:
//!
//! * A move is `MovePoint { from, to }`, so **the order the batch is emitted in
//!   matters**: moving a group right has to move the rightmost point first, or
//!   an earlier point lands on a later one's position and the later `from` no
//!   longer exists. [`move_by`] sorts accordingly.
//! * After a move the selection has to be re-seated at the new positions —
//!   [`Selection::reseat_points`](crate::Selection::reseat_points) — because
//!   the old ones name nothing.
//! * Two points cannot share a position. A move that collapses several onto one
//!   tick silently merges them, exactly as the curve does.
//!
//! # A stretch is rewritten whole
//!
//! The edits to a [`LaneRange`] — lift it, tilt it, squeeze it, flatten it —
//! each work out everything the stretch and the ramps either side of it should
//! hold, and say so as one [`Rewrite`]. A `Rewrite` is both the command that
//! commits the edit and, put [`on`](Rewrite::on) a copy of the curve, the
//! picture of it while the pointer is still down; so what is drawn during a
//! drag is what letting go will do.

use applause_model::automation::{AutomationCommand, AutomationLane};
use applause_model::curve::{Breakpoint, BreakpointCurve, Interp};
use applause_model::document::{Command, Document};
use applause_model::fit::Sight;
use applause_model::ids::{LaneId, TrackId};
use applause_model::track::Track;
use applause_time::MusicalTime;

use super::shapes;
use crate::clipboard::{CopiedPoint, CopiedPoints};
use crate::selection::{LaneRange, Selection};

/// A selected breakpoint resolved against the document: where it is, and what
/// the commands that edit it need to name.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ref {
    pub track: TrackId,
    pub lane: LaneId,
    pub at: MusicalTime,
    pub value: f64,
    pub interp: Interp,
    pub tension: f64,
}

impl Ref {
    fn of(track: TrackId, lane: LaneId, bp: &Breakpoint) -> Self {
        Self {
            track,
            lane,
            at: bp.at,
            value: bp.value,
            interp: bp.interp,
            tension: bp.tension,
        }
    }

    pub fn set(&self, at: MusicalTime, value: f64, interp: Interp, tension: f64) -> Command {
        AutomationCommand::SetPoint {
            track: self.track,
            lane: self.lane,
            at,
            value,
            interp,
            tension,
        }
        .into()
    }
}

/// The lane with this id, and the strip it is on.
pub fn find(doc: &Document, lane: LaneId) -> Option<(&Track, &AutomationLane)> {
    doc.strips()
        .find_map(|t| t.lanes.iter().find(|l| l.id == lane).map(|l| (t, l)))
}

/// Resolve the point selection against the document, in lane then time order.
pub fn of(doc: &Document, sel: &Selection) -> Vec<Ref> {
    let mut out = Vec::new();
    for (lane, ats) in sel.points_by_lane() {
        let Some((t, l)) = find(doc, lane) else {
            continue;
        };
        for at in ats {
            if let Some(bp) = l.curve.point_at(*at) {
                out.push(Ref::of(t.id, l.id, &bp));
            }
        }
    }
    out.sort_by_key(|r| (r.lane, r.at));
    out
}

/// Every point of one lane — a lane's "select all".
pub fn all_on(doc: &Document, lane: LaneId) -> Vec<Ref> {
    let Some((t, l)) = find(doc, lane) else {
        return Vec::new();
    };
    let points = l.curve.points().iter();
    points.map(|bp| Ref::of(t.id, l.id, bp)).collect()
}

/// Delete every selected point.
pub fn delete(sel: &[Ref]) -> Vec<Command> {
    sel.iter()
        .map(|p| {
            AutomationCommand::RemovePoint {
                track: p.track,
                lane: p.lane,
                at: p.at,
            }
            .into()
        })
        .collect()
}

/// `delta`, cut to what the whole of `sel` has room for: nothing goes before
/// the start of the song.
pub fn within(sel: &[Ref], delta: MusicalTime) -> MusicalTime {
    let left = sel.iter().map(|p| p.at.0).min().unwrap_or(0);
    MusicalTime(delta.0.max(-left.max(0)))
}

/// Move every selected point by `delta`.
///
/// Two rules, and each exists because a breakpoint is a position:
///
/// * **The group moves as one.** `delta` is limited by whichever point runs
///   out of room first, so the whole selection stops at the start of the song
///   with its shape intact. Clamping each point separately would pile them
///   onto the first tick, and since two points cannot share one, the pile
///   would silently become a single point.
/// * **The batch is ordered.** Moving right emits the rightmost point first (and
///   left, the leftmost), so no move lands on a position another has not yet
///   vacated. `MovePoint` is rejected when there is nothing at `from`, so the
///   wrong order turns the tail of a gesture into rejections.
///
/// Returns the commands and the positions the selection should be re-seated at.
pub fn move_by(sel: &[Ref], delta: MusicalTime) -> (Vec<Command>, Vec<(LaneId, MusicalTime)>) {
    let delta = within(sel, delta);

    let mut ordered: Vec<&Ref> = sel.iter().collect();
    match delta.0 >= 0 {
        true => ordered.sort_by_key(|p| (p.lane, std::cmp::Reverse(p.at))),
        false => ordered.sort_by_key(|p| (p.lane, p.at)),
    }
    let mut cmds = Vec::new();
    let mut landed = Vec::new();
    for p in ordered {
        let to = p.at + delta;
        landed.push((p.lane, to));
        if to == p.at {
            continue;
        }
        cmds.push(
            AutomationCommand::MovePoint {
                track: p.track,
                lane: p.lane,
                from: p.at,
                to,
            }
            .into(),
        );
    }
    (cmds, landed)
}

/// Move every selected point in **both** axes — a drag in an automation lane.
///
/// Not [`move_by`] plus [`set_value`], because those two cannot be composed: a
/// `MovePoint` names its point by the position it is at *now*, so the second
/// batch would be aimed at where the points used to be. And not a third
/// command, because there is nothing new to say — a point whose position and
/// value both change is a point removed and a point set, which is exactly what
/// this emits.
///
/// Removing the whole group before setting any of it is also what makes the
/// order irrelevant here, where [`move_by`] has to sort: nothing can land on a
/// position another selected point has not yet vacated, because they have all
/// already vacated. A landing that collides with an *unselected* point merges,
/// as the curve does.
///
/// The time delta is clamped as a group (see [`move_by`]); the value delta is
/// clamped per point, because values are not a shape the way positions are —
/// dragging a group into the ceiling and flattening it there is what every DAW
/// does and what the gesture looks like it should do.
pub fn drag(
    sel: &[Ref],
    delta: MusicalTime,
    dv: f64,
    range: (f64, f64),
) -> (Vec<Command>, Vec<(LaneId, MusicalTime)>) {
    let delta = within(sel, delta);
    let (lo, hi) = (range.0.min(range.1), range.0.max(range.1));

    let mut cmds = Vec::with_capacity(sel.len() * 2);
    let mut landed = Vec::with_capacity(sel.len());
    if delta != MusicalTime::ZERO {
        cmds.extend(delete(sel));
    }
    for p in sel {
        let to = p.at + delta;
        landed.push((p.lane, to));
        cmds.push(p.set(to, (p.value + dv).clamp(lo, hi), p.interp, p.tension));
    }
    (cmds, landed)
}

/// Snap every selected point to the nearest `grid` line. Points that collapse
/// onto the same tick merge, which is what the curve does anyway.
pub fn quantize(sel: &[Ref], grid: MusicalTime) -> (Vec<Command>, Vec<(LaneId, MusicalTime)>) {
    let g = grid.0.max(1);
    let mut cmds = Vec::new();
    let mut landed = Vec::new();
    // Right to left: quantizing pulls points backwards as often as forwards, so
    // there is no single safe direction — but a stable one keeps the batch
    // reproducible, and the curve merges anything that does collide.
    let mut ordered: Vec<&Ref> = sel.iter().collect();
    ordered.sort_by_key(|p| (p.lane, std::cmp::Reverse(p.at)));
    for p in ordered {
        let to = MusicalTime(((p.at.0 + g / 2).div_euclid(g) * g).max(0));
        landed.push((p.lane, to));
        if to != p.at {
            cmds.push(
                AutomationCommand::MovePoint {
                    track: p.track,
                    lane: p.lane,
                    from: p.at,
                    to,
                }
                .into(),
            );
        }
    }
    (cmds, landed)
}

/// Set every selected point to `value`.
pub fn set_value(sel: &[Ref], value: f64) -> Vec<Command> {
    sel.iter()
        .map(|p| p.set(p.at, value, p.interp, p.tension))
        .collect()
}

/// Offset every selected point's value — a vertical drag on a group.
pub fn nudge_value(sel: &[Ref], delta: f64, range: (f64, f64)) -> Vec<Command> {
    let (lo, hi) = (range.0.min(range.1), range.0.max(range.1));
    sel.iter()
        .map(|p| p.set(p.at, (p.value + delta).clamp(lo, hi), p.interp, p.tension))
        .collect()
}

/// Change the shape of the segment leaving every selected point. A shape put
/// on afresh starts unbent.
pub fn set_interp(sel: &[Ref], interp: Interp) -> Vec<Command> {
    sel.iter()
        .map(|p| {
            let tension = if p.interp == interp { p.tension } else { 0.0 };
            p.set(p.at, p.value, interp, tension)
        })
        .collect()
}

/// Bend the segment leaving every selected point: −1…1, 0 straight.
pub fn set_tension(sel: &[Ref], tension: f64) -> Vec<Command> {
    let tension = if tension.is_finite() { tension.clamp(-1.0, 1.0) } else { 0.0 };
    sel.iter()
        .map(|p| {
            // A held segment has no line to bend; bending one makes it a line.
            let interp = match p.interp {
                Interp::Hold => Interp::Linear,
                other => other,
            };
            p.set(p.at, p.value, interp, tension)
        })
        .collect()
}

// -- copy and paste ------------------------------------------------------------

fn copied(l: &AutomationLane, anchor: MusicalTime, bp: &Breakpoint) -> CopiedPoint {
    CopiedPoint {
        at: MusicalTime((bp.at - anchor).0.max(0)),
        value: bp.value,
        travel: l.travel(bp.value),
        interp: bp.interp,
        tension: bp.tension,
    }
}

/// Copy the selected points of the lane the first of them is on: positions
/// relative to the earliest.
pub fn copy(doc: &Document, sel: &[Ref]) -> Option<CopiedPoints> {
    let first = sel.first()?;
    let (_, l) = find(doc, first.lane)?;
    let mine = sel.iter().filter(|p| p.lane == first.lane);
    let anchor = mine.clone().map(|p| p.at).min()?;
    let points = mine
        .filter_map(|p| l.curve.point_at(p.at))
        .map(|bp| copied(l, anchor, &bp))
        .collect();
    Some(CopiedPoints {
        target: l.target,
        scale: l.scale,
        len: None,
        points,
    })
}

/// The lane's curve as an edit starts from it: with a point saying where the
/// control rests if it had none, so every position has a shape to cut.
fn working(t: &Track, l: &AutomationLane) -> BreakpointCurve {
    let mut c = l.curve.clone();
    if c.points().is_empty() {
        c.put(Breakpoint::new(MusicalTime::ZERO, t.rest(l), Interp::Linear));
    }
    c
}

/// Copy a stretch of a lane: everything it reads from one end to the other,
/// with a point at each end so it is whole wherever it is put down.
pub fn copy_range(doc: &Document, range: LaneRange) -> Option<CopiedPoints> {
    let (t, l) = find(doc, range.lane)?;
    let mut c = working(t, l);
    c.pin(range.from);
    c.pin(range.to);
    let points = c.between(range.from, range.to).iter();
    Some(CopiedPoints {
        target: l.target,
        scale: l.scale,
        len: Some(range.len()),
        points: points.map(|bp| copied(l, range.from, bp)).collect(),
    })
}

/// Paste onto a lane at `at`.
///
/// A copied stretch is written over what is there, as a pass is, and comes
/// back with the stretch it now occupies; copied points are set among what is
/// there. Onto a lane of another kind the shape is kept rather than the
/// numbers: each value goes to the same place on the new lane's travel.
pub fn paste(
    doc: &Document,
    lane: LaneId,
    clip: &CopiedPoints,
    at: MusicalTime,
) -> (Vec<Command>, Option<LaneRange>) {
    let Some((t, l)) = find(doc, lane) else {
        return (Vec::new(), None);
    };
    let at = MusicalTime(at.0.max(0));
    let same = l.target == clip.target && l.scale == clip.scale;
    let points: Vec<Breakpoint> = clip
        .points
        .iter()
        .map(|p| {
            let value = match same {
                true => p.value,
                false => l.value(p.travel),
            };
            Breakpoint::new(at + p.at, l.clamp(value), p.interp).bent(p.tension)
        })
        .collect();
    match clip.len {
        Some(len) if len > MusicalTime::ZERO => {
            let range = LaneRange::new(t.id, l.id, at, at + len);
            let cmd = AutomationCommand::WritePass {
                track: t.id,
                lane: l.id,
                start: range.from,
                end: range.to,
                points,
                rest: Some(t.rest(l)),
            };
            (vec![cmd.into()], Some(range))
        }
        _ => {
            let set = |bp: &Breakpoint| Ref::of(t.id, l.id, bp).set(bp.at, bp.value, bp.interp, bp.tension);
            (points.iter().map(set).collect(), None)
        }
    }
}

/// A copy of each lane's selected points, after them: shifted by their own
/// span plus `gap`, so a single point is copied one `gap` on. Returns the new
/// points, to select.
pub fn duplicate(sel: &[Ref], gap: MusicalTime) -> (Vec<Command>, Vec<(LaneId, MusicalTime)>) {
    let mut cmds = Vec::new();
    let mut fresh = Vec::new();
    let mut lanes: Vec<LaneId> = sel.iter().map(|p| p.lane).collect();
    lanes.dedup();
    for lane in lanes {
        let group: Vec<&Ref> = sel.iter().filter(|p| p.lane == lane).collect();
        let (Some(lo), Some(hi)) = (
            group.iter().map(|p| p.at).min(),
            group.iter().map(|p| p.at).max(),
        ) else {
            continue;
        };
        let offset = (hi - lo) + MusicalTime(gap.0.max(1));
        for p in &group {
            let at = p.at + offset;
            fresh.push((lane, at));
            cmds.push(p.set(at, p.value, p.interp, p.tension));
        }
    }
    (cmds, fresh)
}

/// A copy of a stretch straight after itself, and the stretch the copy is.
pub fn duplicate_range(doc: &Document, range: LaneRange) -> (Vec<Command>, Option<LaneRange>) {
    match copy_range(doc, range) {
        Some(clip) => paste(doc, range.lane, &clip, range.to),
        None => (Vec::new(), None),
    }
}

// -- a stretch, rewritten --------------------------------------------------------

/// Everything a span of a lane is to hold: what
/// [`AutomationCommand::Replace`] takes.
#[derive(Clone, Debug, PartialEq)]
pub struct Rewrite {
    pub from: MusicalTime,
    pub to: MusicalTime,
    pub points: Vec<Breakpoint>,
}

impl Rewrite {
    pub fn command(self, track: TrackId, lane: LaneId) -> Command {
        AutomationCommand::Replace {
            track,
            lane,
            from: self.from,
            to: self.to,
            points: self.points,
        }
        .into()
    }

    /// `curve` as it will be once this is committed: for drawing an edit that
    /// is still under the pointer.
    pub fn on(&self, curve: &BreakpointCurve) -> BreakpointCurve {
        let mut next = curve.clone();
        next.remove_between(self.from, self.to);
        for bp in &self.points {
            next.put(*bp);
        }
        next
    }
}

/// What is done to the values of a stretch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shaping {
    /// Add `left` at the start of the stretch and `right` at its end, and in
    /// proportion between: the same at both ends lifts it, different ones
    /// tilt it.
    Offset { left: f64, right: f64 },
    /// Move every value toward `about` (`by` under one) or away from it: a
    /// ride made gentler or stronger around its own middle.
    Scale { about: f64, by: f64 },
    /// Every value becomes this one.
    Flat { value: f64 },
}

/// Reshape a stretch of a lane, joined to what is either side of it by a ramp
/// `ramp` long **outside** the stretch, so the whole of what was selected
/// moves and nothing outside the ramps changes.
///
/// A lane with nothing on it reads where its control rests, and is reshaped
/// from there: lifting a stretch of an empty gain lane is a ride away from
/// the fader and back.
pub fn reshape(doc: &Document, range: LaneRange, ramp: MusicalTime, how: Shaping) -> Option<Rewrite> {
    let (t, l) = find(doc, range.lane)?;
    let (from, to) = (range.from.max(MusicalTime::ZERO), range.to);
    if to < from {
        return None;
    }
    // Two points cannot share a position, so the shortest ramp is a tick.
    let ramp = MusicalTime(ramp.0.max(1));
    let lo = MusicalTime((from - ramp).0.max(0));
    let hi = to + ramp;

    let mut c = working(t, l);
    for at in [lo, from, to, hi] {
        c.pin(at);
    }
    if let Shaping::Flat { .. } = how {
        // Nothing inside survives being flattened but the two ends.
        let inner = c.between(from, to);
        let ends = (inner.first().copied(), inner.last().copied());
        c.remove_between(MusicalTime(from.0 + 1), MusicalTime(to.0 - 1));
        if let (Some(mut a), Some(b)) = ends {
            if a.at != b.at {
                (a.interp, a.tension) = (Interp::Linear, 0.0);
                c.put(a);
            }
        }
    }
    let span = ((to - from).0 as f64).max(1.0);
    let points = c
        .between(lo, hi)
        .iter()
        .map(|p| {
            let weight = if p.at < from {
                (p.at - lo).0 as f64 / ((from - lo).0 as f64).max(1.0)
            } else if p.at > to {
                (hi - p.at).0 as f64 / ((hi - to).0 as f64).max(1.0)
            } else {
                1.0
            };
            let u = ((p.at - from).0 as f64 / span).clamp(0.0, 1.0);
            let target = match how {
                Shaping::Offset { left, right } => p.value + left + (right - left) * u,
                Shaping::Scale { about, by } => about + (p.value - about) * by,
                Shaping::Flat { value } => value,
            };
            let value = p.value + (target - p.value) * weight;
            Breakpoint {
                value: l.clamp(if value.is_finite() { value } else { p.value }),
                ..*p
            }
        })
        .collect();
    Some(Rewrite {
        from: lo,
        to: hi,
        points,
    })
}

/// The middle of what a stretch reads: half way between its lowest and its
/// highest point. What [`Shaping::Scale`] squeezes toward by default.
pub fn middle(doc: &Document, range: LaneRange) -> Option<f64> {
    let (t, l) = find(doc, range.lane)?;
    let mut c = working(t, l);
    c.pin(range.from);
    c.pin(range.to);
    let values = c.between(range.from, range.to).iter().map(|p| p.value);
    let (lo, hi) = values.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
        (lo.min(v), hi.max(v))
    });
    (lo <= hi).then_some((lo + hi) * 0.5)
}

/// Take every point out of a stretch, leaving the line between what is
/// either side.
pub fn clear(range: LaneRange) -> Rewrite {
    Rewrite {
        from: range.from,
        to: range.to,
        points: Vec::new(),
    }
}

/// Write `points` over a stretch as a pass is written: what the lane read
/// either side is kept. For a pencil stroke, a line, a stamped shape.
pub fn write(doc: &Document, range: LaneRange, points: Vec<Breakpoint>) -> Option<Command> {
    let (t, l) = find(doc, range.lane)?;
    if range.is_empty() {
        return None;
    }
    let points = points
        .into_iter()
        .filter(|p| p.value.is_finite())
        .map(|p| Breakpoint {
            value: l.clamp(p.value),
            ..p
        })
        .collect();
    Some(
        AutomationCommand::WritePass {
            track: t.id,
            lane: l.id,
            start: range.from.max(MusicalTime::ZERO),
            end: range.to,
            points,
            rest: Some(t.rest(l)),
        }
        .into(),
    )
}

/// Draw `points` over a stretch by hand: a pencil stroke, a ramp.
///
/// As [`write`], but where the lane has nothing beyond the stretch there is
/// nothing to come back to, so the drawing's own end holds: a fade drawn to
/// silence at the end of a lane stays silent, and the first ramp on an empty
/// lane is flat either side of itself. Where there *are* points beyond, what
/// they read is kept, as `write` keeps it.
pub fn draw(doc: &Document, range: LaneRange, points: Vec<Breakpoint>) -> Option<Command> {
    let (t, l) = find(doc, range.lane)?;
    if range.is_empty() {
        return None;
    }
    let (from, to) = (range.from.max(MusicalTime::ZERO), range.to);
    let points: Vec<Breakpoint> = points
        .into_iter()
        .filter(|p| p.value.is_finite())
        .map(|p| Breakpoint {
            value: l.clamp(p.value),
            ..p
        })
        .collect();
    let (before, after) = (MusicalTime((from.0 - 1).max(0)), MusicalTime(to.0 + 1));
    let earlier = l.curve.points().first().is_some_and(|p| p.at < from);
    let later = l.curve.points().last().is_some_and(|p| p.at > to);
    let mut c = l.curve.clone();
    c.overwrite(from, to, &points, t.rest(l));
    if !earlier && before < from {
        c.remove_at(before);
    }
    if !later {
        c.remove_at(after);
    }
    Some(
        Rewrite {
            from: before,
            to: after,
            points: c.between(before, after).to_vec(),
        }
        .command(t.id, l.id),
    )
}

/// The lane's curve with `points` written over a stretch as [`write`] will
/// write them: for drawing a stroke that is still being made.
pub fn written(doc: &Document, range: LaneRange, points: &[Breakpoint]) -> Option<BreakpointCurve> {
    let (t, l) = find(doc, range.lane)?;
    let mut c = l.curve.clone();
    c.overwrite(range.from.max(MusicalTime::ZERO), range.to, points, t.rest(l));
    Some(c)
}

/// A lane's curve as `cmds` will leave it: for drawing an edit that is still
/// under the pointer, without a document to try it on. Commands for other
/// lanes, and commands that are not about points, are passed over.
pub fn preview(doc: &Document, lane: LaneId, cmds: &[Command]) -> Option<BreakpointCurve> {
    let (t, l) = find(doc, lane)?;
    let mut c = l.curve.clone();
    for cmd in cmds {
        let Command::Automation(cmd) = cmd else {
            continue;
        };
        match cmd {
            AutomationCommand::SetPoint {
                lane: id,
                at,
                value,
                interp,
                tension,
                ..
            } if *id == lane => {
                c.put(Breakpoint::new(*at, *value, *interp).bent(*tension));
            }
            AutomationCommand::RemovePoint { lane: id, at, .. } if *id == lane => {
                c.remove_at(*at);
            }
            AutomationCommand::MovePoint {
                lane: id, from, to, ..
            } if *id == lane => {
                if let Some(bp) = c.point_at(*from) {
                    c.remove_at(*from);
                    c.put(Breakpoint { at: *to, ..bp });
                }
            }
            AutomationCommand::Replace {
                lane: id,
                from,
                to,
                points,
                ..
            } if *id == lane => {
                c.remove_between(*from, *to);
                for bp in points.iter().filter(|p| p.at >= *from && p.at <= *to) {
                    c.put(*bp);
                }
            }
            AutomationCommand::WritePass {
                lane: id,
                start,
                end,
                points,
                rest,
                ..
            } if *id == lane => {
                c.overwrite(*start, *end, points, rest.unwrap_or_else(|| t.rest(l)));
            }
            _ => {}
        }
    }
    Some(c)
}

/// Draw the selected points of each lane again with as few as follow them, as if
/// they were a stroke of the pencil ([`shapes::freehand`]) seen at `sight`. Only
/// runs of plain straight segments are drawn again, and only where it takes
/// fewer points: a bend or a step was put there on purpose. The ends of a run
/// stay what they are, and a point that comes out beside one that was there is
/// that one, so what was on a line of the grid still is.
///
/// Also how many points fewer that is.
pub fn simplify(doc: &Document, sel: &[Ref], sight: Sight) -> (Vec<Command>, usize) {
    let (mut cmds, mut gone) = (Vec::new(), 0);
    for run in plain_runs(sel) {
        let Some((t, l)) = find(doc, run[0].lane) else {
            continue;
        };
        // One that is not selected stays, so a run is of neighbours.
        let all = l.curve.points();
        let after = |p: &Ref| all.get(all.partition_point(|q| q.at <= p.at));
        for run in run.chunk_by(|a, b| after(a).is_some_and(|p| p.at == b.at)) {
            let points = drawn_again(l, run, sight);
            if points.len() >= run.len() {
                continue;
            }
            gone += run.len() - points.len();
            cmds.push(
                AutomationCommand::Replace {
                    track: t.id,
                    lane: l.id,
                    from: run[0].at,
                    to: run[run.len() - 1].at,
                    points,
                }
                .into(),
            );
        }
    }
    (cmds, gone)
}

/// Whether there is a run among `sel` that [`simplify`] might draw with fewer
/// points. Quick, because a menu asks it at every frame.
pub fn to_simplify(sel: &[Ref]) -> bool {
    plain_runs(sel).any(|run| run.len() > 2)
}

/// The points of `sel` in runs of one lane with plain straight segments between
/// them. The point a run ends on has whatever goes on from it.
fn plain_runs(sel: &[Ref]) -> impl Iterator<Item = &[Ref]> {
    let plain = |p: &Ref| p.interp == Interp::Linear && p.tension == 0.0;
    sel.chunk_by(move |a, b| a.lane == b.lane && plain(a))
}

/// The fewest points that follow the straight lines through `run`.
fn drawn_again(lane: &AutomationLane, run: &[Ref], sight: Sight) -> Vec<Breakpoint> {
    let (Some(first), Some(last)) = (run.first(), run.last()) else {
        return Vec::new();
    };
    // A line that is straight in the lane's values may not be on its travel.
    const PIECES: i64 = 8;
    let mut line = vec![(first.at, lane.travel(first.value))];
    for w in run.windows(2) {
        let (from, long) = (w[0].at, (w[1].at - w[0].at).0);
        for k in 1..=PIECES {
            let u = k as f64 / PIECES as f64;
            let value = w[0].value + (w[1].value - w[0].value) * u;
            line.push((from + MusicalTime(long * k / PIECES), lane.travel(value)));
        }
    }
    let mut points = shapes::freehand(&line, sight, lane);
    for p in &mut points {
        let away = |r: &Ref| {
            let along = (r.at - p.at).beats() * sight.beat;
            let up = (lane.travel(r.value) - lane.travel(p.value)) * sight.height;
            along.hypot(up)
        };
        const BESIDE: f64 = 6.0;
        let near = run.iter().map(|r| (away(r), r)).filter(|(d, _)| *d < BESIDE);
        if let Some((_, r)) = near.min_by(|a, b| a.0.total_cmp(&b.0)) {
            (p.at, p.value) = (r.at, r.value);
        }
    }
    points.dedup_by_key(|p| p.at);
    if let Some(p) = points.first_mut() {
        (p.at, p.value) = (first.at, first.value);
    }
    points.retain(|p| p.at < last.at);
    points.push(Breakpoint::new(last.at, last.value, last.interp).bent(last.tension));
    points
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::automation::AutomationTarget;
    use applause_model::track::TrackKind;
    use applause_time::PPQN;

    const BEAT: i64 = PPQN;
    const T: TrackId = TrackId(1);
    const L: LaneId = LaneId(2);

    fn point(at: i64, value: f64) -> Ref {
        Ref {
            track: T,
            lane: L,
            at: MusicalTime(at),
            value,
            interp: Interp::Linear,
            tension: 0.0,
        }
    }

    fn moves(cmds: &[Command]) -> Vec<(i64, i64)> {
        cmds.iter()
            .filter_map(|c| match c {
                Command::Automation(AutomationCommand::MovePoint { from, to, .. }) => {
                    Some((from.0, to.0))
                }
                _ => None,
            })
            .collect()
    }

    /// A document with one gain lane holding `points`, the fader at −3.
    fn doc(points: &[(i64, f64)]) -> Document {
        let mut t = Track::new(T, TrackKind::Audio, "t".into());
        t.gain_db = -3.0;
        let mut lane = AutomationLane::new(L, AutomationTarget::TrackGain, 0.0);
        for &(at, value) in points {
            lane.curve.set(MusicalTime(at), value, Interp::Linear);
        }
        t.lanes.push(lane);
        Document {
            tracks: vec![t].into(),
            ..Document::default()
        }
    }

    fn range(from: i64, to: i64) -> LaneRange {
        LaneRange::new(T, L, MusicalTime(from), MusicalTime(to))
    }

    fn apply(d: &mut Document, cmds: Vec<Command>) {
        for c in cmds {
            let events = d.apply(c.clone());
            assert!(
                !matches!(events.as_slice(), [applause_model::document::Event::Rejected { .. }]),
                "{c:?}: {events:?}"
            );
        }
    }

    fn read(d: &Document, at: i64) -> f64 {
        let (t, l) = find(d, L).unwrap();
        l.value_at(MusicalTime(at)).unwrap_or(t.rest(l))
    }

    #[test]
    fn moving_right_moves_the_rightmost_point_first() {
        // Three points a beat apart, shifted right by one beat. Emitted in the
        // wrong order, the first move lands on the second point's position and
        // the second command's `from` is a position that now holds someone
        // else's value — the model would reject the tail of the gesture.
        let sel = [point(0, 0.0), point(BEAT, 0.1), point(2 * BEAT, 0.2)];
        let (cmds, landed) = move_by(&sel, MusicalTime(BEAT));
        assert_eq!(
            moves(&cmds),
            [(2 * BEAT, 3 * BEAT), (BEAT, 2 * BEAT), (0, BEAT)],
            "right to left"
        );
        assert_eq!(
            landed.iter().map(|(_, at)| at.0).collect::<Vec<_>>(),
            [3 * BEAT, 2 * BEAT, BEAT]
        );
        let (cmds, _) = move_by(&sel[1..], MusicalTime(-BEAT / 2));
        assert_eq!(
            moves(&cmds),
            [(BEAT, BEAT / 2), (2 * BEAT, 3 * BEAT / 2)],
            "and left to right going left"
        );
    }

    #[test]
    fn a_group_stops_at_the_start_of_the_song_with_its_shape_intact() {
        let sel = [point(BEAT, 0.0), point(2 * BEAT, 0.5), point(3 * BEAT, 1.0)];
        let (cmds, landed) = move_by(&sel, MusicalTime(-5 * BEAT));
        assert_eq!(moves(&cmds), [(BEAT, 0), (2 * BEAT, BEAT), (3 * BEAT, 2 * BEAT)]);
        assert_eq!(landed.len(), 3);
        // And there is no far edge any more: a lane is as long as the song.
        let (_, landed) = move_by(&sel, MusicalTime(400 * BEAT));
        assert_eq!(landed[0].1 .0, 403 * BEAT);
    }

    #[test]
    fn a_value_edit_keeps_the_shape_and_a_shape_edit_keeps_the_value() {
        let mut bent = point(0, 0.25);
        bent.tension = 0.5;
        let set = |c: &Command| match c {
            Command::Automation(AutomationCommand::SetPoint {
                value,
                interp,
                tension,
                ..
            }) => (*value, *interp, *tension),
            other => panic!("{other:?}"),
        };
        assert_eq!(set(&set_value(&[bent], 0.9)[0]), (0.9, Interp::Linear, 0.5));
        assert_eq!(
            set(&nudge_value(&[bent], 2.0, (0.0, 1.0))[0]),
            (1.0, Interp::Linear, 0.5),
            "clamped to the lane"
        );
        assert_eq!(
            set(&set_interp(&[bent], Interp::Smooth)[0]),
            (0.25, Interp::Smooth, 0.0),
            "a new shape starts unbent"
        );
        assert_eq!(set(&set_interp(&[bent], Interp::Linear)[0]).2, 0.5);
        let mut held = point(0, 0.25);
        held.interp = Interp::Hold;
        assert_eq!(
            set(&set_tension(&[held], -3.0)[0]),
            (0.25, Interp::Linear, -1.0),
            "bending a step makes it a line"
        );
        assert_eq!(set(&set_tension(&[held], f64::NAN)[0]).2, 0.0);
    }

    #[test]
    fn a_two_axis_drag_lands_the_group_intact_in_both_directions() {
        let mut d = doc(&[(0, -20.0), (BEAT, -10.0), (2 * BEAT, 0.0), (3 * BEAT, -6.0)]);
        let mut sel = Selection::new();
        sel.add_point(L, MusicalTime(BEAT));
        sel.add_point(L, MusicalTime(2 * BEAT));
        let (cmds, landed) = drag(&of(&d, &sel), MusicalTime(BEAT), -5.0, (-60.0, 6.0));
        apply(&mut d, cmds);
        let (_, l) = find(&d, L).unwrap();
        let got: Vec<(i64, f64)> = l.curve.points().iter().map(|p| (p.at.0, p.value)).collect();
        // The second of the pair landed on the unselected point at beat 3 and
        // replaced it, as the curve does.
        assert_eq!(got, [(0, -20.0), (2 * BEAT, -15.0), (3 * BEAT, -5.0)]);
        assert_eq!(landed.len(), 2);
        // Straight up and down sets and removes nothing else.
        let (cmds, _) = drag(&of(&d, &sel), MusicalTime::ZERO, 100.0, (-60.0, 6.0));
        assert!(cmds
            .iter()
            .all(|c| matches!(c, Command::Automation(AutomationCommand::SetPoint { value, .. }) if *value == 6.0)));
    }

    #[test]
    fn quantize_emits_nothing_for_points_already_on_the_grid() {
        let sel = [point(0, 0.0), point(BEAT, 0.0), point(BEAT + 100, 0.0)];
        let (cmds, landed) = quantize(&sel, MusicalTime(BEAT));
        assert_eq!(moves(&cmds), [(BEAT + 100, BEAT)]);
        assert_eq!(landed.len(), 3);
        // A grid of nothing is a grid of a tick, not a division by zero.
        assert!(quantize(&sel, MusicalTime(0)).0.is_empty());
    }

    #[test]
    fn copied_points_keep_their_bends_and_go_to_the_same_place_on_another_lanes_travel() {
        let mut d = doc(&[(BEAT, -100.0), (2 * BEAT, 6.0)]);
        d.apply(AutomationCommand::SetPoint {
            track: T,
            lane: L,
            at: MusicalTime(BEAT),
            value: -100.0,
            interp: Interp::Smooth,
            tension: 0.3,
        });
        let pan = LaneId(9);
        d.apply(AutomationCommand::AddLane {
            track: T,
            lane: pan,
            target: AutomationTarget::TrackPan,
            default: 0.0,
            scale: None,
        });
        let clip = copy(&d, &all_on(&d, L)).unwrap();
        assert_eq!(clip.len, None);
        assert_eq!(clip.points[0].at, MusicalTime::ZERO, "relative to the earliest");

        // Onto its own kind of lane: the numbers.
        let (cmds, range) = paste(&d, L, &clip, MusicalTime(8 * BEAT));
        assert_eq!(range, None);
        apply(&mut d, cmds);
        assert_eq!(read(&d, 8 * BEAT), -100.0);
        assert_eq!(read(&d, 9 * BEAT), 6.0);
        let (_, l) = find(&d, L).unwrap();
        let first = l.curve.point_at(MusicalTime(8 * BEAT)).unwrap();
        assert_eq!((first.interp, first.tension), (Interp::Smooth, 0.3));

        // Onto a pan lane: the bottom of one travel is the bottom of the other.
        let (cmds, _) = paste(&d, pan, &clip, MusicalTime::ZERO);
        apply(&mut d, cmds);
        let (_, p) = find(&d, pan).unwrap();
        let got: Vec<f64> = p.curve.points().iter().map(|b| b.value).collect();
        assert_eq!(got, [-1.0, 1.0]);
    }

    #[test]
    fn a_copied_stretch_is_whole_and_pasting_it_leaves_the_rest_alone() {
        // A ramp from −20 at beat 0 to 0 at beat 4, then flat.
        let mut d = doc(&[(0, -20.0), (4 * BEAT, 0.0)]);
        let clip = copy_range(&d, range(BEAT, 3 * BEAT)).unwrap();
        assert_eq!(clip.len, Some(MusicalTime(2 * BEAT)));
        let values: Vec<f64> = clip.points.iter().map(|p| p.value).collect();
        assert_eq!(values, [-15.0, -5.0], "cut where the stretch was cut");

        let (cmds, landed) = paste(&d, L, &clip, MusicalTime(8 * BEAT));
        assert_eq!(landed, Some(range(8 * BEAT, 10 * BEAT)));
        apply(&mut d, cmds);
        assert_eq!(read(&d, 8 * BEAT), -15.0);
        assert_eq!(read(&d, 9 * BEAT), -10.0);
        assert_eq!(read(&d, 10 * BEAT), -5.0);
        assert_eq!(read(&d, 7 * BEAT), 0.0, "before it, as it was");
        assert_eq!(read(&d, 11 * BEAT), 0.0, "and after");
        assert_eq!(read(&d, 2 * BEAT), -10.0, "and the original untouched");
    }

    #[test]
    fn duplicating_a_stretch_repeats_it_and_moves_on() {
        let mut d = doc(&[(0, -12.0), (BEAT, 0.0), (2 * BEAT, -12.0)]);
        let (cmds, next) = duplicate_range(&d, range(0, 2 * BEAT));
        apply(&mut d, cmds);
        assert_eq!(next, Some(range(2 * BEAT, 4 * BEAT)));
        assert_eq!(read(&d, 3 * BEAT), 0.0);
        assert_eq!(read(&d, 4 * BEAT), -12.0);
        assert_eq!(read(&d, BEAT), 0.0);
        // Points, with nothing selected between them: one grid on.
        let sel = [point(0, 1.0)];
        let (cmds, fresh) = duplicate(&sel, MusicalTime(BEAT));
        assert_eq!(cmds.len(), 1);
        assert_eq!(fresh, [(L, MusicalTime(BEAT))]);
    }

    #[test]
    fn lifting_a_stretch_moves_all_of_it_and_ramps_outside() {
        let mut d = doc(&[(0, -10.0), (8 * BEAT, -10.0)]);
        let r = range(2 * BEAT, 4 * BEAT);
        let ramp = MusicalTime(BEAT / 2);
        let how = Shaping::Offset {
            left: 4.0,
            right: 4.0,
        };
        let edit = reshape(&d, r, ramp, how).unwrap();
        // The picture of it is what committing it does.
        let (_, l) = find(&d, L).unwrap();
        let pictured = edit.on(&l.curve);
        apply(&mut d, vec![edit.command(T, L)]);
        let (_, l) = find(&d, L).unwrap();
        assert_eq!(l.curve, pictured);

        assert_eq!(read(&d, 2 * BEAT), -6.0, "the whole stretch is up");
        assert_eq!(read(&d, 3 * BEAT), -6.0);
        assert_eq!(read(&d, 4 * BEAT), -6.0);
        assert_eq!(read(&d, 2 * BEAT - BEAT / 4), -8.0, "half way up the ramp in");
        assert_eq!(read(&d, 4 * BEAT + BEAT / 4), -8.0, "and down the ramp out");
        assert_eq!(read(&d, BEAT), -10.0, "outside the ramps nothing moved");
        assert_eq!(read(&d, 5 * BEAT), -10.0);
        assert_eq!(l.curve.points().len(), 6, "four corners and the two it had");
    }

    #[test]
    fn a_stretch_of_an_empty_lane_is_reshaped_from_where_the_fader_is() {
        let mut d = doc(&[]);
        let how = Shaping::Offset {
            left: -9.0,
            right: -9.0,
        };
        let edit = reshape(&d, range(4 * BEAT, 8 * BEAT), MusicalTime(BEAT), how).unwrap();
        apply(&mut d, vec![edit.command(T, L)]);
        assert_eq!(read(&d, 6 * BEAT), -12.0, "nine below the fader's −3");
        assert_eq!(read(&d, 0), -3.0, "and at the fader before");
        assert_eq!(read(&d, 20 * BEAT), -3.0, "and after");
    }

    #[test]
    fn tilting_squeezing_and_flattening_a_stretch() {
        let base = doc(&[(0, -20.0), (4 * BEAT, 0.0), (8 * BEAT, -20.0)]);
        let r = range(0, 8 * BEAT);
        let tick = MusicalTime(1);

        // Tilt: all of the offset at one end and none at the other.
        let mut d = base.clone();
        let how = Shaping::Offset {
            left: 0.0,
            right: 6.0,
        };
        let cmd = reshape(&d, r, tick, how).unwrap().command(T, L);
        apply(&mut d, vec![cmd]);
        assert_eq!(read(&d, 0), -20.0);
        assert_eq!(read(&d, 4 * BEAT), 3.0);
        assert_eq!(read(&d, 8 * BEAT), -14.0);
        assert_eq!(read(&d, 8 * BEAT + 2), -20.0, "a step back just outside");

        // Squeeze toward the middle of what it reads.
        let mut d = base.clone();
        let about = middle(&d, r).unwrap();
        assert_eq!(about, -10.0);
        let how = Shaping::Scale { about, by: 0.5 };
        let cmd = reshape(&d, r, tick, how).unwrap().command(T, L);
        apply(&mut d, vec![cmd]);
        assert_eq!(read(&d, 0), -15.0);
        assert_eq!(read(&d, 4 * BEAT), -5.0);
        assert_eq!(read(&d, 2 * BEAT), -10.0, "the middle stays");

        // Everything clamps to the lane, however hard it is pushed.
        let mut d = base.clone();
        let how = Shaping::Scale {
            about,
            by: f64::INFINITY,
        };
        let cmd = reshape(&d, r, tick, how).unwrap().command(T, L);
        apply(&mut d, vec![cmd]);
        assert!((-60.0..=6.0).contains(&read(&d, 4 * BEAT)));

        // Flat: one value from end to end, and nothing left between.
        let mut d = base.clone();
        let inner = range(2 * BEAT, 6 * BEAT);
        let how = Shaping::Flat { value: -3.0 };
        let ramp = MusicalTime(BEAT);
        let cmd = reshape(&d, inner, ramp, how).unwrap().command(T, L);
        apply(&mut d, vec![cmd]);
        for at in [2 * BEAT, 3 * BEAT, 4 * BEAT, 6 * BEAT] {
            assert_eq!(read(&d, at), -3.0, "at {at}");
        }
        assert_eq!(read(&d, BEAT), -15.0, "and as it was where the ramp starts");
        assert_eq!(read(&d, 7 * BEAT), -15.0);
        let (_, l) = find(&d, L).unwrap();
        let inside = l.curve.between(MusicalTime(2 * BEAT), MusicalTime(6 * BEAT));
        assert_eq!(inside.len(), 2);
    }

    #[test]
    fn a_stretch_at_the_very_start_and_one_of_no_length_do_not_fall_over() {
        let d = doc(&[(0, -20.0), (4 * BEAT, 0.0)]);
        let how = Shaping::Offset {
            left: 3.0,
            right: 3.0,
        };
        let edit = reshape(&d, range(0, BEAT), MusicalTime(BEAT), how).unwrap();
        assert_eq!(edit.from, MusicalTime::ZERO);
        let edit = reshape(&d, range(BEAT, BEAT), MusicalTime(0), how).unwrap();
        assert_eq!((edit.from.0, edit.to.0), (BEAT - 1, BEAT + 1));
        assert!(reshape(&d, range(0, BEAT), MusicalTime(BEAT), how).is_some());
        assert!(reshape(&d, LaneRange::new(T, LaneId(77), MusicalTime(0), MusicalTime(9)), MusicalTime(1), how).is_none());
        assert_eq!(clear(range(0, BEAT)).points, []);
        assert!(write(&d, range(BEAT, BEAT), Vec::new()).is_none());
    }

    #[test]
    fn writing_a_stroke_keeps_what_was_either_side_and_is_drawn_as_it_lands() {
        let mut d = doc(&[(0, -20.0), (8 * BEAT, -20.0)]);
        let r = range(2 * BEAT, 4 * BEAT);
        let stroke = vec![
            Breakpoint::new(MusicalTime(2 * BEAT), 0.0, Interp::Linear),
            Breakpoint::new(MusicalTime(3 * BEAT), 99.0, Interp::Linear),
            Breakpoint::new(MusicalTime(4 * BEAT), f64::NAN, Interp::Linear),
        ];
        let pictured = written(&d, r, &stroke[..1]).unwrap();
        assert_eq!(pictured.value_at(MusicalTime(2 * BEAT)), 0.0);
        let cmd = write(&d, r, stroke).unwrap();
        apply(&mut d, vec![cmd]);
        assert_eq!(read(&d, 3 * BEAT), 6.0, "clamped to the lane");
        assert_eq!(read(&d, BEAT), -20.0);
        assert_eq!(read(&d, 5 * BEAT), -20.0);
    }

    #[test]
    fn a_drawing_holds_at_its_ends_where_the_lane_has_nothing_beyond() {
        let ramp = |a: i64, b: i64| {
            vec![
                Breakpoint::new(MusicalTime(a), -20.0, Interp::Linear),
                Breakpoint::new(MusicalTime(b), -3.0, Interp::Linear),
            ]
        };
        // On an empty lane: flat before the ramp at where it starts, and flat
        // after it at where it ends, wherever the fader is.
        let mut d = doc(&[]);
        let r = LaneRange::new(T, L, MusicalTime(BEAT), MusicalTime(2 * BEAT));
        let cmd = draw(&d, r, ramp(BEAT, 2 * BEAT)).unwrap();
        apply(&mut d, vec![cmd]);
        assert_eq!(find(&d, L).unwrap().1.curve.points().len(), 2);
        assert_eq!(read(&d, 0), -20.0);
        assert_eq!(read(&d, 9 * BEAT), -3.0);

        // Before what is already there: flat before, and what was there reads
        // as it did.
        let mut d = doc(&[(4 * BEAT, 0.0), (6 * BEAT, -6.0)]);
        let cmd = draw(&d, r, ramp(BEAT, 2 * BEAT)).unwrap();
        apply(&mut d, vec![cmd]);
        assert_eq!(read(&d, 0), -20.0);
        assert_eq!(read(&d, 3 * BEAT), 0.0, "back to what the lane read there");
        assert_eq!(read(&d, 5 * BEAT), -3.0);

        // After it: the drawing's end holds, and nothing before it moved.
        let late = LaneRange::new(T, L, MusicalTime(8 * BEAT), MusicalTime(9 * BEAT));
        let cmd = draw(&d, late, ramp(8 * BEAT, 9 * BEAT)).unwrap();
        apply(&mut d, vec![cmd]);
        assert_eq!(read(&d, 7 * BEAT), -6.0);
        assert_eq!(read(&d, 20 * BEAT), -3.0);

        // And the preview agrees.
        let mid = LaneRange::new(T, L, MusicalTime(5 * BEAT), MusicalTime(5 * BEAT + 60));
        let cmd = draw(&d, mid, ramp(5 * BEAT, 5 * BEAT + 60)).unwrap();
        let seen = preview(&d, L, std::slice::from_ref(&cmd)).unwrap();
        apply(&mut d, vec![cmd]);
        assert_eq!(seen, find(&d, L).unwrap().1.curve);
        assert!(draw(&d, LaneRange::new(T, L, MusicalTime(5), MusicalTime(5)), vec![]).is_none());
    }

    #[test]
    fn a_preview_is_what_the_document_will_hold() {
        let d = doc(&[(0, 0.0), (BEAT, -6.0), (2 * BEAT, -3.0), (4 * BEAT, -12.0)]);
        let all = all_on(&d, L);
        let r = LaneRange::new(T, L, MusicalTime(BEAT), MusicalTime(3 * BEAT));
        let lift = Shaping::Offset {
            left: 2.0,
            right: 2.0,
        };
        let edits: Vec<Vec<Command>> = vec![
            drag(&all[1..3], MusicalTime(BEAT / 2), 1.5, (-60.0, 6.0)).0,
            delete(&all[..2]),
            move_by(&all[2..], MusicalTime(-BEAT / 4)).0,
            vec![reshape(&d, r, MusicalTime(60), lift).unwrap().command(T, L)],
            vec![write(&d, r, vec![Breakpoint::new(MusicalTime(BEAT), 3.0, Interp::Hold)]).unwrap()],
        ];
        for cmds in edits {
            let seen = preview(&d, L, &cmds).unwrap();
            let mut after = d.clone();
            apply(&mut after, cmds.clone());
            assert_eq!(seen, find(&after, L).unwrap().1.curve, "{cmds:?}");
        }
        assert!(preview(&d, LaneId(99), &[]).is_none());
    }

    #[test]
    fn simplifying_drops_what_the_line_already_says_and_keeps_corners_and_bends() {
        let sight = Sight {
            beat: 96.0,
            height: 200.0,
        };
        // A straight ramp over four beats with a point at every beat, then a
        // corner.
        let mut d = doc(&[
            (0, -40.0),
            (BEAT, -30.0),
            (2 * BEAT, -20.0),
            (3 * BEAT, -10.0),
            (4 * BEAT, 0.0),
            (5 * BEAT, -40.0),
        ]);
        let (cmds, gone) = simplify(&d, &all_on(&d, L), sight);
        assert_eq!(gone, 3);
        apply(&mut d, cmds);
        let (_, l) = find(&d, L).unwrap();
        let left: Vec<i64> = l.curve.points().iter().map(|p| p.at.0).collect();
        // Straight in decibels is straight, however the lane's travel bends
        // it on the screen: the two ends of the ramp, and the corner.
        assert_eq!(left, [0, 4 * BEAT, 5 * BEAT]);
        assert_eq!(read(&d, 2 * BEAT), -20.0, "and it reads what it read");

        // A bend is left alone, and so is what follows a step.
        let mut d = doc(&[(0, 0.0), (BEAT, -1.0), (2 * BEAT, -2.0), (3 * BEAT, -3.0)]);
        d.apply(AutomationCommand::SetPoint {
            track: T,
            lane: L,
            at: MusicalTime(BEAT),
            value: -1.0,
            interp: Interp::Hold,
            tension: 0.0,
        });
        assert_eq!(simplify(&d, &all_on(&d, L), sight), (vec![], 0));
        assert_eq!(simplify(&d, &[], sight), (vec![], 0));
    }

    #[test]
    fn simplifying_a_curve_of_many_points_makes_it_of_a_few_bends() {
        // A point every sixteenth along a slow rise and fall in pan.
        let mut d = doc(&[]);
        let rise = |k: i64| (std::f64::consts::PI * k as f64 / 32.0).sin() * 5.0;
        let points: Vec<(i64, f64)> = (0..=32).map(|k| (k * BEAT / 4, rise(k) - 5.0)).collect();
        for (at, value) in points {
            d.apply(AutomationCommand::SetPoint {
                track: T,
                lane: L,
                at: MusicalTime(at),
                value,
                interp: Interp::Linear,
                tension: 0.0,
            });
        }
        let before = d.clone();
        let sight = Sight {
            beat: 96.0,
            height: 200.0,
        };
        let (cmds, _) = simplify(&d, &all_on(&d, L), sight);
        assert_eq!(cmds.len(), 1, "one stretch, drawn again");
        apply(&mut d, cmds);
        let (_, l) = find(&d, L).unwrap();
        assert!((3..=5).contains(&l.curve.points().len()), "{:?}", l.curve.points());
        for k in 0..=64 {
            let at = k * BEAT / 8;
            let off = l.travel(read(&d, at)) - l.travel(read(&before, at));
            assert!(off.abs() * sight.height < 5.0, "{off} at {at}");
        }
        assert_eq!((read(&d, 0), read(&d, 8 * BEAT)), (-5.0, read(&before, 8 * BEAT)));

        // A point in the middle that is not selected is not touched.
        let mut some = all_on(&before, L);
        let spared = some.remove(9);
        let mut d = before.clone();
        apply(&mut d, simplify(&before, &some, sight).0);
        let (_, l) = find(&d, L).unwrap();
        let there = l.curve.points().iter().find(|p| p.at == spared.at);
        assert_eq!(there.map(|p| p.value), Some(spared.value));
    }
}
