//! Automation lanes: making one for a control, and finding the one there is.
//!
//! A lane is asked for from many places — a menu on a track, a right-click
//! on a fader or a knob, a search box, a paste — and every one of them means
//! the same thing: *the* lane for that control on that track, made if it is
//! not there. So that is one function, and what making a lane involves is
//! said once.

use applause_model::automation::{AutomationCommand, AutomationTarget, Scale, GAIN_MIN, GAIN_OFF};
use applause_model::curve::{Breakpoint, Interp};
use applause_model::document::{Command, Document};
use applause_model::ids::{ClipId, IdAlloc, LaneId, TrackId};
use applause_model::routing::RoutingCommand;
use applause_time::MusicalTime;

use crate::ops::points::{self, Rewrite, Shaping};
use crate::selection::{LaneRange, Selection};

/// How a fade goes down: how far along it is, and how far under where it began,
/// in dB. A line in the loudness one hears and not in decibels, which would be
/// inaudible half way. Few enough points to go on with by hand.
const FADE: [(f64, f64); 5] = [(0.0, 0.0), (0.5, -9.0), (0.75, -18.0), (0.9, -30.0), (1.0, GAIN_OFF)];

/// Fade the whole mix over `from..to` on the master's fader, `out` to silence or
/// in from it, with a lane if it has none yet (`fresh` is what it is called).
/// It starts from, or arrives at, what the fader has there. The song is silent on
/// the other side of the fade: nothing that rings on comes back after one.
pub fn fade_mix(
    doc: &Document,
    (from, to): (MusicalTime, MusicalTime),
    out: bool,
    fresh: LaneId,
) -> Vec<Command> {
    let (track, target) = (TrackId::MASTER, AutomationTarget::TrackGain);
    let strip = &doc.master.strip;
    let old = strip.lanes.iter().find(|l| l.target == target);
    let (loud, last) = match out {
        true => (from, old.and_then(|l| l.curve.points().last()).map_or(to, |p| p.at.max(to))),
        false => (to, to),
    };
    let base = (old.and_then(|l| l.value_at(loud)))
        .unwrap_or_else(|| f64::from(strip.gain_db))
        .max(GAIN_MIN);
    let len = (to - from).0 as f64;
    let mut points: Vec<Breakpoint> = (FADE.iter())
        .map(|&(along, under)| {
            let along = if out { along } else { 1.0 - along };
            let at = from + MusicalTime((along * len).round() as i64);
            Breakpoint::new(at, (base + under).max(GAIN_OFF), Interp::Linear)
        })
        .collect();
    points.sort_by_key(|p| p.at);
    // A fade shorter than a handful of ticks is still one point a place.
    points.dedup_by_key(|p| p.at);
    let mut cmds = match old {
        Some(_) => Vec::new(),
        None => add(doc, track, fresh, target, None),
    };
    let lane = old.map_or(fresh, |l| l.id);
    if old.is_some_and(|l| l.bypass) {
        cmds.push(AutomationCommand::SetLaneBypass { track, lane, bypass: false }.into());
    }
    let first = if out { from } else { MusicalTime::ZERO };
    cmds.push(AutomationCommand::Replace { track, lane, from: first, to: last, points }.into());
    cmds
}

/// The lane on `track` that drives `target`, if it has one.
pub fn on(doc: &Document, track: TrackId, target: AutomationTarget) -> Option<LaneId> {
    let t = doc.track(track)?;
    t.lanes.iter().find(|l| l.target == target).map(|l| l.id)
}

