//! **The instrument**: what is played on it, which notes there are, and what
//! happens when. The sound is made in [`super::kernel`] and [`super::after`].

use std::sync::Arc;

use applause_plugin::{
    Inbox, NoteEvent, NoteExpr, ParamInfo, Plugin, PluginKind, SongPosition, TakesState, Watch,
};

use super::after::{self, Room};
use super::filters;
use super::frames::Maker;
use super::kernel::{self, has, Desk, Notes, Stage, Strands, MAKERS, TOGETHER};
use super::lfo::Curve;
use super::own::{Keeper, Own};
use super::params::{
    self, filter, hiss, knob, osc, side, sub, turns, Module, ENVS, FILTERS, LFOS, OSCS, PUSHED,
    PUSHERS, VOICES, X,
};
use super::pluck::Lines;
use super::rack::{self, Rack, LOOK};
use super::read::{empty_set, rates, read};
use super::rows::{Line, LONGEST};
use super::voice::{Curves, Hands, Life, Set, Voice};
use super::{table, tables};
use crate::effects::common::{db2lin, ease, Glide, Pace};
use crate::effects::lfo::{round_beats, Round};
use crate::parts::bank::Bank;
use crate::parts::down::Down;
use crate::parts::wide::{on_path, Eight, Path};

/// An oscillator at full tilt, times this, so that a chord has room.
const HEADROOM: f32 = 0.25;
/// Notes that are being cut off to make room have places of their own.
const PLACES: usize = VOICES + 16;

/// What [`Plugin::watch`] is told, once a block: the newest note, and how many
/// there are.
pub mod told {
    use super::{ENVS, FILTERS, LFOS, OSCS, PUSHED, PUSHERS, X};
    pub const VOICES: usize = 0;
    /// The pitch it is at, as a note number with a fraction.
    pub const TONE: usize = 1;
    pub const VELOCITY: usize = 2;
    pub const WHEEL: usize = 3;
    pub const PRESSURE: usize = 4;
    /// −1 to 1.
    pub const LFO: usize = 5;
    /// How far round each is, 0 to 1.
    pub const TURN: usize = LFO + LFOS;
    /// Stage, how much of its time is over, and level, of each envelope.
    pub const ENV: usize = TURN + LFOS;
    /// The moving knobs of each oscillator's module, and how loud it is.
    pub const OWN: usize = ENV + 3 * ENVS;
    pub const LEVEL: usize = OWN + X * OSCS;
    /// Of each filter: its cutoff in Hz, the resonance and the character.
    pub const FILTER: usize = LEVEL + OSCS;
    /// The audio-rate matrix as it is.
    pub const CELLS: usize = FILTER + 3 * FILTERS;
    pub const COUNT: usize = CELLS + PUSHED * PUSHERS;
}

/// What is worked out off the audio thread and handed over: the tables somebody
/// made themselves, and what they drew.
pub(super) struct Handed {
    pub banks: [Option<Arc<Bank>>; OSCS],
    pub curves: Curves,
}

impl Default for Handed {
    fn default() -> Self {
        let own = Own::default();
        Self {
            banks: [None, None, None],
            curves: Curves {
                lfo: own.lfos.each_ref().map(Curve::new),
                key: Curve::new(&own.key),
            },
        }
    }
}

/// How everything goes quiet for a moment, so that something there is no way
/// between can be changed there.
#[derive(Clone, Copy, Debug)]
struct Hush {
    /// How loud everything is, from the beginning of a tick to its end.
    open: [f32; 2],
    /// Whether anything is waiting for it to be quiet.
    wanted: bool,
}

/// How much louder or softer it gets in a tick: there in twelve.
const HUSH: f32 = 1.0 / 12.0;

pub struct WavetableSynth {
    /// The rate of the song, how many times over it works, and how many samples
    /// of the song's a tick is.
    rate: f32,
    times: usize,
    tick: usize,
    path: Path,

    knobs: Vec<Glide>,
    /// Where each was last put, which one that waits for quiet is not at yet.
    said: Vec<f32>,
    /// Those on their way, and those that wait.
    moving: Vec<u16>,
    waiting: Vec<u16>,
    hush: Hush,
    /// From where to where each goes, and how.
    range: Vec<Option<(f32, f32, Turns)>>,
    pace: Pace,
    /// A knob has moved since `set` was worked out.
    stale: bool,
    set: Box<Set>,

