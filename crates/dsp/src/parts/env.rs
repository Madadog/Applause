//! **Eight envelopes at once.** Each waits, rises, falls to one level and then
//! to another, stays there while the key is down, and dies away.
//!
//! ```text
//!            peak
//!            /\
//!           /  \__        middle
//!          /      \___
//!         /           \______________  sustain
//!        /                           \
//!  _____/                             \____
//!  delay  attack decay fall             release
//! ```
//!
//! That is the shape a struck thing has: a fast fall and then a slow one, which
//! one decay cannot do and which every electric piano and bell wants. For a pad
//! the middle is where the swell settles, and for a drum everything is short.
//!
//! Every stretch is as straight or as bent as it is told to be: rising by one
//! number, and all that falls by another. At a curve of 1 a stretch does half of
//! what is left to do eight times over, which is how strings, bars and capacitors
//! do it; at nothing it is a straight line; under nothing it hesitates first.
//!
//! All eight go on together, which is a dozen operations; only one that comes to
//! the end of a stretch is looked at by itself.

use applause_plugin::ParamInfo;

use super::wide::{exp2, Eight};

/// Nine knobs in a row, as every envelope has them: what each is, after the
/// first.
pub mod knob {
    pub const DELAY: u32 = 0;
    pub const ATTACK: u32 = 1;
    pub const DECAY: u32 = 2;
    pub const MIDDLE: u32 = 3;
    pub const FALL: u32 = 4;
    pub const SUSTAIN: u32 = 5;
    pub const RELEASE: u32 = 6;
    pub const RISES: u32 = 7;
    pub const FALLS: u32 = 8;
    pub const COUNT: u32 = 9;
}

/// The knobs of the envelope called `name`, from number `first` on, and where
/// they rest.
pub fn params(first: u32, name: &str, rest: [f32; knob::COUNT as usize]) -> Vec<ParamInfo> {
    let line = |what: u32, called: &str, min, max| {
        let name = format!("{name}: {called}");
        ParamInfo::new(first + what, name, min, max, rest[what as usize])
    };
    vec![
        line(knob::DELAY, "Delay", 0.0, 5.0),
        line(knob::ATTACK, "Attack", 0.0001, 10.0).log(),
        line(knob::DECAY, "Decay", 0.001, 20.0).log(),
        line(knob::MIDDLE, "Middle", 0.0, 1.0),
        line(knob::FALL, "Second decay", 0.001, 30.0).log(),
        line(knob::SUSTAIN, "Sustain", 0.0, 1.0),
        line(knob::RELEASE, "Release", 0.001, 20.0).log(),
        line(knob::RISES, "Attack curve", -1.0, 1.0),
        line(knob::FALLS, "Decay curve", -1.0, 1.0),
    ]
}

/// How eight envelopes go: times in seconds, levels and curves.
#[derive(Clone, Copy, Debug, Default)]
pub struct Shapes {
    pub delay: [f32; 8],
    pub attack: [f32; 8],
    pub decay: [f32; 8],
    pub middle: [f32; 8],
    pub fall: [f32; 8],
    pub sustain: [f32; 8],
    pub release: [f32; 8],
    /// How far what rises is bent, −1 to 1, and what falls.
    pub rises: [f32; 8],
    pub falls: [f32; 8],
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Stage {
    #[default]
    Idle,
    Delay,
    Attack,
    Decay,
    Fall,
    Sustain,
    Release,
}

/// How many halvings a curve of 1 is.
const HALVINGS: f32 = 8.0;
/// A straight line, near enough, and still something to divide by.
const STRAIGHT: f32 = 0.05;

/// The bend of a stretch and what brings its end to 1.
fn bent(curve: f32) -> (f32, f32) {
    let k = HALVINGS * curve.clamp(-1.0, 1.0);
    let k = if k.abs() < STRAIGHT { STRAIGHT } else { k };
    (k, 1.0 / (1.0 - (-k).exp2()))
}

/// How much of a stretch is done when `t` of its time is, both from 0 to 1: for
/// whoever draws one.
pub fn bend(t: f32, curve: f32) -> f32 {
    let (k, times) = bent(curve);
    (1.0 - (-k * t).exp2()) * times
}

/// Eight envelopes, going.
#[derive(Clone, Copy, Debug, Default)]
pub struct Envelopes {
    pub stage: [Stage; 8],
    /// How much of this stretch's time is over.
    pub t: [f32; 8],
    pub level: [f32; 8],
    /// How much of it goes by in a second, at the speed its shape says.
    pace: [f32; 8],
    from: [f32; 8],
    /// How far it goes in this stretch, how it is bent, and what brings the end
    /// of that to 1.
    span: [f32; 8],
    k: [f32; 8],
    times: [f32; 8],
    /// How much quicker each goes than its shape says. May be changed whenever.
    pub speed: [f32; 8],
}

impl Envelopes {
    /// Begin all of them, each from wherever it is.
    pub fn strike(&mut self, s: &Shapes) {
        for n in 0..8 {
            self.enter(n, Stage::Delay, s);
        }
    }

