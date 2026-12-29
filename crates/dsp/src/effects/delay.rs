//! **The delay**: two lines of memory, one a side, that can be in time with the
//! song, hand their echoes to one another, and wear them down as they go round.
//!
//! What goes round the loop is cut, driven and written back, so each echo is a
//! little further gone than the one before it; what is heard can be spread,
//! ducked under the sound that made it, and held for ever ([`Delay::FREEZE`]).
//!
//! A time that is changed is not slid to, which would bend the pitch of
//! everything on its way: a second read starts at the new time and the first
//! fades out under it.
//!
//! [`Delay::MORPH`] goes from echoes to a reverb. First each echo is smeared
//! where it stands ([`blur`]) and hands some of itself over to a tail every time
//! it comes round ([`tail`]); further on what is played goes into the tail
//! straight away too, and at the end nowhere else. How long it all takes to
//! die away, and how loud it is, are the same all the way. How that was
//! arrived at is in `notes/morph.md`.

use std::sync::Arc;

use applause_plugin::{NoteEvent, ParamInfo, Plugin, PluginKind, SongPosition, Watch};

use super::common::*;

mod blur;
mod tail;

use blur::Blur;
pub use tail::decay;
use tail::{Ring, Tail};

/// The longest echo, in seconds. One that the tempo makes longer is halved
/// until it fits.
pub const LONGEST: f32 = 6.0;

/// The lengths in time with the song: their names, and in quarter notes. A
/// point makes one half as long again, and a T two thirds.
pub const DIVISIONS: [(&str, f64); 15] = [
    ("1/32", 0.125),
    ("1/16T", 1.0 / 6.0),
    ("1/16", 0.25),
    ("1/8T", 1.0 / 3.0),
    ("1/16.", 0.375),
    ("1/8", 0.5),
    ("1/4T", 2.0 / 3.0),
    ("1/8.", 0.75),
    ("1/4", 1.0),
    ("1/2T", 4.0 / 3.0),
    ("1/4.", 1.5),
    ("1/2", 2.0),
    ("1/2.", 3.0),
    ("1 bar", 4.0),
    ("2 bars", 8.0),
];

/// Where an echo goes when it comes round.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pattern {
    /// Each side keeps its own.
    Stereo,
    /// The sound goes in on the left, and every echo is on the other side from
    /// the last.
    PingPong,
    /// Each side keeps its first echo and hands it to the other.
    Cross,
}

impl Pattern {
    pub const ALL: [Self; 3] = [Self::Stereo, Self::PingPong, Self::Cross];
    pub const NAMES: [&'static str; 3] = ["Stereo", "Ping-pong", "Cross"];

    pub fn at(v: f32) -> Self {
        Self::ALL[(v.max(0.0) as usize).min(2)]
    }
}

/// What a delay is set to, so far as an echo's time, side and level go.
#[derive(Clone, Copy, Debug)]
pub struct Settings {
    pub pattern: Pattern,
    pub feedback: f32,
    pub width: f32,
    pub morph: f32,
}

/// How far the way from echoes to a reverb is gone, and what that makes of each
/// of its parts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Morph {
    /// How much an echo is smeared each time round, from 0 to not quite 1.
    pub blur: f32,
    /// What of an echo stays one when it comes round, and what goes over to the
    /// tail: together all of its energy.
    pub stays: f32,
    pub goes: f32,
    /// What of the sound itself becomes echoes, and what goes into the tail at
    /// once.
    pub echo: f32,
    pub tail: f32,
}

impl Morph {
    pub fn at(morph: f32) -> Self {
        let part = |x: f32| match x {
            x if x <= 0.0 => (1.0, 0.0),
            x if x >= 1.0 => (0.0, 1.0),
            x => {
                let (sin, cos) = (x * std::f32::consts::FRAC_PI_2).sin_cos();
                (cos, sin)
            }
        };
        let (stays, goes) = part(morph);
        let (echo, tail) = part(ease(((morph - 0.35) / 0.65).clamp(0.0, 1.0)));
        Self {
            blur: 0.62 * ease((morph / 0.4).clamp(0.0, 1.0)),
            stays,
            goes,
            echo,
            tail,
        }
    }
}

/// One echo of a click that was as loud on both sides: when it comes back, in
/// seconds, and how loud on each side, against the first.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tap {
    pub at: f32,
    pub sides: [f32; 2],
}

