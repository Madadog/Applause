//! **An envelope**: up, down, held, and down again, each stretch as straight or
//! as bent as it is told to be.
//!
//! Straight is how the synth always was. Bent one way a stretch does most of
//! its way at once and the rest slowly, as a string or a drained capacitor
//! does; bent the other it hesitates first. Whoever draws an envelope does it
//! with [`bend`] too, so the picture is the sound.

use super::fast::exp2;

/// The five numbers of an envelope: three times in seconds, a level, and how
/// far it is bent, from −1 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub attack: f32,
    pub decay: f32,
    pub sustain: f32,
    pub release: f32,
    pub curve: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stage {
    #[default]
    Idle,
    Attack,
    Decay,
    Sustain,
    Release,
}

/// How much of a stretch is done when `t` of its time is, both from 0 to 1.
#[inline]
pub fn bend(t: f32, curve: f32) -> f32 {
    // Doublings over the whole of it.
    let k = curve * 8.0;
    match k.abs() < 0.01 {
        true => t,
        false => (1.0 - exp2(-k * t)) / (1.0 - exp2(-k)),
    }
}

/// One envelope, going.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Env {
    pub(super) stage: Stage,
    pub(super) level: f32,
    /// Where this stretch began, and how much of its time is over.
    from: f32,
    pub(super) t: f32,
}

impl Env {
    /// Start, from wherever it is.
    pub(super) fn strike(&mut self) {
        (self.stage, self.from, self.t) = (Stage::Attack, self.level, 0.0);
    }

    /// Let go.
    pub(super) fn release(&mut self) {
        if !matches!(self.stage, Stage::Idle | Stage::Release) {
            (self.stage, self.from, self.t) = (Stage::Release, self.level, 0.0);
        }
    }

    /// As one that has got to `level` in `stage`, for a note that goes on from
    /// the old synth.
    pub(super) fn resume(stage: Stage, level: f32, shape: &Shape) -> Self {
        let mut on = Self {
            stage,
            level,
            from: level,
            t: 0.0,
        };
        if stage == Stage::Decay {
            on.from = 1.0;
            on.t = ((1.0 - level) / (1.0 - shape.sustain).max(1e-3)).clamp(0.0, 1.0);
        }
        on
    }

    /// Go on for `seconds`, and say where that gets to.
    pub(super) fn after(&mut self, seconds: f32, s: &Shape) -> f32 {
        let mut left = seconds;
        // Through as many stretches as there is time for: a short attack is
        // over inside one block.
        loop {
            let (long, to) = match self.stage {
                Stage::Idle => {
                    self.level = 0.0;
                    return 0.0;
                }
                Stage::Sustain => {
                    self.level = s.sustain;
                    return self.level;
                }
                // A straight one that starts part of the way up takes part of
                // the time, as it always did.
                Stage::Attack => (s.attack * (1.0 - self.from).max(0.0), 1.0),
                Stage::Decay => (s.decay, s.sustain),
                // And one that is let go of from half way down, likewise; a
                // bent one takes its time, because most of that is its tail.
                Stage::Release => {
                    let part = self.from + (1.0 - self.from) * s.curve.abs();
                    (s.release * part, 0.0)
                }
            };
            let was = self.t;
            self.t += left / long.max(1e-5);
            if self.t < 1.0 {
                self.level = self.from + (to - self.from) * bend(self.t, s.curve);
                return self.level;
            }
            left -= (1.0 - was) * long;
            let next = match self.stage {
                Stage::Attack => Stage::Decay,
                Stage::Decay => Stage::Sustain,
                _ => Stage::Idle,
            };
            *self = Self {
                stage: next,
                level: to,
                from: to,
                t: 0.0,
            };
            if left <= 0.0 {
                return to;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: Shape = Shape {
        attack: 0.1,
        decay: 0.2,
        sustain: 0.5,
        release: 0.4,
        curve: 0.0,
    };

    #[test]
    fn a_straight_one_takes_the_times_it_says() {
        let mut e = Env::default();
        e.strike();
        let at = |e: &mut Env, s: f32| e.after(s, &S);
        assert!((at(&mut e, 0.05) - 0.5).abs() < 1e-4);
        assert!((at(&mut e, 0.15) - 0.75).abs() < 1e-4);
        assert!((at(&mut e, 0.2) - 0.5).abs() < 1e-4);
        e.release();
        assert!((at(&mut e, 0.1) - 0.25).abs() < 1e-4);
        assert_eq!(at(&mut e, 0.11), 0.0);
        assert_eq!(e.stage, Stage::Idle);
    }

    #[test]
    fn bent_either_way_it_starts_and_ends_where_a_straight_one_does() {
        for curve in [-1.0, -0.4, 0.4, 1.0] {
            assert!(bend(0.0, curve).abs() < 1e-5);
            assert!((bend(1.0, curve) - 1.0).abs() < 1e-5);
            assert_eq!(bend(0.3, curve) > 0.3, curve > 0.0);
            let s = Shape { curve, ..S };
            let mut e = Env::default();
            e.strike();
            let mut last = 0.0f32;
            for k in 0..400 {
                if k == 250 {
                    e.release();
                }
                let now = e.after(0.002, &s);
                assert!((now - last).abs() < 0.13, "{curve}: {last} to {now}");
                last = now;
            }
        }
    }

    #[test]
    fn a_stretch_shorter_than_a_block_is_not_waited_for() {
        let s = Shape {
            attack: 0.001,
            decay: 0.001,
            ..S
        };
        let mut e = Env::default();
        e.strike();
        assert_eq!(e.after(0.004, &s), 0.5);
        assert_eq!(e.stage, Stage::Sustain);
    }
}
