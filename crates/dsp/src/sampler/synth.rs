//! **The instrument**: which zones a key sets off, which notes make way for
//! them, the wheels and the pedal, and what an editor is shown ([`watch`]).

use std::sync::Arc;

use applause_plugin::{NoteEvent, NoteExpr, Outs, OUTS, ParamInfo, Plugin, PluginKind, Slurs, SongPosition, TakesState, Watch};

use super::kernel;
use super::made;
use super::params::{self, param as p, Values, SMOOTH};
use super::play::{Built, Desk, Ready};
use super::voice::{Begin, Now, Setup, Voice};
use crate::effects::common::{db2lin, Glide};

/// The most notes there are at once: each zone under a key is one.
pub const VOICES: usize = 64;

/// And as many again as can be fading away under the ones that took their
/// place.
const SPARE: usize = 32;

/// What an editor is told, in order.
pub mod watch {
    /// How many voices are sounding.
    pub const VOICES: usize = 0;
    /// Which keys are down, or sounding: six numbers of 24 keys each, the
    /// lowest key the lowest bit.
    pub const KEYS: usize = 1;
    /// The filter's cutoff in the newest note.
    pub const CUTOFF: usize = 7;
    /// The newest [`HEADS`] notes: for each, which zone, how far through its
    /// recording from 0 to 1, how loud, and whether its key is down. A zone of
    /// −1 is no note.
    pub const HEADS_AT: usize = 8;
    pub const HEADS: usize = 12;
    /// Where everything stands in the newest note that can move something else,
    /// in the order of [`Source`](crate::sampler::matrix::Source).
    pub const SOURCES: usize = HEADS_AT + HEADS * 4;
    pub const WIDTH: usize = SOURCES + crate::sampler::matrix::Source::COUNT;
}

/// How often the editor is told, in samples.
const TELL_EVERY: usize = 512;

/// Samples between two places of a knob on its way.
const TURN: usize = 32;

pub struct Sampler {
    /// Where the knobs are put, and where they have got to.
    to: Values,
    values: Values,
    turning: [Glide; SMOOTH.len()],
    moving: bool,
    stale: bool,
    setup: Setup,
    tempo: f32,
    rate: f32,
    wide: bool,
    voices: Vec<Voice>,
    desk: Arc<Desk>,
    built: Box<Built>,
    /// What each of the built-in sounds is played from.
    made: Vec<Built>,
    watch: Arc<Watch>,
    since_told: usize,
    wheel: f32,
    pressure: f32,
    bend: f32,
    pedal: bool,
    slurs: Slurs,
    /// The keys down, oldest first, for one voice playing the newest, and how
    /// hard each was struck.
    keys: [(u8, f32); 16],
    down: usize,
    /// How hard each key was last struck, for what it plays when it comes up.
    struck: [f32; 128],
    /// The last note begun, in semitones, for a glide to start from.
    last: Option<f32>,
    born: u64,
    seed: u32,
    volume: Glide,
    pan: Glide,
    old: OldMachine,
    old_outs: [OldMachine; OUTS],
}

/// The first of its chances.
const SEED: u32 = 0x1234_5678;

impl Default for Sampler {
    fn default() -> Self {
        Self::new()
    }
}

/// A coarser machine: fewer steps up and down, and along.
#[derive(Clone, Copy, Debug, Default)]
struct OldMachine {
    /// How far through a sample of the old rate it is.
    part: f32,
    held: [f32; 2],
}

impl OldMachine {
    fn run(&mut self, values: &Values, rate: f32, l: &mut [f32], r: &mut [f32]) {
        let (bits, hz) = (values.get(p::BITS), values.get(p::HOLD_RATE));
        let coarse = bits < params::ALL_BITS;
        let slow = hz < params::FULL_RATE && hz < rate;
        if !coarse && !slow {
            self.held = [0.0; 2];
            return;
        }
        let by = if slow { hz / rate } else { 1.0 };
        let steps = (bits - 1.0).exp2();
        let round = |x: f32| match coarse {
            // Half a step off the middle would never be silent.
            true => (x * steps).round() / steps,
            false => x,
        };
        for (l, r) in l.iter_mut().zip(r) {
            self.part += by;
            if self.part >= 1.0 {
                self.part -= 1.0;
                self.held = [round(*l), round(*r)];
            }
            (*l, *r) = (self.held[0], self.held[1]);
        }
    }
}

