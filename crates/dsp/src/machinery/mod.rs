//! **Machinery**: motors, engines, gears, presses and what else there is in a
//! factory, as an instrument. Worked out, not recorded.
//!
//! | | |
//! |---|---|
//! | [`works`] | what makes the noise: thirteen kinds, each with four knobs of its own |
//! | [`housing`] | what they are bolted to, which rings |
//! | [`voice`] | one machine: a shaft with two works on it, in a housing |
//! | [`sums`] | the small things those are made of |
//! | [`params`] | the parameters |
//! | [`presets`] | where they stand |
//!
//! What is played is how fast it goes. Turned by the key, a motor's poles or a
//! gear's teeth go by as often as the note has it, and it is in tune; turned at
//! its own speed or by the song it is a rhythm, and the key is what its housing
//! rings at; or it goes round once a note, and is something to hit.
//!
//! What is looked at now and then is looked at every [`TICK`] samples of the
//! instrument's own time and not of a block's, which is why the size of the
//! blocks does not change a bit of it.

pub mod housing;
pub mod params;
pub mod presets;
pub mod sums;
pub mod voice;
pub mod works;

use std::sync::Arc;

use applause_plugin::{
    NoteEvent, NoteExpr, ParamInfo, Plugin, PluginKind, Slurs, SongPosition, Watch,
};

use self::params::{param as p, TABLE};
use self::voice::{Now, Voice};
use self::works::TICK;
use crate::effects::common::{db2lin, Glide, Pace};
use crate::keys::knobs::Values;
use crate::parts::curve::{Tanh, Through};
use crate::shelf::Preset;

/// The most machines there are at once.
pub const N_VOICES: usize = 16;

/// What an editor is told, in order.
pub mod watch {
    /// How many machines there are, and of the last: its key, how fast it goes
    /// (1 is full speed), how far round each works is, and how much the housing
    /// swings.
    pub const COUNT: usize = 0;
    pub const KEY: usize = 1;
    pub const RUN: usize = 2;
    pub const FIRST: usize = 3;
    pub const SECOND: usize = 4;
    pub const SWINGS: usize = 5;
    /// How loud all of it is.
    pub const PEAK: usize = 6;
    /// How many turns a second each works makes.
    pub const TURNS: usize = 7;
    pub const WIDTH: usize = 9;
}

/// How often the editor is told, in ticks.
const TELL_EVERY: u32 = 24;

pub struct Machinery {
    values: Values,
    rate: f32,
    voices: Vec<Voice>,
    /// The keys down, the last of them last, for when there is one machine.
    keys: Vec<(u8, f32)>,
    /// How many were struck since there was silence.
    struck: u32,
    pedal: bool,
    slurs: Slurs,
    wheel: f32,
    pressure: f32,
    bend: f32,
    tempo: f32,
    clock: u64,
    awake: bool,
    quiet: u32,
    peak: f32,
    /// What is under the tone knob's middle, and what does not swing at all.
    under: [f32; 2],
    still: [f32; 2],
    /// The same once more after it was bent, which moves the middle of what is
    /// not the same both ways up.
    rests: [f32; 2],
    drive: Glide,
    after: Glide,
    tone: Glide,
    bent: [Through; 2],
    pace: Pace,
    watch: Arc<Watch>,
    since: u32,
    told: f32,
}

impl Default for Machinery {
    fn default() -> Self {
        Self::new()
    }
}

/// How far under where it bends one machine is, driven by nothing: a handful of
/// them at once are to go through as they are.
const UNDER: f32 = 0.32;

/// How hard it is driven.
fn drives(share: f32) -> f32 {
    UNDER * (5.5 * share).exp2()
}

impl Machinery {
    pub fn new() -> Self {
        let rate = 48_000.0;
        let mut m = Machinery {
            values: Values::new(&TABLE),
            rate,
            voices: (0..N_VOICES).map(|_| Voice::new(rate)).collect(),
            keys: Vec::with_capacity(128),
            struck: 0,
            pedal: false,
            slurs: Slurs::default(),
            wheel: 0.0,
            pressure: 0.0,
            bend: 0.0,
            tempo: 120.0,
            clock: 0,
            awake: false,
            quiet: 0,
            peak: 0.0,
            under: [0.0; 2],
            still: [0.0; 2],
            rests: [0.0; 2],
            drive: Glide::at(1.0),
            after: Glide::at(1.0),
            tone: Glide::at(0.0),
            bent: [Through::new(), Through::new()],
            pace: Pace::default(),
            watch: Watch::new(watch::WIDTH),
            since: 0,
            told: 0.0,
        };
        m.aim(0);
        m
    }

