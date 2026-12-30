//! **The convolution reverb**: a place, or a loudspeaker, as what it makes of a
//! single click, and every sound put through it as if it were made of clicks.
//!
//! * [`engine`] is the convolution: at once, whatever the length, and with the
//!   work spread evenly.
//! * [`spaces`] and [`speakers`] are the responses it comes with. They are
//!   modelled: none of them was recorded.
//! * [`shape`] is what can be done to one, and [`keeper`] the thread that does
//!   it.
//! * Here is what goes on around it, sample by sample: the wait before it, what
//!   is cut from it, how wide it is, and how it gives way to the sound that made
//!   it.
//!
//! What it plays is a parameter ([`param::SPACE`]), and a file of one's own is
//! the first of the recordings the project lists for it. One of two channels is
//! what each side sends to itself. One of four is left to left, left to right,
//! right to left and right to right, and so are the modelled rooms.

mod alike;
pub mod engine;
pub mod fourier;
pub mod keeper;
mod makers;
pub mod params;
mod presets;
pub mod shape;
pub mod spaces;
pub mod speakers;
mod sums;

use std::f32::consts::TAU;
use std::sync::atomic::Ordering::SeqCst;
use std::sync::Arc;

use applause_plugin::{
    NoteEvent, ParamInfo, Plugin, PluginKind, SongPosition, TakesState, Watch, MAX_BLOCK,
};

use super::common::*;
use engine::Convolver;
use params::{param as p, Values, PRE, SHAPES};
use spaces::LONGEST;

pub use keeper::{Desk, Shown};
pub use params::param;
pub use presets::presets;

pub fn make() -> Box<dyn Plugin> {
    Box::new(Convolution::new())
}

/// What is in a reading: how loud the sound is, and how loud what comes of it
/// on either side, at their loudest since the last; how far that is ducked, in
/// dB; and how many seconds it waits before it begins.
pub const WIDTH: usize = 5;

/// How far the late part is moved about at most, in seconds: under a tenth of a
/// semitone at the rates below.
const SWAY: f32 = 0.0011;
/// How often a second each side goes back and forth, in three ways at once.
const RATES: [[f32; 3]; 2] = [[0.31, 0.83, 1.27], [0.37, 0.71, 1.39]];

/// Where in their turns they begin.
const TURNS: [[f32; 3]; 2] = [[0.0, 0.31, 0.67], [0.5, 0.12, 0.84]];

/// What went in, and where in it the convolution reads.
#[derive(Default)]
struct Past {
    sides: [Vec<f32>; 2],
    write: usize,
}

impl Past {
    fn new(longest: usize) -> Self {
        let n = (longest + MAX_BLOCK).next_power_of_two();
        Self {
            sides: [vec![0.0; n], vec![0.0; n]],
            write: 0,
        }
    }

    #[inline]
    fn put(&mut self, x: [f32; 2]) {
        let mask = self.sides[0].len() - 1;
        for (side, x) in self.sides.iter_mut().zip(x) {
            side[self.write & mask] = x;
        }
        self.write = (self.write + 1) & mask;
    }

    /// What was put `by` ago; 0 is the last.
    #[inline]
    fn at(&self, by: usize) -> [f32; 2] {
        let k = self.write.wrapping_sub(1 + by) & (self.sides[0].len() - 1);
        [self.sides[0][k], self.sides[1][k]]
    }
}

pub struct Convolution {
    sr: f32,
    set: Values,
    desk: Arc<Desk>,
    convolver: Convolver,
    /// Another response is wanted than was asked for last.
    stale: bool,
    pace: Pace,
    tempo: f64,

    past: Past,
    pre: usize,
    pre_was: usize,
    pre_fade: Glide,
    /// How much of each side goes in on that side alone.
    apart: Glide,

    sway: Glide,
    late: Past,
    turns: [[f32; 3]; 2],
    cuts: [Cut; 2],
    width: Glide,
    duck_db: Glide,
    duck: Glide,
    env: f32,
    wait: u32,
    mix: Glide,
    output: Glide,

