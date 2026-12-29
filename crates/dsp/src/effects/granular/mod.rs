//! **Granular**: what was just played, cut into grains of a few hundredths of a
//! second and scattered again: a cloud of it, a chord of it, a moment of it held
//! for ever.
//!
//! * The last several seconds are on a [`tape`]. A grain ([`grain`]) begins so
//!   far back on it, plus as much more as chance says, up to the *spray*, and is
//!   played at its own pitch, on its own side, under its own window.
//! * **When a grain begins, and what chance says about it,** is worked out from
//!   where the song is and a seed: the `n`th grain of a song is the same grain
//!   every time it is played, and in a render that starts just before it.
//! * What the grains make can be [smeared](smear), and goes back onto the tape
//!   through a low cut, a high cut and a hold on how loud it can get, so that
//!   whatever the feedback is, what comes round is bounded.
//! * **Freeze** stops the tape. What had been playing plays out, and every grain
//!   from then on is cut from what was there: one gives way to the other a grain
//!   at a time, which is a crossfade.
//!
//! No grain starts closer to the present than one [`TICK`], so the feedback of a
//! tick can be written after all its grains have been read. That is all the
//! delay there is; the latency is none, since what comes in goes straight
//! through beside it.

mod grain;
pub mod params;
mod presets;
mod smear;
mod tape;

use std::sync::Arc;

use applause_plugin::{NoteEvent, ParamInfo, Plugin, PluginKind, SongPosition, Watch};

use self::grain::{Grain, MOST};
use self::params::{length_beats, on_scale, param as p, FURTHEST, LONGEST, SPRAYED};
use self::smear::Smear;
use self::tape::{Tape, LATE};
use super::common::{db2lin, ease, fd, Cut, Glide, Pace};
use super::glitch::beat::{Beats, Moved};
use super::glitch::board::Board;
use super::glitch::moves::{chance, Turning};
use crate::parts::wide::{on_path, Eight, Path};
use crate::shelf::Preset;

pub use self::grain::Window;

/// Samples between one look at what moves and the next.
const TICK: i64 = MOST as i64;
/// The most grains there are at once.
pub const GRAINS: usize = 64;
/// How many places in a block the song may be said to be at.
const MARKS: usize = 16;
/// Quieter than this is silence.
const SILENCE: f32 = 1e-6;
/// Samples a tape that starts again takes to do so.
const SEAM: i64 = 256;

/// What a reading of the [`Watch`] has in it, in order.
pub mod told {
    /// The loudest there was since the last reading: put on the tape, and going
    /// out.
    pub const IN: usize = 0;
    pub const OUT: usize = 1;
    /// Where the grains are cut, in seconds back, and how much further they may
    /// be, with everything that moves that.
    pub const LAG: usize = 2;
    pub const SPRAY: usize = 3;
    pub const FROZEN: usize = 4;
    pub const LFO: usize = 5;
    /// How many grains there are.
    pub const COUNT: usize = 6;
    pub const SIZE: usize = 7;
    /// And from here on some of them, two numbers each ([`super::Seen`]).
    pub const GRAINS: usize = 8;
    /// How many of them are told.
    pub const SHOWN: usize = 24;
    pub const WIDTH: usize = GRAINS + 2 * SHOWN;
}

/// A grain as an editor sees it, which two numbers are enough for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seen {
    /// Seconds back on the tape.
    pub lag: f32,
    /// How far through it is, from 0 to 1.
    pub along: f32,
    /// In semitones.
    pub pitch: f32,
    pub reversed: bool,
    /// From −1 to 1.
    pub side: f32,
    /// How loud, from 0 to 1.
    pub level: f32,
}

impl Seen {
    const FAR: f32 = 16.0;

    fn pack(&self) -> [f32; 2] {
        let whole = |x: f32, most: f32| (x.clamp(0.0, 1.0) * most).round();
        let place = whole(self.lag / Self::FAR, 4_095.0);
        let pitch = whole((self.pitch + 64.0) / 128.0, 127.0) + 128.0 * self.reversed as u8 as f32;
        [
            place * 4_096.0 + whole(self.along, 4_095.0),
            (pitch * 256.0 + whole(self.side * 0.5 + 0.5, 255.0)) * 256.0
                + whole(self.level, 255.0),
        ]
    }

