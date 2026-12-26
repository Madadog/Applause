//! **The chorus**: each side joined by a copy of itself a few milliseconds
//! late, the two copies swaying against each other. What made one oscillator
//! sound like a string section.

use super::osc::{Ramp, TICK};
use crate::effects::common::read_cubic;

/// How many samples it is told about at a time.
pub(crate) const STEP: usize = TICK;

/// Seconds behind, in the middle of its sway, and how far it sways.
const BEHIND: f32 = 0.0046;
const SWAY: f32 = 0.0019;
/// The two sways there are, in turns a second: the slow one is most of it.
const RATES: [f64; 2] = [0.51, 0.83];

pub(crate) struct Ensemble {
    lines: [Vec<f32>; 2],
    at: usize,
    turns: [f64; 2],
    delay: [f32; 2],
    much: f32,
    rate: f32,
    /// Nothing in the lines.
    resting: bool,
    /// Blocks since there was a sound to join.
    quiet: usize,
    /// The song has stopped: once this is quiet it begins again too.
    stopped: bool,
}

impl Ensemble {
    pub(crate) fn new() -> Self {
        Self {
            lines: [Vec::new(), Vec::new()],
            at: 0,
            turns: [0.0; 2],
            delay: [BEHIND; 2],
            much: 0.0,
            rate: 48_000.0,
            resting: true,
            quiet: 0,
            stopped: false,
        }
    }

    pub(crate) fn prepare(&mut self, rate: f32) {
        let long = ((BEHIND + SWAY) * rate) as usize + TICK + 8;
        self.lines = [vec![0.0; long], vec![0.0; long]];
        (self.at, self.turns) = (0, [0.0; 2]);
        (self.rate, self.much, self.resting) = (rate, 0.0, true);
        (self.quiet, self.stopped) = (0, false);
        self.delay = self.sway();
    }

    fn sway(&self) -> [f32; 2] {
        let [a, b] = self.turns.map(|t| {
            let t = (t - t.floor()) as f32;
            1.0 - 4.0 * (t - 0.5).abs()
        });
        let by = SWAY * (0.75 * a + 0.25 * b);
        [by, -by].map(|by| (BEHIND + by) * self.rate)
    }

    /// The song has stopped, and played again it is to sound the same again.
    pub(crate) fn stop(&mut self) {
        self.stopped = true;
    }

    /// The next sixteen samples are to have this `much` of it, from 0 to 1.
    /// `sounding` is whether anything is going into it.
    pub(crate) fn tick(&mut self, much: f32, sounding: bool) -> Swayed {
        self.quiet = if sounding { 0 } else { self.quiet + 1 };
        let off = much == 0.0 && self.much == 0.0;
        if off || self.quiet * TICK > self.lines[0].len() {
            if !self.resting {
                self.lines.iter_mut().for_each(|l| l.fill(0.0));
                self.resting = true;
            }
            if std::mem::take(&mut self.stopped) {
                self.turns = [0.0; 2];
                self.delay = self.sway();
            }
            self.much = much;
            return Swayed::default();
        }
        self.resting = false;
        for (t, r) in self.turns.iter_mut().zip(RATES) {
            *t += r * TICK as f64 / f64::from(self.rate);
        }
        let to = self.sway();
        let out = Swayed {
            much: Ramp::new(self.much, much, 0),
            delay: [0, 1].map(|k| Ramp::new(self.delay[k], to[k], 0)),
            on: true,
        };
        (self.delay, self.much) = (to, much);
        out
    }

    /// Samples `k` on of the sixteen `s` is about.
    pub(crate) fn add(&mut self, s: &Swayed, k: usize, l: &mut [f32], r: &mut [f32]) {
        let long = self.lines[0].len();
        for (n, (l, r)) in l.iter_mut().zip(r).enumerate() {
            let k = k + n;
            let much = s.much.at(k);
            // As loud with it as without.
            let dry = 1.0 - 0.3 * much;
            for ((x, line), delay) in [l, r].into_iter().zip(&mut self.lines).zip(s.delay) {
                line[self.at] = *x;
                let late = read_cubic(line, self.at, delay.at(k));
                *x = (*x + late * much) * dry;
            }
            self.at = if self.at + 1 == long { 0 } else { self.at + 1 };
        }
    }
}

/// Where the chorus is over sixteen samples.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Swayed {
    much: Ramp,
    delay: [Ramp; 2],
    pub(crate) on: bool,
}
