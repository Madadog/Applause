//! **What is heard of the player and of the works**: a key that claps shut, a
//! valve that comes up, the tongue leaving the mouthpiece, breath that goes past
//! it and not in.

use super::air::{Two, STILL};
use crate::parts::wide::{on_path, Eight, EightWhole, Path};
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

    /// Whether all there is to hear is breath.
    pub fn breathes(&self) -> bool {
        self.on() && self.knocks.iter().all(|k| k.loud <= 0.0)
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

/// How many can [`breathe`] together.
pub const TOGETHER: usize = 8;

/// Whose breath it is, and what it is added to.
pub type Breath<'a> = (&'a mut Noises, &'a mut [f32]);

/// What [`Noises::add`] does for several that do [nothing but
/// breathe](Noises::breathes), as many samples of each: every sample has to wait
/// for the one before it, and eight of them wait no longer than one.
pub fn breathe(path: Path, some: &mut [Option<Breath>; TOGETHER]) {
    if let [Some((noises, out)), None, ..] = some {
        return noises.add(out);
    }
    on_path!(path, all(some: &mut [Option<Breath>; TOGETHER]));
}

#[inline(always)]
fn all<E: Eight>(some: &mut [Option<Breath>; TOGETHER]) {
    let each = |f: &dyn Fn(&Noises) -> f32| {
        E::of(&std::array::from_fn(|k| {
            some[k].as_ref().map_or(0.0, |(n, _)| f(n))
        }))
    };
    let b = [0, 1, 2].map(|k| each(&|n| n.past.b[k]));
    let a = [0, 1].map(|k| each(&|n| n.past.a[k]));
    let mut z = [0, 1].map(|k| each(&|n| n.past.z[k]));
    let (mut hiss, step) = (each(&|n| n.hiss), each(&|n| n.step));
    let mut dice = E::Whole::of(&std::array::from_fn(|k| {
        some[k].as_ref().map_or(1, |(n, _)| n.dice.0)
    }));
    let still = |x: E| E::all(0.0).or(x, x.abs(), E::all(STILL));
    let long = some.iter().flatten().map(|s| s.1.len()).max().unwrap_or(0);
    let mut at = 0;
    while at < long {
        let mut rows = [E::all(0.0); 8];
        for y in &mut rows[..(long - at).min(8)] {
            // As a [`Hiss`] draws, and as a [`Two`] runs.
            dice = dice.differ(dice.up(13));
            dice = dice.differ(dice.down(17));
            dice = dice.differ(dice.up(5));
            hiss = hiss + step;
            let x = hiss * (dice.real() * E::all(1.0 / 2_147_483_648.0));
            *y = b[0] * x + z[0];
            z[0] = still(b[1] * x - a[0] * *y + z[1]);
            z[1] = still(b[2] * x - a[1] * *y);
        }
        for (some, y) in some.iter_mut().zip(E::turned(rows)) {
            if let Some((_, out)) = some {
                for (out, y) in out[at..].iter_mut().zip(y.each()) {
                    *out += y;
                }
            }
        }
        at += 8;
    }
    let (z, hiss, dice) = (z.map(E::each), hiss.each(), dice.each());
    for (k, (n, _)) in some
        .iter_mut()
        .enumerate()
        .filter_map(|(k, s)| Some((k, s.as_mut()?)))
    {
        n.past.z = [z[0][k], z[1][k]];
        (n.hiss, n.dice.0) = (hiss[k], dice[k]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn those_who_breathe_together_breathe_as_they_would_alone_on_every_path() {
        for path in Path::all() {
            let mut is: Vec<Noises> = (0..5).map(|k| Noises::new(48_000.0, 77 * k + 5)).collect();
            for (k, n) in is.iter_mut().enumerate() {
                (n.hiss, n.step) = (0.1 * k as f32, 1e-4);
                assert!(n.breathes());
            }
            let mut was = is.clone();
            for long in [32, 1, 13, 32, 32] {
                let mut heard = vec![vec![0.3f32; long]; is.len()];
                let mut some = [const { None }; TOGETHER];
                for ((some, n), out) in some.iter_mut().zip(&mut is).zip(&mut heard) {
                    *some = Some((n, &mut out[..]));
                }
                breathe(path, &mut some);
                for (n, heard) in was.iter_mut().zip(&heard) {
                    let mut out = vec![0.3f32; long];
                    n.add(&mut out);
                    assert_eq!(&out, heard, "{path:?}");
                }
            }
        }
    }
}
