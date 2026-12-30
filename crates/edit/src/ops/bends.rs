//! **Lines on notes**: the bend and the modulation a note has of its own.
//!
//! Each is a list of points from the start of the note, joined by lines that may
//! curve and level before the first and after the last (see
//! [`Expression`](applause_model::note::Expression)). What is here lays a drawn
//! line over the one a note has, and moves and removes points of it. Nothing
//! here knows how a line is drawn on the screen.

use applause_model::document::Command;
use applause_model::ids::{ClipId, NoteId, TrackId};
use applause_model::note::{since, until, value_at, Expr, ExprPoint, Join, NoteCommand};
use applause_time::MusicalTime;

use super::notes::Group;

/// Two values nearer than this are the same: a twentieth of a key, or of the
/// way up the wheel.
const SAME: f32 = 0.05;

/// The command that gives a note this line.
pub fn set(
    track: TrackId,
    clip: ClipId,
    note: NoteId,
    which: Expr,
    points: Vec<ExprPoint>,
) -> Command {
    NoteCommand::SetExpression {
        track,
        clip,
        note,
        which,
        points,
    }
    .into()
}

/// `drawn` laid over the line `was` of a note `len` long. Only as much of it as
/// is over the note counts.
///
/// Up to the stroke the line is as it was, with a step there if the stroke
/// begins somewhere else. After it, it goes on to the next point there was, and
/// where there is none it stays where the stroke left it, as a bent string
/// does. A line that never leaves its rest is none at all.
pub fn over(
    was: &[ExprPoint],
    drawn: &[ExprPoint],
    len: MusicalTime,
    which: Expr,
) -> Vec<ExprPoint> {
    let ends = drawn.first().zip(drawn.last());
    let Some((from, to)) = ends.map(|(a, b)| (a.at.max(MusicalTime::ZERO), b.at.min(len))) else {
        return was.to_vec();
    };
    if from > to {
        return was.to_vec();
    }
    let rest = |mut line: Vec<ExprPoint>, at| {
        if line.is_empty() {
            line.push(ExprPoint::new(at, which.rest()));
        }
        line
    };
    let mut new = until(&since(drawn, from), to);
    let mut out = rest(until(was, from), from);
    let before = out.pop();
    if let Some(before) = before.filter(|_| from > MusicalTime::ZERO) {
        if (before.value - new[0].value).abs() > SAME {
            out.push(before);
        }
    }
    // It goes on from there to the next point as it was going.
    let after = rest(since(was, to), to);
    if let Some(last) = new.last_mut().filter(|_| after.len() > 1) {
        last.join = after[0].join;
    }
    out.extend(new);
    out.extend(&after[1..]);
    needed(out, which)
}

/// `drawn` in the place of what the line `was` has under it, and no point but its
/// own: a slide is where it begins and where it ends. What is before it goes to
/// its first point from the last one there was, or is level at it, and so what is
/// after.
pub fn across(was: &[ExprPoint], drawn: &[ExprPoint], len: MusicalTime) -> Vec<ExprPoint> {
    let ends = drawn.first().zip(drawn.last()).map(|(a, b)| (a.at, b.at));
    let Some((from, to)) = ends.filter(|(a, b)| *a <= len && *b >= MusicalTime::ZERO) else {
        return was.to_vec();
    };
    let (from, to) = (from.max(MusicalTime::ZERO), to.min(len));
    let mut new = until(&since(drawn, from), to);
    let (a, b) = (was.partition_point(|p| p.at < from), was.partition_point(|p| p.at <= to));
    if let Some(last) = new.last_mut() {
        // On to the next point the way it was going.
        last.join = match b.checked_sub(1).filter(|_| b < was.len()) {
            Some(i) => was[i].join,
            None => Join::STRAIGHT,
        };
    }
    [&was[..a], &new, &was[b..]].concat()
}

/// The line with one point more, at `at`, where it reads what it did; a line with
/// a point there is as it was. It stays one of straight and curved lines, so in
/// the middle of a gentle slide each half is as gentle.
pub fn pointed(was: &[ExprPoint], at: MusicalTime, which: Expr) -> Vec<ExprPoint> {
    let mut out = was.to_vec();
    let i = was.partition_point(|p| p.at < at);
    if was.get(i).is_none_or(|p| p.at != at) {
        let value = value_at(was, at).unwrap_or(which.rest());
        let join = match i > 0 && i < was.len() {
            true => was[i - 1].join,
            false => Join::STRAIGHT,
        };
        out.insert(i, ExprPoint::new(at, value).joined(join));
    }
    out
}

