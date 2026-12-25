//! **What is heard of the player and of the works**: a key that claps shut, a
//! valve that comes up, the tongue leaving the mouthpiece, breath that goes past
//! it and not in.

use super::air::Two;
use crate::strings::touch::Hiss;

/// A little noise that dies away: a knock with a pitch of its own.
#[derive(Clone, Copy, Debug, Default)]
struct Knock {
    loud: f32,
    less: f32,
    through: Two,
}

/// Several at once: keys come up as others go down.
const AT_ONCE: usize = 4;

/// See the [module](self).
#[derive(Clone, Debug)]
pub struct Noises {
    rate: f32,
    dice: Hiss,
    knocks: [Knock; AT_ONCE],
    next: usize,
    past: Two,
    /// How loud what goes past is, and how much louder with every sample.
    pub hiss: f32,
    pub step: f32,
}

impl Noises {
    pub fn new(rate: f32, seed: u32) -> Self {
        let mut past = Two::OPEN;
        past.high(1800.0, 0.6, rate);
        Noises {
            rate,
            dice: Hiss(seed | 1),
            knocks: [Knock::default(); AT_ONCE],
            next: 0,
            past,
            hiss: 0.0,
            step: 0.0,
        }
    }

    pub fn clear(&mut self) {
        self.knocks = [Knock::default(); AT_ONCE];
        self.past.clear();
        (self.hiss, self.step) = (0.0, 0.0);
    }

    /// Something knocks: so loud, about `hz`, gone in `over` seconds.
    pub fn knock(&mut self, loud: f32, hz: f32, over: f32) {
        if loud <= 0.0 {
            return;
        }
        // No two are the same.
        let odd = 2f32.powf(0.4 * self.dice.draw());
        let k = &mut self.knocks[self.next];
        self.next = (self.next + 1) % AT_ONCE;
        k.through.low(hz * odd, 3.0, self.rate);
        k.loud = loud * (1.0 + 0.4 * self.dice.draw());
        k.less = (-1.0 / (over * self.rate)).exp();
    }

    /// Whether there is anything to hear.
    pub fn on(&self) -> bool {
        self.hiss > 0.0 || self.step != 0.0 || self.knocks.iter().any(|k| k.loud > 0.0)
    }

    pub fn add(&mut self, out: &mut [f32]) {
        // One sample after another and not one knock: they share their dice, and
        // are to throw the same however this is cut.
        let breath = self.hiss > 0.0 || self.step != 0.0;
        for y in out.iter_mut() {
            for k in self.knocks.iter_mut().filter(|k| k.loud > 0.0) {
                *y += k.through.run(k.loud * self.dice.draw());
                k.loud *= k.less;
                if k.loud < 1e-6 {
                    k.loud = 0.0;
                }
            }
            if breath {
                self.hiss += self.step;
                *y += self.past.run(self.hiss * self.dice.draw());
            }
        }
    }
}
