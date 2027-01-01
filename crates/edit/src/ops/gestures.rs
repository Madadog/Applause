//! **Gestures made on notes**: slides from one note into another, scoops into
//! a note and falls off its end, vibrato, and swells of its modulation.
//!
//! Each writes the same lines a hand draws ([`bends`](super::bends)), of as few
//! points as say it, so that what is put on by a panel can be drawn over and
//! its points moved. Each takes the notes as they were and its amounts, and
//! gives the notes as they would be, as the rest of
//! [`phrase`](super::phrase) does.

use applause_model::curve::{shape, tension_for_midpoint, Interp};
use applause_model::note::{value_at, Expr, ExprPoint, Expression, Join, Note};
use applause_model::tuning::{self, Tuning};
use applause_time::{MusicalTime, PPQN};

use super::chords::TOGETHER;
use super::{bends, notes};

/// A note slides into one that begins this long after it ends, or sooner. Past
/// that there is a rest between them, and nothing to slide to.
const REST: i64 = PPQN;

/// Slides between the notes of a line, or of chords.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Slides {
    pub way: Way,
    /// How long a slide takes, or the whole note if that is shorter.
    pub time: MusicalTime,
    /// Whether it leaves and arrives gently, or goes straight.
    pub smooth: bool,
    /// Whether the notes become one, which is struck once and slides on.
    pub one: bool,
}

/// Where a slide between two notes is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Way {
    /// At the end of the first, which has reached the second as that is struck.
    Into,
    /// At the start of the second, which is struck where the first was.
    From,
}

impl Default for Slides {
    fn default() -> Self {
        Self {
            way: Way::Into,
            time: MusicalTime(PPQN / 4),
            smooth: true,
            one: false,
        }
    }
}

/// How a note is come to and left: in semitones from where it is, and how long
/// each takes. Nothing at 0.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Ends {
    pub scoop: f32,
    pub rise: MusicalTime,
    pub fall: f32,
    pub drop: MusicalTime,
    /// How much of a scoop is over at once, and of a fall comes at the last:
    /// 0 goes straight, below it the other way about.
    pub curve: f32,
}

impl Default for Ends {
    fn default() -> Self {
        Self {
            scoop: -2.0,
            rise: MusicalTime(PPQN / 4),
            fall: 0.0,
            drop: MusicalTime(PPQN / 2),
            curve: 0.3,
        }
    }
}

/// A wave over each note, of its pitch or of its modulation.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Vibrato {
    pub which: Expr,
    /// Semitones either way, or how far up the modulation goes.
    pub depth: f32,
    /// How long one goes, near enough: a whole number of them is fitted in.
    pub rate: MusicalTime,
    /// How far into the note it begins, as a share of it.
    pub after: f32,
    /// How much of the rest it takes to come in, as a share of that.
    pub grow: f32,
}

impl Default for Vibrato {
    fn default() -> Self {
        Self {
            which: Expr::Pitch,
            depth: 0.3,
            rate: MusicalTime(PPQN / 3),
            after: 0.25,
            grow: 0.5,
        }
    }
}

/// Modulation from one amount to another.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Swell {
    pub from: f32,
    pub to: f32,
    /// How the line bends: 0 straight, positive late, negative early.
    pub curve: f32,
    /// Over each note, or once over all of them.
    pub each: bool,
}

impl Default for Swell {
    fn default() -> Self {
        Self {
            from: 0.0,
            to: 0.7,
            curve: 0.0,
            each: true,
        }
    }
}

/// How a line goes where it is to be gentle, or not.
pub fn eased(smooth: bool) -> Join {
    match smooth {
        true => Join::SMOOTH,
        false => Join::STRAIGHT,
    }
}

fn laid(n: &mut Note, which: Expr, drawn: &[ExprPoint]) {
    let line = bends::over(n.expression.get(which), drawn, n.len, which);
    *n.expression.get_mut(which) = line;
}

