//! **The graph inside a note of PolySynth**: its boxes, for
//! [`crate::parts::graph`], which has the rest.

use super::{filter, param};
use crate::parts::graph::Shape;
pub use crate::parts::graph::{Feed, Kind, Knob, Plan, Sketch, Wire, FX, NONE, WIRES};

pub const OSC_1: u8 = 1;
pub const OSC_2: u8 = 2;
pub const SUB: u8 = 3;
pub const NOISE: u8 = 4;
pub const RING: u8 = 5;
/// What makes a sound, and takes none.
pub const SOURCES: [u8; 5] = [OSC_1, OSC_2, SUB, NOISE, RING];
pub const FILTER: u8 = SHAPE_OF.filter(0);
pub const AMP: u8 = SHAPE_OF.amp();
pub const OUT: u8 = SHAPE_OF.out();
pub const BOXES: usize = SHAPE_OF.boxes();

pub static SHAPE: Shape = SHAPE_OF;
pub(super) const SHAPE_OF: Shape = Shape {
    sources: 5,
    filters: 1,
    amp: true,
    names: &[
        "None",
        "Oscillator 1",
        "Oscillator 2",
        "Sub",
        "Noise",
        "Ring",
        "Filter",
        "Amp",
        "Out",
    ],
    first: param::FIRST_FX,
    shares: false,
};

pub const fn fx(n: usize) -> u8 {
    SHAPE_OF.fx(n)
}
/// Which effect a box is, if it is one.
pub const fn fx_of(of: u8) -> Option<usize> {
    SHAPE_OF.fx_of(of)
}

/// What its knobs come to.
pub fn plan(at: impl Fn(u32) -> f32) -> Plan {
    Plan::read(&SHAPE, filter::LATE, at)
}

/// The same to draw on.
pub fn sketch(at: impl Fn(u32) -> f32) -> Sketch {
    Sketch::read(&SHAPE, crate::parts::graph::WHOLE, at)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rest() -> Sketch {
        Sketch::empty(&SHAPE)
    }

    fn ways(s: &Sketch) -> Vec<(u8, u8)> {
        let plan = s.plan();
        let mut all: Vec<_> = plan.feeds().iter().map(|f| (f.from, f.to)).collect();
        all.sort_unstable();
        all
    }

    const ALWAYS: [(u8, u8); 7] = [
        (OSC_1, FILTER),
        (OSC_2, FILTER),
        (SUB, FILTER),
        (NOISE, FILTER),
        (RING, FILTER),
        (FILTER, AMP),
        (AMP, OUT),
    ];

    #[test]
    fn with_no_wires_it_is_the_synth_it_always_was() {
        let s = rest();
        assert!(!s.plan().used);
        assert_eq!(ways(&s), ALWAYS);
        assert_eq!(s.plan().order(), [FILTER, AMP, OUT]);
    }

    #[test]
    fn an_effect_put_in_and_taken_out_leaves_nothing_behind() {
        for feed in rest().plan().feeds() {
            let mut s = rest();
            let n = s.insert(*feed, Kind::Fold).expect("there is room");
            let mut want: Vec<_> = ALWAYS.into_iter().collect();
            want.retain(|w| *w != (feed.from, feed.to));
            want.extend([(feed.from, fx(n)), (fx(n), feed.to)]);
            want.sort_unstable();
            assert_eq!(ways(&s), want);
            assert_eq!(s.plan().is_after(fx(n)), feed.from == AMP);
            assert!(!s.plan().feeds().iter().any(|f| f.past));
            s.remove(n);
            assert_eq!(s.changes(), [], "{feed:?}");
        }
        for to in [FILTER, AMP, OUT] {
            let mut s = rest();
            let n = s.insert_before(to, Kind::Drive).unwrap();
            assert_eq!(s.plan().feeding(to).len(), 1);
            s.remove(n);
            assert_eq!(ways(&s), ALWAYS);
            assert_eq!(s.changes(), []);
        }
    }

    #[test]
    fn a_wire_that_closes_a_loop_is_not_laid() {
        let mut s = rest();
        let a = s.insert_before(AMP, Kind::Drive).unwrap();
        assert!(!s.join(fx(a), FILTER));
        assert!(!s.plan().can(AMP, FILTER) || s.plan().usual(FILTER)[0] == AMP);
        // Not even where the knobs say so.
        let wires = [
            Wire { from: fx(0), to: fx(1), level: 1.0 },
            Wire { from: fx(1), to: fx(0), level: 1.0 },
            Wire { from: OSC_1, to: fx(0), level: 1.0 },
        ];
        let plan = Plan::new(&SHAPE, 0, [Kind::Drive; FX], &wires);
        assert!(plan.refused(1) && !plan.refused(0));
        assert_eq!(plan.order().last(), Some(&OUT));
        assert_eq!(plan.usual(fx(1)), [AMP, NONE, NONE]);
    }

    #[test]
    fn what_goes_round_the_amplifier_is_turned_down_with_it() {
        let mut s = rest();
        assert!(s.send(OSC_2, OUT));
        let plan = plan(|id| s.at(id));
        let feed = plan.feeding(OUT).iter().find(|f| f.from == OSC_2).unwrap();
        assert!(feed.past);
        // And waits for what came through the filter.
        assert_eq!(usize::from(feed.late), filter::LATE);
        assert!(s.send(OSC_2, FILTER));
        assert_eq!(s.changes(), []);
    }
}
