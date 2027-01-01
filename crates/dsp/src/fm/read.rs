//! **What the knobs come to**: from four hundred numbers to a [`Set`], which is
//! what the notes work from.
//!
//! It is done again in the tick after any of them has moved, all of it: that is
//! a few microseconds, and there is then nothing to keep in step. What nobody
//! hears is found out here too. An operator that is off, or at the bottom of its
//! column and its row, is not in the [`Plan`] and costs nothing.

use super::graph;
use super::board::{board, dest, source};
use super::kernel::{Common, Mode};
use super::params::{self, knob, LFOS, MACROS, OPS, SLOTS, UNISON};
use super::plan::{self, each, has, Plan};
use super::quick::{self, pusher, to, Far, Plug, Plugged, Push, FILTER, LFO, NOBODY};
use super::voice::{Filter, Lfo, Set};
use crate::effects::common::Glide;
use crate::effects::lfo::{round_beats, Shape};
use crate::parts::env::Shapes;
use crate::parts::pace::{self, QUICK};
use crate::parts::routes::{Route, Routes};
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
        common: Common::NONE,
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
            tuned: None,
            quick: false,
            fade: 0.0,
            together: false,
            used: true,
        }; LFOS],
        vibrato: [0.0; 2],
        routes: Routes::default(),
        plugged: Plugged::NONE,
        waves: 0,
        behind: false,
        means: 0,
        macros: [0.0; MACROS],
        copies: 1,
        apart: [1.0; UNISON],
        loud: [[1.0; UNISON]; 2],
        glide: 0.0,
        graph: graph::plan(|_| 0.0),
        fx: [[0.0; 4]; graph::FX],
        levels: [0.0; graph::WIRES],
    }
}

/// How much higher something is that is `times` as fast.
fn semitones(times: f32) -> f32 {
    12.0 * times.log2()
}

/// What there is to say of the slots before they are taken apart.
struct Look<'a> {
    slots: [Option<Route>; SLOTS],
    /// The LFOs that go at the speed of sound.
    quick: [bool; LFOS],
    /// Who pushes each operator in the matrix; everybody each can be reached from,
    /// by however many steps; which of them follow the key, and which have a table.
    matrix: [u8; OPS],
    above: [u8; OPS],
    follows: &'a [f32; OPS],
    tables: u8,
    filtered: bool,
    place_lfo: &'a [f32; OPS],
}

/// What becomes of a slot whose source goes at the speed of sound.
enum Goes {
    /// It is worked out once a tick, by what the source is on average.
    Slowly,
    /// There is nothing there to be moved.
    Nowhere,
    /// These follow every sample of it, an amount of 1 being so many times what the
    /// slot's is.
    To([(u8, Push); OPS], usize, f32),
}

/// Where a slot to `d` goes that `from` pushes.
fn goes(k: &Look<'_>, d: usize, from: usize) -> Goes {
    let one = |place: usize, what: Push, times: f32| Goes::To([(place as u8, what); OPS], 1, times);
    // All but the one that does it and whoever that is made of: they would be
    // pushing themselves.
    let some = |what: Push, times: f32, which: &dyn Fn(usize) -> bool| {
        let (mut out, mut count) = ([(0, what); OPS], 0);
        for n in (0..OPS).filter(|n| which(*n)) {
            if from < OPS && (from == n || has(k.above[from], n)) {
                continue;
            }
            out[count] = (n as u8, what);
            count += 1;
        }
        match count {
            0 => Goes::Nowhere,
            _ => Goes::To(out, count, times),
        }
    };
    let filter = |what: Push, times: f32| match k.filtered {
        true => one(to::FILTER, what, times),
        false => Goes::Nowhere,
    };
    match d {
        dest::PITCH => return some(Push::Pitch, 1.0 / 12.0, &|n| k.follows[n] > 0.0),
        // As far as the volume's knob would take it: sixty decibels.
        dest::VOLUME => return one(to::VOLUME, Push::Volume, 9.966),
        dest::DEPTH => return some(Push::Depth, 2.0, &|n| k.matrix[n] != 0),
        dest::CUTOFF => return filter(Push::Cutoff, 1.0),
        dest::RESONANCE => return filter(Push::Resonance, 1.0),
        dest::DRIVE => return filter(Push::Drive, 1.0),
        dest::FILTER_ENV => return filter(Push::Cutoff, 16.0),
        d if d >= dest::FX => return Goes::Slowly,
        d if d >= dest::CELLS => {
            let (n, by) = ((d - dest::CELLS) / OPS, (d - dest::CELLS) % OPS);
            return one(n, Push::Cell(by as u8), 2.0);
        }
        _ => {}
    }
    let Some(d) = d.checked_sub(dest::op(0, 0)) else {
        return Goes::Slowly;
    };
    let n = d % OPS;
    match d / OPS {
        dest::OP_PITCH => one(n, Push::Pitch, 1.0 / 12.0),
        dest::LEVEL => one(n, Push::Level, 1.0),
        dest::OUTPUT => one(to::OUTPUT + n, Push::Output, 1.0),
        dest::PLACE if has(k.tables, n) => one(n, Push::Place, 1.0),
        dest::PLACE => Goes::Nowhere,
        dest::OP_PHASE => one(n, Push::Turns, 1.0),
        _ => Goes::Slowly,
    }
}