/// Which note each of `all` goes on to: `(from, to)`, by place in the list.
///
/// Those that begin together as a note ends, or not long after, are what it may
/// go on to. As many as end there go to as many, top to top; otherwise each goes
/// to the nearest, unless `alone`, when no note is gone to by two.
fn pairs(all: &[Note], alone: bool) -> Vec<(usize, usize)> {
    let mut order: Vec<usize> = (0..all.len()).collect();
    order.sort_by_key(|&i| (all[i].start, all[i].pitch, all[i].id));
    // What each goes on to: the first of the notes that begin there.
    let next = |i: usize| {
        let n = &all[i];
        let over = (n.len.0 / 2).min(PPQN / 2);
        let from = (n.start.0 + n.len.0 - over).max(n.start.0 + TOGETHER.0 + 1);
        let k = order.partition_point(|&j| all[j].start.0 < from);
        let first = *order.get(k)?;
        (all[first].start.0 <= n.start.0 + n.len.0 + REST).then_some(k)
    };
    let mut ends: std::collections::BTreeMap<usize, Vec<usize>> = Default::default();
    for &i in &order {
        if let Some(k) = next(i) {
            ends.entry(k).or_default().push(i);
        }
    }
    let mut out = Vec::new();
    for (k, mut from) in ends {
        let start = all[order[k]].start;
        let with = |j: &&usize| all[**j].start - start <= TOGETHER;
        let mut to: Vec<usize> = order[k..].iter().take_while(with).copied().collect();
        to.sort_by_key(|&j| all[j].pitch);
        from.sort_by_key(|&i| all[i].pitch);
        if from.len() == to.len() {
            out.extend(from.into_iter().zip(to));
            continue;
        }
        let apart = |i: usize, j: usize| all[i].pitch.abs_diff(all[j].pitch);
        let mut near: Vec<_> = (from.iter())
            .flat_map(|&i| to.iter().map(move |&j| (i, j)))
            .collect();
        near.sort_by_key(|&(i, j)| (apart(i, j), i, j));
        let (mut left, mut met) = (Vec::new(), Vec::new());
        for (i, j) in near {
            if !left.contains(&i) && !(alone && met.contains(&j)) {
                left.push(i);
                met.push(j);
                out.push((i, j));
            }
        }
    }
    out.sort_unstable();
    out
}

fn reaches(semitones: f32) -> bool {
    semitones.abs() <= Expr::PITCH_RANGE
}

/// What a note sounds before its own line has moved it.
fn stands(n: &Note, tuning: Option<&Tuning>) -> f32 {
    tuning::pitch(tuning, n).map_or_else(|| f32::from(n.pitch), |p| p as f32)
}

/// The notes of one clip with slides between them.
pub fn slides(was: &[Note], s: Slides, tuning: Option<&Tuning>) -> Vec<Note> {
    let mut out = was.to_vec();
    let time = s.time.0.max(1);
    let join = eased(s.smooth);
    let own = |n: &Note| stands(n, tuning);
    let sounds = |n: &Note, at| own(n) + n.expression.value(Expr::Pitch, at);
    let mut kept = Vec::new();
    // Into and out of one note by two would be one line over another. From is
    // about the later note, which can only come from one.
    let alone = s.one || s.way == Way::From;
    for (i, j) in pairs(was, alone) {
        let (a, b) = (&was[i], &was[j]);
        let end = a.len.min(b.start - a.start);
        let (leaves, comes) = (sounds(a, end), sounds(b, MusicalTime::ZERO));
        match s.way {
            Way::Into => {
                let to = comes - own(a);
                if !reaches(to) {
                    continue;
                }
                let at = MusicalTime((end.0 - time).max(0));
                let from = sounds(a, at) - own(a);
                if from != to {
                    let line = [ExprPoint::new(at, from).joined(join), ExprPoint::new(end, to)];
                    laid(&mut out[i], Expr::Pitch, &line);
                }
            }
            Way::From => {
                let from = leaves - own(b);
                if !reaches(from) {
                    continue;
                }
                let at = MusicalTime(time.min(b.len.0));
                let to = sounds(b, at) - own(b);
                if from != to {
                    let line = [
                        ExprPoint::new(MusicalTime::ZERO, from).joined(join),
                        ExprPoint::new(at, to),
                    ];
                    laid(&mut out[j], Expr::Pitch, &line);
                }
            }
        }
        kept.push((i, j));
    }
    match s.one {
        true => as_one(&out, &kept, &own),
        false => out,
    }
}

