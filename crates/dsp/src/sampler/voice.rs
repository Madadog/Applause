//! **One note of one zone**, from its first sample to its last.
//!
//! It works sixteen samples out at a time, counted from where it began, and
//! hands them over as they are asked for. Everything that moves (the pitch, the
//! filter, how loud it is) is worked out at the ends of the sixteen and goes
//! between in a straight line. So what a note sounds like does not depend on
//! how the audio was cut into blocks, to the last bit.
//!
//! What something quick pushes ([`super::quick`]) has a place of its own at each
//! of the sixteen, beside that line. A note that nothing pushes does not go that
//! way ([`Voice::work_on`]).

use std::sync::Arc;

use super::env::Env;
use super::filter::{Filter, Kind as FilterKind, Set};
use super::laid::{self, Joined, Laid, Pace};
use super::kernel::{self, path, Care, Itself, Kernels, Way, SPAN, STEPS};
use super::map::{Looped, Shape};
use super::matrix::{Dest, Matrix, Source};
use super::params::{param as p, Values, NOTE, NO_TIME};
use super::play::Ready;
use super::quick::{self, Line, Lines, Loud, Plugged, Push, Turning, Wires, FILTERED, SOUND};
use super::seam::{Seam, FASTEST, STEP};
use crate::effects::lfo::{round_beats, Shape as LfoShape};
use crate::parts::pace;
use crate::parts::read::{Kernel, Sound};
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
    lfos: [Lfo; 2],
    /// Whether anybody asks where each stands, and whether that is something
    /// that does not follow every sample of it.
    lfos_used: [bool; 2],
    lfos_asked: [bool; 2],
    random_start: bool,
    /// What of the matrix goes at the speed of sound, which is not in `matrix`.
    plugged: Plugged,
    /// Whether what a note plays, before and after its filter, moves something
    /// that cannot follow every sample of it.
    heard: [bool; 2],
    /// How many times as fast as it was recorded it goes along, and how long it is read
    /// in one go, if that is not a matter of its pitch.
    time: Option<(f32, f32)>,
}

/// One of the LFOs.
#[derive(Clone, Copy, Debug)]
struct Lfo {
    shape: LfoShape,
    /// Turns a second; or times the note's own, if it is in tune with that.
    rate: f32,
    tuned: bool,
    /// Whether it goes so fast that what it moves has to follow every sample.
    quick: bool,
}

