//! **What is done with a note that comes in**: which voice it gets, what becomes
//! of the one that had it, and what a pedal holds.

use super::*;

impl WavetableSynth {
    pub(super) fn hear(&mut self, e: &NoteEvent) {
        match *e {
            NoteEvent::On {
                pitch, velocity, ..
            } => {
                self.press(pitch);
                let from = self.slurs.arrives(pitch);
                if !from.is_some_and(|from| self.slur(from, pitch)) {
                    self.strike(pitch, velocity);
                }
            }
            NoteEvent::Off { pitch, .. } => {
                self.lift(pitch);
                if !self.slurs.leaves(pitch) {
                    self.let_go(pitch);
                }
            }
            NoteEvent::Slur { .. } => self.slurs.hear(e),
            NoteEvent::PitchBend { value, .. } => self.bend = f32::from(value) / 8192.0,
            NoteEvent::Cc {
                controller: 1,
                value,
                ..
            } => self.wheel = f32::from(value) / 127.0,
            NoteEvent::Cc {
                controller: 64,
                value,
                ..
            } => {
                let was = std::mem::replace(&mut self.pedal, value >= 64);
                if was && !self.pedal {
                    for v in self.voices.iter_mut().filter(|v| !v.held) {
                        v.release(&self.set);
                    }
                }
            }
            // All sound off, all notes off: what a keyboard's panic button
            // sends.
            NoteEvent::Cc {
                controller: 120 | 123,
                ..
            } => self.all_notes_off(),
            NoteEvent::ChannelPressure { value, .. } => {
                self.pressure = f32::from(value) / 127.0;
            }
            NoteEvent::Expression {
                pitch,
                which,
                value,
                ..
            } => {
                let here = |v: &&mut Voice| v.held && v.pitch == pitch && v.sounding();
                let newest = self.voices.iter_mut().filter(here).max_by_key(|v| v.age);
                if let Some(v) = newest {
                    match which {
                        NoteExpr::Tuning => v.tune = value,
                        NoteExpr::Modulation => v.modulation = value.clamp(0.0, 1.0),
                        NoteExpr::Pressure => v.pressure = value.clamp(0.0, 1.0),
                    }
                }
            }
            _ => {}
        }
    }

    pub(super) fn press(&mut self, pitch: u8) {
        self.lift(pitch);
        if self.down_keys == self.keys.len() {
            self.keys.copy_within(1.., 0);
            self.down_keys -= 1;
        }
        self.keys[self.down_keys] = pitch;
        self.down_keys += 1;
    }

    pub(super) fn lift(&mut self, pitch: u8) {
        let down = &self.keys[..self.down_keys];
        if let Some(k) = down.iter().position(|k| *k == pitch) {
            self.keys.copy_within(k + 1..self.down_keys, k);
            self.down_keys -= 1;
        }
    }

    pub(super) fn strike(&mut self, pitch: u8, velocity: f32) {
        self.clock += 1;
        self.count = self.count.wrapping_add(1);
        if std::mem::take(&mut self.stale) {
            self.refresh();
        }
        let legato = self.knob(params::PLAY) >= 2.0;
        if self.one_at_a_time() {
            for v in &mut self.voices[1..VOICES] {
                v.release(&self.set);
            }
            let v = &mut self.voices[0];
            if v.sounding() {
                // Tied to the last one only while that one's key is down.
                let tied = v.held && self.down_keys > 1;
                v.age = self.clock;
                let strike = !(legato && tied);
                if strike {
                    // A string is struck by being at its beginning.
                    for (strand, was) in self.strands[0].iter_mut().zip(&v.was) {
                        if was.0 == Module::Pluck {
                            strand.keeps[6] = Default::default();
                        }
                    }
                }
                v.go_to(&self.set, pitch, velocity, strike, tied || !legato);
                (self.newest, self.last_tone) = (0, Some(pitch.into()));
                return;
            }
        }
        // One with nothing to do; or the one let go of longest ago; or the
        // oldest.
        let worth = |v: &Voice| match v.life {
            // Any one of these is as good as another: the first, so that a song
            // played again puts its notes where they were.
            Life::Over => (0, 0),
            Life::Ringing => (1, v.age),
            _ if v.let_go => (2, v.age),
            _ => (3, v.age),
        };
        let voices = self.voices[..self.most()].iter().enumerate();
        let slot = voices.min_by_key(|(_, v)| worth(v)).map_or(0, |(k, _)| k);
        let glides = self.set.glide > 0.0 && !legato;
        // Where a slide has got to, if the last note was still on its way.
        let from = self.last_tone.filter(|_| glides);
        let from = from.map(|to| match self.voices[self.newest].sounding() {
            true => self.voices[self.newest].tone,
            false => to,
        });
        if self.voices[slot].life != Life::Over {
            self.cut_off(slot);
        }
        self.voices[slot].age = self.clock;
        self.begin(slot, (pitch, velocity), from);
        (self.newest, self.last_tone) = (slot, Some(pitch.into()));
    }

