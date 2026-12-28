//! **Where an oscillator jumps**, for those whose phase it pushes.
//!
//! The analog module's saw and pulse jump, and what they push has to jump with them
//! ([`crate::parts::jumps`] says why). So one that is to push somebody's phase puts
//! down beside its samples what they would be with the jumps left as they are, and
//! where those are ([`tell`]). Whoever is pushed takes that instead ([`push`]), knows
//! then how fast it really goes, which without the jumps is a good deal slower
//! ([`hurry`]), and is put right for the four samples about each jump ([`mend`]).
//!
//! This is for a wire that brings the samples as they are, from an oscillator that
//! nothing pushes, to one that reads a wave without a warp. Everything else is pushed
//! by what is heard, as ever.

use super::kernel::{among, Group, Made, Osc, Pushes};
use super::params::{Module, OSCS};
use super::quick::{Push, Wire, Wires, NOBODY};
use super::rows::{as_phase, round, Bits, Row, Rows, Stretch, Way, GROUP, LONGEST};
use super::table::{jumps, plain, Reader};
use crate::parts::joins::REACH;
use crate::parts::jumps::{bare_saw, of_a_saw, rounded, Jump, Steep};
use crate::parts::wide::Eight;

/// What eight strands say of their jumps over a tick.
#[derive(Clone, Copy)]
pub struct Edges {
    /// The samples, with every jump as it is.
    pub bare: Rows,
    /// How far round each strand is, and how much of a turn goes by in a sample.
    pub at: Rows,
    pub step: Way,
    /// There are two saws in a pulse, if any of the eight is one. The second is so far
    /// ahead of the first.
    pub pulse: bool,
    pub ahead: Way,
    /// By how much each of them jumps.
    pub up: [Way; 2],
}

/// The most jumps there are near one sample: of three that push, both saws of each, the
/// last time round and the next.
const MOST: usize = OSCS * 2 * 2;

/// How much of a turn in a sample is too much for one to say where it jumps: from half of
/// that on it does so less and less. Its next jump but one has to be more than two samples
/// away, and by then nobody hears it any more either.
const TOO_FAST: f32 = 0.5;

/// Whether a wire can bring them.
fn brings(wire: &Wire) -> bool {
    let from = usize::from(wire.from);
    from < OSCS && wire.what == Push::Turns && wire.and == NOBODY && wire.bend == 1.0
}

/// Whether an oscillator can be told.
fn listens(osc: &Osc) -> bool {
    matches!(osc.module, Module::Table | Module::Analog) && plain(osc)
}

/// Whether anybody can be told by `o` when it jumps.
pub fn wanted(wires: &Wires, osc: &[Osc; OSCS], o: usize) -> bool {
    let to = |to: &usize| {
        wires
            .to(*to)
            .iter()
            .any(|w| usize::from(w.from) == o && brings(w))
    };
    osc[o].module == Module::Analog
        && plain(&osc[o])
        && (0..OSCS)
            .filter(|to| *to != o && listens(&osc[*to]))
            .any(|other| to(&other))
}

/// Which of the wires in `bits` bring `osc` jumps, `there` being who has any to tell:
/// a bit for each.
pub fn told(osc: &Osc, wires: &[Wire], bits: u64, there: u8) -> u64 {
    if there == 0 || !listens(osc) {
        return 0;
    }
    let brought = among(wires, bits).filter(|(_, w)| brings(w) && there >> w.from & 1 == 1);
    brought.take(OSCS).fold(0, |all, (k, _)| all | 1 << k)
}

/// How much of what there is to tell is told at sample `t`, for how fast it goes.
#[inline(always)]
fn slowness<E: Eight>(group: &Group<'_>, t: usize) -> E {
    let speed = group.step.at::<E>(t).abs();
    (E::all(2.0) - speed * E::all(2.0 / TOO_FAST)).within(0.0, 1.0)
}

