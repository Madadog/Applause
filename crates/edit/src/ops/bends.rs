//! **Lines on notes**: the bend and the modulation a note has of its own.
//!
//! Each is a list of points from the start of the note, joined by straight
//! lines and level before the first and after the last (see
//! [`Expression`](applause_model::note::Expression)). What is here lays a drawn
//! line over the one a note has, and moves and removes points of it. Nothing
//! here knows how a line is drawn on the screen.

use applause_model::document::Command;
use applause_model::ids::{ClipId, NoteId, TrackId};
use applause_model::note::{value_at, Expr, ExprPoint, NoteCommand};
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
    let reads = |line: &[ExprPoint], at| ExprPoint {
        at,
        value: value_at(line, at).unwrap_or(which.rest()),
    };
    let within = |p: &&ExprPoint| from <= p.at && p.at <= to;
    let mut new: Vec<ExprPoint> = drawn.iter().filter(within).copied().collect();
    if new.first().is_none_or(|p| p.at > from) {
        new.insert(0, reads(drawn, from));
    }
    if new.last().is_none_or(|p| p.at < to) {
        new.push(reads(drawn, to));
    }
    let mut out: Vec<ExprPoint> = was.iter().filter(|p| p.at < from).copied().collect();
    let before = reads(was, from);
    if from > MusicalTime::ZERO && (before.value - new[0].value).abs() > SAME {
        out.push(before);
    }
    out.extend(new);
    out.extend(was.iter().filter(|p| p.at > to));
    needed(out, which)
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
    out[i] = ExprPoint {
        at: (p.at + along).min(after).max(before),
        value: (p.value + up).clamp(lo, hi),
    };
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
        let point = |(at, value): &(i64, f32)| ExprPoint {
            at: MusicalTime(*at),
            value: *value,
        };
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
