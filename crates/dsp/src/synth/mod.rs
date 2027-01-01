//! **The synth.** Two oscillators, each as many times over as it is told, a sub
//! and noise, a filter, three envelopes, two LFOs and sixteen things that can be
//! moved by something; sixteen voices, and somebody to play them.
//!
//! | | |
//! |---|---|
//! | [`param`] | the knobs, by number |
//! | [`osc`] | the waves, and why they do not whistle |
//! | [`filter`] | six filters and the drive before them |
//! | [`env`] | an envelope, straight or bent |
//! | [`matrix`] | what can move what |
//! | [`voice`] | one note: all of those together, sixteen samples at a time |
//! | [`graph`] | what goes into what inside a note, and the effects there can be in it |
//! | [`boxes`] | those effects |
//! | [`arp`] | the keys that are down, one after another |
//! | [`ensemble`] | the chorus |
//! | [`presets`] | the sounds that come with it |
//! | [`plain`] | the synth as it was when it had eighteen knobs |
//!
//! # Two engines
//!
//! While every knob after the first eighteen is where it rests, the notes are
//! played by [`plain`], which is the old code, so nothing made before sounds
//! any different. The first of the others to be moved hands the notes that are
//! sounding over to the new engine, in the middle of their waves, and the new
//! one plays the same knobs the same way but for the last decibel of what a
//! sampled edge adds. The seam is levelled over a few milliseconds
//! ([`PolySynth::seam`]).
//!
//! # The same thing twice
//!
//! Nothing here depends on how the host cuts its blocks up: the new engine
//! counts sixteens of its own from when it was prepared. What differs from note
//! to note (where the waves of a unison begin, the drift, the source called
//! *Chance*) is drawn from how many notes there have been since the transport
//! stopped, so a song bounced twice is the same file twice.

pub mod arp;
#[cfg(test)]
mod bench;
mod boxes;
pub(crate) mod ensemble;
pub mod env;
pub(crate) mod fast;
pub mod filter;
pub mod graph;
pub mod matrix;
pub(crate) mod osc;
pub use self::osc::drawn;
pub mod param;
mod plain;
pub mod presets;
mod voice;
mod wave;
pub use self::voice::strewn;

use std::sync::Arc;

use applause_plugin::{
    NoteEvent, NoteExpr, ParamInfo, Plugin, PluginKind, Slurs, SongPosition, Watch,
};

use self::arp::{Arp, Order, Ways};
use self::ensemble::{Ensemble, Swayed};
use self::env::Stage;
use self::matrix::{Dest, Route, Source};
use self::osc::{Ramp, TICK};
use self::plain::Plain;
use self::voice::{Hands, Lfo, Racks, Set, Voice};
use crate::effects::common::{lands_as_it_did, Glide, Pace};
use crate::effects::lfo::{round_beats, Round, Shape};
use crate::parts::pace::{ratio, NOTE, QUICK, SONG};
use crate::parts::wide::Path;

pub const N_VOICES: usize = 16;
/// How many copies of an oscillator there can be.
pub const UNISON: usize = 8;
const SLOTS: usize = param::SLOTS as usize;

/// The output of a voice at full tilt, times this, so that a chord has room.
const HEADROOM: f32 = 0.3;

/// What [`Plugin::watch`] is told, once a block: the newest note, and how many
/// there are.
pub mod told {
    /// Voices sounding.
    pub const VOICES: usize = 0;
    /// The pitch it is at, as a note number with a fraction.
    pub const TONE: usize = 1;
    pub const VELOCITY: usize = 2;
    /// Where the filter is, in Hz, its Q, and the drive.
    pub const CUTOFF: usize = 3;
    pub const Q: usize = 4;
    pub const DRIVE: usize = 5;
    /// Places along the line of waves, and the widths, of both oscillators.
    pub const PLACE: usize = 6;
    pub const WIDTH: usize = 8;
    /// The three envelopes (amp, filter, free): which stage, how much of its
    /// time is over, and the level.
    pub const ENV: usize = 10;
    /// The two LFOs, −1 to 1.
    pub const LFO: usize = 19;
    pub const WHEEL: usize = 21;
    pub const PRESSURE: usize = 22;
    pub const COUNT: usize = 23;
}

/// The bend wheel.
#[derive(Clone, Copy, Debug)]
struct Bend {
    /// From −1 to 1.
    at: f32,
    /// What that makes of a frequency over the two semitones it always had.
    times: f32,
}

impl Bend {
    const NONE: Self = Self {
        at: 0.0,
        times: 1.0,
    };

    fn new(value: i16) -> Self {
        let at = value as f32 / 8192.0;
        Self {
            at,
            times: 2f32.powf(at * 2.0 / 12.0),
        }
    }
}

