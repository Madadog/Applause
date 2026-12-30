//! **One channel sounding**: two oscillators and a noise, and the player that
//! moves them.
//!
//! The player is a tracker's. Time is cut into ticks, fifty or sixty to the
//! second unless it is told otherwise, and at each one the sequences move on,
//! an arpeggio takes its next note, and whatever else is set to happen then
//! happens. Between ticks there is a finer grid, every [`Frame::grid`] samples
//! from the note's own beginning, for what is asked to move smoothly: the
//! envelope, and the LFOs if *movement* says so.
//!
//! Everything is counted from the sample the note began on, so a render does
//! not depend on how the host cuts up its blocks.

use super::draw::{Bank, Lane, Sequence, LANES};
use super::edge::{Kernel, MOST};
use super::envelope::Envelope;
use super::noise::{Noise, Register, FASTEST};
use super::params::{wave, Follow, Lfo, Osc, Settings};
use super::sid::Joined;
use super::tone::{pair, Gain, Steps, Table, Tone, Wave};
use super::tuning::Counter;

/// The most copies of itself a note can have.
pub const COPIES: usize = 8;
/// An LFO's "pitch" at full depth, in semitones, and its other reaches.
const PITCH_REACH: f32 = 12.0;
const WIDE_REACH: f32 = 48.0;
const CUTOFF_REACH: f32 = 5.0;
const NOISE_REACH: f32 = 48.0;
/// What a mod wheel all the way up adds to the first LFO's depth.
const WHEEL: f32 = 0.3;
/// Middle C, which a fixed arpeggio counts from.
const MIDDLE: f32 = 60.0;

/// The keys that are down, in the order they were pressed.
#[derive(Clone)]
pub struct Held {
    keys: [(u8, f32); 32],
    n: usize,
}

impl Held {
    pub const NONE: Held = Held {
        keys: [(0, 0.0); 32],
        n: 0,
    };

    pub fn keys(&self) -> &[(u8, f32)] {
        &self.keys[..self.n]
    }

    pub fn press(&mut self, pitch: u8, velocity: f32) {
        self.lift(pitch);
        if self.n == self.keys.len() {
            self.keys.copy_within(1.., 0);
            self.n -= 1;
        }
        self.keys[self.n] = (pitch, velocity);
        self.n += 1;
    }

    pub fn lift(&mut self, pitch: u8) {
        if let Some(at) = self.keys().iter().position(|k| k.0 == pitch) {
            self.keys.copy_within(at + 1..self.n, at);
            self.n -= 1;
        }
    }

    pub fn clear(&mut self) {
        self.n = 0;
    }

    /// The one that counts, when only one can.
    pub fn chosen(&self, priority: u8) -> Option<(u8, f32)> {
        let keys = self.keys().iter().copied();
        match priority {
            1 => keys.max_by_key(|k| k.0),
            2 => keys.min_by_key(|k| k.0),
            _ => keys.last(),
        }
    }

    /// The arpeggio's `n`th note.
    fn nth(&self, n: u32, order: u8, octaves: u32) -> Option<f32> {
        let mut keys = [0u8; 32];
        let keys = &mut keys[..self.n];
        for (to, from) in keys.iter_mut().zip(self.keys()) {
            *to = from.0;
        }
        if order != 3 {
            keys.sort_unstable();
        }
        let all = self.n as u32 * octaves;
        if all == 0 {
            return None;
        }
        let at = match order {
            1 => all - 1 - n % all,
            2 => {
                let there = (all * 2).saturating_sub(2).max(1);
                let n = n % there;
                n.min(there - n)
            }
            4 => {
                // Anywhere, but the same anywhere each time it is played.
                let dice = (n.wrapping_mul(0x9e37_79b9) ^ 0x5bd1_e995).rotate_left(13);
                dice.wrapping_mul(0x85eb_ca6b) >> 8
            }
            _ => n,
        } % all;
        let (key, octave) = (at % self.n as u32, at / self.n as u32);
        Some(f32::from(keys[key as usize]) + 12.0 * octave as f32)
    }
}

/// What every channel needs to be told to sound.
pub struct Frame<'a> {
    pub k: &'static Kernel,
    pub joined: &'static Joined,
    pub s: &'a Settings,
    /// Goes up whenever the settings or the drawing change.
    pub edition: u64,
    pub bank: &'a Bank,
    /// The oscillators' own waves, where those are made from settings.
    pub shapes: &'a [Table; 2],
    pub held: &'a Held,
    pub sr: f64,
    /// Samples between the points of the fine grid.
    pub grid: u32,
    /// Semitones.
    pub bend: f32,
    pub wheel: f32,
}

/// Where one sequence has got to.
#[derive(Clone, Copy, Default)]
struct Player {
    at: usize,
    waited: u8,
    begun: bool,
    /// The key came up, and it has yet to move to its release point.
    let_go: bool,
    /// It has come to its last step and will stay there.
    over: bool,
    /// Just moved on to a step.
    fresh: bool,
}