    /// The block on its way through: what goes in, and the early and late of
    /// what comes out.
    into: [Vec<f32>; 2],
    wet: [Vec<f32>; 2],
    tail: [Vec<f32>; 2],
    /// Samples in a row with nothing going in.
    quiet: usize,

    watch: Arc<Watch>,
    loudest: [f32; 3],
    since: usize,
}

impl Convolution {
    pub fn new() -> Self {
        let set = Values::default();
        let mut new = Self {
            sr: 48_000.0,
            set,
            desk: Desk::new(),
            convolver: Convolver::new(0),
            stale: true,
            pace: Pace::default(),
            tempo: 120.0,
            past: Past::new(1),
            pre: 0,
            pre_was: 0,
            pre_fade: Glide::at(1.0),
            apart: Glide::at(1.0),
            sway: Glide::at(0.0),
            late: Past::new(1),
            turns: TURNS,
            cuts: [Cut::new(true, 20.0), Cut::new(false, 20_000.0)],
            width: Glide::at(1.0),
            duck_db: Glide::at(0.0),
            duck: Glide::at(1.0),
            env: 0.0,
            wait: 0,
            mix: Glide::at(0.0),
            output: Glide::at(1.0),
            into: Default::default(),
            wet: Default::default(),
            tail: Default::default(),
            quiet: usize::MAX,
            watch: Watch::new(WIDTH),
            loudest: [0.0; 3],
            since: 0,
        };
        new.aim();
        new
    }

    /// Send everything to where it is set.
    fn aim(&mut self) {
        let over = self.pace.over();
        let get = |id: u32| self.set.get(id);
        self.apart.go(1.0 - get(p::FEED), over);
        self.sway.go(get(p::SWAY), over);
        self.width.go(get(p::WIDTH), over);
        self.duck_db.go(get(p::DUCK), over);
        self.mix.go(get(p::MIX), over);
        self.output.go(db2lin(get(p::OUTPUT)), over);
        self.cuts[0].go(get(p::LOW_CUT), over);
        self.cuts[1].go(get(p::HIGH_CUT), over);
    }

    /// Begin where it is set to, which the tempo may have a say in.
    fn reach(&mut self) {
        let seconds = params::wait(|id| self.set.get(id), self.tempo).min(PRE);
        let pre = (seconds * self.sr) as usize;
        if pre != self.pre && self.pre_fade.still() {
            (self.pre_was, self.pre) = (self.pre, pre);
            self.pre_fade = Glide::at(0.0);
            self.pre_fade.go(1.0, self.pace.over());
        }
    }

    /// Ask for another response, and take it when it is there.
    fn respond(&mut self) {
        // One at a time: what is asked for on the way to one is asked for when
        // it has been arrived at.
        if self.stale && !self.convolver.is_moving() {
            self.stale = false;
            self.desk.ask(|id| self.set.get(id));
        }
        self.convolver.receive(&self.desk.inbox);
        if !self.convolver.is_moving() {
            self.desk.settled.store(true, SeqCst);
        }
    }

    /// Whether nothing is left of what went in.
    fn is_silent(&self) -> bool {
        let filters = (0.5 * self.sr) as usize;
        self.quiet > (PRE * self.sr) as usize + filters && self.convolver.is_resting()
    }

    /// What goes into the convolution: late, and perhaps in the middle.
    fn go_in(&mut self, l: &[f32], r: &[f32]) {
        let [a, b] = &mut self.into;
        for (i, (l, r)) in l.iter().zip(r).enumerate() {
            let apart = self.apart.next();
            let mut x = [*l, *r];
            if apart < 1.0 {
                let middle = 0.5 * (l + r);
                x = x.map(|x| middle + (x - middle) * apart);
            }
            self.past.put(x);
            x = self.past.at(self.pre);
            if !self.pre_fade.still() {
                let was = self.past.at(self.pre_was);
                let f = ease(self.pre_fade.next());
                x = [0, 1].map(|s| was[s] + (x[s] - was[s]) * f);
            }
            (a[i], b[i]) = (x[0], x[1]);
        }
    }