    /// Let go of all of them.
    pub fn release(&mut self, s: &Shapes) {
        for n in 0..8 {
            if !matches!(self.stage[n], Stage::Idle | Stage::Release) {
                self.enter(n, Stage::Release, s);
            }
        }
    }

    /// The shapes are others: go on from here by them.
    pub fn reshape(&mut self, s: &Shapes) {
        for n in 0..8 {
            let t = self.t[n];
            match self.stage[n] {
                Stage::Idle => {}
                Stage::Delay | Stage::Attack | Stage::Release => {
                    let (from, level) = (self.from[n], self.level[n]);
                    self.level[n] = from;
                    self.enter(n, self.stage[n], s);
                    self.level[n] = level;
                }
                stage => {
                    // These begin where the stretch before them ends.
                    self.level[n] = match stage {
                        Stage::Decay => self.from[n],
                        Stage::Fall => s.middle[n],
                        _ => s.sustain[n],
                    };
                    self.enter(n, stage, s);
                }
            }
            self.t[n] = t;
        }
    }

    /// Whether the `n`th is at nothing, and stays there until something is done
    /// to it.
    #[inline]
    pub fn done(&self, n: usize) -> bool {
        self.stage[n] == Stage::Idle
            || (self.stage[n] == Stage::Sustain && self.level[n] == 0.0 && self.from[n] == 0.0)
    }

    /// Put the `n`th at the start of a stretch, going on from its level.
    fn enter(&mut self, n: usize, stage: Stage, s: &Shapes) {
        let level = self.level[n];
        let (long, to, curve) = match stage {
            Stage::Idle => (0.0, 0.0, 0.0),
            Stage::Delay => (s.delay[n], level, 0.0),
            // From part of the way up it takes part of the time.
            Stage::Attack => (s.attack[n] * (1.0 - level).max(0.0), 1.0, s.rises[n]),
            Stage::Decay => (s.decay[n], s.middle[n], s.falls[n]),
            Stage::Fall => (s.fall[n], s.sustain[n], s.falls[n]),
            Stage::Sustain => (0.0, s.sustain[n], 0.0),
            // Likewise from part of the way down, unless it is bent: then most
            // of its time is its tail.
            Stage::Release => {
                let part = level + (1.0 - level) * s.falls[n].abs();
                (s.release[n] * part, 0.0, s.falls[n])
            }
        };
        let rests = matches!(stage, Stage::Idle | Stage::Sustain);
        self.stage[n] = stage;
        self.t[n] = 0.0;
        self.from[n] = if rests { to } else { level };
        self.span[n] = to - self.from[n];
        self.pace[n] = if rests { 0.0 } else { 1.0 / long.max(1e-5) };
        (self.k[n], self.times[n]) = bent(curve);
    }

    /// All of them go on for `seconds`.
    #[inline(always)]
    pub fn after<E: Eight>(&mut self, seconds: f32, s: &Shapes) {
        let mut over = false;
        for n in 0..8 {
            self.t[n] += self.pace[n] * self.speed[n] * seconds;
            over |= self.t[n] >= 1.0;
        }
        if over {
            self.turn_corners(s);
        }
        let (k, t) = (E::of(&self.k), E::of(&self.t));
        let done = (E::all(1.0) - exp2(E::all(0.0) - k * t)) * E::of(&self.times);
        let level = E::of(&self.from) + E::of(&self.span) * done;
        level.within(0.0, 1.0).put(&mut self.level);
    }

