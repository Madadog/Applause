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

use std::sync::Arc;

use applause_plugin::{NoteEvent, ParamInfo, Plugin, PluginKind, SongPosition, Watch};

use super::common::*;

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
}

/// One echo of a click that was as loud on both sides: when it comes back, in
/// seconds, and how loud on each side, against the first.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tap {
    pub at: f32,
    pub sides: [f32; 2],
}

/// The echoes of a click, in order, `times` apart on either side, until they
/// are under `least` or there are `most`. With nothing cut or driven.
pub fn taps(set: &Settings, times: [f32; 2], least: f32, most: usize) -> Vec<Tap> {
    let mut out = Vec::new();
    let mut add = |at: f32, side: usize, level: f32| {
        let mut sides = [0.0; 2];
        sides[side] = level;
        // Two at once are one.
        match out.iter_mut().find(|t: &&mut Tap| (t.at - at).abs() < 1e-5) {
            Some(tap) => tap.sides[side] += level,
            None => out.push(Tap { at, sides }),
        }
    };
    // Where it goes round, one thread at a time: which side it starts on, and
    // whether it changes over.
    let threads: &[(usize, bool)] = match set.pattern {
        Pattern::Stereo => &[(0, false), (1, false)],
        Pattern::PingPong => &[(0, true)],
        Pattern::Cross => &[(0, true), (1, true)],
    };
    for &(mut side, swaps) in threads {
        let (mut at, mut level) = (0.0, 1.0);
        for _ in 0..most {
            at += times[side];
            if level < least {
                break;
            }
            add(at, side, level);
            level *= set.feedback;
            if swaps {
                side = 1 - side;
            }
        }
    }
    out.sort_by(|a, b| a.at.total_cmp(&b.at));
    out.truncate(most);
    for tap in &mut out {
        tap.sides = spread(tap.sides, set.width);
    }
    out
}

/// Where one side's memory is read, and where it was read before that while the
/// one fades into the other.
#[derive(Clone, Copy)]
struct Head {
    at: f32,
    was: f32,
    fade: Glide,
}

impl Head {
    fn new() -> Self {
        Self {
            at: 2.0,
            was: 2.0,
            fade: Glide::at(1.0),
        }
    }

    /// Read `samples` behind from now on: at once, or over `over` samples. One
    /// fade at a time; the next begins where this one ends.
    fn go(&mut self, samples: f32, over: u32) {
        if !self.fade.still() || samples == self.at {
            return;
        }
        (self.was, self.at) = (self.at, samples);
        self.fade = Glide::at(0.0);
        self.fade.go(1.0, over);
    }

    #[inline]
    fn read(&mut self, buf: &[f32], write: usize, sway: f32) -> f32 {
        if self.fade.still() {
            return read_cubic(buf, write, self.at + sway);
        }
        let f = ease(self.fade.next());
        let new = read_cubic(buf, write, self.at + sway);
        let old = read_cubic(buf, write, self.was + sway);
        old + (new - old) * f
    }
}

/// How many samples a reading of the level is good for.
const EVERY: u32 = 16;
/// How far the modulation takes a read from where it is, at most, in seconds.
const SWAY: f32 = 0.004;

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
    cuts: [Cut; 2],
    soft: Soft,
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
    const COUNT: usize = 17;

    /// In order of their numbers.
    const DEFAULTS: [f32; Self::COUNT] = [
        0.3, 0.35, 0.3, 0.0, 5.0, 0.0, 0.3, 7.0, 0.0, 20.0, 20_000.0, 0.0, 0.0, 0.6, 1.0, 0.0, 0.0,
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
            cuts: [Cut::new(true, 20.0), Cut::new(false, 20_000.0)],
            soft: Soft::default(),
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
        self.cuts[0].go(self.get(Self::LOW_CUT), over);
        self.cuts[1].go(self.get(Self::HIGH_CUT), over);
    }

    /// Send both heads to where the echoes are to come from.
    fn reach(&mut self) {
        let times = Self::times(|id| self.get(id), self.tempo);
        let over = self.pace.over() * 3 / 2;
        for (k, seconds) in times.into_iter().enumerate() {
            let d = self.samples(seconds) as f32;
            self.heads[k].go(d, over);
        }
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
            && self.width.now() == 1.0
            && self.drive.now() == 0.0
            && self.sway.now() == 0.0
            && self.held.now() == 0.0
            && self.duck.now() == 1.0
            && self.duck_db.to() == 0.0
            && self.routes.iter().all(|r| r.now() == 1.0)
            && self.cuts.iter().all(Cut::is_open)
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
                .chain(&self.routes)
                .chain(self.heads.each_ref().map(|h| &h.fade))
                .all(Glide::still)
            && self.duck.now() == 1.0
            && self.cuts.iter().all(Cut::is_still)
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
        for i in 0..l.len() {
            let dry = [l[i], r[i]];
            let held = self.held.next();

            // The two sides a quarter of a turn apart, and both always behind
            // where they are set, never ahead.
            let far = self.sway.next() * (1.0 - held) * SWAY * self.sr * 0.5;
            let sway = match far > 0.0 {
                true => {
                    self.phase = (self.phase + turn).fract();
                    let at = |phase: f32| far * (1.0 + (phase * std::f32::consts::TAU).sin());
                    [at(self.phase), at(self.phase + 0.25)]
                }
                false => [0.0; 2],
            };
            let echo = [
                self.heads[0].read(&self.buf_l, self.write, sway[0]),
                self.heads[1].read(&self.buf_r, self.write, sway[1]),
            ];

            // Back into the loop, each where it goes.
            let feedback = self.feedback.next();
            let [own, stay] = self.routes.each_mut().map(Glide::next);
            let middle = (dry[0] + dry[1]) * 0.5;
            let into = [middle + (dry[0] - middle) * own, dry[1] * own];
            let back = [
                echo[1] + (echo[0] - echo[1]) * stay,
                echo[0] + (echo[1] - echo[0]) * stay,
            ];
            let mut x = [into[0] + back[0] * feedback, into[1] + back[1] * feedback];
            for cut in &mut self.cuts {
                x = cut.step(x);
            }
            let drive = self.drive.next();
            if drive > 0.0 {
                // The first twentieth of the knob is it coming in.
                let there = (drive * 20.0).min(1.0);
                let y = self.soft.step(x, drive * 4.0);
                x = [0, 1].map(|s| x[s] + (y[s] - x[s]) * there);
            }
            if held > 0.0 {
                x = [
                    x[0] + (back[0] - x[0]) * held,
                    x[1] + (back[1] - x[1]) * held,
                ];
            }
            self.buf_l[self.write] = fd(x[0]);
            self.buf_r[self.write] = fd(x[1]);
            self.write = (self.write + 1) % len;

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
        self.cuts.iter_mut().for_each(|c| c.prepare(self.sr));
        self.soft = Soft::default();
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
}
