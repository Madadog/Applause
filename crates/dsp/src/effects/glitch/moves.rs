//! **What moves by itself**: an LFO, a lane of steps drawn by hand, a follower
//! of the sound or of the side-chain, and chance, each of which can be led to
//! any of what a hand would turn, through six slots.
//!
//! The LFO in time with the song, the lane and chance are where they are
//! because of where the song is and for no other reason. The LFO in hertz is
//! counted from the beginning of the song. Only the follower has a memory.

use super::board::Board;
use super::params::{param as p, step_beats};
use super::pattern::STEPS;
use crate::effects::common::{ease, fd};
use crate::effects::lfo::{round_beats, Shape};

/// What does the moving. The numbers are saved in projects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Source {
    Off,
    Lfo,
    Lane,
    Follower,
    /// Somewhere else for every slice.
    Chance,
}

impl Source {
    pub const ALL: [Self; 5] = [
        Self::Off,
        Self::Lfo,
        Self::Lane,
        Self::Follower,
        Self::Chance,
    ];
    pub const NAMES: [&'static str; 5] = ["Off", "LFO", "Lane", "Follower", "Chance"];

    pub fn at(v: f32) -> Self {
        Self::ALL[(v.max(0.0) as usize).min(4)]
    }

    pub fn name(self) -> &'static str {
        Self::NAMES[self as usize]
    }

    /// Whether it goes below nothing as well as above.
    pub fn both_ways(self) -> bool {
        self != Self::Follower
    }
}

/// What is moved. The numbers are saved in projects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Dest {
    Chop,
    Density,
    Amount,
    Repeats,
    Pitch,
    Tone,
    Filter,
    Length,
    Start,
    Pan,
    Mix,
}

pub const DESTS: usize = 11;

impl Dest {
    pub const ALL: [Self; DESTS] = [
        Self::Chop,
        Self::Density,
        Self::Amount,
        Self::Repeats,
        Self::Pitch,
        Self::Tone,
        Self::Filter,
        Self::Length,
        Self::Start,
        Self::Pan,
        Self::Mix,
    ];

    pub fn at(v: f32) -> Self {
        Self::ALL[(v.max(0.0) as usize).min(DESTS - 1)]
    }

    pub const fn name(self) -> &'static str {
        match self {
            Dest::Chop => "Chop",
            Dest::Density => "How many",
            Dest::Amount => "Amount",
            Dest::Repeats => "Repeats",
            Dest::Pitch => "Pitch",
            Dest::Tone => "Tone",
            Dest::Filter => "Filter",
            Dest::Length => "Length",
            Dest::Start => "Start",
            Dest::Pan => "Pan",
            Dest::Mix => "Mix",
        }
    }

    /// How far all of a slot moves it, in its own measure.
    pub const fn reach(self) -> f32 {
        match self {
            Dest::Chop => 7.0,
            Dest::Repeats => 30.0,
            Dest::Pitch => 24.0,
            Dest::Tone => 2.0,
            // Octaves.
            Dest::Filter => 6.0,
            _ => 1.0,
        }
    }
}

/// Well mixed bits of `seed`, a place and what is being asked: the same for the
/// same three for ever.
pub(crate) fn chance(seed: u64, place: i64, what: u64) -> f32 {
    let mut x = seed
        .wrapping_mul(0x9e37_79b9_7f4a_7c15)
        .wrapping_add(place as u64)
        .wrapping_mul(0xd1b5_4a32_d192_ed03)
        .wrapping_add(what.wrapping_mul(0x8cb9_2ba7_2f3d_8dd7));
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    ((x ^ (x >> 31)) >> 40) as f32 / (1u64 << 24) as f32
}

/// An LFO that is where the song says: in time with it, or so many turns a
/// second counted from its beginning.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Turning {
    shape: Shape,
    /// Beats to a turn, or turns a second.
    round: Option<f64>,
    hz: f64,
    /// Turns there have been, if it does not keep time.
    turns: f64,
}

impl Turning {
    pub fn new() -> Self {
        Self {
            shape: Shape::Sine,
            round: Some(4.0),
            hz: 1.0,
            turns: 0.0,
        }
    }

    pub fn set(&mut self, shape: f32, sync: bool, hz: f32, round: f32) {
        self.shape = Shape::at(shape);
        self.round = sync.then(|| round_beats(round));
        self.hz = f64::from(hz);
    }

    /// The song is `seconds` in, wherever it was before.
    pub fn jump(&mut self, seconds: f64) {
        self.turns = seconds * self.hz;
    }

    /// Time goes by.
    pub fn go(&mut self, seconds: f64) {
        self.turns += seconds * self.hz;
        if self.turns > 1e9 {
            self.turns -= 1e9;
        }
    }

    /// Where it is at `beat`, which is `ahead` seconds from now.
    pub fn at(&self, beat: f64, ahead: f64) -> f32 {
        self.shape.after(match self.round {
            Some(beats) => beat / beats,
            None => self.turns + ahead * self.hz,
        })
    }
}

#[derive(Clone, Copy)]
struct Slot {
    from: Source,
    to: Dest,
    by: f32,
}

pub(super) struct Moves {
    slots: [Slot; p::SLOTS as usize],
    used: usize,
    lfo: Turning,
    pub lane: [f32; STEPS],
    lane_steps: i64,
    lane_step: f64,
    glide: f32,
    level: f32,
    rise: f32,
    fall: f32,
    /// What the follower's level is multiplied by to be 1 when it is full.
    scale: f32,
}