    /// What was told as `two`, if it was a grain.
    pub fn unpack(two: &[f32]) -> Option<Self> {
        let &[a, b] = two else { return None };
        if b == 0.0 {
            return None;
        }
        let (a, b) = (a as u32, b as u32);
        let pitch = b >> 16;
        Some(Seen {
            lag: (a >> 12) as f32 / 4_095.0 * Self::FAR,
            along: (a & 4_095) as f32 / 4_095.0,
            pitch: (pitch & 127) as f32 / 127.0 * 128.0 - 64.0,
            reversed: pitch > 127,
            side: (b >> 8 & 255) as f32 / 127.5 - 1.0,
            level: (b & 255) as f32 / 255.0,
        })
    }
}

/// How everything stands for the grains of one tick.
#[derive(Clone, Copy, Debug, Default)]
struct Now {
    lfo: f32,
    /// Seconds, both.
    lag: f32,
    spray: f32,
    /// Samples.
    size: f32,
    /// Grains a sample.
    density: f64,
    /// How little the grains have to do with one another, from 0 to 1.
    apart: f32,
}

/// `x` as it is until it is loud, and then ever less of it: never as much as 1.
#[inline]
fn bent(x: f32) -> f32 {
    const KNEE: f32 = 0.6;
    let over = (x.abs() - KNEE) / (1.0 - KNEE);
    match over > 0.0 {
        true => (KNEE + (1.0 - KNEE) * over / (1.0 + over)).copysign(x),
        false => x,
    }
}

/// The loudest there is in it.
fn loudest(x: &[[f32; 2]]) -> f32 {
    top(x.as_flattened())
}

/// The same of one side.
fn top(x: &[f32]) -> f32 {
    // Eight by themselves, or each would wait for the one before it.
    let (eights, rest) = x.as_chunks::<8>();
    let mut most = [0.0f32; 8];
    for x in eights {
        for (most, x) in most.iter_mut().zip(x) {
            *most = most.max(x.abs());
        }
    }
    most.iter().chain(rest).fold(0.0, |m, x| m.max(x.abs()))
}

/// What keeps the feedback from piling up: the louder the cloud is, over a
/// level that nothing it is meant for comes near, the less of it goes round
/// again. A soft limit alone would hold it too, but as a roar.
#[derive(Default)]
struct Hold {
    /// The square of how loud it has been lately.
    loud: f32,
    /// How much of that is new, in every sample.
    pole: f32,
}

impl Hold {
    /// As loud as it may be and still go round as it is.
    const MOST: f32 = 0.35;

    fn prepare(&mut self, rate: f32) {
        self.loud = 0.0;
        self.pole = 1.0 - (-1.0 / (0.05 * rate)).exp();
    }

    #[inline]
    fn step(&mut self, x: [f32; 2]) -> f32 {
        const MOST: f32 = Hold::MOST * Hold::MOST;
        let now = 0.5 * (x[0] * x[0] + x[1] * x[1]);
        self.loud = fd(self.loud + (now - self.loud) * self.pole);
        match self.loud > MOST {
            true => (MOST / self.loud).sqrt(),
            false => 1.0,
        }
    }
}

/// What the grains and the smear come to, added to `wet`.
#[inline(always)]
fn cloud<E: Eight>(grains: &mut [Grain], tape: &Tape, smear: &mut Smear, wet: &mut [[f32; 2]]) {
    for g in grains.iter_mut().filter(|g| g.alive()) {
        g.add::<E>(&tape.levels[g.level], wet);
    }
    smear.run::<E>(wet);
}

pub struct Granular {
    path: Path,
    rate: f32,
    board: Board,
    beats: Beats,
    tape: Tape,
    grains: Box<[Grain; GRAINS]>,
    window: Window,
    means: [f32; 2],
    lfo: Turning,
    now: Now,
    /// The grains there have been since the beginning of the song, and the part
    /// of the next that has gone by.
    count: f64,
    /// The samples from the last look at which one begins, and which it is.
    births: [(i64, i64); 8],
    due: usize,
    looked: i64,
    /// Where the present was when the tape was told to stop, and for how many
    /// samples more it runs.
    frozen: Option<i64>,
    runs: i64,
    /// Samples since it started again.
    seam: i64,
    /// The place of the first sound on it.
    began: i64,
    smear: Smear,
    cuts: [Cut; 2],
    hold: Hold,
    pace: Pace,
    feedback: Glide,
    mix: Glide,
    output: Glide,
    time: i64,
    ticked: i64,
    song: [Option<SongPosition>; MARKS],
    quiet: i64,
    blank: i64,
    asleep: bool,
    watch: Arc<Watch>,
    row: [f32; told::WIDTH],
    peaks: [f32; 2],
    since: i64,
}