/// Make a lane for `target` on `track`, with the id `lane`.
///
/// The lane starts with nothing on it, so adding it changes nothing that is
/// heard; its default is what its control reads now, for the targets that
/// have none to read later (a wheel rests at nothing).
///
/// `scale` is the span of a plugin's parameter, which only a host can say; it
/// is `None` for everything else. A lane for a send that is not there makes
/// the send too, shut, so that the first thing drawn on it opens it.
pub fn add(
    doc: &Document,
    track: TrackId,
    lane: LaneId,
    target: AutomationTarget,
    scale: Option<Scale>,
) -> Vec<Command> {
    let Some(t) = doc.track(track) else {
        return Vec::new();
    };
    let mut cmds: Vec<Command> = Vec::new();
    if let AutomationTarget::SendLevel { dest } = target {
        if !t.sends.iter().any(|s| s.dest == dest) {
            cmds.push(
                RoutingCommand::AddSend {
                    id: track,
                    dest,
                    level_db: GAIN_MIN as f32,
                    pre: false,
                }
                .into(),
            );
        }
    }
    let default = match target {
        AutomationTarget::SendLevel { .. } => t.control(target).unwrap_or(GAIN_MIN),
        _ => t.control(target).unwrap_or(0.0),
    };
    let default = match scale {
        Some(s) => default.clamp(s.min.min(s.max) as f64, s.min.max(s.max) as f64),
        None => target.clamp(default),
    };
    cmds.push(
        AutomationCommand::AddLane {
            track,
            lane,
            target,
            default,
            scale,
        }
        .into(),
    );
    cmds
}

// -- a control moved by hand while its lane has it -------------------------------

/// A fader, a pan or a knob being moved while its lane is in charge of it.
///
/// The lane is what is heard, so the control shows what the lane reads where
/// the transport is, and moving the control **moves the ride**: the whole
/// lane, or the stretch picked out on it, up or down by as far as the control
/// went, keeping its shape. A fader that did nothing, or one that snapped
/// back, would be a control that lies; this one trims.
///
/// One of these is made when the control is taken hold of and kept for the
/// gesture, because "how far it went" is measured from where it was then —
/// the transport may be rolling, and what the lane reads under it changing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Trim {
    pub track: TrackId,
    pub lane: LaneId,
    /// What the control read when it was taken hold of.
    held: f64,
    /// Where on the lane the move is measured, and what it read there then.
    at: MusicalTime,
    was: f64,
    /// The stretch that moves, with the ramp at its ends; else the whole lane.
    stretch: Option<(LaneRange, MusicalTime)>,
}

impl Trim {
    /// Take hold of `target` on `track`, with the transport at `at`. `None`
    /// unless a lane drives it. `ramp` is how long the ramps at the ends of a
    /// selected stretch are to be.
    pub fn begin(
        doc: &Document,
        sel: &Selection,
        track: TrackId,
        target: AutomationTarget,
        at: MusicalTime,
        ramp: impl Fn(LaneRange) -> MusicalTime,
    ) -> Option<Trim> {
        let (_, l) = points::find(doc, on(doc, track, target)?)?;
        if !l.drives() || target.is_stepped() {
            return None;
        }
        let held = l.value_at(at)?;
        let stretch = sel.range_on(l.id).filter(|r| !r.is_empty());
        // Measured inside what moves: at the transport if it is in the
        // stretch, else where the stretch starts.
        let at = match stretch {
            Some(r) if at < r.from || at > r.to => r.from,
            _ => at,
        };
        Some(Trim {
            track,
            lane: l.id,
            held,
            at,
            was: l.value_at(at)?,
            stretch: stretch.map(|r| (r, ramp(r))),
        })
    }

    /// The command that leaves the ride as far from where it started as
    /// `value` is from where the control was taken hold of. Against the
    /// document as it stands, so it is asked again every frame of a drag.
    ///
    /// A whole lane stops where its highest point meets the top of its span
    /// or its lowest the bottom, rather than flattening against it.
    pub fn to(&self, doc: &Document, value: f64) -> Option<Command> {
        let (_, l) = points::find(doc, self.lane)?;
        let done = l.value_at(self.at)? - self.was;
        let mut by = (value - self.held) - done;
        if !by.is_finite() {
            return None;
        }
        match self.stretch {
            Some((range, ramp)) => {
                let how = Shaping::Offset { left: by, right: by };
                Some(points::reshape(doc, range, ramp, how)?.command(self.track, self.lane))
            }
            None => {
                let pts = l.curve.points();
                let (first, last) = (pts.first()?, pts.last()?);
                let (lo, hi) = l.range();
                let (lo, hi) = (lo.min(hi), lo.max(hi));
                let top = pts.iter().map(|p| p.value).fold(f64::MIN, f64::max);
                let bottom = pts.iter().map(|p| p.value).fold(f64::MAX, f64::min);
                by = by.min((hi - top).max(0.0)).max((lo - bottom).min(0.0));
                let moved = pts.iter().map(|p| Breakpoint {
                    value: l.clamp(p.value + by),
                    ..*p
                });
                Some(
                    Rewrite {
                        from: first.at,
                        to: last.at,
                        points: moved.collect(),
                    }
                    .command(self.track, self.lane),
                )
            }
        }
    }
}