/// Every echo of a click in every thread there is: when, on which side and how
/// loud, until each is under `least` or there are `most`.
fn rounds(
    set: &Settings,
    times: [f32; 2],
    least: f32,
    most: usize,
    mut each: impl FnMut(f32, usize, f32),
) {
    let morph = Morph::at(set.morph);
    // Held, nothing goes over.
    let stays = if set.feedback < 1.0 { morph.stays } else { 1.0 };
    // Where it goes round, one thread at a time: which side it starts on, and
    // whether it changes over.
    let threads: &[(usize, bool)] = match set.pattern {
        Pattern::Stereo => &[(0, false), (1, false)],
        Pattern::PingPong => &[(0, true)],
        Pattern::Cross => &[(0, true), (1, true)],
    };
    for &(mut side, swaps) in threads {
        let (mut at, mut level) = (0.0, morph.echo);
        for _ in 0..most {
            at += times[side];
            if level < least {
                break;
            }
            each(at, side, level);
            level *= set.feedback * stays;
            if swaps {
                side = 1 - side;
            }
        }
    }
}

/// The echoes of a click, in order, `times` apart on either side, until they
/// are under `least` or there are `most`. With nothing cut or driven, and each
/// at the middle of what it is smeared to.
pub fn taps(set: &Settings, times: [f32; 2], least: f32, most: usize) -> Vec<Tap> {
    let mut out: Vec<Tap> = Vec::new();
    rounds(set, times, least, most, |at, side, level| {
        let mut sides = [0.0; 2];
        sides[side] = level;
        // Two at once are one.
        match out.iter_mut().find(|t| (t.at - at).abs() < 1e-5) {
            Some(tap) => tap.sides[side] += level,
            None => out.push(Tap { at, sides }),
        }
    });
    out.sort_by(|a, b| a.at.total_cmp(&b.at));
    out.truncate(most);
    for tap in &mut out {
        tap.sides = spread(tap.sides, set.width);
    }
    out
}

/// What a click leaves in the tail: when something goes over to it, and how
/// loud that is on both sides together.
pub struct Wash {
    given: Vec<(f32, f32)>,
    decay: f32,
}

impl Wash {
    pub fn new(set: &Settings, times: [f32; 2], least: f32, most: usize) -> Self {
        let morph = Morph::at(set.morph);
        let in_all = if set.pattern == Pattern::PingPong {
            1.0
        } else {
            2f32.sqrt()
        };
        let mut given = vec![(0.0, morph.tail * in_all)];
        if morph.goes > 0.0 && set.feedback < 1.0 {
            rounds(set, times, least, most, |at, _, level| {
                given.push((at, level * set.feedback * morph.goes));
            });
        }
        given.retain(|(_, level)| *level > 0.0);
        Self {
            given,
            decay: decay((times[0] + times[1]) * 0.5, set.feedback),
        }
    }

    /// How loud what is in it is on each side, `t` seconds on, as if it were an
    /// echo.
    pub fn at(&self, t: f32) -> f32 {
        let given = self.given.iter().filter(|(at, _)| *at <= t);
        let power = given
            .map(|(at, level)| level * level * 10f32.powf(-6.0 * (t - at) / self.decay.max(1e-3)));
        (power.sum::<f32>() * 0.5).sqrt()
    }
}

/// Where one side's memory is read, and where it was read before that while the
/// one fades into the other.
#[derive(Clone, Copy)]
struct Head {
    at: f32,
    was: f32,
    /// How much sooner than that it is read, for what is smeared afterwards.
    early: f32,
    early_was: f32,
    fade: Glide,
}

impl Head {
    fn new() -> Self {
        Self {
            at: 2.0,
            was: 2.0,
            early: 0.0,
            early_was: 0.0,
            fade: Glide::at(1.0),
        }
    }

    /// Read `samples` behind from now on: at once, or over `over` samples. One
    /// fade at a time; the next begins where this one ends.
    /// Whether it began.
    fn go(&mut self, samples: f32, over: u32) -> bool {
        if !self.fade.still() || samples == self.at {
            return false;
        }
        self.early_was = self.early;
        (self.was, self.at) = (self.at, samples);
        self.fade = Glide::at(0.0);
        self.fade.go(1.0, over);
        true
    }

    /// What is there now, and how far the fade to it has got.
    #[inline]
    fn read(&mut self, buf: &[f32], write: usize, sway: f32) -> (f32, f32) {
        let new = read_cubic(buf, write, self.at - self.early + sway);
        if self.fade.still() {
            return (new, 1.0);
        }
        let f = ease(self.fade.next());
        let old = read_cubic(buf, write, self.was - self.early_was + sway);
        (old + (new - old) * f, f)
    }
}

