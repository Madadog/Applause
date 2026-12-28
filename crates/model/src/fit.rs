//! **A stroke, as the few points a careful hand would have put down.**
//!
//! What comes in is where a pointer went, or a fader: many samples, with the
//! hand's tremble in them. What goes out is a curve of as few points as follow
//! it, joined by the shapes a segment can have ([`Interp`] and its bend): one
//! bent segment where the stroke bends, a corner where it has a corner, a line
//! where it meant a line.
//!
//! All of it is judged in **points of the screen**, because that is where the
//! hand was looking: how much of a wobble is nothing, how sharp a turn is a
//! corner and how far the curve may be from the stroke are the same at any zoom
//! and for any lane. [`Sight`] says how large things are there.
//!
//! The way through it:
//!
//! 1. the stroke is walked in even steps along itself, so a steep part of it
//!    counts for as much as a flat one;
//! 2. where it turns sharply is a corner, which is kept;
//! 3. between corners it is smoothed, lightly;
//! 4. of all the ways of cutting what is between two corners into segments,
//!    the one with the fewest that stays close enough is taken, and among those
//!    the closest.
//!
//! A segment is tried as it will be drawn: straight, bent or an S in the lane's
//! own *values*, and looked at on the lane's *travel*. On a fader or a filter
//! the two are not the same line.

use applause_time::MusicalTime;

use crate::curve::{shape, Breakpoint, Interp, BEND};

/// How large the lane is drawn, in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sight {
    /// From one beat to the next.
    pub beat: f64,
    /// From the bottom of the lane to the top.
    pub height: f64,
}

/// What may join two points.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Joins {
    /// Straight lines, bends and S shapes.
    Any,
    /// Straight lines and nothing else, for a curve that has no more.
    Straight,
}

/// How far from the smoothed stroke the curve may be: this, and in a tall lane
/// a share of its height, up to a third as far again.
const NEAR: f64 = 2.8;
const NEAR_SHARE: f64 = 0.025;
/// How much further a segment may be from it while its ends are still on the
/// stroke. Moved off it a little they halve what is left: an arch is followed
/// best by a curve that begins under it and passes over its top.
const LOOSE: f64 = 2.0;
/// The most an end is moved off the stroke.
const SHIFT: f64 = 3.0;
/// The stroke is walked in steps this long.
const STEP: f64 = 2.0;
/// How much of the stroke either side of a place is smoothed into it: the
/// spread of a bell curve.
const SMOOTH: f64 = 5.0;
/// How far either side of a place its direction is taken from.
const ARM: f64 = 12.0;
/// A turn sharper than this between the two is a corner: 50 degrees. One
/// sharper than the second, 34 degrees, is if the stroke has turned no more than
/// so much further twice as far out, as a bend would have.
const CORNER: f64 = 0.87;
const LESS: f64 = 0.6;
const FURTHER: f64 = 1.2;
/// A point may go at every one of these along the stroke, and at its corners.
const PLACES: f64 = 12.0;
/// How many of those are thought about at once.
const AHEAD: usize = 48;
/// How many places a segment is held to, if it is not a long one: while it is
/// looked for, and once it is found.
const HELD_ROUGH: usize = 20;
const HELD: usize = 30;
/// What a segment costs beside its error, which is what makes them few; and a
/// bend has to earn that it is not a straight line.
const LINE: f64 = 1.0;
const BEND_COST: f64 = 1.08;
const S_COST: f64 = 1.1;
/// A line that climbs or falls no more than this from end to end is level.
const LEVEL: f64 = 1.5;

/// How well a bend is chosen: near enough to tell whether it would do, or the
/// best there is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Care {
    Rough,
    Fine,
}

/// A place on the stroke, and what the lane's value is there.
#[derive(Clone, Copy, Debug)]
struct Spot {
    x: f64,
    y: f64,
    value: f64,
}

/// What joins one place to another, and how well.
#[derive(Clone, Copy, Debug)]
struct Join {
    interp: Interp,
    tension: f64,
    /// How far it is from the stroke at worst.
    worst: f64,
    cost: f64,
}

/// A point of the curve: at which place of the stroke, how far off it, and
/// what goes on from it.
#[derive(Clone, Copy, Debug)]
struct Knot {
    place: usize,
    at: Spot,
    join: Join,
}

