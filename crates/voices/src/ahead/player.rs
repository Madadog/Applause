//! Playing a [`Take`] back, following the note.

use std::sync::Arc;

use applause_speech::{voice::OWN, Body, Now, Speaks};

use super::{key, About, Take};
use crate::grains::{Grains, Layer, AHEAD};
use crate::shelf::{Held, Shelf};

/// So much of a sound, at either end, is heard as it is when the sound is drawn
/// out: the going in and the going on.
const EDGE: f32 = 0.06;

pub(crate) struct Player {
    about: Arc<About>,
    takes: Arc<Shelf<Take>>,
    grains: Grains,
    now: Option<Playing>,
    last: Option<Playing>,
    /// The line it is at, the one before, and where it was in it.
    line: u64,
    before: Option<u64>,
    was: (usize, f32),
}

#[derive(Clone)]
struct Playing {
    take: Held<Take>,
    /// Which of its sounds.
    sound: usize,
    /// How many of the instrument's sounds are not in it: sung on from another
    /// line, the last of that is there once more.
    skip: usize,
    /// Where in the recording, in samples, and which way a held sound walks.
    at: f32,
    back: bool,
    gain: f32,
}

impl Player {
    pub fn new(about: Arc<About>, takes: Arc<Shelf<Take>>) -> Self {
        Self {
            about,
            takes,
            grains: Grains::default(),
            now: None,
            last: None,
            line: 0,
            before: None,
            was: (0, 0.0),
        }
    }
}

impl Speaks for Player {
    fn rate(&self, _: &Body, _: &[f32; OWN]) -> f32 {
        self.about.rate
    }

    fn begin(&mut self) {
        self.grains.clear();
        (self.now, self.last) = (None, None);
        (self.line, self.before) = (0, None);
    }

    fn speak(&mut self, now: &Now<'_>, out: &mut [f32]) {
        let rate = self.about.rate;
        let n = out.len() as f32;
        let seconds = n / rate;
        let again = now.at < self.was.0 || now.at == self.was.0 && now.into + 1e-4 < self.was.1;
        let new = now.key != self.line || again;
        if new {
            self.before = (now.joined && self.line != 0).then_some(self.line);
            self.line = now.key;
            if let Some(old) = self.now.take() {
                self.last = Some(old);
            }
        }
        self.was = (now.at, now.into);

        let (mut at, mut into, mut left) = (now.at, now.into + AHEAD, now.left - AHEAD);
        while left < 0.0 && at + 1 < now.phones.len() {
            at += 1;
            into = -left;
            left += now.phones[at].long;
        }
        if self.now.is_none() {
            // As it was planned; or else as it is sung somewhere else, which is
            // what there is when somebody begins in the middle.
            let whole = key(self.line, self.before);
            let take = self.takes.borrow(whole);
            let take = take.or_else(|| self.takes.borrow(key(self.line, None)));
            let skips = usize::from(now.joined);
            let fits = |t: &Held<Take>| {
                let more = now.phones.len().checked_sub(t.sounds.len());
                // The silence after a line has that line's name.
                more.is_some_and(|m| m <= skips && at >= m) && !now.phones[at].what.is_pause()
            };
            if let Some(take) = take.filter(fits) {
                let skip = now.phones.len() - take.sounds.len();
                let [from, to] = take.sounds[at - skip];
                let place = (from + into * rate).min(to);
                // Cut from the same cloth as the one before, it goes straight
                // on.
                let one = |l: &mut Playing| {
                    Arc::ptr_eq(&l.take.sound, &take.sound) && (l.at - place).abs() < 0.03 * rate
                };
                let gain = self.last.take_if(one).map_or(0.0, |l| l.gain);
                self.now = Some(Playing {
                    take,
                    sound: at - skip,
                    skip,
                    at: place,
                    back: false,
                    gain,
                });
            }
        }

        // Where there was nothing after a sound before the next one, over it.
        let moved = |p: &&mut Playing| !now.free && p.sound + p.skip != at;
        if let Some(p) = self.now.as_mut().filter(moved) {
            let sound = at.saturating_sub(p.skip).min(p.take.sounds.len() - 1);
            let from = p.take.sounds[sound][0];
            if from - p.at > 0.02 * rate {
                self.last = Some(p.clone());
                (p.at, p.gain) = (from, 0.0);
            }
            (p.sound, p.back) = (sound, false);
        }

        let mut hz = now.hz;
        let mut layers = [None, None];
        if let Some(p) = &mut self.now {
            let from = p.at;
            p.at = match now.free {
                // As it was said, a little faster or slower if the time is not
                // quite the same.
                true => {
                    let rest: f32 = now.phones[at + 1..].iter().map(|p| p.long).sum();
                    let end = p.take.sounds[p.take.sounds.len() - 1][1];
                    let speed = (end - from) / ((left.max(0.0) + rest) * rate).max(n);
                    from + n * speed.clamp(0.7, 1.4)
                }
                false => p.walk(p.take.sounds[p.sound], left, rate, n),
            };
            let own = now.own[self.about.own_melody].clamp(0.0, 1.0);
            let home = p.take.hz;
            if now.free && own > 0.0 && home > 0.0 {
                let planned = crate::play::tune(now.melody, now.at as f32 + now.through());
                let its = p.take.sound.pitch_at(p.at).unwrap_or(home) / home;
                let by = (its / 2f32.powf(planned / 12.0)).powf(own);
                hz = hz.map(|h| h * by);
            }
            let gain = p.gain;
            p.gain = (gain + seconds / 0.01).min(1.0);
            layers[0] = Some(Layer {
                sound: &p.take.sound,
                at: [from, p.at],
                gain: [gain, p.gain],
            });
        }
        if let Some(p) = &mut self.last {
            let (from, gain) = (p.at, p.gain);
            p.at += n;
            p.gain = (gain - seconds / 0.025).max(0.0);
            layers[1] = Some(Layer {
                sound: &p.take.sound,
                at: [from, p.at],
                gain: [gain, p.gain],
            });
        }
        self.grains.run(&layers, rate, hz, &now.body, out);
        self.last.take_if(|p| p.gain <= 0.0);
    }
}

impl Playing {
    /// Where to be `n` samples on, in a sound that is from `a` to `b` in the
    /// recording and has `left` seconds still to go: its ends at their own
    /// speed, and what is between them drawn out.
    fn walk(&mut self, [a, b]: [f32; 2], left: f32, rate: f32, n: f32) -> f32 {
        let edge = (EDGE * rate).min((b - a) * 0.3);
        let left = left * rate;
        let here = self.at;
        if left.is_finite() && (left <= edge || here >= b - edge || here < a + edge) {
            // Never slower than it was said, unless there is no more of it.
            let needed = (b - here) / left.max(n);
            let speed = if here < a + edge {
                needed.max(1.0)
            } else {
                needed
            };
            return here + n * speed.clamp(0.0, 3.0);
        }
        let (lo, hi) = (a + edge, b - edge);
        if left.is_finite() {
            let speed = (hi - here) / (left - edge).max(n);
            return here + speed.clamp(-0.5, 3.0) * n;
        }
        if here < lo {
            return here + n;
        }
        // Nobody knows how long: up and down the middle of it.
        if here >= a + 0.7 * (b - a) || here >= hi {
            self.back = true;
        } else if here <= lo + 0.1 * (b - a) {
            self.back = false;
        }
        here + if self.back { -0.3 * n } else { 0.3 * n }
    }
}