/// How many samples a reading of the level is good for.
const EVERY: u32 = 16;
/// How far the modulation takes a read from where it is, at most, in seconds.
const SWAY: f32 = 0.004;

/// What wears a sound down each time round.
struct Wear {
    cuts: [Cut; 2],
    soft: Soft,
}

impl Wear {
    fn new() -> Self {
        Self {
            cuts: [Cut::new(true, 20.0), Cut::new(false, 20_000.0)],
            soft: Soft::default(),
        }
    }

    #[inline]
    fn step(&mut self, mut x: [f32; 2], drive: f32) -> [f32; 2] {
        for cut in &mut self.cuts {
            x = cut.step(x);
        }
        if drive > 0.0 {
            // The first twentieth of the knob is it coming in.
            let there = (drive * 20.0).min(1.0);
            let y = self.soft.step(x, drive * 4.0);
            x = [0, 1].map(|s| x[s] + (y[s] - x[s]) * there);
        }
        x
    }
}

pub struct Delay {
    sr: f32,
    /// What every parameter is set to, by its number.
    set: [f32; Delay::COUNT],
    buf_l: Vec<f32>,
    buf_r: Vec<f32>,
    write: usize,
    tempo: f64,
    pace: Pace,
    heads: [Head; 2],
    feedback: Glide,
    mix: Glide,
    width: Glide,
    drive: Glide,
    sway: Glide,
    /// How far the loop is held, with nothing let in and nothing let go.
    held: Glide,
    /// How much of the sound goes in on its own side rather than in the middle
    /// on the left, and how much of an echo goes back to the side it was on.
    routes: [Glide; 2],
    wear: Wear,
    /// How far it is from echoes to a reverb, and what that comes to.
    morph: Glide,
    parts: Morph,
    /// How much the echoes are smeared, which can be only once `blurs` are
    /// `on`.
    much: Glide,
    blurs: [Blur; 2],
    on: bool,
    /// For how many samples they have been asked for nothing.
    idle: usize,
    /// For what goes into the tail without having been an echo.
    first: Wear,
    tail: Tail,
    phase: f32,
    /// The level of what goes in, and what it turns the echoes down to.
    env: f32,
    duck: Glide,
    duck_db: Glide,
    wait: u32,
    /// For how many samples nothing has gone round.
    empty: usize,
    watch: Arc<Watch>,
    loudest: [f32; 2],
    since: u32,
}

/// What is in a reading, in order: both echo times in seconds, how far the
/// echoes are ducked in dB, and how loud they are on each side.
pub const WIDTH: usize = 5;

impl Delay {
    pub const TIME: u32 = 0;
    pub const FEEDBACK: u32 = 1;
    pub const MIX: u32 = 2;
    pub const SYNC: u32 = 3;
    pub const DIVISION: u32 = 4;
    /// Whether the right side has a time of its own.
    pub const APART: u32 = 5;
    pub const TIME_R: u32 = 6;
    pub const DIVISION_R: u32 = 7;
    pub const PATTERN: u32 = 8;
    pub const LOW_CUT: u32 = 9;
    pub const HIGH_CUT: u32 = 10;
    pub const DRIVE: u32 = 11;
    pub const SWAY: u32 = 12;
    pub const SWAY_RATE: u32 = 13;
    pub const WIDTH: u32 = 14;
    pub const DUCK: u32 = 15;
    pub const FREEZE: u32 = 16;
    /// From echoes to a reverb.
    pub const MORPH: u32 = 17;
    const COUNT: usize = 18;

    /// In order of their numbers.
    const DEFAULTS: [f32; Self::COUNT] = [
        0.3, 0.35, 0.3, 0.0, 5.0, 0.0, 0.3, 7.0, 0.0, 20.0, 20_000.0, 0.0, 0.0, 0.6, 1.0, 0.0, 0.0,
        0.0,
    ];