/// A stretch of a track moved along it: from where, to where, and by how
/// much — a clip's span, and how far the clip went — and how long it is there,
/// which is another length for a clip that was made longer or shorter with
/// what is in it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Carried {
    pub track: TrackId,
    pub from: MusicalTime,
    pub to: MusicalTime,
    pub by: MusicalTime,
    pub len: MusicalTime,
}

impl Carried {
    /// `clip` gone `by` along its track, with what is in it, and `len` long there.
    pub fn stretched(clip: &super::clips::Ref, by: MusicalTime, len: MusicalTime) -> Self {
        let (track, from, to) = (clip.track, clip.start, clip.end());
        Self { track, from, to, by, len }
    }

    /// Whether it is where it was, as it was.
    fn is_still(&self) -> bool {
        self.by == MusicalTime::ZERO && self.len == self.to - self.from
    }
}

/// The clips that go somewhere along their tracks by `cmds` with what is in
/// them. One whose length changes too is having its left side dragged, and its
/// contents stay where they are, unless its speed changes with it: that one is
/// stretched, and they with it.
pub fn along(doc: &Document, cmds: &[Command]) -> Vec<Carried> {
    use applause_model::clip::ClipCommand as C;
    /// What happens to one clip.
    #[derive(Default)]
    struct Change {
        start: Option<MusicalTime>,
        len: Option<MusicalTime>,
        warped: bool,
    }
    let mut all: Vec<(ClipId, Change)> = Vec::new();
    let mut at: std::collections::HashMap<ClipId, usize> = Default::default();
    for c in cmds {
        let Command::Clip(c) = c else { continue };
        let (C::Move { clip, .. } | C::Resize { clip, .. } | C::SetAudioWarp { clip, .. }) = c
        else {
            continue;
        };
        let i = *at.entry(*clip).or_insert_with(|| {
            all.push((*clip, Change::default()));
            all.len() - 1
        });
        let change = &mut all[i].1;
        match c {
            C::Move { start, .. } => change.start = Some(*start),
            C::Resize { len, .. } => change.len = Some(*len),
            _ => change.warped = true,
        }
    }
    let goes = |(clip, change): (ClipId, Change)| {
        if change.len.is_some() && !change.warped || change.len.or(change.start).is_none() {
            return None;
        }
        let was = super::clips::find(doc, clip)?;
        let by = change.start.map_or(MusicalTime::ZERO, |start| start - was.start);
        Some(Carried::stretched(&was, by, change.len.unwrap_or(was.len)))
    };
    all.into_iter().filter_map(goes).collect()
}

