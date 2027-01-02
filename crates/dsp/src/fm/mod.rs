//! **The FM synthesiser**: eight operators that push one another as a matrix
//! says.
//!
//! An operator is an oscillator with a level that goes up and down by an
//! envelope of its own. What makes it an instrument is that one can move the
//! *phase* of another at the speed of sound, and a sine moved like that has a
//! spectrum: at a little, a few harmonics; at more, dozens, in the order that
//! struck and plucked and blown things have them. Which ones there are is said by
//! the ratio of the two pitches, and how many by one number, which can have an
//! envelope. That is all of what Yamaha sold from 1983 on, with six operators in
//! thirty-two fixed patterns. Here there is no pattern: every operator has an
//! amount to every other, and to itself.
//!
//! | | |
//! |---|---|
//! | [`params`] | the knobs, by number |
//! | `read` | what they come to, for the notes ([`Set`]) |
//! | [`plan`] | from the matrix, the order to work the operators out in |
//! | [`kernel`] | the operators themselves, eight samples or eight notes at once |
//! | [`voice`] | one note, a tick at a time |
//! | [`board`] | what can move what |
//! | [`quick`] | the slots whose source goes at the speed of sound |
//! | [`algorithms`] | patterns to begin with |
//! | [`presets`](mod@presets) | the sounds that come with it |
//!
//! What another synthesiser can use is in [`crate::parts`]: the wavetables, the
//! sums over eight numbers, the envelopes, the slots, the way down to the sample
//! rate.
//!
//! # From a knob to a sound
//!
//! Every sixteen samples, a *tick*, counted from when it was prepared and not
//! from where a block begins:
//!
//! 1. knobs that are being turned go on by a tick, and if any has moved, all of
//!    them are read again ([`Set`]) and the matrix is made into a [`Plan`];
//! 2. every note works out where it is to be at the end of the tick
//!    ([`Voice::aim`]);
//! 3. the operators of every note are worked out for the tick, at twice the
//!    sample rate, or once or four times ([`kernel::work`]);
//! 4. if the filter is on, each note goes through one of its own, still at that
//!    rate; and the sum comes down ([`Down`]) to the rate of the song.
//!
//! So a block of any length is cut out of the same ticks, and the sound does not
//! depend on how the host counts. A note begins on its own sample all the same:
//! it has a tick of its own, a short one, worked out when it is struck.
//!
//! # What a number means
//!
//! A level, an output and an amount are all squared before they are used, so that
//! a knob is as fine at the quiet end as at the loud one. An amount of 1 with the
//! other operator at full level pushes the phase two turns either way, which is
//! an index of 4π. In a loop what goes round is a sample late, and the mean of
//! two samples: see [`plan`].
//!
//! # Whistling
//!
//! FM makes harmonics without end, and those over half the sample rate come back
//! down as tones that are in no key. Three things are done about it: it all works
//! at twice the rate or four times; a table is read with only as many of its
//! harmonics as fit, at the *speed the phase really goes*, pushes and all
//! ([`kernel::Note::fastest`]); and an operator that is itself too high is let
//! out. How much is left is measured in `tests/fm.rs`, and in `tests/fm_quick.rs`
//! for what the slots push.

pub mod algorithms;
mod board;
pub mod graph;
pub mod kernel;
pub mod params;
#[cfg(test)]
mod plain;
pub mod plan;
pub mod presets;
pub mod quick;
mod read;
mod round;
mod vary;
#[cfg(test)]
mod tests;
pub mod voice;

pub use self::vary::vary;

use std::sync::Arc;

use applause_plugin::{
    NoteEvent, NoteExpr, ParamInfo, Plugin, PluginKind, Slurs, SongPosition, Watch,
};

pub use self::board::{board, dest, macro_of, source, DESTS, SOURCES};
use self::kernel::{Desk, Line, Note, State, Strand, LONGEST};
use self::params::{knob, LFOS, OPS, UNISON, VOICES};
use self::plan::{each, Plan};
pub use self::presets::presets;
use self::quick::{after, before, filters, to, Push, Room, Stage, PLACES};
use self::read::{empty_set, rates, read};
use self::voice::{Hands, Life, Set, Voice};
use crate::effects::common::{db2lin, Glide, Pace};
use crate::effects::lfo::{round_beats, Round};
use crate::parts::down::Down;
use crate::parts::graph::MOST;
use crate::parts::patch::{Patch, Seat, Tick};
use crate::parts::wide::{on_path, Eight, Path};
use crate::parts::{pace, tables};
use crate::synth::filter::{Channel, Kind, Lanes, ABREAST};
use crate::synth::osc::{Ramp, TICK as BLOCK};