    pub fn new() -> Self {
        let mut d = Self {
            sr: 48_000.0,
            set: Self::DEFAULTS,
            buf_l: vec![0.0; 8],
            buf_r: vec![0.0; 8],
            write: 0,
            tempo: 120.0,
            pace: Pace::default(),
            heads: [Head::new(); 2],
            feedback: Glide::at(0.0),
            mix: Glide::at(0.0),
            width: Glide::at(1.0),
            drive: Glide::at(0.0),
            sway: Glide::at(0.0),
            held: Glide::at(0.0),
            routes: [Glide::at(1.0); 2],
            wear: Wear::new(),
            morph: Glide::at(0.0),
            parts: Morph::at(0.0),
            much: Glide::at(0.0),
            blurs: [0, 1].map(|side| Blur::new(side, 1.0)),
            on: false,
            idle: 0,
            first: Wear::new(),
            tail: Tail::new(1.0),
            phase: 0.0,
            env: 0.0,
            duck: Glide::at(1.0),
            duck_db: Glide::at(0.0),
            wait: 0,
            empty: 0,
            watch: Watch::new(WIDTH),
            loudest: [0.0; 2],
            since: 0,
        };
        d.aim();
        d
    }

    fn get(&self, id: u32) -> f32 {
        self.set[id as usize]
    }

    fn is(&self, id: u32) -> bool {
        self.get(id) >= 0.5
    }

    /// How long one echo takes on each side, in seconds, at this tempo.
    pub fn times(value: impl Fn(u32) -> f32, tempo: f64) -> [f32; 2] {
        let time = |free: u32, division: u32| {
            if value(Self::SYNC) < 0.5 {
                return value(free);
            }
            let (_, beats) =
                DIVISIONS[(value(division).max(0.0) as usize).min(DIVISIONS.len() - 1)];
            let mut seconds = beats * 60.0 / tempo.clamp(10.0, 1_000.0);
            while seconds > f64::from(LONGEST) {
                seconds /= 2.0;
            }
            seconds as f32
        };
        let left = time(Self::TIME, Self::DIVISION);
        match value(Self::APART) >= 0.5 {
            true => [left, time(Self::TIME_R, Self::DIVISION_R)],
            false => [left; 2],
        }
    }

    /// An echo's time in samples, whole ones: a read between two would dull
    /// every one that comes round.
    fn samples(&self, seconds: f32) -> usize {
        let room = self.buf_l.len().saturating_sub(1).max(1);
        ((seconds * self.sr) as usize).clamp(1, room)
    }

    /// Send everything to where it is set.
    fn aim(&mut self) {
        let over = self.pace.over();
        let pattern = Pattern::at(self.get(Self::PATTERN));
        let on = |yes: bool| yes as u8 as f32;
        self.feedback.go(self.get(Self::FEEDBACK), over);
        self.mix.go(self.get(Self::MIX), over);
        self.width.go(self.get(Self::WIDTH), over);
        self.drive.go(self.get(Self::DRIVE), over);
        self.sway.go(self.get(Self::SWAY), over);
        self.duck_db.go(self.get(Self::DUCK), over);
        self.held.go(on(self.is(Self::FREEZE)), over);
        self.routes[0].go(on(pattern != Pattern::PingPong), over);
        self.routes[1].go(on(pattern == Pattern::Stereo), over);
        self.morph.go(self.get(Self::MORPH), over);
        if self.morph.still() {
            self.parts = Morph::at(self.morph.now());
        }
        let cuts = [self.get(Self::LOW_CUT), self.get(Self::HIGH_CUT)];
        for wear in [&mut self.wear, &mut self.first] {
            wear.cuts[0].go(cuts[0], over);
            wear.cuts[1].go(cuts[1], over);
        }
    }

    /// Send both heads to where the echoes are to come from.
    fn reach(&mut self) {
        let times = Self::times(|id| self.get(id), self.tempo);
        let over = self.pace.over() * 3 / 2;
        self.smear();
        for (k, seconds) in times.into_iter().enumerate() {
            let mut d = self.samples(seconds);
            if self.on {
                d = d.max(blur::SHORTEST);
            }
            if self.heads[k].go(d as f32, over) && self.on {
                self.heads[k].early = self.blurs[k].go(d) as f32;
            }
        }
    }

    /// Put the smearing in when it is first wanted, and take it out when it has
    /// been doing nothing for longer than it remembers.
    fn smear(&mut self) {
        let still = self.heads.iter().all(|h| h.fade.still());
        let wanted = self.get(Self::MORPH) > 0.0;
        if wanted && !self.on && still {
            let sway = self.swing(self.sway.now() * (1.0 - self.held.now()));
            for (k, buf) in [&self.buf_l, &self.buf_r].into_iter().enumerate() {
                let (head, write) = (&mut self.heads[k], self.write);
                head.at = head.at.max(blur::SHORTEST as f32);
                let at = head.at + sway[k];
                let past = |ago: isize| read_cubic(buf, write, at + ago as f32);
                head.early = self.blurs[k].begin(head.at as usize, past) as f32;
            }
            (self.on, self.idle) = (true, 0);
        }
        if self.on {
            self.much
                .go(Morph::at(self.get(Self::MORPH)).blur, self.pace.over());
        }
        let long = self.blurs.iter().map(Blur::total).fold(0, usize::max);
        if self.on && !wanted && still && self.idle > long {
            self.on = false;
            self.heads.iter_mut().for_each(|h| h.early = 0.0);
        }
    }

