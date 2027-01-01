//! **The graph inside a note**: its boxes, for [`crate::parts::graph`], which has
//! the rest. It is run in [`super::patched`].
//!
//! A source goes to the two filters and past them in the shares its own knobs say,
//! for as long as no wire comes from it.

use super::params::{self, knob, osc, sub, OSCS};
pub use crate::parts::graph::{Feed, Kind, Plan, Shape, Sketch, FX, NONE, WIRES};
use crate::parts::graph::{Shares, WHOLE};

/// The first oscillator; the others, the sub and the noise come after it.
pub const OSC: u8 = 1;
pub const SUB: u8 = OSC + OSCS as u8;
pub const NOISE: u8 = SUB + 1;
pub const FILTER_1: u8 = SHAPE_OF.filter(0);
pub const FILTER_2: u8 = SHAPE_OF.filter(1);
pub const AMP: u8 = SHAPE_OF.amp();
pub const OUT: u8 = SHAPE_OF.out();

pub static SHAPE: Shape = SHAPE_OF;
pub(super) const SHAPE_OF: Shape = Shape {
    sources: 5,
    filters: 2,
    amp: true,
    names: &[
        "None",
        "Oscillator 1",
        "Oscillator 2",
        "Oscillator 3",
        "Sub",
        "Noise",
        "Filter 1",
        "Filter 2",
        "Amp",
        "Out",
    ],
    first: params::GRAPH,
    shares: true,
};

pub const fn fx(n: usize) -> u8 {
    SHAPE_OF.fx(n)
}

/// What its knobs come to. Nothing comes late out of a filter here.
pub fn plan(at: impl Fn(u32) -> f32) -> Plan {
    Plan::read(&SHAPE, 0, at)
}

/// The same to draw on.
pub fn sketch(at: impl Fn(u32) -> f32) -> Sketch {
    let mut shares: Shares = WHOLE;
    for of in OSC..=NOISE {
        let (to, past) = match of {
            SUB => (params::SUB + sub::TO, params::SUB + sub::PAST),
            NOISE => (params::NOISE + sub::TO, params::NOISE + sub::PAST),
            _ => {
                let n = usize::from(of - OSC);
                (osc(n, knob::TO), osc(n, knob::PAST))
            }
        };
        let (to, past) = (at(to), at(past));
        shares[of as usize] = [(1.0 - past) * (1.0 - to), (1.0 - past) * to, past];
    }
    let on = at(params::SERIES);
    shares[FILTER_1 as usize] = [1.0 - on, on, 0.0];
    Sketch::read(&SHAPE, shares, at)
}
