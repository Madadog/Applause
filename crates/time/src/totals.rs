//! What a map works out once: the steps of its ramps, the samples before each
//! of them, and the bars before each of its meters.
//!
//! A position is asked for once an event, once a grid line and once a pixel, so
//! the way there must not grow with the changes that lie before it. With the
//! totals to hand, a binary search finds the segment and one multiplication the
//! rest.
//!
//! The samples are added up at each rate by itself, in the order of the
//! segments, and not once in seconds: so a sum is the one a walk from the start
//! comes to, to the bit.

use std::sync::{Arc, OnceLock};

use crate::ramp::Steps;
use crate::{MusicalTime, Run, TempoSegment};

/// How many sample rates a map keeps its sums for. A song is asked for at its
/// own, and at the one it is exported at. Any beyond these are added up anew
/// each time.
const RATES: usize = 3;

/// The samples before each step at one rate.
#[derive(Debug)]
struct AtRate {
    rate: u32,
    before: Vec<f64>,
}

/// The sums of one map, made as they are first asked for and shared by its
/// copies.
#[derive(Clone, Debug, Default)]
pub(crate) struct Totals(Arc<Kept>);

#[derive(Debug, Default)]
struct Kept {
    /// None where there is no ramp, and the segments are the steps.
    steps: OnceLock<Steps>,
    samples: [OnceLock<AtRate>; RATES],
    runs: OnceLock<Vec<Run>>,
}

/// They follow from the segments, which are what is compared.
impl PartialEq for Totals {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Totals {
    /// `segments` with every ramp cut into steps.
    pub fn steps<'a>(&'a self, segments: &'a [TempoSegment]) -> &'a [TempoSegment] {
        match self.cut(segments).all.as_slice() {
            [] => segments,
            steps => steps,
        }
    }

    /// Which of the steps `beat` is in, with `segment` the one of `segments` in
    /// force there.
    pub fn step_at(&self, segments: &[TempoSegment], segment: usize, beat: f64) -> usize {
        self.cut(segments).at(segment, beat)
    }

    fn cut(&self, segments: &[TempoSegment]) -> &Steps {
        self.0.steps.get_or_init(|| Steps::of(segments))
    }

    /// What `ask` makes of the samples before each of `steps` at `rate`.
    pub fn samples<T>(
        &self,
        steps: &[TempoSegment],
        rate: u32,
        ask: impl FnOnce(&[f64]) -> T,
    ) -> T {
        let sums = || AtRate {
            rate,
            before: samples_before(steps, rate),
        };
        let mut kept = self.0.samples.iter().map(|k| k.get_or_init(sums));
        match kept.find(|k| k.rate == rate) {
            Some(k) => ask(&k.before),
            None => ask(&samples_before(steps, rate)),
        }
    }

    /// The stretches of one meter that `segments` make, in order.
    pub fn runs(&self, segments: &[TempoSegment]) -> &[Run] {
        self.0.runs.get_or_init(|| {
            let mut runs = vec![Run::first(&segments[0])];
            for s in &segments[1..] {
                let last = runs[runs.len() - 1];
                if last.meter() != (s.numer, s.denom) {
                    runs.push(last.then(s, MusicalTime::from_beats(s.start_beat)));
                }
            }
            runs
        })
    }
}

fn samples_before(steps: &[TempoSegment], rate: u32) -> Vec<f64> {
    let lengths = steps
        .windows(2)
        .map(|w| (w[1].start_beat - w[0].start_beat) * w[0].samples_per_beat(rate));
    let mut sum = 0.0;
    let after = lengths.map(|len| {
        sum += len;
        sum
    });
    std::iter::once(0.0).chain(after).collect()
}

/// The last of `all` that `before` holds for, or the first where it holds for
/// none. It holds for all up to some one and none after it.
///
/// A song of one tempo is asked the most and has nothing to look for.
pub(crate) fn last_of<T>(all: &[T], before: impl FnMut(&T) -> bool) -> usize {
    match all {
        [_] => 0,
        _ => all.partition_point(before).saturating_sub(1),
    }
}