    /// Those at the end of a stretch go into the next, or through as many as
    /// there is time for: a short attack is over between two looks.
    #[inline(never)]
    fn turn_corners(&mut self, s: &Shapes) {
        for n in 0..8 {
            while self.t[n] >= 1.0 {
                let left = (self.t[n] - 1.0) / self.pace[n];
                self.level[n] = self.from[n] + self.span[n];
                let next = match self.stage[n] {
                    Stage::Delay => Stage::Attack,
                    Stage::Attack => Stage::Decay,
                    Stage::Decay => Stage::Fall,
                    Stage::Fall => Stage::Sustain,
                    _ => Stage::Idle,
                };
                self.enter(n, next, s);
                self.t[n] = self.pace[n] * left;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::wide::Loops;
    use super::*;

    fn shapes() -> Shapes {
        Shapes {
            delay: [0.0, 0.1, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            attack: [0.1, 0.1, 0.0, 0.001, 0.1, 0.1, 0.1, 0.1],
            decay: [0.1; 8],
            middle: [0.5, 0.5, 0.5, 0.0, 1.0, 0.5, 0.5, 0.5],
            fall: [0.2; 8],
            sustain: [0.2, 0.2, 0.0, 0.0, 0.2, 0.2, 0.2, 0.2],
            release: [0.4; 8],
            rises: [0.0, 0.0, 0.0, 0.0, 0.0, 1.0, -1.0, 0.5],
            falls: [0.0, 0.0, 0.0, 0.0, 0.0, 1.0, -1.0, 0.5],
        }
    }

    fn struck(s: &Shapes) -> Envelopes {
        let mut e = Envelopes {
            speed: [1.0; 8],
            ..Envelopes::default()
        };
        e.strike(s);
        e
    }

    #[test]
    fn a_straight_one_takes_the_times_it_says() {
        let s = shapes();
        let mut e = struck(&s);
        let mut at = |seconds: f32| {
            e.after::<Loops>(seconds, &s);
            e.level
        };
        let near = |a: f32, b: f32| assert!((a - b).abs() < 6e-3, "{a} and not {b}");
        let l = at(0.05);
        near(l[0], 0.5);
        near(l[1], 0.0);
        near(l[2], 0.75);
        near(at(0.05)[0], 1.0);
        let l = at(0.05);
        near(l[0], 0.75);
        near(l[1], 0.5);
        near(at(0.05)[0], 0.5);
        near(at(0.1)[0], 0.35);
        near(at(0.101)[0], 0.2);
        assert_eq!(e.stage[0], Stage::Sustain);
        assert!(e.done(2) && !e.done(0));
        e.release(&s);
        e.after::<Loops>(0.04, &s);
        near(e.level[0], 0.1);
        e.after::<Loops>(0.05, &s);
        assert_eq!((e.level[0], e.stage[0]), (0.0, Stage::Idle));
    }

    #[test]
    fn bent_either_way_there_is_never_a_step() {
        let s = shapes();
        let mut e = struck(&s);
        let mut last = e.level;
        for k in 0..1_010 {
            if k == 600 {
                e.release(&s);
            }
            e.after::<Loops>(0.001, &s);
            for n in [0, 1, 4, 5, 6, 7] {
                let by = (e.level[n] - last[n]).abs();
                assert!(by < 0.07, "{n} at {k}: {by}");
            }
            last = e.level;
        }
        assert_eq!(e.stage, [Stage::Idle; 8]);
        assert!(bend(0.3, 1.0) > 0.7 && bend(0.3, -1.0) < 0.05);
        assert!((bend(0.3, 0.0) - 0.3).abs() < 0.01);
    }

    #[test]
    fn a_shape_can_be_changed_while_it_goes() {
        let mut s = shapes();
        let mut e = struck(&s);
        e.after::<Loops>(0.05, &s);
        s.attack[0] = 1.0;
        e.reshape(&s);
        let before = e.level[0];
        e.after::<Loops>(0.01, &s);
        assert!((e.level[0] - before - 0.01).abs() < 2e-3, "{}", e.level[0]);
        e.after::<Loops>(5.0, &s);
        s.sustain[0] = 0.7;
        e.reshape(&s);
        e.after::<Loops>(0.001, &s);
        assert!((e.level[0] - 0.7).abs() < 1e-6);
    }
}
