//! What can move what here: the lists that [`crate::parts::routes`] is given.
//! A place in either is saved in projects, so what is new goes at the end.
//!
//! Oscillators, filters and quick LFOs are sources like any other, and what they
//! move follows every sample of them; the rest is worked out sixteen samples at
//! a time and gone to in straight lines. See [`super::quick`].

use std::sync::LazyLock;

use super::filters::Kind;
use super::graph;
use super::params::{self, cell, envelope, filter, knob, lfo, macro_at, osc, side, turns, Module};
use super::params::{ENVS, FILTERS, LFOS, MACROS, OSCS, PUSHED, PUSHERS, SLOTS};
use super::rack;
use crate::parts::env;
use crate::parts::routes::{Board, Dest, Measure, Source};

/// Where each source is in the list; 0 is nothing.
pub mod source {
    pub const ENV: usize = 1;
    pub const LFO: usize = 5;
    pub const MACROS: usize = 9;
    pub const VELOCITY: usize = 13;
    pub const KEY: usize = 14;
    /// The key through the curve that is drawn for it.
    pub const KEY_CURVE: usize = 15;
    pub const WHEEL: usize = 16;
    pub const PRESSURE: usize = 17;
    pub const NOTE_BEND: usize = 18;
    pub const CHANCE: usize = 19;
    /// This way for one note and the other for the next.
    pub const TURN: usize = 20;
    /// Always all the way up.
    pub const ONE: usize = 21;
    /// What makes a sound: the three oscillators, and after them the sub, the
    /// noise and the two filters.
    pub const OSC: usize = 22;
    pub const SUB: usize = OSC + super::OSCS;
    pub const NOISE: usize = SUB + 1;
    pub const FILTER: usize = NOISE + 1;
}
pub const SOURCES: usize = source::OSC + PUSHERS;

/// How many of an oscillator's knobs that every module has can be moved.
const SHARED: usize = 8;
/// How many modules there were when the places in the list were given out. Those that
/// came later have theirs at the end of it.
const EARLY: usize = Module::Cloud as usize;
/// And how many knobs those have between them.
const OWN: usize = {
    let (mut n, mut m) = (0, 0);
    while m < EARLY {
        n += params::moving_of(Module::ALL[m]).len();
        m += 1;
    }
    n
};

/// And each thing that can be moved.
pub mod dest {
    use super::*;
    pub const PITCH: usize = 0;
    pub const VOLUME: usize = 1;
    pub const PAN: usize = 2;
    pub const CUTOFFS: usize = 3;
    pub const VIBRATO: usize = 4;
    pub const SERIES: usize = 5;
    pub const LFO_RATE: usize = 6;
    pub const ENV_TIMES: usize = LFO_RATE + LFOS;

    /// What the oscillator underneath has, and the noise.
    pub const SUB_LEVEL: usize = ENV_TIMES + ENVS;
    pub const NOISE_LEVEL: usize = SUB_LEVEL + 1;
    pub const NOISE_COLOUR: usize = SUB_LEVEL + 2;

    const OSC: usize = SUB_LEVEL + 3;
    pub const OSC_PITCH: usize = 0;
    pub const LEVEL: usize = 1;
    pub const OSC_PAN: usize = 2;
    pub const PHASE: usize = 3;
    pub const TO: usize = 4;
    pub const DETUNE: usize = 5;
    pub const BLEND: usize = 6;
    pub const FAN: usize = 7;
    /// Something of oscillator `n`.
    pub const fn osc(n: usize, what: usize) -> usize {
        OSC + (SHARED + OWN) * n + what
    }
    /// The first of what module `m` of oscillator `n` has.
    pub const fn own(n: usize, m: Module) -> usize {
        if m as usize == EARLY {
            return CLOUD + params::moving_of(m).len() * n;
        }
        let (mut at, mut k) = (0, 0);
        while k < m as usize {
            at += params::moving_of(Module::ALL[k]).len();
            k += 1;
        }
        osc(n, SHARED + at)
    }

