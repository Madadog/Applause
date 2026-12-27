//! **The tonewheel organ**: ninety-one wheels that never stop, two manuals and
//! pedals that let them through, and the loudspeaker that turns.
//!
//! | | |
//! |---|---|
//! | [`wheels`] | the wheels, their gears, and the shaft they are all on |
//! | [`manuals`] | the keys, their nine contacts, the drawbars, and what is folded back |
//! | [`scanner`] | the vibrato and the chorus |
//! | [`rotary`](super::rotary) | the loudspeaker |
//! | [`registration`] | the drawbars as they are written down |
//! | [`params`] | the parameters |
//! | [`presets`] | where they stand |
//!
//! No note of it is a voice. A key makes ninety-one numbers different, how loud
//! each wheel is, and that is all that is worked out; so a hand flat on the
//! keys costs what one finger does, and there is nothing to run out of.
//!
//! **The wheels are where the song has them.** What an organ sounds like as a
//! key goes down depends on where its wheels are, and they have been turning
//! since it was switched on. Here, when something is played after a rest while the song
//! moves, they, the scanner and the rotors are where they would be had they
//! turned since the song's first sample: a passage sounds the same bounced from the
//! beginning, from its own bar, or again tomorrow. With the song standing still they
//! have turned since the organ was made ready. They are never moved while
//! anything sounds.
//!
//! What is looked at now and then is looked at every sixth of a millisecond of the
//! organ's own time, which is also how finely its contacts close, so the size of the
//! blocks does not change a bit of it.

pub mod manuals;
pub mod params;
pub mod presets;
pub mod registration;
pub mod scanner;
pub mod wheels;

use std::sync::Arc;

use applause_plugin::{NoteEvent, ParamInfo, Plugin, PluginKind, SongPosition, Watch};

use self::manuals::{level, Manuals, BARS};
use self::params::{param as p, TABLE};
use self::scanner::{Scanner, TURNS};
use self::wheels::{paced, step, Shaft, Wheels, BUSES, LANES, SPAN};
use super::half::settle;
use super::knobs::Values;
use super::rotary::{Rotary, Set, FAST, SLOW};
use super::two::Two;
use super::valve::Valve;
use crate::effects::common::{db2lin, FilterMode};
use crate::parts::wide::Path;
use crate::shelf::Preset;

/// What an editor is told, in order.
pub mod watch {
    /// How far round the horn and the drum are, in turns from the front, or
    /// were when something last sounded; and how fast they go, in turns a
    /// second.
    pub const HORN: usize = 0;
    pub const DRUM: usize = 1;
    pub const HORN_SPEED: usize = 2;
    pub const DRUM_SPEED: usize = 3;
    /// How much the percussion has left.
    pub const CHARGE: usize = 4;
    /// The loudest there has been since.
    pub const PEAK: usize = 5;
    /// Whether anything sounds.
    pub const SOUNDS: usize = 6;
    /// Where the scanner is, in turns.
    pub const SCANNER: usize = 7;
    pub const WIDTH: usize = 8;
}

/// How often the editor is told, in samples at 48 kHz.
const TELL_EVERY: f32 = 512.0;

/// Seconds for the percussion to be down by 60 dB, slow and fast; and to have
/// two thirds of it back once every key is up.
const DYING: [f32; 2] = [4.0, 1.1];
const BACK: f32 = 0.012;

/// What a full drawbar on one key is before the valves.
const FULL: f32 = 0.07;

/// The most jumps in one block that are followed.
const SONGS: usize = 4;

type Lanes = [[f32; 8]; LANES];

/// What is moved by hand, and where it has got to.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Eased {
    bars: [[f32; BARS]; 3],
    /// How much of the upper and the lower goes down the scanner's line.
    shaken: [f32; 2],
    percussion: f32,
    swell: f32,
    drive: f32,
    turning: f32,
    volume: f32,
    speed: f64,
}

