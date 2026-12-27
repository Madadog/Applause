//! **One note of one zone**, from its first sample to its last.
//!
//! It works sixteen samples out at a time, counted from where it began, and
//! hands them over as they are asked for. Everything that moves (the pitch, the
//! filter, how loud it is) is worked out at the ends of the sixteen and goes
//! between in a straight line. So what a note sounds like does not depend on
//! how the audio was cut into blocks, to the last bit.

use std::sync::Arc;

use super::env::Env;
use super::filter::{Filter, Kind as FilterKind, Set};
use super::kernel::{self, Care, Kernels, Way, SPAN, STEPS};
use super::map::{Looped, Shape};
use super::matrix::{Dest, Matrix, Source};
use super::params::{param as p, Values, NO_TIME};
use super::play::Ready;
use super::seam::{Seam, FASTEST, STEP};
use crate::effects::lfo::{round_beats, Shape as LfoShape};
use crate::synth::fast::exp2;

/// How long a note takes to fade away when its voice is taken for another:
/// long enough not to click, short enough not to be heard as a note.
pub const CUT: f32 = 0.005;

/// The samples of a step, counted.
const ALONG: [f32; STEP] = {
    let mut n = [0.0; STEP];
    let mut i = 0;
    while i < STEP {
        n[i] = i as f32;
        i += 1;
    }
    n
};

/// Samples a sound that is cut off at its very end is faded over, before it.
const FADE: f64 = 64.0;

/// What is the same for every note: worked out again when a knob has moved.
pub struct Setup {
    pub amp: Shape,
    pub second: Shape,
    pub matrix: Matrix,
    pub kernels: &'static Kernels,
    pub care: Care,
    filter: FilterKind,
    lfos: [(LfoShape, f32); 2],
    /// Whether anybody asks where each stands.
    lfos_used: [bool; 2],
    random_start: bool,
}

impl Setup {
    pub fn new(values: &Values, tempo: f32) -> Self {
        let time = |id: u32| match values.get(id) {
            t if t <= NO_TIME => 0.0,
            t => t,
        };
        let shape = |at: u32| Shape {
            delay: 0.0,
            attack: time(at),
            hold: time(at + 1),
            decay: values.get(at + 2),
            sustain: values.get(at + 3),
            release: values.get(at + 4),
        };
        let lfo = |n: usize| {
            let hz = match values.pick(p::lfo(n, p::LFO_TIME)) {
                0 => values.get(p::lfo(n, p::LFO_RATE)),
                time => tempo / 60.0 / round_beats(time as f32 - 1.0) as f32,
            };
            (LfoShape::at(values.get(p::lfo(n, p::LFO_SHAPE))), hz)
        };
        let care = Care::at(values.get(p::QUALITY));
        let matrix = Matrix::new(values);
        Self {
            amp: shape(p::ATTACK),
            second: shape(p::MOD_ENV),
            random_start: matrix.has(Dest::Start),
            kernels: kernel::kernels(care),
            care,
            filter: FilterKind::at(values.pick(p::FILTER)),
            matrix,
            lfos: [lfo(0), lfo(1)],
            lfos_used: [
                matrix.uses(Source::Lfo1) || matrix.has(Dest::Vibrato),
                matrix.uses(Source::Lfo2),
            ],
        }
    }
}

/// What a note is worked out from.
pub struct Now<'a> {
    pub values: &'a Values,
    pub setup: &'a Setup,
    pub rate: f32,
    pub wheel: f32,
    pub pressure: f32,
    /// From −1 to 1.
    pub bend: f32,
    pub wide: bool,
}

/// How a note is begun.
#[derive(Clone, Copy, Debug)]
pub struct Begin {
    pub note: u8,
    /// The key that is looked up, which transposing moves.
    pub key: u8,
    pub velocity: f32,
    /// How loud this zone is of those under the note.
    pub share: f32,
    /// Which note this is of: all its zones have the same.
    pub born: u64,
    /// From −1 to 1.
    pub chance: f32,
    /// Semitones to come from.
    pub glide: f32,
    /// Carrying on from a note at this level, with nothing before it.
    pub from: Option<f32>,
}