/// The curve through a stroke. `stroke` is where the hand was, in time order,
/// as travel: 0 at the bottom of the lane and 1 at the top. `value` turns a
/// travel into the lane's own units, and `travel` a value back.
///
/// The first point is where the stroke began and the last where it ended.
/// Samples that are not numbers, or that go back in time, are passed over; of
/// two at one position the later counts.
pub fn fit(
    stroke: &[(MusicalTime, f64)],
    sight: Sight,
    joins: Joins,
    value: impl Fn(f64) -> f64,
    travel: impl Fn(f64) -> f64,
) -> Vec<Breakpoint> {
    let clean = in_order(stroke);
    let (Some(first), Some(last)) = (clean.first().copied(), clean.last().copied()) else {
        return Vec::new();
    };
    if first.0 == last.0 {
        return vec![Breakpoint::new(first.0, value(first.1), Interp::Linear)];
    }
    let tick = sight.beat.max(1e-3) / MusicalTime::BEAT.0 as f64;
    let height = sight.height.max(1.0);
    let lane = Lane {
        height,
        near: (height * NEAR_SHARE).clamp(NEAR, NEAR * 4.0 / 3.0),
        value: &value,
        travel: &travel,
        joins,
    };
    let screen: Vec<(f64, f64)> = (clean.iter())
        .map(|(at, t)| ((*at - first.0).0 as f64 * tick, t * lane.height))
        .collect();
    let mut line = walk(&screen);
    let corners = corners(&line);
    sharpen(&mut line, &corners);
    let mut spots: Vec<Spot> = Vec::with_capacity(line.len());
    for w in corners.windows(2) {
        let stretch = smoothed(&line[w[0]..=w[1]]);
        let shared = usize::from(w[0] > 0);
        spots.extend(
            stretch
                .into_iter()
                .skip(shared)
                .map(|(x, y)| lane.spot(x, y)),
        );
    }

    let mut knots: Vec<Knot> = Vec::new();
    for w in corners.windows(2) {
        knots.extend(lane.along(&spots, w[0], w[1], lane.near * LOOSE));
    }
    let end = spots.len() - 1;
    let mut ends = lane.settle(&spots, &corners, &mut knots);
    if lane.again(&spots, &mut knots) {
        ends = lane.settle(&spots, &corners, &mut knots);
    }
    lane.level(&mut knots, &mut ends);

    let mut out: Vec<Breakpoint> = Vec::with_capacity(knots.len() + 1);
    for k in knots.iter().filter(|k| k.place < end) {
        let at = first.0 + MusicalTime((k.at.x / tick).round() as i64);
        // Two of them can be on one tick, where the stroke goes straight up.
        if at < last.0 && out.last().is_none_or(|p| p.at < at) {
            out.push(Breakpoint::new(at, k.at.value, k.join.interp).bent(k.join.tension));
        }
    }
    out.push(Breakpoint::new(last.0, ends.value, Interp::Linear));
    out
}

/// The samples that are numbers, each later than the one before it.
fn in_order(stroke: &[(MusicalTime, f64)]) -> Vec<(MusicalTime, f64)> {
    let mut clean: Vec<(MusicalTime, f64)> = Vec::with_capacity(stroke.len());
    for &(at, travel) in stroke {
        if !travel.is_finite() {
            continue;
        }
        let travel = travel.clamp(0.0, 1.0);
        match clean.last_mut() {
            Some(last) if last.0 == at => last.1 = travel,
            Some(last) if last.0 > at => {}
            _ => clean.push((at, travel)),
        }
    }
    clean
}

/// The stroke in even steps along itself, both its ends among them.
fn walk(line: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let far = |a: (f64, f64), b: (f64, f64)| (b.0 - a.0).hypot(b.1 - a.1);
    let long: f64 = line.windows(2).map(|w| far(w[0], w[1])).sum();
    let steps = (long / STEP).ceil().max(1.0);
    let step = long / steps;
    let mut out = vec![line[0]];
    let mut before = 0.0;
    for w in line.windows(2) {
        let len = far(w[0], w[1]);
        while (out.len() as f64) < steps && out.len() as f64 * step <= before + len {
            let u = (out.len() as f64 * step - before) / len.max(1e-12);
            let on = |a: f64, b: f64| a + (b - a) * u;
            out.push((on(w[0].0, w[1].0), on(w[0].1, w[1].1)));
        }
        before += len;
    }
    out.push(line[line.len() - 1]);
    out
}

/// Which places are corners, and the two ends.
fn corners(line: &[(f64, f64)]) -> Vec<usize> {
    let last = line.len() - 1;
    let arm = (ARM / STEP) as usize;
    let turn = |i: usize, arm: usize| {
        let (a, p, b) = (line[i - arm], line[i], line[i + arm]);
        let (u, v) = ((p.0 - a.0, p.1 - a.1), (b.0 - p.0, b.1 - p.1));
        (u.0 * v.1 - u.1 * v.0).atan2(u.0 * v.0 + u.1 * v.1).abs()
    };
    let mut out = vec![0];
    if last > 2 * arm {
        let turns: Vec<f64> = (arm..=last - arm).map(|i| turn(i, arm)).collect();
        for (k, t) in turns.iter().enumerate() {
            let near = &turns[k.saturating_sub(arm)..(k + arm + 1).min(turns.len())];
            let i = k + arm;
            // The sharpest of those about it, and the first of two as sharp.
            let sharpest = near.iter().all(|n| n <= t);
            let bend = || turn(i, (2 * arm).min(i).min(last - i)) > t * FURTHER;
            let sharp = *t > CORNER || *t > LESS && !bend();
            if sharp && sharpest && out.last().is_none_or(|o| i - o > arm / 2) {
                out.push(i);
            }
        }
    }
    out.push(last);
    out
}