impl Sampler {
    pub fn new() -> Self {
        // Everything that is made once, made now, off the audio thread.
        let values = Values::default();
        params::spec(0);
        for care in kernel::Care::ALL {
            kernel::kernels(care);
        }
        let mut new = Self {
            setup: Setup::new(&values, 120.0),
            to: values.clone(),
            turning: SMOOTH.map(|id| Glide::at(values.get(id))),
            moving: false,
            stale: false,
            tempo: 120.0,
            rate: 48_000.0,
            wide: kernel::wide(),
            voices: (0..VOICES + SPARE).map(|_| Voice::new()).collect(),
            desk: Arc::default(),
            built: Box::default(),
            made: made::ready().to_vec(),
            watch: Watch::new(watch::WIDTH),
            since_told: 0,
            wheel: 0.0,
            pressure: 0.0,
            bend: 0.0,
            pedal: false,
            slurs: Slurs::default(),
            keys: [(0, 0.0); 16],
            down: 0,
            struck: [0.0; 128],
            last: None,
            born: 0,
            seed: SEED,
            volume: Glide::at(0.0),
            pan: Glide::at(0.0),
            old: OldMachine::default(),
            old_outs: Default::default(),
            values,
        };
        new.volume = Glide::at(db2lin(new.to.get(p::VOLUME)));
        new
    }

    /// How many voices are sounding.
    pub fn sounding(&self) -> usize {
        self.voices
            .iter()
            .filter(|v| v.active && !v.leaving)
            .count()
    }

    /// Whether to add up in the way that needs AVX2: for a test of the one
    /// against the other.
    pub fn set_wide(&mut self, wide: bool) {
        self.wide = wide && kernel::wide();
    }

    fn chance(&mut self) -> f32 {
        self.seed = self
            .seed
            .wrapping_mul(1_664_525)
            .wrapping_add(1_013_904_223);
        (self.seed >> 8) as f32 / (1u32 << 23) as f32 - 1.0
    }

    /// What is being played from: the user's own map, or a built-in one while
    /// there is none.
    fn playing(&mut self) -> &mut Built {
        let sound = self.to.pick(p::SOUND).min(self.made.len() - 1);
        match self.built.own {
            true => &mut self.built,
            false => &mut self.made[sound],
        }
    }

    fn key_of(&self, note: u8) -> u8 {
        (i32::from(note) + self.values.get(p::TRANSPOSE) as i32).clamp(0, 127) as u8
    }

    /// Set off the zones under `key` for a note: those for a key going down, or
    /// for one coming up.
    fn strike(&mut self, note: u8, velocity: f32, up: bool, from: Option<(f32, &[u16])>) {
        let key = self.key_of(note);
        let hard = ((velocity * 127.0).round() as u8).clamp(1, 127);
        self.born += 1;
        let (born, chance) = (self.born, self.chance());
        let draw = (chance + 1.0) * 0.5;
        let semis = f32::from(key);
        let glide = self.last.map_or(0.0, |last| last - semis);
        if !up {
            self.last = Some(semis);
        }
        let most = self.values.pick(p::VOICES).clamp(1, VOICES);
        let over = self.playing().over(key);
        for n in over {
            let built = self.playing();
            let z = built.listed(n);
            let ready = built.zones[z].clone();
            let zone = &ready.zone;
            let share = zone.at(key, hard);
            if share <= 0.0 || zone.on_release != up {
                continue;
            }
            if zone.turn[1] > 0 {
                let turn = &mut built.turns[z];
                let mine = *turn == zone.turn[0] - 1;
                *turn = (*turn + 1) % zone.turn[1];
                if !mine {
                    continue;
                }
            }
            let [low, high] = zone.chance;
            if draw < low || (draw >= high && high < 1.0) {
                continue;
            }
            if from.is_some_and(|(_, moved)| moved.contains(&zone.id)) {
                continue;
            }
            self.choke(ready.group.choke, born);
            let slot = self.make_room(most, born);
            let begin = Begin {
                note,
                key,
                velocity,
                share,
                born,
                chance,
                glide,
                from: from.map(|f| f.0),
            };
            let now = Now {
                values: &self.values,
                setup: &self.setup,
                rate: self.rate,
                wheel: self.wheel,
                pressure: self.pressure,
                bend: self.bend,
                wide: self.wide,
            };
            let v = &mut self.voices[slot];
            v.start(&now, &ready, &begin);
            if from.is_some() {
                v.come_in(self.rate);
            }
        }
    }