/// Whether it goes round.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Round {
    No,
    Yes,
    /// Let go of in the middle of the turn: once more, and then on to the end.
    Once,
}

/// Where everything that moves stands.
#[derive(Clone, Copy, Debug, Default)]
struct Aim {
    step: f64,
    gain: [f32; 2],
    set: Set,
}

/// The wheels a note follows, which come in steps and are not heard in them.
#[derive(Clone, Copy, Debug, Default)]
struct Wheels {
    wheel: f32,
    pressure: f32,
    bend: f32,
}

#[derive(Clone)]
pub struct Voice {
    pub active: bool,
    pub note: u8,
    pub velocity: f32,
    pub born: u64,
    /// Its key is down, or the pedal has it.
    pub down: bool,
    pub sustained: bool,
    /// Making way for another.
    pub leaving: bool,
    pub tune: f32,
    pub modulation: f32,
    ready: Option<Arc<Ready>>,
    key: u8,
    share: f32,
    chance: f32,
    at: f64,
    round: Round,
    /// How far from its key it still is, and how much of that a second goes.
    glide: f32,
    glide_by: f32,
    /// The seconds since it began.
    age: f32,
    turns: [f64; 2],
    /// How many octaves faster than its knob each LFO goes.
    faster: [f32; 2],
    amp: Env,
    second: Env,
    wheels: Wheels,
    /// Coming in, and going out: each from 0 to 1, and how far in a step.
    rise: (f32, f32),
    fall: (f32, f32),
    aim: Aim,
    /// How far from its own pitch, in semitones, and how fast that is.
    speed: (f32, f64),
    filter: Filter,
    kind: FilterKind,
    out: [[f32; STEP]; 2],
    /// How many of `out` have been handed over.
    given: usize,
    /// How loud the last sixteen were.
    pub level: f32,
    pub cutoff: f32,
}

impl Voice {
    pub fn new() -> Self {
        Self {
            active: false,
            note: 0,
            velocity: 0.0,
            born: 0,
            down: false,
            sustained: false,
            leaving: false,
            tune: 0.0,
            modulation: 0.0,
            ready: None,
            key: 0,
            share: 0.0,
            chance: 0.0,
            at: 0.0,
            round: Round::No,
            glide: 0.0,
            glide_by: 0.0,
            age: 0.0,
            turns: [0.0; 2],
            faster: [0.0; 2],
            amp: Env::OVER,
            second: Env::OVER,
            wheels: Wheels::default(),
            rise: (1.0, 0.0),
            fall: (1.0, 0.0),
            aim: Aim::default(),
            speed: (f32::NAN, 1.0),
            filter: Filter::default(),
            kind: FilterKind::Off,
            out: [[0.0; STEP]; 2],
            given: STEP,
            level: 0.0,
            cutoff: 0.0,
        }
    }

    pub fn ready(&self) -> Option<&Arc<Ready>> {
        self.ready.as_ref()
    }

    /// Where its envelope is.
    pub fn amp_level(&self) -> f32 {
        self.amp.level()
    }

    /// Where in the recording it is, in the zone's own count.
    pub fn place(&self) -> f64 {
        self.ready.as_ref().map_or(0.0, |r| r.place(self.at))
    }

    /// Take over the note that is sounding from another map's zone: the same
    /// one, changed. Whether it has to be joined to what it was, because what
    /// it plays is somewhere else now.
    pub fn change(&mut self, to: &Arc<Ready>) -> bool {
        let Some(old) = self.ready.replace(to.clone()) else {
            return false;
        };
        if Arc::ptr_eq(&old, to) || old.is_as(to) {
            return false;
        }
        match &to.seam {
            Some(seam) if self.round != Round::No => self.at = seam.round(self.at, 0),
            _ => self.round = Round::No,
        }
        true
    }

