//! **What the knobs come to**: from four hundred numbers to a [`Set`], which is
//! what the notes work from.
//!
//! It is done again in the tick after any of them has moved, all of it: that is
//! a few microseconds, and there is then nothing to keep in step. What nobody
//! hears is found out here too. An operator that is off, or at the bottom of its
//! column and its row, is not in the [`Plan`] and costs nothing.

use super::board::{board, dest, source};
use super::kernel::{Common, Mode};
use super::params::{self, knob, LFOS, MACROS, OPS, SLOTS, UNISON};
use super::plan::{each, Plan};
use super::voice::{Filter, Lfo, Set};
use crate::effects::common::Glide;
use crate::effects::lfo::{round_beats, Shape};
use crate::parts::env::Shapes;
use crate::parts::routes::Routes;
use crate::parts::tables;
use crate::synth::fast::exp2;
use crate::synth::filter::Kind;

/// How far the wheel takes the vibrato, in semitones, while it has nothing else
/// to do.
const WHEEL_VIBRATO: f32 = 0.5;

/// How far apart copies are at a detune of `cents`: what each is times the
/// note.
pub(super) fn apart(copies: usize, cents: f32) -> [f32; UNISON] {
    crate::synth::strewn(copies).map(|o| exp2(o * cents * (1.0 / 1_200.0)))
}

/// How many times the song's rate to work at, and how many of the song's
/// samples a tick is, so that one lasts about a third of a millisecond.
pub(super) fn rates(quality: f32, rate: f32) -> (usize, usize) {
    let already = match rate {
        r if r > 150_000.0 => 4,
        r if r > 75_000.0 => 2,
        _ => 1,
    };
    let wanted = 1usize << (quality.max(0.0) as usize).min(2);
    ((wanted / already).max(1), 16 * already)
}

/// Before anybody has looked at a knob.
pub(super) fn empty_set() -> Set {
    Set {
        rate: 96_000.0,
        a4: 440.0 / 96_000.0,
        version: 0,
        plan: Plan::new([0; OPS], 0, 0),
        common: Common {
            modes: [Mode::Phase; OPS],
            banks: [None; OPS],
            wide: false,
        },
        tune: [0.0; OPS],
        follows: [1.0; OPS],
        level: [0.0; OPS],
        output: [0.0; OPS],
        pan: [0.0; OPS],
        phase: [0.0; OPS],
        free: 0,
        velocity: [0.0; OPS],
        below: [0.0; OPS],
        above: [0.0; OPS],
        key_time: [0.0; OPS],
        centre: 60.0,
        place: [0.0; OPS],
        place_env: [0.0; OPS],
        place_lfo: [0.0; OPS],
        shapes: Shapes::default(),
        others: Shapes::default(),
        others_used: false,
        amounts: [0.0; OPS * OPS],
        depth: 1.0,
        cells: [0.0; OPS * OPS],
        moves_cells: false,
        moves_times: false,
        filter: None,
        lfo: [Lfo {
            shape: Shape::Sine,
            rate: 1.0,
            fade: 0.0,
            together: false,
            used: true,
        }; LFOS],
        vibrato: [0.0; 2],
        routes: Routes::default(),
        macros: [0.0; MACROS],
        copies: 1,
        apart: [1.0; UNISON],
        loud: [[1.0; UNISON]; 2],
        glide: 0.0,
    }
}