/// Each run of notes that go on to one another as its first, bent to where the
/// others were. A run breaks where that is further than a note bends.
fn as_one(all: &[Note], pairs: &[(usize, usize)], own: &dyn Fn(&Note) -> f32) -> Vec<Note> {
    let next = |i: usize| pairs.iter().find(|p| p.0 == i).map(|p| p.1);
    let mut order: Vec<usize> = (0..all.len()).collect();
    order.sort_by_key(|&i| (all[i].start, all[i].id));
    let mut gone = vec![false; all.len()];
    let mut whole = all.to_vec();
    for &first in &order {
        if gone[first] {
            continue;
        }
        let mut run = vec![first];
        let mut last = first;
        while let Some(j) = next(last).filter(|&j| !gone[j]) {
            let off = own(&all[j]) - own(&all[first]);
            let line = all[j].expression.get(Expr::Pitch);
            if !reaches(off) || line.iter().any(|p| !reaches(p.value + off)) {
                break;
            }
            run.push(j);
            last = j;
        }
        if run.len() < 2 {
            continue;
        }
        let of: Vec<&Note> = run.iter().map(|&i| &all[i]).collect();
        let end = of.iter().map(|n| n.start + n.len).max();
        whole[first].expression = notes::joined(&of, own);
        whole[first].len = end.map_or(all[first].len, |end| end - all[first].start);
        run[1..].iter().for_each(|&i| gone[i] = true);
    }
    let mut gone = gone.into_iter();
    whole.retain(|_| !gone.next().unwrap_or(false));
    whole
}

/// A note come to from `scoop` semitones off and left for `fall`.
pub fn ends(n: &mut Note, e: Ends) {
    let own = |n: &Note, at| n.expression.value(Expr::Pitch, at);
    let within = |v: f32| v.clamp(-Expr::PITCH_RANGE, Expr::PITCH_RANGE);
    let whole = n.len.0;
    // They share a note that is too short for both.
    let (mut rise, mut drop) = (e.rise.0.max(1), e.drop.0.max(1));
    if e.scoop != 0.0 && e.fall != 0.0 && rise + drop > whole {
        rise = whole * rise / (rise + drop);
        drop = whole - rise;
    }
    let (rise, drop) = (rise.min(whole), drop.min(whole));
    if e.scoop != 0.0 && rise > 0 {
        let at = MusicalTime(rise);
        let from = within(own(n, MusicalTime::ZERO) + e.scoop);
        let line = [
            ExprPoint::new(MusicalTime::ZERO, from).joined(Join::bent(-e.curve)),
            ExprPoint::new(at, own(n, at)),
        ];
        laid(n, Expr::Pitch, &line);
    }
    if e.fall != 0.0 && drop > 0 {
        let at = n.len - MusicalTime(drop);
        let line = [
            ExprPoint::new(at, own(n, at)).joined(Join::bent(e.curve)),
            ExprPoint::new(n.len, within(own(n, n.len) + e.fall)),
        ];
        laid(n, Expr::Pitch, &line);
    }
}

/// The most waves one stretch is given; past it they are longer.
const MOST: i64 = 1024;

/// The line `was` of a note `len` long with a wave on it, of [`wave`]'s kind,
/// from `from` to `to`.
///
/// Where the line goes from one value to another in less than a wave it is a
/// slide, and is left as it is: the wave stops for it. One slower than that is
/// gone along with.
pub fn waved(
    was: &[ExprPoint],
    (from, to): (MusicalTime, MusicalTime),
    len: MusicalTime,
    cycle: MusicalTime,
    depth: f32,
    which: Expr,
    strong: impl Fn(f32) -> f32,
) -> Vec<ExprPoint> {
    let slides = was.windows(2).filter(|w| {
        w[0].value != w[1].value && w[1].at - w[0].at < cycle && w[0].at < to && w[1].at > from
    });
    let mut parts = Vec::new();
    let mut at = from;
    for s in slides {
        parts.push((at, s[0].at.max(from)));
        at = s[1].at.min(to);
    }
    parts.push((at, to));
    let whole = parts.len() == 1;
    let span = (to - from).0.max(1) as f32;
    let mut line = was.to_vec();
    for (a, b) in parts {
        if !whole && (b - a).0 < cycle.0 / 2 {
            continue;
        }
        let share = |u: f32| ((a - from).0 as f32 + u * (b - a).0 as f32) / span;
        let drawn = wave(was, (a, b), cycle, depth, which, |u| strong(share(u)));
        line = bends::over(&line, &drawn, len, which);
    }
    line
}