    pub fn start(&mut self, now: &Now, ready: &Arc<Ready>, b: &Begin) {
        let zone = &ready.zone;
        *self = Self {
            active: true,
            note: b.note,
            key: b.key,
            velocity: b.velocity,
            share: b.share,
            born: b.born,
            chance: b.chance,
            down: true,
            ready: Some(ready.clone()),
            round: match ready.seam {
                Some(_) => Round::Yes,
                None => Round::No,
            },
            // Chance is not to be the same for every note.
            turns: [f64::from((b.chance * 4_000.0).floor()); 2],
            kind: match ready.group.sieve {
                Some(sieve) => FilterKind::at(sieve.kind.into()),
                None => now.setup.filter,
            },
            wheels: Wheels {
                wheel: now.wheel,
                pressure: now.pressure,
                bend: now.bend,
            },
            amp: match b.from {
                Some(level) => Env::risen(level),
                None => Env::start(&amp(ready, now)),
            },
            second: Env::start(&now.setup.second),
            ..Self::new()
        };
        self.glide_to(now, b.glide);
        let mut start = now.values.get(p::START);
        if now.setup.random_start {
            let moves = now.setup.matrix.moves(&self.sources(now));
            start += moves[Dest::Start as usize];
        }
        let first = ready.start as f64;
        let last = match &ready.seam {
            Some(seam) => (seam.to - seam.long).max(ready.start) as f64,
            None => ready.stop as f64,
        };
        self.at = first + ((last - first) * f64::from(start.clamp(0.0, 0.98))).floor();
        if ready.abrupt || self.at > first {
            // Begun in the middle of something, it is let in over one step.
            self.rise = (0.0, 1.0);
        }
        if zone.whole || zone.on_release {
            self.down = false;
        }
        self.aim = self.aim(now, ready);
    }

    fn glide_to(&mut self, now: &Now, from: f32) {
        let time = now.values.get(p::GLIDE);
        match time > 0.0 && from != 0.0 {
            true => {
                self.glide = from;
                self.glide_by = from.abs() / time;
            }
            false => self.glide = 0.0,
        }
    }

    /// Another key, without striking it again.
    pub fn go_to(&mut self, now: &Now, note: u8, key: u8, born: u64) {
        let from = f32::from(self.key) + self.glide - f32::from(key);
        self.note = note;
        self.key = key;
        self.born = born;
        self.glide_to(now, from);
    }

    /// Whether it plays to its end whatever the keys do.
    pub fn is_whole(&self) -> bool {
        self.ready
            .as_ref()
            .is_some_and(|r| r.zone.whole || r.zone.on_release)
    }

    /// Whether it is one that a key coming up set off.
    pub fn is_after(&self) -> bool {
        self.ready.as_ref().is_some_and(|r| r.zone.on_release)
    }

    pub fn is_released(&self) -> bool {
        self.amp.is_released()
    }

    /// The key, and the pedal, are up.
    pub fn let_go(&mut self) {
        self.down = false;
        self.sustained = false;
        if !self.is_whole() {
            self.release();
        }
    }

    /// Whatever it is, let it die.
    pub fn release(&mut self) {
        self.down = false;
        self.sustained = false;
        self.amp.release();
        self.second.release();
        let Some(ready) = &self.ready else { return };
        if self.round == Round::Yes && ready.zone.looped == Looped::Held {
            let near = |s: &Arc<Seam>| s.is_near(self.at, ready.levels.copies());
            self.round = match ready.seam.as_ref().is_some_and(near) {
                true => Round::Once,
                false => Round::No,
            };
        }
    }

    /// Fade away in [`CUT`].
    pub fn cut(&mut self, rate: f32) {
        if !self.leaving {
            self.leaving = true;
            self.down = false;
            self.sustained = false;
            self.fall = (self.fall.0, STEP as f32 / (CUT * rate));
        }
    }

