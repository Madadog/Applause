//! **How a note gets loud and dies**, and what goes round under it: an
//! envelope of six parts and the depth of an LFO on its way in.
//!
//! Levels are worked out every few samples and joined by straight lines
//! ([`super::voice`]). The attack is a straight line; the falls are curves that
//! are nearly there after a third of their time, as a string or a skin is, and
//! are *there* at the end of it, so a time on a knob is how long it takes.

use super::map::Shape;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Delay,
    Attack,
    Hold,
    Decay,
    Sustain,
    Release,
    Done,
}

#[derive(Clone, Copy, Debug)]
pub struct Env {
    stage: Stage,
    /// How far through the stage, from 0 to 1.
    part: f32,
    /// Where the stage began.
    from: f32,
    level: f32,
}

/// How bent a fall is.
const BEND: f32 = 6.0;

/// A fall from 1 to 0 as `x` goes from 0 to 1.
fn fall(x: f32) -> f32 {
    let end = (-BEND).exp();
    ((-BEND * x).exp() - end) / (1.0 - end)
}

impl Env {
    pub const OVER: Self = Self {
        stage: Stage::Done,
        part: 0.0,
        from: 0.0,
        level: 0.0,
    };

    /// Begun; an envelope with nothing before its top is there at once.
    pub fn start(shape: &Shape) -> Self {
        let mut env = Self {
            stage: Stage::Delay,
            ..Self::OVER
        };
        env.go(shape, 0.0);
        env
    }

    /// At its resting level with the way up behind it: for a note that carries
    /// on from another.
    pub fn risen(level: f32) -> Self {
        Self {
            stage: Stage::Decay,
            part: 0.0,
            from: level,
            level,
        }
    }

    pub fn level(&self) -> f32 {
        self.level
    }

    pub fn is_over(&self) -> bool {
        self.stage == Stage::Done
    }

    pub fn is_released(&self) -> bool {
        matches!(self.stage, Stage::Release | Stage::Done)
    }

    pub fn release(&mut self) {
        if !self.is_released() {
            self.begin(Stage::Release);
        }
    }

    /// Up again from where it is.
    pub fn again(&mut self) {
        self.begin(Stage::Attack);
    }

    fn begin(&mut self, stage: Stage) {
        self.stage = stage;
        self.part = 0.0;
        self.from = self.level;
    }

    /// `seconds` later.
    pub fn go(&mut self, s: &Shape, mut seconds: f32) {
        loop {
            let long = match self.stage {
                Stage::Delay => s.delay,
                Stage::Attack => s.attack,
                Stage::Hold => s.hold,
                Stage::Decay => s.decay,
                Stage::Release => s.release,
                Stage::Sustain => {
                    // The knob may be turned while the key is down.
                    self.level = s.sustain;
                    return;
                }
                Stage::Done => {
                    self.level = 0.0;
                    return;
                }
            };
            let left = (1.0 - self.part) * long;
            if seconds < left {
                self.part += seconds / long;
                self.level = match self.stage {
                    Stage::Delay => 0.0,
                    Stage::Attack => self.from + (1.0 - self.from) * self.part,
                    Stage::Hold => 1.0,
                    Stage::Decay => s.sustain + (self.from - s.sustain) * fall(self.part),
                    _ => self.from * fall(self.part),
                };
                return;
            }
            seconds -= left;
            let (level, next) = match self.stage {
                Stage::Delay => (0.0, Stage::Attack),
                Stage::Attack => (1.0, Stage::Hold),
                Stage::Hold => (1.0, Stage::Decay),
                Stage::Decay => (s.sustain, Stage::Sustain),
                _ => (0.0, Stage::Done),
            };
            self.level = level;
            self.begin(next);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHAPE: Shape = Shape {
        delay: 0.1,
        attack: 0.2,
        hold: 0.1,
        decay: 0.4,
        sustain: 0.5,
        release: 0.3,
    };

    #[test]
    fn it_is_where_its_times_say_however_it_is_stepped() {
        for step in [0.0003, 0.01, 0.07] {
            let mut env = Env::start(&SHAPE);
            let mut t = 0.0;
            let mut to = |env: &mut Env, until: f32| {
                while t + step <= until {
                    env.go(&SHAPE, step);
                    t += step;
                }
                env.go(&SHAPE, until - t);
                t = until;
                env.level()
            };
            assert_eq!(to(&mut env, 0.09), 0.0);
            assert!((to(&mut env, 0.2) - 0.5).abs() < 2e-3);
            assert_eq!(to(&mut env, 0.35), 1.0);
            assert!((to(&mut env, 0.6) - (0.5 + 0.5 * fall(0.5))).abs() < 2e-3);
            assert_eq!(to(&mut env, 0.9), 0.5);
            env.release();
            assert!((to(&mut env, 1.05) - 0.5 * fall(0.5)).abs() < 2e-3);
            assert!(!env.is_over());
            assert_eq!(to(&mut env, 1.21), 0.0);
            assert!(env.is_over());
        }
    }

    #[test]
    fn with_no_attack_it_is_there_at_once() {
        assert_eq!(Env::start(&Shape::default()).level(), 1.0);
        let mut env = Env::start(&SHAPE);
        env.release();
        env.go(&SHAPE, 0.31);
        assert!(env.is_over());
    }
}
