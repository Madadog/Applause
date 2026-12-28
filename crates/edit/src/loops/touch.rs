//! **What a player does to the notes besides playing them**: a bow that
//! bounces, a finger that shakes on a long note, a filter that opens.
//!
//! Most of what moves in a loop is the preset's own doing. What is here is the
//! rest of it, where somebody at the instrument would do it and few enough to
//! know them all: one table, by the id of the entry. It is written the way a
//! user would write it. On the notes there are their own curves of modulation
//! and what is [marked](Expression::mark) on them, which the roll shows and
//! edits; and there is a lane for the wheel, where it is all of the instrument
//! that is to hear it: an organ's loudspeaker, a whole section of strings.
//! Nothing plays from this table afterwards.
//!
//! A curve means what the instrument makes of it, so there are only any where
//! the part is played on what it was written for: see [`is_for`].

use applause_model::clip::Clip;
use applause_model::curve::{Breakpoint, Interp};
use applause_model::note::{ExprPoint, Expression};
use applause_model::track::Track;
use applause_time::{MusicalTime, PPQN};

use super::sound::{voice, Sounds};
use super::{recipe::total, Chair, Ground, PatternNote, Recipe};

#[derive(Clone, Copy, PartialEq, Debug)]
enum Hand {
    /// Each note is played like this.
    Mark(&'static str),
    /// The shortest ones are a knock on strings that are held still.
    Knocks,
    /// A long note is left alone at first, and shaken towards its end.
    Vibrato,
    /// Each note's modulation is on the way from the one to the other as the
    /// changes go by, and is back when they begin again.
    Opening(f32, f32),
    /// The wheel is moved up while a long chord lasts, and back again.
    Swell,
    /// The wheel is up for the last bar of every four, which has the
    /// loudspeaker turn fast.
    Leslie,
}
use Hand::*;

const HANDS: &[(&str, Hand)] = &[
    ("bass/acid", Opening(0.0, 1.0)),
    ("bass/ballad", Vibrato),
    ("bass/cinematic", Mark("martele")),
    ("bass/jazz-ballad", Vibrato),
    ("bass/lo-fi", Vibrato),
    ("bass/reese", Opening(0.0, 0.8)),
    ("bass/slow-jam", Vibrato),
    ("comp/cinematic-pulse", Mark("staccato")),
    ("comp/disco-guitar", Knocks),
    ("comp/filter-chords", Opening(1.0, 0.0)),
    ("comp/flamenco", Knocks),
    ("comp/funk-scratch", Knocks),
    ("comp/go-go", Knocks),
    ("comp/organ", Leslie),
    ("comp/rock-organ", Leslie),
    ("comp/rockabilly", Knocks),
    ("comp/sixteenth-strum", Knocks),
    ("comp/staccato", Mark("staccato")),
    ("comp/strings", Swell),
    ("comp/trance-gate", Opening(1.0, 0.0)),
    ("comp/waltz", Mark("staccato")),
];

/// The most bars a filter takes to open and close.
const OPENING: u32 = 8;
/// How long a note has to be to have anything done to it while it lasts.
const LONG: i64 = PPQN * 5 / 4;
/// What is as short as this is no note, but a knock.
const KNOCK: i64 = PPQN / 16;
/// How much modulation there is for vibrato, and how far the wheel is moved for
/// a swell.
const SHAKEN: f32 = 0.5;
const SWOLLEN: f32 = 0.6;

fn hand(recipe: &Recipe, chair: Chair) -> Option<Hand> {
    let who = recipe.player(chair)?.id;
    HANDS.iter().find(|(id, _)| *id == who).map(|h| h.1)
}

/// Whether what is done to the notes of a part is for the instrument on `t`:
/// it is the one the part brings, as it brings it, or somebody has changed that
/// one since and `was`, the clip in question, still has such notes.
pub fn is_for(recipe: &Recipe, chair: Chair, t: &Track, was: Option<&Clip>) -> bool {
    let touched = |c: &Clip| c.notes.iter().any(|n| !n.expression.is_empty());
    voice(recipe, chair, &Sounds::Builtin).is_on(t) || was.is_some_and(touched)
}

fn curve(points: &[(i64, f32)]) -> Expression {
    let point = |&(at, value): &(i64, f32)| ExprPoint {
        at: MusicalTime(at),
        // In hundredths, as somebody would read it.
        value: (value * 100.0).round() / 100.0,
    };
    Expression {
        modulation: points.iter().map(point).collect(),
        ..Expression::default()
    }
}

fn mark(mark: &str) -> Expression {
    Expression {
        mark: mark.into(),
        ..Expression::default()
    }
}

/// How far a filter is open at a point of the time it takes, both from 0 to 1:
/// up for three quarters of it, and down again.
fn open(at: f32) -> f32 {
    (at / 0.75).min((1.0 - at) / 0.25)
}

/// What is done to each of `notes`, which are `chair`'s in `recipe` with its
/// first bar at `origin`. Nothing at all if there is nothing to be done.
pub fn touch(
    recipe: &Recipe,
    chair: Chair,
    notes: &[PatternNote],
    ground: &Ground,
    origin: MusicalTime,
) -> Vec<Expression> {
    let Some(hand) = hand(recipe, chair).filter(|h| !matches!(h, Leslie | Swell)) else {
        return Vec::new();
    };
    let lap = total(&ground.lap(recipe, origin)).max(1);
    let long = ground.bars(origin, lap / lap.div_ceil(OPENING)).0.max(1);
    let one = |n: &PatternNote| match hand {
        Mark(word) => mark(word),
        Knocks if n.len.0 <= KNOCK => mark("dead"),
        Vibrato if n.len.0 >= LONG => {
            let len = n.len.0;
            curve(&[(len / 2, 0.0), (len * 3 / 4, SHAKEN)])
        }
        Opening(from, to) => {
            let at = (n.at - origin).0.rem_euclid(long);
            let value = |at: i64| from + (to - from) * open(at as f32 / long as f32);
            let end = (at + n.len.0).min(long);
            match n.len.0 < PPQN {
                true => curve(&[(0, value(at))]),
                false => curve(&[(0, value(at)), (end - at, value(end))]),
            }
        }
        _ => Expression::default(),
    };
    notes.iter().map(one).collect()
}

/// The wheel between `from` and `to`, as its lane has it, for a part that moves
/// it: `notes` are those of the part. It is at rest at the end.
pub fn wheel(
    recipe: &Recipe,
    chair: Chair,
    notes: &[PatternNote],
    ground: &Ground,
    origin: MusicalTime,
    (from, to): (MusicalTime, MusicalTime),
) -> Vec<Breakpoint> {
    let (moves, interp) = match hand(recipe, chair) {
        Some(Leslie) => (turns(ground, origin, to), Interp::Hold),
        Some(Swell) => (swells(notes), Interp::Linear),
        _ => return Vec::new(),
    };
    let point = |at: MusicalTime, value: f32| Breakpoint {
        at,
        value: f64::from((value * 127.0).round()),
        interp,
        tension: 0.0,
    };
    let mut out = vec![point(from, 0.0)];
    for (at, value) in moves {
        if at <= from {
            out[0] = point(from, value);
        } else if at < to {
            out.push(point(at, value));
        }
    }
    out.push(point(to, 0.0));
    out
}

fn turns(ground: &Ground, origin: MusicalTime, to: MusicalTime) -> Vec<(MusicalTime, f32)> {
    let mut out = Vec::new();
    let mut at = origin;
    while at < to {
        let next = at + ground.bars(at, 4);
        out.extend([(at + ground.bars(at, 3), 1.0), (next, 0.0)]);
        at = next;
    }
    out
}

fn swells(notes: &[PatternNote]) -> Vec<(MusicalTime, f32)> {
    let mut out: Vec<(MusicalTime, f32)> = Vec::new();
    for n in notes.iter().filter(|n| n.len.0 >= LONG) {
        let over = out.last().is_none_or(|p| p.0 <= n.at);
        if !over {
            continue;
        }
        if out.last().is_none_or(|p| p.0 < n.at) {
            out.push((n.at, 0.0));
        }
        let top = MusicalTime(n.at.0 + n.len.0 * 3 / 5);
        out.extend([(top, SWOLLEN), (n.at + n.len, 0.0)]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::loops::{Changes, HOME};
    use applause_model::document::Document;
    use std::sync::Arc;

    const BAR: MusicalTime = MusicalTime(4 * PPQN);

    fn written(id: &str, bars: i64) -> (Recipe, Ground, Vec<PatternNote>, Chair) {
        let mut r = Recipe::new(id);
        r.changes = Some(Changes::new("pop", HOME));
        let g = Ground::without(&Document::default(), &[]);
        let from = MusicalTime::ZERO;
        let (chair, notes) = g.write(&r, from, from, BAR * bars).remove(0);
        (r, g, notes, chair)
    }

    #[test]
    fn everybody_in_the_table_does_something() {
        for (id, hand) in HANDS {
            let (r, g, notes, chair) = written(id, 8);
            let zero = MusicalTime::ZERO;
            let done = touch(&r, chair, &notes, &g, zero);
            let moved = wheel(&r, chair, &notes, &g, zero, (zero, BAR * 8));
            assert!(
                moved.windows(2).all(|w| w[0].at < w[1].at),
                "{id}: {moved:?}"
            );
            let any = done.iter().any(|e| !e.is_empty()) || moved.iter().any(|p| p.value > 0.0);
            assert!(any, "{id}: {hand:?}");
            for (n, e) in notes.iter().zip(&done) {
                let inside = |p: &ExprPoint| p.at.0 >= 0 && p.at <= n.len;
                assert!(e.modulation.iter().all(inside), "{id}: {n:?} {e:?}");
                let whole = |p: &ExprPoint| (0.0..=1.0).contains(&p.value);
                assert!(e.modulation.iter().all(whole), "{id}: {n:?} {e:?}");
            }
        }
    }

    #[test]
    fn a_filter_opens_as_the_changes_go_by_and_is_back_when_they_begin_again() {
        let (r, g, notes, chair) = written("bass/acid", 16);
        assert_eq!(total(&g.lap(&r, MusicalTime::ZERO)), 8);
        let done = touch(&r, chair, &notes, &g, MusicalTime::ZERO);
        let at = |bar: f64| {
            let t = (bar * BAR.0 as f64) as i64;
            let i = notes.iter().position(|n| n.at.0 >= t).unwrap();
            done[i].modulation[0].value
        };
        assert!(at(0.0) < 0.05 && at(7.9) < 0.1, "{} {}", at(0.0), at(7.9));
        assert!((at(3.0) - 0.5).abs() < 0.03 && at(5.9) > 0.95);
        assert_eq!((at(8.0), at(11.0)), (at(0.0), at(3.0)), "and again");
    }

    #[test]
    fn a_loudspeaker_is_turned_up_for_the_last_bar_of_four() {
        let (r, _, _, chair) = written("comp/organ", 8);
        let g = Ground::new(
            &Document::default().tempo,
            Arc::new(crate::harmony::Analysis {
                chords: vec![],
                keys: vec![],
                tracks: vec![],
            }),
        );
        let bars = |span: (i64, i64)| -> Vec<(i64, f64)> {
            let span = (BAR * span.0, BAR * span.1);
            let w = wheel(&r, chair, &[], &g, BAR * 2, span);
            w.iter().map(|p| (p.at.0 / BAR.0, p.value)).collect()
        };
        assert_eq!(bars((2, 8)), [(2, 0.0), (5, 127.0), (6, 0.0), (8, 0.0)]);
        assert_eq!(bars((5, 7)), [(5, 127.0), (6, 0.0), (7, 0.0)]);
        assert_eq!(bars((6, 7)), [(6, 0.0), (7, 0.0)]);
    }
}