/// The output of an operator at full tilt, times this, so that a chord has
/// room.
const HEADROOM: f32 = 0.25;
/// How many notes go through the graph together.
const TOGETHER: usize = 8;

/// What [`Plugin::watch`] is told, once a block: the newest note, and how many
/// there are.
pub mod told {
    use super::params::{LFOS, OPS};
    pub const VOICES: usize = 0;
    /// The pitch it is at, as a note number with a fraction.
    pub const TONE: usize = 1;
    pub const VELOCITY: usize = 2;
    /// In Hz, and its Q, and the drive.
    pub const CUTOFF: usize = 3;
    pub const Q: usize = 4;
    pub const DRIVE: usize = 5;
    pub const WHEEL: usize = 6;
    pub const PRESSURE: usize = 7;
    /// −1 to 1.
    pub const LFO: usize = 8;
    /// Eight each: how loud an operator is, how far through its table, and its
    /// envelope: which stage, how much of its time is over, and the level.
    pub const LEVEL: usize = LFO + LFOS;
    pub const PLACE: usize = LEVEL + OPS;
    pub const STAGE: usize = PLACE + OPS;
    pub const PART: usize = STAGE + OPS;
    pub const ENV: usize = PART + OPS;
    /// The filter's envelope and the free one: stage, part and level of each.
    pub const OTHERS: usize = ENV + OPS;
    /// The matrix as it is, in turns.
    pub const CELLS: usize = OTHERS + 6;
    pub const COUNT: usize = CELLS + OPS * OPS;
}

pub struct FmSynth {
    /// The rate of the song, how many times over it works, and how many samples
    /// of the song's a tick is.
    rate: f32,
    times: usize,
    tick: usize,
    path: Path,

    knobs: Vec<Glide>,
    /// Those on their way.
    moving: Vec<u16>,
    /// From where to where each goes, and whether in steps.
    range: Vec<Option<(f32, f32, bool)>>,
    pace: Pace,
    /// A knob has moved since `set` was worked out.
    stale: bool,
    set: Box<Set>,

    voices: Vec<Voice>,
    notes: Vec<Note>,
    states: Vec<[State; UNISON]>,
    desk: Box<Desk>,
    /// The sum, and after it what every note makes by itself, for its filter.
    sums: Vec<[Line; 2]>,
    /// What the graph inside the notes keeps.
    patch: Patch,

    bend: f32,
    pedal: bool,
    slurs: Slurs,
    wheel: f32,
    pressure: f32,
    hands: Hands,
    rounds: [Round; LFOS],
    tempo: f64,

    /// How far into its tick it is.
    at: usize,
    down: Down,
    /// What is left of the last samples in and out, for taking out what does not
    /// move.
    still: [[f32; 2]; 2],
    settle: f32,
    /// Whether there is anything in `sums` or in the two after it.
    awake: bool,
    volume: [f32; 2],

    /// Keys that are down, oldest first, for playing one note at a time.
    keys: [u8; 16],
    down_keys: usize,
    /// Notes ever, and since the transport stopped.
    clock: u64,
    count: u32,
    last_tone: Option<f32>,
    newest: usize,
    watch: Arc<Watch>,
}

impl Default for FmSynth {
    fn default() -> Self {
        Self::new()
    }
}

impl FmSynth {
    pub fn new() -> Self {
        let mut knobs = vec![Glide::at(0.0); params::COUNT];
        let mut range = vec![None; params::COUNT];
        for info in params::all() {
            let id = info.id as usize;
            knobs[id] = Glide::at(info.default);
            // Switching an operator is turning it up or down quickly.
            let switch = (0..OPS).any(|n| info.id == params::op(n, knob::ON));
            range[id] = Some((info.min, info.max, info.stepped && !switch));
        }
        let mut new = Self {
            rate: 48_000.0,
            times: 2,
            tick: 16,
            path: Path::best(),
            moving: Vec::with_capacity(params::COUNT),
            range,
            pace: Pace::default(),
            stale: true,
            set: Box::new(empty_set()),
            knobs,
            voices: vec![Voice::default(); PLACES],
            notes: vec![Note::default(); PLACES],
            states: vec![[State::default(); UNISON]; PLACES],
            desk: Box::default(),
            sums: vec![[[0.0; LONGEST]; 2]; 1 + PLACES],
            patch: Patch::new(PLACES, TOGETHER),
            bend: 0.0,
            pedal: false,
            slurs: Slurs::default(),
            wheel: 0.0,
            pressure: 0.0,
            hands: Hands::default(),
            rounds: [Round::new(); LFOS],
            tempo: 120.0,
            at: 0,
            down: Down::default(),
            still: [[0.0; 2]; 2],
            settle: 0.0,
            awake: false,
            volume: [0.0; 2],
            keys: [0; 16],
            down_keys: 0,
            clock: 0,
            count: 0,
            last_tone: None,
            newest: 0,
            watch: Watch::new(told::COUNT),
        };
        new.prepare(48_000.0, 512);
        new
    }