/// Put each corner where the lines on either side of it meet, which a hand goes
/// round a little, and each end on the line it goes off in.
fn sharpen(line: &mut [(f64, f64)], corners: &[usize]) {
    let last = line.len() - 1;
    let arm = (ARM / STEP) as usize;
    // The middle of a few places, and which way they go.
    let run = |some: &[(f64, f64)]| {
        let n = some.len() as f64;
        let (x, y) = some
            .iter()
            .fold((0.0, 0.0), |m, p| (m.0 + p.0 / n, m.1 + p.1 / n));
        let (mut xx, mut xy, mut yy) = (0.0, 0.0, 0.0);
        for p in some {
            let (dx, dy) = (p.0 - x, p.1 - y);
            (xx, xy, yy) = (xx + dx * dx, xy + dx * dy, yy + dy * dy);
        }
        let way = 0.5 * (2.0 * xy).atan2(xx - yy);
        ((x, y), (way.cos(), way.sin()))
    };
    let mut to: Vec<(usize, (f64, f64))> = Vec::new();
    for (k, &c) in corners.iter().enumerate() {
        let before = corners.get(k.wrapping_sub(1)).map(|b| (c - b).min(arm + 1));
        let after = corners.get(k + 1).map(|a| (a - c).min(arm + 1));
        // Not the very corner: that is where the hand cut it.
        let left = before.filter(|n| *n > 3).map(|n| run(&line[c - n..=c - 2]));
        let right = after.filter(|n| *n > 3).map(|n| run(&line[c + 2..=c + n]));
        let at = line[c];
        let (Some((p, u)), Some((q, v))) = (left, right) else {
            let Some((p, u)) = left.or(right).filter(|_| c == 0 || c == last) else {
                continue;
            };
            // An end stays where it is in time.
            if u.0.abs() > 0.7 {
                let y = p.1 + (at.0 - p.0) * u.1 / u.0;
                to.push((c, (at.0, at.1 + (y - at.1).clamp(-SHIFT, SHIFT))));
            }
            continue;
        };
        let across = u.0 * v.1 - u.1 * v.0;
        if across.abs() < 0.3 {
            continue;
        }
        let far = ((q.0 - p.0) * v.1 - (q.1 - p.1) * v.0) / across;
        let meet = (p.0 + u.0 * far, p.1 + u.1 * far);
        let between = line[c - 2].0 - STEP <= meet.0 && meet.0 <= line[c + 2].0 + STEP;
        if between && (meet.0 - at.0).hypot(meet.1 - at.1) < ARM * 0.6 {
            to.push((c, meet));
        }
    }
    for (c, p) in to {
        line[c] = p;
        // Nothing about it is on the other side of it.
        line[..c]
            .iter_mut()
            .rev()
            .take(3)
            .for_each(|q| q.0 = q.0.min(p.0));
        line[c + 1..]
            .iter_mut()
            .take(3)
            .for_each(|q| q.0 = q.0.max(p.0));
    }
}

/// A stretch without its tremble. Its ends stay.
fn smoothed(line: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let last = line.len() - 1;
    let wide = (SMOOTH / STEP * 2.5) as usize;
    let weigh = |k: usize| (-0.5 * (k as f64 * STEP / SMOOTH).powi(2)).exp();
    let weights: Vec<f64> = (0..=wide).map(weigh).collect();
    (0..line.len())
        .map(|i| {
            // As far on the one side as on the other, or the ends would pull.
            let reach = wide.min(i).min(last - i);
            let (mut x, mut y, mut all) = (line[i].0, line[i].1, 1.0);
            for k in 1..=reach {
                x += weights[k] * (line[i - k].0 + line[i + k].0);
                y += weights[k] * (line[i - k].1 + line[i + k].1);
                all += 2.0 * weights[k];
            }
            (x / all, y / all)
        })
        .collect()
}

struct Lane<'a> {
    height: f64,
    /// How far from the stroke a segment may be in the end.
    near: f64,
    value: &'a dyn Fn(f64) -> f64,
    travel: &'a dyn Fn(f64) -> f64,
    joins: Joins,
}

