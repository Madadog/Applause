//! The operators once more, as one would write them down: a sample at a time,
//! an operator at a time, one note at a time, with the sine from the library.
//! For the tests, to hold [`super::kernel`] against, in sound and in time.

use super::kernel::{Common, Line, Mode, Note, State, Strand};
use super::params::{index, MOST_TURNS, OPS, UNISON};
use super::plan::{each, has, Plan};
use super::quick::{to, Push, Waves, Wire, FILTER, LFO, NOBODY};
use crate::parts::bank::Bank;
use crate::parts::routes::bent;

fn along(span: (f32, f32), t: usize, note: &Note, n: usize) -> f32 {
    let part = (t + 1 - note.start) as f32 / (n - note.start) as f32;
    span.0 + (span.1 - span.0) * part
}

fn table(bank: &Bank, level: usize, place: f32, turns: f64) -> f32 {
    let at = place * (bank.frames() - 1) as f32;
    let first = at as usize;
    let part = at - first as f32;
    let one = |frame: usize| {
        let points = bank.frame(level, frame).points();
        let x = (turns - turns.floor()) * (points.len() - 1) as f64;
        let k = (x as usize).min(points.len() - 2);
        let x = (x - k as f64) as f32;
        let ([v0, d0], [v1, d1]) = (points[k], points[k + 1]);
        let (a, b) = (
            2.0 * v0 + d0 - 2.0 * v1 + d1,
            3.0 * v1 - 3.0 * v0 - 2.0 * d0 - d1,
        );
        ((a * x + b) * x + d0) * x + v0
    };
    one(first) * (1.0 - part) + one(first + 1) * part
}

/// How much there is left of a sine that goes `turns` round in a sample.
fn left(turns: f64) -> f64 {
    let x = std::f64::consts::PI * turns.abs().clamp(1e-9, 1.0);
    x.sin() / x
}

/// What there is to push with at sample `t`.
struct Here<'a> {
    note: &'a Note,
    place: usize,
    waves: &'a Waves,
    t: usize,
    n: usize,
}

impl Here<'_> {
    fn along(&self, ends: [f32; 2]) -> f32 {
        along(ends.into(), self.t, self.note, self.n)
    }

    /// What those of `wires` come to that push `what`, the operators being where
    /// `ops` says.
    fn come_to(&self, wires: &[Wire], what: Push, ops: impl Fn(usize) -> f32) -> f32 {
        let source = |by: u8| match usize::from(by) {
            by if by < OPS => ops(by),
            FILTER => self.note.quick.behind[self.t],
            by => self.waves[by - LFO][self.place][self.t],
        };
        let wires = wires.iter().filter(|w| w.what == what);
        let one = |w: &Wire| {
            let and = if w.and == NOBODY { 1.0 } else { source(w.and) };
            bent_or_not(source(w.from), w.bend) * and * self.along(self.note.quick.of(w.id))
        };
        wires.map(one).sum()
    }
}

fn bent_or_not(x: f32, bend: f32) -> f32 {
    if bend == 1.0 {
        x
    } else {
        bent(x, bend)
    }
}

/// How much more the square of a knob is, once it is pushed by `x`.
fn stronger(knob: f32, x: f32, gain: f32) -> f32 {
    let square = |a: f32| (a * a * gain).min(1.0);
    square((knob + x).clamp(0.0, 1.0)) - square(knob)
}