    /// Make room in `slot`: what is in it goes on for a moment somewhere else.
    pub(super) fn cut_off(&mut self, slot: usize) {
        let places = self.voices[VOICES..].iter().enumerate();
        let to = places.min_by_key(|(_, v)| match v.life {
            Life::Over => (0, 0),
            _ => (1, v.age),
        });
        let to = VOICES + to.map_or(0, |(k, _)| k);
        self.clear(to);
        self.voices[to] = self.voices[slot];
        self.notes[to] = self.notes[slot];
        self.strands[to] = self.strands[slot];
        self.maker.moved(slot, to);
        self.patch.moved(slot, to);
        self.voices[to].cut();
        // What it had it has taken with it.
        let left = &mut self.voices[slot];
        left.was = Default::default();
        left.channels = Default::default();
    }

    /// Begin a note here and now, and work out what is left of this tick for it.
    pub(super) fn begin(&mut self, slot: usize, note: (u8, f32), from: Option<f32>) {
        let (at, n) = (self.at * self.times, self.tick * self.times);
        let count = self.count;
        self.clear(slot);
        self.maker.forget(slot);
        self.patch.begin(slot, &self.set.graph, &self.set.levels);
        {
            let voice = &mut self.voices[slot];
            let to = &mut self.notes[slot];
            let (set, hands, curves) = (&*self.set, &self.hands, &self.handed.curves);
            #[inline(always)]
            #[allow(clippy::too_many_arguments)]
            fn start<E: Eight>(
                voice: &mut Voice,
                to: &mut Notes,
                set: &Set,
                hands: &Hands,
                curves: &Curves,
                note: (u8, f32),
                from: Option<f32>,
                count: u32,
                at: usize,
                n: usize,
            ) {
                voice.start::<E>(to, (set, hands, curves), note, from, count, at, n);
            }
            on_path!(
                self.path,
                start(
                    voice: &mut Voice,
                    to: &mut Notes,
                    set: &Set,
                    hands: &Hands,
                    curves: &Curves,
                    note: (u8, f32),
                    from: Option<f32>,
                    count: u32,
                    at: usize,
                    n: usize,
                )
            );
        }
        self.voices[slot].strew_under(&mut self.strands[slot]);
        self.fit(slot);
        self.sound(&[slot as u8], at, n, false);
        self.awake = true;
        self.rack.wake();
    }

    /// Go on to `pitch` with the voice that has `from`, as one key after another
    /// does in legato. Whether there was one.
    pub(super) fn slur(&mut self, from: u8, pitch: u8) -> bool {
        if std::mem::take(&mut self.stale) {
            self.refresh();
        }
        let has = |v: &(usize, &mut Voice)| v.1.held && v.1.pitch == from && v.1.sounding();
        let all = self.voices[..VOICES].iter_mut().enumerate();
        let Some((slot, v)) = all.filter(has).min_by_key(|(_, v)| v.age) else {
            return false;
        };
        self.clock += 1;
        v.age = self.clock;
        v.settle();
        v.go_to(&self.set, pitch, v.velocity, false, true);
        (self.newest, self.last_tone) = (slot, Some(pitch.into()));
        true
    }

    pub(super) fn let_go(&mut self, pitch: u8) {
        let first = &self.voices[0];
        if self.one_at_a_time() && self.down_keys > 0 && first.pitch == pitch {
            // Back to the key that was down before it.
            let back = self.keys[self.down_keys - 1];
            if first.sounding() && first.held {
                let v = &mut self.voices[0];
                v.go_to(&self.set, back, v.velocity, false, true);
                self.last_tone = Some(back.into());
                return;
            }
        }
        for v in &mut self.voices[..VOICES] {
            if v.pitch == pitch && v.held {
                v.held = false;
                if !self.pedal {
                    v.release(&self.set);
                }
            }
        }
    }
}