    /// Stop what a note of group `choke` stops: whatever says so, but not what
    /// was struck with it.
    fn choke(&mut self, choke: u8, born: u64) {
        if choke == 0 {
            return;
        }
        for v in &mut self.voices {
            let Some(group) = v.ready().map(|r| r.group) else {
                continue;
            };
            if v.active && !v.leaving && v.born != born && group.choked_by == choke {
                match group.gently {
                    true => v.release(),
                    false => v.cut(self.rate),
                }
            }
        }
    }

    /// A voice for one more note, when there can be `most`.
    fn make_room(&mut self, most: usize, born: u64) -> usize {
        while self.sounding() >= most {
            // The quietest of those let go; then the oldest, but not one just
            // struck by the same key if there is another.
            let in_use = || {
                self.voices
                    .iter()
                    .enumerate()
                    .filter(|(_, v)| v.active && !v.leaving)
            };
            let quiet = in_use()
                .filter(|(_, v)| v.is_released())
                .min_by(|a, b| a.1.level.total_cmp(&b.1.level));
            let old = || in_use().min_by_key(|(_, v)| (v.born == born, v.born));
            let Some(k) = quiet.or_else(old).map(|(k, _)| k) else {
                break;
            };
            self.voices[k].cut(self.rate);
        }
        // A free one, or whichever is nearest to having faded away.
        let left = |k: &usize| match &self.voices[*k] {
            v if !v.active => -1.0,
            v if v.leaving => v.left(),
            _ => 2.0,
        };
        (0..self.voices.len())
            .min_by(|a, b| left(a).total_cmp(&left(b)))
            .unwrap_or(0)
    }

    fn note_on(&mut self, note: u8, velocity: f32) {
        self.struck[usize::from(note & 127)] = velocity;
        let play = self.values.pick(p::PLAY);
        let held = self.down > 0;
        if play == 0 {
            self.again(note);
            self.strike(note, velocity, false, None);
            return;
        }
        self.push_key(note, velocity);
        self.go_to(note, velocity, play == 2 && held);
    }

    /// Go on to `note` from `from`, as one key after another does in legato.
    /// Whether that was sounding.
    fn slur(&mut self, from: u8, note: u8, velocity: f32) -> bool {
        let has = |v: &&Voice| v.active && v.down && !v.leaving && v.note == from;
        let Some(born) = self.voices.iter().filter(has).map(|v| v.born).min() else {
            return false;
        };
        self.struck[usize::from(note & 127)] = velocity;
        if self.values.pick(p::PLAY) > 0 {
            self.push_key(note, velocity);
        }
        self.go_on(note, velocity, Some((from, born)));
        true
    }

    /// What a key already sounding does when it is struck again.
    fn again(&mut self, note: u8) {
        let stops = self.values.pick(p::AGAIN) == 1;
        for v in &mut self.voices {
            if !v.active || v.leaving || v.note != note || v.is_after() {
                continue;
            }
            match stops {
                true => v.cut(self.rate),
                // Its key cannot come up twice.
                false if v.down || v.sustained => v.let_go(),
                false => {}
            }
        }
    }

    /// One note at a time: this one now, joined to the last if `slide`.
    fn go_to(&mut self, note: u8, velocity: f32, slide: bool) {
        if !slide {
            for v in self.voices.iter_mut().filter(|v| v.active && !v.is_after()) {
                v.cut(self.rate);
            }
            self.strike(note, velocity, false, None);
            return;
        }
        self.go_on(note, velocity, None);
    }

