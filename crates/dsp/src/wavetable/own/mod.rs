//! **What somebody made themselves**: a table for each oscillator, the four
//! drawn LFOs and the curve for the keys. Together they are the processor's
//! state ([`applause_plugin::Plugin::takes_state`]); where every knob is, the
//! parameters say.
//!
//! # A table
//!
//! It has up to 256 frames, of which some are waves that were made ([`Key`])
//! and the rest is what comes between those: nothing new until the next, one
//! fading into the other, or their harmonics going over into one another
//! ([`Between`]). So a table of two waves that become one another is two waves,
//! and one that was read from a file has a wave for each of its frames.
//!
//! A wave is 2048 whole numbers of sixteen bits, which is what files of
//! wavetables have, and is never changed once it is there: a table that is
//! drawn in is a new list, with one new wave in it. That is what makes undoing
//! a stroke cheap, and playing the new table while it is being drawn: the
//! levels of every wave that was there before are used again ([`Banks`]).
//!
//! # Where it is worked out
//!
//! Never on the audio thread. Whoever gives the processor its state makes the
//! levels of the new waves there and then, a tenth of a millisecond for each,
//! and leaves them for it to take ([`applause_plugin::Inbox`]).

mod bytes;
mod edit;
pub mod formula;
pub mod recording;
pub mod waves;

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use applause_plugin::{Inbox, TakesState};

use super::lfo::{Curve, Drawn, Point};
use super::params::{LFOS, OSCS};
use super::synth::Handed;
use super::voice::Curves;
use crate::parts::bank::{Bank, Cut, Loud, Partials, Plan};

/// How many samples a wave has.
pub const LONG: usize = 2048;
/// The most frames a table has.
pub const FRAMES: usize = 256;
/// The most harmonics of a wave that are played.
pub const HARMONICS: usize = 1023;

/// One cycle, as it is kept.
#[derive(Clone, Debug)]
pub struct Wave {
    samples: Arc<[i16]>,
    /// Something that is the same for the same samples, and hardly ever for
    /// others.
    sum: u64,
}

impl PartialEq for Wave {
    fn eq(&self, o: &Self) -> bool {
        let same = || Arc::ptr_eq(&self.samples, &o.samples) || self.samples == o.samples;
        self.sum == o.sum && same()
    }
}

impl Eq for Wave {}

impl std::hash::Hash for Wave {
    fn hash<H: std::hash::Hasher>(&self, h: &mut H) {
        h.write_u64(self.sum);
    }
}

/// What a sample at the top is.
const FULL: f32 = 32_767.0;

impl Wave {
    /// `x` from −1 to 1; anything over is cut off.
    pub fn of(x: &[f32]) -> Self {
        let sample = |k: usize| {
            let x = x.get(k).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
            (x.clamp(-1.0, 1.0) * FULL).round() as i16
        };
        Self::whole((0..LONG).map(sample).collect())
    }

    /// A sine, which is what there is when there is nothing.
    pub fn sine() -> Self {
        let turn = |k: usize| k as f32 / LONG as f32 * std::f32::consts::TAU;
        let sine: Vec<f32> = (0..LONG).map(|k| turn(k).sin()).collect();
        Self::of(&sine)
    }

    pub fn samples(&self) -> Vec<f32> {
        self.samples.iter().map(|x| f32::from(*x) / FULL).collect()
    }

    /// Of [`LONG`] samples as they are kept.
    fn whole(samples: Vec<i16>) -> Self {
        debug_assert_eq!(samples.len(), LONG);
        let mix = |sum: u64, x: &i16| (sum ^ (*x as u16 as u64)).wrapping_mul(0x100_0000_01b3);
        let sum = samples.iter().fold(0xcbf2_9ce4_8422_2325, mix);
        Self {
            samples: samples.into(),
            sum,
        }
    }
}

/// A wave that was made, and which frame of its table it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key {
    pub at: usize,
    pub wave: Wave,
}

/// What a frame is that nobody made.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Between {
    /// The same as the one before it.
    Step,
    /// A little of the one before and a little of the one after.
    #[default]
    Fade,
    /// Its harmonics are on the way from those of the one before to those of
    /// the one after, in how strong they are and in where they begin. Nothing
    /// goes hollow on the way.
    Harmonics,
}

impl Between {
    pub const ALL: [Self; 3] = [Self::Step, Self::Fade, Self::Harmonics];
    pub const NAMES: [&'static str; 3] = ["Steps", "Fades", "Harmonics"];
}

/// A table somebody made.
#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    pub name: String,
    /// In order, no two at the same place, all under `long`; at least one.
    pub keys: Vec<Key>,
    /// How many frames there are.
    pub long: usize,
    pub between: Between,
}