pub struct Organ {
    values: Values,
    rate: f32,
    wide: bool,
    /// Samples in a tick, and how many are left of this one.
    tick: usize,
    left: usize,
    shaft: Shaft,
    wheels: Wheels,
    manuals: Manuals,
    scanner: Scanner,
    scan: f32,
    scan_by: u64,
    /// What each wheel is to be, in each bus.
    goals: [Lanes; BUSES],
    now: Eased,
    /// How much of the way is left after a tick.
    ease: f32,
    /// The percussion's: now, and how much it changes a sample.
    charge: f32,
    charge_by: f32,
    low: Two,
    tone: Two,
    toned: f32,
    under: f32,
    valve: Valve,
    rotary: Rotary,
    /// Which notes are down, and which key of each manual each went to, one
    /// more than its number.
    routes: [[u8; 3]; 128],
    held: [bool; 128],
    pedal: bool,
    changed_over: bool,
    wheel: f32,
    foot: f32,
    bend: f32,
    awake: bool,
    quiet: u32,
    peak: f32,
    /// Where the song is from which sample of the block on, while it moves.
    song: [Option<(u32, i64)>; SONGS],
    watch: Arc<Watch>,
    since: usize,
    told: f32,
    /// How far round the rotary was when it was last heard.
    seen: [f32; 2],
}

impl Default for Organ {
    fn default() -> Self {
        Self::new()
    }
}

impl Organ {
    pub fn new() -> Self {
        let rate = 48_000.0;
        let values = Values::new(&TABLE);
        let mut organ = Organ {
            rate,
            wide: Path::best() == Path::Avx2,
            tick: 8,
            left: 0,
            shaft: Shaft::default(),
            wheels: Wheels::new(48_000.0),
            manuals: Manuals::new(6_000.0),
            scanner: Scanner::new(rate),
            scan: 0.0,
            scan_by: 0,
            goals: [[[0.0; 8]; LANES]; BUSES],
            now: Eased {
                bars: [[0.0; BARS]; 3],
                shaken: [0.0; 2],
                percussion: 0.0,
                swell: 1.0,
                drive: 0.0,
                turning: 1.0,
                volume: 1.0,
                speed: 1.0,
            },
            ease: 0.0,
            charge: 1.0,
            charge_by: 0.0,
            low: Two::default(),
            tone: Two::default(),
            toned: f32::NAN,
            under: 0.0,
            valve: Valve::new(rate),
            rotary: Rotary::new(rate),
            routes: [[0; 3]; 128],
            held: [false; 128],
            pedal: false,
            changed_over: false,
            wheel: 0.0,
            foot: 1.0,
            bend: 0.0,
            awake: false,
            quiet: 0,
            peak: 0.0,
            song: [None; SONGS],
            watch: Watch::new(watch::WIDTH),
            since: 0,
            told: 0.0,
            seen: [0.0; 2],
            values,
        };
        organ.build(rate);
        organ
    }

    fn build(&mut self, rate: f32) {
        self.rate = rate;
        self.tick = ((rate / 6_000.0).round() as usize).clamp(2, SPAN);
        self.wheels = Wheels::new(f64::from(rate));
        self.manuals = Manuals::new(rate / self.tick as f32);
        self.scanner = Scanner::new(rate);
        self.scan_by = step(TURNS, f64::from(rate));
        self.ease = (-(self.tick as f32) / (0.006 * rate)).exp();
        self.low = Two::new(FilterMode::HighPass, rate, 28.0, 0.7, 0.0);
        self.valve = Valve::new(rate);
        self.rotary = Rotary::new(rate);
    }

    /// Without what only some processors have: for a test of the two.
    pub fn plainly(&mut self) {
        self.wide = false;
    }

    /// Where everything moved by hand is to be.
    fn aim(&self) -> Eased {
        let v = &self.values;
        let percussion = v.on(p::PERCUSSION);
        let mut bars = [[0.0; BARS]; 3];
        for bar in 0..BARS {
            bars[0][bar] = level(v.get(p::UPPER + bar as u32));
            bars[1][bar] = level(v.get(p::LOWER + bar as u32));
        }
        for (id, bar) in (p::PEDALS..).zip(&mut bars[2][..2]) {
            *bar = 1.3 * level(v.get(id));
        }
        let soft = v.on(p::SOFT);
        if percussion {
            // The bar it is wired to is its own; and it is put before the rest by
            // turning the rest down.
            if v.on(p::TAKES) {
                bars[0][BARS - 1] = 0.0;
            }
            if !soft {
                bars[0].iter_mut().for_each(|b| *b *= 0.708);
            }
        }
        let foot = match v.pick(p::WHEEL) {
            1 => self.foot * self.wheel,
            _ => self.foot,
        };
        let semis = self.bend * v.get(p::BEND);
        let cents = 100.0 * f64::from(semis) + f64::from(v.get(p::TUNE));
        Eased {
            bars,
            shaken: [
                f32::from(v.on(p::VIBRATO_UPPER)),
                f32::from(v.on(p::VIBRATO_LOWER)),
            ],
            percussion: match (percussion, soft) {
                (false, _) => 0.0,
                (true, false) => 1.25,
                (true, true) => 0.6,
            },
            swell: v.part(p::EXPRESSION) * foot,
            drive: v.part(p::DRIVE),
            turning: f32::from(v.on(p::ROTARY)),
            volume: db2lin(v.get(p::VOLUME)),
            speed: (cents / 1200.0).exp2(),
        }
    }

