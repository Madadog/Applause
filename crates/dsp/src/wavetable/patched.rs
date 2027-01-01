//! **A note that has a graph** ([`super::graph`]), after its oscillators: what
//! [`super::after`] does for one that has none.
//!
//! What goes past the filters by itself, or from one into the other, does so here in
//! the same shares; with nothing but the usual ways it comes to the same sound.

use super::after::{a_filter, average, behind, gather_one, Room};
use super::filters::Kind;
use super::graph::{FILTER_1, FILTER_2, OSC};
use super::kernel::{has, Desk, Stage, MAKERS, TOGETHER};
use super::params::FILTERS;
use super::quick::to;
use super::rows::Slope;
use super::voice::{Life, Set, Voice, LOUDNESS};
use crate::parts::graph::PARTS;
use crate::parts::patch::{Patch, Seat, Tick, Way};
use crate::parts::wide::{exp2, Eight};

/// How much of something goes by each way, left and right, at both ends of a tick.
type Parts = [[[f32; 2]; 2]; PARTS];

/// The notes in the stage's seats from their oscillators to `sum`; or, if they are
/// `over`, only what still rings of them.
#[inline(always)]
pub fn work<E: Eight>(
    s: &mut Stage<'_>,
    desk: &Desk,
    room: &mut Room,
    (voices, set): (&mut [Voice], &Set),
    patch: &mut Patch,
    sum: &mut [super::rows::Line; 2],
    over: bool,
) {
    let plan = &set.graph;
    let sides = 1 + usize::from(s.common.wide);
    let (first, last) = (s.start / 8, s.n / 8);
    let mut shares = [[[[[0.0; 2]; 2]; PARTS]; MAKERS + 1]; TOGETHER];
    let mut seats = [Seat::default(); TOGETHER];
    for (note, place) in s.seats.iter().enumerate() {
        let place = *place as usize;
        let v = &voices[place];
        seats[note] = Seat {
            place,
            pace: v.pace,
            moved: v.for_graph(),
            over,
            left: match v.life {
                Life::Cut => v.fading,
                _ => [1.0; 2],
            },
            empty: false,
        };
        patch.sit(note);
        for side in 0..2 {
            let [a, b] = v.series;
            shares[note][MAKERS][0][side] = [1.0 - a, 1.0 - b];
            shares[note][MAKERS][1][side] = [a, b];
        }
        if over {
            continue;
        }
        for o in (0..MAKERS).filter(|o| has(s.common.heard, *o)) {
            let part = &s.notes[place].parts[o];
            shares[note][o] = parts_of(&part.full);
            let wires = s.common.wires.to(to::LEVEL + o);
            let level = Slope::<E>::new(part.level[0], part.level[1], s.start, s.n);
            for side in 0..sides {
                // All of it, wherever it goes.
                let all = |l: [f32; 6]| l[side] + l[2 + side] + l[4 + side];
                let [from, till] = part.loud.map(all);
                let by = Slope::<E>::new(from, till, s.start, s.n);
                let louder = gather_one::<E>(s, desk, wires, (note, side), &mut room.louder);
                let [from, till] = part.full.map(all);
                let full = Slope::<E>::new(from, till, s.start, s.n);
                let to = &mut patch.source(note, OSC + o as u8)[side];
                let (to, _) = to.as_chunks_mut::<8>();
                for k in first..last {
                    let mut all = by.at(k);
                    if louder {
                        let level = level.at(k);
                        let to = (level + room.louder.get(k)).within(0.0, 1.0);
                        all = all + (to * to - level * level) * full.at(k);
                    }
                    (desk.mixed[o][note][side].get::<E>(k) * all).put(&mut to[k]);
                }
            }
        }
        // How loud the note is.
        let volume = s.common.wires.to(to::ALL);
        for side in 0..sides {
            let by = Way::new([v.out[0][side], v.out[1][side]], s.start, s.n);
            let loud = &mut patch.loud(note)[side];
            for (k, loud) in loud.iter_mut().enumerate() {
                *loud = by.at(k);
            }
            if !volume.is_empty() && gather_one::<E>(s, desk, volume, (note, side), &mut room.louder)
            {
                let (loud, _) = loud.as_chunks_mut::<8>();
                for k in first..last {
                    let by = room.louder.get::<E>(k) * E::all(LOUDNESS);
                    let by = exp2(by.within(-20.0, 3.0));
                    (E::of(&loud[k]) * by).put(&mut loud[k]);
                }
            }
        }
    }
    if s.common.behind && !over {
        for (f, of) in [FILTER_1, FILTER_2].into_iter().enumerate() {
            if !plan.order().contains(&of) {
                behind::<E>(s, room, f, sides, false);
            }
        }
    }
    let tick = Tick {
        plan,
        knobs: &set.fx,
        levels: &set.levels,
        sides,
        start: s.start,
        n: s.n,
        rate: set.rate,
    };
    let count = s.seats.len();
    patch.run(
        &tick,
        &seats[..count],
        |note, from, part, side| {
            let of = usize::from(from - 1);
            match of.min(MAKERS) {
                // The second filter goes one way, and so does whatever else there is.
                MAKERS if from != FILTER_1 => [1.0; 2],
                of => shares[note][of][usize::from(part)][side],
            }
        },
        |patch, f, goes| {
            debug_assert!(f < FILTERS);
            if !goes[0] {
                return;
            }
            let of = FILTER_1 + f as u8;
            let there = set.filters[f].kind != Kind::Off;
            if there || s.common.behind {
                for note in 0..count {
                    for side in 0..sides {
                        room.buses[f][note][side].0 = patch.made(note, of)[side];
                    }
                }
            }
            if there {
                a_filter::<E>(s, desk, room, voices, set, f, sides);
                for note in 0..count {
                    for side in 0..sides {
                        let to = &mut patch.source(note, of)[side];
                        to[s.start..s.n].copy_from_slice(&room.buses[f][note][side].0[s.start..s.n]);
                    }
                }
            }
            if s.common.behind && !over {
                behind::<E>(s, room, f, sides, true);
            }
        },
    );
    for note in 0..count {
        for (sum, out) in sum.iter_mut().zip(patch.made(note, plan.shape.out())).take(sides) {
            let both = sum.0.iter_mut().zip(out);
            both.for_each(|(sum, x)| *sum += x);
        }
    }
    if s.common.follows != 0 && !over {
        average::<E>(s, desk);
    }
}

/// How much of a source goes by each way: what its levels are, over their sum.
fn parts_of(full: &[[f32; 6]; 2]) -> Parts {
    let mut out = Parts::default();
    for side in 0..2 {
        let all = full.map(|l| l[side] + l[2 + side] + l[4 + side]);
        for (part, out) in out.iter_mut().enumerate() {
            let of = |end: usize| (all[end] != 0.0).then(|| full[end][2 * part + side] / all[end]);
            // At the end where it is silent it is as at the other.
            let ends = [of(0).or(of(1)), of(1).or(of(0))];
            out[side] = ends.map(|x| x.unwrap_or(0.0));
        }
    }
    out
}
