//! **Where the pitch is to go**, from where it is: which note is meant, and how
//! fast and how far the voice is taken there.
//!
//! What is worked out is not the new pitch but by how much the old one is
//! wrong, and that is what goes slowly: so a slow correction leaves a scoop, a
//! fall and a vibrato in the voice, and takes only the drift out of it; and one
//! that takes no time at all leaves nothing but the notes.

use std::f32::consts::TAU;

/// How it is done. Times in seconds, pitches in semitones.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Manner {
    /// How long it takes to get two thirds of the way.
    pub speed: f32,
    /// 0 to 1: how much slower that becomes on a note that is held.
    pub humanise: f32,
    /// Nearer than this, a note is near enough.
    pub flex: f32,
    /// How long it takes from one note to the next.
    pub glide: f32,
    /// What becomes of the singer's own vibrato: −1 takes away what is left of
    /// it, 0 leaves it to the speed, 1 keeps all, 2 doubles it.
    pub vibrato: f32,
    /// One that is added: so deep, so many times a second, so long after the
    /// note begins.
    pub shake: f32,
    pub rate: f32,
    pub onset: f32,
}

/// What is to be done with a note.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Aim {
    /// Go there: a note, with a fraction where the tuning or the wheel has one.
    To(f32),
    /// Leave it as it is.
    Leave,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Steer {
    /// The note meant, and where on the way to it from the last one it is.
    aim: Option<f32>,
    from: f32,
    way: f32,
    /// How far the voice is being moved.
    off: f32,
    moved: f32,
    /// Seconds since the note began.
    held: f32,
    /// The voice's own pitch, and what is left of it, without their vibrato.
    calm: [f32; 2],
    shake: f32,
    voiced: bool,
}

/// How long a vibrato is averaged over to know the note under it.
const CALM: f32 = 0.06;

impl Steer {
    /// The pitch to sing for one of `pitch`, `dt` after the last. It is the
    /// caller's to say what is aimed at.
    pub fn go(&mut self, pitch: f32, aim: Aim, how: &Manner, dt: f32) -> f32 {
        let first = !self.voiced;
        if first {
            *self = Self {
                calm: [pitch; 2],
                voiced: true,
                ..Self::default()
            };
        }
        let near = |secs: f32| match secs > 1e-4 {
            true => 1.0 - (-dt / secs).exp(),
            false => 1.0,
        };
        self.held += dt;
        // Where the note is, on the way from the last one.
        let goal = match aim {
            Aim::Leave => {
                self.aim = None;
                None
            }
            Aim::To(note) => {
                if self.aim.is_none_or(|was| (was - note).abs() > 0.6) {
                    self.from = match self.aim {
                        Some(was) => self.between(was),
                        None => note,
                    };
                    self.way = 0.0;
                    self.held = 0.0;
                    if let Some(was) = self.aim {
                        // A step is not part of a vibrato.
                        self.calm[0] += note - was;
                        self.calm[1] += note - was;
                    }
                }
                self.aim = Some(note);
                self.way = match how.glide > 1e-4 {
                    true => (self.way + dt / how.glide).min(1.0),
                    false => 1.0,
                };
                Some(self.between(note))
            }
        };
        let wrong = goal.map_or(0.0, |g| {
            let wrong = g - pitch;
            // Near enough is left, and from there it comes in by degrees.
            let part = match how.flex > 1e-4 {
                true => ((wrong.abs() - how.flex) / how.flex).clamp(0.0, 1.0),
                false => 1.0,
            };
            wrong * part * part * (3.0 - 2.0 * part)
        });
        // A held note is let go its own way, more and more.
        let long = ((self.held - 0.12) / 0.5).clamp(0.0, 1.0);
        let speed = how.speed + how.humanise * long * (0.06 + 3.0 * how.speed);
        self.off += (wrong - self.off) * near(speed);
        let mut to = pitch + self.off;
        // The vibrato there was, and what the correction has left of it.
        let calm = near(CALM);
        self.calm[0] += (pitch - self.calm[0]) * calm;
        self.calm[1] += (to - self.calm[1]) * calm;
        if how.vibrato != 0.0 {
            let (had, left) = (pitch - self.calm[0], to - self.calm[1]);
            to += match how.vibrato < 0.0 {
                true => how.vibrato * left,
                false => {
                    let kept = how.vibrato.min(1.0);
                    kept * (had - left) + (how.vibrato - kept) * had
                }
            };
        }
        if how.shake > 0.0 {
            let late = self.held - how.onset;
            if late > 0.0 {
                self.shake = (self.shake + how.rate * dt).fract();
                let open = (late / 0.35).min(1.0);
                to += how.shake * open * (TAU * self.shake).sin();
            } else {
                self.shake = 0.0;
            }
        }
        self.moved = to - pitch;
        to
    }