    /// Come in as slowly as [`cut`](Self::cut) goes out, from nothing, now.
    pub fn come_in(&mut self, rate: f32) {
        self.rise = (0.0, STEP as f32 / (CUT * rate));
        self.aim.gain = [0.0; 2];
        self.given = STEP;
    }

    /// How much of a cut is still to come.
    pub fn left(&self) -> f32 {
        self.fall.0
    }

    /// Add what it plays to `l` and `r`.
    pub fn play(&mut self, now: &Now, l: &mut [f32], r: &mut [f32]) {
        let n = l.len();
        let mut done = 0;
        while done < n && self.active {
            if self.given == STEP {
                self.work(now);
            }
            let k = (STEP - self.given).min(n - done);
            let from = self.given;
            for (l, x) in l[done..done + k].iter_mut().zip(&self.out[0][from..]) {
                *l += x;
            }
            for (r, x) in r[done..done + k].iter_mut().zip(&self.out[1][from..]) {
                *r += x;
            }
            self.given += k;
            done += k;
            if self.given == STEP && self.is_over() {
                self.active = false;
            }
        }
    }

    fn is_over(&self) -> bool {
        self.amp.is_over()
            || self.fall.0 <= 0.0
            || self.ready.as_ref().is_none_or(|r| self.ended(r))
    }

    fn ended(&self, r: &Ready) -> bool {
        self.round == Round::No && self.at >= r.stop as f64 + self.beyond(r)
    }

    /// How far past where it is cut there is something to fade over.
    fn beyond(&self, r: &Ready) -> f64 {
        let more = STEP as f64 * self.aim.step;
        match (r.stop as f64) + more < r.levels.frames() as f64 {
            true => more,
            false => 0.0,
        }
    }

    /// How much of the sound its end leaves.
    fn tail(&self, r: &Ready, at: f64, step: f64) -> f32 {
        if self.round != Round::No || !r.cut {
            return 1.0;
        }
        let left = (r.stop as f64 - at) / step;
        let share = match self.beyond(r) > 0.0 {
            // The next slice, if this is one, comes in as this goes: the same
            // sound in both, so together they are the whole of it.
            true => 1.0 + left / STEP as f64,
            false => left / FADE,
        };
        share.clamp(0.0, 1.0) as f32
    }

    /// Where everything stands that can move something else.
    pub fn sources(&self, now: &Now) -> [f32; Source::COUNT] {
        let lfo = |n: usize| {
            if !now.setup.lfos_used[n] {
                return 0.0;
            }
            let delay = now.values.get(p::lfo(n, p::LFO_DELAY));
            let depth = match self.age < delay {
                true => self.age / delay,
                false => 1.0,
            };
            now.setup.lfos[n].0.after(self.turns[n]) * depth
        };
        [
            0.0,
            lfo(0),
            lfo(1),
            self.second.level(),
            self.amp.level(),
            self.velocity,
            (f32::from(self.key) - 60.0) / 60.0,
            self.wheels.wheel,
            self.wheels.pressure,
            self.chance,
            self.modulation,
        ]
    }