/// Put down where an oscillator jumps, once it has made its samples, and say whether it
/// does at all: it may be on its way from a sine to a triangle.
#[inline(always)]
pub fn tell<E: Eight>(
    wave: &Reader<'_>,
    group: &Group<'_>,
    phases: &[Bits; LONGEST],
    out: &Made,
    r: Stretch,
    to: &mut Edges,
) -> bool {
    let (none, one) = (E::all(0.0), E::all(jumps()));
    let ((mut first, on), (mut last, on_last)) = (wave.saws::<E>(r.from), wave.saws::<E>(r.to - 1));
    let (slow, slow_last) = (slowness(group, r.from), slowness(group, r.to - 1));
    for k in 0..2 {
        (first[k], last[k]) = (first[k] * slow, last[k] * slow_last);
    }
    // A way is told what was just before it.
    let part = E::all(1.0 / (r.to - 1 - r.from).max(1) as f32);
    to.step = group.step;
    to.pulse = first[1].least(last[1]).any_less(none);
    to.ahead = Way::new(on - (on_last - on) * part, on_last, r.from, r.to);
    for k in 0..2 {
        let (a, b) = (first[k] * one, last[k] * one);
        to.up[k] = Way::new(a - (b - a) * part, b, r.from, r.to);
    }
    let any = none.any_less(first[0].most(last[0]));
    let (Some((saw, only)), true) = (group.ready.saw(), any) else {
        to.bare[r.from..r.to].copy_from_slice(&out[r.from + 2..r.to + 2]);
        return false;
    };
    let only = only && !slow.least(slow_last).any_less(E::all(1.0));
    for t in r.from..r.to {
        let phase = phases[t].get::<E>();
        let x = round::<E>(phase);
        let (mut up, ahead) = wave.saws::<E>(t);
        let mut y = match only {
            true => bare_saw(x, up[0] * one),
            false => {
                let slow = slowness(group, t);
                (up[0], up[1]) = (up[0] * slow, up[1] * slow);
                out[t + 2].get::<E>() + up[0] * (bare_saw(x, one) - saw.first(phase))
            }
        };
        if to.pulse {
            y = y + bare_saw((x + ahead).part(), up[1] * one);
            // That it is made of nothing but saws is said only of the first.
            if !only {
                y = y - up[1] * saw.first::<E>(phase + as_phase::<E>(ahead));
            }
        }
        to.at[t].set(x);
        to.bare[t].set(y);
    }
    true
}

/// The same laid out as the strands of a group of another oscillator: `at` says which of
/// `from` and which strand of that each is.
pub fn lay(from: &[Edges], at: &[(usize, usize); GROUP], r: Stretch, to: &mut Edges) {
    let row = |rows: &dyn Fn(usize) -> f32| Row(std::array::from_fn(rows));
    for t in r.from..r.to {
        to.bare[t] = row(&|l| from[at[l].0].bare[t].0[at[l].1]);
        to.at[t] = row(&|l| from[at[l].0].at[t].0[at[l].1]);
    }
    let way = |of: &dyn Fn(&Edges) -> &Way| Way::moved(|l| (of(&from[at[l].0]), at[l].1));
    to.pulse = at.iter().any(|at| from[at.0].pulse);
    to.step = way(&|from| &from.step);
    to.ahead = way(&|from| &from.ahead);
    to.up = [way(&|from| &from.up[0]), way(&|from| &from.up[1])];
}

/// Those who tell a group, and how far each pushes it.
pub type Tellers<'a> = [Option<(&'a Edges, &'a Way)>; OSCS];

/// The jumps near a sample.
struct Near<E> {
    all: [Jump<E>; MOST],
    count: usize,
}

impl<E: Eight> Near<E> {
    /// Those of a saw that is `x` round and jumps by `up`, if any of the eight is so near
    /// to the end of a turn.
    #[inline(always)]
    fn saw(&mut self, x: E, step: E, up: E) {
        let to_the_end = x.least(E::all(1.0) - x);
        if !to_the_end.any_less(step.abs() * E::all(REACH)) {
            return;
        }
        for jump in &of_a_saw(x, step, up) {
            if jump.near() {
                self.all[self.count] = *jump;
                self.count += 1;
            }
        }
    }