    /// This note now, with the voices of the last one where they can play it: with
    /// those that `only` this key has and that began then, or with all there are.
    fn go_on(&mut self, note: u8, velocity: f32, only: Option<(u8, u64)>) {
        let key = self.key_of(note);
        if only.is_some() {
            self.born += 1;
        }
        let hard = ((velocity * 127.0).round() as u8).clamp(1, 127);
        let now = Now {
            values: &self.values,
            setup: &self.setup,
            rate: self.rate,
            wheel: self.wheel,
            pressure: self.pressure,
            bend: self.bend,
            wide: self.wide,
        };
        // What plays the new key too only moves there; the rest makes way for
        // what does, which comes in as loud as that was.
        let mut moved = [u16::MAX; 32];
        let mut count = 0;
        let mut level = 0.0f32;
        for v in self
            .voices
            .iter_mut()
            .filter(|v| v.active && !v.leaving && v.down)
            .filter(|v| only.is_none_or(|o| (v.note, v.born) == o))
        {
            let Some(zone) = v.ready().map(|r| r.zone.clone()) else {
                continue;
            };
            level = level.max(v.amp_level());
            if zone.at(key, hard) > 0.0 && count < moved.len() {
                if only.is_some() {
                    v.settle();
                }
                v.go_to(&now, note, key, self.born);
                moved[count] = zone.id;
                count += 1;
            } else {
                v.cut(self.rate);
            }
        }
        if count > 0 {
            // It is one sound, and has only moved.
            self.last = Some(f32::from(key));
            return;
        }
        self.strike(
            note,
            velocity,
            false,
            (level > 0.0).then_some((level, &moved[..count])),
        );
    }

    fn note_off(&mut self, note: u8) {
        // Whatever it is playing now: a key let go of while it played poly
        // and struck again once it is mono must not be gone back to.
        self.pop_key(note);
        let play = self.values.pick(p::PLAY);
        if play > 0 && self.down > 0 && self.is_newest(note) {
            let (back, velocity) = self.keys[self.down - 1];
            self.go_to(back, velocity, play == 2);
            return;
        }
        let mut was_down = false;
        for v in &mut self.voices {
            if !v.active || v.note != note || !v.down || v.leaving {
                continue;
            }
            was_down = true;
            match self.pedal {
                true => {
                    v.down = false;
                    v.sustained = true;
                }
                false => v.let_go(),
            }
        }
        if !self.pedal && (was_down || self.has_after(note)) {
            self.strike(note, self.struck[usize::from(note & 127)], true, None);
        }
    }

    /// Whether the voices that are held are `note`'s.
    fn is_newest(&self, note: u8) -> bool {
        self.voices
            .iter()
            .any(|v| v.active && v.down && !v.leaving && v.note == note)
    }

    /// Whether there is anything to play when `note` comes up.
    fn has_after(&mut self, note: u8) -> bool {
        let key = self.key_of(note);
        let built = self.playing();
        built
            .over(key)
            .any(|n| built.zones[built.listed(n)].zone.on_release)
    }

    fn push_key(&mut self, note: u8, velocity: f32) {
        self.pop_key(note);
        if self.down == self.keys.len() {
            self.keys.copy_within(1.., 0);
            self.down -= 1;
        }
        self.keys[self.down] = (note, velocity);
        self.down += 1;
    }

    fn pop_key(&mut self, note: u8) {
        if let Some(k) = self.keys[..self.down].iter().position(|k| k.0 == note) {
            self.keys.copy_within(k + 1..self.down, k);
            self.down -= 1;
        }
    }

    fn pedal_up(&mut self) {
        self.pedal = false;
        // Each key that was waiting comes up now, and may have something to
        // play when it does.
        let mut up = [false; 128];
        for v in self.voices.iter_mut().filter(|v| v.active && v.sustained) {
            up[usize::from(v.note & 127)] = true;
            v.let_go();
        }
        for note in (0..128u8).filter(|n| up[usize::from(*n)]) {
            self.strike(note, self.struck[usize::from(note)], true, None);
        }
    }