pub struct PolySynth {
    rate: f32,
    knobs: [Glide; param::COUNT],
    rest: [f32; param::COUNT],
    /// From where to where each goes, and whether in steps.
    range: [(f32, f32, bool); param::COUNT],
    moving: bool,
    pace: Pace,

    /// Which engine plays.
    rich: bool,
    plain: Plain,
    voices: [Voice; N_VOICES],
    /// What the voices keep for the graph.
    racks: Racks,
    set: Set,
    /// A knob has moved since `set` was worked out.
    stale: bool,

    bend: Bend,
    pedal: bool,
    slurs: Slurs,
    wheel: f32,
    pressure: f32,
    hands: Hands,
    rounds: [Round; 2],
    tempo: f64,

    /// How far into its sixteen the new engine is.
    at: usize,
    /// The level over them, and where it was last.
    level: Ramp,
    loud: f32,
    swayed: Swayed,
    ensemble: Ensemble,
    /// Keys that are down, oldest first, for playing one note at a time.
    keys: [u8; 16],
    down: usize,
    arp: Arp,
    /// Whether it is what plays.
    arping: bool,
    /// Notes ever, and since the transport stopped.
    clock: u64,
    count: u32,
    last_tone: Option<f32>,
    newest: usize,

    /// The last samples out, and what is left of the step between the two
    /// engines, or between one preset and the next.
    last: [f32; 2],
    seam: [f32; 2],
    watch: Arc<Watch>,
}

/// **What a new one is told**: how long its release is, which is not what one
/// that is told nothing has. Why, is said at
/// [`strings::fresh`](crate::strings::fresh).
pub fn fresh() -> Vec<(u32, f32)> {
    vec![(param::RELEASE, param::FRESH_RELEASE)]
}

impl PolySynth {
    pub fn new() -> Self {
        let mut rest = [0.0; param::COUNT];
        let mut range = [(0.0, 1.0, false); param::COUNT];
        for info in param::infos(|_| 0.0) {
            rest[info.id as usize] = info.default;
            range[info.id as usize] = param::range(&info);
        }
        let mut knobs = rest.map(Glide::at);
        // What a project from before heard, which says nothing about it.
        knobs[param::RELEASE as usize] = Glide::at(param::OLD_RELEASE);
        Self {
            rate: 48_000.0,
            knobs,
            rest,
            range,
            moving: false,
            pace: Pace::default(),
            rich: false,
            plain: Plain::new(),
            voices: [Voice::default(); N_VOICES],
            racks: Racks::default(),
            set: set(&knobs, 48_000.0, 120.0),
            stale: true,
            bend: Bend::NONE,
            pedal: false,
            slurs: Slurs::default(),
            wheel: 0.0,
            pressure: 0.0,
            hands: Hands::default(),
            rounds: [Round::new(); 2],
            tempo: 120.0,
            at: 0,
            level: Ramp::default(),
            loud: 0.0,
            swayed: Swayed::default(),
            ensemble: Ensemble::new(),
            keys: [0; 16],
            down: 0,
            arp: Arp::default(),
            arping: false,
            clock: 0,
            count: 0,
            last_tone: None,
            newest: 0,
            last: [0.0; 2],
            seam: [0.0; 2],
            watch: Watch::new(told::COUNT),
        }
    }

    /// Whether nothing is in use that the old synth did not have.
    fn is_plain(&self) -> bool {
        let new = param::LAST_OLD as usize + 1..;
        let mut pairs = self.knobs[new.clone()].iter().zip(&self.rest[new]);
        pairs.all(|(k, rest)| k.still() && k.now() == *rest)
    }

    /// Where a knob has got to.
    fn at(&self, id: u32) -> f32 {
        self.knobs[id as usize].now()
    }

    // -- the old engine --

    fn plain_set(&self) -> plain::Set {
        let env = |ids: [u32; 4]| ids.map(|id| self.at(id));
        plain::Set {
            sr: self.rate,
            wave: self.at(param::WAVE) as u32,
            pwm: self.at(param::PWM),
            amp: env([param::ATTACK, param::DECAY, param::SUSTAIN, param::RELEASE]),
            filt: env([
                param::FENV_ATTACK,
                param::FENV_DECAY,
                param::FENV_SUSTAIN,
                param::FENV_RELEASE,
            ]),
            cutoff: self.at(param::CUTOFF),
            q: self.at(param::RESONANCE),
            env_amount: self.at(param::ENV_AMOUNT),
            vel_filter: self.at(param::VEL_FILTER),
            lfo_rate: self.at(param::LFO_RATE),
            lfo_pitch: self.at(param::LFO_PITCH),
            lfo_cutoff: self.at(param::LFO_CUTOFF),
        }
    }

