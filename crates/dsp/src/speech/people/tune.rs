//! **How a singer gets to a note**, and what a machine that corrects singers
//! makes of it.
//!
//! Nobody goes straight to a note. The pitch is a weight on a spring: it goes
//! over the mark and comes back, just before it leaves for the next note it dips
//! the other way, and it is never quite still (T. Saitou, M. Unoki and M. Akagi,
//! "Development of an F0 control model based on F0 dynamic characteristics for
//! singing-voice synthesis", Speech Communication 46, 2005, where listeners
//! missed the overshoot most). The folds slacken while the mouth is shut around
//! a "b" or a "z", and start a little high after a "p". Vibrato comes when the
//! note has settled.
//!
//! The corrector listens to that and pulls it to a note, the one that is written
//! or the nearest of a key, in so many milliseconds. With none, every slide
//! becomes a stair and a wide vibrato a trill between two notes: nothing here
//! makes those on purpose.

use crate::crowd::{Crowd, Holding, Moment, Turn};

use super::person::Person;
use super::scale::Scale;
use super::way::Way;
use super::Pose;

/// The corrector.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pull {
    /// Seconds it takes.
    pub slow: f32,
    /// To the nearest of these, or with none to the note that is played.
    pub to: Option<Scale>,
    /// Semitones from a note further than which it lets the singer be; 0 for
    /// never.
    pub flex: f32,
    /// How much slower it is on a note that is held, 0 to 1.
    pub humane: f32,
    /// How much of what it moved the pitch by the throat is moved by as well.
    pub throat: f32,
}

/// What comes out.
#[derive(Clone, Copy, Debug, Default)]
pub struct Sung {
    /// Semitones, as it is heard.
    pub at: f32,
    /// Semitones the corrector moved it.
    pub moved: f32,
    /// How loud for how it is held, about 1; and for the vibrato, -1 to 1 times
    /// how deep it is.
    pub loud: f32,
    pub shake: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Tune {
    holding: Holding,
    turn: Turn,
    at: f32,
    speed: f32,
    scoop: f32,
    dip: f32,
    /// Seconds since this note began.
    age: f32,
    /// Which note, and how far its line is from it.
    of: u32,
    part: f32,
    on: f32,
    moved: f32,
    fresh: bool,
}

impl Default for Tune {
    fn default() -> Self {
        Self {
            holding: Holding::default(),
            turn: Turn::PLAIN,
            at: 60.0,
            speed: 0.0,
            scoop: 0.0,
            dip: 0.0,
            age: 0.0,
            of: 0,
            part: 0.0,
            on: f32::MAX,
            moved: 0.0,
            fresh: true,
        }
    }
}

impl Tune {
    /// `dt` seconds on.
    pub fn next(
        &mut self,
        p: &Pose,
        me: &Person,
        crowd: &Crowd,
        way: &Way,
        k: usize,
        dt: f32,
    ) -> Sung {
        if self.fresh || p.of != self.of {
            let rested = self.fresh;
            let m = Moment {
                which: p.of,
                gap: if rested { 1.0 } else { self.age },
                rested,
            };
            self.turn = crowd.note(k, &me.habits, m);
            match rested {
                true => self.holding = Holding::begin(&self.turn),
                false => {
                    self.holding.go_on(&self.turn);
                    self.at += p.carried;
                }
            }
            self.of = p.of;
            self.part = way.line(me.part).from(p.note, &way.scale) + me.octave;
            self.age = 0.0;
        }
        let to = p.note + self.part;
        if std::mem::take(&mut self.fresh) {
            self.at = to;
            self.speed = 0.0;
            let lazy = way.scoops * (0.5 + 0.5 * crowd.habit_of(k, 20 + p.of % 13)).max(0.0);
            self.scoop = if p.sings { p.scoop - lazy } else { 0.0 };
            self.dip = p.dip;
        }

        // --- to the note ----------------------------------------------------
        let aim = match p.next {
            // A little the other way before it goes.
            Some(next) if p.sings && p.left < 0.07 => {
                let by = (0.07 * (next - p.note)).clamp(-0.35, 0.35);
                let x = (1.0 - p.left / 0.07).clamp(0.0, 1.0);
                to - by * way.overshoot * x * (2.0 - x)
            }
            _ => to,
        } + p.under;
        let (quick, damped) = match p.sings {
            true => (2.7 / way.glide.max(1e-3), 1.0 - 0.42 * way.overshoot),
            false => (90.0, 1.0),
        };
        // In steps no longer than the spring can be trusted with.
        let many = (dt * quick / 0.3).ceil().clamp(1.0, 12.0);
        let (h, quick) = (dt / many, quick.min(0.6 * many / dt));
        for _ in 0..many as usize {
            let push = quick * quick * (aim - self.at) - 2.0 * damped * quick * self.speed;
            self.speed += push * h;
            self.at += self.speed * h;
        }
        self.scoop *= (-dt * 12.0).exp();
        let settles = 1.0 - (-dt / 0.018).exp();
        self.dip += (p.dip - self.dip) * settles;

        // --- and on it ------------------------------------------------------
        let a = &crowd.apart;
        let sway = self.holding.go(dt, p.rate * me.habits.rate, a);
        let full = match p.sings {
            true => ((self.age - p.wait * self.turn.wait) / p.fade).clamp(0.0, 1.0),
            false => 0.0,
        };
        let full = full * full * (3.0 - 2.0 * full);
        let deep = (p.vibrato * full * me.habits.depth.min(2.2) + p.wheel) * sway.deep;
        let shake = deep * (std::f32::consts::TAU * sway.turn).sin();
        self.age += dt;
        let mut sung = self.at + self.scoop + self.dip + shake + sway.off * way.out;
        if way.shout > 0.0 {
            // Nobody who shouts holds a note: up to about there, and down again.
            let up = -3.0 * (-self.age / 0.05).exp();
            let down = 9.0 * (self.age - 0.12).clamp(0.0, 0.9);
            sung += way.shout * (up - down + 1.6 * crowd.habit_of(k, 12));
        }

        // --- corrected -------------------------------------------------------
        let Some(pull) = &way.pull else {
            return Sung {
                at: sung + p.bend,
                moved: 0.0,
                loud: sway.loud,
                shake,
            };
        };
        self.on = match &pull.to {
            Some(scale) => scale.nearest(sung, self.on),
            None => to,
        };
        let off = self.on - sung;
        // One that is far from every note is on its way to another.
        let holds = match pull.flex > 0.0 {
            true => (1.5 - off.abs() / pull.flex).clamp(0.0, 1.0),
            false => 1.0,
        };
        let held = ((self.age - 0.15) / 0.3).clamp(0.0, 1.0);
        let slow = pull.slow + pull.humane * held * (0.12 + pull.slow);
        let near = 1.0 - (-dt / slow.max(1e-5)).exp();
        self.moved += (off * holds - self.moved) * near;
        Sung {
            at: sung + self.moved + p.bend,
            moved: self.moved,
            loud: sway.loud,
            shake,
        }
    }
}