    fn event(&mut self, e: &NoteEvent) {
        match *e {
            NoteEvent::On {
                pitch, velocity, ..
            } if velocity > 0.0 => {
                let velocity = velocity.clamp(0.0, 1.0);
                let from = self.slurs.arrives(pitch);
                if !from.is_some_and(|from| self.slur(from, pitch, velocity)) {
                    self.note_on(pitch, velocity);
                }
            }
            NoteEvent::Off { pitch, .. } if self.slurs.leaves(pitch) => self.pop_key(pitch),
            NoteEvent::On { pitch, .. } | NoteEvent::Off { pitch, .. } => self.note_off(pitch),
            NoteEvent::Slur { .. } => self.slurs.hear(e),
            NoteEvent::Cc {
                controller, value, ..
            } => match controller {
                1 => self.wheel = f32::from(value) / 127.0,
                64 if value >= 64 => self.pedal = true,
                64 => self.pedal_up(),
                120 | 123 => self.all_notes_off(),
                _ => {}
            },
            NoteEvent::PitchBend { value, .. } => {
                self.bend = (f32::from(value) / 8192.0).clamp(-1.0, 1.0)
            }
            NoteEvent::ChannelPressure { value, .. } => self.pressure = f32::from(value) / 127.0,
            NoteEvent::Expression {
                pitch,
                which,
                value,
                ..
            } if value.is_finite() => {
                let of = |v: &&mut Voice| v.active && !v.leaving && v.note == pitch;
                let newest = self.voices.iter_mut().filter(of).map(|v| v.born).max();
                for v in self
                    .voices
                    .iter_mut()
                    .filter(of)
                    .filter(|v| Some(v.born) == newest)
                {
                    match which {
                        NoteExpr::Tuning => v.tune = value.clamp(-48.0, 48.0),
                        NoteExpr::Modulation => v.modulation = value.clamp(0.0, 1.0),
                        NoteExpr::Pressure => v.pressure = value.clamp(0.0, 1.0),
                    }
                }
            }
            _ => {}
        }
    }

    /// What sounds goes on from the new map, joined where it has to be.
    fn take(&mut self) {
        let was_own = self.built.own;
        if !self.desk.inbox.take(&mut self.built) {
            return;
        }
        if !was_own {
            // A built-in sound is not one of the zones that have come.
            return;
        }
        for k in 0..self.voices.len() {
            let v = &self.voices[k];
            if !v.active || v.leaving {
                continue;
            }
            let Some(id) = v.ready().map(|r| r.zone.id) else {
                continue;
            };
            let same = |r: &&Arc<Ready>| r.zone.id == id;
            // One that is gone from the map plays out as it was.
            let Some(to) = self.built.zones.iter().find(same) else {
                continue;
            };
            let spare = (0..self.voices.len()).find(|n| !self.voices[*n].active);
            let before = spare.map(|n| (n, self.voices[k].clone()));
            if self.voices[k].change(to) {
                if let Some((n, before)) = before {
                    self.voices[n] = before;
                    self.voices[n].cut(self.rate);
                    self.voices[k].come_in(self.rate);
                }
            }
        }
    }

    fn render(&mut self, [l, r]: [&mut [f32]; 2], outs: &mut Outs<'_>, from: usize) {
        let now = Now {
            values: &self.values,
            setup: &self.setup,
            rate: self.rate,
            wheel: self.wheel,
            pressure: self.pressure,
            bend: self.bend,
            wide: self.wide,
        };
        for v in self.voices.iter_mut().filter(|v| v.active) {
            let [l, r] = outs.or(v.note.into(), from, [l, r]);
            v.play(&now, l, r);
        }
    }

    /// The knobs a hand is turning, [`TURN`] samples on.
    fn turn_on(&mut self, n: usize) {
        let mut moving = false;
        for (id, glide) in SMOOTH.into_iter().zip(&mut self.turning) {
            if !glide.still() {
                self.values.0[id as usize] = glide.skip(n as u32);
                moving |= !glide.still();
            }
        }
        self.moving = moving;
        self.stale = true;
    }

