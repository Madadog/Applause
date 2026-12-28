//! **The chorus**: each side joined by a copy of itself a few milliseconds
//! late, the two copies swaying against each other. What made one oscillator
//! sound like a string section.

use super::osc::{Ramp, TICK};
use crate::effects::common::ease;
use crate::parts::line::Line;

/// How many samples it is told about at a time.
pub(crate) const STEP: usize = TICK;

/// Seconds behind, in the middle of its sway, and how far it sways.
const BEHIND: f32 = 0.0046;
const SWAY: f32 = 0.0019;
/// Samples a sound takes to come into it, if it is turned up in the middle of one.
const COMING: usize = 64;
/// The two sways there are, in turns a second: the slow one is most of it.
const RATES: [f64; 2] = [0.51, 0.83];

pub(crate) struct Ensemble {
    line: Line<2>,
    /// Samples until nothing of a sound is left in it.
    long: usize,
    turns: [f64; 2],
    delay: [f32; 2],
    much: f32,
    rate: f32,
    /// Nothing in the lines.
    resting: bool,
    /// Samples since it was turned up in the middle of a sound, no more than
    /// [`COMING`].
    come: usize,
    /// Blocks since there was a sound to join.
    quiet: usize,
    /// The song has stopped: once this is quiet it begins again too.
    stopped: bool,
}

impl Ensemble {
    pub(crate) fn new() -> Self {
        Self {
            line: Line::default(),
            long: 0,
            turns: [0.0; 2],
            delay: [BEHIND; 2],
            much: 0.0,
            rate: 48_000.0,
            resting: true,
            come: COMING,
            quiet: 1,
            stopped: false,
        }
    }

    pub(crate) fn prepare(&mut self, rate: f32) {
        self.long = ((BEHIND + SWAY) * rate) as usize + TICK + 12;
        self.line.prepare(self.long);
        self.turns = [0.0; 2];
        (self.rate, self.much, self.resting) = (rate, 0.0, true);
        (self.come, self.quiet, self.stopped) = (COMING, 1, false);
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
        // Since before now, and not from here on.
        let midway = sounding && self.quiet == 0;
        self.quiet = if sounding { 0 } else { self.quiet + 1 };
        let off = much == 0.0 && self.much == 0.0;
        if off || self.quiet * TICK > self.long {
            if !self.resting {
                self.line.clear();
                self.resting = true;
            }
            if std::mem::take(&mut self.stopped) {
                self.turns = [0.0; 2];
                self.delay = self.sway();
            }
            self.much = much;
            return Swayed::default();
        }
        if self.resting {
            // Nothing is in the line yet, and what is in the middle of sounding
            // would begin in it with a step.
            self.come = if midway { 0 } else { COMING };
            self.resting = false;
        }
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
        let mut both = [[0.0f32; 2]; STEP];
        let both = &mut both[..l.len()];
        for (both, (l, r)) in both.iter_mut().zip(l.iter().zip(r.iter())) {
            *both = [*l, *r];
            if self.come < COMING {
                let there = ease(self.come as f32 / COMING as f32);
                *both = both.map(|x| x * there);
                self.come += 1;
            }
        }
        self.line.push(both);
        let since = (0..l.len()).rev();
        for ((n, since), (l, r)) in since.enumerate().zip(l.iter_mut().zip(r)) {
            let k = k + n;
            let much = s.much.at(k);
            // As loud with it as without.
            let dry = 1.0 - 0.3 * much;
            let late = self.line.read_before(since, s.delay.map(|d| d.at(k)));
            *l = (*l + late[0] * much) * dry;
            *r = (*r + late[1] * much) * dry;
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