/// The knobs as the notes want them, and whether to look again in a tick
/// because something has just come to nothing: what was there a moment ago is
/// still on its way there. `was` is how they were.
pub(super) fn read(
    knobs: &[Glide],
    was: &Set,
    rate: f32,
    times: usize,
    tempo: f64,
    version: u32,
) -> (Set, bool) {
    let at = |id: u32| knobs[id as usize].now();
    let on = |id: u32| at(id) >= 0.5;
    let ops = |what: u32| -> [f32; OPS] { std::array::from_fn(|n| at(params::op(n, what))) };
    let fast = rate * times as f32;
    let routes: Routes<SLOTS> = board().read(at);
    let moved = |d: usize| routes.each().iter().any(|r| r.to == d);
    let mut again = false;

    // Who takes part.
    let mut there = |now: bool, before: bool| {
        again |= !now && before;
        now || before
    };
    let amounts: [f32; OPS * OPS] = std::array::from_fn(|k| at(params::cell(k / OPS, k % OPS)));
    let mut into = [0u8; OPS];
    for (k, a) in amounts.iter().enumerate() {
        let now = *a != 0.0 || moved(dest::CELLS + k);
        if there(now, was.amounts[k] != 0.0) {
            into[k / OPS] |= 1 << (k % OPS);
        }
    }
    let switch = ops(knob::ON);
    let level: [f32; OPS] = std::array::from_fn(|n| at(params::op(n, knob::LEVEL)) * switch[n]);
    let output = ops(knob::OUTPUT);
    let (mut switched, mut heard) = (0u8, 0u8);
    for n in 0..OPS {
        // One that is switched off stays off, whatever moves its level.
        if there(switch[n] > 0.0, was.level[n] != 0.0) {
            switched |= 1 << n;
        }
        let now = output[n] != 0.0 || moved(dest::op(dest::OUTPUT, n));
        if there(now, was.output[n] != 0.0) {
            heard |= 1 << n;
        }
    }
    let plan = Plan::new(into, switched, heard);

    let copies = (at(params::COPIES) as usize).clamp(1, UNISON);
    let spread = at(params::SPREAD);
    let one = 1.0 / (copies as f32).sqrt();
    let mut loud = [[one; UNISON]; 2];
    if copies > 1 && spread > 0.0 {
        for (k, off) in crate::synth::strewn(copies).into_iter().enumerate() {
            // Every other one is on the far side, so that flat is not left and
            // sharp right.
            let pan = spread * if k % 2 == 1 { -off } else { off };
            loud[0][k] = one * (1.0 - pan).max(0.0).sqrt();
            loud[1][k] = one * (1.0 + pan).max(0.0).sqrt();
        }
    }
    let pan = ops(knob::PAN);
    let pans = each(heard).any(|n| pan[n] != 0.0 || was.pan[n] != 0.0);
    let slots_pan = moved(dest::PAN) || (0..OPS).any(|n| moved(dest::op(dest::OP_PAN, n)));

    let fixed = ops(knob::FIXED);
    let transpose = at(params::TRANSPOSE);
    let tune = std::array::from_fn(|n| {
        let cents = at(params::op(n, knob::DETUNE)) * 0.01;
        let steps = |times: f32| 12.0 * times.log2();
        cents
            + match fixed[n] >= 0.5 {
                true => 69.0 + steps(at(params::op(n, knob::HZ)) / 440.0),
                false => {
                    let [coarse, fine] = [knob::COARSE, knob::FINE];
                    let [coarse, fine] = [coarse, fine].map(|k| at(params::op(n, k)));
                    transpose + steps(params::ratio(coarse, fine))
                }
            }
    });
    let shapes = |first: &dyn Fn(usize) -> Option<u32>| {
        let of = |what: u32| -> [f32; 8] {
            std::array::from_fn(|n| first(n).map_or(0.0, |id| at(id + what)))
        };
        use params::env::*;
        Shapes {
            delay: of(DELAY),
            attack: of(ATTACK),
            decay: of(DECAY),
            middle: of(MIDDLE),
            fall: of(FALL),
            sustain: of(SUSTAIN),
            release: of(RELEASE),
            rises: of(RISES),
            falls: of(FALLS),
        }
    };
    let kind = at(params::FILTER);
    let env = at(params::FILTER_ENV);
    let filter = (kind >= 0.5).then(|| Filter {
        kind: Kind::at(kind - 1.0),
        cutoff: at(params::CUTOFF),
        q: (at(params::RESONANCE) / 0.5).ln() / 36f32.ln(),
        drive: at(params::DRIVE),
        key_track: at(params::KEY_TRACK),
        env,
    });
    let filter_env = filter.is_some() && (env != 0.0 || moved(dest::FILTER_ENV));
    let lfo = std::array::from_fn(|n| {
        let at = |what: u32| at(params::lfo(n) + what);
        Lfo {
            shape: Shape::at(at(params::lfo::SHAPE)),
            rate: match at(params::lfo::SYNC) >= 0.5 {
                true => (tempo / 60.0 / round_beats(at(params::lfo::DIVISION))) as f32,
                false => at(params::lfo::RATE),
            },
            fade: at(params::lfo::FADE),
            together: at(params::lfo::TOGETHER) >= 0.5,
            used: true,
        }
    });
    let depth = at(params::DEPTH);
    let waves = ops(knob::WAVE).map(tables::at);
    let wheel = match routes.uses(source::WHEEL) {
        true => 0.0,
        false => WHEEL_VIBRATO,
    };
    let set = Set {
        rate: fast,
        a4: 440.0 / fast,
        version,
        plan,
        common: Common {
            modes: ops(knob::MODE).map(Mode::at),
            banks: waves.map(|w| (w != tables::SINE).then(|| tables::bank(w))),
            wide: slots_pan || pans || (copies > 1 && spread > 0.0),
        },
        tune,
        follows: fixed.map(|f| if f >= 0.5 { 0.0 } else { 1.0 }),
        level,
        output,
        pan,
        phase: ops(knob::PHASE),
        free: (0..OPS).fold(0, |all, n| {
            all | u8::from(on(params::op(n, knob::FREE))) << n
        }),
        velocity: ops(knob::VELOCITY),
        below: ops(knob::KEY_BELOW),
        above: ops(knob::KEY_ABOVE),
        key_time: ops(knob::KEY_TIME),
        centre: at(params::KEY_CENTRE),
        place: ops(knob::PLACE),
        place_env: ops(knob::PLACE_ENV),
        place_lfo: ops(knob::PLACE_LFO),
        shapes: shapes(&|n| Some(params::op(n, knob::ENVELOPE))),
        others: shapes(&|n| {
            [params::FILTER_ENVELOPE, params::FREE_ENVELOPE]
                .get(n)
                .copied()
        }),
        others_used: filter_env || routes.uses(source::FILTER_ENV) || routes.uses(source::FREE_ENV),
        amounts,
        depth,
        cells: amounts.map(|a| depth * params::index(a)),
        moves_cells: moved(dest::DEPTH) || (0..OPS * OPS).any(|k| moved(dest::CELLS + k)),
        moves_times: moved(dest::TIMES) || (0..OPS).any(|n| moved(dest::op(dest::TIME, n))),
        filter,
        lfo,
        vibrato: [at(params::VIBRATO), wheel],
        routes,
        macros: std::array::from_fn(|n| at(params::macro_at(n))),
        copies,
        apart: apart(copies, at(params::DETUNE)),
        loud,
        glide: at(params::GLIDE),
    };
    (set, again)
}
