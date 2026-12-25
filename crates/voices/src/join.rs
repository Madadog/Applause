//! **Pieces of recordings, joined up as they are sung.**
//!
//! A [`Unit`] is a stretch of a recording that holds one sound and the way into
//! it from the one before. Where the two meet is marked, and everything is hung
//! from that: the meeting point falls where the new sound begins, what is before
//! it is heard before, and the steady part after it is drawn out until the next
//! unit takes over, which it does as much before its own meeting point as it
//! has to say. From one to the next is a crossfade between two voices in step
//! ([`crate::grains`]).
//!
//! That is enough for the syllables of a Japanese singer and for the half-sounds
//! of a speaking machine. What differs is which unit is wanted, and that is
//! asked of whoever [`Chooses`].

use std::sync::Arc;

use applause_speech::{voice::OWN, Body, Kind, Now, Phone, Phoneme, Speaks};

use crate::grains::{Grains, Layer, AHEAD};
use crate::shelf::{Held, Shelf};
use crate::sound::Sound;

/// Where a sound is in a recording. Places are in seconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Unit {
    /// Its recording, as the [`Shelf`] knows it.
    pub sound: u64,
    pub from: f32,
    /// Where the sound it is for begins.
    pub meet: f32,
    /// Up to here it is played as it is; after it, it may be drawn out.
    pub fixed: f32,
    /// Where it ends; below zero, so far before the end of the recording.
    pub to: f32,
    /// How long it and the one before are heard together.
    pub overlap: f32,
}

/// Which unit, and how much of what comes before its meeting point it speaks
/// for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Pick {
    pub unit: u32,
    /// So many sounds before the meeting point are nobody else's: the consonant
    /// of a syllable.
    pub whole: usize,
    /// And it reaches into the one before that as far as it can.
    pub reaches: bool,
}

/// Somebody who knows a voice's units.
pub(crate) trait Chooses: Send + Sync {
    /// The unit that meets the beginning of sound `j` of `phones`, which may be
    /// the end of them all. `before` is the last sound of the line before, if
    /// this was sung on from it.
    fn pick(
        &self,
        phones: &[Phone],
        j: usize,
        before: Option<Phoneme>,
        register: usize,
    ) -> Option<Pick>;

    /// For a vowel that is two, the unit of the second, if the first does not
    /// hold them both.
    fn second(&self, _: Phoneme, _register: usize) -> Option<u32> {
        None
    }

    fn unit(&self, index: u32) -> &Unit;

    /// Which of its sets of recordings to use at this pitch.
    fn register(&self, _hz: f32) -> usize {
        0
    }

    fn rate(&self) -> f32;

    fn recordings(&self) -> &Arc<Shelf<Sound>>;
}

/// One unit sounding.
struct Playing {
    unit: u32,
    /// Which sound of which line it meets, to tell one use of it from another.
    serial: u32,
    meets: usize,
    sound: Option<Held<Sound>>,
    /// Where in it, in samples, and which way a held one is walking.
    at: f32,
    back: bool,
    gain: f32,
    /// What is added to the gain each second.
    fade: f32,
}

/// What the second half of a vowel is said to meet.
const SECOND: usize = usize::MAX;

/// The most that are heard at once: the ones before are still dying away when a
/// short sound is over.
const AT_ONCE: usize = 4;

pub(crate) struct Joiner<C> {
    voice: Arc<C>,
    grains: Grains,
    playing: [Option<Playing>; AT_ONCE],
    /// Where the line was last time, for seeing that a new one has begun.
    key: u64,
    was: (usize, f32),
    serial: u32,
    /// The last sound of it, and of the one before it.
    last: Option<Phoneme>,
    before: Option<Phoneme>,
    register: usize,
}

impl<C: Chooses> Joiner<C> {
    pub fn new(voice: Arc<C>) -> Self {
        Self {
            voice,
            grains: Grains::default(),
            playing: [const { None }; AT_ONCE],
            key: 0,
            was: (0, 0.0),
            serial: 0,
            last: None,
            before: None,
            register: 0,
        }
    }

