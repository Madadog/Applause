//! **The envelope**, in the three shapes the chips had.
//!
//! Each is one curve from full to nothing ([`Curve::at`]), and each stage is a
//! walk along it: the decay stops at the sustain level, and the release goes on
//! from wherever the note was. So a decay is as steep whatever the sustain is,
//! which is how a counter in a chip works and not how most synthesisers do:
//! the time on the knob is the time from full to nothing.

/// The way down.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Curve {
    /// A counter counting down: the 2A03, the Game Boy.
    #[default]
    Line,
    /// Sixty decibels, evenly: what a logarithmic volume register makes of a
    /// line.
    Falling,
    /// The SID's 8-bit counter, which slows by steps at 93, 54, 26, 14 and 6.
    Sid,
}

/// The SID's way down: the level it has got to, and how many of its counts that
/// took. 756 of them are the whole way.
const SID: [(f32, f32); 7] = [
    (255.0, 0.0),
    (93.0, 162.0),
    (54.0, 240.0),
    (26.0, 352.0),
    (14.0, 448.0),
    (6.0, 576.0),
    (0.0, 756.0),
];
const SID_WHOLE: f32 = 756.0;
/// How far down the falling curve goes: 60 dB.
const FALL: f32 = 6.907_755;

impl Curve {
    /// The level `x` of the way down, 1 to 0.
    pub fn at(self, x: f32) -> f32 {
        if x >= 1.0 {
            return 0.0;
        }
        match self {
            Curve::Line => 1.0 - x,
            Curve::Falling => (-FALL * x).exp(),
            Curve::Sid => {
                let count = x * SID_WHOLE;
                let n = SID.windows(2).position(|w| count < w[1].1).unwrap_or(5);
                let (a, b) = (SID[n], SID[n + 1]);
                (a.0 + (b.0 - a.0) * (count - a.1) / (b.1 - a.1)) / 255.0
            }
        }
    }

    /// How far down `level` is.
    pub fn find(self, level: f32) -> f32 {
        if level <= 0.0 {
            return 1.0;
        }
        match self {
            Curve::Line => 1.0 - level.min(1.0),
            Curve::Falling => (-level.min(1.0).ln() / FALL).min(1.0),
            Curve::Sid => {
                let held = level.min(1.0) * 255.0;
                let n = SID.windows(2).position(|w| held >= w[1].0).unwrap_or(5);
                let (a, b) = (SID[n], SID[n + 1]);
                (a.1 + (b.1 - a.1) * (held - a.0) / (b.0 - a.0)) / SID_WHOLE
            }
        }
    }
}

/// The knobs, in seconds but for the sustain.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Times {
    pub attack: f32,
    pub decay: f32,
    pub sustain: f32,
    pub release: f32,
    pub curve: Curve,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Stage {
    Attack,
    Decay,
    Release,
    Done,
}

/// One note's place on it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Envelope {
    stage: Stage,
    /// Seconds into the stage, and the level it began at.
    t: f64,
    from: f32,
    level: f32,
}

impl Envelope {
    pub const DONE: Envelope = Envelope {
        stage: Stage::Done,
        t: 0.0,
        from: 0.0,
        level: 0.0,
    };

    /// Begin, from wherever it is now.
    pub fn strike(&mut self, times: &Times) {
        self.stage = Stage::Attack;
        self.t = 0.0;
        self.from = self.level;
        self.walk(0.0, times);
    }

    pub fn release(&mut self) {
        if matches!(self.stage, Stage::Attack | Stage::Decay) {
            self.stage = Stage::Release;
            self.t = 0.0;
            self.from = self.level;
        }
    }

    pub fn is_done(&self) -> bool {
        self.stage == Stage::Done
    }

    pub fn level(&self) -> f32 {
        self.level
    }

    /// `dt` seconds later.
    pub fn walk(&mut self, dt: f64, times: &Times) -> f32 {
        self.t += dt;
        if self.stage == Stage::Attack {
            let whole = f64::from(times.attack) * f64::from(1.0 - self.from);
            if self.t < whole {
                self.level = self.from + (self.t / f64::from(times.attack)) as f32;
                return self.level;
            }
            self.stage = Stage::Decay;
            self.t -= whole;
        }
        let along = |t: f64, whole: f32| match whole {
            w if w <= 0.0 => 1.0,
            w => (t / f64::from(w)) as f32,
        };
        self.level = match self.stage {
            Stage::Decay => {
                let down = times.curve.at(along(self.t, times.decay));
                let level = down.max(times.sustain);
                if level <= 0.0 {
                    self.stage = Stage::Done;
                }
                level
            }
            Stage::Release => {
                let begin = times.curve.find(self.from);
                let x = begin + along(self.t, times.release);
                if x >= 1.0 || times.release <= 0.0 {
                    self.stage = Stage::Done;
                }
                match self.stage {
                    Stage::Done => 0.0,
                    _ => times.curve.at(x),
                }
            }
            _ => 0.0,
        };
        self.level
    }
}

/// The SID's sixteen attacks, in seconds. Its decays and releases are three
/// times as long.
pub const SID_ATTACKS: [f32; 16] = [
    0.002, 0.008, 0.016, 0.024, 0.038, 0.056, 0.068, 0.080, 0.100, 0.250, 0.500, 0.800, 1.0, 3.0,
    5.0, 8.0,
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_curve_comes_down_and_can_be_found_again() {
        for c in [Curve::Line, Curve::Falling, Curve::Sid] {
            assert_eq!((c.at(0.0), c.at(1.0)), (1.0, 0.0));
            let mut last = 1.1;
            for n in 0..100 {
                let x = n as f32 / 100.0;
                let y = c.at(x);
                assert!(y < last);
                assert!((c.find(y) - x).abs() < 1e-3, "{c:?} at {x}");
                last = y;
            }
        }
    }

    #[test]
    fn the_sids_decay_bends_where_its_counter_does() {
        // 162 counts of 756 to get from 255 to 93, then half as fast, and so on.
        let at = |count: f32| Curve::Sid.at(count / 756.0) * 255.0;
        for (level, count) in SID {
            assert!((at(count) - level).abs() < 0.01, "{count}: {}", at(count));
        }
        // In the first stretch it loses one a count, in the second one in two.
        assert!((at(100.0) - 155.0).abs() < 0.01);
        assert!((at(200.0) - 74.0).abs() < 0.01);
    }

    #[test]
    fn a_note_goes_up_comes_down_waits_and_lets_go() {
        let times = Times {
            attack: 0.1,
            decay: 1.0,
            sustain: 0.5,
            release: 1.0,
            curve: Curve::Line,
        };
        let mut e = Envelope::DONE;
        e.strike(&times);
        assert_eq!(e.level(), 0.0);
        assert!((e.walk(0.05, &times) - 0.5).abs() < 1e-5);
        assert!((e.walk(0.15, &times) - 0.9).abs() < 1e-5);
        assert_eq!(e.walk(5.0, &times), 0.5);
        e.release();
        assert!((e.walk(0.25, &times) - 0.25).abs() < 1e-5);
        assert_eq!(e.walk(0.5, &times), 0.0);
        assert!(e.is_done());
        // No attack is at full at once, however it is asked.
        let now = Times {
            attack: 0.0,
            ..times
        };
        e.strike(&now);
        assert_eq!(e.level(), 1.0);
    }
}