impl Default for Table {
    fn default() -> Self {
        Self::new("My own", vec![Wave::sine()])
    }
}

impl Table {
    /// A frame for each wave.
    pub fn new(name: &str, waves: Vec<Wave>) -> Self {
        let keys = waves.into_iter().enumerate();
        let mut new = Self {
            name: name.into(),
            keys: keys.map(|(at, wave)| Key { at, wave }).collect(),
            long: 1,
            between: Between::Fade,
        };
        new.long = new.keys.len();
        new.mend();
        new
    }

    /// Put right whatever is not as it has to be.
    pub fn mend(&mut self) {
        if self.name.chars().count() > 60 {
            self.name = self.name.chars().take(60).collect();
        }
        if self.keys.is_empty() {
            self.keys.push(Key {
                at: 0,
                wave: Wave::sine(),
            });
        }
        self.keys.sort_by_key(|k| k.at);
        self.keys.dedup_by_key(|k| k.at);
        self.long = self.long.clamp(1, FRAMES);
        while self.keys.len() > 1 && self.keys.last().is_some_and(|k| k.at >= self.long) {
            self.keys.pop();
        }
        let last = self.keys.len() - 1;
        self.keys[last].at = self.keys[last].at.min(self.long - 1);
    }

    /// The wave that was made for frame `at`, by its place in the list.
    pub fn key_at(&self, at: usize) -> Option<usize> {
        self.keys.iter().position(|k| k.at == at)
    }

    /// The two frame `at` is between, how far it is from the first, and how far
    /// the second is.
    fn between(&self, at: usize) -> (&Key, &Key, usize, usize) {
        let after = self.keys.iter().position(|k| k.at > at);
        let next = &self.keys[after.unwrap_or(self.keys.len() - 1)];
        let before = &self.keys[after.map_or(self.keys.len() - 1, |k| k.max(1) - 1)];
        let long = next.at.saturating_sub(before.at);
        match long {
            0 => (before, next, 0, 0),
            _ => (before, next, at.saturating_sub(before.at), long),
        }
    }

    /// The harmonics of frame `at`, made or not.
    pub fn frame(&self, at: usize) -> Partials {
        let (a, b, part, long) = self.between(at);
        let first = waves::harmonics(&a.wave.samples());
        if part == 0 || self.between == Between::Step {
            return first;
        }
        let second = waves::harmonics(&b.wave.samples());
        blend(&first, &second, part as f32 / long as f32, self.between)
    }

    /// And the wave.
    pub fn wave(&self, at: usize) -> Vec<f32> {
        match self.key_at(at) {
            Some(k) => self.keys[k].wave.samples(),
            None => waves::from_harmonics(&self.frame(at)),
        }
    }
}

/// Part of the way from the harmonics of one wave to those of another.
fn blend(a: &[[f32; 2]], b: &[[f32; 2]], part: f32, how: Between) -> Partials {
    let most = a.len().max(b.len());
    let of = |p: &[[f32; 2]], k: usize| p.get(k).copied().unwrap_or([0.0; 2]);
    let one = |k: usize| {
        let ([c, s], [d, t]) = (of(a, k), of(b, k));
        if how == Between::Fade {
            return [c + (d - c) * part, s + (t - s) * part];
        }
        let (m, n) = (c.hypot(s), d.hypot(t));
        // One that is not there begins where the other does.
        let first = if m > 1e-6 { s.atan2(c) } else { t.atan2(d) };
        let second = if n > 1e-6 { t.atan2(d) } else { first };
        let turn = std::f32::consts::TAU;
        let far = (second - first + 1.5 * turn).rem_euclid(turn) - 0.5 * turn;
        let (level, phase) = (m + (n - m) * part, first + far * part);
        [level * phase.cos(), level * phase.sin()]
    };
    (0..most).map(one).collect()
}

/// Everything there is that is not a knob.
#[derive(Clone, Debug, PartialEq)]
pub struct Own {
    pub tables: [Option<Arc<Table>>; OSCS],
    pub lfos: [Drawn; LFOS],
    /// How far up a key is, from the lowest to the highest.
    pub key: Drawn,
}

impl Default for Own {
    fn default() -> Self {
        Self {
            tables: [None, None, None],
            lfos: std::array::from_fn(|_| Drawn::default()),
            key: Drawn::of(&[Point::new(0.0, 0.0), Point::new(1.0, 1.0)]),
        }
    }
}