    /// Without what only some processors have: for a test of the two.
    pub fn plainly(&mut self) {
        self.voices.iter_mut().for_each(Voice::plainly);
    }

    /// How many machines are running or ringing.
    pub fn sounding(&self) -> usize {
        self.voices.iter().filter(|v| v.sounds).count()
    }

    fn now(&self) -> Now {
        Now {
            rate: self.rate,
            beats: self.tempo / 60.0,
            bend: self.bend * self.values.get(p::BEND),
            wheel: self.wheel.max(self.pressure),
        }
    }

    /// What comes after the machines goes to where the knobs are.
    fn aim(&mut self, over: u32) {
        let drives = drives(self.values.part(p::DRIVE));
        self.drive.go(drives, over);
        // Something quiet is to be about as loud driven as not.
        let loud = db2lin(self.values.get(p::VOLUME)) * (0.6 / UNDER) * (drives / UNDER).powf(-0.5);
        self.after.go(loud, over);
        self.tone.go(self.values.get(p::TONE), over);
    }

    fn one(&self) -> bool {
        self.values.pick(p::KEYS) == 1
    }

    fn wake(&mut self) {
        if self.awake {
            return;
        }
        (self.awake, self.quiet, self.clock, self.struck) = (true, 0, 0, 0);
        self.drive.arrive();
        self.after.arrive();
        self.tone.arrive();
    }

    fn note_on(&mut self, key: u8, velocity: f32) {
        self.wake();
        let key = key.min(127);
        self.struck = self.struck.wrapping_add(1);
        let now = self.now();
        let (v, age) = (&self.values, self.struck);
        self.keys.retain(|k| k.0 != key);
        if self.keys.len() < self.keys.capacity() {
            self.keys.push((key, velocity));
        }
        if self.one() {
            let last = self.voices.iter().rposition(|v| v.sounds && v.driven());
            if let Some(at) = last {
                self.voices[at].held = false;
                self.voices[at].change(key, velocity, age, v, &now);
                return;
            }
        }
        let same = self.voices.iter().position(|v| v.sounds && v.key == key);
        let free = || self.voices.iter().position(|v| !v.sounds);
        // Of those let go the one that has least left, and else the oldest.
        let oldest = || {
            let left = |v: &Voice| (v.driven(), if v.driven() { v.age } else { 0 });
            let all = self.voices.iter().enumerate();
            all.min_by(|(_, a), (_, b)| {
                let swings = |v: &Voice| v.run + v.ringing.moves;
                (left(a).cmp(&left(b))).then(swings(a).total_cmp(&swings(b)))
            })
            .map_or(0, |(k, _)| k)
        };
        let alone = self
            .one()
            .then(|| self.voices.iter().position(|v| v.sounds));
        let at = alone
            .flatten()
            .or(same)
            .or_else(free)
            .unwrap_or_else(oldest);
        self.voices[at].start(key, velocity, age, v, &now);
    }

    /// Go on to `key` with the machine that runs at `from`. Whether there was
    /// one: what is only struck is struck again.
    fn slur(&mut self, from: u8, key: u8) -> bool {
        let now = self.now();
        let has = |v: &&mut Voice| v.sounds && v.down && v.driven() && v.key == from;
        let Some(voice) = self.voices.iter_mut().filter(has).min_by_key(|v| v.age) else {
            return false;
        };
        self.struck = self.struck.wrapping_add(1);
        voice.settle();
        voice.change(key, voice.velocity, self.struck, &self.values, &now);
        self.keys.retain(|k| k.0 != key);
        if self.keys.len() < self.keys.capacity() {
            self.keys.push((key, voice.velocity));
        }
        true
    }

    fn note_off(&mut self, key: u8) {
        let was_down = self.keys.iter().any(|k| k.0 == key);
        self.keys.retain(|k| k.0 != key);
        let now = self.now();
        if self.one() && was_down {
            // Back to the last of those that are still down.
            if let Some(&(back, velocity)) = self.keys.last() {
                let v = &self.values;
                let plays = |v: &&mut Voice| v.sounds && v.down && v.key == key;
                if let Some(voice) = self.voices.iter_mut().find(plays) {
                    self.struck = self.struck.wrapping_add(1);
                    voice.change(back, velocity, self.struck, v, &now);
                }
                return;
            }
        }
        for voice in &mut self.voices {
            if voice.sounds && voice.down && voice.key == key {
                voice.down = false;
                voice.held = self.pedal;
            }
        }
    }

