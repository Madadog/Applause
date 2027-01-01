//! **What the knobs come to**: from five hundred numbers to a [`Set`], which is
//! what the notes work from.
//!
//! It is done again in the tick after any of them has moved, all of it: that is
//! a few microseconds, and there is then nothing to keep in step. What nobody
//! hears is found out here too: an oscillator that is off, or at nothing and
//! pushing nobody, is not in the plan and costs nothing.

use super::graph;
use super::board::{board, dest, source, DESTS};
use super::copies;
use super::filters::Kind;
use super::kernel::{Common, Osc, FILTER, MAKERS, SUB};
use super::lfo::Wave;
use super::params::{
    self, filter, hiss, knob, moving_of, osc, side, sub, turns, Module, Way, COPIES, FILTERS, LFOS,
    MACROS, MOST_OCTAVES, MOST_TURNS, OSCS, PUSHED, PUSHERS, SLOTS, X,
};
use super::quick::{pusher, to, Far, Plug, Plugged, Push, Wires, LFO, NOBODY};
use super::table::SAW;
use super::voice::{Copies, Filter, Lfo, Runs, Set, Under};
use super::warps::Kind as Warp;
use super::{pluck, tables};
use crate::effects::common::Glide;
use crate::effects::lfo::round_beats;
use crate::fm::plan::{each, Plan, Step};
use crate::parts::env::{self, Shapes};
use crate::parts::pace::{ratio, QUICK};
use crate::parts::routes::{Route, Routes};

/// How far the wheel takes the vibrato, in semitones, while it has nothing else
/// to do.
const WHEEL_VIBRATO: f32 = 0.5;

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
    let filter = Filter {
        kind: Kind::Off,
        paper: None,
        pitch: -5.0,
        resonance: 0.0,
        drive: 0.0,
        character: 0.0,
        mix: 1.0,
        key_track: 0.0,
        spread: 0.0,
        level: 0.0,
    };
    Set {
        rate: 96_000.0,
        a4: 440.0 / 96_000.0,
        version: 0,
        common: Common {
            osc: [Osc::default(); OSCS],
            plan: Plan::new([0; 8], 0, 0),
            wires: Wires::NONE,
            heard: 0,
            leads: 0,
            under: [false; 2],
            sub: [0.0; 2],
            second: 1.0 / 96_000.0,
            hiss_width: 0.0,
            wide: false,
            behind: false,
            follows: 0,
        },
        tables: [tables::FIRST; OSCS],
        makes: [false; OSCS],
        tune: [0.0; OSCS],
        follows: [true; OSCS],
        level: [0.0; OSCS],
        switch: [0.0; OSCS],
        pan: [0.0; OSCS],
        phase: [0.0; OSCS],
        chance: [0.0; OSCS],
        to: [0.0; OSCS],
        past: [0.0; OSCS],
        fan: [0.0; OSCS],
        own: [[0.0; X]; OSCS],
        copies: [Copies::default(); OSCS],
        under: [Under::default(); 2],
        filters: [filter; FILTERS],
        series: 0.0,
        plugged: Plugged::NONE,
        waves: 0,
        moves_times: false,
        shapes: Shapes::default(),
        lfo: [Lfo::default(); LFOS],
        vibrato: [0.0; 2],
        vibrato_rate: 5.5,
        drift: 0.0,
        velocity: 0.0,
        routes: Routes::default(),
        macros: [0.0; MACROS],
        glide: 0.0,
        graph: graph::plan(|_| 0.0),
        fx: [[0.0; 4]; graph::FX],
        levels: [0.0; graph::WIRES],
    }
}

/// The knobs, and what moves them.
struct Look<'k> {
    knobs: &'k [Glide],
    /// What is in each slot.
    slots: [Option<Route>; SLOTS],
    /// Whether anything moves each thing there is.
    moved: [bool; DESTS],
}

