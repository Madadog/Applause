//! **One key**: what it was built as, what it strikes with, and whether its
//! damper is on.
//!
//! There is one of these for every key there is, as there is on the instrument,
//! and not so many voices that notes are given to: nothing is ever taken from
//! one note for another, and a key struck again strikes what is already
//! swinging.

use super::bank::{free, pushed, Eight, MOST, STEPS};
use super::make::{Make, FASTEST, TIP};
use super::pickup::{hear, hear_moving, Field, Kind};
use crate::keys::knobs::Values;
use crate::parts::wide::Path;

/// What is striking.
#[derive(Clone, Copy, Debug)]
enum Strike {
    Nothing,
    /// How far the hammer has come, in mm, how fast it is, and whether it has
    /// touched yet.
    Hammer {
        at: f32,
        speed: f32,
        on: bool,
    },
    /// A tangent on its way up, or down again: how long it has been, how far it
    /// goes, in mm, and how long it takes.
    Tangent {
        t: f32,
        far: f32,
        long: f32,
    },
}

/// Under so many mm nothing is heard of it: 105 dB down.
const STILL: f32 = 4e-6;

/// What every key is played with at one moment.
#[derive(Clone, Copy, Debug)]
pub struct Now {
    /// Samples a second, where it swings.
    pub rate: f32,
    pub field: Field,
    /// How much of the pickup's place changes a sample, if somebody moves it.
    pub by: Option<Field>,
    pub path: Path,
}

#[derive(Clone, Debug)]
pub struct Key {
    bank: [Eight; MOST / 8],
    used: usize,
    make: Make,
    strike: Strike,
    /// Whether anything in it moves.
    pub rings: bool,
    /// Whether it is held down.
    pub down: bool,
    damped: bool,
    /// How many times its own pitch it is at.
    bend: f64,
    /// What the note has been told of its own, in semitones.
    pub tune: f32,
    /// To be built again as the parameters are now.
    pub stale: bool,
    /// How hard it was struck last, from 0 to 1.
    pub hard: f32,
    /// How far it swings, in mm, for whoever looks.
    pub swing: f32,
}

impl Key {
    pub fn new(key: u8, v: &Values, rate: f64) -> Self {
        Key {
            bank: [Eight::default(); MOST / 8],
            used: 1,
            make: Make::new(key, v, rate),
            strike: Strike::Nothing,
            rings: false,
            down: false,
            damped: true,
            bend: 1.0,
            tune: 0.0,
            stale: false,
            hard: 0.0,
            swing: 0.0,
        }
    }

    pub fn kind(&self) -> Kind {
        self.make.kind
    }

    /// Whether the damper is on it.
    pub fn damped(&self) -> bool {
        self.damped
    }

    /// At once, and with nothing left of it.
    pub fn stop(&mut self) {
        self.bank.iter_mut().for_each(Eight::still);
        self.strike = Strike::Nothing;
        (self.rings, self.down, self.damped) = (false, false, true);
        (self.tune, self.swing) = (0.0, 0.0);
    }

    fn put(&mut self, rate: f64) {
        self.used = self.make.modes().div_ceil(8);
        self.make
            .put(&mut self.bank[..self.used], self.bend, self.damped, rate);
    }

    /// Built again, as the parameters are now; what swings goes on.
    pub fn build(&mut self, v: &Values, rate: f64) {
        let kind = self.make.kind;
        self.make = Make::new(self.make.key, v, rate);
        if self.make.kind != kind {
            self.bank.iter_mut().for_each(Eight::still);
            self.strike = Strike::Nothing;
        }
        self.stale = false;
        self.put(rate);
    }

    /// Struck, `speed` from 0 to 1.
    pub fn hit(&mut self, v: &Values, speed: f32, bend: f64, rate: f64) {
        (self.down, self.damped, self.bend) = (true, false, bend);
        self.build(v, rate);
        self.hard = speed;
        let fast = speed.clamp(0.004, 1.0) * FASTEST;
        self.strike = match self.make.kind {
            // The harder, the further the string is pushed as it is stopped, and
            // the sooner it is.
            Kind::String => Strike::Tangent {
                t: 0.0,
                far: 0.15 + 0.85 * speed,
                long: self.make.stiff * (0.5 / speed.max(0.05)).sqrt(),
            },
            _ => Strike::Hammer {
                at: self.touched(),
                speed: fast,
                on: false,
            },
        };
        self.rings = true;
    }