    voices: Vec<Voice>,
    notes: Vec<Notes>,
    strands: Vec<[Strands; MAKERS]>,
    lines: Lines,
    maker: Maker,
    desk: Box<Desk>,
    room: Box<Room>,
    sums: Box<[Line; 2]>,

    pub(super) handed: Box<Handed>,
    pub(super) inbox: Arc<Inbox<Handed>>,
    /// Whoever puts things in there.
    keeper: Arc<Keeper>,

    bend: f32,
    pedal: bool,
    wheel: f32,
    pressure: f32,
    hands: Hands,
    rounds: [Round; LFOS],
    tempo: f64,

    /// How far into its tick it is, and how many there have been.
    at: usize,
    ticks: usize,
    down: Down,
    /// What is left of the last samples in and out, for taking out what does not
    /// move.
    still: [[f32; 2]; 2],
    settle: f32,
    /// Whether there is anything in `sums` or in the two after it.
    awake: bool,
    volume: [f32; 2],
    rack: Rack,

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

/// What a knob does when it is turned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Turns {
    Glides,
    Steps,
    /// It steps, and only while it is quiet.
    Waits,
}

/// Whether what a knob chooses between has nothing in between.
fn waits(id: u32) -> bool {
    use knob::*;
    let of_osc = (0..OSCS).any(|n| {
        [
            MODULE, COPIES, APART, TABLE, STEPS, WARP_A, WARP_B, COARSE_1, COARSE_2, WIRING, FIRST,
            SECOND, KIND,
        ]
        .iter()
        .any(|k| osc(n, *k) == id)
    });
    of_osc
        || (0..FILTERS).any(|n| id == filter(n, side::KIND))
        || (params::way(0, 0)..=params::way(OSCS - 1, PUSHERS - 1)).contains(&id)
        || [params::QUALITY, params::SUB + sub::WAVE].contains(&id)
}

/// Whether it is a switch that is turned up or down quickly.
fn switches(id: u32) -> bool {
    (0..OSCS).any(|n| id == osc(n, knob::ON))
        || [params::SUB + sub::ON, params::NOISE + hiss::ON].contains(&id)
}

impl Default for WavetableSynth {
    fn default() -> Self {
        Self::new()
    }
}

