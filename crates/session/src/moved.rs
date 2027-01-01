//! **Lanes as the project's LFOs and macros move them** — see
//! [`applause_model::movers`].
//!
//! What moves a lane is worked into its curve before the song is compiled, so that
//! nothing after this knows of it: the engine plays a lane with more corners, a bounce
//! is what was heard, and a controller's lane sends more messages. It is a function of
//! where the song is, so a curve is drawn for as long as there is song, and for
//! [`AT_LEAST`] in any case: behind the last clip somebody may be playing along.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

use applause_model::automation::{AutomationLane, AutomationTarget};
use applause_model::curve::Interp;
use applause_model::ids::{LaneId, MoverId};
use applause_model::list::Seen;
use applause_model::movers::{Lfo, LfoShape, Mover, MoverKind, Turn};
use applause_model::track::Track;
use applause_model::{Document, List};
use applause_time::{MusicalTime, TempoMap};

/// How many seconds of the song a mover goes on for, whatever is in it.
const AT_LEAST: f64 = 600.0;
/// The end is counted in steps of this, so that it is not another one with every
/// clip that is made longer.
const STEP: i64 = MusicalTime::BEAT.0 * 256;
/// How many straight pieces a turn is cut into, and one that is over in less than
/// [`FAST`] seconds.
const PIECES: (i64, i64) = (16, 8);
const FAST: f64 = 0.1;
/// How many movers may move one another in a row.
const DEEP: usize = 8;

/// The curves that were worked out, with what they were worked out from.
#[derive(Default)]
pub(crate) struct Drawn {
    by: Option<(Vec<Mover>, List<AutomationLane>, MusicalTime)>,
    lanes: HashMap<LaneId, (Seen<AutomationLane>, f64, Arc<AutomationLane>)>,
}

impl Drawn {
    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }
}

/// `doc` with what moves its lanes worked into them. The very same one if nothing
/// does.
pub(crate) fn moved<'a>(doc: &'a Document, drawn: &mut Drawn) -> Cow<'a, Document> {
    let any = |t: &Track| t.lanes.iter().any(AutomationLane::is_moved);
    if !doc.strips().any(any) {
        drawn.clear();
        return Cow::Borrowed(doc);
    }
    let moving = Moving::of(doc);
    let master = &doc.master.strip.lanes;
    let same = drawn.by.as_ref().is_some_and(|(movers, lanes, end)| {
        movers == doc.movers() && lanes == master && *end == moving.end
    });
    if !same {
        drawn.lanes.clear();
        drawn.by = Some((doc.movers().to_vec(), master.clone(), moving.end));
    }
    let mut out = doc.clone();
    for (t, to) in doc.strips().zip(out.strips_mut()) {
        for (i, lane) in t.lanes.iter().enumerate().filter(|(_, l)| l.is_moved()) {
            let rest = t.rest(lane);
            let kept = drawn.lanes.get(&lane.id).filter(|(seen, was, _)| {
                seen.same_at(0, &t.lanes, i) && *was == rest
            });
            let curve = match kept {
                Some((_, _, curve)) => curve.clone(),
                None => {
                    let curve = Arc::new(moving.draw(t, lane));
                    let seen = Seen::one(&t.lanes, i);
                    drawn.lanes.insert(lane.id, (seen, rest, curve.clone()));
                    curve
                }
            };
            to.lanes.replace(i, curve);
        }
    }
    Cow::Owned(out)
}

/// Where the moves of a document are read.
pub struct Moving<'a> {
    doc: &'a Document,
    tempo: &'a TempoMap,
    end: MusicalTime,
}