    fn play_plain(&mut self, l: &mut [f32], r: &mut [f32], notes: &[NoteEvent]) {
        let mut set = self.plain_set();
        self.plain.begin(&set, self.wheel);
        l.fill(0.0);
        let mut level = self.knobs[param::LEVEL as usize];
        let (mut from, mut next) = (0, 0);
        while from < l.len() {
            while let Some(e) = notes.get(next).filter(|e| e.frame() as usize <= from) {
                self.hear(e);
                next += 1;
            }
            let mut to = notes
                .get(next)
                .map_or(l.len(), |e| (e.frame() as usize).min(l.len()));
            if self.moving {
                // Small steps: some of what moves is not smoothed after this.
                to = to.min(from + 4);
            }
            if self.plain.sounding() {
                let mix = &mut l[from..to];
                self.plain.add(mix, &set, &self.bend, self.wheel);
                match level.still() {
                    true => {
                        let level = level.now() * HEADROOM;
                        mix.iter_mut().for_each(|x| *x *= level);
                    }
                    false => mix.iter_mut().for_each(|x| *x *= level.next() * HEADROOM),
                }
            } else if self.moving {
                level.skip((to - from) as u32);
            }
            if self.moving {
                self.go_on((to - from) as u32);
                set = self.plain_set();
            }
            from = to;
        }
        // What is left after the last sample is for the next block to see to.
        for e in &notes[next.min(notes.len())..] {
            self.hear(e);
        }
        r.copy_from_slice(l);
    }

    /// Every knob that is moving goes on by `n` samples.
    fn go_on(&mut self, n: u32) {
        self.moving = false;
        for k in &mut self.knobs {
            if !k.still() {
                k.skip(n);
                self.moving |= !k.still();
            }
        }
        self.stale = true;
    }

    // -- what comes in --

