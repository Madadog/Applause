//! What can move what here: the lists that [`crate::parts::routes`] is given.
//! A place in either is saved in projects, so what is new goes at the end.
//!
//! All of this is worked out sixteen samples at a time and gone to in straight
//! lines. What moves at the speed of sound is another matter, the cells of the
//! audio-rate matrix ([`super::params::cell`]); how far a cell goes is among
//! the things that can be moved here, so an envelope can open one.

use std::sync::LazyLock;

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
}
pub const SOURCES: usize = source::ONE + 1;

/// How many of an oscillator's knobs that every module has can be moved.
const SHARED: usize = 8;
/// And how many all modules have between them.
const OWN: usize = {
    let (mut n, mut m) = (0, 0);
    while m < Module::ALL.len() {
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
    /// The audio-rate matrix, a row after another.
    pub const CELLS: usize = filter(FILTERS, 0);
    /// And a few knobs of the effects: see [`rack::MOVED`].
    pub const EFFECTS: usize = CELLS + PUSHED * PUSHERS;
}
pub const DESTS: usize = dest::EFFECTS + rack::MOVED.len();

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
        source(&format!("Macro {n}"), &format!("Macro {n}"), false);
    }
    source("Velocity", "Velocity", false);
    source("Key", "Key", true);
    source("Key curve", "Key curve", false);
    source("Wheel", "Wheel", false);
    source("Pressure", "Pressure", false);
    source("Note bend", "Note bend", true);
    source("Chance", "Chance", true);
    source("Every other note", "Turn", true);
    source("Always", "Always", false);

    use Measure::{Octaves, Semis, Share, Times};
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
    for (name, knob) in [
        ("Sub level", params::SUB + params::sub::LEVEL),
        ("Noise level", params::NOISE + params::hiss::LEVEL),
        ("Noise colour", params::NOISE + params::hiss::COLOUR),
    ] {
        dests.push(Dest::new(name, Some(knob), Share, 1.0).under("Sub and noise"));
    }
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
            let dest = Dest::new(
                format!("{name}: {what}"),
                Some(osc(n, knob)),
                measure,
                most,
            );
            dests.push(dest.under(&name));
        }
        let infos = params::oscillator(n);
        for m in Module::ALL {
            let heading = format!("{name}, {}", Module::NAMES[m as usize]);
            for what in params::moving_of(m) {
                let knob = infos.iter().find(|p| p.id == osc(n, *what));
                let knob = knob.expect("a knob of a module");
                let dest = Dest::new(knob.name.clone(), Some(knob.id), Share, 1.0);
                dests.push(dest.under(&heading));
            }
        }
    }
    for n in 0..FILTERS {
        let name = format!("Filter {}", n + 1);
        let at = |what: u32| Some(filter(n, what));
        dests.push(cutoff(format!("{name}: Cutoff"), at(side::CUTOFF)).under(&name));
        for (what, knob) in [
            ("Resonance", side::RESONANCE),
            ("Drive", side::DRIVE),
            ("Character", side::CHARACTER),
            ("Mix", side::MIX),
            ("Level", side::LEVEL),
        ] {
            let dest = Dest::new(format!("{name}: {what}"), at(knob), Share, 1.0);
            dests.push(dest.under(&name));
        }
    }
    for to in 0..PUSHED {
        for from in 0..PUSHERS {
            let name = params::cell_name(to, from);
            let dest = Dest::new(name, Some(cell(to, from)), Share, 1.0);
            dests.push(dest.usually(0.3).under("Audio-rate matrix"));
        }
    }
    for id in rack::MOVED {
        let name = rack::name_of(id);
        dests.push(Dest::new(name, Some(id), Share, 1.0).under("Effects"));
    }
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
        assert_eq!(dest(dest::own(0, Module::Pluck)), "Oscillator 1: Brightness");
        assert_eq!(dest(dest::filter(1, dest::MIX)), "Filter 2: Mix");
        assert_eq!(dest(dest::CELLS + PUSHERS + 2), "Oscillator 3 → Oscillator 2");
        for d in &b.dests {
            let known = |id| params::all().iter().any(|p| p.id == id);
            assert!(d.knob.is_none_or(known), "{}", d.name);
        }
        println!("{} sources, {} things to move", SOURCES, DESTS);
    }
}