/// A line without the points in the middle of a level stretch, and none at all
/// if it is at rest throughout.
fn needed(line: Vec<ExprPoint>, which: Expr) -> Vec<ExprPoint> {
    let mut out: Vec<ExprPoint> = Vec::with_capacity(line.len());
    for p in line {
        if let [.., a, b] = out[..] {
            if a.value == b.value && b.value == p.value {
                out.pop();
            }
        }
        out.push(p);
    }
    match out.iter().all(|p| p.value == which.rest()) {
        true => Vec::new(),
        false => out,
    }
}

/// A stroke held to whole keys: level on each, and straight to the next where
/// the hand has plainly gone on to it, so that one which rests between two of
/// them does not flicker.
pub fn keys(stroke: &[(MusicalTime, f64)]) -> Vec<(MusicalTime, f64)> {
    const PLAINLY: f64 = 0.6;
    let Some((from, first)) = stroke.first() else {
        return Vec::new();
    };
    let mut key = first.round();
    let mut out = vec![(*from, key)];
    for (at, v) in stroke {
        if (v - key).abs() > PLAINLY {
            out.push((*at, key));
            key = v.round();
            out.push((*at, key));
        }
    }
    out.push((stroke[stroke.len() - 1].0, key));
    out.dedup();
    out
}

/// The line with its `i`th point `along` and `up` from where it was, no further
/// than the points either side of it and the ends of a note `len` long.
pub fn moved(
    line: &[ExprPoint],
    i: usize,
    (along, up): (MusicalTime, f32),
    len: MusicalTime,
    which: Expr,
) -> Vec<ExprPoint> {
    let mut out = line.to_vec();
    let Some(p) = line.get(i) else {
        return out;
    };
    let before = i.checked_sub(1).map_or(MusicalTime::ZERO, |j| line[j].at);
    let after = line.get(i + 1).map_or(len.max(p.at), |p| p.at);
    let (lo, hi) = which.range();
    out[i] = ExprPoint::new((p.at + along).min(after).max(before), (p.value + up).clamp(lo, hi));
    out
}