impl Lane<'_> {
    fn spot(&self, x: f64, y: f64) -> Spot {
        let y = y.clamp(0.0, self.height);
        let value = (self.value)(y / self.height);
        Spot { x, y, value }
    }

    /// The segments from the place `from` to the place `to`, which have no
    /// corner between them.
    fn along(&self, spots: &[Spot], from: usize, to: usize, loose: f64) -> Vec<Knot> {
        let every = (PLACES / STEP) as usize;
        let count = ((to - from) / every).max(1);
        let places: Vec<usize> = (0..=count)
            .map(|k| from + (to - from) * k / count)
            .collect();
        let mut out: Vec<Knot> = Vec::new();
        let mut a = 0;
        while a < count {
            // A long stretch is gone through a part at a time, and the last
            // segment of a part, which its end cut short, is looked for again.
            let b = (a + AHEAD).min(count);
            let mut some = self.cut(spots, &places[a..=b], loose);
            if b < count && some.len() > 1 {
                some.pop();
                let next = some.last().map_or(b, |k| k.0 .1);
                a = places.partition_point(|p| *p < next);
            } else {
                a = b;
            }
            out.extend(some.into_iter().map(|((place, _), join)| Knot {
                place,
                at: spots[place],
                join,
            }));
        }
        self.merge(spots, &mut out, to, loose);
        out
    }

    /// The best way of joining the first of `places` to the last: the segments
    /// that cost least, each with where it begins and ends.
    fn cut(&self, spots: &[Spot], places: &[usize], loose: f64) -> Vec<((usize, usize), Join)> {
        let last = places.len() - 1;
        let between = |a: usize, b: usize| {
            let run = &spots[places[a]..=places[b]];
            self.join(run, run[0], run[run.len() - 1], Care::Rough)
        };
        let whole = between(0, last);
        if whole.worst <= loose {
            return vec![((places[0], places[last]), whole)];
        }
        // The least cost of reaching each place, from where, and how.
        let mut best: Vec<(f64, usize, Join)> = vec![(f64::INFINITY, 0, whole); last + 1];
        best[0].0 = 0.0;
        for a in 0..last {
            let mut missed = 0;
            for b in a + 1..=last {
                let run = &spots[places[a]..=places[b]];
                if b > a + 1 && turns_back(run, loose) {
                    break;
                }
                let join = between(a, b);
                if join.worst > loose && b > a + 1 {
                    // What cannot be followed this far may be a little further
                    // on, and not much.
                    missed += 1;
                    if missed > 2 {
                        break;
                    }
                    continue;
                }
                let cost = best[a].0 + join.cost;
                if cost < best[b].0 {
                    best[b] = (cost, a, join);
                }
            }
        }
        let mut out = Vec::new();
        let mut at = last;
        while at > 0 {
            let (_, before, join) = best[at];
            out.push(((places[before], places[at]), join));
            at = before;
        }
        out.reverse();
        out
    }

    /// Take out the points that are not needed.
    fn merge(&self, spots: &[Spot], knots: &mut Vec<Knot>, to: usize, loose: f64) {
        let mut k = 1;
        while k < knots.len() {
            let (a, b) = (knots[k - 1].place, knots.get(k + 1).map_or(to, |n| n.place));
            let run = &spots[a..=b];
            let one = match turns_back(run, loose) {
                true => None,
                false => Some(self.join(run, run[0], run[run.len() - 1], Care::Fine)),
            };
            match one.filter(|j| j.worst <= loose) {
                Some(join) => {
                    knots[k - 1].join = join;
                    knots.remove(k);
                }
                None => k += 1,
            }
        }
    }

    /// Move each point to where the segments either side of it are nearest to
    /// the stroke: up or down, and along it unless it is a corner. Returns the
    /// end of the last one.
    fn settle(&self, spots: &[Spot], corners: &[usize], knots: &mut [Knot]) -> Spot {
        let last = spots.len() - 1;
        let mut end = spots[last];
        for _ in 0..2 {
            for k in 0..=knots.len() {
                let before = k.checked_sub(1).map(|j| knots[j]);
                let after = match knots.get(k + 1) {
                    Some(n) => (n.place, n.at),
                    None => (last, end),
                };
                let sides = |place: usize, at: Spot| {
                    let left =
                        before.map(|a| self.join(&spots[a.place..=place], a.at, at, Care::Fine));
                    let right = (k < knots.len())
                        .then(|| self.join(&spots[place..=after.0], at, after.1, Care::Fine));
                    let cost = [left, right]
                        .into_iter()
                        .flatten()
                        .map(|j| j.cost)
                        .sum::<f64>();
                    (cost, left, right)
                };
                let (mut place, mut at) = knots.get(k).map_or((last, end), |n| (n.place, n.at));
                let mut best = sides(place, at);
                let still = corners.contains(&place);
                for (up, along) in [(1.5, 3), (0.75, 1), (0.4, 1)] {
                    for (dy, by) in [(up, 0), (-up, 0), (0.0, along), (0.0, -along)] {
                        let least = before.map_or(0, |a| a.place);
                        let to = place.saturating_add_signed(by);
                        let room = !still && least + 2 < to && to + 2 < after.0;
                        if by != 0 && !room {
                            continue;
                        }
                        let on = spots[to];
                        let y = on.y + (at.y - spots[place].y) + dy;
                        let there = self.spot(on.x, y.clamp(on.y - SHIFT, on.y + SHIFT));
                        let tried = sides(to, there);
                        if tried.0 < best.0 - 1e-3 {
                            (place, at, best) = (to, there, tried);
                        }
                    }
                }
                match knots.get_mut(k) {
                    Some(n) => (n.place, n.at, n.join) = (place, at, best.2.unwrap_or(n.join)),
                    None => end = at,
                }
                if let (Some(j), Some(join)) = (k.checked_sub(1), best.1) {
                    knots[j].join = join;
                }
            }
        }
        end
    }

    /// Cut again what is still too far from the stroke. Whether anything was.
    fn again(&self, spots: &[Spot], knots: &mut Vec<Knot>) -> bool {
        let last = spots.len() - 1;
        let mut out: Vec<Knot> = Vec::with_capacity(knots.len() + 2);
        for (k, n) in knots.iter().enumerate() {
            let to = knots.get(k + 1).map_or(last, |n| n.place);
            out.push(*n);
            if n.join.worst > self.near * 1.15 && to - n.place > 8 {
                out.pop();
                out.extend(self.along(spots, n.place, to, self.near));
            }
        }
        let more = out.len() > knots.len();
        *knots = out;
        more
    }

    /// Lines that all but lie level do.
    fn level(&self, knots: &mut [Knot], end: &mut Spot) {
        for k in 0..knots.len() {
            let to = knots.get(k + 1).map_or(*end, |n| n.at);
            let (from, join) = (knots[k].at, knots[k].join);
            let line = join.interp == Interp::Linear && join.tension == 0.0;
            if !line || (from.y - to.y).abs() > LEVEL {
                continue;
            }
            let y = (from.y + to.y) * 0.5;
            knots[k].at = self.spot(from.x, y);
            match knots.get_mut(k + 1) {
                Some(n) => n.at = self.spot(n.at.x, y),
                None => *end = self.spot(end.x, y),
            }
        }
    }

    /// The segment from `a` to `b` that is nearest to `spots`, which are what
    /// lies between.
    fn join(&self, spots: &[Spot], a: Spot, b: Spot, care: Care) -> Join {
        let held = match care {
            Care::Rough => HELD_ROUGH,
            Care::Fine => HELD,
        };
        // Close enough together that nothing falls between them.
        let every = (spots.len() / held).clamp(1, (ARM / STEP) as usize);
        let held: Vec<Spot> = spots.iter().step_by(every).copied().collect();
        let of = |interp: Interp, tension: f64, cost: f64| {
            let (worst, far) = self.off(&held, (a, b), interp, tension);
            Join {
                interp,
                tension,
                worst,
                cost: cost + far / (self.near * LOOSE).powi(2),
            }
        };
        let line = of(Interp::Linear, 0.0, LINE);
        // Nothing bends to be a hair nearer, nor what is all but level.
        let bends = self.joins == Joins::Any && (a.y - b.y).abs() > 2.0 * NEAR;
        if !bends || line.worst < 0.8 {
            return line;
        }
        let few: Vec<Spot> = spots
            .iter()
            .step_by((spots.len() / 10).max(1))
            .copied()
            .collect();
        let mut best = line;
        for (interp, cost) in [(Interp::Linear, BEND_COST), (Interp::Smooth, S_COST)] {
            let join = of(interp, self.bend(&few, (a, b), interp, care), cost);
            if join.cost < best.cost {
                best = join;
            }
        }
        best
    }

    /// How far a segment has to be bent to follow `spots`.
    fn bend(&self, spots: &[Spot], (a, b): (Spot, Spot), interp: Interp, care: Care) -> f64 {
        let (wide, tall) = ((b.x - a.x).max(1e-9), b.value - a.value);
        // Taken from each place by itself, the middle ones telling most.
        let (mut sum, mut all) = (0.0, 0.0);
        for s in spots {
            let (u, v) = ((s.x - a.x) / wide, (s.value - a.value) / tall);
            if !(0.04..=0.96).contains(&u) || !(0.01..=0.99).contains(&v) {
                continue;
            }
            let odds = |x: f64| (x / (1.0 - x)).ln();
            match interp {
                // Its middle is e^(k/2) from being half way.
                Interp::Linear => {
                    let weight = u * (1.0 - u);
                    let half = v.powf(std::f64::consts::LN_2 / -u.ln());
                    sum += weight * -2.0 * odds(half.clamp(1e-4, 1.0 - 1e-4)) / BEND;
                    all += weight;
                }
                // Its odds are those of its time, to a power.
                _ => {
                    sum += odds(u) * odds(v);
                    all += odds(u) * odds(u);
                }
            }
        }
        if all <= 0.0 {
            return 0.0;
        }
        let mut mid = match interp {
            Interp::Linear => sum / all,
            _ => ((sum / all).max(0.1) / 2.0).log2() / 2.0,
        };
        mid = mid.clamp(-1.0, 1.0);
        if care == Care::Rough {
            return mid;
        }
        let off = |t: f64| self.off(spots, (a, b), interp, t).1;
        let (mut least, mut step) = (off(mid), 0.08);
        for _ in 0..4 {
            for t in [mid - step, mid + step] {
                let e = off(t);
                if e < least {
                    (least, mid) = (e, t);
                    break;
                }
            }
            step *= 0.5;
        }
        (mid.clamp(-1.0, 1.0) * 100.0).round() / 100.0
    }

    /// How far `spots` are from the segment between `a` and `b`: at worst, and
    /// the mean of the squares, in which the far ones count for more.
    fn off(
        &self,
        spots: &[Spot],
        (a, b): (Spot, Spot),
        interp: Interp,
        tension: f64,
    ) -> (f64, f64) {
        let (wide, tall) = ((b.x - a.x).max(1e-9), b.value - a.value);
        let (low, high) = (a.y.min(b.y), a.y.max(b.y));
        let (mut worst, mut sum) = (0f64, 0f64);
        for s in spots {
            let u = ((s.x - a.x) / wide).clamp(0.0, 1.0);
            let drawn = (self.travel)(a.value + tall * shape(interp, tension, u)) * self.height;
            // Up or down to it, and across to it: how far it is from a slope
            // is less than either. Past the ends of it there is only up.
            let inside = s.y.clamp(low, high);
            let past = (s.y - inside).abs();
            let up = (inside - drawn).abs();
            let mut off = past + up;
            if up > 0.5 && tall != 0.0 {
                let value = match past > 0.0 {
                    true => (self.value)(inside / self.height),
                    false => s.value,
                };
                let v = (value - a.value) / tall;
                let across = (when(interp, tension, v) - u).abs() * wide;
                off = past + up * across / up.hypot(across).max(1e-12);
            }
            worst = worst.max(off);
            sum += off.powi(4);
        }
        (worst, (sum / spots.len() as f64).sqrt())
    }
}

