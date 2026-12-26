//! **Which slice is playing, and which is next**: the side of the processor
//! that looks at the clock.

use applause_plugin::SongPosition;

use super::beat::{Beats, Moved};
use super::grid::Slice;
use super::params::param as p;
use super::treat::Kind;
use super::{Coming, Glitch, LATE, TICK};
use crate::effects::common::db2lin;

/// How much before it was noticed a hit is taken to have begun, in samples.
const BEFORE: i64 = 64;

/// What is played between one hit's slice and the next: what is coming in.
fn rest(beat: f64) -> Slice {
    Slice {
        beat,
        beats: 4.0,
        kind: Kind::Nothing,
        amount: 0.0,
        key: 0,
    }
}

impl Glitch {
    /// Whether the grid cuts. What is held goes round on it whatever else
    /// begins a slice.
    fn on_grid(&self) -> bool {
        self.board.pick(p::BEGINS) != 1 || self.held.is_some()
    }

    /// The slice the song is in, and when it began.
    fn slice_now(&self) -> (Slice, i64) {
        let grid = self.grid();
        let beat = self.beats.beat_at(self.time);
        if !self.on_grid() {
            return (rest(beat), self.time);
        }
        // Half a sample on, for a place this sample is the nearest to.
        let near = 0.5 / self.beats.samples(1.0);
        let slice = grid.slice(grid.slice_at(beat + near));
        (slice, self.beats.time_of(slice.beat))
    }

    fn len(&self, beats: &Beats, slice: &Slice) -> i64 {
        (beats.time_of(slice.beat + slice.beats) - beats.time_of(slice.beat)).max(1)
    }

    /// The song is somewhere, or something is set, that may not be what the
    /// slice that is playing was made for. If another ought to be playing by
    /// now, and has been for no more than `late` samples, have that one. An
    /// amount that is another only counts if the `whole` of it is looked at: a
    /// knob being turned is not to begin a slice over and over.
    pub(super) fn settle(&mut self, late: i64, whole: bool) {
        let (slice, at) = self.slice_now();
        self.next = None;
        let into = self.time - at;
        if self.on_grid() && into <= late {
            let len = self.len(&self.beats, &slice);
            let (set, now) = (self.set_for(&slice, len), &self.now);
            let voice = &self.voices[self.cur];
            let same = !now.open
                && now.slice.kind == slice.kind
                && (now.at - at).abs() <= 1
                && (now.len - len).abs() <= 1
                && (!whole || now.slice.amount == slice.amount)
                && voice.same_tape(&set);
            if !same {
                let over = if self.asleep { 0 } else { self.smooth() };
                self.begin(slice, into, len, over, false);
            }
        } else if !self.on_grid() && late == i64::MAX {
            let bar = self.beats.samples(4.0) as i64;
            self.begin(slice, 0, bar, self.smooth(), true);
        }
        let grid = self.grid();
        let here = grid.place(self.beats.beat_at(self.time) + 0.5 / self.beats.samples(1.0));
        self.seek = Some(grid.after(here));
    }

    fn late(&self) -> i64 {
        (LATE * f64::from(self.rate)) as i64
    }

    /// The host says where the song is.
    pub(super) fn hear(&mut self, position: &SongPosition) {
        let moved = self.beats.hear(self.time, position);
        if moved == Moved::Jumped {
            let rate = f64::from(self.rate);
            self.moves.jump(position.sample as f64 / rate);
            self.ticked = self.time;
        }
        self.heard(moved);
    }

    /// Time goes on as it was, or not.
    pub(super) fn heard(&mut self, moved: Moved) {
        match moved {
            _ if self.asleep => {}
            Moved::On => {}
            Moved::Pace => self.settle(self.late(), true),
            Moved::Jumped => self.settle(i64::MAX, true),
        }
    }

    /// Every so often: what moves is moved, and the next cut is looked for.
    pub(super) fn tick(&mut self) {
        self.catch_up();
        let loud = std::mem::take(&mut self.loud);
        self.moves.follow(loud);
        self.hold();
        if std::mem::take(&mut self.turned) {
            self.settle(self.late(), false);
        }
        if self.board.pick(p::BEGINS) != 0 {
            self.hits(loud);
        }
        self.look();
        self.glide();
    }