impl<'a> Moving<'a> {
    pub fn of(doc: &'a Document) -> Self {
        let clips = |t: &Track| {
            let midi = t.clips.iter().map(|c| c.start + c.len).max();
            let audio = t.audio_clips.iter().map(|c| c.start + c.len).max();
            let drawn = t.lanes.iter().filter_map(|l| Some(l.curve.points().last()?.at)).max();
            midi.max(audio).max(drawn)
        };
        let last = doc.strips().filter_map(clips).max().unwrap_or(MusicalTime::ZERO);
        let least = MusicalTime::from_beats(doc.tempo.beat_at_seconds(AT_LEAST));
        let end = last.max(least).0;
        Self {
            doc,
            tempo: &doc.tempo,
            end: MusicalTime((end + STEP - 1) / STEP * STEP),
        }
    }

    /// What `lane` of `strip` reads at `at`, with what moves it, in its own unit.
    pub fn value(&self, strip: &Track, lane: &AutomationLane, at: MusicalTime) -> f64 {
        lane.value(self.travel(strip, lane, at, 0))
    }

    /// The same as a part of the travel of its control.
    fn travel(&self, strip: &Track, lane: &AutomationLane, at: MusicalTime, deep: usize) -> f64 {
        let base = lane.value_at(at).unwrap_or_else(|| strip.rest(lane));
        let moves = lane.moves.iter().filter(|_| lane.is_moved() && deep < DEEP);
        let by = moves.map(|m| m.depth * self.mover(m.by, at, deep + 1)).sum::<f64>();
        (lane.travel(base) + by).clamp(0.0, 1.0)
    }

    /// What a mover gives at `at`: a macro 0 to 1, an LFO -1 to 1.
    fn mover(&self, id: MoverId, at: MusicalTime, deep: usize) -> f64 {
        let Some(m) = self.doc.mover(id) else {
            return 0.0;
        };
        let value = self.amount(m, at, deep);
        match m.kind {
            MoverKind::Macro => value,
            MoverKind::Lfo(lfo) => value * lfo.at(self.turns(&lfo, at), id.get()),
        }
    }

    fn amount(&self, m: &Mover, at: MusicalTime, deep: usize) -> f64 {
        match self.lane_of(m.id) {
            Some(lane) => self.travel(&self.doc.master.strip, lane, at, deep),
            None => m.value,
        }
    }

    /// Where a macro is at `at`, or how much of an LFO there is: 0 to 1, with what is
    /// drawn for it and what moves it.
    pub fn stands(&self, m: &Mover, at: MusicalTime) -> f64 {
        self.amount(m, at, 0)
    }