    const FILTER: usize = osc(OSCS, 0);
    pub const CUTOFF: usize = 0;
    pub const RESONANCE: usize = 1;
    pub const DRIVE: usize = 2;
    pub const CHARACTER: usize = 3;
    pub const MIX: usize = 4;
    pub const FILTER_LEVEL: usize = 5;
    pub const fn filter(n: usize, what: usize) -> usize {
        FILTER + 6 * n + what
    }
    /// How far one of them pushes another, as projects from before there were
    /// slots for that have it: see [`params::cell`].
    pub const CELLS: usize = filter(FILTERS, 0);
    /// And a few knobs of the effects: see [`rack::MOVED`].
    pub const EFFECTS: usize = CELLS + PUSHED * PUSHERS;

    const PUSH: usize = EFFECTS + rack::MOVED.len();
    /// Where in its cycle an oscillator is, finer near nothing than [`PHASE`]
    /// and further at the end.
    pub const TURNS: usize = 0;
    /// Its frequency, through nothing.
    pub const FREQUENCY: usize = 1;
    /// How much of it is multiplied by what moves it.
    pub const RING: usize = 2;
    const KINDS: usize = 3;
    /// One of those three of oscillator `n`.
    pub const fn push(n: usize, what: usize) -> usize {
        PUSH + KINDS * n + what
    }
    /// What the cloud module of each oscillator has.
    pub const CLOUD: usize = PUSH + KINDS * OSCS;
    /// The first knob of each effect in the graph inside a note, and how much of it
    /// there is.
    pub const FX: usize = own(OSCS, Module::Cloud);
    pub const FX_MIX: usize = FX + graph::FX;
    /// Whether `d` is one of those that something is multiplied by.
    pub const fn rings(d: usize) -> bool {
        d >= PUSH && d < CLOUD && (d - PUSH) % KINDS == RING
    }
}
pub const DESTS: usize = dest::FX_MIX + graph::FX;

pub fn board() -> &'static Board {
    static BOARD: LazyLock<Board> = LazyLock::new(made);
    &BOARD
}