/// The slots, taken apart.
struct Pushed {
    plugged: Plugged,
    /// Those that are worked out once a tick, and who of those that push is in them.
    routes: Routes<SLOTS>,
    means: u16,
    /// Whether to look again in a tick.
    again: bool,
}

fn pushed(k: &Look<'_>, was: &Plugged) -> Pushed {
    let mut out = Pushed {
        plugged: Plugged::NONE,
        routes: Routes::default(),
        means: 0,
        again: false,
    };
    for (id, slot) in k.slots.iter().enumerate() {
        let (mut plug, mut far, mut bend) = (Plug::NONE, Far::Nothing, 1.0);
        if let Some(route) = slot {
            let who = |s: usize| pusher(s, k.quick);
            // The quick one is what pushes, and the other how far.
            let (from, and, slow) = match (who(route.from), who(route.via)) {
                (Some(from), and) => (Some(from), and, route.via),
                (None, Some(via)) => (Some(via), None, route.from),
                _ => (None, None, 0),
            };
            let goes = from.map_or(Goes::Slowly, |from| goes(k, route.to, from));
            match (goes, from) {
                (Goes::To(to, count, times), Some(from)) => {
                    plug = Plug {
                        from: from as u8,
                        and: and.map_or(NOBODY, |by| by as u8),
                        to,
                        count: count as u8,
                    };
                    let first = who(route.from).is_some();
                    bend = if first { route.bend } else { 1.0 };
                    far = Far::Slot {
                        reach: route.reach * times,
                        via: if and.is_some() { 0 } else { slow as u8 },
                        bend: if first { 1.0 } else { route.bend },
                        by_env: route.to == dest::FILTER_ENV,
                    };
                }
                (Goes::Slowly, _) => {
                    for by in [route.from, route.via] {
                        if let Some(by) = who(by).filter(|by| *by < LFO) {
                            out.means |= 1 << by;
                        }
                    }
                    out.routes.push(*route);
                }
                _ => {}
            }
        }
        out.again |= out.plugged.put(was, id, plug, far, bend);
    }
    // What the first LFO moves without a slot.
    let first = |to, count| Plug {
        from: LFO as u8,
        and: NOBODY,
        to,
        count,
    };
    let mut plug = Plug::NONE;
    if let (true, Goes::To(to, count, _)) = (k.quick[0], goes(k, dest::PITCH, LFO)) {
        plug = first(to, count as u8);
    }
    out.again |= out
        .plugged
        .put(was, quick::VIBRATO, plug, Far::Vibrato, 1.0);
    for n in 0..OPS {
        let (mut plug, mut far) = (Plug::NONE, Far::Nothing);
        if k.quick[0] && k.place_lfo[n] != 0.0 && has(k.tables, n) {
            plug = first([(n as u8, Push::Place); OPS], 1);
            far = Far::Slot {
                reach: k.place_lfo[n],
                via: 0,
                bend: 1.0,
                by_env: false,
            };
        }
        out.again |= out.plugged.put(was, quick::PLACE + n, plug, far, 1.0);
    }
    out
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
    let slots: [Option<Route>; SLOTS] = std::array::from_fn(|n| board().slot(n as u32, at));
    let moved = |d: usize| slots.iter().flatten().any(|r| r.to == d);
    let uses = |s: usize| slots.iter().flatten().any(|r| r.from == s || r.via == s);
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
    let kind = at(params::FILTER);
    let waves = ops(knob::WAVE).map(tables::at);
    let fixed = ops(knob::FIXED);
    let follows = fixed.map(|f| if f >= 0.5 { 0.0 } else { 1.0 });
    let place_lfo = ops(knob::PLACE_LFO);
    let lfo: [Lfo; LFOS] = std::array::from_fn(|n| an_lfo(&at, n, tempo, &slots));
    let look = Look {
        slots,
        quick: lfo.map(|l| l.quick),
        matrix: into,
        above: plan::above(into),
        follows: &follows,
        tables: (0..OPS).fold(0, |all, n| all | u8::from(waves[n] != tables::SINE) << n),
        filtered: kind >= 0.5,
        place_lfo: &place_lfo,
    };
    let pushed = pushed(&look, &was.plugged);
    let plugged = pushed.plugged;
    // Who pushes anything, who pushes something that is not an operator, and who
    // pushes each of those that are.
    let (mut sources, mut leads, mut waves_used) = (pushed.means, pushed.means, 0u8);
    let mut wired = [0u8; OPS];
    for plug in plugged.each().map(|id| &plugged.plugs[id]) {
        for by in plug.ends() {
            if by >= LFO {
                waves_used |= 1 << (by - LFO);
                continue;
            }
            sources |= 1 << by;
            for (to, _) in plug.goes() {
                match wired.get_mut(usize::from(*to)) {
                    Some(to) if by < OPS => *to |= 1 << by,
                    Some(_) => {}
                    None => leads |= 1 << by,
                }
            }
        }
    }
    let pushes = |n: usize| sources >> n & 1 == 1;

    let switch = ops(knob::ON);
    // One that pushes something runs whether it is switched on or not; that says
    // only whether it is heard and goes into the matrix.
    let level: [f32; OPS] = std::array::from_fn(|n| {
        at(params::op(n, knob::LEVEL)) * if pushes(n) { 1.0 } else { switch[n] }
    });
    let sent = std::array::from_fn(|n| {
        if pushes(n) {
            switch[n] * switch[n]
        } else {
            1.0
        }
    });
    let output = ops(knob::OUTPUT);
    let (mut switched, mut heard) = (0u8, 0u8);
    for n in 0..OPS {
        // One that is switched off stays off, whatever moves its level.
        if there(switch[n] > 0.0, was.level[n] * was.common.sent[n] != 0.0) {
            switched |= 1 << n;
        }
        let now = output[n] != 0.0 || moved(dest::op(dest::OUTPUT, n));
        if there(now, was.output[n] != 0.0) {
            heard |= 1 << n;
        }
    }
    let heard = heard & switched;
    let matrix = into.map(|from| from & switched);
    let runs = switched | sources as u8;
    let into = std::array::from_fn(|n| matrix[n] | wired[n]);
    let plan = Plan::new(into, runs, heard | leads as u8);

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

    let transpose = at(params::TRANSPOSE);
    let tune = std::array::from_fn(|n| {
        let cents = at(params::op(n, knob::DETUNE)) * 0.01;
        cents
            + match fixed[n] >= 0.5 {
                true => 69.0 + semitones(at(params::op(n, knob::HZ)) / 440.0),
                false => {
                    let [coarse, fine] = [knob::COARSE, knob::FINE];
                    let [coarse, fine] = [coarse, fine].map(|k| at(params::op(n, k)));
                    transpose + semitones(params::ratio(coarse, fine))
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
    let depth = at(params::DEPTH);
    let wheel = match uses(source::WHEEL) {
        true => 0.0,
        false => WHEEL_VIBRATO,
    };
    let graph = graph::plan(&at);
    let wires = plugged.wires();
    let matrix_moves = |what: Push| matches!(what, Push::Cell(_) | Push::Depth);
    let wires_move = (0..OPS).any(|n| wires.to(n).iter().any(|w| matrix_moves(w.what)));
    let set = Set {
        rate: fast,
        a4: 440.0 / fast,
        version,
        plan,
        common: Common {
            modes: ops(knob::MODE).map(Mode::at),
            banks: waves.map(|w| (w != tables::SINE).then(|| tables::bank(w))),
            wide: slots_pan || pans || (copies > 1 && spread > 0.0),
            matrix,
            heard,
            sent,
            wires,
            led: (0..OPS).fold(0, |all, n| all | u8::from(!wires.to(n).is_empty()) << n),
            raised: (0..OPS).fold(0, |all, n| {
                let raised = wires.to(n).iter().any(|w| w.what == Push::Level);
                all | u8::from(raised) << n
            }),
            louder: (to::OUTPUT..=to::VOLUME).any(|place| !wires.to(place).is_empty()),
            leads: leads as u8,
            apart: graph.used,
            one,
        },
        tune,
        follows,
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
        place_lfo,
        shapes: shapes(&|n| Some(params::op(n, knob::ENVELOPE))),
        others: shapes(&|n| {
            [params::FILTER_ENVELOPE, params::FREE_ENVELOPE]
                .get(n)
                .copied()
        }),
        others_used: filter_env || uses(source::FILTER_ENV) || uses(source::FREE_ENV),
        amounts,
        depth,
        cells: std::array::from_fn(|k| depth * params::index(amounts[k]) * sent[k % OPS]),
        moves_cells: wires_move
            || moved(dest::DEPTH)
            || (0..OPS * OPS).any(|k| moved(dest::CELLS + k)),
        moves_times: moved(dest::TIMES) || (0..OPS).any(|n| moved(dest::op(dest::TIME, n))),
        filter,
        lfo,
        vibrato: [at(params::VIBRATO), wheel],
        routes: pushed.routes,
        plugged,
        waves: waves_used,
        behind: sources >> FILTER & 1 == 1,
        means: pushed.means,
        macros: std::array::from_fn(|n| at(params::macro_at(n))),
        copies,
        apart: apart(copies, at(params::DETUNE)),
        loud,
        glide: at(params::GLIDE),
        graph,
        fx: std::array::from_fn(|n| std::array::from_fn(|k| at(graph::SHAPE.fx_knob(n, k)))),
        levels: std::array::from_fn(|n| at(graph::SHAPE.wire_level(n))),
    };
    (set, again || pushed.again)
}

/// LFO `n`, as its knobs and `at` have it.
fn an_lfo(at: &impl Fn(u32) -> f32, n: usize, tempo: f64, slots: &[Option<Route>; SLOTS]) -> Lfo {
    let at = |what: u32| at(params::lfo(n) + what);
    let how = at(params::lfo::SYNC);
    let tuned = (how == pace::NOTE).then(|| semitones(pace::ratio(at(params::lfo::RATIO))));
    let rate = match how {
        pace::SONG => (tempo / 60.0 / round_beats(at(params::lfo::DIVISION))) as f32,
        _ => at(params::lfo::RATE),
    };
    // As far as the slots may take it from there.
    let slots = slots
        .iter()
        .flatten()
        .filter(|r| r.to == dest::LFO_RATE + n);
    let moved: f32 = slots.map(|r| r.reach.abs()).sum();
    Lfo {
        shape: Shape::at(at(params::lfo::SHAPE)),
        rate,
        tuned,
        quick: tuned.is_some() || rate * moved.exp2() > QUICK,
        fade: at(params::lfo::FADE),
        // Notes that are not the same one have nothing to be in step with.
        together: at(params::lfo::TOGETHER) >= 0.5 && tuned.is_none(),
        used: true,
    }
}