impl<'k> Look<'k> {
    fn new(knobs: &'k [Glide]) -> Self {
        let at = |id: u32| knobs[id as usize].now();
        let slots = std::array::from_fn(|n| board().slot(n as u32, at));
        let mut moved = [false; DESTS];
        slots
            .iter()
            .flatten()
            .for_each(|r: &Route| moved[r.to] = true);
        Self {
            knobs,
            slots,
            moved,
        }
    }

    fn at(&self, id: u32) -> f32 {
        self.knobs[id as usize].now()
    }
    fn on(&self, id: u32) -> bool {
        self.at(id) >= 0.5
    }
    fn oscs(&self, what: u32) -> [f32; OSCS] {
        std::array::from_fn(|n| self.at(osc(n, what)))
    }
    fn moved(&self, d: usize) -> bool {
        self.moved[d]
    }
    fn uses(&self, source: usize) -> bool {
        let mut all = self.slots.iter().flatten();
        all.any(|r| r.from == source || r.via == source)
    }
    fn module(&self, n: usize) -> Module {
        Module::at(self.at(osc(n, knob::MODULE)))
    }
    fn warps(&self, n: usize) -> [Warp; 2] {
        [knob::WARP_A, knob::WARP_B].map(|what| Warp::at(self.at(osc(n, what))))
    }
}

/// Where a slot whose source is quick goes.
enum Goes {
    /// To all of these, as many times as far as the slot says.
    To([(u8, Push); OSCS], usize, f32),
    /// It cannot follow every sample, and goes where its source is on average.
    Slowly,
    /// What it moves is not there.
    Nowhere,
}

/// What moves `d` when something that goes at the speed of sound does, `from` being
/// which of those.
fn goes(k: &Look<'_>, d: usize, from: usize, filtered: [bool; FILTERS]) -> Goes {
    let one =
        |place: usize, what: Push, times: f32| Goes::To([(place as u8, what); OSCS], 1, times);
    let some = |all: &mut dyn Iterator<Item = (usize, Push)>, times: f32| {
        let (mut out, mut count) = ([(0, Push::Turns); OSCS], 0);
        for (to, (place, what)) in out.iter_mut().zip(all) {
            *to = (place as u8, what);
            count += 1;
        }
        match count {
            0 => Goes::Nowhere,
            _ => Goes::To(out, count, times),
        }
    };
    match d {
        dest::PITCH => {
            // Of all that follow the key but the one that does it, which would
            // only be pushing itself.
            let mut all = (0..OSCS)
                .filter(|o| *o != from && k.on(osc(*o, knob::FOLLOWS)))
                .map(|o| (o, Push::Pitch));
            return some(&mut all, 1.0 / 12.0);
        }
        dest::VOLUME => return one(to::ALL, Push::Level, 1.0),
        dest::CUTOFFS => {
            let mut all = (0..FILTERS)
                .filter(|f| filtered[*f])
                .map(|f| (to::FILTER + f, Push::Cutoff));
            return some(&mut all, 1.0);
        }
        dest::SUB_LEVEL => return one(to::LEVEL + SUB, Push::Level, 1.0),
        dest::NOISE_LEVEL => return one(to::LEVEL + SUB + 1, Push::Level, 1.0),
        _ => {}
    }
    for o in 0..OSCS {
        let own = dest::own(o, k.module(o));
        match d {
            _ if d == dest::osc(o, dest::OSC_PITCH) => return one(o, Push::Pitch, 1.0 / 12.0),
            _ if d == dest::osc(o, dest::LEVEL) => return one(to::LEVEL + o, Push::Level, 1.0),
            _ if d == dest::osc(o, dest::PHASE) => return one(o, Push::Turns, 1.0),
            _ if d == dest::push(o, dest::TURNS) => return one(o, Push::Turns, 1.0),
            _ if d == dest::push(o, dest::FREQUENCY) => return one(o, Push::Frequency, 1.0),
            _ if d == dest::push(o, dest::RING) => return one(o, Push::Ring, 1.0),
            _ if (own..own + moving_of(k.module(o)).len()).contains(&d) => {
                return match reach(k, o, d - own) {
                    Some(times) => one(o, Push::Own((d - own) as u8), times),
                    None => Goes::Slowly,
                };
            }
            _ if (dest::osc(o, 0)..dest::osc(o + 1, 0)).contains(&d) => {
                // The other knobs all modules have; and those of a module that it
                // is not.
                return if d <= dest::osc(o, dest::FAN) {
                    Goes::Slowly
                } else {
                    Goes::Nowhere
                };
            }
            _ => {}
        }
    }
    if d >= dest::FX {
        return Goes::Slowly;
    }
    if d >= dest::CLOUD {
        return Goes::Nowhere;
    }
    for f in 0..FILTERS {
        let Some(what) = d
            .checked_sub(dest::filter(f, 0))
            .filter(|k| *k <= dest::FILTER_LEVEL)
        else {
            continue;
        };
        if !filtered[f] {
            return Goes::Nowhere;
        }
        let (what, times) = match what {
            dest::CUTOFF => (Push::Cutoff, 1.0),
            dest::RESONANCE => (Push::Resonance, 1.0),
            dest::DRIVE => (Push::Drive, 1.0),
            dest::CHARACTER => (Push::Character, 1.0),
            dest::MIX => (Push::Mix, 1.0),
            _ => (Push::Loud, 6.0),
        };
        return one(to::FILTER + f, what, times);
    }
    Goes::Slowly
}