impl WavetableSynth {
    pub fn new() -> Self {
        let mut knobs = vec![Glide::at(0.0); params::COUNT];
        let mut range = vec![None; params::COUNT];
        for info in params::all() {
            let id = info.id as usize;
            knobs[id] = Glide::at(info.default);
            let how = match info.stepped {
                true if waits(info.id) => Turns::Waits,
                true if !switches(info.id) => Turns::Steps,
                _ => Turns::Glides,
            };
            range[id] = Some((info.min, info.max, how));
        }
        let inbox = Arc::<Inbox<Handed>>::default();
        let mut new = Self {
            rate: 48_000.0,
            times: 2,
            tick: 16,
            path: Path::best(),
            said: knobs.iter().map(Glide::now).collect(),
            moving: Vec::with_capacity(params::COUNT),
            waiting: Vec::with_capacity(params::COUNT),
            hush: Hush {
                open: [1.0; 2],
                wanted: false,
            },
            range,
            pace: Pace::default(),
            stale: true,
            set: Box::new(empty_set()),
            knobs,
            voices: vec![Voice::default(); PLACES],
            notes: vec![Notes::default(); PLACES],
            strands: vec![[Strands::default(); MAKERS]; PLACES],
            lines: Lines::new(),
            maker: Maker::new(PLACES),
            desk: Desk::new(),
            room: Room::new(),
            sums: Box::default(),
            handed: Box::default(),
            inbox: Arc::clone(&inbox),
            keeper: Arc::new(Keeper::new(inbox)),
            bend: 0.0,
            pedal: false,
            wheel: 0.0,
            pressure: 0.0,
            hands: Hands::default(),
            rounds: [Round::new(); LFOS],
            tempo: 120.0,
            at: 0,
            ticks: 0,
            down: Down::default(),
            still: [[0.0; 2]; 2],
            settle: 0.0,
            awake: false,
            volume: [0.0; 2],
            rack: Rack::new(),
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

    /// Put those that were waiting where they were asked to be.
    fn let_them(&mut self) {
        for id in self.waiting.drain(..) {
            self.knobs[id as usize] = Glide::at(self.said[id as usize]);
        }
        self.take_in();
        self.stale = true;
    }

    /// Take what has been handed over.
    fn take_in(&mut self) {
        if self.inbox.take(&mut self.handed) {
            (0..PLACES).for_each(|place| self.maker.forget(place));
        }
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
        for place in 0..PLACES {
            if self.voices[place].life != Life::Over {
                self.fit(place);
            }
        }
    }

    /// See that a note has what its oscillators and filters need, which may be
    /// others than a moment ago.
    fn fit(&mut self, place: usize) {
        let (voice, set) = (&mut self.voices[place], &*self.set);
        for o in 0..OSCS {
            let osc = &set.common.osc[o];
            let (module, had) = voice.was[o];
            let first = if module == osc.module { had } else { 0 };
            if module == Module::Pluck {
                // Those that are no longer wanted.
                let from = if osc.module == Module::Pluck {
                    osc.copies
                } else {
                    0
                };
                for c in from..had {
                    self.lines.give(self.strands[place][o].keeps[0][c]);
                    self.strands[place][o].keeps[0][c] = 0;
                }
            }
            if first < osc.copies {
                let strands = &mut self.strands[place][o];
                voice.strew(strands, set, o, first);
                if osc.module == Module::Pluck {
                    for c in first..osc.copies {
                        strands.keeps[0][c] = self.lines.take();
                    }
                }
            }
            voice.was[o] = (osc.module, osc.copies);
        }
        for (f, filter) in set.filters.iter().enumerate() {
            for channel in &mut voice.channels[f] {
                let delays = filter.kind.delays();
                if delays && channel.line == 0 {
                    channel.line = self.lines.take();
                } else if !delays && channel.line != 0 {
                    self.lines.give(std::mem::take(&mut channel.line));
                }
            }
        }
    }

    /// Give back the lines a note had.
    fn clear(&mut self, place: usize) {
        let voice = &mut self.voices[place];
        for o in 0..OSCS {
            let (module, had) = std::mem::take(&mut voice.was[o]);
            if module == Module::Pluck {
                for c in 0..had {
                    self.lines
                        .give(std::mem::take(&mut self.strands[place][o].keeps[0][c]));
                }
            }
        }
        for channel in voice.channels.iter_mut().flatten() {
            self.lines.give(channel.line);
            *channel = filters::Channel::default();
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
                self.strike(pitch, velocity);
            }
            NoteEvent::Off { pitch, .. } => {
                self.lift(pitch);
                self.let_go(pitch);
            }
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
        self.clear(to);
        self.voices[to] = self.voices[slot];
        self.notes[to] = self.notes[slot];
        self.strands[to] = self.strands[slot];
        self.maker.moved(slot, to);
        self.voices[to].cut();
        // What it had it has taken with it.
        let left = &mut self.voices[slot];
        left.was = Default::default();
        left.channels = Default::default();
    }

    /// Begin a note here and now, and work out what is left of this tick for it.
    fn begin(&mut self, slot: usize, note: (u8, f32), from: Option<f32>) {
        let (at, n) = (self.at * self.times, self.tick * self.times);
        let count = self.count;
        self.clear(slot);
        self.maker.forget(slot);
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
        self.sound(&[slot as u8], at, n);
        self.awake = true;
        self.rack.wake();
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
        self.lines.at = self.lines.at.wrapping_add((self.tick * self.times) as u32);
        if !self.moving.is_empty() {
            self.go_on();
        }
        self.be_quiet_if_asked();
        if std::mem::take(&mut self.stale) {
            (self.times, self.tick) = rates(self.knob(params::QUALITY), self.rate);
            self.refresh();
        }
        self.follow_hands(frame);
        let volume = db2lin(self.knob(params::VOLUME)) * HEADROOM;
        self.volume = [std::mem::replace(&mut self.volume[1], volume), volume];
        if !self.awake {
            return;
        }
        let n = self.tick * self.times;
        for side in self.sums.iter_mut() {
            side.0.fill(0.0);
        }
        let seconds = self.tick as f32 / self.rate;
        let (voices, notes) = (&mut self.voices[..], &mut self.notes[..]);
        let (set, hands, curves) = (&*self.set, &self.hands, &self.handed.curves);
        on_path!(
            self.path,
            aim_all(
                voices: &mut [Voice],
                notes: &mut [Notes],
                set: &Set,
                hands: &Hands,
                curves: &Curves,
                seconds: f32,
                n: usize,
            )
        );
        let mut seats = [0u8; PLACES];
        let mut count = 0;
        for (k, v) in self.voices.iter().enumerate() {
            if v.life != Life::Over {
                seats[count] = k as u8;
                count += 1;
            }
        }
        for some in seats[..count].chunks(TOGETHER) {
            self.sound(some, 0, n);
        }
        for o in &mut self.set.common.osc {
            o.loud[0] = o.loud[1];
        }
        for k in &seats[..count] {
            let k = *k as usize;
            self.voices[k].look();
            if self.voices[k].life == Life::Over {
                self.clear(k);
            }
        }
    }

    /// Get quieter while something waits for it, do that when it is quiet, and
    /// come back.
    fn be_quiet_if_asked(&mut self) {
        if self.inbox.waits() {
            // One more stroke of a pen is no reason to go quiet.
            match self.keeper.jumps() {
                true => self.hush.wanted = true,
                false => self.take_in(),
            }
        }
        self.hush.wanted |= !self.waiting.is_empty();
        let open = self.hush.open[1];
        if self.hush.wanted && (open <= 0.0 || !self.awake) {
            self.let_them();
            self.hush.wanted = false;
        }
        let to = if self.hush.wanted {
            open - HUSH
        } else {
            open + HUSH
        };
        self.hush.open = [open, if self.awake { to.clamp(0.0, 1.0) } else { 1.0 }];
    }

    fn follow_hands(&mut self, frame: usize) {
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
        for (n, round) in self.rounds.iter_mut().enumerate() {
            let at = |what: u32| self.knobs[(params::lfo(n) + what) as usize].now();
            let beats = (at(turns::SYNC) >= 0.5).then(|| round_beats(at(turns::DIVISION)));
            let l = &self.set.lfo[n];
            // Where the song says it is at the end of this tick.
            let now = round.next(frame + self.tick, self.tick, beats, l.rate, self.rate);
            self.hands.turns[n] = now + f64::from(l.phase);
        }
    }

    /// Work out samples `start` to `n` of a tick for the notes in `seats`, up to
    /// eight of them, and add them to the sum.
    fn sound(&mut self, seats: &[u8], start: usize, n: usize) {
        let set = &*self.set;
        for seat in seats {
            let place = *seat as usize;
            for o in 0..OSCS {
                let part = &mut self.notes[place].parts[o];
                part.made = None;
                let osc = &set.common.osc[o];
                if set.makes[o] && has(set.common.plan.used, o) {
                    let bank = bank_of(&self.handed, set, o);
                    let step = part.step[1] * FASTEST_COPY;
                    let x = &part.x[1];
                    part.made =
                        Some(
                            self.maker
                                .next((place, o), bank, osc.warps, x, step, set.rate),
                        );
                }
            }
        }
        let banks = std::array::from_fn(|o| bank_of(&self.handed, set, o));
        let stage = Stage {
            common: &set.common,
            banks,
            notes: &mut self.notes,
            strands: &mut self.strands,
            seats,
            lines: &mut self.lines,
            start,
            n,
        };
        let (desk, room) = (&mut *self.desk, &mut *self.room);
        let (voices, sum) = (&mut self.voices[..], &mut *self.sums);
        on_path!(
            self.path,
            all_of_it(
                stage: Stage<'_>,
                desk: &mut Desk,
                room: &mut Room,
                voices: &mut [Voice],
                set: &Set,
                sum: &mut [Line; 2],
            )
        );
    }

    /// The samples that have been worked out, for `l` and `r`.
    fn put_out(&mut self, l: &mut [f32], r: &mut [f32]) {
        let (from, n) = (self.at * self.times, l.len() * self.times);
        let [left, right] = &*self.sums;
        let right = if self.set.common.wide { right } else { left };
        let lines = [&left.0[from..from + n], &right.0[from..from + n]];
        self.down.run(self.times, lines, l, r);
        let ends = [0, 1].map(|end| self.volume[end] * ease(self.hush.open[end]));
        let step = (ends[1] - ends[0]) / self.tick as f32;
        let over = self.at + l.len() == self.tick;
        for (side, out) in [&mut *l, &mut *r].into_iter().enumerate() {
            let [mut x0, mut y] = self.still[side];
            for (k, x) in out.iter_mut().enumerate() {
                y = *x - x0 + y * self.settle;
                x0 = *x;
                *x = y * (ends[0] + step * (self.at + k + 1) as f32);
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
            self.awake = !(nothing && self.sums[0].0 == [0.0; LONGEST]);
        }
    }

    fn play(&mut self, l: &mut [f32], r: &mut [f32], notes: &[NoteEvent]) {
        let (mut from, mut next, mut done) = (0, 0, 0);
        while from < l.len() {
            if self.at == 0 {
                self.begin_tick(from);
                self.ticks += self.tick;
                if self.ticks >= LOOK {
                    self.ticks = 0;
                    // The effects have been where they were up to here.
                    self.effects(&mut l[done..from], &mut r[done..from]);
                    done = from;
                    self.rack.look(self.voices[self.newest].for_effects());
                }
            }
            let asleep = !self.rack.awake();
            while let Some(e) = notes.get(next).filter(|e| e.frame() as usize <= from) {
                self.hear(e);
                next += 1;
            }
            if asleep && self.rack.awake() {
                // They begin with the note, not with the block it is in.
                done = from;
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
        self.effects(&mut l[done..], &mut r[done..]);
        // What is left after the last sample is for the next block to see to.
        for e in &notes[next.min(notes.len())..] {
            self.hear(e);
        }
    }

    fn effects(&mut self, l: &mut [f32], r: &mut [f32]) {
        if !l.is_empty() && self.rack.awake() {
            self.rack.run(l, r);
        }
    }

    /// Say what the newest note is doing. Nothing sounding is always the same.
    fn tell(&self) {
        let mut say = [0.0f32; told::COUNT];
        let sounding = |v: &&(usize, &Voice)| v.1.life != Life::Over;
        let all = self.voices[..VOICES].iter().enumerate();
        let all = all.filter(|v| sounding(&v));
        if let Some((k, v)) = all.clone().max_by_key(|(_, v)| v.age) {
            let note = &self.notes[k];
            say[told::VOICES] = all.count() as f32;
            say[told::TONE] = v.tone + self.hands.bend;
            say[told::VELOCITY] = v.velocity;
            say[told::WHEEL] = (self.hands.wheel + v.modulation).min(1.0);
            say[told::PRESSURE] = self.hands.pressure;
            say[told::LFO..][..LFOS].copy_from_slice(&v.lfo);
            for n in 0..LFOS {
                say[told::TURN + n] = v.round(n, &self.set, &self.hands);
            }
            for n in 0..ENVS {
                let one = [v.env.stage[n] as u8 as f32, v.env.t[n], v.env.level[n]];
                say[told::ENV + 3 * n..][..3].copy_from_slice(&one);
            }
            for o in 0..OSCS {
                say[told::OWN + X * o..][..X].copy_from_slice(&v.shown[o]);
                let loud = &note.parts[o].loud[1];
                say[told::LEVEL + o] = loud.iter().sum::<f32>() * 0.5;
                let cells = &note.parts[o].cells[1];
                say[told::CELLS + PUSHERS * o..][..PUSHERS].copy_from_slice(cells);
            }
            for f in 0..FILTERS {
                let [a, b] = v.asks[f].map(|ask| (ask.pitch[1], ask));
                let hz = (0.5 * (a.0 + b.0)).exp2() * self.set.rate;
                let one = [hz, a.1.resonance[1], a.1.character[1]];
                say[told::FILTER + 3 * f..][..3].copy_from_slice(&one);
                let cells = &note.leads[f][1];
                let at = told::CELLS + PUSHERS * (OSCS + f);
                say[at..][..PUSHERS].copy_from_slice(cells);
            }
        }
        self.watch.tell(&say);
    }
}

/// How much faster than the note the fastest of its copies may be, for the
/// harmonics of a frame that is made for all of them.
const FASTEST_COPY: f32 = 1.06;

/// What oscillator `o` reads.
fn bank_of<'a>(handed: &'a Handed, set: &Set, o: usize) -> &'a Bank {
    let own = handed.banks[o].as_deref();
    let bank = match tables::bank(set.tables[o]) {
        Some(bank) => Some(bank),
        None => own,
    };
    bank.unwrap_or_else(|| table::basics())
}

#[inline(always)]
fn all_of_it<E: Eight>(
    mut stage: Stage<'_>,
    desk: &mut Desk,
    room: &mut Room,
    voices: &mut [Voice],
    set: &Set,
    sum: &mut [Line; 2],
) {
    kernel::work::<E>(&mut stage, desk);
    after::work::<E>(&mut stage, desk, room, voices, set, sum);
}

#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn aim_all<E: Eight>(
    voices: &mut [Voice],
    notes: &mut [Notes],
    set: &Set,
    hands: &Hands,
    curves: &Curves,
    seconds: f32,
    n: usize,
) {
    for (v, note) in voices.iter_mut().zip(notes) {
        if v.life != Life::Over {
            v.aim::<E>(note, (set, hands, curves), seconds, n);
        }
    }
}

impl Plugin for WavetableSynth {
    fn kind(&self) -> PluginKind {
        PluginKind::Instrument
    }
    fn name(&self) -> &str {
        "Wavetable Synth"
    }

    fn prepare(&mut self, sample_rate: f32, max_block: usize) {
        // Not on the audio thread, where they would be late.
        tables::ready();
        table::basics();
        filters::ready();
        self.rate = sample_rate.max(8_000.0);
        self.pace.prepare(self.rate);
        self.let_them();
        self.knobs.iter_mut().for_each(Glide::arrive);
        self.moving.clear();
        self.voices.fill(Voice::default());
        self.lines.give_all();
        (self.bend, self.wheel, self.pressure) = (0.0, 0.0, 0.0);
        self.pedal = false;
        self.hands = Hands::default();
        self.rounds = [Round::new(); LFOS];
        (self.at, self.ticks, self.down_keys, self.count) = (0, 0, 0, 0);
        (self.last_tone, self.newest) = (None, 0);
        self.down.clear();
        self.still = [[0.0; 2]; 2];
        // What does not move, and what moves slower than six times a second.
        self.settle = (-std::f32::consts::TAU * 6.0 / self.rate).exp();
        self.awake = false;
        self.hush = Hush {
            open: [1.0; 2],
            wanted: false,
        };
        self.volume = [db2lin(self.knob(params::VOLUME)) * HEADROOM; 2];
        *self.set = empty_set();
        (self.times, self.tick) = rates(self.knob(params::QUALITY), self.rate);
        self.stale = true;
        self.rack.prepare(self.rate, max_block);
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
            p.value = self.said[p.id as usize];
        }
        all
    }

    fn set_param(&mut self, id: u32, value: f32) {
        self.turn(id, value);
    }

    fn turn(&mut self, id: u32, value: f32) {
        let Some(Some((least, most, how))) = self.range.get(id as usize).copied() else {
            return;
        };
        if !value.is_finite() {
            return;
        }
        let value = value.clamp(least, most);
        let value = if how == Turns::Glides {
            value
        } else {
            value.round()
        };
        self.said[id as usize] = value;
        let knob = &mut self.knobs[id as usize];
        if rack::has(id) {
            *knob = Glide::at(value);
            self.rack.turn(id, value);
            return;
        }
        let over = self.pace.over();
        match how {
            // Nothing has been heard yet, so nobody has to wait.
            Turns::Waits if over > 0 => {
                if !self.waiting.contains(&(id as u16)) {
                    self.waiting.push(id as u16);
                }
                return;
            }
            Turns::Waits | Turns::Steps => *knob = Glide::at(value),
            Turns::Glides => {
                let moved = !knob.still();
                knob.go(value, over);
                if !moved && !knob.still() {
                    self.moving.push(id as u16);
                }
            }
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
        self.rack.song(song);
    }

    fn takes_state(&self) -> Option<Arc<dyn TakesState>> {
        Some(Arc::clone(&self.keeper) as Arc<dyn TakesState>)
    }

    fn watch(&self) -> Option<Arc<Watch>> {
        Some(Arc::clone(&self.watch))
    }

    fn all_notes_off(&mut self) {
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
    Box::new(WavetableSynth::new())
}