impl Player {
    fn tick(&mut self, s: &Sequence, released: bool) {
        self.fresh = false;
        let n = s.steps.len();
        if n == 0 {
            return;
        }
        if let (true, Some(to)) = (std::mem::take(&mut self.let_go), s.release) {
            if self.at < to as usize || !self.begun {
                (self.at, self.waited, self.begun) = (to as usize, 0, true);
                self.fresh = true;
                return;
            }
        }
        if !self.begun {
            (self.begun, self.fresh) = (true, true);
            return;
        }
        self.waited += 1;
        if self.waited < s.speed {
            return;
        }
        self.waited = 0;
        self.fresh = true;
        let next = self.at + 1;
        let waits = s.release.map(usize::from).filter(|_| !released);
        let repeat = s.repeat.map(usize::from);
        match (waits, repeat) {
            (Some(r), Some(l)) if next == r && l < r => self.at = l,
            (Some(r), _) if next == r => self.fresh = false,
            _ if next < n => self.at = next,
            // Once let go it does not go back to before the release.
            (_, Some(l)) if !released || s.release.is_none_or(|r| l >= r.into()) => self.at = l,
            _ => (self.over, self.fresh) = (true, false),
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Wobble {
    t: f64,
    phase: f64,
    /// -1 to 1, times its depth.
    value: f32,
    /// Its depth, as far as it has faded in.
    deep: f32,
}

impl Wobble {
    fn walk(&mut self, dt: f64, lfo: &Lfo, shape: &[f32], more: f32) {
        self.t += dt;
        let on = self.t - lfo.wait;
        let depth = (lfo.depth + more).min(1.0);
        if on < 0.0 || lfo.moves == 0 || depth == 0.0 {
            (self.value, self.deep) = (0.0, 0.0);
            return;
        }
        // The first step of it starts at the beginning, not `dt` in.
        self.phase += lfo.hz * dt.min(on);
        let n = shape.len();
        let round = match lfo.once {
            true => self.phase.min(1.0 - 1e-9),
            false => self.phase.fract(),
        };
        let at = round * n as f64;
        let k = (at as usize).min(n - 1);
        let y = match lfo.rounded {
            true => {
                let next = if lfo.once {
                    (k + 1).min(n - 1)
                } else {
                    (k + 1) % n
                };
                shape[k] + (shape[next] - shape[k]) * at.fract() as f32
            }
            false => shape[k],
        };
        let fade = match lfo.fade {
            f if f > 0.0 => (on / f).min(1.0) as f32,
            _ => 1.0,
        };
        self.deep = depth * fade;
        self.value = y * self.deep;
    }

    /// Its pull on a pitch, which a little depth should move very little.
    fn bend(&self, reach: f32) -> f32 {
        self.value * self.deep * reach
    }
}

/// A filter with two poles: a state-variable one, whose three outputs are the
/// SID's three.
#[derive(Clone, Copy, Default)]
struct Filter {
    a: f32,
    b: f32,
}

#[derive(Clone, Copy, Default, PartialEq)]
struct Corner {
    /// `tan(π·cutoff)`, as a gain that moves across the grid.
    g: Gain,
    damping: f32,
}

impl Filter {
    fn run(&mut self, y: &mut [f32], kind: u8, c: &Corner) {
        let k = c.damping;
        for (i, y) in y.iter_mut().enumerate() {
            let g = c.g.at(i as f32);
            let h = 1.0 / (1.0 + g * (g + k));
            let high = (*y - (g + k) * self.a - self.b) * h;
            let band = g * high + self.a;
            let low = g * band + self.b;
            self.a = g * high + band;
            self.b = g * band + low;
            *y = match kind {
                1 => low,
                2 => band * k,
                3 => high,
                _ => low + high,
            };
        }
        if self.a.abs() + self.b.abs() < 1e-15 {
            *self = Filter::default();
        }
    }
}

/// One copy of the two oscillators. A note has more than one when it plays in
/// unison with itself.
struct Strand {
    tones: [Tone; 2],
    inc: [u32; 2],
}

impl Strand {
    const SILENT: Strand = Strand {
        tones: [Tone::SILENT; 2],
        inc: [1; 2],
    };
}

/// What one oscillator is playing at the moment, apart from its pitch.
#[derive(Clone, Copy, Default, PartialEq)]
struct Playing {
    wave: u8,
    width: u32,
    grow: i32,
    drawn: usize,
    on: bool,
}

/// What a note is struck with.
#[derive(Clone, Copy)]
pub struct Strike {
    pub pitch: u8,
    pub velocity: f32,
    /// Less than 1 for an echo.
    pub loud: f32,
    pub echo: bool,
    /// Where its glide begins, if it has one.
    pub from: Option<f32>,
    /// Begin the waves again whatever the settings say: nothing has sounded
    /// since the transport stopped.
    pub fresh: bool,
}

pub struct Voice {
    /// Which channel it is, which is where it sits between the speakers.
    channel: usize,
    active: bool,
    pub pitch: u8,
    pub released: bool,
    pub echo: bool,
    /// Which of a key's echoes it is, by how loud that echo is: the same echo
    /// of the key's release ends it.
    pub copy: f32,
    pub born: u64,
    /// Up when the key is but the pedal is down.
    pub kept: bool,
    /// The note's own bend and modulation.
    pub bend: f32,
    pub wheel: f32,

    age: u64,
    to_grid: u32,
    tick_at: f64,
    to_tick: u32,
    ticks: u32,
    struck: u32,

    loud: f32,
    fading: f32,
    envelope: Envelope,
    /// What the envelope and a smooth tremolo come to, at either end of this
    /// stretch of the grid.
    ahead: (f32, f32),
    env_wait: f64,
    lanes: [Player; LANES],
    /// What a pitch sequence that adds up has come to.
    run: f32,
    wobbles: [Wobble; 2],
    glide: (f32, f64),
    target: f32,
    sweep: f64,
    sweep_wait: f64,
    muted: bool,
    ending: bool,

    copies: [Strand; COPIES],
    n: usize,
    noise: Noise,
    noise_rate: f64,
    register: Register,
    hissed: (u64, f32, f32, f64, i32),
    playing: [Playing; 2],
    /// The steps of a saw made by adding, for the volume it is at.
    added: [[f32; 7]; 2],
    /// The volume, and each source's share of it.
    gain: Gain,
    /// What was last worked out, so as not to work it out again.
    tuned: (u64, f32, f32, f64, [Playing; 2]),
    filters: [Filter; 2],
    corner: Corner,
    /// How much of each half of the copies goes to each side.
    place: [[Gain; 2]; 2],
    placed: bool,
}

impl Voice {
    pub fn new(channel: usize) -> Voice {
        Voice {
            channel,
            active: false,
            pitch: 0,
            released: true,
            echo: false,
            copy: 1.0,
            born: 0,
            kept: false,
            bend: 0.0,
            wheel: 0.0,
            age: 0,
            to_grid: 0,
            tick_at: 0.0,
            to_tick: 0,
            ticks: 0,
            struck: 0,
            loud: 0.0,
            fading: 1.0,
            envelope: Envelope::DONE,
            ahead: (0.0, 0.0),
            env_wait: 0.0,
            lanes: Default::default(),
            run: 0.0,
            wobbles: Default::default(),
            glide: (0.0, 0.0),
            target: 0.0,
            sweep: 1.0,
            sweep_wait: 0.0,
            muted: false,
            ending: false,
            copies: [Strand::SILENT; COPIES],
            n: 1,
            noise: Noise::silent(),
            noise_rate: 0.0,
            register: Register::default(),
            hissed: (u64::MAX, 0.0, 0.0, 0.0, 0),
            playing: Default::default(),
            added: [[0.0; 7]; 2],
            gain: Gain::default(),
            tuned: (u64::MAX, 0.0, 0.0, 0.0, Default::default()),
            filters: Default::default(),
            corner: Corner::default(),
            place: Default::default(),
            placed: false,
        }
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Which step of each sequence it is on, or -1 for one it is not playing.
    pub fn steps(&self) -> [f32; LANES] {
        self.lanes.map(|p| if p.begun { p.at as f32 } else { -1.0 })
    }

    /// How loud it is, for choosing which to take.
    pub fn loudness(&self) -> f32 {
        self.gain.at(0.0)
    }

    /// Begin a note, on this very sample.
    pub fn strike(&mut self, f: &Frame, with: Strike) {
        let s = f.s;
        self.pitch = with.pitch;
        self.released = false;
        self.kept = false;
        self.ending = false;
        self.echo = with.echo;
        self.copy = with.loud;
        (self.bend, self.wheel) = (0.0, 0.0);
        self.loud = with.loud * (1.0 - s.velocity * (1.0 - with.velocity.clamp(0.0, 1.0)));
        self.target = f32::from(with.pitch);
        self.glide = match with.from.filter(|_| s.glide > 0.0) {
            Some(from) => (from - self.target, 0.0),
            None => (0.0, 0.0),
        };
        if !self.active {
            self.envelope = Envelope::DONE;
            self.filters = Default::default();
            self.placed = false;
        }
        self.n = s.unison.clamp(1, COPIES);
        if s.restart || with.fresh {
            for (i, copy) in self.copies.iter_mut().enumerate() {
                // Copies that began together would begin as one loud one.
                let phase = (i as u32).wrapping_mul(0x9e37_79b9);
                copy.tones.iter_mut().for_each(|t| t.phase = phase);
            }
            self.noise.restart(&s.register);
        }
        self.age = 0;
        self.to_grid = 0;
        self.tick_at = 0.0;
        self.to_tick = 0;
        self.ticks = 0;
        self.struck = 0;
        self.active = true;
        self.begin(f, 1.0);
    }

    /// What it is bent by is where it is, for a note that goes on from it: one
    /// that was bent up to the next has got there.
    pub fn settle(&mut self) {
        self.target += std::mem::take(&mut self.bend);
        self.wheel = 0.0;
    }

    /// Go to another note without beginning again.
    pub fn slide(&mut self, f: &Frame, pitch: u8) {
        let now = self.sliding(f);
        self.pitch = pitch;
        self.target = f32::from(pitch);
        self.glide = match f.s.glide > 0.0 {
            true => (now - self.target, 0.0),
            false => (0.0, 0.0),
        };
    }

    /// The envelope, the sequences and the rest of it, from the top.
    fn begin(&mut self, f: &Frame, fading: f32) {
        self.fading = fading;
        self.envelope.strike(&f.s.times);
        let now = self.envelope.level();
        self.ahead = (now, now);
        self.env_wait = 0.0;
        self.lanes = Default::default();
        self.run = 0.0;
        self.wobbles = Default::default();
        self.sweep = 1.0;
        self.sweep_wait = 0.0;
        self.muted = false;
    }

    pub fn release(&mut self, bank: &Bank) {
        if self.released {
            return;
        }
        self.released = true;
        self.lanes.iter_mut().for_each(|p| p.let_go = true);
        // A volume sequence with a release of its own is the release.
        let volume = &bank.lanes[Lane::Volume as usize];
        if volume.release.is_none() || volume.steps.is_empty() {
            self.envelope.release();
        }
    }

    /// Stop, as fast as it can be done without a click of our own making.
    pub fn silence(&mut self) {
        self.released = true;
        self.ending = true;
    }

    /// The glide's pitch at the moment, in semitones.
    pub fn sliding(&self, f: &Frame) -> f32 {
        let (from, t) = self.glide;
        let left = match f.s.glide {
            g if g > 0.0 => (1.0 - t / f64::from(g)).max(0.0) as f32,
            _ => 0.0,
        };
        self.target + from * left
    }

    /// What a sequence says now, if there is one.
    fn lane(&self, bank: &Bank, lane: Lane) -> Option<f32> {
        let s = &bank.lanes[lane as usize];
        let at = self.lanes[lane as usize].at;
        s.steps.get(at).map(|v| f32::from(*v))
    }

    /// One tick of the player.
    fn tick(&mut self, f: &Frame) {
        let s = f.s;
        if s.cut > 0 && self.ticks == s.cut {
            self.ending = true;
        }
        if s.retrigger > 0 && self.ticks > 0 && self.ticks.is_multiple_of(s.retrigger) {
            self.struck += 1;
            let left = (1.0 - s.retrigger_fade).powi(self.struck as i32);
            let released = self.released;
            self.begin(f, left);
            if released {
                self.envelope.release();
            }
        }
        for (p, lane) in self.lanes.iter_mut().zip(&f.bank.lanes) {
            p.tick(lane, self.released);
        }
        let pitch = &f.bank.lanes[Lane::Pitch as usize];
        if let (true, true, Some(v)) = (
            pitch.other,
            self.lanes[Lane::Pitch as usize].fresh,
            self.lane(f.bank, Lane::Pitch),
        ) {
            self.run += v;
        }
        self.ticks = self.ticks.wrapping_add(1);
    }

    /// Work out what everything is now. `ticked` when a tick falls on this
    /// sample, and so whatever moves by ticks moves.
    fn update(&mut self, f: &Frame, ticked: bool) {
        let s = f.s;
        let on_grid = self.to_grid == 0;
        let grid = f64::from(f.grid) / f.sr;
        let tick = 1.0 / s.tick;
        // Since the last point of the grid, which at the first there was none.
        let dt = if self.age == 0 { 0.0 } else { grid };
        // Since the last time this was done at all.
        let since = i64::from(self.gain.since);

        // The LFOs and the glide, by the grid or by the tick.
        let wheel = (f.wheel + self.wheel).min(1.0) * WHEEL;
        let step = match s.smooth {
            true => on_grid.then_some(grid),
            false => ticked.then_some(tick),
        };
        if let Some(step) = step {
            let first = self.age == 0;
            let step = if first { 0.0 } else { step };
            for (n, (w, lfo)) in self.wobbles.iter_mut().zip(&s.lfo).enumerate() {
                let more = if n == 0 { wheel } else { 0.0 };
                w.walk(step, lfo, &f.bank.shapes[n], more);
            }
            self.glide.1 += step;
        }
        let wobbles = self.wobbles;
        let those = |moves: u8| {
            let both = wobbles.iter().zip(&s.lfo);
            both.filter(move |(_, l)| l.moves == moves).map(|(w, _)| w)
        };
        let push = |moves: u8| those(moves).map(|w| w.value).sum::<f32>();

        // The envelope: at either end of this stretch, or a step at a time.
        let stepped = s.env_step > 0.0;
        if on_grid && stepped {
            self.env_wait += dt;
            while self.env_wait >= s.env_step - 1e-9 {
                self.env_wait -= s.env_step;
                self.envelope.walk(s.env_step, &s.times);
            }
            self.ahead = (self.envelope.level(), self.envelope.level());
        } else if on_grid {
            let now = self.envelope.level();
            self.ahead = (now, self.envelope.walk(grid, &s.times));
        }

        // How loud. A note that will be struck again is not over yet.
        let again = s.retrigger > 0 && !self.released && self.fading > 1e-3;
        let mut loud = self.loud * self.fading;
        if let Some(v) = self.lane(f.bank, Lane::Volume) {
            loud *= v / 64.0;
            let p = self.lanes[Lane::Volume as usize];
            self.ending |= p.over && v == 0.0 && !again;
        }
        for w in those(3) {
            loud *= (1.0 - (w.deep - w.value) * 0.5).max(0.0);
        }
        let through = 1.0 - self.to_grid as f32 / f.grid as f32;
        let through = if on_grid { 0.0 } else { through };
        let (a, b) = self.ahead;
        let level = (a + (b - a) * through) * loud;
        if self.envelope.is_done() && a <= 0.0 && !again {
            self.ending = true;
        }

        // What pitch.
        let mut semis = self.sliding(f) + s.tune + f.bend + self.bend;
        if s.play == super::params::Play::Arpeggio && !self.echo {
            let n = self.ticks.saturating_sub(1) / s.arp_ticks;
            if let Some(key) = f.held.nth(n, s.arp_order, s.arp_octaves) {
                semis += key - self.target;
            }
        }
        if let Some(v) = self.lane(f.bank, Lane::Arpeggio) {
            match f.bank.lanes[Lane::Arpeggio as usize].other {
                true => semis += MIDDLE + v - self.target,
                false => semis += v,
            }
        }
        semis += match f.bank.lanes[Lane::Pitch as usize].other {
            true => self.run / 16.0,
            false => self.lane(f.bank, Lane::Pitch).unwrap_or(0.0) / 16.0,
        };
        if s.drop != 0.0 {
            // Most of the way in the time it says, as a capacitor would.
            let t = self.age as f64 / f.sr;
            let t = if s.smooth {
                t
            } else {
                (t / tick).floor() * tick
            };
            semis += s.drop * (-4.0 * t / f64::from(s.drop_time)).exp() as f32;
        }
        semis += those(1).map(|w| w.bend(PITCH_REACH)).sum::<f32>();
        let only_a = those(6).map(|w| w.bend(WIDE_REACH)).sum::<f32>();

        // The sweep: the register moved by a fraction of itself, over and over.
        if s.sweep != 0 && on_grid && self.age > 0 {
            self.sweep_wait += dt;
            while self.sweep_wait >= s.sweep_step {
                self.sweep_wait -= s.sweep_step;
                let by = f64::from(-s.sweep.abs()).exp2();
                self.sweep *= if s.sweep > 0 { 1.0 - by } else { 1.0 + by };
                self.sweep = self.sweep.clamp(1e-3, 1e3);
            }
        }

        // What waves.
        let swing = push(2);
        let mix = self.lane(f.bank, Lane::Mix).map_or(7, |v| v as u32);
        let chosen = self.lane(f.bank, Lane::Wave);
        let mut playing = self.playing;
        for (n, (to, osc)) in playing.iter_mut().zip(&s.osc).enumerate() {
            let chosen = chosen.filter(|_| n == 0);
            let mut duty = chosen.map_or(osc.duty, |v| (v + 1.0) / 16.0);
            duty += swing * 0.5;
            let drawn = chosen.map_or(osc.drawn, |v| v as usize);
            let more = match osc.wave == wave::DRAWN && swing != 0.0 {
                true => (swing * f.bank.waves.len() as f32 * 0.5).round() as i32,
                false => 0,
            };
            let last = f.bank.waves.len() as i32 - 1;
            *to = Playing {
                wave: osc.wave,
                width: width(duty, osc),
                grow: 0,
                drawn: (drawn as i32 + more).clamp(0, last) as usize,
                on: mix >> n & 1 == 1 && osc.wave != wave::OFF,
            };
        }
        // A duty moved by a smooth LFO is drawn as moving, not as steps.
        if s.smooth && on_grid && self.age > 0 {
            for ((new, old), osc) in playing.iter_mut().zip(&self.playing).zip(&s.osc) {
                let was = i64::from(old.width) + i64::from(old.grow) * since;
                let by = i64::from(new.width) - was;
                if osc.duty_steps == 0.0 && by.abs() < 1 << 28 && old.wave == new.wave {
                    new.grow = (by / i64::from(f.grid)) as i32;
                    new.width = was.clamp(0, i64::from(u32::MAX)) as u32;
                }
            }
        } else if !on_grid {
            for (new, old) in playing.iter_mut().zip(&self.playing) {
                // Half way along a stretch that is moving: leave it to it.
                if old.grow != 0 && old.wave == new.wave {
                    let w = i64::from(old.width) + i64::from(old.grow) * since;
                    (new.width, new.grow) = (w.clamp(0, i64::from(u32::MAX)) as u32, old.grow);
                }
            }
        }
        self.playing = playing;

        self.tune(f, semis, only_a);

        // The volume register, and what of it each source gets.
        let smooth = s.levels < 1.5 && !stepped;
        let now = self.register(s, level);
        let copies = 1.0 / (self.n as f32).sqrt();
        self.gain = Gain {
            base: now * copies,
            grow: match smooth && !self.ending {
                true => (b * loud - a * loud) / f.grid as f32 * copies,
                false => 0.0,
            },
            since: 0,
            lift: s.lift,
        };
        if self.ending || self.muted {
            self.gain = Gain {
                lift: s.lift,
                ..Gain::default()
            };
        }
        for n in 0..2 {
            if self.playing[n].wave == wave::ADDED {
                self.added[n] = added(level, self.playing[n].width, s.lift);
            }
        }

        // The filter.
        if s.filter != 0 && on_grid {
            let key = (semis - MIDDLE) / 12.0 * s.filter_key;
            let lane = self.lane(f.bank, Lane::Filter).unwrap_or(0.0) / 8.0;
            let octaves = a * s.filter_env + key + lane + push(4) * CUTOFF_REACH;
            let hz = f64::from(s.cutoff * octaves.exp2());
            let turn = (hz / f.sr).clamp(1e-4, 0.45) * std::f64::consts::PI;
            let g = turn.tan() as f32;
            let was = match self.corner.g.base == 0.0 || self.age == 0 {
                true => g,
                false => self.corner.g.at(0.0),
            };
            self.corner = Corner {
                g: Gain {
                    base: was,
                    grow: (g - was) / f.grid as f32,
                    since: 0,
                    lift: 0.0,
                },
                // From no resonance at all to a Q of about 12.
                damping: 2.0 * (-3.9 * s.resonance.min(1.0)).exp(),
            };
        }
        if on_grid {
            self.put(f);
        }
    }

    /// The volume as the chip's register would have it.
    fn register(&self, s: &Settings, level: f32) -> f32 {
        if s.levels < 1.5 {
            return level;
        }
        let top = s.levels - 1.0;
        let n = (level.clamp(0.0, 1.0) * top).round();
        match s.level_step {
            db if db > 0.0 && n > 0.0 => crate::db2lin(-db * (top - n)),
            _ => n / top,
        }
    }

    /// What each oscillator counts by, from the note it is to play.
    fn tune(&mut self, f: &Frame, semis: f32, only_a: f32) {
        let s = f.s;
        let key = (f.edition, semis, only_a, self.sweep, self.playing);
        self.hiss(f, semis);
        if key == self.tuned {
            return;
        }
        self.tuned = key;
        let cycle = 4_294_967_296.0 / f.sr;
        self.muted = false;
        for (n, osc) in s.osc.iter().enumerate() {
            let clocks = match osc.wave {
                // A wave of so many steps takes so many clocks.
                wave::DRAWN => {
                    let steps = f.bank.wave(self.playing[n].drawn, false).steps();
                    osc.clocks * steps as f64 / 32.0
                }
                _ => osc.clocks,
            };
            let base = semis + osc.tune + if n == 0 { only_a } else { 0.0 };
            for (i, copy) in self.copies[..self.n].iter_mut().enumerate() {
                let off = match self.n {
                    1 => 0.0,
                    n => s.detune * (2.0 * i as f32 / (n - 1) as f32 - 1.0),
                };
                let hz = hertz(base + off) / self.sweep;
                if self.sweep > 1.0 && s.chip.is_under(hz, clocks) {
                    self.muted |= osc.wave != wave::OFF;
                }
                let inc = s.chip.pitch(hz, clocks) * cycle;
                // Nothing above half the sample rate can be heard, or drawn.
                copy.inc[n] = inc.round().clamp(1.0, 0.49 * 4_294_967_296.0) as u32;
            }
        }
    }

    /// How often the noise is clocked, a sample, and how it is wired.
    fn hiss(&mut self, f: &Frame, semis: f32) {
        let s = f.s;
        if !s.noise {
            return;
        }
        let along = self.lane(f.bank, Lane::Noise).unwrap_or(0.0) as i32;
        let wobble: f32 = (self.wobbles.iter().zip(&s.lfo))
            .filter(|(_, l)| l.moves == 5)
            .map(|(w, _)| w.value * NOISE_REACH)
            .sum();
        let semis = match s.noise_follow {
            Follow::Itself => 0.0,
            _ => semis,
        };
        let key = (f.edition, semis, wobble, self.sweep, along);
        if key == self.hissed {
            return;
        }
        self.hissed = key;
        let tune = f64::from(s.noise_tune as f32 + wobble) / 12.0;
        let hz = match s.noise_follow {
            Follow::Itself => s.noise_rate,
            Follow::Note => {
                // The register is clocked by the tone's own counter.
                let hz = hertz(semis + s.osc[0].tune) / self.sweep;
                match s.chip.counter {
                    Counter::Adds => s.chip.pitch(hz, s.osc[0].clocks) * 16.0,
                    _ => hz * 16.0,
                }
            }
            Follow::Tune => hertz(semis) * s.noise_cycle / self.sweep,
        } * tune.exp2();
        let rate = (s.noise_rates)
            .rate(hz, along, &s.chip, s.osc[0].clocks)
            .clamp(0.1, FASTEST);
        self.register = s.register;
        if s.noise_free {
            // It moves once for every clock of the chip's; a clock heard is so
            // many of those.
            self.register.stride = (s.chip.clock / rate).round().clamp(1.0, 1e6) as u32;
        }
        self.noise.wire(&self.register);
        self.noise_rate = rate / f.sr;
    }

    /// Where between the speakers.
    fn put(&mut self, f: &Frame) {
        let s = f.s;
        let side = match (s.stereo, self.channel % 4) {
            (1, 0 | 3) => -1.0,
            (1, _) => 1.0,
            (2, _) => [-1.0, 0.0, 1.0][self.channel % 3],
            (3, n) => [-1.0, 1.0][n % 2],
            _ => 0.0,
        };
        let middle = s.pan + side * s.width;
        let apart = if self.n > 1 { s.width } else { 0.0 };
        for (half, gains) in self.place.iter_mut().enumerate() {
            let pan = middle + if half == 0 { -apart } else { apart };
            let to = match s.hard_pan {
                // Two switches, and both of them are on in the middle.
                true => {
                    let on = |yes: bool| {
                        if yes {
                            std::f32::consts::FRAC_1_SQRT_2
                        } else {
                            0.0
                        }
                    };
                    [on(pan < 0.34), on(pan > -0.34)]
                }
                false => {
                    let (l, r) = crate::equal_power_pan(pan);
                    [l, r]
                }
            };
            for (g, to) in gains.iter_mut().zip(to) {
                let was = if self.placed { g.at(0.0) } else { to };
                *g = Gain {
                    base: was,
                    grow: (to - was) / f.grid as f32,
                    since: 0,
                    lift: 0.0,
                };
            }
        }
        self.placed = true;
    }

    /// Add `out.len()` samples of it to `out`.
    pub fn render(&mut self, f: &Frame, out: [&mut [f32]; 2]) {
        let [l, r] = out;
        let mut at = 0;
        while at < l.len() && self.active {
            if self.to_grid == 0 || self.to_tick == 0 {
                let ticked = self.to_tick == 0;
                // The first of both was done when it was struck, but for what a
                // player does on its first tick.
                if ticked {
                    self.tick(f);
                    let every = (f.sr / f.s.tick).max(1.0);
                    self.tick_at += every;
                    let next = (self.tick_at.round() as u64).saturating_sub(self.age);
                    self.to_tick = next.clamp(1, 1 << 30) as u32;
                }
                self.update(f, ticked);
                if self.to_grid == 0 {
                    self.to_grid = f.grid;
                }
            }
            let n = (l.len() - at)
                .min(self.to_grid as usize)
                .min(self.to_tick as usize)
                .min(MOST);
            self.stretch(f, &mut l[at..at + n], &mut r[at..at + n]);
            at += n;
            self.age += n as u64;
            self.to_grid -= n as u32;
            self.to_tick -= n as u32;
        }
    }

    /// Draw one stretch in which nothing changes its mind.
    fn stretch(&mut self, f: &Frame, l: &mut [f32], r: &mut [f32]) {
        let n = l.len();
        let s = f.s;
        let mut halves = [[0.0f32; MOST]; 2];
        let two = self.n > 1 && s.width > 0.0;

        let waves: [Wave; 2] = std::array::from_fn(|o| {
            let p = &self.playing[o];
            wave_of(
                f,
                o,
                p,
                &self.added[o],
                self.copies[0].inc[o],
                self.gain.since,
            )
        });
        let thin = 1.0 / (self.n as f32).sqrt();
        let share = |level: f32, added: bool| match added {
            // Its steps are already as tall as the volume makes them.
            true => Gain {
                base: if self.gain.silent() {
                    0.0
                } else {
                    level * thin
                },
                grow: 0.0,
                ..self.gain
            },
            false => Gain {
                base: self.gain.base * level,
                grow: self.gain.grow * level,
                ..self.gain
            },
        };
        let gains: [Gain; 2] = std::array::from_fn(|o| {
            let added = self.playing[o].wave == wave::ADDED;
            share(s.osc[o].level, added)
        });
        let linked = s.link.is_any() && s.osc[1].wave != wave::OFF && self.playing[0].on;
        for (i, copy) in self.copies.iter_mut().enumerate() {
            let out = &mut halves[if two { i % 2 } else { 0 }];
            let [a, b] = &mut copy.tones;
            if i >= self.n {
                if a.is_clear() && b.is_clear() {
                    continue;
                }
                a.rest(f.k, n, 1);
                b.rest(f.k, n, 1);
            } else if linked && !self.gain.silent() {
                // B still does what it does to A with its own sound turned off
                // or left out of the mix.
                let quiet = match self.playing[1].on {
                    true => gains[1],
                    false => Gain::default(),
                };
                pair(
                    f.k,
                    n,
                    (a, (waves[0], copy.inc[0], gains[0])),
                    (b, (waves[1], copy.inc[1], quiet)),
                    s.link,
                );
            } else {
                for (o, tone) in [a, b].into_iter().enumerate() {
                    let wave = if self.playing[o].on {
                        waves[o]
                    } else {
                        Wave::Off
                    };
                    tone.run(f.k, n, copy.inc[o], wave, gains[o]);
                }
            }
            for tone in &mut copy.tones {
                if !tone.is_clear() {
                    tone.take(n, &mut out[..n]);
                }
            }
        }
        let hiss = s.noise
            && self
                .lane(f.bank, Lane::Mix)
                .is_none_or(|m| m as u32 & 4 != 0);
        if hiss || !self.noise.is_clear() {
            let gain = match hiss {
                // One noise however many copies of the note there are.
                true => share(s.noise_level * (self.n as f32).sqrt(), false),
                false => Gain::default(),
            };
            self.noise
                .run(f.k, n, self.noise_rate, &self.register, gain);
            if two {
                // It sits in the middle of them.
                let mut y = [0.0f32; MOST];
                self.noise.take(n, &mut y[..n]);
                for half in &mut halves {
                    let sum = half.iter_mut().zip(&y);
                    sum.for_each(|(h, y)| *h += y * std::f32::consts::FRAC_1_SQRT_2);
                }
            } else {
                self.noise.take(n, &mut halves[0][..n]);
            }
        }
        self.gain.since += n as u32;

        for (half, y) in halves.iter_mut().enumerate().take(if two { 2 } else { 1 }) {
            let y = &mut y[..n];
            if s.filter != 0 {
                self.filters[half].run(y, s.filter, &self.corner);
            }
            let [gl, gr] = self.place[half];
            for (i, y) in y.iter().enumerate() {
                let x = i as f32;
                l[i] += y * gl.at(x);
                r[i] += y * gr.at(x);
            }
        }
        for gains in &mut self.place {
            gains.iter_mut().for_each(|g| g.since += n as u32);
        }
        self.corner.g.since += n as u32;

        let over = self.ending || self.muted && self.released;
        if over
            && self
                .copies
                .iter()
                .all(|c| c.tones.iter().all(Tone::is_clear))
        {
            let ringing =
                s.filter != 0 && self.filters.iter().any(|f| f.a.abs() + f.b.abs() > 1e-4);
            if self.noise.is_clear() && !ringing {
                self.active = false;
            }
        }
    }
}

/// A key's pitch in hertz, fractions of a key and all.
pub fn hertz(semis: f32) -> f64 {
    440.0 * ((f64::from(semis) - 69.0) / 12.0).exp2()
}

/// A duty as a width, at the steps the chip has.
fn width(duty: f32, osc: &Osc) -> u32 {
    let duty = match osc.duty_steps {
        n if n >= 1.5 => ((duty * n).round() / n).clamp(1.0 / n, 1.0 - 1.0 / n),
        _ => duty.clamp(0.0, 1.0),
    };
    (f64::from(duty) * 4_294_967_296.0).min(4_294_967_295.0) as u32
}

/// The VRC6's saw: a rate is added to eight bits six times and then they are
/// cleared, and the top five are heard. Full volume is a rate of 42, the most
/// that does not run over; the duty is what that is, so past a half it does.
fn added(level: f32, width: u32, lift: f32) -> [f32; 7] {
    let duty = width as f32 / 4_294_967_296.0;
    let rate = (level * duty * 84.0).round().clamp(0.0, 63.0) as u32;
    let out: [u32; 7] = std::array::from_fn(|k| ((k as u32 * rate) & 255) >> 3);
    let top = out.iter().copied().max().unwrap_or(0) as f32;
    out.map(|y| match lift > 0.0 {
        true => y as f32 * 2.0 / 31.0 - 1.0,
        false => (y as f32 * 2.0 - top) / 31.0,
    })
}

/// What oscillator `o` plays, ready to be drawn.
fn wave_of<'a>(
    f: &Frame<'a>,
    o: usize,
    p: &Playing,
    added: &'a [f32; 7],
    inc: u32,
    since: u32,
) -> Wave<'a> {
    let width = i64::from(p.width) + i64::from(p.grow) * i64::from(since);
    let width = width.clamp(0, i64::from(u32::MAX)) as u32;
    match p.wave {
        wave::OFF => Wave::Off,
        wave::PULSE => Wave::Pulse {
            width,
            grow: p.grow,
        },
        wave::ADDED => Wave::Steps(Steps {
            from: added,
            climb: &[],
        }),
        wave::DRAWN => Wave::Steps(f.bank.wave(p.drawn, f.s.osc[o].smooth).at(inc)),
        wave::TRI_SAW => Wave::Steps(f.joined.tri_saw.at(inc)),
        wave::PULSE_TRI => Wave::Gated(f.joined.pulse_tri.at(inc), width),
        wave::PULSE_SAW => Wave::Gated(f.joined.pulse_saw.at(inc), width),
        wave::ALL_THREE => Wave::Gated(f.joined.all.at(inc), width),
        _ => Wave::Steps(f.shapes[o].at(inc)),
    }
}

/// The waves that are made from settings, into `to`, which has the room.
pub fn shape(to: &mut Table, osc: &Osc, s: &Settings) {
    let n = osc.height as usize;
    let top = n.max(2) as f32 - 1.0;
    let up = |k: usize| k as f32 * 2.0 / top - 1.0;
    // The AY's envelope goes through its volume register, so it climbs by so
    // many decibels a step and not in a line.
    let loud = |k: usize| match (k, s.level_step) {
        (0, _) => -1.0,
        (k, db) if db > 0.0 => 2.0 * crate::db2lin(-db * (top - k as f32)) - 1.0,
        (k, _) => up(k),
    };
    let there_and_back = |k: usize| if k < n { n - 1 - k } else { k - n };
    match osc.wave {
        wave::TRIANGLE if n < 2 => to.slopes(&[(1.0, -2.0), (-1.0, 2.0)]),
        wave::SAW if n < 2 => to.slopes(&[(-1.0, 2.0)]),
        wave::TRIANGLE => to.fill(2 * n, false, |k| up(there_and_back(k))),
        wave::SAW => to.fill(n, false, up),
        wave::RAMP => to.fill(n.max(2), false, |k| loud(n.max(2) - 1 - k)),
        wave::PEAK => {
            let n = n.max(2);
            to.fill(2 * n, false, |k| {
                loud(if k < n { n - 1 - k } else { k - n })
            })
        }
        _ => {}
    }
}