    fn hear(&mut self, e: &NoteEvent) {
        match *e {
            NoteEvent::On {
                pitch, velocity, ..
            } => {
                self.press(pitch);
                self.arp.press(pitch, velocity);
                let from = self.slurs.arrives(pitch);
                let (rich, arping) = (self.rich, self.arping);
                let goes_on = !arping
                    && from.is_some_and(|from| match rich {
                        true => self.slur(from, pitch),
                        false => self.plain.slur(from, pitch),
                    });
                match rich {
                    _ if goes_on => {}
                    true if arping => {}
                    true => self.strike(pitch, velocity),
                    false => self.plain.note_on(pitch, velocity),
                }
            }
            NoteEvent::Off { pitch, .. } => {
                self.lift(pitch);
                self.arp.lift(pitch, self.pedal);
                let goes_on = self.slurs.leaves(pitch);
                match self.rich {
                    true if self.arping => {}
                    _ if goes_on => {}
                    true => self.let_go(pitch),
                    false => self.plain.note_off(pitch, self.pedal),
                }
            }
            NoteEvent::PitchBend { value, .. } => self.bend = Bend::new(value),
            NoteEvent::Cc {
                controller: 1,
                value,
                ..
            } => self.wheel = value as f32 / 127.0,
            NoteEvent::Cc {
                controller: 64,
                value,
                ..
            } => {
                let was = std::mem::replace(&mut self.pedal, value >= 64);
                if was && !self.pedal {
                    self.plain.pedal_up();
                    self.arp.pedal_up();
                    for v in self.voices.iter_mut().filter(|v| !v.held) {
                        v.release();
                    }
                }
            }
            // All sound off, all notes off: what a keyboard's panic button
            // sends.
            NoteEvent::Cc {
                controller: 120 | 123,
                ..
            } => self.all_notes_off(),
            NoteEvent::Cc { .. }
            | NoteEvent::ProgramChange { .. }
            | NoteEvent::Mark { .. }
            | NoteEvent::Length { .. }
            | NoteEvent::Lift { .. } => {}
            NoteEvent::Slur { .. } => self.slurs.hear(e),
            NoteEvent::ChannelPressure { value, .. } => self.pressure = value as f32 / 127.0,
            NoteEvent::Expression {
                pitch,
                which,
                value,
                ..
            } => match self.rich {
                false => self.plain.expression(pitch, which, value),
                true => {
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
            },
        }
    }

    fn press(&mut self, pitch: u8) {
        self.lift(pitch);
        if self.down == self.keys.len() {
            self.keys.copy_within(1.., 0);
            self.down -= 1;
        }
        self.keys[self.down] = pitch;
        self.down += 1;
    }

    fn lift(&mut self, pitch: u8) {
        if let Some(k) = self.keys[..self.down].iter().position(|k| *k == pitch) {
            self.keys.copy_within(k + 1..self.down, k);
            self.down -= 1;
        }
    }

    // -- the new engine --

    fn one_at_a_time(&self) -> bool {
        matches!(self.at(param::PLAY) as u32, 1 | 2)
    }

    /// What the arpeggio does at sample `from` of the block. Returns how many
    /// samples there are until it may do something again.
    fn step(&mut self, from: usize) -> usize {
        let ways = Ways {
            order: Order::at(self.at(param::ARP_ORDER)),
            step: arp::step(self.at(param::ARP_RATE)),
            octaves: self.at(param::ARP_OCTAVES) as usize,
            length: self.at(param::ARP_LENGTH).into(),
        };
        let seed = self.count;
        let next = self.arp.next(&ways, from, self.tempo, self.rate, seed);
        if let Some(pitch) = next.let_go {
            self.drop(pitch);
        }
        if let Some((pitch, velocity)) = next.strike {
            self.strike(pitch, velocity);
        }
        next.wait
    }

    /// Let go of a note whatever the pedal does: that holds the chord, and not
    /// what is made of it.
    fn drop(&mut self, pitch: u8) {
        for v in self.voices.iter_mut().filter(|v| v.held) {
            if v.pitch == pitch {
                v.held = false;
                v.release();
            }
        }
    }

    fn strike(&mut self, pitch: u8, velocity: f32) {
        self.clock += 1;
        self.count = self.count.wrapping_add(1);
        if std::mem::take(&mut self.stale) {
            self.refresh();
        }
        let legato = self.at(param::PLAY) as u32 == 2;
        if self.one_at_a_time() {
            for v in &mut self.voices[1..] {
                v.release();
            }
            let v = &mut self.voices[0];
            if v.sounding() {
                // Tied to the last one only while that one's key is down.
                let tied = v.held && self.down > 1;
                v.age = self.clock;
                v.go_to(
                    &self.set,
                    pitch,
                    velocity,
                    !(legato && tied),
                    tied || !legato,
                );
                (self.newest, self.last_tone) = (0, Some(pitch.into()));
                return;
            }
        }
        let most = self.most();
        // One with nothing to do; or one that only rings on; or the one let go of
        // longest ago; or the oldest.
        let worth = |v: &Voice| match v.amp.stage {
            Stage::Idle if !v.ringing => (0, v.age),
            Stage::Idle => (1, v.age),
            Stage::Release => (2, v.age),
            _ => (3, v.age),
        };
        let voices = self.voices[..most].iter().enumerate();
        let slot = voices.min_by_key(|(_, v)| worth(v)).map_or(0, |(k, _)| k);
        let from = self.last_tone.filter(|_| self.set.glide > 0.0 && !legato);
        // Where a slide has got to, if the last note was still on its way.
        let from = from.map(|to| match self.voices[self.newest].sounding() {
            true => self.voices[self.newest].tone(),
            false => to,
        });
        let v = &mut self.voices[slot];
        v.age = self.clock;
        let (set, hands) = (&self.set, &self.hands);
        let rack = self.racks.of(slot);
        v.start(
            set, hands, pitch, velocity, from, self.count, self.at, rack,
        );
        (self.newest, self.last_tone) = (slot, Some(pitch.into()));
    }

    /// Go on to `pitch` with the voice that has `from`, as one key after another
    /// does in legato. Whether there was one.
    fn slur(&mut self, from: u8, pitch: u8) -> bool {
        if std::mem::take(&mut self.stale) {
            self.refresh();
        }
        let has = |v: &(usize, &mut Voice)| v.1.held && v.1.pitch == from && v.1.sounding();
        let all = self.voices.iter_mut().enumerate();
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
        if self.one_at_a_time() && self.down > 0 && self.voices[0].pitch == pitch {
            // Back to the key that was down before it.
            let back = self.keys[self.down - 1];
            if self.voices[0].sounding() && self.voices[0].held {
                let v = &mut self.voices[0];
                v.go_to(&self.set, back, v.velocity, false, true);
                self.last_tone = Some(back.into());
                return;
            }
        }
        for v in &mut self.voices {
            if v.pitch == pitch && v.held {
                v.held = false;
                if !self.pedal {
                    v.release();
                }
            }
        }
    }

    /// Take in where the knobs are, and let go of voices there are not to be.
    fn refresh(&mut self) {
        self.set = set(&self.knobs, self.rate, self.tempo);
        let arping = self.at(param::PLAY) as u32 == 3;
        let most = match arping != self.arping {
            // Whoever was playing lets go of everything.
            true => 0,
            false => self.most(),
        };
        self.arping = arping;
        if !arping {
            self.arp.drop();
        }
        for v in &mut self.voices[most..] {
            v.held = false;
            v.release();
        }
    }

    /// How many notes there can be at once.
    fn most(&self) -> usize {
        match self.one_at_a_time() {
            true => 1,
            false => (self.at(param::VOICES) as usize).clamp(1, N_VOICES),
        }
    }

    /// The beginning of a sixteen: knobs, LFOs, and every voice's samples.
    fn tick(&mut self, frame: usize, since: usize) {
        if self.moving {
            self.go_on(TICK as u32);
        }
        if std::mem::take(&mut self.stale) {
            self.refresh();
        }
        let near = |now: &mut f32, to: f32| *now += (to - *now) * 0.15;
        let bend = self.bend.at * self.at(param::BEND);
        near(&mut self.hands.bend, bend);
        near(&mut self.hands.wheel, self.wheel);
        near(&mut self.hands.pressure, self.pressure);
        for (n, round) in self.rounds.iter_mut().enumerate() {
            let (sync, division) = [
                (param::LFO_SYNC, param::LFO_DIVISION),
                (param::LFO_2_SYNC, param::LFO_2_DIVISION),
            ][n];
            let beats = (self.knobs[sync as usize].now() == SONG)
                .then(|| round_beats(self.knobs[division as usize].now()));
            // Where the song says it is at the end of these sixteen.
            let l = &self.set.lfo[n];
            self.hands.turns[n] = round.next(frame + TICK, since, beats, l.rate, self.rate);
        }
        self.hands.quicks.go_on(&self.set);
        self.hands.wires = self.racks.go_on(&self.set);
        let racks = self.racks.all();
        voice::tick(&mut self.voices, racks, &self.set, &self.hands, 0);
        let sounding = self.voices.iter().any(|v| v.live);
        self.swayed = self.ensemble.tick(self.at(param::CHORUS), sounding);
        let level = self.at(param::LEVEL) * HEADROOM;
        self.level = Ramp::new(std::mem::replace(&mut self.loud, level), level, 0);
    }

    fn play_rich(&mut self, l: &mut [f32], r: &mut [f32], notes: &[NoteEvent]) {
        l.fill(0.0);
        r.fill(0.0);
        let (mut from, mut next) = (0, 0);
        while from < l.len() {
            if self.at == 0 {
                self.tick(from, TICK);
            }
            while let Some(e) = notes.get(next).filter(|e| e.frame() as usize <= from) {
                self.hear(e);
                next += 1;
            }
            let until = notes.get(next).map_or(l.len(), |e| e.frame() as usize);
            let mut to = until.min(l.len()).min(from + TICK - self.at);
            if self.arping {
                to = from + self.step(from).min(to - from);
                self.arp.go_on(to - from, self.tempo, self.rate);
            }
            let here = self.at..self.at + to - from;
            self.at = (self.at + to - from) % TICK;
            if !self.swayed.on && !self.voices.iter().any(|v| v.live) {
                from = to;
                continue;
            }
            for v in self.voices.iter().filter(|v| v.live) {
                for (x, o) in l[from..to].iter_mut().zip(&v.out[0][here.clone()]) {
                    *x += o;
                }
                for (x, o) in r[from..to].iter_mut().zip(&v.out[1][here.clone()]) {
                    *x += o;
                }
            }
            if self.swayed.on {
                let (l, r) = (&mut l[from..to], &mut r[from..to]);
                self.ensemble.add(&self.swayed, here.start, l, r);
            }
            let pairs = l[from..to].iter_mut().zip(&mut r[from..to]);
            for (k, (l, r)) in here.zip(pairs) {
                let level = self.level.at(k);
                *l *= level;
                *r *= level;
            }
            from = to;
        }
        for e in &notes[next.min(notes.len())..] {
            self.hear(e);
        }
    }

    /// Go over to the other engine, notes and all.
    fn change_over(&mut self, rich: bool) {
        self.rich = rich;
        let wave = self.at(param::WAVE) as u32;
        let notes = match rich {
            true => self.plain.hand_over(wave),
            false => self.voices.map(|v| v.hand_over()),
        };
        if rich {
            self.set = set(&self.knobs, self.rate, self.tempo);
            self.at = 0;
            self.loud = self.at(param::LEVEL) * HEADROOM;
            self.hands.bend = self.bend.at * self.at(param::BEND);
            (self.hands.wheel, self.hands.pressure) = (self.wheel, self.pressure);
            for (k, (v, n)) in self.voices.iter_mut().zip(notes).enumerate() {
                *v = Voice::default();
                if let Some(n) = n {
                    v.adopt(&self.set, &self.hands, n, k as u32 + 1);
                    self.clock = self.clock.max(n.age);
                }
            }
        } else {
            self.plain.adopt(notes, wave);
            self.voices = [Voice::default(); N_VOICES];
        }
        self.seam = [f32::NAN; 2];
    }

    /// Level the step between what played last and what plays now.
    fn level_seam(&mut self, l: &mut [f32], r: &mut [f32]) {
        for (n, out) in [l, r].into_iter().enumerate() {
            let seam = &mut self.seam[n];
            if seam.is_nan() {
                *seam = self.last[n] - out[0];
            }
            if *seam != 0.0 {
                for x in out.iter_mut() {
                    *x += *seam;
                    *seam *= 0.985;
                }
                if seam.abs() < 1e-7 {
                    *seam = 0.0;
                }
            }
        }
    }

    /// Say what the newest note is doing. Nothing sounding is always the same.
    fn tell(&self) {
        let mut say = [0.0f32; told::COUNT];
        let mut env = |n: usize, (stage, t, level): (Stage, f32, f32)| {
            let at = told::ENV + 3 * n;
            say[at..at + 3].copy_from_slice(&[stage as u8 as f32, t, level]);
        };
        let wave = param::place(self.at(param::WAVE), self.at(param::MORPH));
        if self.rich {
            let on = self.voices.iter().filter(|v| v.sounding());
            let sounding = on.clone().count();
            if let Some(v) = on.max_by_key(|v| v.age) {
                for (n, e) in [&v.amp, &v.filt, &v.free].into_iter().enumerate() {
                    env(n, (e.stage, e.t, e.level));
                }
                say[told::VOICES] = sounding as f32;
                say[told::TONE] = v.seen.tone;
                say[told::VELOCITY] = v.velocity;
                say[told::CUTOFF] = v.seen.cutoff;
                say[told::Q] = v.seen.q;
                say[told::DRIVE] = v.seen.drive;
                say[told::PLACE..][..2].copy_from_slice(&v.seen.place);
                say[told::WIDTH..][..2].copy_from_slice(&v.seen.width);
                say[told::LFO..][..2].copy_from_slice(&v.seen.lfo);
                say[told::WHEEL] = (self.hands.wheel + v.modulation).min(1.0);
                say[told::PRESSURE] = self.hands.pressure.max(v.pressure);
            }
        } else if let Some(v) = self.plain.newest() {
            let set = self.plain_set();
            // How much of a straight stretch is over can be read off its level.
            let t = |(stage, level): (Stage, f32), s: f32| match stage {
                Stage::Attack => level,
                Stage::Decay => (1.0 - level) / (1.0 - s).max(1e-3),
                Stage::Release => 1.0 - level,
                _ => 0.0,
            };
            env(0, (v.amp.0, t(v.amp, set.amp[2]), v.amp.1));
            env(1, (v.filt.0, t(v.filt, set.filt[2]), v.filt.1));
            let octaves =
                v.filt.1 * set.env_amount + v.velocity * set.vel_filter + v.lfo * set.lfo_cutoff;
            let highest = (set.sr * 0.45).max(20.0);
            say[told::VOICES] = v.sounding as f32;
            say[told::TONE] = v.pitch + self.bend.at * 2.0;
            say[told::VELOCITY] = v.velocity;
            say[told::CUTOFF] = (set.cutoff * octaves.exp2()).clamp(20.0, highest);
            say[told::Q] = set.q;
            say[told::PLACE..][..2].copy_from_slice(&[wave, 2.0]);
            say[told::WIDTH..][..2].copy_from_slice(&[set.pwm, 0.5]);
            say[told::LFO] = v.lfo;
            say[told::WHEEL] = self.wheel;
            say[told::PRESSURE] = self.pressure;
        }
        self.watch.tell(&say);
    }
}

/// The knobs as the voices want them.
fn set(knobs: &[Glide; param::COUNT], rate: f32, tempo: f64) -> Set {
    let at = |id: u32| knobs[id as usize].now();
    let on = |id: u32| at(id) >= 0.5;
    let env = |ids: [u32; 5]| {
        let [attack, decay, sustain, release, curve] = ids.map(at);
        env::Shape {
            attack,
            decay,
            sustain,
            release,
            curve,
        }
    };
    let slots: [Route; SLOTS] = std::array::from_fn(|n| {
        let n = n as u32;
        let (from, amount) = (Source::at(at(param::source(n))), at(param::amount(n)));
        let to = Dest::at(at(param::dest(n)));
        let reach = to.reach(amount);
        match from != Source::Off && amount != 0.0 {
            true => Route { from, to, reach },
            false => Route::default(),
        }
    });
    let from = |s: Source| slots.iter().any(|r| r.from == s);
    let to = |d: Dest| slots.iter().any(|r| r.from != Source::Off && r.to == d);
    let wheel_vibrato = match from(Source::Wheel) {
        true => 0.0,
        false => plain::WHEEL_VIBRATO,
    };
    let lfo = |[hz, shape, sync, division, fade, together, times, tone]: [u32; 8], used: bool| {
        let rate = match at(sync) {
            NOTE => 0.0,
            SONG => (tempo / 60.0 / round_beats(at(division))) as f32,
            param::TONE => at(tone),
            _ => at(hz),
        };
        let ratio = (at(sync) == NOTE).then(|| ratio(at(times)));
        Lfo {
            shape: Shape::at(at(shape)),
            rate,
            fade: at(fade),
            // Every note has a frequency of its own.
            together: on(together) && ratio.is_none(),
            used,
            quick: used && (ratio.is_some() || rate >= QUICK),
            ratio,
        }
    };
    let lfo = [
        lfo(
            [
                param::LFO_RATE,
                param::LFO_SHAPE,
                param::LFO_SYNC,
                param::LFO_DIVISION,
                param::LFO_FADE,
                param::LFO_TOGETHER,
                param::LFO_RATIO,
                param::LFO_HZ,
            ],
            true,
        ),
        lfo(
            [
                param::LFO_2_RATE,
                param::LFO_2_SHAPE,
                param::LFO_2_SYNC,
                param::LFO_2_DIVISION,
                param::LFO_2_FADE,
                param::LFO_2_TOGETHER,
                param::LFO_2_RATIO,
                param::LFO_2_HZ,
            ],
            from(Source::Lfo2),
        ),
    ];
    // What is a line of samples is seen to by itself.
    let mut quicks = [Route::default(); SLOTS];
    let mut routes = [Route::default(); SLOTS];
    let mut routed = 0;
    for (slot, quick) in slots.iter().zip(&mut quicks) {
        match slot.from {
            Source::Off => {}
            Source::Lfo1 if lfo[0].quick => *quick = *slot,
            Source::Lfo2 if lfo[1].quick => *quick = *slot,
            from if from.sounds() => *quick = *slot,
            _ => {
                routes[routed] = *slot;
                routed += 1;
            }
        }
    }
    let tune = |octave: u32, semi: u32, fine: u32| at(octave) * 12.0 + at(semi) + at(fine) * 0.01;
    // The second oscillator has the first one's copies until it is given some.
    let own = at(param::UNISON_2) >= 1.0;
    let unison = |n: usize| {
        let (copies, detune, spread) = match n == 1 && own {
            true => (param::UNISON_2, param::DETUNE_2, param::SPREAD_2),
            false => (param::UNISON, param::DETUNE, param::SPREAD),
        };
        let copies = (at(copies) as usize).clamp(1, UNISON);
        (copies, at(detune), at(spread))
    };
    let unison = [unison(0), unison(1)];
    let wide = unison.map(|(copies, _, spread)| copies > 1 && spread > 0.0);
    let sides = [0, 1].map(|n| {
        let (copies, _, spread) = unison[n];
        let each = 1.0 / (copies as f32).sqrt();
        let mut sides = [[each; UNISON]; 2];
        if wide[n] {
            for (k, off) in voice::strewn(copies).into_iter().enumerate() {
                // Every other one is on the far side, so that flat is not left
                // and sharp right.
                let pan = spread * if k % 2 == 1 { -off } else { off };
                sides[0][k] = each * (1.0 - pan).max(0.0).sqrt();
                sides[1][k] = each * (1.0 + pan).max(0.0).sqrt();
            }
        }
        sides
    });
    let colour = at(param::NOISE_COLOUR);
    // Dark is what is under a corner, bright what is over one.
    let corner = match colour {
        c if c < 0.0 => 18_000.0 * (0.012f32).powf(-c),
        c => 30.0 * (200f32).powf(c),
    };
    let follow = 1.0 - (-std::f32::consts::TAU * corner / rate).exp();
    // About as loud whatever is left of it.
    let colour = match colour {
        0.0 => [1.0, 0.0, 0.0],
        c if c < 0.0 => [follow, 0.7 * (2.0 / follow - 1.0).sqrt().min(9.0), 0.0],
        _ => [follow, 0.0, 1.0],
    };
    Set {
        rate,
        a4: 440.0 / rate,
        place: [
            param::place(at(param::WAVE), at(param::MORPH)),
            param::place(at(param::WAVE_2), at(param::MORPH_2)),
        ],
        width: [at(param::PWM), at(param::PWM_2)],
        tune: [
            tune(param::OCTAVE, param::SEMI, param::FINE),
            tune(param::OCTAVE_2, param::SEMI_2, param::FINE_2),
        ],
        level: [at(param::OSC_LEVEL), at(param::OSC_LEVEL_2)],
        sub: at(param::SUB_LEVEL),
        sub_place: [0.0, 1.0, 3.0][(at(param::SUB_WAVE) as usize).min(2)],
        sub_tune: 12.0 * at(param::SUB_OCTAVE),
        noise: at(param::NOISE),
        colour,
        sync: on(param::SYNC),
        cross: at(param::CROSS),
        ring: at(param::RING),
        copies: unison.map(|u| u.0),
        detune: unison.map(|u| u.1),
        own,
        apart: unison.map(|(copies, detune, _)| voice::apart(copies, detune)),
        sides,
        wide: wide[0] || wide[1],
        kind: filter::Kind::at(at(param::FILTER)),
        cutoff: at(param::CUTOFF),
        q: at(param::RESONANCE),
        drive: at(param::DRIVE),
        key_track: at(param::KEY_TRACK),
        env_amount: at(param::ENV_AMOUNT),
        vel_filter: at(param::VEL_FILTER),
        filter_fm: at(param::FILTER_FM),
        low_cut: at(param::LOW_CUT),
        cuts: at(param::LOW_CUT) > filter::NO_CUT || to(Dest::LowCut),
        amp: env([
            param::ATTACK,
            param::DECAY,
            param::SUSTAIN,
            param::RELEASE,
            param::CURVE,
        ]),
        filt: env([
            param::FENV_ATTACK,
            param::FENV_DECAY,
            param::FENV_SUSTAIN,
            param::FENV_RELEASE,
            param::FENV_CURVE,
        ]),
        free: env([
            param::MENV_ATTACK,
            param::MENV_DECAY,
            param::MENV_SUSTAIN,
            param::MENV_RELEASE,
            param::MENV_CURVE,
        ]),
        free_used: from(Source::FreeEnv),
        lfo,
        lfo_pitch: at(param::LFO_PITCH),
        lfo_cutoff: at(param::LFO_CUTOFF),
        wheel_vibrato,
        routes,
        routed,
        quick: lfo[0].quick
            || to(Dest::Phase)
            || to(Dest::Phase2)
            || quicks.iter().any(|r| r.from != Source::Off),
        quicks,
        path: Path::best(),
        crossed: at(param::CROSS) > 0.0 || to(Dest::Cross),
        drift: at(param::DRIFT),
        velocity: at(param::VELOCITY),
        glide: at(param::GLIDE),
        // One note at a time stays where it is.
        strewn: match at(param::PLAY) as u32 {
            1 | 2 => 0.0,
            _ => at(param::WIDTH),
        },
        graph: graph::Plan::read(at),
        wires: std::array::from_fn(|n| at(param::wire_level(n))),
        fx: std::array::from_fn(|n| [0, 1, 2, 3].map(|k| at(param::fx_knob(n, k)))),
    }
}

impl Default for PolySynth {
    fn default() -> Self {
        Self::new()
    }
}

impl Plugin for PolySynth {
    fn kind(&self) -> PluginKind {
        PluginKind::Instrument
    }
    fn name(&self) -> &str {
        "PolySynth"
    }