    /// Everything moved by hand, on by a tick; whether what the wheels are to be
    /// is another for it.
    fn glide(&mut self) -> bool {
        let to = self.aim();
        if self.now == to {
            return false;
        }
        let ease = self.ease;
        let near = |now: &mut f32, to: f32| {
            let next = to + (*now - to) * ease;
            let there = (next - to).abs() < 1e-5;
            let was = std::mem::replace(now, if there { to } else { next });
            was != *now
        };
        let now = &mut self.now;
        let mut fresh = false;
        let bars = now.bars.as_flattened_mut().iter_mut();
        for (now, to) in bars.zip(to.bars.as_flattened()) {
            fresh |= near(now, *to);
        }
        for (now, to) in now.shaken.iter_mut().zip(to.shaken) {
            fresh |= near(now, to);
        }
        fresh |= near(&mut now.percussion, to.percussion);
        near(&mut now.swell, to.swell);
        near(&mut now.turning, to.turning);
        near(&mut now.volume, to.volume);
        if near(&mut now.drive, to.drive) {
            self.valve.set(now.drive);
        }
        let speed = to.speed + (now.speed - to.speed) * f64::from(ease);
        let there = (speed - to.speed).abs() < 1e-7;
        now.speed = if there { to.speed } else { speed };
        fresh
    }

    /// How the loudspeaker is set, with the wheel and the pedal.
    fn speaker(&mut self) {
        let v = &self.values;
        let mut other = v.pick(p::WHEEL) == 0 && self.wheel >= 0.5;
        match v.pick(p::PEDAL) {
            1 => other ^= self.pedal,
            2 => other ^= self.changed_over,
            _ => {}
        }
        let speed = match (v.pick(p::SPEED), other) {
            (2, true) | (1, false) => SLOW.map(|s| s * v.get(p::SLOW)),
            (0, false) => [0.0; 2],
            _ => FAST.map(|s| s * v.get(p::FASTEST)),
        };
        self.rotary.set(Set {
            speed,
            ramp: [v.get(p::RAMP); 2],
            balance: v.part(p::BALANCE),
            angle: v.get(p::ANGLE),
            distance: v.get(p::DISTANCE),
            walls: v.part(p::WALLS),
            drive: v.part(p::ROTARY_DRIVE),
        });
    }

    /// What each wheel is to be in each bus, from what is down and what is out.
    fn share_out(&mut self) {
        const NONE: Lanes = [[0.0; 8]; LANES];
        let mut asked = [NONE; 3];
        for (manual, asked) in asked.iter_mut().enumerate() {
            self.manuals.ask(manual, &self.now.bars[manual], asked);
        }
        let mut struck = NONE;
        if self.now.percussion > 0.0 {
            let mut bar = [0.0; BARS];
            bar[3 + self.values.pick(p::HARMONIC)] = self.now.percussion;
            self.manuals.ask(0, &bar, &mut struck);
        }
        // Two keys on one wheel get less than twice what one does.
        let much = 0.5 * self.values.part(p::SHARE);
        let [shaken, straight, percussion] = &mut self.goals;
        let [up, low] = self.now.shaken;
        for lane in 0..LANES {
            for k in 0..8 {
                let (a, b, c) = (asked[0][lane][k], asked[1][lane][k], asked[2][lane][k]);
                let over = (a + b + c - 1.0).max(0.0);
                let gets = FULL / (1.0 + much * over);
                shaken[lane][k] = gets * (up * a + low * b);
                straight[lane][k] = gets * ((1.0 - up) * a + (1.0 - low) * b + c);
                percussion[lane][k] = FULL * struck[lane][k];
            }
        }
        let leak = self.values.part(p::LEAK);
        if leak > 0.0 {
            spill(shaken, leak);
            spill(straight, leak);
        }
    }