impl Granular {
    pub fn new() -> Self {
        let window = Window::at(0.0);
        let mut g = Self {
            path: Path::best(),
            rate: 48_000.0,
            board: Board::new(params::infos()),
            beats: Beats::new(48_000.0),
            tape: Tape::new(),
            grains: Box::new([Grain::over(); GRAINS]),
            window,
            means: window.means(),
            lfo: Turning::new(),
            now: Now::default(),
            count: 0.0,
            births: [(0, 0); 8],
            due: 0,
            looked: 0,
            frozen: None,
            runs: 0,
            seam: SEAM,
            began: 0,
            smear: Smear::new(),
            // The low cut is never open: grains of what is slower than they are
            // long all add up, and round and round that would be a rumble.
            cuts: [Cut::new(true, 19.0), Cut::new(false, 20_000.0)],
            hold: Hold::default(),
            pace: Pace::default(),
            feedback: Glide::at(0.0),
            mix: Glide::at(0.0),
            output: Glide::at(1.0),
            time: 0,
            ticked: 0,
            song: [None; MARKS],
            quiet: 0,
            blank: 0,
            asleep: true,
            watch: Watch::new(told::WIDTH),
            row: [0.0; told::WIDTH],
            peaks: [0.0; 2],
            since: 0,
        };
        g.aim();
        g
    }

    fn put(&mut self, id: u32, value: f32) {
        if self.board.set(id, value) {
            if id == p::WINDOW {
                self.window = Window::at(value);
                self.means = self.window.means();
            }
            self.aim();
        }
    }

    fn aim(&mut self) {
        let over = self.pace.over();
        let b = &self.board;
        self.feedback.go(b.get(p::FEEDBACK), over);
        self.mix.go(b.get(p::MIX), over);
        self.output.go(db2lin(b.get(p::OUTPUT)), over);
        self.cuts[0].go(b.get(p::LOW_CUT), over);
        self.cuts[1].go(b.get(p::HIGH_CUT), over);
        self.smear.set(b.get(p::SMEAR), b.get(p::SMEAR_SIZE), over);
        let (sync, hz) = (b.is(p::LFO_SYNC), b.get(p::LFO_RATE));
        (self.lfo).set(b.get(p::LFO_SHAPE), sync, hz, b.get(p::LFO_ROUND));
    }

    /// Everything as it is at this moment.
    fn look(&self) -> Now {
        let b = &self.board;
        let beat = self.beats.beat_at(self.time);
        let lfo = self.lfo.at(beat, 0.0);
        let lag = match b.is(p::SYNC) {
            true => {
                let beats = length_beats(b.get(p::BEHIND));
                let mut seconds = self.beats.samples(beats) / f64::from(self.rate);
                while seconds > f64::from(FURTHEST) {
                    seconds *= 0.5;
                }
                seconds as f32
            }
            false => b.get(p::POSITION),
        };
        let lag = (lag * (1.0 + b.get(p::TO_POSITION) * lfo)).clamp(0.0, FURTHEST);
        let size = b.get(p::SIZE) * (2.0 * b.get(p::TO_SIZE) * lfo).exp2();
        let size = size.clamp(5.0, LONGEST) * 0.001 * self.rate;
        let more = 2.0 * b.get(p::TO_DENSITY) * lfo;
        let density = match b.is(p::EVERY_SYNC) {
            // In time it is twice as many or half, and nothing between.
            true => {
                let beats = length_beats(b.get(p::EVERY));
                f64::from(more.round().exp2()) / self.beats.samples(beats)
            }
            false => f64::from(b.get(p::DENSITY)) * f64::from(more.exp2()) / f64::from(self.rate),
        };
        // No more than there is room for.
        let density = density.min(f64::from((GRAINS as f32 - 4.0) / size));
        let spray = b.get(p::SPRAY);
        let loose = 300.0 * spray + b.get(p::SPREAD) + 0.3 * b.get(p::PITCH).abs();
        Now {
            lfo,
            lag,
            spray,
            size,
            density,
            apart: 1.0 - (-loose - 4.0 * b.get(p::REVERSE)).exp(),
        }
    }

