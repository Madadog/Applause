//! Shapes to put on an automation lane: a repeating wave, a hand-drawn
//! stroke, a row of steps — each as the few breakpoints that say it.
//!
//! A wobble a bar long at a sixteenth is sixteen sines, and drawn as a
//! thousand points it could not be edited afterwards. Here it is thirty-two:
//! a segment's own shape ([`Interp`], and its bend) does the curving, so what
//! is stamped is as easy to move as what is drawn by hand.

use applause_model::automation::AutomationLane;
use applause_model::curve::{Breakpoint, BreakpointCurve, Interp};
use applause_model::fit::{fit, Joins, Sight};
use applause_time::MusicalTime;

/// A wave that repeats, one cycle to a grid cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum Shape {
    /// There and back, smoothly.
    #[default]
    Sine,
    /// There and back in straight lines.
    Triangle,
    /// A climb, and a drop back at the end of the cycle.
    Saw,
    /// The first half at one value, the second at the other.
    Square,
    /// A quick swell away from the start and a snap back to it: the pump of
    /// a compressor keyed from the kick, without the compressor.
    Duck,
    /// A new value every cycle, held.
    Random,
    /// A new value every cycle, glided to.
    Drift,
}

impl Shape {
    pub const ALL: [Shape; 7] = [
        Shape::Sine,
        Shape::Triangle,
        Shape::Saw,
        Shape::Square,
        Shape::Duck,
        Shape::Random,
        Shape::Drift,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Shape::Sine => "Sine",
            Shape::Triangle => "Triangle",
            Shape::Saw => "Saw",
            Shape::Square => "Square",
            Shape::Duck => "Duck",
            Shape::Random => "Random steps",
            Shape::Drift => "Random drift",
        }
    }

    /// The word a verb or a setting names it by.
    pub fn id(self) -> &'static str {
        match self {
            Shape::Sine => "sine",
            Shape::Triangle => "triangle",
            Shape::Saw => "saw",
            Shape::Square => "square",
            Shape::Duck => "duck",
            Shape::Random => "random",
            Shape::Drift => "drift",
        }
    }

    pub fn named(id: &str) -> Option<Shape> {
        Shape::ALL.into_iter().find(|s| s.id() == id)
    }
}

/// The bend that makes an S-shaped segment trace half a sine to within a
/// hundredth of its height.
pub(crate) const SINE_BEND: f64 = -0.161;
/// How hard the swell of a [`Shape::Duck`] leans toward its start.
const DUCK_BEND: f64 = -0.35;
/// The most cycles one stamp makes. Past it the cycle is lengthened, so a
/// stretch of an hour at a sixty-fourth is still an edit and not a freeze.
const MOST_CYCLES: i64 = 4096;

/// `shape` from `from` to `to`, a cycle every `cycle`, each going from `a`
/// (where it starts) to `b` and back. The last point is at `to`, saying what
/// the wave reads there, so a stretch that ends mid-cycle ends mid-wave.
///
/// `seed` picks the values of the random shapes: the same seed, the same
/// values.
pub fn wave(
    shape: Shape,
    from: MusicalTime,
    to: MusicalTime,
    cycle: MusicalTime,
    a: f64,
    b: f64,
    seed: u64,
) -> Vec<Breakpoint> {
    if to <= from || !a.is_finite() || !b.is_finite() {
        return Vec::new();
    }
    let span = (to - from).0;
    // Long enough to hold a climb and a drop a tick apart, and few enough.
    let cycle = cycle.0.max(4).max(span / MOST_CYCLES + 1);
    let mut rng = Rng::new(seed);
    let pick = |rng: &mut Rng| a + (b - a) * rng.unit();
    let mut c = BreakpointCurve::new(a);
    let mut t = from.0;
    // One cycle past the end, so the cut at `to` has something to cut.
    while t <= to.0 + cycle {
        let at = |part: i64, of: i64| MusicalTime(t + cycle * part / of);
        match shape {
            Shape::Sine => {
                c.put(Breakpoint::new(at(0, 2), a, Interp::Smooth).bent(SINE_BEND));
                c.put(Breakpoint::new(at(1, 2), b, Interp::Smooth).bent(SINE_BEND));
            }
            Shape::Triangle => {
                c.put(Breakpoint::new(at(0, 2), a, Interp::Linear));
                c.put(Breakpoint::new(at(1, 2), b, Interp::Linear));
            }
            Shape::Saw => {
                c.put(Breakpoint::new(at(0, 1), a, Interp::Linear));
                c.put(Breakpoint::new(MusicalTime(t + cycle - 1), b, Interp::Linear));
            }
            Shape::Square => {
                c.put(Breakpoint::new(at(0, 2), a, Interp::Hold));
                c.put(Breakpoint::new(at(1, 2), b, Interp::Hold));
            }
            Shape::Duck => {
                c.put(Breakpoint::new(at(0, 1), a, Interp::Linear).bent(DUCK_BEND));
                c.put(Breakpoint::new(MusicalTime(t + cycle - 1), b, Interp::Linear));
            }
            Shape::Random => {
                let v = pick(&mut rng);
                c.put(Breakpoint::new(at(0, 1), v, Interp::Hold));
            }
            Shape::Drift => {
                let v = pick(&mut rng);
                c.put(Breakpoint::new(at(0, 1), v, Interp::Smooth));
            }
        }
        t += cycle;
    }
    c.pin(to);
    c.between(from, to).to_vec()
}