    /// Each wheel's loudness, on its way there. What a click is is how short the
    /// way is.
    fn approach(&mut self) {
        let click = self.values.part(p::CLICK);
        let quick = (0.045 * (1.0 / 0.045f32).powf(click)).min(1.0);
        let each = quick / self.tick as f32;
        for (level, goal) in self.wheels.levels.iter_mut().zip(&self.goals) {
            for lane in 0..LANES {
                for k in 0..8 {
                    let off = goal[lane][k] - level.now[lane][k];
                    let there = off.abs() < 1e-6;
                    level.by[lane][k] = if there { 0.0 } else { off * each };
                    if there {
                        level.now[lane][k] = goal[lane][k];
                    }
                }
            }
        }
    }

    /// The percussion has one condenser for all the keys. It runs empty while any
    /// is down, and fills only when none is: so it is struck once for a chord, and
    /// not again for what is played before the last finger is up.
    fn recharge(&mut self) {
        let seconds = self.tick as f32 / self.rate;
        let to = match self.manuals.last[0] {
            0 => 1.0 + (self.charge - 1.0) * (-seconds / BACK).exp(),
            _ => {
                let dying = DYING[self.values.pick(p::FAST)];
                self.charge * (-6.9078 * seconds / dying).exp()
            }
        };
        self.charge_by = (to - self.charge) / self.tick as f32;
    }

    fn on_tick(&mut self) {
        self.manuals.tick();
        let moved = self.glide();
        if moved || std::mem::take(&mut self.manuals.fresh) {
            self.share_out();
        }
        self.approach();
        self.recharge();
        let speed = paced(self.now.speed);
        self.wheels.place(self.shaft, speed);
        self.scan = self.shaft.turns(self.scan_by);
        self.shaft.turn(self.tick as u64, speed);
        let tone = self.values.get(p::TONE);
        if tone != self.toned {
            self.toned = tone;
            let shelf = FilterMode::HighShelf;
            self.tone.set(shelf, self.rate, 1_800.0, 0.6, tone);
        }
        self.scanner.settle();
        self.valve.settle();
        self.low.settle();
        self.tone.settle();
        settle(std::slice::from_mut(&mut self.under));
        // Rest, a third of a second after the last there was to hear.
        let silent = !self.manuals.busy() && self.peak < 3e-6;
        self.peak = 0.0;
        self.quiet = if silent { self.quiet + 1 } else { 0 };
        if (self.quiet as usize * self.tick) as f32 > 0.3 * self.rate {
            self.awake = false;
        }
    }

    /// Something is played after a rest, `into` samples into the block.
    fn wake(&mut self, into: usize) {
        if self.awake {
            return;
        }
        (self.awake, self.quiet, self.left) = (true, 0, 0);
        self.now = self.aim();
        self.valve.clear();
        self.valve.set(self.now.drive);
        self.scanner.clear();
        self.wheels.levels = Default::default();
        self.goals = [[[0.0; 8]; LANES]; BUSES];
        self.manuals.fresh = true;
        self.low.clear();
        self.tone.clear();
        self.under = 0.0;
        self.charge = 1.0;
        let here = self.song.iter().flatten().rev();
        let here = here.copied().find(|(from, _)| *from as usize <= into);
        if let Some((from, sample)) = here {
            let at = (sample + into as i64 - i64::from(from)).max(0) as u64;
            self.shaft = Shaft::default();
            self.shaft.turn(at, paced(self.now.speed));
            self.rotary.place(at as f64 / f64::from(self.rate));
            self.manuals.restart();
        }
        self.rotary.clear();
    }

    /// Which manuals a note of the track goes to, and where on them.
    fn route(&self, pitch: u8) -> [u8; 3] {
        let v = &self.values;
        let below = |id: u32| f32::from(pitch) < v.get(id);
        let moved = |id: u32| {
            let to = i32::from(pitch) + 12 * v.get(id) as i32;
            to.clamp(0, 127) as u8 + 1
        };
        let (lower, pedals) = (moved(p::LOWER_OCTAVE), moved(p::PEDALS_OCTAVE));
        match v.pick(p::MANUAL) {
            _ if below(p::PEDALS_BELOW) => [0, 0, pedals],
            _ if below(p::LOWER_BELOW) => [0, lower, 0],
            1 => [0, lower, 0],
            2 => [pitch + 1, lower, 0],
            3 => [0, 0, pedals],
            _ => [pitch + 1, 0, 0],
        }
    }

    fn press(&mut self, pitch: u8, velocity: f32, into: usize) {
        self.wake(into);
        let note = usize::from(pitch.min(127));
        self.lift(note, 1.0);
        self.held[note] = true;
        self.routes[note] = self.route(note as u8);
        let loose = self.values.part(p::CLICK);
        for (manual, key) in self.routes[note].into_iter().enumerate() {
            if key > 0 {
                self.manuals.go(manual, key - 1, true, velocity, loose);
            }
        }
    }