/// A wave from `from` to `to` over a line `was`, as many times as `cycle` goes
/// into it, and at least once.
///
/// A bend goes `depth` to either side of the line that was there, first up (or
/// down, if `depth` is less than nothing), and ends on it. Modulation goes from
/// what was there to `depth` more, and back. `strong` is how much of the depth
/// there is, at each share of the stretch.
fn wave(
    was: &[ExprPoint],
    (from, to): (MusicalTime, MusicalTime),
    cycle: MusicalTime,
    depth: f32,
    which: Expr,
    strong: impl Fn(f32) -> f32,
) -> Vec<ExprPoint> {
    let span = (to - from).0;
    if span <= 0 || !depth.is_finite() {
        return Vec::new();
    }
    let cycle = cycle.0.max(1);
    let n = ((span + cycle / 2) / cycle).clamp(1, MOST);
    let (lo, hi) = which.range();
    let base = |at| value_at(was, at).unwrap_or(which.rest());
    // Where the wave turns, in quarters of it, and which way it is there.
    let quarters: Vec<(i64, f32)> = match which {
        Expr::Pitch => {
            let turns = (0..2 * n).map(|k| (2 * k + 1, if k % 2 == 0 { 1.0 } else { -1.0 }));
            let ends = [(0, 0.0)].into_iter().chain(turns);
            ends.chain([(4 * n, 0.0)]).collect()
        }
        Expr::Modulation | Expr::Pressure => (0..=2 * n).map(|k| (2 * k, (k % 2) as f32)).collect(),
    };
    let last = quarters.len() - 1;
    let mut out: Vec<ExprPoint> = Vec::with_capacity(quarters.len());
    for (k, (q, up)) in quarters.into_iter().enumerate() {
        let at = MusicalTime(from.0 + span * q / (4 * n));
        if out.last().is_some_and(|p| p.at >= at) {
            continue;
        }
        let u = q as f32 / (4 * n) as f32;
        let value = (base(at) + up * depth * strong(u)).clamp(lo, hi);
        out.push(ExprPoint::new(at, value).joined(match which {
            // From the middle to the first turn is a quarter of a sine, and
            // so is from the last one back.
            Expr::Pitch if k == 0 => Join::bent(tension_for_midpoint(0.707) as f32),
            Expr::Pitch if k + 1 == last => Join::bent(tension_for_midpoint(0.293) as f32),
            _ => Join {
                interp: Interp::Smooth,
                tension: super::shapes::SINE_BEND as f32,
            },
        }));
    }
    out
}

/// A note with a wave on it. One too short for half of one is as it was.
pub fn vibrato(n: &mut Note, v: Vibrato) {
    let from = (n.len.0 as f64 * f64::from(v.after.clamp(0.0, 1.0))) as i64;
    if n.len.0 - from < v.rate.0 / 2 || v.depth == 0.0 {
        return;
    }
    let grow = v.grow.clamp(0.0, 1.0);
    let strong = |u: f32| match grow > 0.0 {
        true => (u / grow).min(1.0),
        false => 1.0,
    };
    let was = n.expression.get(v.which);
    let over = (MusicalTime(from), n.len);
    let line = waved(was, over, n.len, v.rate, v.depth, v.which, strong);
    *n.expression.get_mut(v.which) = line;
}