    fn put(&mut self, id: u32, value: f32, over: f32) {
        if !self.to.set(id, value) {
            return;
        }
        let value = self.to.get(id);
        let over = (over * self.rate) as u32;
        match id {
            p::VOLUME => self.volume.go(db2lin(value), over),
            p::PAN => self.pan.go(value, over),
            _ => {}
        }
        match SMOOTH.iter().position(|s| *s == id) {
            Some(k) if over > 0 => {
                self.turning[k].go(value, over);
                self.moving = true;
            }
            smooth => {
                if let Some(k) = smooth {
                    self.turning[k] = Glide::at(value);
                }
                self.values.0[id as usize] = value;
                self.stale = true;
            }
        }
    }

    fn finish(&mut self, l: &mut [f32], r: &mut [f32], outs: &mut Outs<'_>) {
        for k in 0..outs.ids().len() {
            let (mut volume, mut pan) = (self.volume, self.pan);
            let [l, r] = outs.at(k).map(|x| &mut x[..l.len()]);
            self.old_outs[k].run(&self.values, self.rate, l, r);
            for (l, r) in l.iter_mut().zip(r) {
                let (gain, pan) = (volume.next(), pan.next());
                *l *= gain * (1.0 - pan.max(0.0));
                *r *= gain * (1.0 + pan.min(0.0));
            }
        }
        self.old.run(&self.values, self.rate, l, r);
        if self.volume.still() && self.pan.still() {
            let (gain, pan) = (self.volume.now(), self.pan.now());
            let sides = [gain * (1.0 - pan.max(0.0)), gain * (1.0 + pan.min(0.0))];
            for (x, side) in [l, r]
                .into_iter()
                .zip(sides)
                .filter(|(_, side)| *side != 1.0)
            {
                x.iter_mut().for_each(|x| *x *= side);
            }
            return;
        }
        for (l, r) in l.iter_mut().zip(r) {
            let (gain, pan) = (self.volume.next(), self.pan.next());
            *l *= gain * (1.0 - pan.max(0.0));
            *r *= gain * (1.0 + pan.min(0.0));
        }
    }

    fn tell(&mut self, n: usize) {
        self.since_told += n;
        if !self.watch.on() || self.since_told < TELL_EVERY {
            return;
        }
        self.since_told = 0;
        let mut r = [0.0f32; watch::WIDTH];
        r[watch::VOICES] = self.sounding() as f32;
        let mut keys = [0u32; 6];
        let mut newest: Option<&Voice> = None;
        for v in self.voices.iter().filter(|v| v.active && !v.leaving) {
            keys[usize::from(v.note / 24)] |= 1 << (v.note % 24);
            if newest.is_none_or(|n| v.born >= n.born) {
                newest = Some(v);
            }
        }
        if let Some(v) = newest {
            let now = Now {
                values: &self.values,
                setup: &self.setup,
                rate: self.rate,
                wheel: self.wheel,
                pressure: self.pressure,
                bend: self.bend,
                wide: self.wide,
            };
            r[watch::CUTOFF] = v.cutoff;
            r[watch::SOURCES..].copy_from_slice(&v.sources(&now));
        }
        for (out, keys) in r[watch::KEYS..].iter_mut().zip(keys) {
            *out = keys as f32;
        }
        // The newest first, without sorting anything: there are few.
        let mut before = u64::MAX;
        let mut given = 0;
        while given < watch::HEADS {
            let next = |v: &&Voice| v.active && !v.leaving && v.born < before;
            let Some(born) = self.voices.iter().filter(next).map(|v| v.born).max() else {
                break;
            };
            for v in self
                .voices
                .iter()
                .filter(|v| v.active && !v.leaving && v.born == born)
            {
                let (Some(ready), true) = (v.ready(), given < watch::HEADS) else {
                    continue;
                };
                let at = watch::HEADS_AT + given * 4;
                r[at] = f32::from(ready.zone.id);
                r[at + 1] = (v.place() / ready.long()) as f32;
                r[at + 2] = v.level;
                r[at + 3] = f32::from(u8::from(v.down || v.sustained));
                given += 1;
            }
            before = born;
        }
        for empty in given..watch::HEADS {
            r[watch::HEADS_AT + empty * 4] = -1.0;
        }
        self.watch.tell(&r);
    }
}