impl Lfo {
    /// LFO `n`, whose rate something moves by up to `moved` octaves.
    fn new(values: &Values, n: usize, tempo: f32, moved: f32) -> Self {
        let time = values.pick(p::lfo(n, p::LFO_TIME));
        let rate = match time {
            0 => values.get(p::lfo(n, p::LFO_RATE)),
            NOTE => pace::ratio(values.get(p::lfo(n, p::LFO_RATIO))),
            time => tempo / 60.0 / round_beats(time as f32 - 1.0) as f32,
        };
        let tuned = time == NOTE;
        Self {
            shape: LfoShape::at(values.get(p::lfo(n, p::LFO_SHAPE))),
            rate,
            tuned,
            quick: tuned || rate * exp2(moved) > pace::QUICK,
        }
    }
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
        let care = Care::at(values.get(p::QUALITY));
        let matrix = Matrix::new(values);
        let lfos = [
            Lfo::new(values, 0, tempo, matrix.most(Dest::Lfo1)),
            Lfo::new(values, 1, tempo, matrix.most(Dest::Lfo2)),
        ];
        let used = |m: &Matrix, vibrato: bool| {
            let vibrato = vibrato && m.has(Dest::Vibrato);
            [m.uses(Source::Lfo1) || vibrato, m.uses(Source::Lfo2)]
        };
        let lfos_used = used(&matrix, true);
        let (plugged, matrix) = Plugged::out_of(matrix, lfos.map(|l| l.quick));
        Self {
            amp: shape(p::ATTACK),
            second: shape(p::MOD_ENV),
            random_start: matrix.has(Dest::Start),
            kernels: kernel::kernels(care),
            care,
            filter: FilterKind::at(values.pick(p::FILTER)),
            heard: [Source::Sound, Source::Filtered].map(|s| matrix.uses(s)),
            lfos_asked: used(&matrix, !lfos[0].quick),
            matrix,
            lfos,
            lfos_used,
            plugged,
            time: match values.pick(p::LENGTH) {
                0 => None,
                1 => Some(1.0),
                _ => Some(tempo / values.get(p::RECORDED)),
            }
            .map(|by| (by * values.get(p::SPEED), values.get(p::GRAIN))),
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
    /// How far along a sample takes it, which is as far as that if its pitch says how
    /// fast it goes.
    along: f64,
    gain: [f32; 2],
    set: Set,
    /// What the last two come from, for what is pushed on its way there.
    loud: Loud,
    /// In Hz, however high or low, and in dB.
    cutoff: f32,
    resonance: f32,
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
    /// How hard its own key is pressed, `[0, 1]`: the most of this and of the
    /// whole keyboard's counts.
    pub pressure: f32,
    ready: Option<Arc<Ready>>,
    key: u8,
    share: f32,
    chance: f32,
    at: f64,
    laid: Laid,
    /// Whether it has been round its loop.
    been: bool,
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
    /// How far the wheel lets the first LFO into the pitch, in semitones.
    vibrato: f32,
    wires: Wires,
    /// What came out of the filter in the last sixteen, for what that pushes
    /// before it; and how old the note was then.
    behind: Line,
    followed: f32,
    /// The last sample before the filter.
    last: f32,
    /// What the last sixteen came to on average, before the filter and after.
    heard: [f32; 2],
    /// The most the sound has come to lately, and how much further the last
    /// sixteen went than they would have if nothing pushed the pitch: guesses at
    /// what the next will do.
    peak: f32,
    hurry: f64,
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
            pressure: 0.0,
            ready: None,
            key: 0,
            share: 0.0,
            chance: 0.0,
            at: 0.0,
            laid: Laid::NONE,
            been: false,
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
            vibrato: 0.0,
            wires: Wires::NONE,
            behind: Line::NONE,
            followed: 0.0,
            last: 0.0,
            heard: [0.0; 2],
            peak: 0.0,
            hurry: 1.0,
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
            let asked = now.setup.lfos_asked;
            let moves = now.setup.matrix.moves(&self.standing(now, asked));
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
        self.wires.go(&now.setup.plugged, self.vibrato, true);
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

    /// What it is bent by is where it is, for a note that goes on from it: one
    /// that was bent up to the next has got there.
    pub fn settle(&mut self) {
        self.glide += std::mem::take(&mut self.tune);
        (self.modulation, self.pressure) = (0.0, 0.0);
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
        self.aim.silence();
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
        let more = STEP as f64 * self.aim.along;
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
        self.standing(now, now.setup.lfos_used)
    }

    /// The same, with those LFOs that are asked for.
    #[inline(always)]
    fn standing(&self, now: &Now, asked: [bool; 2]) -> [f32; Source::COUNT] {
        let lfo = |n: usize| {
            if !asked[n] {
                return 0.0;
            }
            now.setup.lfos[n].shape.after(self.turns[n]) * self.depth(now, n)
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
            self.wheels.pressure.max(self.pressure),
            self.chance,
            self.modulation,
            self.heard[0],
            self.heard[1],
        ]
    }

    /// How much of LFO `n` is let through.
    fn depth(&self, now: &Now, n: usize) -> f32 {
        let delay = now.values.get(p::lfo(n, p::LFO_DELAY));
        match self.age < delay {
            true => self.age / delay,
            false => 1.0,
        }
    }

    /// The note it sounds at, in turns a second: that of the key where the pitch
    /// does not follow it.
    fn hertz(&self, ready: &Ready) -> f32 {
        let zone = &ready.zone;
        let root = f32::from(zone.root);
        let keys = f32::from(self.key) + self.glide - root;
        let moved = self.speed.0 - zone.tune / 100.0;
        let tone = root + moved + keys * (1.0 - zone.follow / 100.0);
        440.0 * exp2((tone - 69.0) / 12.0)
    }

    /// Where everything should stand now.
    fn aim(&mut self, now: &Now, ready: &Ready) -> Aim {
        let (values, zone) = (now.values, &ready.zone);
        let sources = self.standing(now, now.setup.lfos_asked);
        let moves = now.setup.matrix.moves(&sources);
        let to = |d: Dest| moves[d as usize];
        self.faster = [to(Dest::Lfo1), to(Dest::Lfo2)];

        self.vibrato = to(Dest::Vibrato);
        let vibrato = match now.setup.lfos[0].quick {
            // That is a wire.
            true => 0.0,
            false => self.vibrato * sources[Source::Lfo1 as usize],
        };

        let keys = f32::from(self.key) + self.glide - f32::from(zone.root);
        let semis = keys * zone.follow / 100.0
            + (zone.tune + values.get(p::TUNE)) / 100.0
            + values.get(p::PITCH)
            + self.wheels.bend * values.get(p::BEND)
            + self.tune
            + to(Dest::Pitch)
            + to(Dest::Fine)
            + vibrato;
        let own = match ready.rate > 0.0 {
            true => f64::from(ready.rate) / f64::from(now.rate),
            false => 1.0,
        };
        // Most notes stay where they are for most of the time.
        if semis != self.speed.0 {
            let top = most(ready);
            self.speed = (
                semis,
                (own * (f64::from(semis) / 12.0).exp2()).clamp(1e-4, top),
            );
        }
        let step = self.speed.1;
        let along = match now.setup.time {
            Some((by, _)) => {
                let by = by * exp2(to(Dest::Speed));
                // One that plays to its end whatever the keys do has to get there.
                let least = if zone.whole || zone.on_release { 0.05 } else { 0.0 };
                own * f64::from(by.max(least))
            }
            None => step,
        };

        let touch = ready.group.touch.unwrap_or(values.get(p::TOUCH));
        let hit = 1.0 - touch * (1.0 - self.velocity * self.velocity);
        let mut gain = self.amp.level() * hit * self.share * ready.gain;
        let louder = to(Dest::Volume);
        if louder != 0.0 {
            gain *= exp2(louder);
        }
        gain *= self.rise.0 * self.fall.0 * self.tail(ready, self.at, along.max(1e-4));
        let pan = (zone.pan + to(Dest::Pan)).clamp(-1.0, 1.0);

        let (set, cutoff, resonance) = match self.kind {
            FilterKind::Off => Default::default(),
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
                let cutoff = cutoff * exp2(octaves);
                let resonance = resonance + to(Dest::Resonance);
                self.cutoff = cutoff.clamp(10.0, 0.49 * now.rate);
                let set = Set::new(kind, self.cutoff, resonance, now.rate);
                (set, cutoff, resonance)
            }
        };
        Aim {
            step,
            along,
            gain: [gain * (1.0 - pan.max(0.0)), gain * (1.0 + pan.min(0.0))],
            set,
            loud: Loud { gain, pan },
            cutoff,
            resonance,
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
        for n in 0..self.turns.len() {
            let hz = match now.setup.lfos[n] {
                Lfo { tuned, rate, .. } if tuned => rate * self.hertz(ready),
                Lfo { rate, .. } => rate,
            };
            // Moved, if it is, by what the matrix said last.
            let faster = self.faster[n];
            let hz = match faster == 0.0 {
                true => hz,
                false => hz * exp2(faster),
            };
            self.turns[n] += f64::from(hz * seconds);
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
        let setup = now.setup;
        if setup.plugged.any() || setup.heard != [false; 2] || self.wires.any() {
            return self.work_pushed(now, ready);
        }
        let from = self.aim;
        self.time(now);
        self.pass(now, ready);
        // The step is where it is going; the place it is worked out at is the
        // end of these sixteen, which the fade at the end of a sound needs.
        let before = self.at;
        self.at += from.along * STEP as f64;
        let mut to = self.aim(now, ready);
        self.at = before;

        let mut x = match self.laid.is_on() {
            true => self.read_laid(now, ready, &from, &to),
            false => self.read(now, ready, from.step, to.step),
        };
        if self.kind != FilterKind::Off {
            self.filter.run(self.kind, from.set, to.set, &mut x);
        }
        if self.ended(ready) {
            // Whatever is left of it goes in these.
            to.silence();
        }
        loud(&from, &to, &mut x);
        self.done(to, x);
    }

    /// The same where something quick pushes something, or did.
    #[inline(never)]
    fn work_pushed(&mut self, now: &Now, ready: &Ready) {
        let from = self.aim;
        let known = self.followed == self.age;
        self.time(now);
        let (turns, depth) = (self.turns, [0, 1].map(|n| self.depth(now, n)));
        self.pass(now, ready);
        let before = self.at;
        self.at += from.along * STEP as f64 * self.hurry;
        let mut to = self.aim(now, ready);
        self.at = before;
        self.wires.go(&now.setup.plugged, self.vibrato, known);

        let wide = now.wide;
        let lfos = [0, 1].map(|n| Turning {
            shape: now.setup.lfos[n].shape,
            turns: [turns[n], self.turns[n]],
            depth: [depth[n], self.depth(now, n)],
        });
        let mut lines = Lines::NONE;
        quick::turn(wide, &self.wires, &lfos, &mut lines);
        lines.0[FILTERED] = self.behind;

        self.hurry = 1.0;
        let mut x = match self.wires.moves(Push::Pitch) {
            _ if self.laid.is_on() => self.read_laid(now, ready, &from, &to),
            true => self.read_pushed(now, ready, &lines, from.step, to.step),
            false => self.read(now, ready, from.step, to.step),
        };
        lines.0[SOUND] = quick::middle(&x);
        self.last = lines.0[SOUND].0[STEP - 1];
        let (cutoff, resonance) = (Push::Cutoff, Push::Resonance);
        match self.kind {
            FilterKind::Off => {}
            kind if self.wires.moves(cutoff) || self.wires.moves(resonance) => {
                let ends = [from, to].map(|a| [a.cutoff, a.resonance]);
                let course = quick::course(wide, &self.wires, &lines, kind, ends, now.rate);
                self.filter.follow(kind, &course, &mut x);
            }
            kind => self.filter.run(kind, from.set, to.set, &mut x),
        }
        self.behind = match self.kind {
            FilterKind::Off => lines.0[SOUND],
            _ => quick::middle(&x),
        };
        lines.0[FILTERED] = self.behind;
        self.followed = self.age;
        for (n, from) in [SOUND, FILTERED].into_iter().enumerate() {
            if now.setup.heard[n] {
                self.heard[n] = lines.0[from].mean();
            }
        }

        if self.ended(ready) {
            to.silence();
        }
        match self.wires.moves(Push::Volume) || self.wires.moves(Push::Pan) {
            true => quick::loud(wide, &self.wires, &lines, [from.loud, to.loud], &mut x),
            false => loud(&from, &to, &mut x),
        }
        self.done(to, x);
    }

    /// Sixteen are worked out: `x`, going to where `to` is.
    #[inline(always)]
    fn done(&mut self, to: Aim, x: [[f32; STEP]; 2]) {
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
    #[inline(always)]
    fn read(&mut self, now: &Now, ready: &Ready, from: f64, to: f64) -> [[f32; STEP]; 2] {
        let (down, kernel) = choose(now, ready, from.max(to));
        let one = (1u64 << down) as f64;
        let seam = self.turning(ready, down);
        let (sound, at) = from_where(ready, seam, self.at, down);
        let mut way = Way {
            at,
            step: from / one,
            more: (to - from) / STEP as f64 / one,
        };
        let mut out = [[0.0f32; SPAN]; 2];
        kernel::read(kernel, sound, &mut way, STEP, &mut out, path(now.wide));
        // What the steps came to, and not where the reading says it is: that
        // is a sum of other numbers in a copy.
        self.gone(way_long(from, to), seam, down);
        sides(&out, sound.stereo)
    }

    /// Have its pitch say how fast it goes along, or not.
    fn time(&mut self, now: &Now) {
        if self.laid.is_on() != now.setup.time.is_some() {
            let later = now.setup.time.map_or(0.0, |(_, grain)| grain * self.chance.abs());
            let at = self.at + self.laid.turn(now.setup.time.is_some(), later);
            self.at = at.max(0.0);
        }
    }

    /// The same where how fast it goes along is not a matter of its pitch.
    #[inline(never)]
    fn read_laid(&mut self, now: &Now, ready: &Ready, from: &Aim, to: &Aim) -> [[f32; STEP]; 2] {
        let round = self.round != Round::No && ready.seam.is_some();
        let (at, gone) = (self.at, self.been);
        let own = match ready.rate > 0.0 {
            true => ready.rate,
            false => now.rate,
        };
        let pace = Pace {
            along: from.along,
            pitch: 0.5 * (from.step + to.step),
            own,
            rate: now.rate,
            grain: now.setup.time.map_or(0.1, |(_, grain)| grain),
        };
        let of = |from: i64, every: usize, out: &mut [f32]| {
            laid::heard(ready, round, gone, at.round() as i64 + from, every, out);
        };
        let stop = (!round).then_some(ready.stop as f64 - at);
        let Joined { heads, gains } = self.laid.join(&pace, &of, stop);

        let (down, kernel) = choose(now, ready, from.step.max(to.step));
        let one = (1u64 << down) as f64;
        let mut x = [[0.0f32; STEP]; 2];
        for (head, [a, b]) in heads.into_iter().zip(gains) {
            if a == 0.0 && b == 0.0 {
                continue;
            }
            let seam = ready.seam.as_deref().filter(|_| round);
            let at = at + head;
            let at = seam.map_or(at, |s| s.unrolled(at, gone));
            let seam = seam.filter(|s| s.is_near(at, down));
            let (sound, at) = from_where(ready, seam, at, down);
            let mut way = Way {
                at,
                step: from.step / one,
                more: (to.step - from.step) / STEP as f64 / one,
            };
            let mut out = [[0.0f32; SPAN]; 2];
            kernel::read(kernel, sound, &mut way, STEP, &mut out, path(now.wide));
            let by = (b - a) / STEP as f32;
            for (x, y) in x.iter_mut().zip(sides(&out, sound.stereo)) {
                for ((x, y), i) in x.iter_mut().zip(y).zip(ALONG) {
                    *x += y * (a + by * i);
                }
            }
        }
        let before = self.at;
        let seam = ready.seam.as_deref().filter(|_| round);
        self.gone(from.along * STEP as f64, seam, down);
        self.been |= self.at < before;
        x
    }

    /// The same with something quick that pushes how fast it goes.
    fn read_pushed(
        &mut self,
        now: &Now,
        ready: &Ready,
        lines: &Lines,
        from: f64,
        to: f64,
    ) -> [[f32; STEP]; 2] {
        let copies = ready.levels.copies();
        let top = most(ready) as f32;
        let mut steps = Line::NONE;
        let ends = [from as f32, to as f32];
        let fast = quick::steps(now.wide, &self.wires, lines, ends, top, &mut steps);
        let own = self.wires.itself();
        let itself = own != [0.0; 2];
        // How far the sound will push itself is not known yet: about as far as it
        // did.
        let more = own[0].abs().max(own[1].abs()) * self.peak;
        let fast = if itself {
            (fast * exp2(more)).min(top)
        } else {
            fast
        };
        let (down, kernel) = choose(now, ready, fast.into());
        // It may go as far as the last copy has room for, whichever this is.
        let seam = self.turning(ready, copies);
        let (sound, at) = from_where(ready, seam, self.at, down);
        let (way, path) = ((at, (1u64 << down) as f64), path(now.wide));
        let mut out = [[0.0f32; SPAN]; 2];
        let gone = match itself {
            false => kernel::read_along(kernel, sound, way, &steps.0, &mut out, path),
            true => {
                let by = (own[1] - own[0]) / STEP as f32;
                let mut push = Itself {
                    steps: &steps.0,
                    far: &ALONG.map(|i| own[0] + by * i),
                    top,
                    last: self.last,
                };
                kernel::read_itself(kernel, sound, way, &mut push, &mut out, path)
            }
        };
        self.hurry = gone / way_long(from, to);
        self.gone(gone, seam, copies);
        let x = sides(&out, sound.stereo);
        if itself {
            let peak = x[0].iter().zip(&x[1]).map(|(l, r)| 0.5 * (l + r).abs());
            self.peak = peak.fold(self.peak * 0.99, f32::max);
        }
        x
    }

    /// The seam, if it is that one that is to be read, `down` halvings down.
    #[inline(always)]
    fn turning<'r>(&self, ready: &'r Ready, down: usize) -> Option<&'r Seam> {
        ready.seam.as_deref().filter(|s| match self.round {
            Round::No => false,
            Round::Yes => s.is_near(self.at, down),
            Round::Once => true,
        })
    }

    /// On by `by`, and round if it is time to.
    #[inline(always)]
    fn gone(&mut self, by: f64, seam: Option<&Seam>, down: usize) {
        self.at += by;
        if let Some(seam) = seam {
            let on = seam.round(self.at, down);
            if on < self.at && self.round == Round::Once {
                self.round = Round::No;
            }
            self.at = on;
        }
    }
}

impl Aim {
    /// To nothing, wherever else it goes.
    fn silence(&mut self) {
        self.gain = [0.0; 2];
        self.loud.gain = 0.0;
    }
}

/// The fastest `ready` is read: past the last copy it goes no faster than the
/// seams have room for.
fn most(ready: &Ready) -> f64 {
    FASTEST * (1u64 << ready.levels.copies()) as f64
}

/// How many halvings down to read at up to `fast`, and with which kernel: the
/// first that lets through nothing there is no room for.
#[inline(always)]
fn choose(now: &Now, ready: &Ready, fast: f64) -> (usize, &'static Kernel) {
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
    let n = ((over - 1e-6).ceil().max(0.0) as usize).min(STEPS);
    (down, &now.setup.kernels[n])
}

/// What to read `down` halvings down, from the seam if that is given, and where
/// `at` is in it.
#[inline(always)]
fn from_where<'r>(
    ready: &'r Ready,
    seam: Option<&'r Seam>,
    at: f64,
    down: usize,
) -> (Sound<'r>, f64) {
    let (channels, at) = match seam {
        Some(seam) => seam.read(at, down),
        None => (ready.levels.both(down), at / (1u64 << down) as f64),
    };
    let stereo = ready.levels.stereo();
    (Sound { channels, stereo }, at)
}

/// Both sides of what was read, which are the same where there is one.
#[inline(always)]
fn sides(out: &[[f32; SPAN]; 2], stereo: bool) -> [[f32; STEP]; 2] {
    let mut x: [[f32; STEP]; 2] = std::array::from_fn(|c| std::array::from_fn(|i| out[c][i]));
    if !stereo {
        x[1] = x[0];
    }
    x
}

/// Make `x` as loud as it is to be, in a straight line on each side.
#[inline(always)]
fn loud(from: &Aim, to: &Aim, x: &mut [[f32; STEP]; 2]) {
    for (c, x) in x.iter_mut().enumerate() {
        let by = (to.gain[c] - from.gain[c]) / STEP as f32;
        for (x, i) in x.iter_mut().zip(ALONG) {
            *x *= from.gain[c] + by * i;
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