    fn event(&mut self, e: &NoteEvent) {
        match *e {
            NoteEvent::On {
                pitch, velocity, ..
            } if velocity > 0.0 => {
                let from = self.slurs.arrives(pitch);
                if !from.is_some_and(|from| self.slur(from, pitch)) {
                    self.note_on(pitch, velocity.min(1.0));
                }
            }
            NoteEvent::Off { pitch, .. } if self.slurs.leaves(pitch) => {
                self.keys.retain(|k| k.0 != pitch);
            }
            NoteEvent::Slur { .. } => self.slurs.hear(e),
            NoteEvent::On { pitch, .. } | NoteEvent::Off { pitch, .. } => self.note_off(pitch),
            NoteEvent::Cc {
                controller, value, ..
            } => match controller {
                1 => self.wheel = f32::from(value) / 127.0,
                64 if value >= 64 => self.pedal = true,
                64 => {
                    self.pedal = false;
                    self.voices.iter_mut().for_each(|v| v.held = false);
                }
                120 | 123 => self.all_notes_off(),
                _ => {}
            },
            NoteEvent::ChannelPressure { value, .. } => {
                self.pressure = f32::from(value) / 127.0;
            }
            NoteEvent::PitchBend { value, .. } => {
                self.bend = (f32::from(value) / 8192.0).clamp(-1.0, 1.0);
            }
            NoteEvent::Expression {
                pitch,
                which,
                value,
                ..
            } if value.is_finite() => {
                let last = self
                    .voices
                    .iter_mut()
                    .filter(|v| v.sounds && v.key == pitch);
                let Some(voice) = last.max_by_key(|v| v.age) else {
                    return;
                };
                match which {
                    NoteExpr::Tuning => voice.tune = value.clamp(-48.0, 48.0),
                    NoteExpr::Modulation => voice.own = value.clamp(0.0, 1.0),
                    NoteExpr::Pressure => voice.pressed = value.clamp(0.0, 1.0),
                }
            }
            _ => {}
        }
    }

    fn tick(&mut self) {
        let now = self.now();
        for voice in self.voices.iter_mut().filter(|v| v.sounds) {
            voice.tick(&self.values, &now);
        }
        // Rest, a quarter of a second after the last there was to hear.
        let silent = self.peak < 2e-6 && self.voices.iter().all(|v| !v.sounds);
        self.peak = 0.0;
        self.quiet = if silent { self.quiet + 1 } else { 0 };
        if self.quiet as f32 * TICK as f32 > 0.25 * self.rate {
            self.awake = false;
            self.clear();
        }
    }

    /// Nothing is left of what was heard last.
    fn clear(&mut self) {
        (self.under, self.still, self.rests) = ([0.0; 2], [0.0; 2], [0.0; 2]);
        self.bent.iter_mut().for_each(Through::clear);
    }

    /// At most to the end of the tick.
    fn play(&mut self, l: &mut [f32], r: &mut [f32]) {
        let now = self.now();
        for voice in self.voices.iter_mut().filter(|v| v.sounds) {
            voice.play(&self.values, &now, l, r);
        }
        let n = l.len();
        let mut after = [1.0f32; TICK];
        let low = 1.0 - (-std::f32::consts::TAU * 900.0 / self.rate).exp();
        let lowest = 1.0 - (-std::f32::consts::TAU * 12.0 / self.rate).exp();
        for k in 0..n {
            let (drive, tone) = (self.drive.next(), self.tone.next());
            after[k] = self.after.next();
            let (down, up) = (tilt(-tone), tilt(tone));
            for (side, x) in [&mut l[k], &mut r[k]].into_iter().enumerate() {
                self.still[side] += lowest * (*x - self.still[side]);
                let y = *x - self.still[side];
                self.under[side] += low * (y - self.under[side]);
                let under = self.under[side];
                *x = drive * (down * under + up * (y - under));
            }
        }
        for (bent, x) in self.bent.iter_mut().zip([&mut *l, &mut *r]) {
            bent.run(Tanh, x);
        }
        for (k, after) in after[..n].iter().enumerate() {
            for (side, x) in [&mut l[k], &mut r[k]].into_iter().enumerate() {
                let y = *x * after;
                self.rests[side] += lowest * (y - self.rests[side]);
                *x = y - self.rests[side];
            }
            self.peak = self.peak.max(l[k].abs()).max(r[k].abs());
        }
        self.told = self.told.max(self.peak);
    }