    /// Where the modulation has the two reads, `depth` of the way it goes: a
    /// quarter of a turn apart, and both always behind where they are set,
    /// never ahead.
    #[inline]
    fn swing(&self, depth: f32) -> [f32; 2] {
        let far = depth * SWAY * self.sr * 0.5;
        if far <= 0.0 {
            return [0.0; 2];
        }
        let at = |phase: f32| far * (1.0 + (phase * std::f32::consts::TAU).sin());
        [at(self.phase), at(self.phase + 0.25)]
    }

    /// Whether it is echoes and nothing else.
    fn is_echoes(&self) -> bool {
        !self.on && self.morph.still() && self.morph.now() == 0.0 && self.tail.is_quiet()
    }

    /// Whether it is a delay as it always was: two lines, a gain round each,
    /// and nothing moving.
    fn is_plain(&self) -> bool {
        let still = [&self.feedback, &self.mix, &self.width, &self.drive]
            .into_iter()
            .chain([&self.sway, &self.held, &self.duck])
            .chain(&self.routes)
            .all(Glide::still);
        still
            && self.is_echoes()
            && self.width.now() == 1.0
            && self.drive.now() == 0.0
            && self.sway.now() == 0.0
            && self.held.now() == 0.0
            && self.duck.now() == 1.0
            && self.duck_db.to() == 0.0
            && self.routes.iter().all(|r| r.now() == 1.0)
            && self.wear.cuts.iter().all(Cut::is_open)
            && self.heads.iter().all(|h| h.fade.still())
    }

    /// Whether there is nothing left in it, and with nothing going in there
    /// will be nothing.
    fn is_empty(&self) -> bool {
        self.empty > self.buf_l.len()
            && self.env == 0.0
            && [&self.feedback, &self.mix, &self.width, &self.drive]
                .into_iter()
                .chain([&self.sway, &self.held, &self.duck, &self.duck_db])
                .chain([&self.morph, &self.much])
                .chain(&self.routes)
                .chain(self.heads.each_ref().map(|h| &h.fade))
                .all(Glide::still)
            && self.duck.now() == 1.0
            && self.wear.cuts.iter().all(Cut::is_still)
            && self.tail.is_quiet()
            && (!self.on || self.blurs.iter().all(Blur::is_quiet))
    }

    /// Silence for as long as this, which is all there is in it: only the
    /// wave that moves its echoes goes on.
    fn rest(&mut self, l: &mut [f32], r: &mut [f32]) {
        if !self.is_plain() {
            if self.sway.now() * (1.0 - self.held.now()) > 0.0 {
                let turn = self.get(Self::SWAY_RATE) / self.sr;
                for _ in 0..l.len() {
                    self.phase = (self.phase + turn).fract();
                }
            }
            let by = l.len() as u32 % EVERY;
            self.wait = (self.wait + EVERY - by) % EVERY;
        }
        l.fill(0.0);
        r.fill(0.0);
    }

    /// Whether the last `n` samples that went into the lines were nothing.
    fn went_by(&self, n: usize) -> bool {
        let (len, n) = (self.buf_l.len(), n.min(self.buf_l.len()));
        let from = (self.write + len - n) % len;
        let (one, two) = match from + n > len {
            true => (from..len, 0..from + n - len),
            false => (from..from + n, 0..0),
        };
        [&self.buf_l, &self.buf_r]
            .iter()
            .all(|b| is_silent(&b[one.clone()]) && is_silent(&b[two.clone()]))
    }

    fn run_plain(&mut self, l: &mut [f32], r: &mut [f32]) {
        let d = self.heads.map(|h| h.at as usize);
        let len = self.buf_l.len();
        let (feedback, mix) = (self.feedback.now(), self.mix.now());
        for i in 0..l.len() {
            let at = |d: usize| (self.write + len - d) % len;
            let dl = self.buf_l[at(d[0])];
            let dr = self.buf_r[at(d[1])];
            let inl = l[i];
            let inr = r[i];
            self.buf_l[self.write] = fd(inl + dl * feedback);
            self.buf_r[self.write] = fd(inr + dr * feedback);
            l[i] = inl * (1.0 - mix) + dl * mix;
            r[i] = inr * (1.0 - mix) + dr * mix;
            self.write = (self.write + 1) % len;
        }
    }

