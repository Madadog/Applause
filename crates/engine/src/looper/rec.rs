//! **A recording onto a tape**: the first time round a loop, or more on top.
//!
//! # When a sample was played
//!
//! A musician plays to what comes out of the speakers, and what they play
//! comes back in later than that: by the output's delay and the input's. So the
//! sample that arrives on frame `t` was played at `t - late`, and that is where
//! it is put. A loop therefore closes before the end of it has arrived, plays
//! from the top, and has its last few milliseconds filled in well before the
//! lap gets to them.
//!
//! # Either side of it
//!
//! What was played just before the line a loop starts on belongs to the end of
//! it: a breath, or the front of an attack. It is kept ahead of the loop on the
//! tape and added in there. What rings on past the end belongs to the
//! beginning, and is added in there, dying away. The seam is then where one
//! sample of a performance is followed by the next, and has nothing to click.
//!
//! Somebody who goes on playing over the loop plays the next bar into that
//! time, and the first beat of it does not belong on top of the first beat of
//! the loop. So only what is dying away is taken: at the next attack it ends.

use applause_plugin::NoteEvent;

use super::clock::Pulse;
use super::tape::{NoteTape, Reel, Tape};
use super::voice::place;

/// The lengths of things, in samples at the engine's rate.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Times {
    /// A fade nobody hears as one.
    pub fade: i64,
    /// From nothing to something that starts in the middle of a wave.
    pub declick: i64,
    /// Kept from before the first line.
    pub pre: i64,
    /// Kept from after the last.
    pub tail: i64,
    /// A loop shorter than this is a finger that slipped.
    pub shortest: i64,
}

impl Times {
    pub fn new(rate: f32) -> Self {
        let ms = |ms: f32| (rate * ms / 1000.0).round() as i64;
        Self {
            fade: ms(5.0),
            declick: ms(1.5),
            pre: ms(10.0),
            tail: ms(350.0),
            shortest: ms(100.0),
        }
    }
}

/// A note this much before the line is for the line, in beats.
pub(super) const EARLY: f64 = 0.125;

/// What a loop does when its recording closes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum After {
    #[default]
    Play,
    /// Go straight on recording, on top.
    Dub,
    Stop,
}

/// A recording as the session asks for it.
#[derive(Clone)]
pub struct Take {
    /// The number it is filed under.
    pub take: u64,
    pub reel: Reel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stage {
    /// For the line it starts on.
    Waiting,
    Running,
    /// It has ended, and what was played before it did is still arriving.
    Ending,
}

pub(crate) struct Rec {
    pub id: u64,
    pub take: u64,
    pub reel: Reel,
    pub stage: Stage,
    /// On top of a loop, not the first time round.
    pub dub: bool,
    pub inputs: [u32; 2],
    pub monitor: bool,

    /// Where it starts, in beats and in samples of the clock's own count.
    pub start: f64,
    pub start_abs: i64,
    /// Where it ends, when that is known.
    pub end: Option<f64>,
    pub end_abs: i64,
    pub after: After,
    /// What to go on to record with, for [`After::Dub`].
    pub spare: Option<Take>,
    /// The loop it makes sets the tempo.
    pub free: bool,
    /// The tape ran out.
    pub full: bool,
    /// Another recording begins where this one ends, so it hands over there
    /// rather than ringing on.
    pub handed: bool,
    /// It begins where another ended, which has what was played before that.
    pub follows: bool,
    /// Everything has stopped: keys still held end with it.
    pub cut: bool,

    /// The loop it goes onto: where it began and how long it is. For the first
    /// time round, the recording itself.
    pub origin: f64,
    pub len: f64,
    /// What is left of older layers after each lap.
    pub feedback: f32,
    pub laps: u32,
    /// Frames to a lap of the tape, on top of a loop.
    pub lap_frames: i64,

    first: Option<i64>,
    folded: bool,
    ring: Ring,
    keys: Keys,
    /// From where to where the keys are this recording's, in beats: there may
    /// be another going on for the same pair of hands.
    pub turn: (f64, f64),
}

/// How loud the input is, and whether what is heard after the end is still the
/// end of what came before it.
#[derive(Default)]
struct Ring {
    level: f32,
    /// The quietest since the end.
    floor: f32,
    /// Something else began, so many frames after the end.
    over: Option<i64>,
}

impl Ring {
    /// Take in a sample of what was being recorded.
    fn hear(&mut self, (l, r): (f32, f32), fall: f32) {
        self.level = l.abs().max(r.abs()).max(self.level * fall);
        self.floor = self.level;
    }

