//! The operators once more, as one would write them down: a sample at a time,
//! an operator at a time, one note at a time, with the sine from the library.
//! For the tests, to hold [`super::kernel`] against, in sound and in time.

use super::kernel::{Common, Line, Mode, Note, State, Strand};
use super::params::{MOST_TURNS, OPS, UNISON};
use super::plan::{each, has, Plan};
use crate::parts::bank::Bank;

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
            for step in plan.steps() {
                let all = match step {
                    super::plan::Step::Straight(op) => 1u8 << op,
                    super::plan::Step::Round(all) => *all,
                };
                for op in each(all) {
                    let mut push = 0.0;
                    for from in 0..OPS {
                        let k = op * OPS + from;
                        let y = if has(plan.before[op], from) {
                            now[from]
                        } else if has(plan.around[op], from) {
                            0.5 * (state.last[0][from] + state.last[1][from])
                        } else {
                            continue;
                        };
                        push += y * along((note.cells.from[k], note.cells.to[k]), t, note, n);
                    }
                    phase[op] += steps[op];
                    let mut at = phase[op];
                    let mut more = 0.0;
                    let mut loud = along((note.level.from[op], note.level.to[op]), t, note, n);
                    let pushed = plan.before[op] | plan.around[op] != 0;
                    let up = (push / MOST_TURNS).clamp(-4.0, 4.0);
                    match common.modes[op] {
                        Mode::Phase => {
                            at += f64::from(push);
                            more = f64::from(push - state.pushed[op]);
                            state.pushed[op] = push;
                        }
                        Mode::Frequency => {
                            more = f64::from(push) * std::f64::consts::TAU * steps[op];
                            at += more;
                            phase[op] = at;
                        }
                        Mode::Amplitude => loud *= 1.0 + up,
                        Mode::Ring if pushed => loud *= up,
                        Mode::Ring => {}
                    }
                    let wave = match common.banks[op] {
                        None => {
                            let whole = left(steps[op] + more) / left(steps[op]);
                            ((std::f64::consts::TAU * (at - 0.5 * more)).sin() * whole) as f32
                        }
                        Some(bank) => {
                            let place = (note.place.from[op], note.place.to[op]);
                            let place = along(place, t, note, n).clamp(0.0, 1.0);
                            let speed = speeds[s.note as usize][op].max(note.step[op]);
                            table(bank, bank.level(speed, 0.5), place, at)
                        }
                    };
                    now[op] = wave * loud;
                }
            }
            state.last = [now, state.last[0]];
            for op in each(plan.heard) {
                for side in 0..1 + usize::from(common.wide) {
                    let loud = &note.sides[side];
                    let loud = along((loud.from[op], loud.to[op]), t, note, n);
                    sums[s.into as usize][side][t] +=
                        now[op] * loud * note.loud[side][s.copy as usize];
                }
            }
        }
        state.phase = phase.map(|p| ((p - p.floor()) * 4_294_967_296.0) as u64 as u32);
    }
}