    /// Whatever note `note` holds down comes up.
    fn lift(&mut self, note: usize, velocity: f32) {
        let loose = self.values.part(p::CLICK);
        for (manual, key) in std::mem::take(&mut self.routes[note])
            .into_iter()
            .enumerate()
        {
            if key > 0 {
                self.manuals.go(manual, key - 1, false, velocity, loose);
            }
        }
    }

    fn release(&mut self, pitch: u8) {
        let note = usize::from(pitch.min(127));
        self.held[note] = false;
        if !(self.pedal && self.values.pick(p::PEDAL) == 0) {
            self.lift(note, 0.6);
        }
    }

    fn foot(&mut self, down: bool) {
        if down == self.pedal {
            return;
        }
        self.pedal = down;
        self.changed_over ^= down;
        self.speaker();
        if !down {
            for note in 0..128 {
                if !self.held[note] {
                    self.lift(note, 0.6);
                }
            }
        }
    }

    fn event(&mut self, e: &NoteEvent, into: usize) {
        match *e {
            NoteEvent::On {
                pitch, velocity, ..
            } if velocity > 0.0 => self.press(pitch, velocity, into),
            NoteEvent::On { pitch, .. } | NoteEvent::Off { pitch, .. } => self.release(pitch),
            NoteEvent::Cc {
                controller, value, ..
            } => {
                let value01 = f32::from(value.min(127)) / 127.0;
                match controller {
                    1 => {
                        self.wheel = value01;
                        self.speaker();
                    }
                    11 => self.foot = value01,
                    64 => self.foot(value >= 64),
                    120 | 123 => self.all_notes_off(),
                    _ => {}
                }
            }
            NoteEvent::PitchBend { value, .. } => {
                self.bend = (f32::from(value) / 8192.0).clamp(-1.0, 1.0);
            }
            _ => {}
        }
    }

    /// At most to the end of the tick.
    fn play(&mut self, l: &mut [f32], r: &mut [f32]) {
        let n = l.len();
        let mut buses = [[0.0f32; SPAN]; BUSES];
        let struck = self.now.percussion > 0.0;
        self.wheels.play(&mut buses, n, struck, self.wide);
        let [shaken, straight, percussion] = &mut buses;
        let (shaken, straight) = (&mut shaken[..n], &mut straight[..n]);
        let by = (TURNS / f64::from(self.rate)) as f32;
        self.scan = self.scanner.run(shaken, self.scan, by);
        for k in 0..n {
            self.charge += self.charge_by;
            straight[k] += shaken[k] + self.charge * percussion[k];
        }
        self.low.run(straight);
        self.tone.run(straight);
        // A swell pedal takes less off the lows than off the rest.
        let swell = self.now.swell.max(0.0).powf(1.6);
        let lows = swell.powf(0.72) - swell;
        let slow = 1.0 - (-std::f32::consts::TAU * 160.0 / self.rate).exp();
        for x in straight.iter_mut() {
            self.under += slow * (*x - self.under);
            *x = swell * *x + lows * self.under;
        }
        self.valve.run(straight);
        let turning = self.now.turning;
        match turning > 0.0 {
            true => self.rotary.run(straight, l, r),
            false => self.rotary.idle(n),
        }
        let volume = LEVEL * self.now.volume;
        for k in 0..n {
            let dry = (1.0 - turning) * straight[k];
            l[k] = volume * (turning * l[k] + dry);
            r[k] = volume * (turning * r[k] + dry);
            self.peak = self.peak.max(l[k].abs().max(r[k].abs()));
        }
        self.told = self.told.max(self.peak);
    }

    fn render(&mut self, l: &mut [f32], r: &mut [f32]) {
        let mut at = 0;
        while at < l.len() {
            if self.awake && self.left == 0 {
                self.on_tick();
                self.left = self.tick;
            }
            if !self.awake {
                // Nobody hears them, but they turn.
                let n = l.len() - at;
                self.shaft.turn(n as u64, paced(self.now.speed));
                self.rotary.idle(n);
                return;
            }
            let n = self.left.min(l.len() - at);
            self.play(&mut l[at..at + n], &mut r[at..at + n]);
            self.left -= n;
            at += n;
        }
    }