fn made() -> Board {
    let mut sources = vec![Source::new("Off", "Off", false)];
    let mut source = |name: &str, short: &str, both: bool| {
        sources.push(Source::new(name, short, both));
    };
    for n in 1..=ENVS {
        source(&format!("Envelope {n}"), &format!("Env {n}"), false);
    }
    for n in 1..=LFOS {
        source(&format!("LFO {n}"), &format!("LFO {n}"), true);
    }
    for n in 1..=MACROS {
        source(&format!("Macro {n}"), &format!("Mac {n}"), false);
    }
    source("Velocity", "Vel", false);
    source("Key", "Key", true);
    source("Key curve", "Curve", false);
    source("Wheel", "Wheel", false);
    source("Pressure", "Press", false);
    source("Note bend", "Bend", true);
    source("Chance", "Chance", true);
    source("Every other note", "Turn", true);
    source("Always", "One", false);
    for n in 0..OSCS {
        let name = |what: &str| format!("{what} {}", n + 1);
        let made = Source::new(&name("Oscillator"), &name("Osc"), true);
        sources.push(made.heard_by(osc(n, knob::ON)));
    }
    for (name, first) in [("Sub", params::SUB), ("Noise", params::NOISE)] {
        sources.push(Source::new(name, name, true).heard_by(first + params::sub::ON));
    }
    for n in 0..FILTERS {
        let name = format!("Filter {}", n + 1);
        sources.push(Source::new(&name, &name, true).heard_by(filter(n, side::KIND)));
    }

    use Measure::{Octaves, Semis, Share, Times, Turns};
    let cutoff = |name: String, knob| Dest::new(name, knob, Octaves, 10.0);
    let mut dests = vec![
        Dest::new("Pitch", None, Semis, 48.0),
        Dest::new("Volume", Some(params::VOLUME), Share, 1.0).usually(0.1),
        Dest::new("Pan", None, Share, 1.0),
        cutoff("Both cutoffs".into(), None),
        Dest::new("Vibrato", Some(params::VIBRATO), Share, 1.0),
        Dest::new("Filter 1 into 2", Some(params::SERIES), Share, 1.0),
    ];
    for n in 0..LFOS {
        let name = format!("LFO {} rate", n + 1);
        dests.push(Dest::new(name, Some(lfo(n) + turns::RATE), Times, 4.0));
    }
    for n in 0..ENVS {
        let name = format!("Envelope {} times", n + 1);
        let knob = envelope(n) + env::knob::DECAY;
        dests.push(Dest::new(name, Some(knob), Times, 4.0));
    }
    for (name, first, what) in [
        ("Sub level", params::SUB, params::sub::LEVEL),
        ("Noise level", params::NOISE, params::hiss::LEVEL),
        ("Noise colour", params::NOISE, params::hiss::COLOUR),
    ] {
        let dest = Dest::new(name, Some(first + what), Share, 1.0).under("Sub and noise");
        dests.push(dest.needing(first + params::sub::ON, 1.0, what == params::sub::LEVEL));
    }
    // Every knob that module `m` of oscillator `n` has.
    let of_module = |n: usize, m: Module| -> Vec<Dest> {
        let (name, infos) = (format!("Oscillator {}", n + 1), params::oscillator(n));
        let one = |what: &u32| {
            let knob = infos.iter().find(|p| p.id == osc(n, *what));
            let knob = knob.expect("a knob of a module");
            let dest = Dest::new(knob.name.clone(), Some(knob.id), Share, 1.0);
            let dest = dest.needing(osc(n, knob::ON), 1.0, false).under(&name);
            dest.only_at(osc(n, knob::MODULE), m as u8 as f32)
        };
        params::moving_of(m).iter().map(one).collect()
    };
    for n in 0..OSCS {
        let name = format!("Oscillator {}", n + 1);
        let all = [
            ("Pitch", knob::FINE, Semis, 48.0),
            ("Level", knob::LEVEL, Share, 1.0),
            ("Pan", knob::PAN, Share, 1.0),
            ("Phase", knob::PHASE, Share, 1.0),
            ("Filter balance", knob::TO, Share, 1.0),
            ("Detune", knob::DETUNE, Share, 1.0),
            ("Blend", knob::BLEND, Share, 1.0),
            ("Position spread", knob::FAN, Share, 1.0),
        ];
        assert_eq!(all.len(), SHARED);
        for (what, knob, measure, most) in all {
            // There is another now that is as fine as a pitch.
            let past = what == "Phase";
            let called = format!("{name}: {what}{}", if past { ", evenly" } else { "" });
            let dest = Dest::new(called, Some(osc(n, knob)), measure, most).under(&name);
            let heard = matches!(what, "Level" | "Pan" | "Filter balance");
            let dest = dest.needing(osc(n, knob::ON), 1.0, heard);
            dests.push(if past { dest.no_longer() } else { dest });
        }
        for m in &Module::ALL[..EARLY] {
            dests.extend(of_module(n, *m));
        }
    }
    for n in 0..FILTERS {
        let name = format!("Filter {}", n + 1);
        let at = |what: u32| Some(filter(n, what));
        // One that is off has no kind: it becomes the plainest there is.
        let on = |dest: Dest| {
            let kind = Kind::Low24 as u8 as f32;
            dest.under(&name).needing(filter(n, side::KIND), kind, true)
        };
        dests.push(on(cutoff(format!("{name}: Cutoff"), at(side::CUTOFF))));
        for (what, knob) in [
            ("Resonance", side::RESONANCE),
            ("Drive", side::DRIVE),
            ("Character", side::CHARACTER),
            ("Mix", side::MIX),
            ("Level", side::LEVEL),
        ] {
            dests.push(on(Dest::new(
                format!("{name}: {what}"),
                at(knob),
                Share,
                1.0,
            )));
        }
    }
    for to in 0..PUSHED {
        for from in 0..PUSHERS {
            let name = params::cell_name(to, from);
            let dest = Dest::new(name, Some(cell(to, from)), Share, 1.0);
            dests.push(dest.usually(0.3).under("Pushes").no_longer());
        }
    }
    for id in rack::MOVED {
        let name = rack::name_of(id);
        let dest = Dest::new(name, Some(id), Share, 1.0).under("Effects");
        dests.push(dest.needing(rack::switch_of(id), 1.0, true));
    }
    for n in 0..OSCS {
        let name = format!("Oscillator {}", n + 1);
        let phase = Some(osc(n, knob::PHASE));
        for (what, knob, measure, most, usual) in [
            ("Phase", phase, Turns, params::MOST_TURNS, 0.18),
            ("Frequency", None, Turns, params::MOST_TURNS, 0.08),
            ("Ring", None, Share, 1.0, 1.0),
        ] {
            let dest = Dest::new(format!("{name}: {what}"), knob, measure, most);
            let dest = dest.needing(osc(n, knob::ON), 1.0, false);
            dests.push(dest.usually(usual).under(&name));
        }
    }
    for n in 0..OSCS {
        dests.extend(of_module(n, Module::Cloud));
    }
    dests.extend(graph::SHAPE.dests());
    Board {
        sources,
        dests,
        first: params::ROUTES,
        slots: SLOTS as u32,
        more: Some(params::MORE),
    }
}