    fn render(&mut self, l: &mut [f32], r: &mut [f32]) {
        let mut at = 0;
        while at < l.len() {
            let into = (self.clock % TICK as u64) as usize;
            if self.awake && into == 0 {
                self.tick();
            }
            if !self.awake {
                // `l` and `r` are nothing already.
                return;
            }
            let n = (TICK - into).min(l.len() - at);
            self.play(&mut l[at..at + n], &mut r[at..at + n]);
            self.clock += n as u64;
            at += n;
        }
    }

    fn tell(&mut self, n: usize) {
        self.since += n as u32;
        if !self.watch.on() || self.since < TELL_EVERY * TICK as u32 {
            return;
        }
        self.since = 0;
        let mut row = [0.0f32; watch::WIDTH];
        row[watch::COUNT] = self.sounding() as f32;
        let sounding = self.voices.iter().filter(|v| v.sounds);
        if let Some(last) = sounding.max_by_key(|v| v.age) {
            row[watch::KEY] = f32::from(last.key);
            row[watch::RUN] = last.run;
            [row[watch::FIRST], row[watch::SECOND]] = last.turns();
            row[watch::SWINGS] = last.ringing.moves;
            [row[watch::TURNS], row[watch::TURNS + 1]] = last.a_second(self.rate);
        }
        row[watch::PEAK] = std::mem::take(&mut self.told);
        self.watch.tell(&row);
    }
}

/// Half of a tone knob's decibels, as what to multiply by.
#[inline(always)]
fn tilt(db: f32) -> f32 {
    if db == 0.0 {
        1.0
    } else {
        sums::exp(db * (std::f32::consts::LN_10 / 40.0))
    }
}

impl Plugin for Machinery {
    fn kind(&self) -> PluginKind {
        PluginKind::Instrument
    }

    fn name(&self) -> &str {
        "Machinery"
    }

    fn prepare(&mut self, sample_rate: f32, _max_block: usize) {
        let rate = sample_rate.clamp(8_000.0, 384_000.0);
        if rate != self.rate {
            self.rate = rate;
            self.voices = (0..N_VOICES).map(|_| Voice::new(rate)).collect();
        }
        self.voices.iter_mut().for_each(Voice::stop);
        self.keys.clear();
        (self.pedal, self.wheel, self.pressure, self.bend) = (false, 0.0, 0.0, 0.0);
        (self.awake, self.quiet, self.peak) = (false, 0, 0.0);
        (self.since, self.told, self.tempo) = (0, 0.0, 120.0);
        self.clear();
        self.pace.prepare(rate);
        self.aim(0);
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], notes: &[NoteEvent]) {
        l.fill(0.0);
        r.fill(0.0);
        let n = l.len().min(r.len());
        let mut at = 0;
        for e in notes {
            let f = (e.frame() as usize).min(n);
            if f > at {
                self.render(&mut l[at..f], &mut r[at..f]);
                at = f;
            }
            self.event(e);
        }
        if at < n {
            self.render(&mut l[at..n], &mut r[at..n]);
        }
        self.pace.begun();
        self.tell(n);
    }

    fn params(&self) -> Vec<ParamInfo> {
        self.values.infos()
    }

    fn set_param(&mut self, id: u32, value: f32) {
        if !self.values.set(id, value) {
            return;
        }
        if matches!(id, p::VOLUME | p::DRIVE | p::TONE) {
            // Not so soon that a jump of it is a click.
            let least = (0.02 * self.rate) as u32;
            let over = if self.awake {
                self.pace.over().max(least)
            } else {
                0
            };
            self.aim(over);
        }
    }

    fn follows_song(&self) -> bool {
        true
    }

    fn set_song(&mut self, song: &[SongPosition]) {
        if let Some(now) = song.first() {
            self.tempo = (now.tempo as f32).clamp(1.0, 2_000.0);
        }
    }

    fn watch(&self) -> Option<Arc<Watch>> {
        Some(Arc::clone(&self.watch))
    }

    fn all_notes_off(&mut self) {
        self.slurs.forget();
        self.pedal = false;
        self.keys.clear();
        for v in &mut self.voices {
            (v.down, v.held) = (false, false);
        }
    }
}

pub fn make() -> Box<dyn Plugin> {
    Box::new(Machinery::new())
}

/// What it comes with.
pub fn presets() -> &'static [Preset] {
    &presets::PRESETS
}