    /// Count the grains from the beginning of the song again.
    fn recount(&mut self) {
        let each = f64::from(self.board.get(p::DENSITY)) / f64::from(self.rate);
        self.count = self.beats.sample_at(self.time) as f64 * each;
    }

    /// Every so often: how everything is, and which grains begin before the
    /// next time, which is `span` samples from now.
    fn tick(&mut self, span: i64) {
        let went = self.time - self.ticked;
        self.ticked = self.time;
        self.lfo.go(went as f64 / f64::from(self.rate));
        self.count += went as f64 * self.now.density;
        self.now = self.look();
        self.freeze();

        let per = self.now.density;
        let from = match self.board.is(p::EVERY_SYNC) {
            true => self.beats.beat_at(self.time) * self.beats.samples(1.0) * per,
            false => self.count,
        };
        let (seed, jitter) = (self.seed(), f64::from(self.board.get(p::JITTER)) * 0.999);
        (self.due, self.looked) = (0, self.time);
        let last = from + span as f64 * per;
        for n in (from - 1.0).floor() as i64..=last.floor() as i64 {
            let at = n as f64 + jitter * f64::from(chance(seed, n, ask::WHEN));
            // On the nearest sample, as a beat is.
            let at = ((at - from) / per + 0.5 + 1e-6).floor() as i64;
            if (0..span).contains(&at) && self.due < self.births.len() {
                self.births[self.due] = (at, n);
                self.due += 1;
            }
        }
        self.births[..self.due].sort_unstable();
    }

    fn seed(&self) -> u64 {
        // Not the glitch effect's chances, in a song that has both.
        self.board.get(p::SEED) as u64 + 100_000
    }

    /// Stop the tape, or start it. Told to stop before there is anything on it
    /// where the grains are cut, as a song that begins frozen is, it waits
    /// until there is.
    fn freeze(&mut self) {
        let needs = (self.now.lag + self.now.spray) * self.rate + self.now.size;
        let has = self.tape.end() - self.began >= needs as i64;
        match (self.board.is(p::FREEZE), self.frozen) {
            (true, None) if !has => {}
            (true, None) => {
                self.frozen = Some(self.tape.end());
                let left = self.grains.iter().map(|g| g.long - g.age).max();
                self.runs = i64::from(left.unwrap_or(0)) + 2 * SEAM + LATE[2];
            }
            (false, Some(_)) => {
                self.frozen = None;
                if self.runs == 0 {
                    self.tape.close(SEAM);
                    self.seam = 0;
                }
            }
            _ => {}
        }
    }