    /// Those of whoever tells this one at sample `t`.
    #[inline(always)]
    fn at(&mut self, tellers: &Tellers<'_>, t: usize) -> &[Jump<E>] {
        self.count = 0;
        for (from, far) in tellers.iter().flatten() {
            let (x, step, far) = (from.at[t].get::<E>(), from.step.at::<E>(t), far.at::<E>(t));
            self.saw(x, step, from.up[0].at::<E>(t) * far);
            if from.pulse {
                let ahead = (x + from.ahead.at(t)).part();
                self.saw(ahead, step + from.ahead.by(), from.up[1].at::<E>(t) * far);
            }
        }
        &self.all[..self.count]
    }
}

/// Add what they push to the turns that there are.
#[inline(always)]
pub fn push<E: Eight>(tellers: &Tellers<'_>, r: Stretch, turns: &mut Rows) {
    for (from, far) in tellers.iter().flatten() {
        for t in r.from..r.to {
            let more = far.at::<E>(t) * from.bare[t].get();
            turns[t].set(turns[t].get::<E>() + more);
        }
    }
}

/// How much a saw has jumped by since the last sample that jumps by `up`: whether it
/// went over the end of its turn, one way or the other.
#[inline(always)]
fn crossed<E: Eight>(x: E, was: E, up: E) -> E {
    let half = E::all(0.5);
    up.where_less(half, was - x) - up.where_less(half, x - was)
}

/// How much of a turn goes by in each sample, the jumps left out.
#[inline(always)]
pub fn hurry<E: Eight>(
    tellers: &Tellers<'_>,
    group: &mut Group<'_>,
    push: &Pushes,
    faster: bool,
    r: Stretch,
    speed: &mut Rows,
) {
    let mut most = E::all(0.0);
    for t in (r.from..r.to).rev() {
        let mut step = group.step.at::<E>(t);
        if faster {
            step = step + push.faster[t].get();
        }
        // What the first is pushed by is not known. It is about that of the second.
        let s = t.max(r.from + 1);
        if s < r.to {
            step = step + push.turns[s].get::<E>() - push.turns[s - 1].get();
            for (from, far) in tellers.iter().flatten() {
                let far = far.at::<E>(s);
                let (x, was) = (from.at[s].get::<E>(), from.at[s - 1].get::<E>());
                step = step - crossed(x, was, from.up[0].at::<E>(s) * far);
                if from.pulse {
                    let ahead = (x + from.ahead.at(s)).part();
                    let was = (was + from.ahead.at(s - 1)).part();
                    step = step - crossed(ahead, was, from.up[1].at::<E>(s) * far);
                }
            }
        }
        most = most.most(step.abs());
        speed[t].set(step);
    }
    group.fastest.set(group.fastest.get::<E>().most(most));
}

/// A wave as it is at one sample.
struct Now<'a, 'b>(&'a Reader<'b>, usize);

impl<E: Eight> Steep<E> for Now<'_, '_> {
    #[inline(always)]
    fn steep(&self, x: E) -> [E; 3] {
        self.0.steep(self.1, x)
    }
}

/// Put right what an oscillator made that jumps because it is pushed by jumps.
#[inline(always)]
pub fn mend<E: Eight>(
    tellers: &Tellers<'_>,
    wave: &Reader<'_>,
    phases: &[Bits; LONGEST],
    speed: &Rows,
    r: Stretch,
    out: &mut Made,
) {
    let none = E::all(0.0);
    let mut near = Near {
        all: [Jump {
            ago: none,
            by: none,
        }; MOST],
        count: 0,
    };
    for t in r.from..r.to {
        let jumps = near.at(tellers, t);
        if !jumps.is_empty() {
            let at = round::<E>(phases[t].get::<E>());
            let more = rounded(jumps, at, speed[t].get(), &Now(wave, t));
            out[t + 2].set(out[t + 2].get::<E>() + more);
        }
    }
}
