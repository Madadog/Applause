//! **What the knobs come to**: from five hundred numbers to a [`Set`], which is
//! what the notes work from.
//!
//! It is done again in the tick after any of them has moved, all of it: that is
//! a few microseconds, and there is then nothing to keep in step. What nobody
//! hears is found out here too: an oscillator that is off, or at nothing and
//! pushing nobody, is not in the plan and costs nothing.

use super::board::{board, dest, source};
use super::copies;
use super::filters::Kind;
use super::kernel::{Common, Osc, FILTER, MAKERS, SUB};
use super::lfo::Wave;
use super::params::{
    self, filter, hiss, knob, moving_of, osc, side, sub, turns, Module, Way, COPIES, FILTERS, LFOS,
    MACROS, OSCS, PUSHED, PUSHERS, SLOTS, X,
};
use super::table::SAW;
use super::voice::{Copies, Filter, Lfo, Runs, Set, Under};
use super::warps::Kind as Warp;
use super::{pluck, tables};
use crate::effects::common::Glide;
use crate::effects::lfo::round_beats;
use crate::fm::plan::{each, Plan, Step};
use crate::parts::env::{self, Shapes};
use crate::parts::routes::Routes;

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
            heard: 0,
            leads: 0,
            under: [false; 2],
            sub: [0.0; 2],
            second: 1.0 / 96_000.0,
            hiss_width: 0.0,
            wide: false,
            behind: false,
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
        amounts: [0.0; PUSHED * PUSHERS],
        moves_cells: false,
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
    }
}

/// The knobs, and what moves them.
struct Look<'k> {
    knobs: &'k [Glide],
    routes: Routes<SLOTS>,
}

impl Look<'_> {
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
        self.routes.each().iter().any(|r| r.to == d)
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
    let k = Look {
        knobs,
        routes: board().read(|id| knobs[id as usize].now()),
    };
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
    let amounts: [f32; PUSHED * PUSHERS] = std::array::from_fn(|c| {
        let (to, from) = (c / PUSHERS, c % PUSHERS);
        k.at(params::cell(to, from)) * pushes(from)
    });
    let mut into = [0u8; 8];
    let (mut leads, mut under_pushes, mut behind) = (0u8, [false; 2], false);
    for (c, a) in amounts.iter().enumerate() {
        let (to, from) = (c / PUSHERS, c % PUSHERS);
        let wanted = to < OSCS || filtered[to - OSCS];
        let now = (*a != 0.0 || k.moved(dest::CELLS + c)) && pushes(from) > 0.0 && wanted;
        if !there(now, was.amounts[c] != 0.0) {
            continue;
        }
        match from {
            o if o < OSCS && to < OSCS => into[to] |= 1 << o,
            o if o < MAKERS => {
                if to >= OSCS {
                    leads |= 1 << o;
                }
                if o >= OSCS {
                    under_pushes[o - OSCS] = true;
                }
            }
            _ => behind = true,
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
    let plan = Plan::new(into, switched, heard | (leads & 0b111));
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
        under_there[n] = heard >> (SUB + n) & 1 == 1 || (under_on[n] > 0.0 && under_pushes[n]);
        // One that is only there to be heard and is not is not there.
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

    let wheel = match k.routes.uses(source::WHEEL) {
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
        moves_cells: (0..PUSHED * PUSHERS).any(|c| k.moved(dest::CELLS + c)),
        amounts,
        moves_times: (0..params::ENVS).any(|n| k.moved(dest::ENV_TIMES + n)),
        shapes: shapes(&k),
        lfo: std::array::from_fn(|n| an_lfo(&k, n, tempo)),
        vibrato: [k.at(params::VIBRATO), wheel],
        vibrato_rate: k.at(params::VIBRATO_RATE),
        drift: k.at(params::DRIFT),
        velocity: k.at(params::VELOCITY),
        macros: std::array::from_fn(|n| k.at(params::macro_at(n))),
        glide: k.at(params::GLIDE),
        routes: k.routes,
    };
    (set, again)
}

fn copies_of(k: &Look<'_>, n: usize) -> Copies {
    let most = match Module::at(k.at(osc(n, knob::MODULE))) {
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
fn ratio(coarse: f32, fine: f32) -> f32 {
    coarse.max(0.5) + fine
}

fn an_osc(k: &Look<'_>, n: usize, own: &Copies, all: usize, second: f32) -> Osc {
    let at = |what: u32| k.at(osc(n, what));
    let module = Module::at(at(knob::MODULE));
    let ratios = copies::ratios(&own.off, &own.semis, own.cents);
    let picks = match module {
        Module::Stack => [
            ratio(at(knob::COARSE_1), at(knob::FINE_1)),
            ratio(at(knob::COARSE_2), at(knob::FINE_2)),
            at(knob::WIRING),
            0.0,
        ],
        Module::Bent => [at(knob::FIRST), at(knob::SECOND), 0.0, 0.0],
        Module::Noise => [at(knob::KIND), second, 0.0, 0.0],
        Module::Pluck => [at(knob::PLUCK), at(knob::PICK), second, 0.0],
        _ => [0.0; 4],
    };
    let warps = match module {
        Module::Table => [Warp::at(at(knob::WARP_A)), Warp::at(at(knob::WARP_B))],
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
        ways: std::array::from_fn(|from| Way::at(k.at(params::way(n, from)))),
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
    Lfo {
        wave: Wave::at(at(turns::WAVE)),
        rate: match at(turns::SYNC) >= 0.5 {
            true => (tempo / 60.0 / round_beats(at(turns::DIVISION))) as f32,
            false => at(turns::RATE),
        },
        runs: match at(turns::RUNS) as u32 {
            0 => Runs::Each,
            1 => Runs::Together,
            _ => Runs::Once,
        },
        phase: at(turns::PHASE),
        smooth: at(turns::SMOOTH),
        delay: at(turns::DELAY),
        fade: at(turns::FADE),
        up: k.on(params::lfo(n) + turns::GOES),
        used: k.routes.uses(source::LFO + n),
    }
}