/// A note with its share of a swell, which for all of them together runs
/// `over` them, from the start of the first to the end of the last.
pub fn swell(n: &mut Note, s: Swell, (first, last): (i64, i64)) {
    let (from, to) = match s.each {
        true => (0.0, 1.0),
        false => {
            let span = (last - first).max(1) as f64;
            let share = |at: MusicalTime| ((at.0 - first) as f64 / span).clamp(0.0, 1.0);
            (share(n.start), share(n.start + n.len))
        }
    };
    let curve = f64::from(s.curve.clamp(-1.0, 1.0));
    let reads = |u: f64| {
        let up = shape(Interp::Linear, curve, u) as f32;
        (s.from + (s.to - s.from) * up).clamp(0.0, 1.0)
    };
    // A part of a bent line is one bent by as much less.
    let join = Join::bent((curve * (to - from)) as f32);
    let line = [
        ExprPoint::new(MusicalTime::ZERO, reads(from)).joined(join),
        ExprPoint::new(n.len, reads(to)),
    ];
    let mut own = Expression::default();
    std::mem::swap(&mut own, &mut n.expression);
    own.modulation = bends::over(&[], &line, n.len, Expr::Modulation);
    n.expression = own;
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::ids::NoteId;

    const Q: i64 = PPQN / 4;

    fn note(id: u64, pitch: u8, start: i64, len: i64) -> Note {
        let t = |q: i64| MusicalTime(q * Q);
        Note::plain(NoteId(id), pitch, t(start), t(len), 0.8)
    }

    /// What a note sounds at a time of its own, in sixteenths.
    fn at(n: &Note, q: f64) -> f32 {
        let at = MusicalTime((q * Q as f64) as i64);
        f32::from(n.pitch) + n.expression.value(Expr::Pitch, at)
    }

    #[test]
    fn a_slide_is_as_far_as_it_is_between_what_the_two_sound() {
        let mut line = [note(1, 60, 0, 4), note(2, 64, 4, 4)];
        line[1].expression.tune = -13.69;
        let out = slides(&line, Slides::default(), None);
        assert!((at(&out[0], 4.0) - 63.8631).abs() < 1e-4);
        // Four keys of nineteen to the octave are two and a half semitones.
        let scale = tuning::named("19").unwrap();
        let tuning = Tuning::new(scale);
        line[1].expression.tune = 0.0;
        let out = slides(&line, Slides::default(), Some(&tuning));
        assert!((at(&out[0], 4.0) - 60.0 - 4.0 * 12.0 / 19.0).abs() < 1e-4);
        let one = slides(&line, Slides { one: true, ..Slides::default() }, Some(&tuning));
        assert!((at(&one[0], 6.0) - 60.0 - 4.0 * 12.0 / 19.0).abs() < 1e-4);
    }

    #[test]
    fn a_line_slides_into_each_next_note_and_the_last_stays() {
        let line = [note(1, 60, 0, 4), note(2, 64, 4, 4), note(3, 62, 8, 4)];
        let out = slides(&line, Slides::default(), None);
        assert_eq!([at(&out[0], 0.0), at(&out[0], 3.0), at(&out[0], 3.5), at(&out[0], 4.0)], [60.0, 60.0, 62.0, 64.0]);
        assert_eq!(at(&out[1], 4.0), 62.0);
        assert_eq!(out[2], line[2]);
        // The other way each is struck where the one before it was.
        let s = Slides { way: Way::From, ..Slides::default() };
        let out = slides(&line, s, None);
        assert_eq!(out[0], line[0]);
        assert_eq!([at(&out[1], 0.0), at(&out[1], 1.0), at(&out[1], 4.0)], [60.0, 64.0, 64.0]);
        assert_eq!([at(&out[2], 0.0), at(&out[2], 1.0)], [64.0, 62.0]);
    }

    #[test]
    fn chords_slide_voice_by_voice_and_a_held_bass_stays() {
        let two = [
            note(1, 36, 0, 8),
            note(2, 60, 0, 4),
            note(3, 64, 0, 4),
            note(4, 67, 4, 4),
            note(5, 62, 4, 4),
        ];
        let out = slides(&two, Slides::default(), None);
        assert!(out[0].expression.is_empty(), "the bass goes on under it");
        assert_eq!((at(&out[1], 4.0), at(&out[2], 4.0)), (62.0, 67.0));
        // Across a rest, or further than a note bends, there is no slide.
        let far = [note(1, 60, 0, 2), note(2, 64, 9, 2), note(3, 100, 11, 2)];
        assert_eq!(slides(&far, Slides::default(), None), far);
    }

    #[test]
    fn as_one_the_line_is_struck_once_and_goes_where_the_notes_were() {
        let line = [note(1, 60, 0, 4), note(2, 64, 4, 3), note(3, 57, 8, 4)];
        for way in [Way::Into, Way::From] {
            let s = Slides { way, one: true, ..Slides::default() };
            let out = slides(&line, s, None);
            assert_eq!(out.len(), 1);
            assert_eq!((out[0].id, out[0].len.0), (NoteId(1), 12 * Q));
            let heard = [2.0, 6.0, 11.0].map(|q| at(&out[0], q));
            assert_eq!(heard, [60.0, 64.0, 57.0], "{way:?}");
        }
        // Two that go to one note: the nearer is joined, and the other stays.
        let two = [note(1, 60, 0, 4), note(2, 72, 0, 4), note(3, 62, 4, 4)];
        let out = slides(&two, Slides { one: true, ..Slides::default() }, None);
        assert_eq!(out.iter().map(|n| n.id.0).collect::<Vec<_>>(), [1, 2]);
    }

    #[test]
    fn a_note_is_scooped_into_and_falls_away() {
        let mut n = note(1, 60, 0, 8);
        ends(&mut n, Ends { fall: -5.0, ..Ends::default() });
        let heard = [0.0, 1.0, 4.0, 6.0, 8.0].map(|q| at(&n, q));
        assert_eq!(heard, [58.0, 60.0, 60.0, 60.0, 55.0]);
        assert!(at(&n, 0.5) > 59.0 && at(&n, 7.0) > 57.5, "quick in and late out");
        // One too short for both has a share of each.
        let mut n = note(1, 60, 0, 1);
        ends(&mut n, Ends { fall: -5.0, ..Ends::default() });
        assert_eq!((at(&n, 0.0), at(&n, 1.0)), (58.0, 55.0));
        assert!((at(&n, 1.0 / 3.0) - 60.0).abs() < 0.05);
    }

    #[test]
    fn a_vibrato_is_a_sine_about_the_line_that_was_there() {
        let mut n = note(1, 60, 0, 12);
        n.expression.pitch = vec![ExprPoint::new(MusicalTime::ZERO, 2.0)];
        let v = Vibrato {
            rate: MusicalTime(3 * Q),
            after: 0.0,
            grow: 0.0,
            depth: 0.5,
            ..Vibrato::default()
        };
        vibrato(&mut n, v);
        for k in 0..=120 {
            let q = f64::from(k) / 10.0;
            let want = 62.0 + 0.5 * (q / 3.0 * std::f64::consts::TAU).sin() as f32;
            assert!((at(&n, q) - want).abs() < 0.03, "{q}: {} not {want}", at(&n, q));
        }
        assert_eq!(n.expression.pitch.len(), 10, "two a wave, and the ends");
        // It waits, comes in, and is not on a note too short for it.
        let mut n = note(1, 60, 0, 12);
        vibrato(&mut n, Vibrato::default());
        assert!((0..=30).all(|k| at(&n, f64::from(k) / 10.0) == 60.0));
        let most = |from: i32, to: i32| {
            let off = (from..to).map(|k| (at(&n, f64::from(k) / 20.0) - 60.0).abs());
            off.fold(0.0, f32::max)
        };
        assert!(most(60, 90) < 0.16 && most(180, 239) > 0.29);
        let mut short = note(1, 60, 0, 1);
        vibrato(&mut short, Vibrato { rate: MusicalTime(4 * Q), ..Vibrato::default() });
        assert!(short.expression.is_empty());
    }

    #[test]
    fn a_vibrato_stops_for_a_slide_and_leaves_it_as_it_was() {
        let line = [note(1, 60, 0, 12), note(2, 67, 12, 4)];
        let slid = slides(&line, Slides::default(), None).swap_remove(0);
        let mut n = slid.clone();
        vibrato(&mut n, Vibrato { after: 0.0, grow: 0.0, ..Vibrato::default() });
        assert!(n.expression.pitch.len() > 10);
        assert!((110..=120).all(|k| at(&n, f64::from(k) / 10.0) == at(&slid, f64::from(k) / 10.0)));
        assert!((0..110).any(|k| at(&n, f64::from(k) / 10.0) > 60.29));
    }

    #[test]
    fn a_wave_of_modulation_begins_and_ends_at_what_was_there() {
        let span = (MusicalTime(0), MusicalTime(4 * Q));
        let line = wave(&[], span, MusicalTime(2 * Q), 2.0, Expr::Modulation, |_| 1.0);
        let got: Vec<_> = line.iter().map(|p| (p.at.0 / Q, p.value)).collect();
        assert_eq!(got, [(0, 0.0), (1, 1.0), (2, 0.0), (3, 1.0), (4, 0.0)]);
    }

    #[test]
    fn a_swell_is_over_each_note_or_goes_on_from_one_to_the_next() {
        let mut all = [note(1, 60, 0, 4), note(2, 62, 4, 4)];
        let s = Swell { to: 1.0, curve: 0.5, ..Swell::default() };
        let read = |n: &Note, q: i64| n.expression.value(Expr::Modulation, MusicalTime(q * Q));
        for n in &mut all {
            swell(n, s, (0, 8 * Q));
        }
        assert!(all.iter().all(|n| read(n, 0) == 0.0 && read(n, 4) == 1.0));
        for n in &mut all {
            swell(n, Swell { each: false, ..s }, (0, 8 * Q));
        }
        assert_eq!((read(&all[0], 0), read(&all[1], 4)), (0.0, 1.0));
        assert_eq!(read(&all[0], 4), read(&all[1], 0));
        for (n, q) in [(&all[0], 2), (&all[1], 1)] {
            let u = (n.start.0 / Q + q) as f64 / 8.0;
            let want = shape(Interp::Linear, 0.5, u) as f32;
            assert!((read(n, q) - want).abs() < 1e-3);
        }
    }
}