    fn tell(&mut self, n: usize) {
        self.since += n;
        if !self.watch.on() || (self.since as f32) < TELL_EVERY * self.rate / 48_000.0 {
            return;
        }
        self.since = 0;
        let mut row = [0.0; watch::WIDTH];
        // They turn whether anybody hears them or not, but are not seen to: a
        // window with nothing sounding in it is at rest.
        if self.awake {
            self.seen = self.rotary.angles();
        }
        [row[watch::HORN], row[watch::DRUM]] = self.seen;
        [row[watch::HORN_SPEED], row[watch::DRUM_SPEED]] = self.rotary.speeds();
        row[watch::CHARGE] = self.charge;
        row[watch::PEAK] = std::mem::take(&mut self.told);
        row[watch::SOUNDS] = f32::from(self.awake);
        row[watch::SCANNER] = self.scan;
        self.watch.tell(&row);
    }
}

/// What gets from each wheel to those beside it, on the shaft and in the
/// wiring: nothing to speak of, from so many.
fn spill(goal: &mut Lanes, much: f32) {
    let from = *goal;
    let from = from.as_flattened();
    let all: f32 = from.iter().sum();
    let to = goal.as_flattened_mut();
    for (w, to) in to.iter_mut().enumerate().take(wheels::WHEELS) {
        let at = |k: isize| from.get(w.wrapping_add_signed(k)).copied().unwrap_or(0.0);
        let near = 0.022 * (at(-1) + at(1)) + 0.012 * (at(-48) + at(48) + at(-7) + at(7));
        *to += much * (near + 0.0007 * all);
    }
}

/// What makes it as loud as the other instruments.
const LEVEL: f32 = 0.93;

impl Plugin for Organ {
    fn kind(&self) -> PluginKind {
        PluginKind::Instrument
    }

    fn name(&self) -> &str {
        "Organ"
    }

    fn prepare(&mut self, sample_rate: f32, _max_block: usize) {
        let rate = sample_rate.clamp(8_000.0, 192_000.0);
        if rate != self.rate {
            self.build(rate);
        }
        self.manuals.clear();
        self.manuals.restart();
        (self.routes, self.held) = ([[0; 3]; 128], [false; 128]);
        (self.pedal, self.changed_over) = (false, false);
        (self.wheel, self.foot, self.bend) = (0.0, 1.0, 0.0);
        (self.awake, self.quiet, self.left) = (false, 0, 0);
        (self.peak, self.told, self.since) = (0.0, 0.0, 0);
        self.song = [None; SONGS];
        self.shaft = Shaft::default();
        self.now = self.aim();
        self.wheels.dirty(self.values.part(p::DIRT));
        self.scanner.set(self.values.pick(p::VIBRATO));
        self.speaker();
        self.rotary.arrive();
        self.rotary.place(0.0);
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], notes: &[NoteEvent]) {
        l.fill(0.0);
        r.fill(0.0);
        let n = l.len().min(r.len());
        let mut at = 0;
        for e in notes {
            let f = (e.frame() as usize).min(n);
            if f > at {
                self.render(&mut l[at..f], &mut r[at..f]);
                at = f;
            }
            self.event(e, at);
        }
        if at < n {
            self.render(&mut l[at..n], &mut r[at..n]);
        }
        self.song = [None; SONGS];
        self.tell(n);
    }

    fn params(&self) -> Vec<ParamInfo> {
        self.values.infos()
    }

    fn set_param(&mut self, id: u32, value: f32) {
        if !self.values.set(id, value) {
            return;
        }
        match id {
            p::VIBRATO => self.scanner.set(self.values.pick(id)),
            p::DIRT => self.wheels.dirty(self.values.part(id)),
            p::LEAK | p::SHARE | p::HARMONIC => self.manuals.fresh = true,
            p::WHEEL | p::PEDAL => self.speaker(),
            p::ROTARY..p::VOLUME => self.speaker(),
            _ => {}
        }
    }

    fn follows_song(&self) -> bool {
        true
    }

    fn set_song(&mut self, song: &[SongPosition]) {
        self.song = std::array::from_fn(|n| {
            let at = song.get(n).filter(|s| s.playing)?;
            Some((at.frame, at.sample))
        });
    }

    fn watch(&self) -> Option<Arc<Watch>> {
        Some(Arc::clone(&self.watch))
    }

    fn all_notes_off(&mut self) {
        self.pedal = false;
        self.held = [false; 128];
        for note in 0..128 {
            self.lift(note, 1.0);
        }
        self.speaker();
    }
}

pub fn make() -> Box<dyn Plugin> {
    Box::new(Organ::new())
}

/// What it comes with.
pub fn presets() -> &'static [Preset] {
    &presets::PRESETS
}
