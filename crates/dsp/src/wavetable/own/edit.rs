//! **What is done to a table as a whole**, or to a run of its frames: put in,
//! taken out, moved, spread, and the same thing done to each. A wave is never
//! changed where it is; there is a new one in its place, and everything that is
//! as it was is shared.

use crate::wavetable::table::basics;
use crate::wavetable::tables;

use super::{waves, Between, Key, Table, Wave, FRAMES};

impl Table {
    /// Frame `at` is this from now on.
    pub fn set(&mut self, at: usize, wave: Wave) {
        let at = at.min(self.long - 1);
        match self.key_at(at) {
            Some(k) => self.keys[k].wave = wave,
            None => {
                self.keys.push(Key { at, wave });
                self.keys.sort_by_key(|k| k.at);
            }
        }
    }

    /// One more frame after `at`: this one, or the same again. What comes later
    /// moves up. Nothing if there are as many as there can be.
    pub fn insert(&mut self, at: usize, wave: Option<Wave>) -> bool {
        if self.long >= FRAMES {
            return false;
        }
        let at = at.min(self.long - 1);
        let wave = wave.unwrap_or_else(|| Wave::of(&self.wave(at)));
        for k in self.keys.iter_mut().filter(|k| k.at > at) {
            k.at += 1;
        }
        self.long += 1;
        self.set(at + 1, wave);
        true
    }

    /// Frame `at` is gone, and what comes later moves down. The last there is
    /// stays.
    pub fn remove(&mut self, at: usize) -> bool {
        if self.long <= 1 || at >= self.long {
            return false;
        }
        if self.keys.len() == 1 && self.keys[0].at == at {
            // What was made is all there is, and stays where it can.
            self.long -= 1;
            self.keys[0].at = at.min(self.long - 1);
            return true;
        }
        self.keys.retain(|k| k.at != at);
        for k in self.keys.iter_mut().filter(|k| k.at > at) {
            k.at -= 1;
        }
        self.long -= 1;
        true
    }

    /// Frame `from` is at `to` now, and those between have made room.
    pub fn shift(&mut self, from: usize, to: usize) -> bool {
        let to = to.min(self.long - 1);
        if from == to || from >= self.long {
            return false;
        }
        let wave = self.key_at(from).map(|k| self.keys.remove(k).wave);
        for k in &mut self.keys {
            match k.at {
                at if at > from && at <= to => k.at -= 1,
                at if at < from && at >= to => k.at += 1,
                _ => {}
            }
        }
        if let Some(wave) = wave {
            self.set(to, wave);
        }
        true
    }

    /// Nobody made frame `at`: it is what comes between the others. The last
    /// that was made stays.
    pub fn free(&mut self, at: usize) -> bool {
        let there = self.key_at(at).filter(|_| self.keys.len() > 1);
        there.map(|k| self.keys.remove(k)).is_some()
    }

    /// Every frame is one that was made.
    pub fn fix(&mut self) {
        let all: Vec<Wave> = (0..self.long)
            .map(|at| match self.key_at(at) {
                Some(k) => self.keys[k].wave.clone(),
                None => Wave::of(&self.wave(at)),
            })
            .collect();
        let keys = all.into_iter().enumerate();
        self.keys = keys.map(|(at, wave)| Key { at, wave }).collect();
    }

    /// `long` frames, what there is being spread over them. Where there is no
    /// longer room for all, those that are nearest stay.
    pub fn spread(&mut self, long: usize) {
        let long = long.clamp(1, FRAMES);
        let (was, now) = ((self.long - 1).max(1) as f32, (long - 1) as f32);
        for k in &mut self.keys {
            k.at = (k.at as f32 / was * now).round() as usize;
        }
        self.long = long;
        self.mend();
    }

    /// More or fewer at the end.
    pub fn cut(&mut self, long: usize) {
        self.long = long.clamp(1, FRAMES);
        self.mend();
    }

    /// Do `what` to the frames that were made from `first` to `last`; `what` is
    /// told how far through the table each is, 0 to 1.
    pub fn each(&mut self, first: usize, last: usize, what: impl Fn(&mut Vec<f32>, f32)) {
        let far = (self.long - 1).max(1) as f32;
        for k in &mut self.keys {
            if (first..=last).contains(&k.at) {
                let mut wave = k.wave.samples();
                what(&mut wave, k.at as f32 / far);
                k.wave = Wave::of(&wave);
            }
        }
    }

    /// Backwards.
    pub fn turn_round(&mut self) {
        for k in &mut self.keys {
            k.at = self.long - 1 - k.at;
        }
        self.keys.reverse();
    }

    /// All of it as loud as can be, each frame by as much as the others.
    pub fn as_loud_as_can_be(&mut self) {
        let most = |k: &Key| waves::highest(&k.wave.samples());
        let most = self.keys.iter().map(most).fold(0.0, f32::max);
        if most > 1e-6 {
            let all = self.long;
            self.each(0, all, |w, _| w.iter_mut().for_each(|x| *x /= most));
        }
    }

    /// From one of the tables it comes with, to go on from: as many of its
    /// frames as there are. The oscillator's own is what one plays that has none:
    /// a sine, a triangle and a saw.
    pub fn from_built_in(n: usize) -> Self {
        let bank = tables::bank(n).unwrap_or_else(basics);
        let of = |f: usize| {
            let mut wave = waves::from_harmonics(bank.partials(f));
            waves::fit(&mut wave);
            Wave::of(&wave)
        };
        let name = match n {
            tables::OWN => "My own",
            n => tables::LIST[n].name,
        };
        let mut new = Self::new(name, (0..bank.frames().min(FRAMES)).map(of).collect());
        new.between = Between::Fade;
        new
    }
}