    /// Where everything should stand now.
    fn aim(&mut self, now: &Now, ready: &Ready) -> Aim {
        let (values, zone) = (now.values, &ready.zone);
        let sources = self.sources(now);
        let moves = now.setup.matrix.moves(&sources);
        let to = |d: Dest| moves[d as usize];
        self.faster = [to(Dest::Lfo1), to(Dest::Lfo2)];

        let keys = f32::from(self.key) + self.glide - f32::from(zone.root);
        let semis = keys * zone.follow / 100.0
            + (zone.tune + values.get(p::TUNE)) / 100.0
            + values.get(p::PITCH)
            + self.wheels.bend * values.get(p::BEND)
            + self.tune
            + to(Dest::Pitch)
            + to(Dest::Fine)
            + to(Dest::Vibrato) * sources[Source::Lfo1 as usize];
        let own = match ready.rate > 0.0 {
            true => f64::from(ready.rate) / f64::from(now.rate),
            false => 1.0,
        };
        // Most notes stay where they are for most of the time.
        if semis != self.speed.0 {
            // Past the last copy it goes no faster than the seams have room for.
            let top = FASTEST * (1u64 << ready.levels.copies()) as f64;
            self.speed = (
                semis,
                (own * (f64::from(semis) / 12.0).exp2()).clamp(1e-4, top),
            );
        }
        let step = self.speed.1;

        let touch = ready.group.touch.unwrap_or(values.get(p::TOUCH));
        let hit = 1.0 - touch * (1.0 - self.velocity * self.velocity);
        let mut gain = self.amp.level() * hit * self.share * ready.gain;
        let louder = to(Dest::Volume);
        if louder != 0.0 {
            gain *= exp2(louder);
        }
        gain *= self.rise.0 * self.fall.0 * self.tail(ready, self.at, step);
        let pan = (zone.pan + to(Dest::Pan)).clamp(-1.0, 1.0);

        let set = match self.kind {
            FilterKind::Off => Set::default(),
            kind => {
                let (cutoff, resonance) = match ready.group.sieve {
                    Some(s) => (s.cutoff, s.resonance),
                    None => (values.get(p::CUTOFF), values.get(p::RESONANCE)),
                };
                let keys = f32::from(self.key) + self.glide - 60.0;
                let octaves = values.get(p::KEY_CUTOFF) * keys / 12.0
                    + values.get(p::ENV_CUTOFF) * self.second.level()
                    - values.get(p::TOUCH_CUTOFF) * (1.0 - self.velocity)
                    + to(Dest::Cutoff);
                self.cutoff = (cutoff * exp2(octaves)).clamp(10.0, 0.49 * now.rate);
                Set::new(kind, self.cutoff, resonance + to(Dest::Resonance), now.rate)
            }
        };
        Aim {
            step,
            gain: [gain * (1.0 - pan.max(0.0)), gain * (1.0 + pan.min(0.0))],
            set,
        }
    }

    /// Everything [`STEP`] samples later.
    fn pass(&mut self, now: &Now, ready: &Ready) {
        let seconds = STEP as f32 / now.rate;
        self.age += seconds;
        self.amp.go(
            ready.group.shape.as_ref().unwrap_or(&now.setup.amp),
            seconds,
        );
        self.second.go(&now.setup.second, seconds);
        for (n, turns) in self.turns.iter_mut().enumerate() {
            let hz = now.setup.lfos[n].1;
            // Moved, if it is, by what the matrix said last.
            let faster = self.faster[n];
            let hz = match faster == 0.0 {
                true => hz,
                false => hz * exp2(faster),
            };
            *turns += f64::from(hz * seconds);
        }
        if self.glide != 0.0 {
            let by = self.glide_by * seconds;
            self.glide = match self.glide.abs() <= by {
                true => 0.0,
                false => self.glide - by.copysign(self.glide),
            };
        }
        // A wheel gets there in some four thousandths of a second.
        let near = |now: &mut f32, to: f32| {
            let off = to - *now;
            *now = if off.abs() < 1e-4 {
                to
            } else {
                *now + off * (seconds * 250.0).min(1.0)
            };
        };
        near(&mut self.wheels.wheel, now.wheel);
        near(&mut self.wheels.pressure, now.pressure);
        near(&mut self.wheels.bend, now.bend);
        self.rise.0 = (self.rise.0 + self.rise.1).min(1.0);
        self.fall.0 = (self.fall.0 - self.fall.1).max(0.0);
    }

    /// The next sixteen.
    fn work(&mut self, now: &Now) {
        // Taken for as long as this lasts, which costs nothing, where counting
        // one more and one less that hold it does.
        let Some(ready) = self.ready.take() else {
            self.active = false;
            return;
        };
        self.work_on(now, &ready);
        self.ready = Some(ready);
    }