    /// Move on what keeps a time of its own.
    pub(super) fn catch_up(&mut self) {
        let went = self.time - self.ticked;
        self.ticked = self.time;
        self.moves.go(went as f64 / f64::from(self.rate));
    }

    /// Take hold of the slice that is playing, or let go.
    fn hold(&mut self) {
        match (self.board.is(p::HOLD), self.held) {
            (true, None) => {
                let (mut first, mut len) = (self.now.first, self.now.len);
                if self.now.open {
                    let grid = self.grid();
                    let beat = self.beats.beat_at(self.time);
                    len = self.beats.samples(grid.division(grid.place(beat))) as i64;
                    first = self.past.end() - len;
                }
                self.held = Some((first, len.max(48)));
                self.turned |= self.now.open;
            }
            (false, Some(_)) => {
                self.held = None;
                self.turned = true;
            }
            _ => {}
        }
    }

    /// Begin a slice if something has been struck.
    fn hits(&mut self, loud: f32) {
        let threshold = db2lin(self.board.get(p::HIT));
        let struck = loud > threshold && loud > 2.0 * self.floor && self.time >= self.rest;
        // It rises to what is there at once and forgets it in a sixth of a
        // second.
        let fall = 1.0 - (-(TICK as f32) / (0.06 * self.rate)).exp();
        self.floor = match loud > self.floor {
            true => loud,
            false => self.floor + (loud - self.floor) * fall,
        };
        if !struck || self.held.is_some() {
            return;
        }
        self.rest = self.time + (0.04 * self.rate) as i64;
        let grid = self.grid();
        let place = grid.place(self.beats.beat_at(self.time - BEFORE));
        let slice = Slice {
            beat: self.beats.beat_at(self.time - BEFORE),
            beats: grid.division(place),
            ..grid.slice(place)
        };
        let len = self.len(&self.beats, &slice);
        self.begin(slice, BEFORE, len, self.smooth(), false);
        self.next = None;
    }

    /// Find the next cut, as far ahead as the fade into it may begin.
    fn look(&mut self) {
        if self.next.is_some() {
            return;
        }
        let far = self.time + self.smooth() + TICK + 1;
        if !self.on_grid() {
            // A slice that a hit began is over when it is over.
            let end = self.now.at + self.now.len;
            if !self.now.open && end <= far {
                let slice = rest(self.beats.beat_at(end));
                let bar = self.beats.samples(4.0) as i64;
                self.next = Some(self.coming(slice, end, 0, bar, true));
            }
            return;
        }
        let turn = self.beats.turn();
        let grid = self.grid();
        let mut at = match self.seek {
            Some(at) => at,
            None => grid.after(grid.place(self.beats.beat_at(self.time))),
        };
        let mut found = None;
        loop {
            let time = self.beats.time_of(grid.beat(at));
            if let Some((end, ..)) = turn.filter(|t| t.0 <= time) {
                // The song goes back before it gets there.
                if end <= far {
                    found = self.landing(end);
                }
                break;
            }
            if time > far {
                break;
            }
            let here = at;
            at = grid.after(at);
            if grid.begins(here) {
                let slice = grid.slice(here);
                let len = self.len(&self.beats, &slice);
                found = Some(self.coming(slice, time, 0, len, false));
                break;
            }
        }
        self.seek = Some(at);
        self.next = found;
    }

    /// What will be playing when the song has gone back to where it loops from,
    /// which it does at `end`.
    fn landing(&self, end: i64) -> Option<Coming> {
        let beats = self.beats.turned()?;
        let grid = self.grid_of(&beats);
        let beat = beats.beat_at(end);
        let slice = grid.slice(grid.slice_at(beat + 0.5 / beats.samples(1.0)));
        let into = end - beats.time_of(slice.beat);
        Some(self.coming(slice, end, into, self.len(&beats, &slice), false))
    }

    /// `slice`, faded in before `at`, but not before the one before it is half
    /// over.
    fn coming(&self, slice: Slice, at: i64, into: i64, len: i64, open: bool) -> Coming {
        let since = (at - self.now.at).max(0);
        let fade = self.smooth().min(since / 2).min(len / 4);
        Coming {
            slice,
            at,
            into,
            from: at - fade,
            len,
            open,
        }
    }
}