/// Take the bends and the modulation off these notes.
pub fn clear(groups: &[Group]) -> Vec<Command> {
    let mut cmds = Vec::new();
    for g in groups {
        for n in &g.notes {
            let drawn = |which: &Expr| !n.expression.get(*which).is_empty();
            let none = |which| set(g.track, g.clip, n.id, which, Vec::new());
            cmds.extend(Expr::ALL.into_iter().filter(drawn).map(none));
        }
    }
    cmds
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(points: &[(i64, f32)]) -> Vec<ExprPoint> {
        let point = |(at, value): &(i64, f32)| ExprPoint::new(MusicalTime(*at), *value);
        points.iter().map(point).collect()
    }

    fn laid(was: &[(i64, f32)], drawn: &[(i64, f32)], which: Expr) -> Vec<(i64, f32)> {
        let got = over(&line(was), &line(drawn), MusicalTime(1000), which);
        got.iter().map(|p| (p.at.0, p.value)).collect()
    }

    #[test]
    fn a_stroke_replaces_what_it_passes_over_and_nothing_before_it() {
        let bend = |was: &[_], drawn: &[_]| laid(was, drawn, Expr::Pitch);
        // On a note with no line, from its middle: up to there it is level.
        let up = [(400, 0.0), (600, 2.0)];
        assert_eq!(bend(&[], &up), up);
        // Over a line that was there: its points under the stroke go, and it
        // goes on to the next one.
        let was = [(0, -1.0), (300, 0.0), (500, 1.0), (900, 3.0)];
        let want = [(0, -1.0), (300, 0.0), (400, 0.5), (600, 2.0), (900, 3.0)];
        assert_eq!(bend(&was, &[(400, 0.5), (600, 2.0)]), want);
        // Beginning somewhere else is a step.
        let want = [(400, 0.0), (400, 0.7), (600, 0.2)];
        let got = laid(&[], &[(400, 0.7), (600, 0.2)], Expr::Modulation);
        assert_eq!(got, want);
        // And from the very start it is not.
        assert_eq!(bend(&[], &[(0, 1.0), (300, 2.0)]), [(0, 1.0), (300, 2.0)]);
    }

    #[test]
    fn a_slide_is_two_points_and_no_step_either_side() {
        let slid = |was: &[(i64, f32)], drawn: &[(i64, f32)]| {
            let got = across(&line(was), &line(drawn), MusicalTime(1000));
            got.iter().map(|p| (p.at.0, p.value)).collect::<Vec<_>>()
        };
        // From somewhere else than the line is, and level ones are kept.
        assert_eq!(slid(&[], &[(400, -2.0), (600, 0.0)]), [(400, -2.0), (600, 0.0)]);
        assert_eq!(slid(&[], &[(400, 0.0), (600, 0.0)]), [(400, 0.0), (600, 0.0)]);
        let was = [(0, 1.0), (450, 3.0), (600, 4.0), (900, 5.0)];
        let want = [(0, 1.0), (400, -2.0), (600, 0.0), (900, 5.0)];
        assert_eq!(slid(&was, &[(400, -2.0), (600, 0.0)]), want);
        // Of one that goes past the note, what is over it; and none that is not.
        assert_eq!(slid(&[], &[(500, 0.0), (1500, 2.0)]), [(500, 0.0), (1000, 1.0)]);
        assert_eq!(slid(&was, &[(1200, 0.0), (1500, 2.0)]), was);
    }

    #[test]
    fn a_point_is_put_on_the_line_and_once() {
        let put = |was: &[(i64, f32)], at| {
            let got = pointed(&line(was), MusicalTime(at), Expr::Pitch);
            got.iter().map(|p| (p.at.0, p.value)).collect::<Vec<_>>()
        };
        assert_eq!(put(&[], 300), [(300, 0.0)]);
        let was = [(200, 0.0), (400, 2.0)];
        assert_eq!(put(&was, 300), [(200, 0.0), (300, 1.0), (400, 2.0)]);
        assert_eq!(put(&was, 900), [(200, 0.0), (400, 2.0), (900, 2.0)]);
        assert_eq!(put(&was, 400), was);
    }

    #[test]
    fn only_what_is_over_the_note_is_drawn_on_it() {
        let bend = |drawn: &[_]| laid(&[], drawn, Expr::Pitch);
        assert_eq!(bend(&[(-500, 0.0), (500, 2.0)]), [(0, 1.0), (500, 2.0)]);
        assert_eq!(bend(&[(500, 0.0), (1500, 2.0)]), [(500, 0.0), (1000, 1.0)]);
        assert_eq!(bend(&[(-500, 2.0), (1500, 2.0)]), [(0, 2.0), (1000, 2.0)]);
        assert_eq!(bend(&[(1200, 0.0), (1500, 2.0)]), []);
    }

    #[test]
    fn a_line_at_rest_is_no_line_and_a_level_one_is_its_ends() {
        let bend = |was: &[_], drawn: &[_]| laid(was, drawn, Expr::Pitch);
        assert_eq!(bend(&[(100, 1.0)], &[(0, 0.0), (1000, 0.0)]), []);
        let level = [(0, 2.0), (300, 2.0), (500, 2.0), (1000, 2.0)];
        assert_eq!(bend(&[], &level), [(0, 2.0), (1000, 2.0)]);
    }

    #[test]
    fn held_to_keys_a_stroke_is_steps_and_does_not_flicker() {
        let t = MusicalTime;
        let stroke: Vec<_> = [0.1, 0.4, 0.55, 0.45, 0.8, 1.2, 1.55, 1.45, 2.1]
            .iter()
            .enumerate()
            .map(|(k, v)| (t(k as i64 * 10), *v))
            .collect();
        let want = [
            (t(0), 0.0),
            (t(40), 0.0),
            (t(40), 1.0),
            (t(80), 1.0),
            (t(80), 2.0),
        ];
        assert_eq!(keys(&stroke), want);
        assert!(keys(&[]).is_empty());
    }

    #[test]
    fn a_point_is_moved_between_its_neighbours() {
        let was = line(&[(0, 0.0), (400, 1.0), (800, 2.0)]);
        let to = |i, along, up| {
            let got = moved(
                &was,
                i,
                (MusicalTime(along), up),
                MusicalTime(1000),
                Expr::Pitch,
            );
            (got[i].at.0, got[i].value)
        };
        assert_eq!(to(1, 100, 1.5), (500, 2.5));
        assert_eq!(to(1, 900, 0.0), (800, 1.0));
        assert_eq!(to(1, -900, 0.0), (0, 1.0));
        assert_eq!(to(2, 900, 50.0), (1000, Expr::PITCH_RANGE));
        assert_eq!(to(0, -5, -1.0), (0, -1.0));
        assert_eq!(
            moved(
                &was,
                9,
                (MusicalTime(1), 1.0),
                MusicalTime(1000),
                Expr::Pitch
            ),
            was
        );
    }
}