    fn between(&self, note: f32) -> f32 {
        let x = self.way * self.way * (3.0 - 2.0 * self.way);
        self.from + (note - self.from) * x
    }

    /// By how many semitones the last pitch was moved.
    pub fn moved_by(&self) -> f32 {
        self.moved
    }

    /// The voice has stopped: the next note begins from itself.
    pub fn rest(&mut self) {
        self.voiced = false;
    }

    /// The note it is going to.
    pub fn aim(&self) -> Option<f32> {
        self.aim.filter(|_| self.voiced)
    }
}

/// Keeps to one note until another is clearly meant, so that a voice between
/// two does not flicker.
#[derive(Clone, Copy, Debug, Default)]
pub struct Choose {
    note: Option<i32>,
    /// The pitch on average, and how far off it the voice has been: a wide
    /// vibrato goes past the next note without meaning it.
    calm: f32,
    wide: f32,
}

impl Choose {
    /// Semitones past half way to another note before it is taken.
    const STICKS: f32 = 0.12;

    pub fn rest(&mut self) {
        *self = Self::default();
    }

    /// `nearest` is the note nearest to `at`, and `there` whether the one it is
    /// on is still one there is; `dt` seconds after the last was asked for.
    pub fn take(
        &mut self,
        at: f32,
        nearest: Option<i32>,
        there: impl Fn(i32) -> bool,
        dt: f32,
    ) -> Option<i32> {
        if self.note.is_none() {
            (self.calm, self.wide) = (at, 0.0);
        }
        self.calm += (at - self.calm) * (dt / 0.12).min(1.0);
        self.wide += ((at - self.calm).abs() - self.wide) * (dt / 0.25).min(1.0);
        let sticks = Self::STICKS + self.wide.min(0.5);
        let Some(near) = nearest else {
            self.note = None;
            return None;
        };
        let stays = self.note.filter(|was| {
            there(*was) && (*was as f32 - at).abs() < (near as f32 - at).abs() + 2.0 * sticks
        });
        self.note = Some(stays.unwrap_or(near));
        self.note
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 0.005;
    const PLAIN: Manner = Manner {
        speed: 0.0,
        humanise: 0.0,
        flex: 0.0,
        glide: 0.0,
        vibrato: 0.0,
        shake: 0.0,
        rate: 5.5,
        onset: 0.0,
    };

    fn run(how: Manner, secs: f32, at: impl Fn(f32) -> f32) -> Vec<f32> {
        let mut s = Steer::default();
        (0..(secs / DT) as usize)
            .map(|k| s.go(at(k as f32 * DT), Aim::To(60.0), &how, DT))
            .collect()
    }

    fn sway(x: &[f32]) -> f32 {
        let late = &x[x.len() / 2..];
        let most = late.iter().fold(f32::MIN, |m, x| m.max(*x));
        0.5 * (most - late.iter().fold(f32::MAX, |m, x| m.min(*x)))
    }

    #[test]
    fn at_no_time_at_all_there_is_nothing_but_the_note() {
        let out = run(PLAIN, 0.5, |t| 60.3 + 0.4 * (40.0 * t).sin());
        assert!(out.iter().all(|x| (x - 60.0).abs() < 1e-3));
    }

    #[test]
    fn a_slower_one_gets_there_in_the_time_it_says() {
        let how = Manner {
            speed: 0.1,
            ..PLAIN
        };
        let out = run(how, 1.0, |_| 60.4);
        let third = out
            .iter()
            .position(|x| x - 60.0 < 0.4 / std::f32::consts::E)
            .unwrap();
        assert!((third as f32 * DT - 0.1).abs() < 0.011, "{third}");
        assert!((out.last().unwrap() - 60.0).abs() < 0.001);
    }

    #[test]
    fn what_is_near_enough_is_left_and_what_is_not_is_not() {
        let how = Manner {
            flex: 0.15,
            ..PLAIN
        };
        assert!((run(how, 0.5, |_| 60.12)[90] - 60.12).abs() < 1e-3);
        assert!((run(how, 0.5, |_| 60.4)[90] - 60.0).abs() < 1e-3);
    }

    #[test]
    fn a_vibrato_is_taken_away_or_kept_or_made_more_of() {
        let sung = |t: f32| 60.2 + 0.5 * (TAU * 5.5 * t).sin();
        let slow = Manner {
            speed: 0.1,
            ..PLAIN
        };
        let left = sway(&run(slow, 2.0, sung));
        assert!(
            left > 0.35 && left < 0.6,
            "a slow one leaves most of it: {left}"
        );
        let with = |speed: f32, vibrato: f32| {
            sway(&run(
                Manner {
                    speed,
                    vibrato,
                    ..PLAIN
                },
                2.0,
                sung,
            ))
        };
        assert!(with(0.1, -1.0) < 0.25, "{}", with(0.1, -1.0));
        assert!((with(0.0, 1.0) - 0.5).abs() < 0.08, "{}", with(0.0, 1.0));
        assert!((with(0.0, 2.0) - 1.0).abs() < 0.16, "{}", with(0.0, 2.0));
        let made = Manner {
            shake: 0.3,
            onset: 0.2,
            ..PLAIN
        };
        let out = run(made, 2.0, |_| 60.0);
        assert!(out[..39].iter().all(|x| *x == 60.0));
        assert!((sway(&out) - 0.3).abs() < 0.02);
    }

    #[test]
    fn a_held_note_keeps_its_drift_when_it_may() {
        let sung = |t: f32| 60.0 + 0.3 * (TAU * 1.5 * t).sin();
        let tight = sway(&run(
            Manner {
                speed: 0.02,
                ..PLAIN
            },
            3.0,
            sung,
        ));
        let loose = sway(&run(
            Manner {
                speed: 0.02,
                humanise: 1.0,
                ..PLAIN
            },
            3.0,
            sung,
        ));
        assert!(tight < 0.07 && loose > 0.18, "{tight} {loose}");
    }

    #[test]
    fn between_two_notes_it_does_not_flicker() {
        let mut c = Choose::default();
        let mut changes = 0;
        let mut was = None;
        for k in 0..400 {
            let at = 60.5 + 0.1 * (k as f32 * 0.7).sin();
            let near = Some(at.round() as i32);
            let now = c.take(at, near, |_| true, DT);
            changes += u32::from(now != was);
            was = now;
        }
        assert_eq!(changes, 1);
        // Nor does a wide vibrato, once it is known for one; and a note that is
        // really left is left at once.
        let mut c = Choose::default();
        for k in 0..400 {
            let t = k as f32 * DT;
            let deep = 0.75 * (4.0 * t).min(1.0);
            let at = 60.0 + deep * (TAU * 5.5 * t).sin();
            let now = c.take(at, Some(at.round() as i32), |_| true, DT);
            assert!(t < 0.3 || now == Some(60), "at {t}: {now:?}");
        }
        assert_eq!(c.take(62.1, Some(62), |_| true, DT), Some(62));
    }
}