/// What goes with clips moved along their own tracks, when automation follows
/// them: on every lane of the track, the shape under each clip is taken up
/// and put down where the clip went, over what was there, as a pasted stretch
/// is. Where it came from is left joined by a line.
///
/// Only a lane with points under a clip is touched: a lane that reads one
/// value there, or rides straight across it from points either side, has
/// nothing of the clip's to carry.
pub fn carry(doc: &Document, moved: &[Carried]) -> Vec<Command> {
    let mut out = Vec::new();
    for t in &doc.tracks {
        let here: Vec<Carried> = (moved.iter())
            .filter(|m| m.track == t.id && !m.is_still() && m.to > m.from)
            .copied()
            .collect();
        if here.is_empty() {
            continue;
        }
        for l in &t.lanes {
            // Each stretch as it is now, whole: a point at either end, so it
            // is the same shape wherever it is put.
            let lifted: Vec<(Carried, Vec<Breakpoint>)> = (here.iter())
                .filter(|m| !l.curve.between(m.from, m.to).is_empty())
                .map(|m| {
                    let mut whole = l.curve.clone();
                    whole.pin(m.from);
                    whole.pin(m.to);
                    (*m, whole.between(m.from, m.to).to_vec())
                })
                .collect();
            if lifted.is_empty() {
                continue;
            }
            let rest = t.rest(l);
            let mut curve = l.curve.clone();
            // All of them up before any is put down, so two clips swapping
            // places do not write over each other's.
            for (m, _) in &lifted {
                curve.overwrite(m.from, m.to, &[], rest);
            }
            let (mut lo, mut hi) = (MusicalTime(i64::MAX), MusicalTime(i64::MIN));
            for (m, points) in &lifted {
                // A clip stops at the start of the song; so does what it
                // carries.
                let from = MusicalTime((m.from + m.by).0.max(0));
                let (to, was) = (m.from + m.by + m.len, m.to - m.from);
                let at = |at| from + super::stretch::in_proportion(at - m.from, m.len, was);
                let points: Vec<Breakpoint> = (points.iter())
                    .map(|p| Breakpoint { at: at(p.at), ..*p })
                    .filter(|p| p.at <= to)
                    .collect();
                curve.overwrite(from, to, &points, rest);
                lo = lo.min(m.from).min(from);
                hi = hi.max(m.to).max(to);
            }
            let (lo, hi) = (MusicalTime((lo.0 - 1).max(0)), MusicalTime(hi.0 + 1));
            out.push(
                Rewrite {
                    from: lo,
                    to: hi,
                    points: curve.between(lo, hi).to_vec(),
                }
                .command(t.id, l.id),
            );
        }
    }
    out
}

/// A clip's span put somewhere else — copied there, or (with `lift`) moved
/// to another track: where it was, and where its start now is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Followed {
    pub track: TrackId,
    pub from: MusicalTime,
    pub to: MusicalTime,
    pub onto: TrackId,
    pub at: MusicalTime,
    /// The clip left where it was: what was under it goes too, and the lane
    /// there is joined by a line, as [`carry`] leaves it.
    pub lift: bool,
}

