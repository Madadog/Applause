//! What can move what here, as the window's chips and tags have it
//! ([`crate::parts::routes`]): the lists of [`matrix`](super::matrix), whose
//! slots these are, with the knob each of them moves and what that is measured
//! in.

use std::sync::LazyLock;

use super::filter::Kind;
use super::matrix::{Dest as To, Source as From};
use super::params::param as p;
use crate::parts::routes::{Board, Dest, Measure, Source};

/// An octave of loudness, in dB.
const TWICE: f32 = 6.020_6;

/// How many of its own measure there are to one of the matrix's.
fn measured(to: To) -> (Option<u32>, Measure, f32) {
    match to {
        To::Pitch => (Some(p::PITCH), Measure::Own("st"), 1.0),
        To::Fine => (Some(p::TUNE), Measure::Own("ct"), 100.0),
        To::Vibrato => (None, Measure::Own("st"), 1.0),
        To::Start => (Some(p::START), Measure::Share, 1.0),
        To::Cutoff => (Some(p::CUTOFF), Measure::Octaves, 1.0),
        To::Resonance => (Some(p::RESONANCE), Measure::Own("dB"), 1.0),
        To::Volume => (Some(p::VOLUME), Measure::Own("dB"), TWICE),
        // Its knob goes from one side to the other, which is two of them.
        To::Pan => (Some(p::PAN), Measure::Share, 0.5),
        To::Lfo1 => (Some(p::lfo(0, p::LFO_RATE)), Measure::Times, 1.0),
        To::Lfo2 => (Some(p::lfo(1, p::LFO_RATE)), Measure::Times, 1.0),
        To::Speed => (Some(p::SPEED), Measure::Times, 1.0),
    }
}

/// How far a new one goes.
fn usual(to: To) -> f32 {
    match to {
        To::Pitch => 12.0,
        To::Fine => 15.0,
        To::Vibrato => 0.5,
        To::Start | To::Pan => 0.35,
        To::Cutoff => 2.0,
        To::Resonance => 10.0,
        To::Volume => 6.0,
        To::Lfo1 | To::Lfo2 | To::Speed => 1.0,
    }
}

fn made() -> Board {
    let source = |from: From| {
        let (short, both_ways) = match from {
            From::Off => ("Off", false),
            From::Lfo1 => ("LFO 1", true),
            From::Lfo2 => ("LFO 2", true),
            From::Envelope => ("Env 2", false),
            From::Amp => ("Loudness", false),
            From::Velocity => ("Velocity", false),
            From::Key => ("Key", true),
            From::Wheel => ("Wheel", false),
            From::Pressure => ("Pressure", false),
            From::Random => ("Random", true),
            From::Note => ("Note mod", false),
            From::Sound => ("Sound", true),
            From::Filtered => ("Filter", true),
        };
        Source::new(From::NAMES[from as usize], short, both_ways)
    };
    let dest = |to: To| {
        let (knob, measure, each) = measured(to);
        let most = To::REACH[to as usize] * each;
        let dest = Dest::new(To::NAMES[to as usize], knob, measure, most).usually(usual(to));
        match to {
            // One that is off has no kind: it becomes the plainest there is.
            To::Cutoff | To::Resonance => dest.needing(p::FILTER, Kind::Low24 as u8 as f32, true),
            _ => dest,
        }
    };
    Board {
        sources: From::ALL.map(source).into(),
        dests: To::ALL.map(dest).into(),
        first: p::MATRIX,
        slots: p::SLOTS as u32,
        more: None,
    }
}

/// The lists, and which parameters the slots are.
pub fn board() -> &'static Board {
    static BOARD: LazyLock<Board> = LazyLock::new(made);
    &BOARD
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sampler::matrix::Matrix;
    use crate::sampler::params::{rest, spec, Values};

    #[test]
    fn what_moves_the_filter_turns_it_on() {
        let b = board();
        for to in To::ALL {
            let wakes = |kind: Kind| {
                let at = |id: u32| match id {
                    p::FILTER => kind as u8 as f32,
                    id => rest(id),
                };
                b.wakes(to as usize, at, |_| false)
            };
            let filter = matches!(to, To::Cutoff | To::Resonance);
            let on = (p::FILTER, Kind::Low24 as u8 as f32);
            assert_eq!(wakes(Kind::Off), filter.then_some(on), "{to:?}");
            assert_eq!(wakes(Kind::Band), None, "{to:?}");
        }
    }

    #[test]
    fn it_says_what_the_matrix_does() {
        let b = board();
        for n in 0..b.slots {
            for (id, name) in [(b.source(n), "source"), (b.dest(n), "moves")] {
                assert!(spec(id).unwrap().name.starts_with(name));
            }
        }
        for (k, to) in To::ALL.into_iter().enumerate() {
            assert_eq!(k, to as usize);
            for amount in [-1.0, -0.3, 0.05, 0.6] {
                let mut v = Values::default();
                v.set(b.source(0), From::Velocity as u8 as f32);
                v.set(b.dest(0), k as f32);
                v.set(b.amount(0), amount);
                let mut from = [0.0; From::COUNT];
                from[From::Velocity as usize] = 1.0;
                let does = Matrix::new(&v).moves(&from)[k] * measured(to).2;
                let said = b.dests[k].reach(amount);
                assert!((does - said).abs() < 1e-3, "{to:?}: {does} and {said}");
            }
            let knob = b.dests[k].knob;
            assert!(knob.is_none_or(|id| spec(id).is_some()));
        }
        for (k, from) in From::ALL.into_iter().enumerate() {
            assert_eq!(k, from as usize);
        }
    }
}
