//! From parts to a stretch of song: a plan of bars, and the groove laid along
//! it with fills, crashes and the odd variation put in.

use super::shape::{sort, timekeeper};
use super::{is_compound, Groove, Part, PartKind, Stroke, Swing, SwingUnit, TRIPLET};
use crate::dice::{pick, roll};
use crate::drums::{Family, Piece};
use crate::param::Params;
use crate::pattern::Pattern;

/// What each of `bars` bars is for, if every `fill_every`th is a fill. A
/// remainder too short to earn one goes without.
pub fn plan(bars: u32, fill_every: u32) -> Vec<(PartKind, u32)> {
    let mut out = Vec::new();
    let mut left = bars;
    while fill_every > 1 && left >= fill_every {
        out.push((PartKind::Main, fill_every - 1));
        out.push((PartKind::Fill, 1));
        left -= fill_every;
    }
    if left > 0 {
        out.push((PartKind::Main, left));
    }
    out
}

/// The number of bars a "fill every" choice stands for.
pub(crate) fn fill_every(choice: i64) -> u32 {
    match choice {
        1 => 2,
        2 => 4,
        3 => 8,
        4 => 16,
        _ => 0,
    }
}

impl Groove {
    /// One part on its own, as the library has it, with the knobs applied:
    /// what a preview loops. `nth` chooses between several fills.
    ///
    /// Half-time makes a part twice as many bars; everything else keeps its
    /// length.
    pub fn pattern(&self, kind: PartKind, nth: usize, params: &Params) -> Pattern {
        let knobs = self.read(params);
        let part = in_time(self.part(kind, nth), self, knobs.count("time"));
        self.shaped(
            self.pattern_named(&part.name, part.bars),
            part.strokes,
            &knobs,
        )
    }

    /// `bars` bars to play over: the main beat with a fill every so often, as
    /// the knobs say.
    pub fn arrange(&self, bars: u32, params: &Params) -> Pattern {
        let every = fill_every(self.read(params).count("fill_every"));
        self.song(&plan(bars, every), params)
    }

    /// The groove laid along a plan: `[(Intro, 4), (Main, 7), (Fill, 1), …]`.
    ///
    /// A part shorter than its stretch goes round; a fill shorter than its
    /// stretch is led into by the main beat, and one that is longer gives its
    /// last bars.
    pub fn song(&self, plan: &[(PartKind, u32)], params: &Params) -> Pattern {
        let knobs = self.read(params);
        let bar = self.bar();
        let (seed, time) = (knobs.seed(), knobs.count("time"));
        let crashes = knobs.on("crash") && self.crashes();
        let mut out: Vec<Stroke> = Vec::new();
        let mut at_bar = 0u32;
        let mut fills = 0usize;
        for (i, &(kind, bars)) in plan.iter().enumerate() {
            let from = out.len();
            if kind == PartKind::Fill {
                let n = self.parts_of(PartKind::Fill).count();
                // Start anywhere, then take turns, so two in a row differ.
                let nth = pick(seed, "which fill", 0, 0, n) + fills;
                fills += 1;
                let fill = self.part(kind, nth);
                let lead = bars.saturating_sub(fill.bars);
                let main = in_time(self.part(PartKind::Main, 0), self, time);
                lay(&mut out, &main, at_bar, lead, 0, bar);
                let skip = fill.bars.saturating_sub(bars);
                lay(&mut out, fill, at_bar + lead, bars - lead, skip, bar);
            } else {
                let main = in_time(self.part(kind, 0), self, time);
                let other = (kind == PartKind::Main)
                    .then(|| self.parts_of(PartKind::Variation).count())
                    .filter(|n| *n > 0);
                let mut done = 0;
                while done < bars {
                    let pass = (at_bar + done) as i64;
                    // Never the first time round: a variation needs something
                    // to vary.
                    let vary = done > 0 && roll(seed, "vary", pass, 0) < knobs.get("variety") * 0.6;
                    let n = match other.filter(|_| vary) {
                        Some(n) => {
                            let nth = pick(seed, "which variation", pass, 0, n);
                            let v = in_time(self.part(PartKind::Variation, nth), self, time);
                            let n = v.bars.min(bars - done);
                            lay(&mut out, &v, at_bar + done, n, 0, bar);
                            n
                        }
                        None => {
                            let n = main.bars.min(bars - done);
                            lay(&mut out, &main, at_bar + done, n, 0, bar);
                            n
                        }
                    };
                    done += n.max(1);
                }
            }
            let after_fill = i > 0 && plan[i - 1].0 == PartKind::Fill;
            let new_section = i > 0 && plan[i - 1].0 != kind;
            let takes_one = !matches!(kind, PartKind::Fill | PartKind::Break | PartKind::Intro);
            if crashes && bars > 0 && takes_one && (after_fill || new_section) {
                crash_at(&mut out, from, at_bar as i64 * bar);
            }
            at_bar += bars;
        }
        sort(&mut out);
        self.shaped(
            self.pattern_named(PartKind::Main.name(), at_bar),
            out,
            &knobs,
        )
    }