    /// Grain `n` begins.
    fn birth(&mut self, n: i64) {
        let Some(slot) = self.grains.iter().position(|g| !g.alive()) else {
            return;
        };
        let (b, now, seed) = (&self.board, self.now, self.seed());
        let ask = |what: u64| chance(seed, n, what);
        let long = now.size.round().max(16.0) as i32;
        let wide = b.get(p::SPREAD) * (2.0 * ask(ask::PITCH) - 1.0);
        let by = wide + 12.0 * b.get(p::TO_PITCH) * now.lfo;
        let pitch = b.get(p::PITCH) + on_scale(by, b.get(p::SCALE));
        let speed = f64::from((pitch / 12.0).clamp(-4.0, 3.0)).exp2();
        let level = Tape::level_for(speed);
        let span = speed * f64::from(long);

        // Not so close to the present that it would run into it.
        let near = TICK + 4 + LATE[level];
        let runs = match self.frozen {
            Some(_) => span,
            None => (span - f64::from(long)).max(0.0),
        };
        let lag = f64::from((now.lag + now.spray * ask(ask::WHERE)) * self.rate);
        let lag = lag.max(near as f64 + runs);
        let head = self.frozen.unwrap_or(self.tape.end());
        let reversed = ask(ask::BACK) < b.get(p::REVERSE);
        let (back, speed) = match reversed {
            // The same stretch from its other end.
            true => ((lag - span).max(near as f64), -speed),
            false => (lag, speed),
        };
        let every = 1i64 << level;
        let first = head as f64 - back;
        let from = (first / every as f64).floor();

        let overlap = now.density as f32 * long as f32;
        let [mean, power] = self.means;
        let together = overlap * mean;
        let loud = together + ((overlap * power).sqrt() - together) * now.apart;
        let gain = (1.0 - b.get(p::LEVELS) * ask(ask::LEVEL)) / loud.max(1.0);
        let side = b.get(p::WIDTH) * (2.0 * ask(ask::SIDE) - 1.0);
        let gains = match side == 0.0 {
            true => [gain; 2],
            false => {
                let turn = (side + 1.0) * std::f32::consts::FRAC_PI_4;
                [turn.cos(), turn.sin()].map(|g| g * std::f32::consts::SQRT_2 * gain)
            }
        };
        self.grains[slot] = Grain {
            level,
            from: from as i64,
            off: first / every as f64 - from,
            speed: speed / every as f64,
            age: 0,
            long,
            gains,
            window: self.window,
            peak: 0.0,
        };
    }

    /// The next samples, no more than a [`TICK`] of them, in which no grain
    /// begins but at the first.
    fn sound(&mut self, l: &mut [f32], r: &mut [f32]) {
        let n = l.len();
        let mut room = [[0.0f32; 2]; MOST];
        let wet = &mut room[..n];
        let (grains, tape, smear) = (&mut *self.grains, &self.tape, &mut self.smear);
        on_path!(
            self.path,
            cloud(grains: &mut [Grain], tape: &Tape, smear: &mut Smear, wet: &mut [[f32; 2]])
        );

        let mut room = [[0.0f32; 2]; MOST];
        let into = &mut room[..n];
        let still = self.feedback.still() && self.feedback.now() == 0.0;
        for (k, x) in into.iter_mut().enumerate() {
            *x = [l[k], r[k]];
            if still {
                continue;
            }
            let back = self.feedback.next();
            let held = self.hold.step(wet[k]);
            let mut y = wet[k].map(|w| w * back);
            for cut in &mut self.cuts {
                y = cut.step(y);
            }
            let y = y.map(|y| bent(y * held));
            *x = [x[0] + y[0], x[1] + y[1]];
        }
        let mut loud = loudest(into);
        if self.frozen.is_none() || self.runs > 0 {
            let heard = |x: &[f32; 2]| x[0].abs().max(x[1].abs()) >= SILENCE;
            let all = into.iter().fold(true, |all, x| all & heard(x));
            if all {
                self.blank = 0;
            }
            for x in into.iter_mut().filter(|_| !all) {
                // What is not to be heard is not to come round for ever either.
                if x[0].abs().max(x[1].abs()) < SILENCE {
                    *x = [0.0; 2];
                    self.blank += 1;
                } else {
                    self.blank = 0;
                }
            }
            if self.seam < SEAM {
                for x in into.iter_mut() {
                    let there = ease((self.seam as f32 / SEAM as f32).min(1.0));
                    *x = x.map(|x| x * there);
                    self.seam += 1;
                }
            }
            self.tape.write(into);
            self.runs = (self.runs - n as i64).max(0);
        } else {
            loud = 0.0;
        }

        let still = self.mix.still() && self.output.still();
        let level = (self.mix.now(), self.output.now());
        for ((l, r), w) in l.iter_mut().zip(r.iter_mut()).zip(wet.iter()) {
            let (mix, output) = match still {
                true => level,
                false => (self.mix.next(), self.output.next()),
            };
            *l = (*l + (w[0] - *l) * mix) * output;
            *r = (*r + (w[1] - *r) * mix) * output;
        }
        let came_out = top(l).max(top(r));
        self.peaks = [self.peaks[0].max(loud), self.peaks[1].max(came_out)];
        match loud.max(came_out) > SILENCE {
            true => self.quiet = 0,
            false => self.quiet += n as i64,
        }
        let over = self.blank > self.tape.len() && self.quiet as f32 > self.rate;
        if over && self.frozen.is_none() {
            self.sleep();
        }
    }

