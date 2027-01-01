//! **The graph inside a note**: its boxes, for [`crate::parts::graph`], which has
//! the rest. The operators come out of the matrix as they always do, and what is
//! heard of each is a box here.
//!
//! There is no amplifier among the boxes: each operator has gone up and down with its
//! own envelope before it gets here. So an effect rings on after any of them.

use super::params::{self, OPS};
pub use crate::parts::graph::{Feed, Kind, Plan, Shape, Sketch, FX, NONE, WIRES};
use crate::synth::filter::LATE;

/// The first operator; the others come after it.
pub const OP: u8 = 1;
pub const FILTER: u8 = SHAPE_OF.filter(0);
pub const OUT: u8 = SHAPE_OF.out();

pub static SHAPE: Shape = SHAPE_OF;
pub(super) const SHAPE_OF: Shape = Shape {
    sources: OPS as u8,
    filters: 1,
    amp: false,
    names: &[
        "None",
        "Operator 1",
        "Operator 2",
        "Operator 3",
        "Operator 4",
        "Operator 5",
        "Operator 6",
        "Operator 7",
        "Operator 8",
        "Filter",
        "Out",
    ],
    first: params::GRAPH,
    shares: false,
};

pub const fn fx(n: usize) -> u8 {
    SHAPE_OF.fx(n)
}

/// What its knobs come to. One that is off lets everything through at once.
pub fn plan(at: impl Fn(u32) -> f32) -> Plan {
    let late = if at(params::FILTER) >= 0.5 { LATE } else { 0 };
    Plan::read(&SHAPE, late, at)
}

/// The same to draw on.
pub fn sketch(at: impl Fn(u32) -> f32) -> Sketch {
    Sketch::read(&SHAPE, crate::parts::graph::WHOLE, at)
}