    fn prepare(&mut self, sample_rate: f32, _max_block: usize) {
        self.rate = sample_rate.max(1.0);
        self.pace.prepare(self.rate);
        self.knobs.iter_mut().for_each(Glide::arrive);
        self.moving = false;
        self.plain.clear();
        self.voices = [Voice::default(); N_VOICES];
        (self.bend, self.pedal) = (Bend::NONE, false);
        (self.wheel, self.pressure) = (0.0, 0.0);
        self.hands = Hands::default();
        self.rounds = [Round::new(); 2];
        (self.at, self.down, self.count) = (0, 0, 0);
        self.arp = Arp::default();
        (self.last_tone, self.newest) = (None, 0);
        (self.last, self.seam) = ([0.0; 2], [0.0; 2]);
        self.ensemble.prepare(self.rate);
        self.racks.prepare(self.rate);
        self.loud = self.at(param::LEVEL) * HEADROOM;
        self.stale = true;
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], notes: &[NoteEvent]) {
        if l.is_empty() {
            return;
        }
        let rich = !self.is_plain();
        if rich != self.rich {
            self.change_over(rich);
        }
        match rich {
            true => self.play_rich(l, r, notes),
            false => self.play_plain(l, r, notes),
        }
        if self.seam != [0.0; 2] {
            self.level_seam(l, r);
        }
        self.last = [l[l.len() - 1], r[r.len() - 1]];
        self.rounds.iter_mut().for_each(Round::done);
        self.arp.done();
        self.pace.begun();
        if self.watch.on() {
            self.tell();
        }
    }

    fn params(&self) -> Vec<ParamInfo> {
        param::infos(|id| self.knobs[id as usize].to())
    }

    lands_as_it_did!(param::LAST_OLD);

    fn turn(&mut self, id: u32, value: f32) {
        let Some(knob) = self.knobs.get_mut(id as usize) else {
            return;
        };
        let (least, most, steps) = self.range[id as usize];
        match steps {
            true => knob.go(value.round().clamp(least, most), 0),
            false => knob.go(value.clamp(least, most), self.pace.over()),
        }
        self.moving |= !knob.still();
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
        self.arp.song(song);
    }

    fn watch(&self) -> Option<Arc<Watch>> {
        Some(Arc::clone(&self.watch))
    }

    fn all_notes_off(&mut self) {
        self.slurs.forget();
        self.pedal = false;
        self.plain.all_off();
        for v in &mut self.voices {
            v.held = false;
            v.release();
        }
        // Played again from here it is to be the same again.
        (self.down, self.count, self.last_tone) = (0, 0, None);
        self.arp.clear();
        self.rounds.iter_mut().for_each(|r| r.set(0.0));
        self.ensemble.stop();
    }
}