    /// Take in one from after it, and return what of it belongs.
    fn left(&mut self, (l, r): (f32, f32), fall: f32, at: i64, fade: i64) -> (f32, f32) {
        self.level = l.abs().max(r.abs()).max(self.level * fall);
        self.floor = self.floor.min(self.level);
        // Twice as loud as it had become is not dying away.
        if self.over.is_none() && self.level > self.floor * 2.0 + 0.005 {
            self.over = Some(at);
        }
        let Some(over) = self.over else {
            return (l, r);
        };
        // What was ringing is let go of gently, and the attack stays out of it.
        let w = (1.0 - (at - over) as f32 / fade as f32).max(0.0);
        let most = self.floor * 1.5;
        (l.clamp(-most, most) * w, r.clamp(-most, most) * w)
    }
}

/// The keys being held, for a recording of notes.
struct Keys {
    /// The grid note-ons are moved to, in beats; 0 for none.
    grid: f64,
    /// Where each sounding note was put, and how far from where it was played.
    at: [f64; 128],
    moved: [f64; 128],
    velocity: [f32; 128],
    /// The channel it was struck on. A key is one key here, whichever that is.
    channel: [u8; 128],
    down: u128,
    /// Let go with the pedal down, so still sounding.
    ringing: u128,
    pedal: bool,
}

impl Keys {
    fn snap(&self, at: f64) -> f64 {
        tidy(match self.grid > 0.0 {
            true => (at / self.grid).round() * self.grid,
            false => at,
        })
    }

    fn new(grid: f64) -> Self {
        Self {
            grid,
            at: [0.0; 128],
            moved: [0.0; 128],
            velocity: [0.0; 128],
            channel: [0; 128],
            down: 0,
            ringing: 0,
            pedal: false,
        }
    }
}

/// The input of one block.
pub(crate) struct Heard<'a> {
    pub samples: &'a [f32],
    pub frames: usize,
    pub channels: usize,
    pub live: &'a [NoteEvent],
    /// How late audio and keys arrive, in samples.
    pub audio_late: i64,
    pub keys_late: i64,
}

impl Heard<'_> {
    #[inline]
    fn frame(&self, f: usize, inputs: [u32; 2]) -> (f32, f32) {
        let read = |c: u32| match f < self.frames && (c as usize) < self.channels {
            true => self.samples[f * self.channels + c as usize],
            false => 0.0,
        };
        (read(inputs[0]), read(inputs[1]))
    }
}

/// Snapped to the document's grid, so that a note is in the same place when it
/// comes back from there.
fn tidy(beat: f64) -> f64 {
    (beat * 1920.0).round() / 1920.0
}

impl Rec {
    pub fn new(id: u64, take: Take, inputs: [u32; 2], monitor: bool, grid: f64) -> Self {
        Self {
            id,
            take: take.take,
            reel: take.reel,
            stage: Stage::Waiting,
            dub: false,
            inputs,
            monitor,
            start: 0.0,
            start_abs: 0,
            end: None,
            end_abs: 0,
            after: After::Play,
            spare: None,
            free: false,
            full: false,
            handed: false,
            follows: false,
            cut: false,
            origin: 0.0,
            len: 0.0,
            feedback: 1.0,
            laps: 0,
            lap_frames: 0,
            first: None,
            folded: false,
            ring: Ring::default(),
            keys: Keys::new(grid),
            turn: (f64::NEG_INFINITY, f64::INFINITY),
        }
    }

    pub fn grid(&self) -> f64 {
        self.keys.grid
    }

    /// The beats it was played in have turned out to be another length: there
    /// are `k` of the new to one of the old. And now there is a grid.
    pub fn rescale(&mut self, k: f64) {
        let Reel::Notes(tape) = &self.reel else {
            return;
        };
        let mut moved = [0.0; 128];
        for i in 0..tape.len() {
            let Some((at, ev)) = tape.get(i) else { break };
            let at = at * k;
            match ev {
                NoteEvent::On { pitch, .. } => {
                    let put = self.keys.snap(at);
                    let p = usize::from(pitch & 127);
                    moved[p] = put - at;
                    (self.keys.at[p], self.keys.moved[p]) = (put, put - at);
                    tape.shift(i, put);
                }
                NoteEvent::Off { pitch, .. } => {
                    tape.shift(i, tidy(at + moved[usize::from(pitch & 127)]));
                }
                _ => {}
            }
        }
        self.free = false;
    }

    /// How many frames it is, once it has ended.
    pub fn frames(&self) -> i64 {
        self.end_abs - self.start_abs
    }