impl Moves {
    pub fn new() -> Self {
        Self {
            slots: [Slot {
                from: Source::Off,
                to: Dest::Chop,
                by: 0.0,
            }; p::SLOTS as usize],
            used: 0,
            lfo: Turning::new(),
            lane: [0.0; STEPS],
            lane_steps: 16,
            lane_step: 0.25,
            glide: 0.0,
            level: 0.0,
            rise: 1.0,
            fall: 1.0,
            scale: 1.0,
        }
    }

    /// Take in how everything is set. `every` is how many samples there are
    /// between one [`follow`](Self::follow) and the next.
    pub fn set(&mut self, b: &Board, rate: f32, every: f32) {
        self.used = 0;
        for n in 0..p::SLOTS {
            let slot = Slot {
                from: Source::at(b.get(p::source(n))),
                to: Dest::at(b.get(p::dest(n))),
                by: b.get(p::amount(n)),
            };
            if slot.from != Source::Off && slot.by != 0.0 {
                self.slots[self.used] = Slot {
                    by: slot.by * slot.to.reach(),
                    ..slot
                };
                self.used += 1;
            }
        }
        let (sync, hz) = (b.is(p::LFO_SYNC), b.get(p::LFO_RATE));
        (self.lfo).set(b.get(p::LFO_SHAPE), sync, hz, b.get(p::LFO_ROUND));
        self.lane_steps = b.pick(p::LANE_STEPS).clamp(1, STEPS) as i64;
        self.lane_step = step_beats(b.get(p::LANE_STEP));
        self.glide = b.get(p::LANE_GLIDE);
        let pole = |ms: f32| 1.0 - (-every / (0.001 * ms * rate)).exp();
        self.rise = pole(b.get(p::RISE));
        self.fall = pole(b.get(p::FALL));
        self.scale = 10f32.powf(-b.get(p::FULL) / 20.0);
    }

    /// Whether anything moves this.
    pub fn any(&self, to: Dest) -> bool {
        self.slots[..self.used].iter().any(|s| s.to == to)
    }

    /// The song is `seconds` in, wherever it was before.
    pub fn jump(&mut self, seconds: f64) {
        self.lfo.jump(seconds);
    }

    /// Time goes by.
    pub fn go(&mut self, seconds: f64) {
        self.lfo.go(seconds);
    }

    /// The loudest there was since the last time.
    pub fn follow(&mut self, peak: f32) {
        let pole = if peak > self.level {
            self.rise
        } else {
            self.fall
        };
        self.level = fd(self.level + (peak - self.level) * pole);
    }

    /// As if there had never been a sound.
    pub fn forget(&mut self) {
        self.level = 0.0;
    }

    /// The LFO at `beat`, which is `ahead` seconds from now.
    pub fn lfo(&self, beat: f64, ahead: f64) -> f32 {
        self.lfo.at(beat, ahead)
    }

    /// Which step of the lane `beat` is in, and where the lane is.
    pub fn lane(&self, beat: f64) -> (usize, f32) {
        let at = beat / self.lane_step + 1e-7;
        let whole = at.floor();
        let step = |k: i64| (whole as i64 + k).rem_euclid(self.lane_steps) as usize;
        let (now, next) = (self.lane[step(0)], self.lane[step(1)]);
        let part = (at - whole) as f32;
        let v = match part > 1.0 - self.glide {
            true => now + (next - now) * ease((part - 1.0 + self.glide) / self.glide),
            false => now,
        };
        (step(0), v)
    }

    pub fn follower(&self) -> f32 {
        (self.level * self.scale).min(1.0)
    }

    /// How far `to` is moved at `beat`, `ahead` seconds from now, by everything
    /// together. `chance` is this slice's, from 0 to 1.
    pub fn moved(&self, to: Dest, beat: f64, ahead: f64, chance: impl Fn() -> f32) -> f32 {
        let mut sum = 0.0;
        for s in &self.slots[..self.used] {
            if s.to != to {
                continue;
            }
            sum += s.by
                * match s.from {
                    Source::Off => 0.0,
                    Source::Lfo => self.lfo(beat, ahead),
                    Source::Lane => self.lane(beat).1,
                    Source::Follower => self.follower(),
                    Source::Chance => 2.0 * chance() - 1.0,
                };
        }
        sum
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chance_is_even_and_no_two_questions_have_one_answer() {
        let n = 20_000;
        for what in 0..4 {
            let mut tenths = [0; 10];
            for place in 0..n {
                tenths[(chance(7, place, what) * 10.0) as usize] += 1;
            }
            for (k, count) in tenths.iter().enumerate() {
                assert!((1_800..2_200).contains(count), "{what}: {count} in {k}");
            }
        }
        assert_eq!(chance(1, 48, 2), chance(1, 48, 2));
        assert_ne!(chance(1, 48, 2), chance(2, 48, 2));
        // Neighbours have nothing to do with one another.
        let mean = |f: &dyn Fn(i64) -> f32| (0..n).map(f).sum::<f32>() / n as f32;
        let along = mean(&|k| (chance(1, k, 0) - 0.5) * (chance(1, k + 48, 0) - 0.5));
        assert!(along.abs() < 0.003, "{along}");
    }
}