    /// Its damper comes down, or goes up again, or its pitch is another.
    /// `clicks` is how much of the tangent letting go is heard.
    pub fn damp(&mut self, damped: bool, clicks: f32, rate: f64) {
        if self.damped == damped {
            return;
        }
        self.damped = damped;
        if !self.rings {
            return;
        }
        self.put(rate);
        if damped && self.make.kind == Kind::String && clicks > 0.0 {
            self.strike = Strike::Tangent {
                t: 0.0,
                far: -0.4 * clicks * (0.4 + 0.6 * self.hard),
                long: 1.5 * self.make.stiff,
            };
        }
    }

    pub fn bend(&mut self, bend: f64, rate: f64) {
        if self.bend != bend {
            self.bend = bend;
            if self.rings {
                self.put(rate);
            }
        }
    }

    /// The pickups under a string are somewhere else.
    pub fn listen(&mut self, position: f32) {
        self.make.listen(&mut self.bank[..self.used], position);
    }

    fn touched(&self) -> f32 {
        self.bank[..self.used].iter().map(Eight::touched).sum()
    }

    /// How hard what strikes it pushes now; one step on.
    #[inline(always)]
    fn push(&mut self, dt: f32) -> f32 {
        match &mut self.strike {
            Strike::Nothing => 0.0,
            Strike::Hammer { at, speed, on } => {
                let deep = *at - self.bank[0].touched();
                if deep <= 0.0 {
                    if *on || *speed <= 0.0 {
                        self.strike = Strike::Nothing;
                    } else {
                        *at += *speed * dt;
                    }
                    return 0.0;
                }
                *on = true;
                const { assert!(TIP == 2.5) };
                let force = self.make.stiff * deep * deep * deep.sqrt();
                *speed -= force * dt;
                *at += *speed * dt;
                force
            }
            // The end of the string goes from where it was to where it is held
            // without a jerk, and what it is pushed by is how that begins and
            // ends.
            Strike::Tangent { t, far, long } => {
                *t += dt;
                let round = std::f32::consts::TAU / *long;
                let force = *far * round / *long * (round * *t).sin();
                if *t >= *long {
                    self.strike = Strike::Nothing;
                    return 0.0;
                }
                force
            }
        }
    }

    /// Add what its pickup hears to `out`, at most [`STEPS`] of them.
    pub fn play(&mut self, now: &Now, out: &mut [f32]) {
        let mut forces = [0.0f32; STEPS];
        let mut y = [0.0f32; STEPS];
        let y = &mut y[..out.len()];
        let mut from = 0;
        let dt = 1.0 / now.rate;
        while from < y.len() && !matches!(self.strike, Strike::Nothing) {
            // What strikes it feels the first eight and no others, so those have to
            // be told how hard it pushes, but not before they are all worked out.
            let force = self.push(dt);
            self.bank[0].step(force);
            y[from] = self.bank[0].heard();
            forces[from] = force;
            from += 1;
        }
        if from > 0 && self.used > 1 {
            let others = &mut self.bank[1..self.used];
            pushed(now.path, others, &forces[..from], &mut y[..from]);
        }
        if from < y.len() {
            free(now.path, &mut self.bank[..self.used], &mut y[from..]);
        }
        let m = &self.make;
        let mut field = now.field;
        field.aside += m.aside * field.wide;
        field.wide *= m.wide;
        match now.by {
            None => hear(y, m.kind, field, m.room, m.loud, now.path),
            Some(by) => {
                let by = Field {
                    aside: by.aside + m.aside * by.wide,
                    wide: by.wide * m.wide,
                    gain: by.gain,
                };
                hear_moving(y, m.kind, field, by, m.room, m.loud);
            }
        }
        for (out, y) in out.iter_mut().zip(y) {
            *out += *y;
        }
    }

    /// Looked at now and then, at moments that do not depend on the size of the
    /// blocks: whether it has come to rest.
    pub fn look(&mut self) {
        if !matches!(self.strike, Strike::Nothing) {
            return;
        }
        let bank = &self.bank[..self.used];
        let most = bank.iter().map(Eight::loud).fold(0.0, f32::max);
        self.swing = most / self.make.room;
        if most < STILL {
            self.bank.iter_mut().for_each(Eight::still);
            self.rings = false;
            self.swing = 0.0;
        }
    }

    /// Where the first of its modes is on its circle, in turns, and how far the
    /// ways it swings in pieces go, in mm: for the picture.
    pub fn turning(&self) -> (f32, f32) {
        let e = &self.bank[0];
        let turn = e.im[0].atan2(e.re[0]) / std::f32::consts::TAU;
        let first = if self.make.kind == Kind::Tine { 2 } else { 1 };
        let pieces: f32 = (first..first + 2)
            .map(|k| e.ear[k].abs() * e.re[k].hypot(e.im[k]))
            .sum();
        (turn, pieces / self.make.room)
    }
}