    /// The lane that has the say over a mover's value, if one does.
    fn lane_of(&self, id: MoverId) -> Option<&'a AutomationLane> {
        let target = AutomationTarget::Mover { mover: id };
        let lanes = &self.doc.master.strip.lanes;
        lanes.iter().find(|l| l.target == target && (l.drives() || l.is_moved()))
    }

    /// How often `lfo` has gone round at `at`, before its phase.
    pub fn turns(&self, lfo: &Lfo, at: MusicalTime) -> f64 {
        match lfo.turn {
            Turn::Beats(len) => at.0 as f64 / len.0 as f64,
            Turn::Hz(hz) => self.tempo.seconds_at(at) * hz,
        }
    }

    /// Where the song is when `lfo` has gone round this often.
    fn at_turn(&self, lfo: &Lfo, turns: f64) -> MusicalTime {
        match lfo.turn {
            Turn::Beats(len) => MusicalTime((turns * len.0 as f64).round() as i64),
            Turn::Hz(hz) => MusicalTime::from_beats(self.tempo.beat_at_seconds(turns / hz)),
        }
    }

    /// The lane with its moves drawn into its curve, and none left.
    fn draw(&self, strip: &Track, lane: &AutomationLane) -> AutomationLane {
        let mut at = vec![MusicalTime::ZERO, self.end];
        self.corners(lane, &mut at, 0);
        at.retain(|t| (MusicalTime::ZERO..=self.end).contains(t));
        at.sort_unstable();
        at.dedup();
        self.stops(strip, lane, &mut at);
        let mut out = AutomationLane::new(lane.id, lane.target, lane.default);
        (out.scale, out.mode) = (lane.scale, lane.mode);
        // Of a run of equal values only the two ends.
        let mut held: Option<(MusicalTime, f64)> = None;
        let mut last = f64::NAN;
        for at in at {
            let value = self.value(strip, lane, at);
            if value == last {
                held = Some((at, value));
                continue;
            }
            if let Some((at, value)) = held.take() {
                out.curve.set(at, value, Interp::Linear);
            }
            out.curve.set(at, value, Interp::Linear);
            last = value;
        }
        out
    }

    /// Where the control comes to one end of its travel between two corners, added to
    /// them: a line straight past there would round it off.
    fn stops(&self, strip: &Track, lane: &AutomationLane, at: &mut Vec<MusicalTime>) {
        let stopped = |at| matches!(self.travel(strip, lane, at, 0), t if t <= 0.0 || t >= 1.0);
        let mut more = Vec::new();
        let mut was = stopped(MusicalTime::ZERO);
        for w in at.windows(2) {
            let now = stopped(w[1]);
            if now != was {
                let (mut a, mut b) = (w[0].0, w[1].0);
                while b - a > 8 {
                    let mid = (a + b) / 2;
                    match stopped(MusicalTime(mid)) == was {
                        true => a = mid,
                        false => b = mid,
                    }
                }
                more.push(MusicalTime(b));
            }
            was = now;
        }
        at.extend(more);
        at.sort_unstable();
        at.dedup();
    }

    /// Everywhere a straight line has to end for what `lane` reads to be drawn with
    /// them. Before a jump and after it are a tick apart.
    fn corners(&self, lane: &AutomationLane, out: &mut Vec<MusicalTime>, deep: usize) {
        let points = lane.curve.points();
        out.extend(points.iter().map(|p| p.at));
        for w in points.windows(2) {
            let span = (w[1].at - w[0].at).0;
            if w[0].interp == Interp::Hold {
                out.push(w[1].at - MusicalTime(1));
            } else if w[0].value != w[1].value {
                let n = (span * 8 / MusicalTime::BEAT.0).clamp(4, 128);
                out.extend((1..n).map(|k| w[0].at + MusicalTime(span * k / n)));
            }
        }
        if !lane.is_moved() || deep >= DEEP {
            return;
        }
        for m in &lane.moves {
            let Some(mover) = self.doc.mover(m.by) else {
                continue;
            };
            if let MoverKind::Lfo(lfo) = mover.kind {
                self.turnings(&lfo, out);
            }
            if let Some(lane) = self.lane_of(m.by) {
                self.corners(lane, out, deep + 1);
            }
        }
    }

    fn turnings(&self, lfo: &Lfo, out: &mut Vec<MusicalTime>) {
        let last = self.turns(lfo, self.end) + lfo.phase;
        let fast = match lfo.turn {
            Turn::Hz(hz) => 1.0 / hz < FAST,
            Turn::Beats(len) => {
                let bpm = self.tempo.bpm_at_tick(MusicalTime::ZERO);
                len.0 as f64 / MusicalTime::BEAT.0 as f64 * 60.0 / bpm < FAST
            }
        };
        let n = if fast { PIECES.1 } else { PIECES.0 };
        let flat = matches!(lfo.shape, LfoShape::Square | LfoShape::Steps);
        for turn in 0..=last.ceil() as i64 {
            let at = |part: f64| self.at_turn(lfo, turn as f64 + part - lfo.phase);
            for corner in lfo.shape.corners() {
                out.push(at(*corner));
                if lfo.shape.jumps() {
                    // And the tick after, as one of so many a second falls between two.
                    out.extend([-1, 1].map(|by| at(*corner) + MusicalTime(by)));
                }
            }
            if !flat {
                out.extend((0..n).map(|k| at(k as f64 / n as f64)));
            }
        }
    }
}