    /// Whether a crash belongs here: it does if any of the parts has one. A
    /// bossa nova does not start its second chorus with one.
    fn crashes(&self) -> bool {
        self.parts.iter().any(|p| {
            p.strokes
                .iter()
                .any(|s| matches!(s.piece, Piece::Crash | Piece::CrashAlt))
        })
    }

    /// The same groove in another meter, as near as a drummer would get: a
    /// shorter bar loses its end, a longer one says its end again, and a
    /// dotted beat takes the off-beats as its last eighth. `None` where what
    /// came out would not be the same groove at all (a bar more than twice as
    /// long, or 4/4 into 5/16).
    pub fn fit(&self, meter: (u8, u8)) -> Option<Groove> {
        if meter == self.meter {
            return Some(self.clone());
        }
        let mut out = self.clone();
        if meter.0 == 0 || !matches!(meter.1, 2 | 4 | 8) {
            return None;
        }
        out.name = format!("{} in {}/{}", self.name, meter.0, meter.1);
        match (is_compound(self.meter), is_compound(meter)) {
            (false, true) if self.meter.1 == 4 => {
                // Two beats of 6/8 are half of four: get the count right in
                // quarters, then bend each beat into three.
                let beats = meter.0 / 3;
                let quarters = if self.meter.0.is_multiple_of(beats) {
                    self.clone()
                } else {
                    self.fit((beats, 4))?
                };
                let per = quarters.meter.0 as u32 / beats as u32;
                out.meter = meter;
                out.parts = quarters.parts;
                let dotted = super::beat(meter);
                let bend = |at: i64| {
                    let (n, x) = (at.div_euclid(1920), at.rem_euclid(1920));
                    let pivot = (1920.0 * quarters.swing.written as f64 / 100.0) as i64;
                    let x = if x <= pivot {
                        x * (dotted * 2 / 3) / pivot
                    } else {
                        dotted * 2 / 3 + (x - pivot) * (dotted / 3) / (1920 - pivot)
                    };
                    n * dotted + (x + 120).div_euclid(240) * 240
                };
                for p in &mut out.parts {
                    p.bars *= per;
                    for s in &mut p.strokes {
                        s.at = bend(s.at);
                    }
                }
                out.swing = Swing {
                    unit: SwingUnit::Eighth,
                    written: TRIPLET,
                    amount: TRIPLET,
                };
                Some(out)
            }
            (true, false) if meter.1 == 4 => {
                let beats = self.meter.0 / 3;
                // 12/8 is 4/4 in triplets, which is how it is then written.
                out.meter = (beats, 4);
                for s in out.parts.iter_mut().flat_map(|p| &mut p.strokes) {
                    s.at = s.at * 2 / 3;
                    s.len = s.len * 2 / 3;
                }
                if beats < 4 && meter.0.is_multiple_of(beats) {
                    let per = (meter.0 / beats) as u32;
                    out = out.in_longer_bars(per);
                }
                let name = format!("{} in {}/{}", self.name, meter.0, meter.1);
                let mut out = out.fit(meter)?;
                out.name = name;
                Some(out)
            }
            _ => {
                let (from, to) = (self.bar(), Pattern::bar(meter).0);
                if to > from * 2 || to * 4 < from || to % 480 != 0 {
                    return None;
                }
                out.meter = meter;
                for p in &mut out.parts {
                    p.strokes = refit(&p.strokes, p.bars, from, to);
                }
                Some(out)
            }
        }
    }

