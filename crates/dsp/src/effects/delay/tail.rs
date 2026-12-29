//! **What an echo dissolves into**: the reverb's *Smooth* network, told to die
//! away as fast as the echoes do.
//!
//! An echo that keeps `g` of itself every `t` seconds is 60 dB down after
//! `-3t / log g`, and so is this. As what is handed over is as loud here as it
//! would have been there, the whole takes as long to die away and is as loud,
//! wherever between the two it is.

use super::super::common::*;
use super::super::reverb::pair::Pair;
use super::super::reverb::tank::{Tank, Times};
use super::super::reverb::{Mode, Settings};

/// Samples between one look at what is moving and the next.
const EVERY: u32 = 32;
/// How much its lines are turned into one another with *Sway* at nothing: a
/// tail that stands quite still has a pitch of its own.
const STIR: f32 = 0.4;
/// What makes a click as loud here as in the echoes, summed up over time.
const LOUD: f32 = 2.14;

/// How it is to ring.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Ring {
    /// Seconds between two of the echoes.
    pub time: f32,
    pub feedback: f32,
    /// What is cut each time round, in Hz.
    pub cuts: [f32; 2],
    /// 1 while everything in it is held.
    pub held: f32,
}

/// Seconds for echoes `time` apart to be 60 dB down.
pub fn decay(time: f32, feedback: f32) -> f32 {
    match feedback > 0.0 {
        true => -3.0 * time / feedback.min(0.999_9).log10(),
        false => 0.0,
    }
}

impl Ring {
    /// At the bottom, in the middle and at the top.
    fn decays(&self) -> [f32; 3] {
        let [low, high] = self.cuts;
        [100.0f32, 1_000.0, 9_000.0].map(|hz| {
            let mut left = 1.0;
            if low > 20.0 {
                left /= (1.0 + (low / hz).powi(4)).sqrt();
            }
            if high < 20_000.0 {
                left /= (1.0 + (hz / high).powi(4)).sqrt();
            }
            decay(self.time, self.feedback * left)
        })
    }

    /// How big a room is as slow as this: from 40 ms to a second.
    fn room(&self) -> f32 {
        ((self.time / 0.04).ln() / 25f32.ln()).clamp(0.0, 1.0)
    }
}

pub(super) struct Tail {
    pair: Pair,
    ring: Option<Ring>,
    loud: Glide,
    depth: f32,
    /// Samples until the next look.
    wait: u32,
    /// For how many samples nothing has gone in or come out.
    quiet: usize,
}

impl Tail {
    pub fn new(sr: f32) -> Self {
        Self {
            pair: Pair::new(sr),
            ring: None,
            loud: Glide::at(1.0),
            depth: 0.0,
            wait: 0,
            quiet: usize::MAX,
        }
    }

    /// Whether there is nothing in it. It stands still then.
    pub fn is_quiet(&self) -> bool {
        self.quiet > self.pair.longest()
    }

    /// Take it from `ring` how to ring from now on, at once if `jump`.
    fn aim(&mut self, ring: Ring, jump: bool) {
        if jump || self.ring != Some(ring) || !self.pair.is_laid() {
            let set = Settings {
                mode: Mode::Smooth,
                room: ring.room(),
                damp: 0.0,
                decay: 0.0,
                bass: 1.0,
                beyond: 0.0,
                door: 0.0,
                shape: 0.0,
                far: 0.0,
            };
            self.pair.lay(&set, jump);
            self.pair.time(&Times {
                decays: ring.decays(),
                beyond: 1.0,
                door: 0.0,
                rough: 0.0,
                held: ease(ring.held),
            });
            if ring.held == 0.0 {
                let g = ring.feedback;
                let over = if jump { 0 } else { EVERY };
                self.loud.go(LOUD / (1.0 - g * g).max(1e-4).sqrt(), over);
            }
            if jump {
                self.pair.jump();
            }
            self.ring = Some(ring);
        }
    }

    #[inline]
    pub fn step(&mut self, x: [f32; 2], sway: f32, ring: impl Fn() -> Ring) -> [f32; 2] {
        let nothing = x == [0.0; 2];
        if self.is_quiet() {
            if nothing {
                return [0.0; 2];
            }
            self.aim(ring(), true);
            self.wait = 0;
        }
        if self.wait == 0 {
            self.pair.arrive(self.depth);
            let ring = ring();
            self.depth = (STIR + (1.0 - STIR) * sway) * (1.0 - ring.held);
            self.aim(ring, false);
            self.pair.wander(EVERY as f32, self.depth);
            self.wait = EVERY;
        }
        self.wait -= 1;
        let out = self.pair.step(x);
        self.quiet = match nothing && out == [0.0; 2] {
            true => self.quiet.saturating_add(1),
            false => 0,
        };
        let loud = self.loud.next();
        out.map(|x| x * loud)
    }
}