    fn run_full(&mut self, l: &mut [f32], r: &mut [f32]) {
        let len = self.buf_l.len();
        let (rise, fall) = (
            1.0 - (-1.0 / (0.004 * self.sr)).exp(),
            1.0 - (-1.0 / (0.08 * self.sr)).exp(),
        );
        let turn = self.get(Self::SWAY_RATE) / self.sr;
        let cuts = [self.get(Self::LOW_CUT), self.get(Self::HIGH_CUT)];
        let echoes = self.is_echoes();
        for i in 0..l.len() {
            let dry = [l[i], r[i]];
            let held = self.held.next();

            let depth = self.sway.next() * (1.0 - held);
            if depth > 0.0 {
                self.phase = (self.phase + turn).fract();
            }
            let sway = self.swing(depth);
            let read = [
                self.heads[0].read(&self.buf_l, self.write, sway[0]),
                self.heads[1].read(&self.buf_r, self.write, sway[1]),
            ];
            let mut echo = read.map(|(x, _)| x);
            if self.on {
                let much = self.much.next();
                for (k, (x, there)) in read.into_iter().enumerate() {
                    echo[k] = self.blurs[k].step(x, much, there);
                }
            }
            if !self.morph.still() {
                self.parts = Morph::at(self.morph.next());
            }
            let parts = self.parts;

            // Back into the loop, each where it goes.
            let feedback = self.feedback.next();
            let [own, stay] = self.routes.each_mut().map(Glide::next);
            let middle = (dry[0] + dry[1]) * 0.5;
            let into = [middle + (dry[0] - middle) * own, dry[1] * own];
            let back = [
                echo[1] + (echo[0] - echo[1]) * stay,
                echo[0] + (echo[1] - echo[0]) * stay,
            ];
            let round = feedback * parts.stays;
            let x = [0, 1].map(|s| into[s] * parts.echo + back[s] * round);
            let drive = self.drive.next();
            let mut x = self.wear.step(x, drive);
            if held > 0.0 {
                x = [
                    x[0] + (back[0] - x[0]) * held,
                    x[1] + (back[1] - x[1]) * held,
                ];
            }
            self.buf_l[self.write] = fd(x[0]);
            self.buf_r[self.write] = fd(x[1]);
            self.write = (self.write + 1) % len;

            // And over into the tail, from which nothing comes back.
            if !echoes {
                let mut x = [0.0; 2];
                if parts.tail > 0.0 {
                    // Of both sides, but no more than went in on the left.
                    let own = parts.tail * (0.5 + 0.5 * own).sqrt();
                    x = self.first.step(dry.map(|x| x * own), drive);
                }
                let goes = parts.goes * feedback;
                let x = [0, 1].map(|s| (x[s] + back[s] * goes) * (1.0 - held));
                let of = [&self.heads[0], &self.heads[1]];
                let ring = || Ring {
                    time: (of[0].at + of[1].at) * 0.5 / self.sr,
                    feedback,
                    cuts,
                    held,
                };
                let tail = self.tail.step(x, self.sway.now(), ring);
                echo = [echo[0] + tail[0], echo[1] + tail[1]];
            }

            // Out of the way of what is playing.
            let level = dry[0].abs().max(dry[1].abs());
            let pole = if level > self.env { rise } else { fall };
            self.env = fd(self.env + (level - self.env) * pole);
            match self.wait {
                0 => {
                    let duck = self.duck_db.skip(EVERY);
                    // From nothing for what is as good as silence to all of it
                    // for what is properly playing.
                    let loud = (20.0 * self.env.max(1e-6).log10() + 48.0) / 30.0;
                    let to = db2lin(-duck * ease(loud.clamp(0.0, 1.0)));
                    self.duck.go(if duck > 0.0 { to } else { 1.0 }, EVERY);
                    self.wait = EVERY - 1;
                }
                _ => self.wait -= 1,
            }
            let quiet = self.duck.next();
            let wet = spread(echo, self.width.next()).map(|x| x * quiet);
            let mix = self.mix.next();
            l[i] = dry[0] * (1.0 - mix) + wet[0] * mix;
            r[i] = dry[1] * (1.0 - mix) + wet[1] * mix;
        }
    }