    /// Work by another path than the quickest, which sounds no different.
    pub fn on(mut self, path: Path) -> Self {
        self.path = path;
        self
    }

    /// Where a knob has got to.
    fn knob(&self, id: u32) -> f32 {
        self.knobs[id as usize].now()
    }

    // -- what the knobs say --

    /// Every knob that is moving goes on by a tick.
    fn go_on(&mut self) {
        let (knobs, n) = (&mut self.knobs, self.tick as u32);
        self.moving.retain(|id| {
            let knob = &mut knobs[*id as usize];
            knob.skip(n);
            !knob.still()
        });
        self.stale = true;
    }

    /// Take in where the knobs are.
    fn refresh(&mut self) {
        // Again next time, if something is only there on its way out.
        let version = self.set.version.wrapping_add(1);
        let was = &self.set;
        let (set, again) = read(&self.knobs, was, self.rate, self.times, self.tempo, version);
        *self.set = set;
        self.stale = again;
        let most = self.most();
        for v in &mut self.voices[most..VOICES] {
            if v.sounding() && !v.let_go {
                v.held = false;
                v.release(&self.set);
            }
        }
    }

    /// How many notes there can be at once.
    fn most(&self) -> usize {
        match self.one_at_a_time() {
            true => 1,
            false => (self.knob(params::MOST_VOICES) as usize).clamp(1, VOICES),
        }
    }

    fn one_at_a_time(&self) -> bool {
        self.knob(params::PLAY) >= 1.0
    }

    // -- what comes in --