/// A stroke drawn by hand on `lane`, as the few points that follow it:
/// `samples` are what the pointer passed through, in time order, as
/// `(position, travel)` with travel from 0 at the bottom of the lane to 1 at the
/// top, and `sight` how large it was drawn. See [`applause_model::fit`].
///
/// A switch has no in-between, so on one a stroke is where it goes on and off, and
/// on a choice of sounds it goes from one to another.
pub fn freehand(
    samples: &[(MusicalTime, f64)],
    sight: Sight,
    lane: &AutomationLane,
) -> Vec<Breakpoint> {
    if lane.target.is_switch() {
        let on = |t: f64| f64::from(u8::from(t >= 0.5));
        let states: Vec<_> = samples.iter().map(|(at, t)| (*at, on(*t))).collect();
        return steps(&states);
    }
    if lane.target.is_stepped() {
        let of: Vec<_> = samples.iter().map(|(at, t)| (*at, lane.value(*t).round())).collect();
        return steps(&of);
    }
    fit(samples, sight, Joins::Any, |t| lane.value(t), |v| lane.travel(v))
}

/// A row of steps: each cell of `grid` holds the value the pointer last gave
/// it. `cells` are `(cell start, value)`, in time order; a run of cells at one
/// value is one step.
pub fn steps(cells: &[(MusicalTime, f64)]) -> Vec<Breakpoint> {
    let mut out: Vec<Breakpoint> = Vec::with_capacity(cells.len());
    for &(at, value) in cells {
        if !value.is_finite() || out.last().is_some_and(|p| p.value == value || p.at >= at) {
            continue;
        }
        out.push(Breakpoint::new(at, value, Interp::Hold));
    }
    out
}