    /// Say how loud the last of the echoes was, some sixty times a second.
    fn report(&mut self, n: usize) {
        let len = self.buf_l.len();
        for (k, buf) in [&self.buf_l, &self.buf_r].into_iter().enumerate() {
            let d = self.heads[k].at as usize;
            let first = self.write + 2 * len - n.min(len) - d;
            let most = (0..n.min(len))
                .step_by(4)
                .map(|i| buf[(first + i) % len].abs());
            self.loudest[k] = most.fold(self.loudest[k], f32::max);
        }
        self.since += n as u32;
        if self.since as f32 >= self.sr / 90.0 {
            let seconds = |k: usize| self.heads[k].at / self.sr;
            let down = 20.0 * self.duck.now().max(1e-6).log10();
            let [a, b] = self.loudest;
            self.watch.tell(&[seconds(0), seconds(1), down, a, b]);
            (self.loudest, self.since) = ([0.0; 2], 0);
        }
    }
}

impl Default for Delay {
    fn default() -> Self {
        Self::new()
    }
}

impl Plugin for Delay {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }
    fn name(&self) -> &str {
        "Delay"
    }
    fn prepare(&mut self, sr: f32, _block: usize) {
        self.sr = sr.max(1.0);
        // Room for the longest, and for what is read round about it.
        let max = (self.sr * (LONGEST + 2.0 * SWAY)) as usize + 8;
        self.buf_l = vec![0.0; max];
        self.buf_r = vec![0.0; max];
        self.write = 0;
        self.pace.prepare(self.sr);
        for wear in [&mut self.wear, &mut self.first] {
            wear.cuts.iter_mut().for_each(|c| c.prepare(self.sr));
            wear.soft = Soft::default();
        }
        self.blurs = [0, 1].map(|side| Blur::new(side, self.sr));
        self.much = Glide::at(0.0);
        (self.on, self.idle) = (false, 0);
        self.tail = Tail::new(self.sr);
        self.heads = [Head::new(); 2];
        (self.env, self.phase, self.wait, self.empty) = (0.0, 0.0, 0, 0);
        self.duck = Glide::at(1.0);
        self.aim();
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _notes: &[NoteEvent]) {
        let n = l.len().min(r.len());
        let (l, r) = (&mut l[..n], &mut r[..n]);
        self.reach();
        let silent = is_silent(l) && is_silent(r);
        if silent && self.is_empty() {
            self.rest(l, r);
        } else {
            match self.is_plain() {
                true => self.run_plain(l, r),
                false => self.run_full(l, r),
            }
            self.empty = match silent && self.went_by(n) {
                true => self.empty.saturating_add(n),
                false => 0,
            };
        }
        self.pace.begun();
        let asked = self.much.now() > 0.0 || !self.much.still() || self.sway.now() > 0.0;
        self.idle = if asked { 0 } else { self.idle + n };
        if self.watch.on() {
            self.report(n);
        }
    }
    fn params(&self) -> Vec<ParamInfo> {
        let v = |id: u32| self.get(id);
        let names = DIVISIONS.map(|(name, _)| name);
        let switch = |id: u32, name: &str| ParamInfo::choice(id, name, &["Off", "On"], v(id));
        vec![
            ParamInfo::new(Self::TIME, "time", 0.01, 2.0, v(Self::TIME)).log(),
            ParamInfo::new(Self::FEEDBACK, "feedback", 0.0, 0.95, v(Self::FEEDBACK)),
            ParamInfo::new(Self::MIX, "mix", 0.0, 1.0, v(Self::MIX)),
            switch(Self::SYNC, "sync"),
            ParamInfo::choice(Self::DIVISION, "length", &names, v(Self::DIVISION)),
            switch(Self::APART, "right apart"),
            ParamInfo::new(Self::TIME_R, "right time", 0.01, 2.0, v(Self::TIME_R)).log(),
            ParamInfo::choice(
                Self::DIVISION_R,
                "right length",
                &names,
                v(Self::DIVISION_R),
            ),
            ParamInfo::choice(Self::PATTERN, "pattern", &Pattern::NAMES, v(Self::PATTERN)),
            ParamInfo::new(Self::LOW_CUT, "low cut", 20.0, 2_000.0, v(Self::LOW_CUT)).log(),
            ParamInfo::new(
                Self::HIGH_CUT,
                "high cut",
                200.0,
                20_000.0,
                v(Self::HIGH_CUT),
            )
            .log(),
            ParamInfo::new(Self::DRIVE, "drive", 0.0, 1.0, v(Self::DRIVE)),
            ParamInfo::new(Self::SWAY, "sway", 0.0, 1.0, v(Self::SWAY)),
            ParamInfo::new(Self::SWAY_RATE, "sway rate", 0.05, 8.0, v(Self::SWAY_RATE)).log(),
            ParamInfo::new(Self::WIDTH, "width", 0.0, 2.0, v(Self::WIDTH)),
            ParamInfo::new(Self::DUCK, "duck dB", 0.0, 30.0, v(Self::DUCK)),
            switch(Self::FREEZE, "freeze"),
            ParamInfo::new(Self::MORPH, "morph", 0.0, 1.0, v(Self::MORPH)),
        ]
    }
    fn set_param(&mut self, id: u32, value: f32) {
        self.pace.at_once = id <= Self::MIX && self.is_plain();
        self.turn(id, value);
        if self.pace.at_once {
            self.reach();
        }
        self.pace.at_once = false;
    }
    fn turn(&mut self, id: u32, value: f32) {
        let (min, max) = match id {
            Self::TIME | Self::TIME_R => (0.001, 2.0),
            Self::FEEDBACK => (0.0, 0.95),
            Self::DIVISION | Self::DIVISION_R => (0.0, DIVISIONS.len() as f32 - 1.0),
            Self::PATTERN => (0.0, 2.0),
            Self::LOW_CUT => (20.0, 2_000.0),
            Self::HIGH_CUT => (200.0, 20_000.0),
            Self::SWAY_RATE => (0.05, 8.0),
            Self::WIDTH => (0.0, 2.0),
            Self::DUCK => (0.0, 30.0),
            _ => (0.0, 1.0),
        };
        if let Some(set) = self.set.get_mut(id as usize) {
            let value = value.clamp(min, max);
            if *set != value {
                *set = value;
                self.aim();
            }
        }
    }
    fn follows_song(&self) -> bool {
        true
    }
    fn set_song(&mut self, song: &[SongPosition]) {
        if let Some(now) = song.last() {
            self.tempo = now.tempo;
        }
    }
    fn watch(&self) -> Option<Arc<Watch>> {
        Some(Arc::clone(&self.watch))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_that_is_empty_rests_and_is_not_heard_to() {
        for (of, sets) in [
            ("as it is new", &[][..]),
            (
                "with everything in use",
                &[
                    (Delay::PATTERN, 2.0),
                    (Delay::DRIVE, 0.5),
                    (Delay::SWAY, 0.7),
                    (Delay::DUCK, 12.0),
                    (Delay::LOW_CUT, 150.0),
                    (Delay::HIGH_CUT, 6_000.0),
                ],
            ),
            (
                "half way to a reverb",
                &[(Delay::MORPH, 0.5), (Delay::DRIVE, 0.3), (Delay::SWAY, 0.4)],
            ),
            ("a reverb", &[(Delay::MORPH, 1.0)]),
        ] {
            let make = || {
                let mut d = Delay::new();
                let short = [(Delay::TIME, 0.1), (Delay::FEEDBACK, 0.2)];
                (short.iter().chain(sets)).for_each(|&(id, v)| d.set_param(id, v));
                d.prepare(48_000.0, 512);
                d
            };
            resting_is_not_heard(of, make, 14, |d| d.empty = 0, Delay::is_empty);
        }
    }

    #[test]
    fn what_an_echo_loses_the_tail_has() {
        for pattern in Pattern::ALL {
            for morph in [0.0, 0.2, 0.5, 0.8, 1.0] {
                let set = Settings {
                    pattern,
                    feedback: 0.7,
                    width: 1.0,
                    morph,
                };
                let (taps, wash) = (
                    taps(&set, [0.2; 2], 1e-6, 40),
                    Wash::new(&set, [0.2; 2], 1e-6, 40),
                );
                let whole = if pattern == Pattern::PingPong {
                    1.0
                } else {
                    2.0
                };
                for k in 1..8 {
                    // Just before the echo comes round, both together.
                    let t = 0.2 * k as f32;
                    let echo = taps.iter().find(|x| (x.at - t).abs() < 1e-3);
                    let echo = echo.map_or(0.0, |x| x.sides.iter().map(|x| x * x).sum());
                    let there = echo + 2.0 * wash.at(t - 1e-3).powi(2);
                    let want = whole * 0.49f32.powi(k - 1);
                    // The tail is on its way down while the echo waits.
                    let least = want * 0.45;
                    assert!(
                        there <= want * 1.02 && there >= least,
                        "{pattern:?} {morph}, {k}: {there} of {want}"
                    );
                }
            }
        }
    }
}