    fn hear(&mut self, e: &NoteEvent) {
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

    fn press(&mut self, pitch: u8) {
        self.lift(pitch);
        if self.down_keys == self.keys.len() {
            self.keys.copy_within(1.., 0);
            self.down_keys -= 1;
        }
        self.keys[self.down_keys] = pitch;
        self.down_keys += 1;
    }

    fn lift(&mut self, pitch: u8) {
        let down = &self.keys[..self.down_keys];
        if let Some(k) = down.iter().position(|k| *k == pitch) {
            self.keys.copy_within(k + 1..self.down_keys, k);
            self.down_keys -= 1;
        }
    }

    fn strike(&mut self, pitch: u8, velocity: f32) {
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
            _ if v.let_go => (1, v.age),
            _ => (2, v.age),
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
    fn cut_off(&mut self, slot: usize) {
        let places = self.voices[VOICES..].iter().enumerate();
        let to = places.min_by_key(|(_, v)| match v.life {
            Life::Over => (0, 0),
            _ => (1, v.age),
        });
        let to = VOICES + to.map_or(0, |(k, _)| k);
        self.voices[to] = self.voices[slot];
        self.notes[to] = self.notes[slot];
        self.states[to] = self.states[slot];
        self.patch.moved(slot, to);
        self.voices[to].cut();
    }

    /// Begin a note here and now, and work out what is left of this tick for it.
    fn begin(&mut self, slot: usize, note: (u8, f32), from: Option<f32>) {
        let (at, n) = (self.at * self.times, self.tick * self.times);
        let seed = self.count;
        self.patch.begin(slot, &self.set.graph, &self.set.levels);
        {
            let voice = &mut self.voices[slot];
            let to = &mut self.notes[slot];
            let states = &mut self.states[slot];
            let (set, hands) = (&*self.set, &self.hands);
            #[inline(always)]
            #[allow(clippy::too_many_arguments)]
            fn start<E: Eight>(
                voice: &mut Voice,
                to: &mut Note,
                states: &mut [State; UNISON],
                set: &Set,
                hands: &Hands,
                note: (u8, f32),
                from: Option<f32>,
                seed: u32,
                at: usize,
                n: usize,
            ) {
                voice.start::<E>((to, states), (set, hands), note, from, seed, at, n);
            }
            on_path!(
                self.path,
                start(
                    voice: &mut Voice,
                    to: &mut Note,
                    states: &mut [State; UNISON],
                    set: &Set,
                    hands: &Hands,
                    note: (u8, f32),
                    from: Option<f32>,
                    seed: u32,
                    at: usize,
                    n: usize,
                )
            );
        }
        self.sound(slot..slot + 1, n);
        self.awake = true;
    }

    /// Go on to `pitch` with the voice that has `from`, as one key after another
    /// does in legato. Whether there was one.
    fn slur(&mut self, from: u8, pitch: u8) -> bool {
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

    fn let_go(&mut self, pitch: u8) {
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

    // -- a tick --

    /// The beginning of one, at frame `frame` of the block: knobs, LFOs, and
    /// every note's samples.
    fn begin_tick(&mut self, frame: usize) {
        if !self.moving.is_empty() {
            self.go_on();
        }
        if std::mem::take(&mut self.stale) {
            (self.times, self.tick) = rates(self.knob(params::QUALITY), self.rate);
            self.refresh();
        }
        let near = |now: &mut f32, to: f32| {
            *now += (to - *now) * 0.15;
            if (*now - to).abs() < 1e-5 {
                *now = to;
            }
        };
        let bend = self.bend * self.knob(params::BEND);
        near(&mut self.hands.bend, bend);
        near(&mut self.hands.wheel, self.wheel);
        near(&mut self.hands.pressure, self.pressure);
        self.hands.seconds = self.tick as f32 / self.rate;
        for (n, round) in self.rounds.iter_mut().enumerate() {
            let at = |what: u32| self.knobs[(params::lfo(n) + what) as usize].now();
            let sync = at(params::lfo::SYNC);
            let beats = (sync == pace::SONG).then(|| round_beats(at(params::lfo::DIVISION)));
            let l = &self.set.lfo[n];
            // Where the song says it is at the end of this tick.
            let turns = round.next(frame + self.tick, self.tick, beats, l.rate, self.rate);
            // The song may have gone somewhere else.
            let gone = f64::from(l.rate * self.hands.seconds);
            let was = self.hands.turns[n];
            let went_on = (turns - was - gone).abs() < 0.5 * gone;
            self.hands.turned[n] = if went_on { was } else { turns - gone };
            self.hands.turns[n] = turns;
        }
        let volume = db2lin(self.knob(params::VOLUME)) * HEADROOM;
        self.volume = [std::mem::replace(&mut self.volume[1], volume), volume];
        if !self.awake {
            return;
        }
        let n = self.tick * self.times;
        self.sums[0] = [[0.0; LONGEST]; 2];
        let seconds = self.tick as f32 / self.rate;
        let (voices, notes) = (&mut self.voices[..], &mut self.notes[..]);
        let (set, hands) = (&*self.set, &self.hands);
        on_path!(
            self.path,
            aim_all(
                voices: &mut [Voice],
                notes: &mut [Note],
                set: &Set,
                hands: &Hands,
                seconds: f32,
                n: usize,
            )
        );
        self.patch.go_on(&self.set.graph, &self.set.levels);
        self.sound(0..PLACES, n);
        let sums = &self.sums;
        for (k, v) in self.voices.iter_mut().enumerate() {
            let line = &sums[1 + k][0][..n];
            let (set, patch) = (&*self.set, &self.patch);
            v.look(set, || match set.graph.used {
                true if patch.is_quiet(k, set.rate) => 0.0,
                true => 1.0,
                false => line.iter().fold(0.0, |m, x| x.abs().max(m)),
            });
        }
    }

    /// Work out `n` samples of the notes in these places and add them to the
    /// sum.
    fn sound(&mut self, places: std::ops::Range<usize>, n: usize) {
        if self.set.graph.used {
            for first in places.clone().step_by(TOGETHER) {
                self.patched(first..places.end.min(first + TOGETHER), n);
            }
            return;
        }
        let set = &*self.set;
        let mut strands = [Strand::default(); PLACES * UNISON];
        let mut count = 0;
        let mut stage = Stage { places: 0, n };
        // Each note by itself, for a filter or for what it moves when there is none.
        let apart = set.filter.is_some() || set.behind;
        for k in places.clone() {
            if self.voices[k].life == Life::Over {
                continue;
            }
            if apart {
                self.sums[1 + k] = [[0.0; LONGEST]; 2];
            }
            stage.places |= 1 << k;
            if !audible(&self.notes[k], &set.plan) {
                continue;
            }
            for copy in 0..set.copies {
                strands[count] = Strand {
                    note: k as u8,
                    copy: copy as u8,
                    into: if apart { 1 + k as u16 } else { 0 },
                };
                count += 1;
            }
        }
        let Self {
            path,
            voices,
            notes,
            states,
            desk,
            sums,
            ..
        } = self;
        if set.waves != 0 || set.common.leads != 0 {
            let (notes, room) = (&notes[..], &mut desk.room);
            on_path!(
                *path,
                before(stage: Stage, notes: &[Note], set: &Set, room: &mut Room)
            );
        }
        kernel::work(
            *path,
            &set.plan,
            &set.common,
            notes,
            states,
            &strands[..count],
            n,
            desk,
            sums,
        );
        if let Some(filter) = &set.filter {
            let kind = filter.kind;
            let wires = set.common.wires.to(to::FILTER);
            if !wires.is_empty() {
                let (voices, notes, room) = (&voices[..], &notes[..], &mut desk.room);
                on_path!(
                    *path,
                    filters(
                        stage: Stage,
                        voices: &[Voice],
                        notes: &[Note],
                        set: &Set,
                        kind: Kind,
                        room: &mut Room,
                    )
                );
            }
            let drive = |push: Push| push == Push::Drive;
            let led = Led {
                tuned: wires.iter().any(|w| !drive(w.what)),
                drive: wires.iter().any(|w| drive(w.what)),
                first: places.start,
                room: &desk.room,
            };
            let sides = 1 + usize::from(set.common.wide);
            let (sum, each) = sums.split_at_mut(1);
            through(
                kind,
                &mut voices[places.clone()],
                &mut each[places.clone()],
                &mut sum[0],
                sides,
                n,
                led,
            );
        } else if apart {
            let (sum, each) = sums.split_at_mut(1);
            for k in stage.each() {
                for (to, from) in sum[0].iter_mut().zip(&each[k]) {
                    to.iter_mut().zip(from).for_each(|(to, x)| *to += x);
                }
            }
        }
        if set.behind || set.means != 0 {
            let (notes, room, made) = (&mut notes[..], &desk.room, &sums[1..]);
            on_path!(
                *path,
                after(stage: Stage, notes: &mut [Note], set: &Set, room: &Room, made: &[[Line; 2]])
            );
        }
    }

    /// [`sound`](Self::sound) for some notes that have a graph: what is heard of each
    /// operator by itself, and then from box to box.
    fn patched(&mut self, places: std::ops::Range<usize>, n: usize) {
        let set = &*self.set;
        let first = places.start;
        let sides = 1 + usize::from(set.common.wide);
        let mut strands = [Strand::default(); TOGETHER * UNISON];
        let mut seats = [Seat { empty: true, ..Seat::default() }; TOGETHER];
        let (mut count, mut start) = (0, 0);
        let mut stage = Stage { places: 0, n };
        for k in places.clone() {
            let (v, seat) = (&self.voices[k], k - first);
            if v.life == Life::Over {
                continue;
            }
            stage.places |= 1 << k;
            start = self.notes[k].start;
            seats[seat] = Seat {
                place: k,
                pace: v.pace,
                moved: v.for_graph(),
                over: false,
                left: v.fading,
                empty: false,
            };
            self.patch.sit(seat);
            self.sums[1 + k] = [[0.0; LONGEST]; 2];
            if !audible(&self.notes[k], &set.plan) {
                continue;
            }
            for op in each(set.common.heard) {
                *self.patch.source(seat, graph::OP + op as u8) = [[0.0; LONGEST]; 2];
            }
            for copy in 0..set.copies {
                strands[count] = Strand {
                    note: k as u8,
                    copy: copy as u8,
                    into: (seat * MOST) as u16 + u16::from(graph::OP),
                };
                count += 1;
            }
        }
        if stage.places == 0 {
            return;
        }
        let Self { path, voices, notes, states, desk, sums, patch, .. } = self;
        if set.waves != 0 || set.common.leads != 0 {
            let (notes, room) = (&notes[..], &mut desk.room);
            on_path!(
                *path,
                before(stage: Stage, notes: &[Note], set: &Set, room: &mut Room)
            );
        }
        kernel::work(
            *path,
            &set.plan,
            &set.common,
            notes,
            states,
            &strands[..count],
            n,
            desk,
            patch.sources(),
        );
        let wires = set.common.wires.to(to::FILTER);
        if let (Some(filter), false) = (&set.filter, wires.is_empty()) {
            let kind = filter.kind;
            let (voices, notes, room) = (&voices[..], &notes[..], &mut desk.room);
            on_path!(
                *path,
                filters(
                    stage: Stage,
                    voices: &[Voice],
                    notes: &[Note],
                    set: &Set,
                    kind: Kind,
                    room: &mut Room,
                )
            );
        }
        let (sum, each) = sums.split_at_mut(1);
        let tick = Tick {
            plan: &set.graph,
            knobs: &set.fx,
            levels: &set.levels,
            sides,
            start,
            n,
            rate: set.rate,
        };
        patch.run(
            &tick,
            &seats[..places.len()],
            |_, _, _, _| [1.0; 2],
            |patch, _, _| {
                let Some(filter) = &set.filter else { return };
                for k in stage.each() {
                    each[k] = *patch.made(k - first, graph::FILTER);
                }
                let drive = |push: Push| push == Push::Drive;
                let led = Led {
                    tuned: wires.iter().any(|w| !drive(w.what)),
                    drive: wires.iter().any(|w| drive(w.what)),
                    first,
                    room: &desk.room,
                };
                // It adds them up as well, which is for later here.
                let mut nobody = [[0.0; LONGEST]; 2];
                let (voices, each) = (&mut voices[places.clone()], &mut each[places.clone()]);
                through(filter.kind, voices, each, &mut nobody, sides, n, led);
                for (seat, each) in each.iter().enumerate().filter(|(s, _)| !seats[*s].empty) {
                    *patch.source(seat, graph::FILTER) = *each;
                }
            },
        );
        for k in stage.each() {
            let out = patch.made(k - first, graph::OUT);
            for (to, from) in sum[0].iter_mut().zip(out).take(sides) {
                to.iter_mut().zip(from).for_each(|(to, x)| *to += x);
            }
        }
        if set.behind || set.means != 0 {
            let (notes, room, made) = (&mut notes[..], &desk.room, &sums[1..]);
            on_path!(
                *path,
                after(stage: Stage, notes: &mut [Note], set: &Set, room: &Room, made: &[[Line; 2]])
            );
        }
    }

    /// The samples that have been worked out, for `l` and `r`.
    fn put_out(&mut self, l: &mut [f32], r: &mut [f32]) {
        let (from, n) = (self.at * self.times, l.len() * self.times);
        let [left, right] = &self.sums[0];
        let right = if self.set.common.wide { right } else { left };
        let lines = [&left[from..from + n], &right[from..from + n]];
        self.down.run(self.times, lines, l, r);
        let step = (self.volume[1] - self.volume[0]) / self.tick as f32;
        let over = self.at + l.len() == self.tick;
        for (side, out) in [&mut *l, &mut *r].into_iter().enumerate() {
            let [mut x0, mut y] = self.still[side];
            for (k, x) in out.iter_mut().enumerate() {
                y = *x - x0 + y * self.settle;
                x0 = *x;
                *x = y * (self.volume[0] + step * (self.at + k + 1) as f32);
            }
            // Only where a tick ends, which does not depend on the blocks.
            if over && y.abs() < 1e-7 {
                y = 0.0;
            }
            self.still[side] = [x0, y];
        }
        // With no notes and nothing left of them, there is nothing to do until
        // the next.
        if over && self.voices.iter().all(|v| v.life == Life::Over) {
            let nothing = self.still == [[0.0; 2]; 2];
            self.awake = !(nothing && self.sums[0][0][..] == [0.0; LONGEST]);
        }
    }

    fn play(&mut self, l: &mut [f32], r: &mut [f32], notes: &[NoteEvent]) {
        let (mut from, mut next) = (0, 0);
        while from < l.len() {
            if self.at == 0 {
                self.begin_tick(from);
            }
            while let Some(e) = notes.get(next).filter(|e| e.frame() as usize <= from) {
                self.hear(e);
                next += 1;
            }
            let until = notes.get(next).map_or(l.len(), |e| e.frame() as usize);
            let to = until.min(l.len()).min(from + self.tick - self.at);
            let (l, r) = (&mut l[from..to], &mut r[from..to]);
            match self.awake {
                true => self.put_out(l, r),
                false => {
                    l.fill(0.0);
                    r.fill(0.0);
                }
            }
            self.at = (self.at + to - from) % self.tick;
            from = to;
        }
        // What is left after the last sample is for the next block to see to.
        for e in &notes[next.min(notes.len())..] {
            self.hear(e);
        }
    }

    /// Say what the newest note is doing. Nothing sounding is always the same.
    fn tell(&self) {
        let mut say = [0.0f32; told::COUNT];
        let sounding = |v: &&(usize, &Voice)| v.1.life != Life::Over;
        let all = self.voices[..VOICES].iter().enumerate();
        let all = all.filter(|v| sounding(&v));
        if let Some((k, v)) = all.clone().max_by_key(|(_, v)| v.age) {
            say[told::VOICES] = all.count() as f32;
            say[told::TONE] = v.tone + self.hands.bend;
            say[told::VELOCITY] = v.velocity;
            say[told::CUTOFF] = v.cutoff;
            say[told::Q] = v.q;
            say[told::DRIVE] = v.drive[1];
            say[told::WHEEL] = (self.hands.wheel + v.modulation).min(1.0);
            say[told::PRESSURE] = self.hands.pressure.max(v.pressure);
            say[told::LFO..][..LFOS].copy_from_slice(&v.lfo);
            let note = &self.notes[k];
            let mut eight = |at: usize, x: [f32; OPS]| say[at..at + OPS].copy_from_slice(&x);
            eight(told::LEVEL, note.level.to);
            eight(told::PLACE, note.place.to);
            eight(told::STAGE, v.env.stage.map(|s| s as u8 as f32));
            eight(told::PART, v.env.t);
            eight(told::ENV, v.env.level);
            for n in 0..2 {
                let e = &v.others;
                let one = [e.stage[n] as u8 as f32, e.t[n], e.level[n]];
                say[told::OTHERS + 3 * n..][..3].copy_from_slice(&one);
            }
            say[told::CELLS..][..OPS * OPS].copy_from_slice(&note.cells.to);
        }
        self.watch.tell(&say);
    }
}

/// Whether anything of a note is to be heard in this tick.
fn audible(note: &Note, plan: &Plan) -> bool {
    each(plan.heard).any(|op| note.level.from[op] != 0.0 || note.level.to[op] != 0.0)
}

#[inline(always)]
fn aim_all<E: Eight>(
    voices: &mut [Voice],
    notes: &mut [Note],
    set: &Set,
    hands: &Hands,
    seconds: f32,
    n: usize,
) {
    for (v, note) in voices.iter_mut().zip(notes) {
        if v.life != Life::Over {
            note.start = 0;
            v.aim::<E>(note, set, hands, seconds, n);
        }
    }
}

/// What of the filter is said for every sample, and where: the notes there are
/// begin at the `first` place.
#[derive(Clone, Copy)]
struct Led<'a> {
    tuned: bool,
    drive: bool,
    first: usize,
    room: &'a Room,
}

/// The `b`th block of a line.
fn block(line: &Line, b: usize) -> &[f32; BLOCK] {
    &line.as_chunks().0[b]
}

/// Each note through a filter of its own, and into the sum: four channels side
/// by side, since one waits for its own last sample whatever is done.
fn through(
    kind: Kind,
    voices: &mut [Voice],
    each: &mut [[Line; 2]],
    sum: &mut [Line; 2],
    sides: usize,
    n: usize,
    led: Led<'_>,
) {
    let mut all = [(0usize, 0usize); 2 * PLACES];
    let mut count = 0;
    for k in (0..voices.len()).filter(|k| voices[*k].life != Life::Over) {
        for side in 0..sides {
            all[count] = (k, side);
            count += 1;
        }
    }
    let nobody = Channel::default();
    let blocks = n / BLOCK;
    for four in all[..count].chunks(ABREAST) {
        for b in 0..blocks {
            let part = |k: usize| k as f32 / blocks as f32;
            let mut x = [[0.0; BLOCK]; ABREAST];
            for (x, (k, side)) in x.iter_mut().zip(four) {
                x.copy_from_slice(&each[*k][*side][b * BLOCK..][..BLOCK]);
                let v = &mut voices[*k];
                if led.drive {
                    let drive = block(&led.room.drive[led.first + k], b);
                    v.channel[*side].drive(x, drive);
                    continue;
                }
                let [from, to] = v.drive;
                let at = |k: usize| from + (to - from) * part(k);
                v.channel[*side].drive(x, Ramp::new(at(b), at(b + 1), 0));
            }
            let mut lanes = Lanes::of(std::array::from_fn(|n| match four.get(n) {
                Some((k, side)) => {
                    let v = &voices[*k];
                    let [from, to] = v.tuned;
                    let at = |k: usize| from.toward(to, part(k));
                    (&x[n], &v.channel[*side], at(b), at(b + 1))
                }
                None => {
                    let [from, to] = voices[four[0].0].tuned;
                    (&x[n], &nobody, from, to)
                }
            }));
            match led.tuned {
                false => lanes.run(kind, 0),
                true => {
                    let tuned = |n: usize| {
                        let (k, _) = four.get(n).unwrap_or(&four[0]);
                        led.room.tuned[led.first + k]
                            .each_ref()
                            .map(|line| block(line, b))
                    };
                    lanes.run_led(kind, std::array::from_fn(tuned));
                }
            }
            for (n, (out, (k, side))) in lanes.out().iter().zip(four).enumerate() {
                lanes.leave(n, &mut voices[*k].channel[*side]);
                let to = &mut sum[*side][b * BLOCK..][..BLOCK];
                to.iter_mut().zip(out).for_each(|(to, x)| *to += x);
                each[*k][*side][b * BLOCK..][..BLOCK].copy_from_slice(out);
            }
        }
    }
    if sides == 1 {
        for v in voices {
            v.channel[1] = v.channel[0];
        }
    }
}

impl Plugin for FmSynth {
    fn kind(&self) -> PluginKind {
        PluginKind::Instrument
    }
    fn name(&self) -> &str {
        "FM Synth"
    }

    fn prepare(&mut self, sample_rate: f32, _max_block: usize) {
        // Not on the audio thread, where they would be late.
        tables::ready();
        self.rate = sample_rate.max(8_000.0);
        self.pace.prepare(self.rate);
        self.knobs.iter_mut().for_each(Glide::arrive);
        self.moving.clear();
        self.voices.fill(Voice::default());
        (self.bend, self.wheel, self.pressure) = (0.0, 0.0, 0.0);
        self.pedal = false;
        self.hands = Hands::default();
        self.rounds = [Round::new(); LFOS];
        (self.at, self.down_keys, self.count) = (0, 0, 0);
        (self.last_tone, self.newest) = (None, 0);
        self.down.clear();
        self.still = [[0.0; 2]; 2];
        // Asleep, a tick is not emptied before it is begun: what was sounding
        // would be under the next note.
        self.sums.iter_mut().for_each(|s| *s = [[0.0; LONGEST]; 2]);
        // What does not move, and what moves slower than six times a second.
        self.settle = (-std::f32::consts::TAU * 6.0 / self.rate).exp();
        self.awake = false;
        // Whatever quality it is put to while it plays.
        self.patch.prepare(self.rate * rates(2.0, self.rate).0 as f32);
        self.volume = [db2lin(self.knob(params::VOLUME)) * HEADROOM; 2];
        *self.set = empty_set();
        (self.times, self.tick) = rates(self.knob(params::QUALITY), self.rate);
        self.stale = true;
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], notes: &[NoteEvent]) {
        if l.is_empty() {
            return;
        }
        self.play(l, r, notes);
        self.rounds.iter_mut().for_each(Round::done);
        self.pace.begun();
        if self.watch.on() {
            self.tell();
        }
    }

    fn params(&self) -> Vec<ParamInfo> {
        let mut all = params::all().to_vec();
        for p in &mut all {
            p.value = self.knobs[p.id as usize].to();
        }
        all
    }

    fn set_param(&mut self, id: u32, value: f32) {
        self.turn(id, value);
    }

    fn turn(&mut self, id: u32, value: f32) {
        let Some(Some((least, most, steps))) = self.range.get(id as usize).copied() else {
            return;
        };
        if !value.is_finite() {
            return;
        }
        let knob = &mut self.knobs[id as usize];
        let moved = !knob.still();
        match steps {
            true => knob.go(value.round().clamp(least, most), 0),
            false => knob.go(value.clamp(least, most), self.pace.over()),
        }
        if !moved && !knob.still() {
            self.moving.push(id as u16);
        }
        self.stale = true;
    }

    fn follows_song(&self) -> bool {
        true
    }

    fn set_song(&mut self, song: &[SongPosition]) {
        if let Some(at) = song.first() {
            if at.tempo != self.tempo {
                self.tempo = at.tempo;
                self.stale = true;
            }
        }
        self.rounds.iter_mut().for_each(|r| r.song(song));
    }

    fn watch(&self) -> Option<Arc<Watch>> {
        Some(Arc::clone(&self.watch))
    }

    fn all_notes_off(&mut self) {
        self.slurs.forget();
        self.pedal = false;
        for v in &mut self.voices {
            v.held = false;
            v.release(&self.set);
        }
        // Played again from here it is to be the same again.
        (self.down_keys, self.count, self.last_tone) = (0, 0, None);
        self.rounds.iter_mut().for_each(|r| r.set(0.0));
    }
}

pub fn make() -> Box<dyn Plugin> {
    Box::new(FmSynth::new())
}