/// How far a slot takes the `x`th knob of oscillator `n`'s module, as
/// [`super::voice`] has it for a slow one; nothing for one that is only worked
/// out once a tick.
fn reach(k: &Look<'_>, n: usize, x: usize) -> Option<f32> {
    let module = k.module(n);
    match module {
        Module::Table => {
            let warps = k.warps(n);
            match x {
                // A frame that is made for the note is the one it is at.
                0 => (!warps.iter().any(|w| w.spectral())).then_some(1.0),
                x => warps[x - 1].turns().then_some(2.0),
            }
        }
        Module::Analog => Some(if x == 1 { 0.96 } else { 1.0 }),
        // A grain is what it was when it began.
        Module::Cloud => None,
        Module::Harmonics => (moving_of(module)[x] == knob::STRETCH).then_some(2.0),
        _ => Some(1.0),
    }
}

/// What cell `c` pushes, and how far one that is all the way up does.
fn a_cell(k: &Look<'_>, c: usize) -> Option<(usize, Push, bool, f32)> {
    let (at, from) = (c / PUSHERS, c % PUSHERS);
    if at >= OSCS {
        return Some((to::FILTER + at - OSCS, Push::Cutoff, true, MOST_OCTAVES));
    }
    let own = |x: usize, times: f32| Some((at, Push::Own(x as u8), false, times));
    let module = k.module(at);
    match Way::at(k.at(params::way(at, from))) {
        Way::Phase => Some((at, Push::Turns, true, MOST_TURNS)),
        Way::Frequency => Some((at, Push::Frequency, true, MOST_TURNS)),
        Way::Level => Some((at, Push::Times, false, 1.0)),
        Way::Ring => Some((at, Push::Ring, false, 1.0)),
        Way::Shape => match module {
            Module::Harmonics | Module::Cloud => None,
            _ => own(0, 1.0),
        },
        Way::Second => match module {
            // The first warp there is that is of the way round.
            Module::Table => own(k.warps(at).iter().position(|w| w.turns())? + 1, 1.0),
            Module::Analog => own(1, 0.5),
            Module::Harmonics | Module::Cloud => None,
            _ => own(1, 1.0),
        },
    }
}

/// What every slot and every cell comes to.
struct Pushed {
    plugged: Plugged,
    routes: Routes<SLOTS>,
    /// Which of those that push move something slowly.
    follows: u8,
    /// Whether to look again in a tick, because something is on its way out.
    again: bool,
}