    /// What should be sounding: a unit and where in it, in seconds, if that is
    /// decided by where the line is and not by where the unit has got to.
    fn wanted(
        &self,
        phones: &[Phone],
        at: usize,
        into: f32,
        left: f32,
    ) -> Option<(Pick, usize, Option<f32>)> {
        let here = &phones[at];
        let long = if left.is_finite() {
            into + left
        } else {
            f32::INFINITY
        };
        let pick = |j| self.voice.pick(phones, j, self.before, self.register);
        let now = pick(at);
        // The furthest one that has something to say already.
        for j in (at + 1..=(at + 3).min(phones.len())).rev() {
            let Some(next) = pick(j) else { continue };
            let own = j - next.whole.min(j);
            let unit = self.voice.unit(next.unit);
            let natural = (unit.meet - unit.from).max(0.0);
            // From now, and from the beginning of the first sound that is
            // wholly its own, to where it meets.
            let between: f32 = phones[(at + 1).min(j)..j].iter().map(|p| p.long).sum();
            let until = left + between;
            if own <= at {
                let span = long + between;
                let first = phones[own].what.kind();
                let drawn = matches!(first, Kind::Fricative | Kind::Nasal | Kind::Glide);
                let place = match until.is_finite() {
                    // Longer than there is of it: a stop waits with the mouth
                    // shut, anything else is drawn out.
                    true if span > natural && drawn => unit.meet - until * natural / span,
                    true => unit.meet - until,
                    false => unit.from + natural * 0.5,
                };
                return Some((next, j, Some(place.max(unit.from))));
            }
            if next.reaches && own == at + 1 && until.is_finite() {
                let own_part: f32 = phones[own..j].iter().map(|p| p.long).sum();
                let reach = (natural - own_part).max(0.0);
                // It and what is sounding share the sound between them, if
                // there is not room for both.
                let tail = now.map_or(0.0, |n| {
                    let u = self.voice.unit(n.unit);
                    if u.to > 0.0 {
                        (u.to - u.meet).max(0.0)
                    } else {
                        0.05
                    }
                });
                let share = if here.what.is_vowel() { 0.6 } else { 0.5 };
                let most = match tail + reach > long {
                    true => long * (reach / (tail + reach).max(1e-6)).min(share),
                    false => reach,
                };
                if left <= most && most > 0.0 {
                    let into_reach = left * reach / most;
                    return Some((next, j, Some(unit.meet - own_part - into_reach)));
                }
            }
        }
        let second = self.voice.second(here.what, self.register);
        if let Some(unit) = second.filter(|_| left < (long * 0.45).min(0.16)) {
            let pick = Pick {
                unit,
                whole: 0,
                reaches: false,
            };
            return Some((pick, SECOND, None));
        }
        now.map(|p| (p, at, None))
    }

    fn start(&mut self, pick: Pick, meets: usize, place: f32) {
        let voice = self.voice.clone();
        let unit = voice.unit(pick.unit);
        let sound = voice.recordings().borrow(unit.sound);
        let rate = voice.rate();
        let heard = self.playing.iter().flatten().any(|p| p.gain > 0.0);
        let fade = match heard {
            true => unit.overlap.clamp(0.008, 0.08),
            false => 0.004,
        };
        for p in self.playing.iter_mut().flatten() {
            p.fade = p.fade.min(-1.0 / fade);
        }
        let new = Playing {
            unit: pick.unit,
            serial: self.serial,
            meets,
            sound,
            at: place * rate,
            back: false,
            gain: 0.0,
            fade: 1.0 / fade,
        };
        let quietest = (0..AT_ONCE)
            .min_by(|&a, &b| {
                let gain = |i: usize| self.playing[i].as_ref().map_or(-1.0, |p| p.gain);
                gain(a).total_cmp(&gain(b))
            })
            .unwrap_or(0);
        self.playing[quietest] = Some(new);
    }

    /// Nothing is wanted any more: what sounds dies away.
    fn stop(&mut self) {
        for p in self.playing.iter_mut().flatten() {
            p.fade = p.fade.min(-1.0 / 0.04);
        }
    }
}

impl<C: Chooses> Speaks for Joiner<C> {
    fn rate(&self, _: &Body, _: &[f32; OWN]) -> f32 {
        self.voice.rate()
    }