impl Plugin for Sampler {
    fn kind(&self) -> PluginKind {
        PluginKind::Instrument
    }

    fn name(&self) -> &str {
        "Sampler"
    }

    fn prepare(&mut self, sample_rate: f32, _max_block: usize) {
        self.rate = sample_rate.clamp(8_000.0, 384_000.0);
        self.wide = kernel::wide();
        self.all_notes_off();
        for v in &mut self.voices {
            *v = Voice::new();
        }
        for (id, glide) in SMOOTH.into_iter().zip(&mut self.turning) {
            glide.arrive();
            self.values.0[id as usize] = glide.now();
        }
        self.volume.arrive();
        self.pan.arrive();
        self.moving = false;
        self.stale = true;
        self.old = OldMachine::default();
        self.old_outs = Default::default();
        // The first chance is the first again, and so is whose turn it is.
        (self.wheel, self.pressure, self.bend) = (0.0, 0.0, 0.0);
        (self.born, self.seed, self.struck) = (0, SEED, [0.0; 128]);
        for built in self.made.iter_mut().chain([&mut *self.built]) {
            built.turns.fill(0);
        }
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], notes: &[NoteEvent]) {
        self.process_outs(l, r, notes, &mut Outs::none());
    }

    /// Every key is an output that can be had by itself.
    fn process_outs(
        &mut self,
        l: &mut [f32],
        r: &mut [f32],
        notes: &[NoteEvent],
        outs: &mut Outs<'_>,
    ) {
        l.fill(0.0);
        r.fill(0.0);
        self.take();
        let n = l.len().min(r.len());
        let mut events = notes.iter().peekable();
        let mut at = 0;
        while at < n {
            while let Some(e) = events.next_if(|e| e.frame() as usize <= at) {
                self.freshen();
                self.event(e);
            }
            let next = events.peek().map_or(n, |e| (e.frame() as usize).min(n));
            let next = if self.moving {
                next.min(at + TURN)
            } else {
                next
            };
            if self.moving {
                self.turn_on(next - at);
            }
            self.freshen();
            self.render([&mut l[at..next], &mut r[at..next]], outs, at);
            at = next;
        }
        for e in events {
            self.event(e);
        }
        self.finish(&mut l[..n], &mut r[..n], outs);
        self.tell(n);
    }

    fn has_outs(&self) -> bool {
        true
    }

    fn params(&self) -> Vec<ParamInfo> {
        self.to.infos()
    }

    fn set_param(&mut self, id: u32, value: f32) {
        self.put(id, value, 0.0);
    }

    fn turn(&mut self, id: u32, value: f32) {
        self.put(id, value, crate::effects::common::GLIDE);
    }

    fn follows_song(&self) -> bool {
        true
    }

    fn set_song(&mut self, song: &[SongPosition]) {
        let Some(at) = song.first() else { return };
        let tempo = (at.tempo as f32).clamp(1.0, 2_000.0);
        if tempo != self.tempo {
            self.tempo = tempo;
            self.stale = true;
        }
    }

    fn watch(&self) -> Option<Arc<Watch>> {
        Some(Arc::clone(&self.watch))
    }

    fn takes_state(&self) -> Option<Arc<dyn TakesState>> {
        Some(self.desk.clone())
    }

    fn all_notes_off(&mut self) {
        self.slurs.forget();
        self.pedal = false;
        self.down = 0;
        self.last = None;
        for v in self.voices.iter_mut().filter(|v| v.active) {
            v.release();
        }
    }
}

impl Sampler {
    fn freshen(&mut self) {
        if self.stale {
            self.setup = Setup::new(&self.values, self.tempo);
            self.stale = false;
        }
    }
}