/// Whether a stretch goes up and comes back down, or the other way, by more
/// than a segment that does neither could be near to.
fn turns_back(spots: &[Spot], loose: f64) -> bool {
    let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut up, mut down) = (0f64, 0f64);
    for s in spots {
        (low, high) = (low.min(s.y), high.max(s.y));
        (up, down) = (up.max(s.y - low), down.max(high - s.y));
    }
    up.min(down) > 2.0 * loose
}

/// How far along its time a segment is where it is `v` of the way along its
/// values: the other way round from [`shape`].
fn when(interp: Interp, tension: f64, v: f64) -> f64 {
    let v = v.clamp(0.0, 1.0);
    match interp {
        Interp::Hold => 1.0,
        Interp::Linear => {
            let k = tension * BEND;
            match k.abs() < 1e-6 {
                true => v,
                false => (v * k.exp_m1()).ln_1p() / k,
            }
        }
        Interp::Smooth => {
            let p = 2.0 * 4f64.powf(tension);
            let (a, b) = (v.powf(1.0 / p), (1.0 - v).powf(1.0 / p));
            a / (a + b)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::curve::BreakpointCurve;

    const SIGHT: Sight = Sight {
        beat: 48.0,
        height: 100.0,
    };

    /// A hand that follows `line`, given in points of the screen: a sample every
    /// few points, a quick tremble and a slow sway of about a point each, and
    /// the whole points a mouse has.
    fn drawn(line: &[(f64, f64)], seed: u64) -> Vec<(f64, f64)> {
        let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        // From -1 to 1, the middle of it the likeliest.
        let mut any = || {
            let mut one = || {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                (state >> 11) as f64 / (1u64 << 53) as f64
            };
            one() + one() + one() - 1.5
        };
        let (mut quick, mut sway) = (0.0, 0.0);
        let mut out: Vec<(f64, f64)> = Vec::new();
        let mut due = 0.0;
        for w in line.windows(2) {
            let long = (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1);
            while due <= long {
                let u = due / long.max(1e-9);
                quick = 0.65 * quick + any();
                sway = 0.94 * sway + 0.3 * any();
                let x = (w[0].0 + (w[1].0 - w[0].0) * u + 0.4 * quick).round();
                let y = (w[0].1 + (w[1].1 - w[0].1) * u + 0.7 * quick + sway).round();
                match out.last_mut() {
                    Some(last) if last.0 >= x => last.1 = y,
                    _ => out.push((x, y)),
                }
                due += 5.0 + 3.0 * any();
            }
            due -= long;
        }
        out
    }

    fn fitted(px: &[(f64, f64)], sight: Sight, joins: Joins) -> Vec<Breakpoint> {
        let tick = MusicalTime::BEAT.0 as f64 / sight.beat;
        let at = |p: &(f64, f64)| (MusicalTime((p.0 * tick).round() as i64), p.1 / sight.height);
        let stroke: Vec<_> = px.iter().map(at).collect();
        fit(&stroke, sight, joins, |t| t, |v| v)
    }

    /// How far from the hand the curve ever is, in points of the screen.
    fn furthest(px: &[(f64, f64)], points: &[Breakpoint], sight: Sight) -> f64 {
        let mut curve = BreakpointCurve::new(0.0);
        for p in points {
            curve.put(*p);
        }
        let tick = MusicalTime::BEAT.0 as f64 / sight.beat;
        let (from, to) = (points[0].at.0, points[points.len() - 1].at.0);
        let on = |k: i64| {
            let at = from + (to - from) * k / 2000;
            let y = curve.value_at(MusicalTime(at)) * sight.height;
            (at as f64 / tick, y)
        };
        let line: Vec<_> = (0..=2000).map(on).collect();
        let off = |p: &(f64, f64)| {
            let to = line.windows(2).map(|w| {
                let (a, b) = (w[0], w[1]);
                let (x, y) = (b.0 - a.0, b.1 - a.1);
                let u = ((p.0 - a.0) * x + (p.1 - a.1) * y) / (x * x + y * y).max(1e-12);
                let u = u.clamp(0.0, 1.0);
                (p.0 - a.0 - x * u).hypot(p.1 - a.1 - y * u)
            });
            to.fold(f64::INFINITY, f64::min)
        };
        px.iter().map(off).fold(0.0, f64::max)
    }

    /// How many points `line` takes, drawn by some hands and at the usual
    /// heights of a lane; and that none of them is far from its hand.
    fn takes(name: &str, line: impl Fn(f64) -> Vec<(f64, f64)>, most: usize) {
        for height in [54.0, 100.0] {
            for seed in 1..=12 {
                let sight = Sight { height, ..SIGHT };
                let px = drawn(&line(height), seed);
                let points = fitted(&px, sight, Joins::Any);
                let far = furthest(&px, &points, sight);
                let told = format!("{name}, {height} high, hand {seed}: {points:?}");
                assert!(points.len() <= most, "{} points: {told}", points.len());
                // The stroke with its tremble in it, which is some of this.
                assert!(far < 5.5, "{far:.1} away: {told}");
                assert_eq!(points[0].at.0, (px[0].0 * 40.0) as i64);
            }
        }
    }

    fn along(to: f64, y: impl Fn(f64) -> f64) -> Vec<(f64, f64)> {
        (0..=200)
            .map(|k| k as f64 / 200.0)
            .map(|u| (to * u, y(u)))
            .collect()
    }

    #[test]
    fn a_stroke_is_a_few_points_wherever_it_goes() {
        use std::f64::consts::{PI, TAU};
        takes("a line", |h| vec![(0.0, h * 0.2), (480.0, h * 0.8)], 2);
        takes("a level", |h| vec![(0.0, h * 0.6), (450.0, h * 0.6)], 2);
        let slow = |h: f64| {
            along(520.0, move |u| {
                h * (0.1 + 0.8 * (3.0 * u).exp_m1() / 3f64.exp_m1())
            })
        };
        takes("a slow curve", slow, 2);
        takes(
            "half a sine",
            |h| along(420.0, move |u| h * (0.1 + 0.8 * (PI * u).sin())),
            4,
        );
        let sines = |h: f64| along(600.0, move |u| h * (0.5 - 0.4 * (3.0 * TAU * u).cos()));
        takes("three sines", sines, 9);
        let saw = |h: f64| {
            let teeth = (0..3).map(f64::from);
            teeth
                .flat_map(|k| [(134.0 * k, h * 0.1), (134.0 * k + 130.0, h * 0.9)])
                .collect()
        };
        takes("a sawtooth", saw, 7);
    }

    #[test]
    fn half_a_sine_is_three_points() {
        let half = |h: f64| {
            along(420.0, move |u| {
                h * (0.1 + 0.8 * (std::f64::consts::PI * u).sin())
            })
        };
        let count = |seed| fitted(&drawn(&half(100.0), seed), SIGHT, Joins::Any).len();
        let hands: Vec<usize> = (1..=12).map(count).collect();
        let three = hands.iter().filter(|n| **n <= 3).count();
        assert!(three >= 10, "{hands:?}");
        let points = fitted(&half(100.0), SIGHT, Joins::Any);
        assert_eq!(points.len(), 3, "without a tremble: {points:?}");
        assert!(
            points[0].tension < 0.0 && points[1].tension > 0.0,
            "bent, both of them"
        );
        let top = points[1].at.beats() * SIGHT.beat;
        assert!((top - 210.0).abs() < 15.0, "its top is a point: {top}");
    }

    #[test]
    fn a_sharp_edge_stays_sharp_and_where_it_was() {
        for seed in 1..=12 {
            let edge = [(0.0, 15.0), (200.0, 15.0), (204.0, 90.0), (430.0, 90.0)];
            let points = fitted(&drawn(&edge, seed), SIGHT, Joins::Any);
            assert_eq!(points.len(), 4, "{points:?}");
            let mut curve = BreakpointCurve::new(0.0);
            for p in &points {
                curve.put(*p);
            }
            let reads = |x: f64| curve.value_at(MusicalTime::from_beats(x / SIGHT.beat));
            for (x, value) in [(3.0, 0.15), (190.0, 0.15), (212.0, 0.9), (425.0, 0.9)] {
                let off = reads(x) - value;
                assert!(off.abs() < 0.045, "{off} at {x}, hand {seed}: {points:?}");
            }
        }
    }

    #[test]
    fn a_curve_of_straight_lines_gets_those_and_nothing_else() {
        let half = along(420.0, |u| 10.0 + 80.0 * (std::f64::consts::PI * u).sin());
        let px = drawn(&half, 3);
        let points = fitted(&px, SIGHT, Joins::Straight);
        let straight = |p: &Breakpoint| p.interp == Interp::Linear && p.tension == 0.0;
        assert!(points.iter().all(straight), "{points:?}");
        assert!((4..=9).contains(&points.len()), "{points:?}");
        assert!(furthest(&px, &points, SIGHT) < 5.5);
    }

    #[test]
    fn it_is_judged_by_how_large_it_was_drawn() {
        // The same ripple, a tenth of the lane: nothing in a low lane, and what
        // was meant in a tall one.
        let ripple = |height: f64| {
            let sight = Sight { height, ..SIGHT };
            let line = along(400.0, |u| height * (0.5 + 0.05 * (25.0 * u).sin()));
            fitted(&line, sight, Joins::Any).len()
        };
        assert_eq!(ripple(30.0), 2);
        assert!(ripple(300.0) >= 8);
    }

    #[test]
    fn a_long_ride_is_followed_everywhere_and_soon() {
        // An hour of a fader at rest, and one short dip in it.
        let mut px: Vec<(f64, f64)> = (0..40_000).map(|k| (k as f64 * 2.0, 70.0)).collect();
        for (k, p) in px[23_000..23_040].iter_mut().enumerate() {
            p.1 -= 9.0 * (k as f64 / 39.0 * std::f64::consts::PI).sin();
        }
        let points = fitted(&px, SIGHT, Joins::Any);
        assert!((4..=7).contains(&points.len()), "{points:?}");
        assert!(points.iter().any(|p| p.value < 0.64), "{points:?}");
    }

    #[test]
    fn rubbish_in_a_stroke_is_passed_over() {
        let t = MusicalTime;
        let stroke = [
            (t(0), 0.0),
            (t(4000), 0.5),
            (t(2000), 0.9),
            (t(4000), 0.7),
            (t(6000), f64::NAN),
            (t(8000), 2.0),
        ];
        let points = fit(&stroke, SIGHT, Joins::Any, |t| t, |v| v);
        assert_eq!((points[0].at, points[points.len() - 1].at), (t(0), t(8000)));
        assert!(points.iter().all(|p| (0.0..=1.0).contains(&p.value)));
        assert!(points.windows(2).all(|p| p[0].at < p[1].at));
        assert!(fit(&[], SIGHT, Joins::Any, |t| t, |v| v).is_empty());
        let one = fit(&[(t(5), 0.4)], SIGHT, Joins::Any, |t| t, |v| v);
        assert_eq!(one, [Breakpoint::new(t(5), 0.4, Interp::Linear)]);
        // Straight up is two points a tick apart, not one on top of another.
        let up = fit(&[(t(0), 0.0), (t(1), 1.0)], SIGHT, Joins::Any, |t| t, |v| v);
        assert_eq!(up.iter().map(|p| p.at.0).collect::<Vec<_>>(), [0, 1]);
    }
}