    /// There is nothing on the tape, and nothing to do until there is.
    fn sleep(&mut self) {
        self.asleep = true;
        self.grains.fill(Grain::over());
        self.smear.clear();
        self.hold.loud = 0.0;
        self.due = 0;
    }

    /// The first sound after there was none is on this very sample.
    fn wake(&mut self) {
        let went = self.time - self.ticked;
        self.lfo.go(went as f64 / f64::from(self.rate));
        self.ticked = self.time;
        self.asleep = false;
        self.blank = 0;
        self.recount();
        // The thinned copies are of every second and every fourth sample of the
        // song, and which those are does not depend on when this woke.
        while (self.tape.end() - self.beats.sample_at(self.time)).rem_euclid(4) != 0 {
            self.tape.write(&[[0.0; 2]]);
        }
        self.began = self.tape.end();
        self.tick(self.span());
    }

    /// Samples until the next look.
    fn span(&self) -> i64 {
        TICK - self.beats.sample_at(self.time).rem_euclid(TICK)
    }

    /// `n` samples go by without a sound.
    fn doze(&mut self, n: usize) {
        self.mix.skip(n as u32);
        self.output.skip(n as u32);
        self.feedback.skip(n as u32);
        self.time += n as i64;
        self.since += n as i64;
        self.quiet += n as i64;
    }

    /// The host says where the song is.
    fn hear(&mut self, position: &SongPosition) {
        let moved = self.beats.hear(self.time, position);
        if moved == Moved::Jumped {
            // What there was up to now, before it is counted from elsewhere.
            self.ticked = self.time;
            self.lfo.jump(position.sample as f64 / f64::from(self.rate));
            self.recount();
        }
        if moved != Moved::On && !self.asleep {
            self.tick(self.span());
        }
    }

    /// Tell an editor how things are, some 125 times a second. What stands
    /// still is told again as it was.
    fn tell(&mut self) {
        let every = (self.rate / 125.0) as i64 / TICK * TICK;
        if self.since < every.max(TICK) {
            return;
        }
        self.since = 0;
        let peaks = std::mem::take(&mut self.peaks);
        if !self.watch.on() {
            return;
        }
        if self.quiet as f32 <= self.rate || self.row[told::SIZE] == 0.0 {
            self.describe();
        }
        self.row[told::IN] = peaks[0];
        self.row[told::OUT] = peaks[1];
        self.watch.tell(&self.row);
    }

    fn describe(&mut self) {
        let now = if self.asleep { self.look() } else { self.now };
        self.row = [0.0; told::WIDTH];
        self.row[told::LAG] = now.lag;
        self.row[told::SPRAY] = now.spray;
        self.row[told::FROZEN] = self.frozen.is_some() as u8 as f32;
        self.row[told::LFO] = now.lfo;
        self.row[told::SIZE] = now.size / self.rate * 1_000.0;
        let head = self.frozen.unwrap_or(self.tape.end()) as f64;
        let mut n = 0;
        for g in self.grains.iter_mut().filter(|g| g.alive()) {
            let peak = std::mem::take(&mut g.peak);
            if peak < 1e-4 {
                continue;
            }
            self.row[told::COUNT] += 1.0;
            if n == told::SHOWN {
                continue;
            }
            let every = (1i64 << g.level) as f64;
            let [l, r] = g.gains;
            let seen = Seen {
                lag: ((head - g.place() * every) / f64::from(self.rate)) as f32,
                along: g.along(),
                pitch: 12.0 * ((g.speed.abs() * every) as f32).log2(),
                reversed: g.speed < 0.0,
                side: (r - l) / (r + l).max(1e-9),
                // As it is heard: by its square root.
                level: peak.sqrt().max(0.01),
            };
            let at = told::GRAINS + 2 * n;
            self.row[at..at + 2].copy_from_slice(&seen.pack());
            n += 1;
        }
    }
}

/// The questions chance is asked about one grain.
mod ask {
    pub const WHEN: u64 = 0;
    pub const WHERE: u64 = 1;
    pub const PITCH: u64 = 2;
    pub const BACK: u64 = 3;
    pub const SIDE: u64 = 4;
    pub const LEVEL: u64 = 5;
}