    /// The late part, moved about a little: what stands still in it rings.
    #[inline]
    fn swayed(&mut self, tail: [f32; 2], sway: f32) -> [f32; 2] {
        self.late.put(tail);
        if sway <= 0.0 {
            return tail;
        }
        let far = SWAY * self.sr * sway.max(0.05) / 3.0;
        let mut out = tail;
        // It comes in over the first twentieth of the knob.
        let there = (sway * 20.0).min(1.0);
        for s in 0..2 {
            let mut by = 2.0;
            for (turn, rate) in self.turns[s].iter_mut().zip(RATES[s]) {
                *turn = (*turn + rate / self.sr).fract();
                by += far * (1.0 + (*turn * TAU).sin());
            }
            let side = &self.late.sides[s];
            let moved = read_cubic(side, self.late.write, by.min(side.len() as f32 - 4.0));
            out[s] += (moved - tail[s]) * there;
        }
        out
    }

    /// Out of the way of what is playing: the delay's way of doing it.
    #[inline]
    fn ducked(&mut self, dry: [f32; 2], [rise, fall]: [f32; 2]) -> f32 {
        /// How many samples a reading of the level is good for.
        const EVERY: u32 = 16;
        let level = dry[0].abs().max(dry[1].abs());
        let pole = if level > self.env { rise } else { fall };
        self.env = fd(self.env + (level - self.env) * pole);
        if self.wait == 0 {
            let duck = self.duck_db.skip(EVERY);
            let loud = (20.0 * self.env.max(1e-6).log10() + 48.0) / 30.0;
            let to = db2lin(-duck * ease(loud.clamp(0.0, 1.0)));
            self.duck.go(if duck > 0.0 { to } else { 1.0 }, EVERY);
            self.wait = EVERY;
        }
        self.wait -= 1;
        self.duck.next()
    }

    fn come_out(&mut self, l: &mut [f32], r: &mut [f32]) {
        let poles = [0.004, 0.12].map(|s: f32| 1.0 - (-1.0 / (s * self.sr)).exp());
        let looking = self.watch.on();
        for i in 0..l.len() {
            let dry = [l[i], r[i]];
            let sway = self.sway.next();
            let tail = self.swayed([self.tail[0][i], self.tail[1][i]], sway);
            let mut wet = [self.wet[0][i] + tail[0], self.wet[1][i] + tail[1]];
            for cut in &mut self.cuts {
                wet = cut.step(wet);
            }
            let duck = self.ducked(dry, poles);
            let width = self.width.next();
            if width != 1.0 {
                wet = spread(wet, width);
            }
            wet = wet.map(|x| x * duck);
            let (mix, output) = (self.mix.next(), self.output.next());
            let out = [0, 1].map(|s| (dry[s] * (1.0 - mix) + wet[s] * mix) * output);
            (l[i], r[i]) = (out[0], out[1]);
            if looking {
                let [a, b, c] = &mut self.loudest;
                *a = a.max(dry[0].abs()).max(dry[1].abs());
                *b = b.max(wet[0].abs());
                *c = c.max(wet[1].abs());
            }
        }
    }

    /// Say how loud it is, some ninety times a second.
    fn report(&mut self, n: usize) {
        self.since += n;
        if self.since as f32 >= self.sr / 90.0 {
            let [dry, l, r] = self.loudest;
            let down = 20.0 * self.duck.now().max(1e-6).log10();
            let pre = self.pre as f32 / self.sr;
            self.watch.tell(&[dry, l, r, down, pre]);
            (self.loudest, self.since) = ([0.0; 3], 0);
        }
    }

    /// What `m` samples of what is on its way in come to.
    fn convolve(&mut self, m: usize) {
        let [x, y] = &self.into;
        let ([a, b], [c, d]) = (&mut self.wet, &mut self.tail);
        let early = [&mut a[..m], &mut b[..m]];
        let late = [&mut c[..m], &mut d[..m]];
        self.convolver.run([&x[..m], &y[..m]], early, late);
    }