impl Own {
    pub fn to_bytes(&self) -> Vec<u8> {
        bytes::write(self)
    }
    /// What there is of it in `bytes`: a part that is damaged is as if it had
    /// never been made.
    pub fn from_bytes(bytes: &[u8]) -> Self {
        bytes::read(bytes)
    }
    /// The state of a processor, which may have none.
    pub fn of(state: Option<&[u8]>) -> Self {
        state.map_or_else(Self::default, Self::from_bytes)
    }
}

/// What makes a frame what it is: the two waves it is between, how far it is
/// from the first and how far the second is, and what is done between them.
type Made = (Wave, Wave, usize, usize, Between);

/// The levels of every frame that is in use, so that none is worked out twice.
#[derive(Default)]
struct Banks {
    cuts: HashMap<Made, Arc<Cut>>,
}

impl Banks {
    /// The bank of a table, from the frames there are already as far as those
    /// are the same. What was used is put in `used`.
    fn of(&mut self, table: &Table, used: &mut HashSet<Made>) -> Arc<Bank> {
        let plan = Plan::new(HARMONICS + 1);
        let cuts = (0..table.long).map(|at| {
            let (a, b, part, long) = table.between(at);
            let (a, b) = (a.wave.clone(), b.wave.clone());
            let made = self.cut(&plan, (a, b, part, long, table.between));
            let cut = Arc::clone(&self.cuts[&made]);
            used.insert(made);
            cut
        });
        Arc::new(Bank::of(&plan, cuts.collect()))
    }

    /// See that this frame is there.
    fn cut(&mut self, plan: &Plan, made: Made) -> Made {
        let (a, b, part, long, between) = made;
        let made = match part == 0 || between == Between::Step {
            true => (a.clone(), a, 0, 0, Between::Step),
            false => (a, b, part, long, between),
        };
        if self.cuts.contains_key(&made) {
            return made;
        }
        let new = match &made {
            (wave, _, 0, ..) => {
                Cut::new(&waves::harmonics(&wave.samples()), Loud::AsGiven, plan)
            }
            (a, b, part, long, between) => {
                let end = |w: &Wave| (w.clone(), w.clone(), 0, 0, Between::Step);
                let (a, b) = (self.cut(plan, end(a)), self.cut(plan, end(b)));
                let (a, b) = (&self.cuts[&a], &self.cuts[&b]);
                let part = *part as f32 / *long as f32;
                match between {
                    Between::Harmonics => {
                        let on_the_way = blend(a.partials(), b.partials(), part, *between);
                        Cut::new(&on_the_way, Loud::AsGiven, plan)
                    }
                    _ => Cut::mixed(a, b, part),
                }
            }
        };
        self.cuts.insert(made.clone(), Arc::new(new));
        made
    }
}

/// A table as it is played.
pub fn bank(table: &Table) -> Arc<Bank> {
    Banks::default().of(table, &mut HashSet::new())
}

/// Where a new state is left. See [`applause_plugin::Plugin::takes_state`].
pub(super) struct Keeper {
    inbox: Arc<Inbox<Handed>>,
    /// The levels there are, and how many frames each table had last.
    known: Mutex<(Banks, [usize; OSCS])>,
    /// Whether what waits is so unlike what was there before that it has to be
    /// quiet when it is taken in.
    jumps: AtomicBool,
}

impl Keeper {
    pub fn new(inbox: Arc<Inbox<Handed>>) -> Self {
        Self {
            inbox,
            known: Mutex::default(),
            jumps: AtomicBool::new(true),
        }
    }

    pub fn jumps(&self) -> bool {
        self.jumps.load(Ordering::Acquire)
    }
}

impl TakesState for Keeper {
    fn put_state(&self, state: Option<&[u8]>) {
        let own = Own::of(state);
        let mut known = self.known.lock().unwrap_or_else(|e| e.into_inner());
        let (banks, had) = &mut *known;
        let mut used = HashSet::new();
        let tables = own.tables.each_ref();
        let made = tables.map(|t| t.as_ref().map(|t| banks.of(t, &mut used)));
        banks.cuts.retain(|made, _| used.contains(made));
        let has = made.each_ref().map(|b| b.as_ref().map_or(0, |b| b.frames()));
        // What has not been taken yet may be a jump itself.
        let jumps = has != *had || (self.inbox.waits() && self.jumps());
        self.jumps.store(jumps, Ordering::Release);
        *had = has;
        self.inbox.put(Box::new(Handed {
            banks: made,
            curves: Curves {
                lfo: own.lfos.each_ref().map(Curve::new),
                key: Curve::new(&own.key),
            },
        }));
    }
}

#[cfg(test)]
mod tests;