    fn work_on(&mut self, now: &Now, ready: &Ready) {
        self.given = 0;
        let from = self.aim;
        self.pass(now, ready);
        // The step is where it is going; the place it is worked out at is the
        // end of these sixteen, which the fade at the end of a sound needs.
        let before = self.at;
        self.at += from.step * STEP as f64;
        let mut to = self.aim(now, ready);
        self.at = before;

        let mut out = [[0.0f32; SPAN]; 2];
        self.read(now, ready, from.step, to.step, &mut out);
        let mut x: [[f32; STEP]; 2] = std::array::from_fn(|c| std::array::from_fn(|i| out[c][i]));
        if !ready.levels.stereo() {
            x[1] = x[0];
        }
        if self.kind != FilterKind::Off {
            self.filter.run(self.kind, from.set, to.set, &mut x);
        }
        if self.ended(ready) {
            // Whatever is left of it goes in these.
            to.gain = [0.0; 2];
        }
        for c in 0..2 {
            let by = (to.gain[c] - from.gain[c]) / STEP as f32;
            for (x, i) in x[c].iter_mut().zip(ALONG) {
                *x *= from.gain[c] + by * i;
            }
        }
        // Four sums side by side, which can be done at once.
        let mut loud = [0.0f32; 4];
        for x in x.iter().flat_map(|x| x.chunks_exact(4)) {
            for (loud, x) in loud.iter_mut().zip(x) {
                *loud += x * x;
            }
        }
        self.level = ((loud[0] + loud[1] + loud[2] + loud[3]) / (2 * STEP) as f32).sqrt();
        self.out = x;
        self.aim = to;
    }

    /// Read sixteen on from where it is, going from one speed to another.
    fn read(&mut self, now: &Now, ready: &Ready, from: f64, to: f64, out: &mut [[f32; SPAN]; 2]) {
        let fast = from.max(to);
        // Which copy, and which kernel: the first that lets through nothing
        // there is no room for.
        let octaves = if fast > 1.0 { fast.log2() } else { 0.0 };
        // Vintage goes on past an octave as it is, for that is what it is for.
        let first = if now.setup.care == Care::Vintage {
            2.0
        } else {
            1.0
        };
        let down = ((octaves - 1e-9).ceil() - first).max(0.0) as usize;
        let down = down.min(ready.levels.copies());
        let over = (octaves - down as f64) * STEPS as f64;
        let kernel = &now.setup.kernels[((over - 1e-6).ceil().max(0.0) as usize).min(STEPS)];
        let one = (1u64 << down) as f64;
        let mut way = Way {
            at: self.at,
            step: from / one,
            more: (to - from) / STEP as f64 / one,
        };
        let stereo = ready.levels.stereo();
        let near = |s: &&Arc<Seam>| match self.round {
            Round::No => false,
            Round::Yes => s.is_near(self.at, down),
            Round::Once => true,
        };
        let turning = ready.seam.as_ref().filter(near);
        let both = match turning {
            Some(seam) => {
                let (both, at) = seam.read(self.at, down);
                way.at = at;
                both
            }
            None => {
                way.at = self.at / one;
                ready.levels.both(down)
            }
        };
        kernel::read(kernel, both, stereo, &mut way, STEP, out, now.wide);
        // What the steps came to, and not where the reading says it is: that
        // is a sum of other numbers in a copy.
        self.at += way_long(from, to);
        if let Some(seam) = turning {
            let on = seam.round(self.at, down);
            if on < self.at && self.round == Round::Once {
                self.round = Round::No;
            }
            self.at = on;
        }
    }
}

/// How far sixteen steps go, the first `from` long and the one after the last
/// `to`.
fn way_long(from: f64, to: f64) -> f64 {
    let n = STEP as f64;
    n * from + (to - from) / n * (n * (n - 1.0) / 2.0)
}

/// How loud a note of `ready` is as it goes on: its group's way, or everyone's.
fn amp(ready: &Ready, now: &Now) -> Shape {
    ready.group.shape.unwrap_or(now.setup.amp)
}