    /// The same bars counted in bigger ones.
    fn in_longer_bars(mut self, per: u32) -> Groove {
        self.meter.0 *= per as u8;
        let bar = self.bar();
        for p in &mut self.parts {
            let had = p.bars;
            // An odd one out is played again to make up the bar.
            let want = had.div_ceil(per) * per;
            let short = bar / per as i64;
            let first = p.strokes.clone();
            for extra in had..want {
                let from = (extra - had) as i64 * short;
                p.strokes.extend(
                    first
                        .iter()
                        .filter(|s| s.at >= from && s.at < from + short)
                        .map(|s| Stroke {
                            at: s.at - from + extra as i64 * short,
                            ..*s
                        }),
                );
            }
            p.bars = want / per;
            sort(&mut p.strokes);
        }
        self
    }
}

fn refit(strokes: &[Stroke], bars: u32, from: i64, to: i64) -> Vec<Stroke> {
    let mut out = Vec::new();
    for s in strokes {
        let (bar, x) = (s.at.div_euclid(from), s.at.rem_euclid(from));
        if bar >= bars as i64 {
            continue;
        }
        if x < to {
            out.push(Stroke {
                at: bar * to + x,
                ..*s
            });
        }
        let again = x + (to - from);
        if to > from && again >= from {
            out.push(Stroke {
                at: bar * to + again,
                ..*s
            });
        }
    }
    sort(&mut out);
    out
}

/// Copies `bars` bars of a part, going round, starting `skip` bars in.
fn lay(out: &mut Vec<Stroke>, part: &Part, at_bar: u32, bars: u32, skip: u32, bar: i64) {
    let n = part.bars.max(1);
    for b in 0..bars {
        let src = ((skip + b) % n) as i64 * bar;
        let dst = (at_bar + b) as i64 * bar;
        // A grace note just before the bar line belongs to the bar after it.
        // Only its own bar's strokes are looked at, so it is left behind when
        // what it leads to is not played either.
        out.extend(
            part.strokes
                .iter()
                .filter(|s| s.at >= src && s.at < src + bar)
                .map(|s| Stroke {
                    at: s.at - src + dst,
                    ..*s
                }),
        );
    }
}

/// Puts a crash at the start of a section, in place of whatever was keeping
/// time there: a drummer has two hands.
fn crash_at(strokes: &mut Vec<Stroke>, from: usize, at: i64) {
    let keeper = timekeeper(&strokes[from..]);
    let here = |s: &Stroke| (s.at - at).abs() < 60;
    if strokes[from..]
        .iter()
        .any(|s| here(s) && matches!(s.piece, Piece::Crash | Piece::CrashAlt))
    {
        return;
    }
    let mut i = 0;
    strokes.retain(|s| {
        i += 1;
        i <= from || !here(s) || Some(s.piece) != keeper
    });
    strokes.push(Stroke {
        at,
        len: 480,
        piece: Piece::Crash,
        velocity: 0.85,
        swing: None,
        nudge: 0,
    });
}

/// A part at half or double time. The backbeat, the kick and the toms move;
/// the cymbals and the percussion go on at the pace they had, which is what
/// "half-time feel" means to a drummer.
fn in_time(part: &Part, groove: &Groove, choice: i64) -> Part {
    let moves = |p: Piece| matches!(p.family(), Family::Kick | Family::Snare | Family::Toms);
    let long = groove.bar() * part.bars as i64;
    let mut out = part.clone();
    match choice {
        0 => {
            out.bars *= 2;
            out.strokes = part
                .strokes
                .iter()
                .flat_map(|s| {
                    let twice = if moves(s.piece) {
                        [Some(Stroke { at: s.at * 2, ..*s }), None]
                    } else {
                        let again = Stroke {
                            at: s.at + long,
                            ..*s
                        };
                        // One crash for the two bars.
                        let once = matches!(s.piece, Piece::Crash | Piece::CrashAlt);
                        [Some(*s), (!once).then_some(again)]
                    };
                    twice.into_iter().flatten()
                })
                .collect();
        }
        2 => {
            let step = groove.step();
            out.strokes = part
                .strokes
                .iter()
                .flat_map(|s| {
                    if !moves(s.piece) {
                        return [Some(*s), None];
                    }
                    // What would land between the steps is too quick to play.
                    if s.is_ghost() || (s.at / 2) % step != 0 {
                        return [None, None];
                    }
                    let first = Stroke { at: s.at / 2, ..*s };
                    let second = Stroke {
                        at: s.at / 2 + long / 2,
                        ..*s
                    };
                    [Some(first), Some(second)]
                })
                .flatten()
                .collect();
        }
        _ => return out,
    }
    sort(&mut out.strokes);
    out
}