    fn begin(&mut self) {
        self.grains.clear();
        self.playing = [const { None }; AT_ONCE];
        (self.last, self.before) = (None, None);
        self.key = 0;
        self.serial = self.serial.wrapping_add(1);
        self.register = usize::MAX;
    }

    fn speak(&mut self, now: &Now<'_>, out: &mut [f32]) {
        let rate = self.voice.rate();
        let seconds = out.len() as f32 / rate;
        let again = now.at < self.was.0 || now.at == self.was.0 && now.into + 1e-4 < self.was.1;
        if now.key != self.key || again {
            self.before = if now.joined { self.last } else { None };
            self.serial = self.serial.wrapping_add(1);
            self.key = now.key;
            self.register = self.voice.register(now.hz[0]);
        }
        self.was = (now.at, now.into);
        let spoken = now.phones.iter().rev().find(|p| !p.what.is_pause());
        self.last = spoken.map(|p| p.what);

        // What is asked for now is heard `AHEAD` later.
        let (mut at, mut into, mut left) = (now.at, now.into + AHEAD, now.left - AHEAD);
        while left < 0.0 && at + 1 < now.phones.len() {
            at += 1;
            into = -left;
            left += now.phones[at].long;
        }
        let wanted = match left > -0.5 * AHEAD {
            true => self.wanted(now.phones, at, into, left.max(0.0)),
            false => None,
        };
        let serial = self.serial;
        let same = |p: &&mut Playing, pick: &Pick, meets| {
            p.unit == pick.unit && p.serial == serial && p.meets == meets
        };
        // Where it is told to be at the end of these samples, if it is told.
        let mut told = None;
        match wanted {
            None => self.stop(),
            Some((pick, meets, place)) => {
                let unit = *self.voice.unit(pick.unit);
                let found = self
                    .playing
                    .iter_mut()
                    .flatten()
                    .any(|p| same(&p, &pick, meets));
                if !found {
                    let place = place.unwrap_or(match meets {
                        SECOND => unit.meet,
                        _ => unit.meet + into,
                    });
                    self.start(pick, meets, place);
                }
                told = Some((pick, meets, place.map(|p| p + seconds)));
            }
        }

        let mut layers = [const { None }; AT_ONCE];
        for (p, layer) in self.playing.iter_mut().zip(&mut layers) {
            let Some(p) = p else { continue };
            let unit = self.voice.unit(p.unit);
            if p.sound.is_none() {
                p.sound = self.voice.recordings().borrow(unit.sound);
            }
            let Some(sound) = &p.sound else { continue };
            let end = match unit.to > 0.0 {
                true => unit.to * rate,
                false => sound.samples.len() as f32 + unit.to * rate,
            };
            let (from, fixed) = (p.at, (unit.fixed * rate).min(end));
            let n = out.len() as f32;
            let current = told.filter(|(pick, meets, _)| same(&p, pick, *meets));
            p.at = match current {
                Some((_, _, Some(place))) => place * rate,
                // Past its meeting point: as it is, and then as slowly as it
                // has to be to last.
                Some(_) if from >= fixed => {
                    let (lo, hi) = (fixed + 0.15 * (end - fixed), end - 0.1 * (end - fixed));
                    let speed = match left.is_finite() {
                        true => ((end - from) / (left * rate).max(n)).clamp(0.0, 1.0),
                        false => 0.25,
                    };
                    if from >= hi {
                        p.back = true;
                    } else if from <= lo {
                        p.back = false;
                    }
                    match p.back {
                        true => from - 0.25 * n,
                        false => from + speed * n,
                    }
                }
                _ => (from + n).min(end),
            };
            let gain = p.gain;
            p.gain = (gain + p.fade * seconds).clamp(0.0, 1.0);
            *layer = Some(Layer {
                sound,
                at: [from, p.at],
                gain: [gain, p.gain],
            });
        }
        self.grains.run(&layers, rate, now.hz, &now.body, out);
        for p in &mut self.playing {
            if p.as_ref().is_some_and(|p| p.fade < 0.0 && p.gain <= 0.0) {
                *p = None;
            }
        }
    }
}