/// What goes with clips **copied**, or **moved to another track**, when
/// automation follows them: the shape every lane holds under each clip is put
/// down where its copy went, over what was there, as a pasted stretch is.
///
/// On the clip's own track that is the same lane. On another track it is
/// that track's lane for the same thing — volume, pan, mute, a controller,
/// the wheel, aftertouch — which is made if the track has none. A send's
/// level and a plugin's parameter belong to the track they are on and stay
/// there.
pub fn follow(doc: &Document, moved: &[Followed], ids: &mut IdAlloc) -> Vec<Command> {
    use std::collections::BTreeMap;
    /// A lane being rewritten: its curve as it will be, the span touched,
    /// and what makes it if it is not there yet.
    struct Work {
        track: TrackId,
        curve: applause_model::curve::BreakpointCurve,
        lo: MusicalTime,
        hi: MusicalTime,
        make: Option<Command>,
        rest: f64,
    }
    let mut work: BTreeMap<LaneId, Work> = BTreeMap::new();
    // Lanes made here for a track, by what they drive.
    let mut made: Vec<(TrackId, AutomationTarget, LaneId)> = Vec::new();
    let mut puts: Vec<(LaneId, MusicalTime, MusicalTime, Vec<Breakpoint>)> = Vec::new();

    for m in moved.iter().filter(|m| m.to > m.from) {
        let (Some(src), Some(dst)) = (doc.track(m.track), doc.track(m.onto)) else {
            continue;
        };
        if m.track == m.onto && m.at == m.from {
            continue;
        }
        for l in &src.lanes {
            if l.curve.between(m.from, m.to).is_empty() {
                continue;
            }
            // Which lane it lands on.
            let onto: Option<LaneId> = if m.track == m.onto {
                Some(l.id)
            } else {
                match l.target {
                    AutomationTarget::SendLevel { .. }
                    | AutomationTarget::PluginParam { .. }
                    | AutomationTarget::PluginBypass { .. } => None,
                    target => (dst.lanes.iter().find(|d| d.target == target).map(|d| d.id))
                        .or_else(|| {
                            (made.iter())
                                .find(|(t, tg, _)| *t == dst.id && *tg == target)
                                .map(|(_, _, id)| *id)
                        })
                        .or_else(|| {
                            let id = ids.lane();
                            let default = dst.control(target).unwrap_or(l.default);
                            made.push((dst.id, target, id));
                            work.insert(
                                id,
                                Work {
                                    track: dst.id,
                                    curve: applause_model::curve::BreakpointCurve::new(default),
                                    lo: MusicalTime(i64::MAX),
                                    hi: MusicalTime(i64::MIN),
                                    make: Some(
                                        AutomationCommand::AddLane {
                                            track: dst.id,
                                            lane: id,
                                            target,
                                            default,
                                            scale: None,
                                        }
                                        .into(),
                                    ),
                                    rest: default,
                                },
                            );
                            Some(id)
                        }),
                }
            };
            let Some(onto) = onto else { continue };
            let mut whole = l.curve.clone();
            whole.pin(m.from);
            whole.pin(m.to);
            let by = m.at - m.from;
            let points: Vec<Breakpoint> = (whole.between(m.from, m.to).iter())
                .map(|p| Breakpoint { at: p.at + by, ..*p })
                .collect();
            puts.push((onto, m.at, m.to + by, points));
            if m.lift {
                let w = work.entry(l.id).or_insert_with(|| Work {
                    track: src.id,
                    curve: l.curve.clone(),
                    lo: MusicalTime(i64::MAX),
                    hi: MusicalTime(i64::MIN),
                    make: None,
                    rest: src.rest(l),
                });
                w.curve.overwrite(m.from, m.to, &[], w.rest);
                (w.lo, w.hi) = (w.lo.min(m.from), w.hi.max(m.to));
            }
            if !work.contains_key(&onto) {
                if let Some(d) = dst.lanes.iter().find(|d| d.id == onto) {
                    work.insert(
                        onto,
                        Work {
                            track: dst.id,
                            curve: d.curve.clone(),
                            lo: MusicalTime(i64::MAX),
                            hi: MusicalTime(i64::MIN),
                            make: None,
                            rest: dst.rest(d),
                        },
                    );
                }
            }
        }
    }
    // Everything up before anything is put down.
    for (lane, from, to, points) in &puts {
        if let Some(w) = work.get_mut(lane) {
            w.curve.overwrite(*from, *to, points, w.rest);
            (w.lo, w.hi) = (w.lo.min(*from), w.hi.max(*to));
        }
    }
    let mut out = Vec::new();
    for (lane, w) in work {
        if w.hi < w.lo {
            continue;
        }
        out.extend(w.make);
        let (lo, hi) = (MusicalTime((w.lo.0 - 1).max(0)), MusicalTime(w.hi.0 + 1));
        out.push(
            Rewrite {
                from: lo,
                to: hi,
                points: w.curve.between(lo, hi).to_vec(),
            }
            .command(w.track, lane),
        );
    }
    out
}