impl Default for Granular {
    fn default() -> Self {
        Self::new()
    }
}

impl Plugin for Granular {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }

    fn name(&self) -> &str {
        "Granular"
    }

    fn prepare(&mut self, rate: f32, _block: usize) {
        self.rate = rate.max(8_000.0);
        self.beats = Beats::new(f64::from(self.rate));
        self.tape.prepare(self.rate);
        self.hold.prepare(rate);
        self.smear.prepare(self.rate);
        self.cuts.iter_mut().for_each(|c| c.prepare(self.rate));
        self.pace.prepare(self.rate);
        (self.time, self.ticked, self.looked, self.since) = (0, 0, 0, 0);
        (self.quiet, self.blank) = (0, 0);
        (self.frozen, self.runs, self.seam) = (None, 0, SEAM);
        self.song = [None; MARKS];
        self.row = [0.0; told::WIDTH];
        self.aim();
        self.sleep();
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], _notes: &[NoteEvent]) {
        let n = l.len().min(r.len());
        let song = std::mem::replace(&mut self.song, [None; MARKS]);
        let mut song = song.iter().flatten().peekable();
        let mut done = 0;
        while done < n {
            while let Some(position) = song.next_if(|s| s.frame as usize <= done) {
                self.hear(position);
            }
            let until = song.peek().map_or(n, |s| (s.frame as usize).min(n));
            if self.asleep {
                let silent = |k: &usize| l[*k] == 0.0 && r[*k] == 0.0;
                let quiet = (done..until).take_while(silent).count();
                if quiet > 0 {
                    self.doze(quiet);
                    self.tell();
                    done += quiet;
                    continue;
                }
                self.wake();
            } else if self.beats.sample_at(self.time).rem_euclid(TICK) == 0
                && self.ticked != self.time
            {
                self.tick(TICK);
            }
            let into = self.time - self.looked;
            let mut long = (until - done).min(self.span() as usize);
            if self.frozen.is_some() && self.runs > 0 {
                long = long.min(self.runs as usize);
            }
            for k in 0..self.due {
                let (at, grain) = self.births[k];
                if at == into {
                    self.birth(grain);
                } else if at > into {
                    long = long.min((at - into) as usize);
                    break;
                }
            }
            self.sound(&mut l[done..done + long], &mut r[done..done + long]);
            self.time += long as i64;
            self.since += long as i64;
            self.tell();
            done += long;
        }
        self.pace.begun();
    }

    fn params(&self) -> Vec<ParamInfo> {
        self.board.tell(params::infos())
    }

    fn set_param(&mut self, id: u32, value: f32) {
        self.put(id, value);
    }

    fn turn(&mut self, id: u32, value: f32) {
        self.put(id, value);
    }

    fn follows_song(&self) -> bool {
        true
    }

    fn set_song(&mut self, song: &[SongPosition]) {
        self.song = [None; MARKS];
        for (own, told) in self.song.iter_mut().zip(song) {
            *own = Some(*told);
        }
    }

    fn watch(&self) -> Option<Arc<Watch>> {
        Some(self.watch.clone())
    }
}

pub fn make() -> Box<dyn Plugin> {
    Box::new(Granular::new())
}

/// What it comes with.
pub fn presets() -> &'static [Preset] {
    presets::all()
}

const _: () = assert!(FURTHEST + SPRAYED + 3.0 * LONGEST / 1_000.0 < super::glitch::past::KEPT);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_grain_is_told_in_two_numbers() {
        let seen = Seen {
            lag: 3.21,
            along: 0.4,
            pitch: -12.0,
            reversed: true,
            side: 0.3,
            level: 0.8,
        };
        let back = Seen::unpack(&seen.pack()).unwrap();
        assert!((back.lag - 3.21).abs() < 0.005 && (back.along - 0.4).abs() < 0.001);
        assert!((back.pitch + 12.0).abs() < 0.6 && back.reversed);
        assert!((back.side - 0.3).abs() < 0.01 && (back.level - 0.8).abs() < 0.01);
        assert_eq!(Seen::unpack(&[0.0, 0.0]), None);
    }
}