#[allow(clippy::too_many_arguments)]
pub fn work(
    plan: &Plan,
    common: &Common,
    notes: &[Note],
    states: &mut [[State; UNISON]],
    strands: &[Strand],
    n: usize,
    // How fast each operator of each note is taken to go round, for choosing
    // what to read of its table.
    speeds: &[[f32; OPS]],
    waves: &Waves,
    sums: &mut [[Line; 2]],
) {
    for s in strands {
        let note = &notes[s.note as usize];
        let state = &mut states[s.note as usize][s.copy as usize];
        let steps: [f64; OPS] = std::array::from_fn(|op| {
            let step = note.step[op] * note.apart[s.copy as usize] + note.shift[op];
            f64::from(step)
        });
        let mut phase = state.phase.map(|p| f64::from(p) / 4_294_967_296.0);
        for t in note.start..n {
            let mut now = [0.0f32; OPS];
            let quick = &note.quick;
            let place = s.note as usize;
            let here = Here {
                note,
                place,
                waves,
                t,
                n,
            };
            for step in plan.steps() {
                let all = match step {
                    super::plan::Step::Straight(op) => 1u8 << op,
                    super::plan::Step::Round(all) => *all,
                };
                for op in each(all) {
                    // Who is in a loop with it is a sample late.
                    let ops = |from: usize| match has(plan.around[op], from) {
                        true => 0.5 * (state.last[0][from] + state.last[1][from]),
                        false => now[from],
                    };
                    let wires = common.wires.to(op);
                    let come_to = |what: Push| here.come_to(wires, what, ops);
                    let mut push = 0.0;
                    for from in each(common.matrix[op]) {
                        let k = op * OPS + from;
                        let mut amount = here.along([note.cells.from[k], note.cells.to[k]]);
                        let what = Push::Cell(from as u8);
                        if let Some(wire) = wires.iter().find(|w| w.what == what) {
                            let id = usize::from(wire.id);
                            let knob = here.along([quick.cells[0][id], quick.cells[1][id]]);
                            let to = (knob + come_to(what)).clamp(-1.0, 1.0);
                            amount += (index(to) - index(knob)) * here.along(quick.depth);
                        }
                        push += ops(from) * amount;
                    }
                    let depth = here.along(quick.depth);
                    push *= (depth + come_to(Push::Depth)).clamp(0.0, 2.0) / depth;
                    let step = steps[op] * f64::from(come_to(Push::Pitch).exp2());
                    phase[op] += step;
                    // How much further than by itself it goes in this sample.
                    let mut more = step - steps[op];
                    let mut loud = here.along([note.level.from[op], note.level.to[op]]);
                    let knob = here.along([quick.level.from[op], quick.level.to[op]]);
                    loud += stronger(knob, come_to(Push::Level), quick.gain[op])
                        * here.along([quick.full.from[op], quick.full.to[op]]);
                    let pushed = common.matrix[op] != 0;
                    let up = (push / MOST_TURNS).clamp(-4.0, 4.0);
                    // How far it is pushed from there.
                    let mut away = 0.0;
                    match common.modes[op] {
                        Mode::Phase => away = push,
                        Mode::Frequency => {
                            let push = f64::from(push) * std::f64::consts::TAU * step;
                            phase[op] += push;
                            more += push;
                        }
                        Mode::Amplitude => loud *= 1.0 + up,
                        Mode::Ring if pushed => loud *= up,
                        Mode::Ring => {}
                    }
                    away += come_to(Push::Turns);
                    let at = phase[op] + f64::from(away);
                    more += f64::from(away - state.pushed[op]);
                    state.pushed[op] = away;
                    let wave = match common.banks[op] {
                        None => {
                            let whole = left(steps[op] + more) / left(steps[op]);
                            ((std::f64::consts::TAU * (at - 0.5 * more)).sin() * whole) as f32
                        }
                        Some(bank) => {
                            let place = (note.place.from[op], note.place.to[op]);
                            let place = along(place, t, note, n) + come_to(Push::Place);
                            let place = place.clamp(0.0, 1.0);
                            let speed = speeds[s.note as usize][op].max(note.step[op]);
                            table(bank, bank.level(speed, 0.5), place, at)
                        }
                    };
                    now[op] = wave * loud;
                }
            }
            state.last = [now, state.last[0]];
            let volume = here.come_to(common.wires.to(to::VOLUME), Push::Volume, |by| now[by]);
            for op in each(common.heard) {
                let wires = common.wires.to(to::OUTPUT + op);
                let more = here.come_to(wires, Push::Output, |by| now[by]);
                let knob = here.along([quick.output.from[op], quick.output.to[op]]);
                for side in 0..1 + usize::from(common.wide) {
                    let (loud, full) = (&note.sides[side], &quick.sides[side]);
                    let loud = along((loud.from[op], loud.to[op]), t, note, n)
                        + stronger(knob, more, 1.0) * here.along([full.from[op], full.to[op]]);
                    let loud = loud * volume.min(3.0).exp2();
                    sums[s.into as usize][side][t] +=
                        now[op] * loud * note.loud[side][s.copy as usize];
                }
            }
        }
        state.phase = phase.map(|p| ((p - p.floor()) * 4_294_967_296.0) as u64 as u32);
    }
}