    /// The line it waited for, on `frame` of the block that starts at `abs`.
    pub fn begin(&mut self, abs: i64, frame: i64) {
        self.stage = Stage::Running;
        self.start_abs = abs + frame;
        // Keys already down are part of it: from the line, if they were down
        // before it.
        if let Reel::Notes(tape) = &self.reel {
            let zero = tidy(self.start - self.origin);
            for pitch in 0..128u8 {
                let k = usize::from(pitch);
                if self.keys.down & (1 << pitch) != 0 {
                    self.keys.moved[k] = 0.0;
                    self.keys.at[k] = zero;
                    if !tape.on(zero, (self.keys.channel[k], pitch), self.keys.velocity[k]) {
                        self.keys.down &= !(1 << pitch);
                    }
                }
            }
        }
    }

    pub fn finish(&mut self, end_abs: i64) {
        self.stage = Stage::Ending;
        self.end_abs = end_abs;
    }

    /// Take in one block. `true` once nothing more is to come.
    pub fn hear(
        &mut self,
        heard: &Heard<'_>,
        pulse: &Pulse<'_>,
        abs: i64,
        n: usize,
        t: &Times,
    ) -> bool {
        match &self.reel {
            Reel::Audio(tape) => {
                let tape = std::sync::Arc::clone(tape);
                match self.dub {
                    false => self.record(&tape, heard, abs, n, t),
                    true => self.overdub(&tape, heard, pulse, abs, n, t),
                }
            }
            Reel::Notes(tape) => {
                let tape = std::sync::Arc::clone(tape);
                self.play(&tape, heard, pulse, abs, n)
            }
        }
    }

    /// The first time round: straight onto the tape, however long it gets.
    fn record(&mut self, tape: &Tape, heard: &Heard<'_>, abs: i64, n: usize, t: &Times) -> bool {
        let frames = self.frames();
        let ending = self.stage == Stage::Ending;
        let tail = match self.handed {
            true => t.fade,
            false => t.tail.min(frames),
        };
        let zero = abs - heard.audio_late - self.start_abs;
        let fall = 1.0 - 1.0 / t.pre as f32;
        for f in 0..n {
            let pos = zero + f as i64;
            if pos < -t.pre || self.full {
                continue;
            }
            let first = *self.first.get_or_insert(pos);
            let (l, r) = heard.frame(f, self.inputs);
            let w = (((pos - first) as f32 + 1.0) / t.declick as f32).min(1.0);
            if !ending || pos < frames {
                self.ring.hear((l, r), fall);
                let ok = tape.put((t.pre + pos) as usize, (l * w, r * w), 0.0);
                self.full |= !ok;
                continue;
            }
            let over = pos - frames;
            if over >= tail {
                break;
            }
            let left = 1.0 - (over as f32 + 0.5) / tail as f32;
            let (w, (l, r)) = match self.handed {
                true => (left, (l, r)),
                // Slowly at first, so a note goes on ringing over the line.
                false => {
                    let shape = (left * std::f32::consts::FRAC_PI_2).sin();
                    (shape, self.ring.left((l, r), fall, over, t.declick))
                }
            };
            tape.put((t.pre + over % frames) as usize, (l * w, r * w), 1.0);
        }
        let reached = zero + n as i64;
        tape.reach((t.pre + reached).clamp(0, t.pre + frames_or(ending, frames)) as usize);
        if ending && reached >= frames && !self.folded {
            self.folded = true;
            // What came just before the first line, under the end.
            for i in 0..t.pre.min(frames) {
                let from = (t.pre - 1 - i) as usize;
                tape.put((t.pre + frames - 1 - i) as usize, tape.frame(from), 1.0);
            }
        }
        ending && reached >= frames + tail
    }

    /// On top: each sample where the loop was when it was played.
    fn overdub(
        &mut self,
        tape: &Tape,
        heard: &Heard<'_>,
        pulse: &Pulse<'_>,
        abs: i64,
        n: usize,
        t: &Times,
    ) -> bool {
        if self.stage == Stage::Waiting {
            return false;
        }
        let frames = self.lap_frames.max(1);
        let until = match self.stage {
            Stage::Ending => self.end_abs + t.fade,
            _ => i64::MAX,
        };
        let mut f = 0;
        while f < n as i64 {
            let played = f - heard.audio_late;
            if abs + played < self.start_abs {
                f += self.start_abs - abs - played;
                continue;
            }
            if abs + played >= until {
                return true;
            }
            let (pos, left) = place(pulse, self.origin, self.len, played);
            let run = left.min(n as i64 - f).min(until - abs - played);
            for i in 0..run {
                let when = abs + played + i;
                let into = ((when - self.start_abs) as f32 + 0.5) / t.fade as f32;
                let out = match self.stage {
                    Stage::Ending => ((until - when) as f32 - 0.5) / t.fade as f32,
                    _ => 1.0,
                };
                let w = into.min(out).clamp(0.0, 1.0);
                let (l, r) = heard.frame((f + i) as usize, self.inputs);
                tape.put(((pos + i) % frames) as usize, (l * w, r * w), self.feedback);
                tape.reach(((pos + i) % frames) as usize + 1);
            }
            f += run;
        }
        abs + n as i64 - heard.audio_late >= until
    }

