//! What can move what here: the lists that [`crate::parts::routes`] is given.
//! A place in either is saved in projects, so what is new goes at the end.

use std::sync::LazyLock;

use super::graph;
use super::params::{self, cell, knob, lfo, macro_at, op, LFOS, MACROS, MORE, OPS, SLOTS};
use crate::parts::routes::{Board, Dest, Measure, Source};

/// Where each source is in the list; 0 is nothing.
pub mod source {
    pub const LFO: usize = 1;
    pub const FILTER_ENV: usize = 4;
    pub const FREE_ENV: usize = 5;
    pub const OP_ENV: usize = 6;
    pub const VELOCITY: usize = 14;
    pub const KEY: usize = 15;
    pub const WHEEL: usize = 16;
    pub const PRESSURE: usize = 17;
    pub const NOTE_BEND: usize = 18;
    pub const CHANCE: usize = 19;
    pub const MACROS: usize = 20;
    /// What makes a sound: a line of samples, which what can follow one does (see
    /// [`super::super::quick`]).
    pub const OP: usize = 24;
    pub const FILTER: usize = 32;
}
pub const SOURCES: usize = source::FILTER + 1;

/// And each thing that can be moved.
pub mod dest {
    pub const PITCH: usize = 0;
    pub const VOLUME: usize = 1;
    pub const PAN: usize = 2;
    pub const DEPTH: usize = 3;
    pub const CUTOFF: usize = 4;
    pub const RESONANCE: usize = 5;
    pub const DRIVE: usize = 6;
    pub const FILTER_ENV: usize = 7;
    pub const DETUNE: usize = 8;
    pub const VIBRATO: usize = 9;
    pub const LFO_RATE: usize = 10;
    pub const TIMES: usize = 13;
    /// Then eight of each of these, one for every operator: see [`op`].
    const OPS: usize = 14;
    pub const OP_PITCH: usize = 0;
    pub const LEVEL: usize = 1;
    pub const OUTPUT: usize = 2;
    pub const OP_PAN: usize = 3;
    pub const PLACE: usize = 4;
    pub const OP_PHASE: usize = 5;
    pub const TIME: usize = 6;
    pub const fn op(what: usize, n: usize) -> usize {
        OPS + 8 * what + n
    }
    /// And the matrix: `8 · to + from`.
    pub const CELLS: usize = op(TIME + 1, 0);
    /// The first knob of each effect in the graph inside a note, and how much of it
    /// there is.
    pub const FX: usize = CELLS + super::OPS * super::OPS;
    pub const FX_MIX: usize = FX + super::graph::FX;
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
    for n in 1..=LFOS {
        source(&format!("LFO {n}"), &format!("LFO {n}"), true);
    }
    source("Filter envelope", "Filter env", false);
    source("Free envelope", "Free env", false);
    for n in 1..=OPS {
        let name = format!("Envelope {n}");
        source(&name, &format!("Env {n}"), false);
    }
    source("Velocity", "Velocity", false);
    source("Key", "Key", true);
    source("Wheel", "Wheel", false);
    source("Pressure", "Pressure", false);
    source("Note bend", "Note bend", true);
    source("Chance", "Chance", true);
    for n in 1..=MACROS {
        source(&format!("Macro {n}"), &format!("Macro {n}"), false);
    }
    for n in 0..OPS {
        let (name, short) = (format!("Operator {}", n + 1), format!("Op {}", n + 1));
        sources.push(Source::new(&name, &short, true).heard_by(op(n, knob::ON)));
    }
    sources.push(Source::new("Filter", "Filter", true).heard_by(params::FILTER));

    use Measure::{Octaves, Semis, Share, Times};
    // The steep one that a sound usually has, for a filter that is off.
    let filter = |d: Dest| d.needing(params::FILTER, 2.0, true);
    let mut dests = vec![
        Dest::new("Pitch", None, Semis, 24.0),
        Dest::new("Volume", Some(params::VOLUME), Share, 1.0).usually(0.1),
        Dest::new("Pan", None, Share, 1.0),
        Dest::new("Modulation depth", Some(params::DEPTH), Share, 1.0),
        filter(Dest::new("Cutoff", Some(params::CUTOFF), Octaves, 8.0)),
        filter(Dest::new("Resonance", Some(params::RESONANCE), Share, 1.0)),
        filter(Dest::new("Drive", Some(params::DRIVE), Share, 1.0)),
        filter(Dest::new(
            "Filter envelope amount",
            Some(params::FILTER_ENV),
            Share,
            1.0,
        )),
        Dest::new("Detune", Some(params::DETUNE), Share, 1.0),
        Dest::new("Vibrato", Some(params::VIBRATO), Share, 1.0),
    ];
    for n in 0..LFOS {
        let (name, knob) = (format!("LFO {} rate", n + 1), lfo(n) + lfo::RATE);
        dests.push(Dest::new(name, Some(knob), Times, 4.0));
    }
    dests.push(Dest::new("All envelope times", None, Times, 4.0));
    // One kind after another, and in each the eight operators.
    let each = [
        ("Pitch", knob::DETUNE, Semis, 24.0),
        ("Level", knob::LEVEL, Share, 1.0),
        ("Output", knob::OUTPUT, Share, 1.0),
        ("Pan", knob::PAN, Share, 1.0),
        ("Position", knob::PLACE, Share, 1.0),
        ("Phase", knob::PHASE, Share, 1.0),
        (
            "Envelope times",
            knob::ENVELOPE + params::env::DECAY,
            Times,
            4.0,
        ),
    ];
    for (name, what, measure, most) in each {
        for n in 0..OPS {
            let name = format!("Operator {}: {name}", n + 1);
            let dest = Dest::new(name, Some(op(n, what)), measure, most);
            let heard = [knob::OUTPUT, knob::PAN].contains(&what);
            let dest = dest.needing(op(n, knob::ON), 1.0, heard);
            dests.push(dest.under(&format!("Operator {}", n + 1)));
        }
    }
    for k in 0..OPS * OPS {
        let (to, from) = (k / OPS, k % OPS);
        let name = match to == from {
            true => format!("{} feedback", to + 1),
            false => format!("{} → {}", from + 1, to + 1),
        };
        let dest = Dest::new(name, Some(cell(to, from)), Share, 1.0);
        let dest = dest.needing(op(from, knob::ON), 1.0, true);
        dests.push(dest.usually(0.2).under("Matrix"));
    }
    dests.extend(graph::SHAPE.dests());
    Board {
        sources,
        dests,
        first: params::ROUTES,
        slots: SLOTS as u32,
        more: Some(MORE),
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
        assert_eq!(source(source::OP_ENV + 7), "Envelope 8");
        assert_eq!(source(source::CHANCE), "Chance");
        assert_eq!(source(source::OP + 7), "Operator 8");
        assert_eq!(source(source::FILTER), "Filter");
        let dest = |n: usize| b.dests[n].name.as_str();
        assert_eq!(dest(dest::TIMES), "All envelope times");
        assert_eq!(dest(dest::op(dest::PLACE, 2)), "Operator 3: Position");
        assert_eq!(dest(dest::CELLS + 8 + 3), "4 → 2");
        for d in &b.dests {
            let known = |id| params::all().iter().any(|p| p.id == id);
            assert!(d.knob.is_none_or(known), "{}", d.name);
        }
    }
}