/// Sort out what pushes at the speed of sound and what does not. `quick` are the
/// LFOs that go so fast, and `pushes` how much there is of what cells come from.
fn pushed(
    k: &Look<'_>,
    was: &Plugged,
    quick: [bool; LFOS],
    filtered: [bool; FILTERS],
    pushes: impl Fn(usize) -> f32,
) -> Pushed {
    let mut out = Pushed {
        plugged: Plugged::NONE,
        routes: Routes::default(),
        follows: 0,
        again: false,
    };
    for (id, slot) in k.slots.iter().enumerate() {
        let (mut plug, mut far, mut bend) = (Plug::default(), Far::Nothing, 1.0);
        if let Some(route) = slot {
            let who = |s: usize| pusher(s, quick);
            // The quick one is what pushes, and the other how far.
            let (from, and, slow) = match (who(route.from), who(route.via)) {
                (Some(from), and) => (Some(from), and, route.via),
                (None, Some(via)) => (Some(via), None, route.from),
                _ => (None, None, 0),
            };
            let goes = match from {
                Some(from) => goes(k, route.to, from, filtered),
                None => Goes::Slowly,
            };
            match (goes, from) {
                (Goes::To(all, count, times), Some(from)) => {
                    plug = Plug {
                        from: from as u8,
                        and: and.map_or(NOBODY, |by| by as u8),
                        to: all,
                        count: count as u8,
                    };
                    let first = who(route.from).is_some();
                    bend = if first { route.bend } else { 1.0 };
                    far = Far::Slot {
                        reach: route.reach * times,
                        via: if and.is_some() { 0 } else { slow as u8 },
                        bend: if first { 1.0 } else { route.bend },
                    };
                }
                (Goes::Slowly, _) => {
                    for by in [route.from, route.via] {
                        if let Some(by) = who(by).filter(|by| *by < PUSHERS) {
                            out.follows |= 1 << by;
                        }
                    }
                    out.routes.push(*route);
                }
                _ => {}
            }
        }
        out.again |= out.plugged.put(was, id, plug, far, bend);
    }
    for c in 0..PUSHED * PUSHERS {
        let from = c % PUSHERS;
        let at = k.at(params::cell(c / PUSHERS, from)) * pushes(from);
        let there = (at != 0.0 || k.moved(dest::CELLS + c)) && pushes(from) > 0.0;
        let there = there && (c / PUSHERS < OSCS || filtered[c / PUSHERS - OSCS]);
        let (mut plug, mut far) = (Plug::default(), Far::Nothing);
        if let Some((place, what, square, times)) = a_cell(k, c).filter(|_| there) {
            plug = Plug {
                from: from as u8,
                and: NOBODY,
                to: [(place as u8, what); OSCS],
                count: 1,
            };
            far = Far::Cell { at, square, times };
        }
        out.again |= out.plugged.put(was, SLOTS + c, plug, far, 1.0);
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
    let k = Look::new(knobs);
    let fast = rate * times as f32;
    let mut again = false;
    let mut there = |now: bool, before: bool| {
        again |= !now && before;
        now || before
    };

    let filters: [Filter; FILTERS] = std::array::from_fn(|n| a_filter(&k, n, fast));
    let filtered = filters.map(|f| f.kind != Kind::Off);
    // How far each that can push is switched on.
    let switch = k.oscs(knob::ON);
    let under_on = [params::SUB, params::NOISE].map(|first| k.at(first + sub::ON));
    let pushes = |from: usize| match from {
        o if o < OSCS => switch[o],
        o if o < MAKERS => under_on[o - OSCS],
        f => f32::from(u8::from(filtered[f - FILTER])),
    };
    let lfos: [Lfo; LFOS] = std::array::from_fn(|n| an_lfo(&k, n, tempo));
    let Pushed {
        plugged,
        routes,
        follows,
        again: going,
    } = pushed(&k, &was.plugged, lfos.map(|l| l.quick), filtered, pushes);
    let mut into = [0u8; 8];
    // Who is wanted: as a sum for a note, or at all.
    let (mut leads, mut sources, mut waves) = (follows & 0b1_1111, follows, 0u8);
    let mut behind = follows >> FILTER != 0;
    for id in plugged.each() {
        let plug = &plugged.plugs[id];
        for by in [plug.from, plug.and].into_iter().filter(|by| *by != NOBODY) {
            let by = usize::from(by);
            if by >= LFO {
                waves |= 1 << (by - LFO);
                continue;
            }
            sources |= 1 << by;
            behind |= by >= FILTER;
            for (place, _) in &plug.to[..plug.count.into()] {
                match usize::from(*place) {
                    o if o < OSCS && by < OSCS => into[o] |= 1 << by,
                    o if o >= OSCS && by < MAKERS => leads |= 1 << by,
                    _ => {}
                }
            }
        }
    }

    let level = k.oscs(knob::LEVEL);
    let (mut switched, mut heard) = (0u8, 0u8);
    for n in 0..OSCS {
        // One that is switched off stays off, whatever moves its level.
        if there(switch[n] > 0.0, was.switch[n] != 0.0) {
            switched |= 1 << n;
        }
        let now = level[n] != 0.0 || k.moved(dest::osc(n, dest::LEVEL));
        if there(now && switch[n] > 0.0, was.level[n] * was.switch[n] != 0.0) {
            heard |= 1 << n;
        }
    }
    // What pushes runs, whether or not it is switched on to be heard.
    let runs = switched | (sources & 0b111);
    let plan = Plan::new(into, runs, heard | (leads & 0b111));
    let under: [Under; 2] = std::array::from_fn(|n| one_underneath(&k, n, under_on[n]));
    let mut under_there = [false; 2];
    for n in 0..2 {
        let moved = k.moved(if n == 0 {
            dest::SUB_LEVEL
        } else {
            dest::NOISE_LEVEL
        });
        let now = under_on[n] > 0.0 && (under[n].level != 0.0 || moved);
        if there(now, was.under[n].level != 0.0) {
            heard |= 1 << (SUB + n);
        }
        // One that is only there to be heard and is not is not there.
        under_there[n] = (heard | sources) >> (SUB + n) & 1 == 1;
    }

    // Everything in a loop has as many copies as the one with the most.
    let copies: [Copies; OSCS] = std::array::from_fn(|n| copies_of(&k, n));
    let mut all = copies.map(|c| c.own);
    for step in plan.steps() {
        if let Step::Round(members) = step {
            let most = each(*members).map(|o| all[o]).max().unwrap_or(1);
            each(*members).for_each(|o| all[o] = most);
        }
    }
    let own: [[f32; X]; OSCS] = std::array::from_fn(|n| {
        let mut out = [0.0; X];
        let module = Module::at(k.at(osc(n, knob::MODULE)));
        for (x, what) in out.iter_mut().zip(moving_of(module)) {
            *x = k.at(osc(n, *what));
        }
        out
    });
    let oscs: [Osc; OSCS] = std::array::from_fn(|n| {
        let mut o = an_osc(&k, n, &copies[n], all[n], 1.0 / fast);
        // From where it was, if that is as many.
        let before = &was.common.osc[n];
        o.loud[0] = if before.copies == o.copies {
            before.loud[1]
        } else {
            o.loud[1]
        };
        o
    });

    let pan = k.oscs(knob::PAN);
    let pans =
        |n: usize| pan[n] != 0.0 || was.pan[n] != 0.0 || k.moved(dest::osc(n, dest::OSC_PAN));
    let heard_oscs = each(heard & 0b111);
    let wide = k.moved(dest::PAN)
        || heard_oscs
            .clone()
            .any(|n| pans(n) || (copies[n].own > 1 && copies[n].width > 0.0))
        || (0..2).any(|n| {
            heard >> (SUB + n) & 1 == 1 && (under[n].pan != 0.0 || was.under[n].pan != 0.0)
        })
        || (under_there[1] && k.at(params::NOISE + hiss::WIDTH) > 0.0)
        || filters
            .iter()
            .any(|f| f.kind != Kind::Off && f.spread != 0.0);

    let wheel = match k.uses(source::WHEEL) {
        true => 0.0,
        false => WHEEL_VIBRATO,
    };
    let modules = oscs.map(|o| o.module);
    let set = Set {
        rate: fast,
        a4: 440.0 / fast,
        version,
        makes: std::array::from_fn(|n| {
            modules[n] == Module::Table && oscs[n].warps.iter().any(|w| w.spectral())
        }),
        common: Common {
            osc: oscs,
            plan,
            heard,
            leads,
            under: under_there,
            sub: sub_wave(k.at(params::SUB + sub::WAVE)),
            second: 1.0 / fast,
            hiss_width: k.at(params::NOISE + hiss::WIDTH),
            wide,
            behind,
            wires: plugged.wires(),
            follows,
        },
        tables: k.oscs(knob::TABLE).map(tables::at),
        tune: std::array::from_fn(|n| {
            let tune = k.at(params::TRANSPOSE) + 0.01 * k.at(params::TUNE);
            tune + k.at(osc(n, knob::COARSE)) + 0.01 * k.at(osc(n, knob::FINE))
        }),
        follows: k.oscs(knob::FOLLOWS).map(|f| f >= 0.5),
        level,
        switch,
        pan,
        phase: k.oscs(knob::PHASE),
        chance: k.oscs(knob::CHANCE),
        to: k.oscs(knob::TO),
        past: k.oscs(knob::PAST),
        fan: k.oscs(knob::FAN),
        own,
        copies,
        under,
        filters,
        series: k.at(params::SERIES),
        plugged,
        waves,
        moves_times: (0..params::ENVS).any(|n| k.moved(dest::ENV_TIMES + n)),
        shapes: shapes(&k),
        lfo: lfos,
        vibrato: [k.at(params::VIBRATO), wheel],
        vibrato_rate: k.at(params::VIBRATO_RATE),
        drift: k.at(params::DRIFT),
        velocity: k.at(params::VELOCITY),
        macros: std::array::from_fn(|n| k.at(params::macro_at(n))),
        glide: k.at(params::GLIDE),
        routes,
        graph: graph::plan(|id| k.at(id)),
        fx: std::array::from_fn(|n| std::array::from_fn(|i| k.at(graph::SHAPE.fx_knob(n, i)))),
        levels: std::array::from_fn(|n| k.at(graph::SHAPE.wire_level(n))),
    };
    (set, again || going)
}

fn copies_of(k: &Look<'_>, n: usize) -> Copies {
    let most = match k.module(n) {
        Module::Pluck => pluck::COPIES,
        _ => COPIES,
    };
    let own = (k.at(osc(n, knob::COPIES)) as usize).clamp(1, most);
    let (off, semis) = copies::places(k.at(osc(n, knob::APART)), own);
    Copies {
        own,
        off,
        semis,
        cents: k.at(osc(n, knob::DETUNE)),
        width: k.at(osc(n, knob::WIDTH)),
        blend: k.at(osc(n, knob::BLEND)),
    }
}

/// How many times the note a modulator goes: its whole number, or a half for
/// none, and a part of one.
fn times(coarse: f32, fine: f32) -> f32 {
    coarse.max(0.5) + fine
}

fn an_osc(k: &Look<'_>, n: usize, own: &Copies, all: usize, second: f32) -> Osc {
    let at = |what: u32| k.at(osc(n, what));
    let module = Module::at(at(knob::MODULE));
    let ratios = copies::ratios(&own.off, &own.semis, own.cents);
    let picks = match module {
        Module::Stack => [
            times(at(knob::COARSE_1), at(knob::FINE_1)),
            times(at(knob::COARSE_2), at(knob::FINE_2)),
            at(knob::WIRING),
            0.0,
        ],
        Module::Bent => [at(knob::FIRST), at(knob::SECOND), 0.0, 0.0],
        Module::Noise => [at(knob::KIND), second, 0.0, 0.0],
        Module::Pluck => [at(knob::PLUCK), at(knob::PICK), second, 0.0],
        Module::Cloud => [at(knob::NOTES), second, 0.0, 0.0],
        _ => [0.0; 4],
    };
    let warps = match module {
        Module::Table => k.warps(n),
        // The hard sync that an analog one has is the same warp.
        Module::Analog => {
            let synced = at(knob::SYNC) != 0.0 || k.moved(dest::own(n, module) + 2);
            [if synced { Warp::Sync } else { Warp::Off }, Warp::Off]
        }
        _ => [Warp::Off; 2],
    };
    Osc {
        module,
        copies: all,
        off: std::array::from_fn(|c| own.off[c % own.own]),
        apart: std::array::from_fn(|c| ratios[c % own.own]),
        loud: [own.loud(all, own.blend); 2],
        warps,
        stepped: at(knob::STEPS) >= 0.5,
        picks,
    }
}

fn a_filter(k: &Look<'_>, n: usize, fast: f32) -> Filter {
    let at = |what: u32| k.at(filter(n, what));
    let kind = Kind::at(at(side::KIND));
    Filter {
        kind,
        paper: kind.paper(),
        pitch: (at(side::CUTOFF) / fast).log2(),
        resonance: at(side::RESONANCE),
        drive: at(side::DRIVE),
        character: at(side::CHARACTER),
        mix: at(side::MIX),
        key_track: at(side::KEY_TRACK),
        spread: at(side::SPREAD),
        level: at(side::LEVEL) * (1.0 / 6.020_6),
    }
}

fn one_underneath(k: &Look<'_>, n: usize, on: f32) -> Under {
    let first = [params::SUB, params::NOISE][n];
    let at = |what: u32| k.at(first + what);
    let tune = k.at(params::TRANSPOSE) + 0.01 * k.at(params::TUNE);
    Under {
        // What it says is squared, and so the switch's root is what it takes.
        level: at(sub::LEVEL) * on.sqrt(),
        pan: at(sub::PAN),
        to: at(sub::TO),
        past: at(sub::PAST),
        tune: if n == 0 {
            tune + 12.0 * at(sub::OCTAVE)
        } else {
            0.0
        },
        colour: if n == 1 { at(hiss::COLOUR) } else { 0.0 },
    }
}

/// The shape and the width that make each of the waves underneath.
fn sub_wave(wave: f32) -> [f32; 2] {
    match wave as u32 {
        0 => [0.0, 0.5],
        1 => [SAW / 2.0, 0.5],
        2 => [SAW, 0.5],
        3 => [1.0, 0.5],
        _ => [1.0, 0.2],
    }
}

fn shapes(k: &Look<'_>) -> Shapes {
    let of = |what: u32| -> [f32; 8] {
        std::array::from_fn(|n| match n < params::ENVS {
            true => k.at(params::envelope(n) + what),
            false => 0.0,
        })
    };
    use env::knob::*;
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
}

fn an_lfo(k: &Look<'_>, n: usize, tempo: f64) -> Lfo {
    let at = |what: u32| k.at(params::lfo(n) + what);
    let how = at(turns::SYNC) as u32;
    let tuned = how == 2;
    let rate = match how {
        0 => at(turns::RATE),
        1 => (tempo / 60.0 / round_beats(at(turns::DIVISION))) as f32,
        _ => ratio(at(turns::RATIO)),
    };
    // As far as the slots may take it from there.
    let moved: f32 = k
        .slots
        .iter()
        .flatten()
        .filter(|r| r.to == dest::LFO_RATE + n)
        .map(|r| r.reach.abs())
        .sum();
    Lfo {
        wave: Wave::at(at(turns::WAVE)),
        rate,
        tuned,
        quick: tuned || rate * moved.exp2() > QUICK,
        runs: match at(turns::RUNS) as u32 {
            0 => Runs::Each,
            // Notes that are not the same one have nothing to be in step with.
            1 if tuned => Runs::Each,
            1 => Runs::Together,
            _ => Runs::Once,
        },
        phase: at(turns::PHASE),
        smooth: at(turns::SMOOTH),
        delay: at(turns::DELAY),
        fade: at(turns::FADE),
        up: k.on(params::lfo(n) + turns::GOES),
        used: k.uses(source::LFO + n),
    }
}