    /// Keys: where each was struck and let go, and what the pedal held.
    fn play(
        &mut self,
        tape: &NoteTape,
        heard: &Heard<'_>,
        pulse: &Pulse<'_>,
        abs: i64,
        n: usize,
    ) -> bool {
        for ev in heard.live {
            let beat = pulse.beat(i64::from(ev.frame()) - heard.keys_late);
            match *ev {
                NoteEvent::On {
                    pitch, velocity, channel, ..
                } => self.struck(tape, beat, (channel, pitch & 127), velocity),
                NoteEvent::Off { pitch, .. } => {
                    let bit = 1u128 << (pitch & 127);
                    if self.keys.pedal && self.keys.down & bit != 0 {
                        self.keys.ringing |= bit;
                    } else {
                        self.let_go(tape, beat, bit);
                    }
                }
                NoteEvent::Cc {
                    controller: 64,
                    value,
                    ..
                } => {
                    self.keys.pedal = value >= 64;
                    if !self.keys.pedal {
                        self.let_go(tape, beat, self.keys.ringing);
                    }
                }
                _ => {}
            }
        }
        if self.stage != Stage::Ending {
            return false;
        }
        if self.cut {
            let end = self.end.unwrap_or(self.start);
            self.let_go(tape, end, u128::MAX);
        }
        // Held for a whole lap more, it is as long as it can be.
        let now = pulse.beat(n as i64 - heard.keys_late) - self.origin;
        for pitch in 0..128 {
            let bit = 1u128 << pitch;
            if self.keys.down & bit != 0 && now - self.keys.at[pitch] >= self.len {
                let end = self.keys.at[pitch] + self.len + self.origin;
                self.keys.moved[pitch] = 0.0;
                self.let_go(tape, end, bit);
            }
        }
        self.keys.down == 0 && abs + n as i64 - heard.keys_late >= self.end_abs
    }

    /// Whether a key struck at `beat` is for this recording.
    pub fn has_keys(&self, beat: f64) -> bool {
        let (from, until) = self.turn;
        let early = if self.follows { 0.0 } else { EARLY };
        let within = self.stage == Stage::Waiting
            || beat >= self.start - early && self.end.is_none_or(|end| beat < end);
        within && (from..until).contains(&beat)
    }

    fn struck(&mut self, tape: &NoteTape, beat: f64, (channel, pitch): (u8, u8), velocity: f32) {
        let k = usize::from(pitch);
        let bit = 1u128 << pitch;
        // Struck again while it rings: two notes.
        self.let_go(tape, beat, bit);
        if !self.has_keys(beat) {
            return;
        }
        // Just before the line, and heard after it: it was for the line.
        let beat = match self.stage {
            Stage::Waiting => beat,
            _ => beat.max(self.start),
        };
        let at = beat - self.origin;
        // What sets the tempo has no grid until it has ended.
        let put = match self.free {
            true => tidy(at),
            false => self.keys.snap(at),
        };
        (self.keys.at[k], self.keys.moved[k]) = (put, put - at);
        self.keys.velocity[k] = velocity;
        self.keys.channel[k] = channel;
        if self.stage == Stage::Waiting || tape.on(put, (channel, pitch), velocity) {
            self.keys.down |= bit;
        }
    }

    /// The notes in `which` that are sounding end at `beat`.
    fn let_go(&mut self, tape: &NoteTape, beat: f64, which: u128) {
        let ending = which & self.keys.down;
        self.keys.down &= !which;
        self.keys.ringing &= !which;
        for k in 0..128 {
            if ending & (1 << k) == 0 {
                continue;
            }
            let on = self.keys.at[k];
            let key = (self.keys.channel[k], k as u8);
            let off = tidy(beat - self.origin + self.keys.moved[k]).max(on + 1.0 / 64.0);
            match self.stage {
                // Just before the line, and over already: it was for the line.
                Stage::Waiting if beat >= self.start - EARLY => {
                    let zero = tidy(self.start - self.origin);
                    if tape.on(zero, key, self.keys.velocity[k]) {
                        tape.off(zero + 1.0 / 16.0, key);
                    }
                }
                Stage::Waiting => {}
                _ => {
                    tape.off(off.min(on + self.longest()), key);
                }
            }
        }
    }

    /// How long a note may be: a lap, when it is known how long that is.
    fn longest(&self) -> f64 {
        match self.len > 0.0 {
            true => self.len,
            false => f64::INFINITY,
        }
    }
}

/// How far a tape can be said to have been written.
fn frames_or(ending: bool, frames: i64) -> i64 {
    match ending {
        true => frames,
        false => i64::MAX / 2,
    }
}