/// A small generator of the same numbers every time: a stamped shape is an
/// edit, and an edit that came out differently when redone would not be one.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    /// From 0 up to 1.
    fn unit(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_time::PPQN;

    const BEAT: i64 = PPQN;

    fn curve(points: &[Breakpoint]) -> BreakpointCurve {
        let mut c = BreakpointCurve::new(0.0);
        for p in points {
            c.put(*p);
        }
        c
    }

    fn stamp(shape: Shape, beats: i64) -> BreakpointCurve {
        let (from, to) = (MusicalTime(4 * BEAT), MusicalTime((4 + beats) * BEAT));
        curve(&wave(shape, from, to, MusicalTime(BEAT), -1.0, 1.0, 7))
    }

    #[test]
    fn a_sine_is_two_points_a_cycle_and_reads_as_a_sine() {
        let points = wave(
            Shape::Sine,
            MusicalTime(0),
            MusicalTime(4 * BEAT),
            MusicalTime(BEAT),
            -1.0,
            1.0,
            0,
        );
        assert_eq!(points.len(), 9, "two a cycle and the one that ends it");
        let c = curve(&points);
        let mut worst: f64 = 0.0;
        for k in 0..=400 {
            let at = 4 * BEAT * k / 400;
            let phase = at as f64 / BEAT as f64 * std::f64::consts::TAU;
            worst = worst.max((c.value_at(MusicalTime(at)) - -phase.cos()).abs());
        }
        assert!(worst < 0.02, "off a true sine by {worst} of a height of 2");
    }

    #[test]
    fn each_shape_starts_where_it_is_told_and_goes_where_it_is_told() {
        let at = |c: &BreakpointCurve, quarter: i64| c.value_at(MusicalTime(4 * BEAT + BEAT * quarter / 4));
        let tri = stamp(Shape::Triangle, 2);
        assert_eq!([at(&tri, 0), at(&tri, 1), at(&tri, 2), at(&tri, 3)], [-1.0, 0.0, 1.0, 0.0]);
        let saw = stamp(Shape::Saw, 2);
        assert_eq!(at(&saw, 0), -1.0);
        assert!((at(&saw, 2) - 0.0).abs() < 0.01);
        assert_eq!(at(&saw, 4), -1.0, "and drops back on the beat");
        let square = stamp(Shape::Square, 2);
        assert_eq!([at(&square, 0), at(&square, 1), at(&square, 2), at(&square, 3)], [-1.0, -1.0, 1.0, 1.0]);
        let duck = stamp(Shape::Duck, 2);
        assert_eq!(at(&duck, 0), -1.0);
        assert!(at(&duck, 2) > 0.5, "most of the way back by half way");
        assert_eq!(at(&duck, 4), -1.0);
    }

    #[test]
    fn a_stretch_that_ends_mid_cycle_ends_mid_wave() {
        let points = wave(
            Shape::Triangle,
            MusicalTime(0),
            MusicalTime(BEAT + BEAT / 4),
            MusicalTime(BEAT),
            0.0,
            8.0,
            0,
        );
        let last = points.last().unwrap();
        assert_eq!((last.at.0, last.value), (BEAT + BEAT / 4, 4.0));
        assert!(points.iter().all(|p| p.at.0 <= BEAT + BEAT / 4));
    }

    #[test]
    fn random_shapes_are_the_same_for_the_same_seed_and_stay_in_range() {
        let a = stamp(Shape::Random, 16);
        assert_eq!(a, stamp(Shape::Random, 16));
        assert_eq!(a.points().len(), 17);
        assert!(a.points().iter().all(|p| (-1.0..=1.0).contains(&p.value)));
        let (from, to) = (MusicalTime(4 * BEAT), MusicalTime(20 * BEAT));
        let other = curve(&wave(Shape::Random, from, to, MusicalTime(BEAT), -1.0, 1.0, 8));
        assert_ne!(a, other, "and another seed is another row");
        let values: std::collections::BTreeSet<i64> =
            a.points().iter().map(|p| (p.value * 1e6) as i64).collect();
        assert!(values.len() > 10, "{values:?}");
    }

    #[test]
    fn odd_requests_make_nothing_or_something_small() {
        let w = |from: i64, to: i64, cycle: i64, a: f64| {
            wave(Shape::Saw, MusicalTime(from), MusicalTime(to), MusicalTime(cycle), a, 1.0, 0)
        };
        assert!(w(10, 10, BEAT, 0.0).is_empty());
        assert!(w(10, 5, BEAT, 0.0).is_empty());
        assert!(w(0, BEAT, BEAT, f64::NAN).is_empty());
        // A cycle of nothing, or of less: as short as a cycle can be.
        assert!(w(0, 40, 0, 0.0).len() <= 21);
        assert!(w(0, 40, -5, 0.0).len() <= 21);
        // An hour at a tick: still a number of points one can hold.
        let long = w(0, 1920 * 4 * 60 * 30, 1, 0.0);
        assert!(long.len() <= 2 * (MOST_CYCLES as usize) + 4, "{}", long.len());
        assert!(long.windows(2).all(|p| p[0].at < p[1].at));
    }

    #[test]
    fn a_stroke_is_in_the_lanes_own_units_and_a_switch_is_thrown_by_one() {
        use applause_model::automation::AutomationTarget;
        use applause_model::ids::LaneId;
        let sight = Sight {
            beat: 48.0,
            height: 54.0,
        };
        let samples: Vec<_> = (0..=40)
            .map(|k| (MusicalTime(k * BEAT / 4), k as f64 / 40.0))
            .collect();
        let on = |target| AutomationLane::new(LaneId(1), target, 0.0);
        let got = |target| {
            let points = freehand(&samples, sight, &on(target));
            let read = |p: &Breakpoint| (p.at.0 / BEAT, (p.value * 10.0).round() / 10.0);
            points.iter().map(read).collect::<Vec<_>>()
        };
        assert_eq!(got(AutomationTarget::TrackPan), [(0, -1.0), (10, 1.0)]);
        let cc = AutomationTarget::MidiCc { controller: 1 };
        assert_eq!(got(cc), [(0, 0.0), (10, 127.0)]);
        let thrown = freehand(&samples, sight, &on(AutomationTarget::TrackMute));
        let hold = |at, v| Breakpoint::new(MusicalTime(at), v, Interp::Hold);
        assert_eq!(thrown, [hold(0, 0.0), hold(5 * BEAT, 1.0)]);
    }

    #[test]
    fn steps_are_one_point_a_change() {
        let cells = [
            (MusicalTime(0), 1.0),
            (MusicalTime(480), 1.0),
            (MusicalTime(960), 0.0),
            (MusicalTime(1440), f64::NAN),
            (MusicalTime(1440), 0.5),
        ];
        let got: Vec<(i64, f64, Interp)> = steps(&cells).iter().map(|p| (p.at.0, p.value, p.interp)).collect();
        assert_eq!(
            got,
            [(0, 1.0, Interp::Hold), (960, 0.0, Interp::Hold), (1440, 0.5, Interp::Hold)]
        );
    }
}