/// The knob of macro `n`, for whoever draws a chip with one on it.
pub fn macro_of(source: usize) -> Option<u32> {
    let n = source.checked_sub(source::MACROS)?;
    (n < MACROS).then(|| macro_at(n))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_is_where_the_numbers_say() {
        let b = board();
        assert_eq!((b.sources.len(), b.dests.len()), (SOURCES, DESTS));
        let source = |n: usize| b.sources[n].name.as_str();
        assert_eq!(source(source::LFO + 3), "LFO 4");
        assert_eq!(source(source::CHANCE), "Chance");
        assert_eq!(source(source::ONE), "Always");
        let dest = |n: usize| b.dests[n].name.as_str();
        assert_eq!(dest(dest::ENV_TIMES), "Envelope 1 times");
        assert_eq!(dest(dest::NOISE_COLOUR), "Noise colour");
        assert_eq!(dest(dest::osc(1, dest::DETUNE)), "Oscillator 2: Detune");
        assert_eq!(dest(dest::own(2, Module::Table)), "Oscillator 3: Position");
        assert_eq!(dest(dest::own(1, Module::Bent)), "Oscillator 2: Bend");
        assert_eq!(
            dest(dest::own(0, Module::Pluck)),
            "Oscillator 1: Brightness"
        );
        assert_eq!(dest(dest::filter(1, dest::MIX)), "Filter 2: Mix");
        assert_eq!(
            dest(dest::own(1, Module::Cloud) + 1),
            "Oscillator 2: Grain spread"
        );
        // As projects have had it since before there were clouds.
        assert_eq!((dest::push(0, 0), dest::CLOUD), (176, 185));
        assert_eq!(source(source::OSC), "Oscillator 1");
        assert_eq!(source(source::NOISE), "Noise");
        assert_eq!(source(source::FILTER + 1), "Filter 2");
        assert_eq!(dest(dest::push(1, dest::RING)), "Oscillator 2: Ring");
        assert_eq!(
            dest(dest::CELLS + PUSHERS + 2),
            "Oscillator 3 → Oscillator 2"
        );
        for d in &b.dests {
            let known = |id| params::all().iter().any(|p| p.id == id);
            assert!(d.knob.is_none_or(known), "{}", d.name);
        }
        println!("{} sources, {} things to move", SOURCES, DESTS);
    }
}