/// A switch pressed while its lane has it: the lane is flipped **from the
/// transport on**, up to its next point — or across the stretch picked out on
/// it. Park, press Mute, move on, press it again: a mute drawn without
/// drawing.
pub fn flip(
    doc: &Document,
    sel: &Selection,
    track: TrackId,
    target: AutomationTarget,
    at: MusicalTime,
) -> Option<Command> {
    let (_, l) = points::find(doc, on(doc, track, target)?)?;
    if !l.drives() || !target.is_switch() {
        return None;
    }
    let at = MusicalTime(at.0.max(0));
    let step = |at, value| Breakpoint {
        at,
        value,
        interp: Interp::Hold,
        tension: 0.0,
    };
    match sel.range_on(l.id).filter(|r| !r.is_empty()) {
        Some(range) => {
            let now = l.value_at(range.from)? >= 0.5;
            let value = f64::from(u8::from(!now));
            points::write(doc, range, vec![step(range.from, value)])
        }
        None => {
            let now = l.value_at(at)? >= 0.5;
            Some(
                AutomationCommand::SetPoint {
                    track,
                    lane: l.id,
                    at,
                    value: f64::from(u8::from(!now)),
                    interp: Interp::Hold,
                    tension: 0.0,
                }
                .into(),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::track::{Track, TrackKind};

    fn doc() -> Document {
        let mut t = Track::new(TrackId(1), TrackKind::Audio, "Vox".into());
        t.gain_db = -4.0;
        let bus = Track::new(TrackId(2), TrackKind::Bus, "Verb".into());
        Document {
            tracks: vec![t, bus].into(),
            ..Document::default()
        }
    }

    fn run(d: &mut Document, cmds: Vec<Command>) {
        for c in cmds {
            let events = d.apply(c.clone());
            assert!(
                !matches!(events.as_slice(), [applause_model::document::Event::Rejected { .. }]),
                "{c:?}: {events:?}"
            );
        }
    }

    /// The first track with a gain lane holding `points`.
    fn ride(points: &[(i64, f64)]) -> Document {
        let mut d = doc();
        let cmds = add(&d, TrackId(1), LaneId(5), AutomationTarget::TrackGain, None);
        run(&mut d, cmds);
        for (beat, value) in points {
            run(
                &mut d,
                vec![AutomationCommand::SetPoint {
                    track: TrackId(1),
                    lane: LaneId(5),
                    at: MusicalTime::BEAT * *beat,
                    value: *value,
                    interp: Interp::Linear,
                    tension: 0.0,
                }
                .into()],
            );
        }
        d
    }

    fn values(d: &Document) -> Vec<f64> {
        d.tracks[0].lanes[0].curve.points().iter().map(|p| p.value).collect()
    }

    const NO_RAMP: fn(LaneRange) -> MusicalTime = |_| MusicalTime(1);

    #[test]
    fn a_fader_moved_while_its_lane_has_it_moves_the_whole_ride() {
        let mut d = ride(&[(0, -12.0), (4, -6.0), (8, -18.0)]);
        let sel = Selection::new();
        let gain = AutomationTarget::TrackGain;
        // Taken hold of at beat 2, where the lane reads −9.
        let at = MusicalTime::BEAT * 2;
        let trim = Trim::begin(&d, &sel, TrackId(1), gain, at, NO_RAMP).unwrap();
        // Up to −7, in three frames of a drag, with the transport moving on.
        for value in [-8.5, -8.0, -7.0] {
            let cmd = trim.to(&d, value).unwrap();
            run(&mut d, vec![cmd]);
        }
        assert_eq!(values(&d), vec![-10.0, -4.0, -16.0], "two decibels up, the shape kept");
        // Held still, nothing more happens.
        let cmd = trim.to(&d, -7.0).unwrap();
        run(&mut d, vec![cmd]);
        assert_eq!(values(&d), vec![-10.0, -4.0, -16.0]);

        // Pushed past the top, the ride stops where its highest point meets
        // it and keeps its shape; and it comes back down by as much.
        let cmd = trim.to(&d, 30.0).unwrap();
        run(&mut d, vec![cmd]);
        assert_eq!(values(&d), vec![0.0, 6.0, -6.0]);
        let cmd = trim.to(&d, -9.0).unwrap();
        run(&mut d, vec![cmd]);
        assert_eq!(values(&d), vec![-12.0, -6.0, -18.0], "back where it was taken hold of");

        // Nothing to trim on a lane that drives nothing, or with no lane.
        let empty = ride(&[]);
        assert!(Trim::begin(&empty, &sel, TrackId(1), gain, at, NO_RAMP).is_none());
        assert!(Trim::begin(&d, &sel, TrackId(1), AutomationTarget::TrackPan, at, NO_RAMP).is_none());
    }

    #[test]
    fn with_a_stretch_picked_out_the_fader_moves_only_that() {
        let mut d = ride(&[(0, -12.0), (16, -12.0)]);
        let mut sel = Selection::new();
        let stretch = LaneRange::new(TrackId(1), LaneId(5), MusicalTime::BEAT * 4, MusicalTime::BEAT * 8);
        sel.set_range(Some(stretch));
        // The transport is nowhere near it.
        let trim = Trim::begin(&d, &sel, TrackId(1), AutomationTarget::TrackGain, MusicalTime::ZERO, |_| {
            MusicalTime::BEAT
        })
        .unwrap();
        for value in [-11.0, -9.0] {
            let cmd = trim.to(&d, value).unwrap();
            run(&mut d, vec![cmd]);
        }
        let read = |beat: i64| d.tracks[0].lanes[0].curve.value_at(MusicalTime::BEAT * beat);
        assert_eq!((read(4), read(6), read(8)), (-9.0, -9.0, -9.0), "the stretch, by three");
        assert_eq!((read(0), read(3), read(9), read(16)), (-12.0, -12.0, -12.0, -12.0));
    }

    #[test]
    fn what_is_under_a_clip_goes_where_the_clip_goes() {
        let mut d = doc();
        let gain = AutomationTarget::TrackGain;
        let cmds = add(&d, TrackId(1), LaneId(5), gain, None);
        run(&mut d, cmds);
        let point = |beat: i64, value: f64| -> Command {
            AutomationCommand::SetPoint {
                track: TrackId(1),
                lane: LaneId(5),
                at: MusicalTime::BEAT * beat,
                value,
                interp: Interp::Linear,
                tension: 0.0,
            }
            .into()
        };
        // Flat at −4, a swell under beats 4..8 (up to +2 at 6), flat again.
        run(&mut d, vec![point(0, -4.0), point(4, -4.0), point(6, 2.0), point(8, -4.0), point(32, -4.0)]);
        let read = |d: &Document, beat: i64| d.tracks[0].lanes[0].curve.value_at(MusicalTime::BEAT * beat);
        let clip = |by: i64| Carried {
            track: TrackId(1),
            from: MusicalTime::BEAT * 4,
            to: MusicalTime::BEAT * 8,
            by: MusicalTime::BEAT * by,
            len: MusicalTime::BEAT * 4,
        };

        // Eight beats later: the swell is at 12..16 and where it was is flat.
        let mut later = d.clone();
        let cmds = carry(&d, &[clip(8)]);
        assert_eq!(cmds.len(), 1, "one rewrite of the one lane with anything under the clip");
        run(&mut later, cmds);
        assert_eq!((read(&later, 4), read(&later, 6), read(&later, 8)), (-4.0, -4.0, -4.0));
        assert_eq!((read(&later, 12), read(&later, 14), read(&later, 16)), (-4.0, 2.0, -4.0));
        assert_eq!(read(&later, 13), -1.0, "the same shape");

        // Two beats later, over part of where it was: the same, and nothing
        // of the old one left behind.
        let mut near = d.clone();
        run(&mut near, carry(&d, &[clip(2)]));
        assert_eq!((read(&near, 5), read(&near, 6), read(&near, 8), read(&near, 10)), (-4.0, -4.0, 2.0, -4.0));

        // Past the start of the song a clip stops, and so does its shape.
        let mut early = d.clone();
        run(&mut early, carry(&d, &[Carried { by: MusicalTime::BEAT * -6, ..clip(0) }]));
        assert_eq!((read(&early, 0), read(&early, 2), read(&early, 4), read(&early, 6)), (-4.0, 2.0, -4.0, -4.0));

        // Nothing under the clip, nothing to carry; and not at all for a clip
        // that did not move, or on another track.
        let elsewhere = Carried { from: MusicalTime::BEAT * 16, to: MusicalTime::BEAT * 20, ..clip(4) };
        assert!(carry(&d, &[elsewhere]).is_empty());
        assert!(carry(&d, &[clip(0)]).is_empty());
        assert!(carry(&d, &[Carried { track: TrackId(2), ..clip(4) }]).is_empty());
        assert!(carry(&d, &[]).is_empty());

        // Two clips changing places take a shape each and do not write over
        // each other's: a dip under 12..16 swaps with the swell.
        run(&mut d, vec![point(12, -4.0), point(14, -20.0), point(16, -4.0)]);
        let dip = Carried {
            track: TrackId(1),
            from: MusicalTime::BEAT * 12,
            to: MusicalTime::BEAT * 16,
            by: MusicalTime::BEAT * -8,
            len: MusicalTime::BEAT * 4,
        };
        let mut swapped = d.clone();
        run(&mut swapped, carry(&d, &[clip(8), dip]));
        assert_eq!((read(&swapped, 6), read(&swapped, 14)), (-20.0, 2.0));
        assert_eq!((read(&swapped, 4), read(&swapped, 8), read(&swapped, 10), read(&swapped, 20)), (-4.0, -4.0, -4.0, -4.0));
    }

    #[test]
    fn a_mute_pressed_while_its_lane_has_it_is_written_from_the_transport_on() {
        let mut d = doc();
        let mute = AutomationTarget::TrackMute;
        let cmds = add(&d, TrackId(1), LaneId(5), mute, None);
        run(&mut d, cmds);
        let sel = Selection::new();
        assert!(flip(&d, &sel, TrackId(1), mute, MusicalTime::BEAT).is_none(), "nothing drives yet");
        let point = |beat: i64, value: f64| -> Command {
            AutomationCommand::SetPoint {
                track: TrackId(1),
                lane: LaneId(5),
                at: MusicalTime::BEAT * beat,
                value,
                interp: Interp::Hold,
                tension: 0.0,
            }
            .into()
        };
        run(&mut d, vec![point(0, 0.0), point(8, 0.0)]);
        // Parked at beat 2 and pressed: muted from there to the next point.
        let cmd = flip(&d, &sel, TrackId(1), mute, MusicalTime::BEAT * 2).unwrap();
        run(&mut d, vec![cmd]);
        let read = |d: &Document, beat: i64| d.tracks[0].lanes[0].curve.value_at(MusicalTime::BEAT * beat);
        assert_eq!((read(&d, 1), read(&d, 2), read(&d, 7), read(&d, 8)), (0.0, 1.0, 1.0, 0.0));
        // And again at beat 4: open again from there.
        let cmd = flip(&d, &sel, TrackId(1), mute, MusicalTime::BEAT * 4).unwrap();
        run(&mut d, vec![cmd]);
        assert_eq!((read(&d, 3), read(&d, 4), read(&d, 7)), (1.0, 0.0, 0.0));

        // Across a stretch picked out on the lane, wherever the transport is.
        let mut sel = Selection::new();
        sel.set_range(Some(LaneRange::new(
            TrackId(1),
            LaneId(5),
            MusicalTime::BEAT * 5,
            MusicalTime::BEAT * 6,
        )));
        let cmd = flip(&d, &sel, TrackId(1), mute, MusicalTime::ZERO).unwrap();
        run(&mut d, vec![cmd]);
        assert_eq!((read(&d, 4), read(&d, 5), read(&d, 7)), (0.0, 1.0, 0.0));
    }

    #[test]
    fn a_new_lane_is_empty_and_rests_where_its_control_is() {
        let mut d = doc();
        let cmds = add(&d, TrackId(1), LaneId(5), AutomationTarget::TrackGain, None);
        run(&mut d, cmds);
        let l = &d.tracks[0].lanes[0];
        assert_eq!((l.default, l.drives()), (-4.0, false));
        assert_eq!(on(&d, TrackId(1), AutomationTarget::TrackGain), Some(LaneId(5)));
        assert_eq!(on(&d, TrackId(1), AutomationTarget::TrackPan), None);
        assert!(add(&d, TrackId(99), LaneId(6), AutomationTarget::TrackPan, None).is_empty());
    }

    #[test]
    fn a_lane_for_a_send_that_is_not_there_makes_the_send_shut() {
        let mut d = doc();
        let target = AutomationTarget::SendLevel { dest: TrackId(2) };
        let cmds = add(&d, TrackId(1), LaneId(5), target, None);
        run(&mut d, cmds);
        let t = &d.tracks[0];
        assert_eq!(t.sends.len(), 1);
        assert_eq!(t.sends[0].level_db, GAIN_MIN as f32);
        assert_eq!(t.lanes[0].default, GAIN_MIN);
        // And one for a send that is: the send is left as it stands.
        let mut d = doc();
        d.apply(RoutingCommand::AddSend {
            id: TrackId(1),
            dest: TrackId(2),
            level_db: -9.0,
            pre: true,
        });
        let cmds = add(&d, TrackId(1), LaneId(5), target, None);
        assert_eq!(cmds.len(), 1);
        run(&mut d, cmds);
        assert_eq!(d.tracks[0].lanes[0].default, -9.0);
    }
}