    /// Nothing is left, and nothing goes in: only the knobs still move. What it
    /// wakes with does not depend on when it went to sleep.
    fn rest(&mut self, n: usize) {
        for glide in [&mut self.apart, &mut self.sway, &mut self.width]
            .into_iter()
            .chain([&mut self.mix, &mut self.output, &mut self.pre_fade])
        {
            glide.skip(n as u32);
        }
        self.cuts.iter_mut().for_each(|c| c.prepare(self.sr));
        self.duck_db.arrive();
        (self.env, self.wait, self.duck) = (0.0, 0, Glide::at(1.0));
        self.turns = TURNS;
        // It keeps the time, and goes over to another response at once.
        self.into.iter_mut().for_each(|x| x[..n].fill(0.0));
        self.convolve(n);
    }
}

impl Default for Convolution {
    fn default() -> Self {
        Self::new()
    }
}

impl Plugin for Convolution {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }

    fn name(&self) -> &str {
        "Convolution Reverb"
    }

    fn prepare(&mut self, sr: f32, _block: usize) {
        self.sr = sr.max(1.0);
        self.convolver = Convolver::new((2.0 * LONGEST * self.sr) as usize);
        self.past = Past::new((PRE * self.sr) as usize);
        self.late = Past::new((2.0 * SWAY * self.sr) as usize + 8);
        for part in [&mut self.into, &mut self.wet, &mut self.tail] {
            part.iter_mut().for_each(|p| *p = vec![0.0; MAX_BLOCK]);
        }
        self.pace.prepare(self.sr);
        self.cuts.iter_mut().for_each(|c| c.prepare(self.sr));
        (self.env, self.wait, self.quiet) = (0.0, 0, usize::MAX);
        self.turns = TURNS;
        self.duck = Glide::at(1.0);
        self.aim();
        self.pre_fade.arrive();
        self.reach();
        self.stale = false;
        self.desk.ask(|id| self.set.get(id));
        self.desk.begin(self.sr);
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], _notes: &[NoteEvent]) {
        let n = l.len().min(r.len());
        self.reach();
        self.respond();
        for (l, r) in l[..n]
            .chunks_mut(MAX_BLOCK)
            .zip(r[..n].chunks_mut(MAX_BLOCK))
        {
            let heard = |i: &usize| l[*i] != 0.0 || r[*i] != 0.0;
            // It wakes in the very sample something comes in.
            let slept = match self.is_silent() {
                true => (0..l.len()).find(heard).unwrap_or(l.len()),
                false => 0,
            };
            let last = (0..l.len()).rev().find(heard);
            self.quiet = last.map_or(self.quiet.saturating_add(l.len()), |k| l.len() - 1 - k);
            let (sleep, l) = l.split_at_mut(slept);
            let (sleep_too, r) = r.split_at_mut(slept);
            if slept > 0 {
                self.rest(slept);
                sleep.fill(0.0);
                sleep_too.fill(0.0);
            }
            if !l.is_empty() {
                self.go_in(l, r);
                self.convolve(l.len());
                self.come_out(l, r);
            }
        }
        self.pace.begun();
        if self.watch.on() {
            self.report(n);
        }
    }

    fn params(&self) -> Vec<ParamInfo> {
        self.set.infos()
    }

    fn set_param(&mut self, id: u32, value: f32) {
        self.turn(id, value);
    }

    fn turn(&mut self, id: u32, value: f32) {
        if !self.set.set(id, value) {
            return;
        }
        match SHAPES.contains(&id) {
            // Before the first block nobody is playing it: ask now, so that
            // whoever is about to render knows there is something to wait for.
            true if self.pace.over() == 0 => self.desk.ask(|id| self.set.get(id)),
            true => self.stale = true,
            false => self.aim(),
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

    fn takes_state(&self) -> Option<Arc<dyn TakesState>> {
        Some(self.desk.clone())
    }
}
