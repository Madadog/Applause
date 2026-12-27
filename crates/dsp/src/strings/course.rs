//! **One string of an instrument**, or a pair or three of them that are played
//! as one: the waves in it, what is touching it, and where it is stopped.
//!
//! The waves of a course meet at the bridge, where each gives a little of what
//! they have in common to the others and to the wood. Two that agree lose it
//! quickly and two that oppose each other hardly at all, so a pair a hair out of
//! tune dies in two stages, quick and then slow: that is the sound of a piano
//! (Weinreich 1977), and of the two directions a single string can swing in.
//!
//! A bowed string is worked out at twice the rate, since a bow lets go of it in
//! an instant; any other goes at the rate there is.

use super::fit::{Fit, Wants};
use super::howl::Howl;
use super::pole::{Field, Pole};
use super::touch::{Bolt, Bow, Bowing, Hammer, Held, Hiss, Magnet, Pulse, Wall, HUMP};
use super::wave::{Port, Wave, CHUNK};
use crate::parts::wide::{on_path, Eight, Path};

/// The most waves in one course.
pub const STRANDS: usize = 4;
/// A bowed string is worked out twice as fast as this or slower.
pub const TWICE_BELOW: f64 = 80_000.0;
/// The most samples asked of one at a time.
pub const TICK: usize = 64;
/// Quieter than this is silence: 100 dB under a firm pluck.
const SILENT: f32 = 1e-5;
/// Where the losses of a steel string over a pickup stop growing, in hertz:
/// measured on one, from how long its partials at 4 and at 8 kHz last.
const KNEE: f64 = 5_500.0;

/// What is heard of a course at a time, and room after it.
type Heard = [[f32; 2 * TICK + CHUNK]; 2];

/// One wave of a course beside the others.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Strand {
    /// Semitones off, an octave and all.
    pub off: f32,
    /// How much of the blow it gets, and how much of it is heard.
    pub share: f32,
    pub heard: [f32; 2],
    /// How much longer than the first it rings.
    pub lasts: f32,
    /// How much stiffer it is than the first, as a part of that.
    pub stiffer: f32,
}

/// How a string is made.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Make {
    /// Samples a second that come out of it.
    pub rate: f64,
    /// Worked out at double that.
    pub twice: bool,
    /// Semitones of the open string.
    pub open: f32,
    /// Fletcher's `B` of the whole length.
    pub stiff: f32,
    /// Seconds to fall by 60 dB, open: at its pitch, and at 4 kHz.
    pub ring: f32,
    pub high: f32,
    /// How many times as long it rings when a finger stops it.
    pub stopped: f32,
    pub strands: usize,
    pub strand: [Strand; STRANDS],
    /// How much they share at the bridge.
    pub join: f32,
    pub sections: usize,
    /// Where along it the pickups are, and how much of each; nothing for a
    /// string heard through its bridge.
    pub pickups: [(f32, f32); 2],
    pub electric: bool,
    /// How unevenly the pickups' magnets hear it: see [`Field`].
    pub magnet: f32,
    /// The second strand is this string too, swinging along the frets and not
    /// towards them.
    pub sideways: bool,
    /// Semitones it may be let down by, further than a hand would.
    pub slack: f32,
    /// Hertz under which the bridge it is on hardly gives; 0 for a bridge that
    /// passes on everything. Where the high strings of a piano cross its
    /// board, the board's low notes hardly move, so a blow on a high string is
    /// not the thump that the same blow is on a low one. `thump` is how much
    /// of it gets through all the same, which is the knock of a piano.
    pub above: f32,
    pub thump: f32,
}

impl Default for Make {
    fn default() -> Self {
        let strand = Strand {
            share: 1.0,
            heard: [1.0; 2],
            lasts: 1.0,
            off: 0.0,
            stiffer: 0.0,
        };
        Make {
            rate: 48_000.0,
            twice: false,
            open: 60.0,
            stiff: 0.0,
            ring: 4.0,
            high: 1.0,
            stopped: 1.0,
            strands: 1,
            strand: [strand; STRANDS],
            join: 0.0,
            sections: 4,
            pickups: [(0.0, 0.0); 2],
            electric: false,
            magnet: 0.0,
            sideways: false,
            slack: 0.0,
            above: 0.0,
            thump: 0.0,
        }
    }
}

/// A hand, or felt, on the string: it rings no longer than this.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Damp {
    pub ring: f32,
    pub high: f32,
}

impl Damp {
    pub const NONE: Damp = Damp {
        ring: f32::INFINITY,
        high: f32::INFINITY,
    };
}

/// A hand coming down to pluck a string that is still ringing: it stops what
/// is there in the time one wave takes to go round, and no more than that. It
/// lifts as it came down, so that what it did first comes round under it as it
/// leaves, and is gone when the new wave has been round once.
#[derive(Clone, Copy, Default)]
struct Grip {
    t: f32,
    soft: f32,
    until: f32,
    keep: f32,
}

impl Grip {
    /// What goes on past it `t` samples after it came.
    #[inline]
    fn lets(&self, t: f32) -> f32 {
        use super::touch::rise;
        let on = rise(t / self.soft) - rise((t - self.until) / self.soft + 1.0);
        1.0 + (self.keep - 1.0) * on
    }

    /// What goes on past it this sample.
    fn next(&mut self) -> f32 {
        let x = self.lets(self.t);
        self.t += 1.0;
        if self.t >= self.until {
            self.until = 0.0;
        }
        x
    }
}

/// A value on its way to another, a step every sample.
#[derive(Clone, Copy, Default, Debug)]
pub struct Ramp {
    pub now: f32,
    to: f32,
    by: f32,
    left: u32,
}

impl Ramp {
    pub fn at(v: f32) -> Self {
        Ramp {
            now: v,
            to: v,
            by: 0.0,
            left: 0,
        }
    }

    pub fn go(&mut self, to: f32, over: u32) {
        self.to = to;
        self.left = over.max(1);
        self.by = (to - self.now) / self.left as f32;
    }

    #[inline]
    pub fn step(&mut self) -> f32 {
        if self.left > 0 {
            self.left -= 1;
            // It gets there, and not to within a rounding error: what is at
            // rest is told by its being exactly 0.
            self.now = match self.left {
                0 => self.to,
                _ => self.now + self.by,
            };
        }
        self.now
    }
}

/// Every second sample of a string that is worked out twice as fast, with what
/// is over half the rate taken out first.
#[derive(Default)]
pub(super) struct Halve {
    past: [[f32; 32]; 2],
}

/// One side of a half-band filter of 31 taps, Kaiser's window: level to a fifth
/// of the higher rate and down 50 dB from 0.31 of it.
pub(super) const HALF: [f32; 8] = [
    0.314_457, -0.095_005, 0.046_593, -0.024_253, 0.011_991, -0.005_209, 0.001_768, -0.000_316,
];

impl Halve {
    #[inline(always)]
    pub(super) fn run(&mut self, side: usize, x: &[f32], out: &mut [f32]) {
        let mut line = [0.0f32; 32 + 2 * TICK];
        let past = &mut self.past[side];
        line[..32].copy_from_slice(past);
        line[32..32 + x.len()].copy_from_slice(x);
        // One of every two is what each is in the middle of, and the others are
        // what is on either side: apart, all the sums can go side by side.
        let (mut mids, mut sides) = ([0.0f32; 16 + TICK], [0.0f32; 16 + TICK]);
        let two = line.as_chunks().0.iter();
        for ((mid, side), [a, b]) in mids.iter_mut().zip(&mut sides).zip(two) {
            (*mid, *side) = (*a, *b);
        }
        let n = out.len();
        let mut sum = [0.0f32; TICK];
        let sum = &mut sum[..n];
        for (sum, mid) in sum.iter_mut().zip(&mids[9..]) {
            *sum = 0.5 * mid;
        }
        for (k, h) in HALF.iter().enumerate() {
            let (before, after) = (&sides[8 - k..][..n], &sides[9 + k..][..n]);
            for ((sum, a), b) in sum.iter_mut().zip(before).zip(after) {
                *sum += h * (a + b);
            }
        }
        for (y, sum) in out.iter_mut().zip(&*sum) {
            *y += sum;
        }
        past.copy_from_slice(&line[x.len()..x.len() + 32]);
    }
}

pub struct Course {
    path: Path,
    waves: [Wave; STRANDS],
    make: Make,
    rate: f64,
    damp: Damp,
    /// What pitch it is stopped at, and whether by a finger.
    pub pitch: f32,
    stopped: bool,
    /// Where a hand stopped it, before a long bend moved where it is stopped
    /// along to where the bend had taken it.
    held_at: f32,
    /// Semitones away from that, by bending and the rest of it.
    bent: f32,

    pulses: [[Pulse; 2]; STRANDS],
    grip: Grip,
    noise: Hiss,
    hammer: Hammer,
    hammer_at: [Port; STRANDS],
    /// How much of the hammer each strand gets: its face is not flat, and a
    /// pedal can move it off one of them.
    hit: [f32; STRANDS],
    bow: [Bow; STRANDS],
    bow_at: [Port; STRANDS],
    bow_place: f32,
    /// Samples until each has the bow on it.
    late: [u32; STRANDS],
    pub speed: Ramp,
    pub force: Ramp,
    pub rough: f32,
    bowing: bool,
    ear: Ear,
    magnet: [Magnet; STRANDS],
    magnet_size: Ramp,
    howl: Howl,
    wall: [Wall; STRANDS],
    wall_at: [Port; STRANDS],
    wall_place: f32,
    walled: bool,
    /// The string swings far enough to get to it.
    close: bool,
    bolt: [Bolt; STRANDS],
    bolt_at: [Port; STRANDS],
    /// How heavy against the string, and where; 0 for none.
    bolted: (f32, f32),
    /// Semitones it makes the string flat by.
    hung: f32,
    pickup_at: [[Port; 2]; STRANDS],
    poles: [Pole; 2],
    fields: [Field; 2],
    /// How much more than usual it is pulled along the frets.
    lean: f32,
    /// What was heard of a string when a hand stopped it, on its way to
    /// nothing, and what of it is left after a sample.
    cut: ([f32; 2], f32),
    /// Samples more a finger stays on a node.
    node: f32,

    halve: Halve,
    /// What is under [`Make::above`] on either side, how fast that follows,
    /// and how much of it is taken away.
    thin: [f32; 2],
    thins: (f32, f32),
    awake: bool,
    quiet: f64,
    /// How loud it is now, falling like a needle: for the picture, for who is
    /// missed least, and for what pulls on the pitch.
    pub loud: f32,
    /// The mean of its square over the last periods.
    power: f32,
    /// The sum of them that is not in it yet.
    squares: f32,
    /// To finish every sample before the next is begun, whatever is
    /// [`apart`](Self::apart).
    #[cfg(test)]
    pub one_by_one: bool,
}

/// Whoever bows a string listens, and moves a finger until it is in tune: a
/// firm bow makes a string flat (McIntyre and Woodhouse 1979).
#[derive(Clone, Copy, Default)]
struct Ear {
    /// Periods that should have gone by, how many more each sample, and where
    /// that stood when it began to count.
    should: f64,
    each: f64,
    from: f64,
    /// Periods counted since.
    have: i32,
    /// Semitones it was flat by when last heard, and has moved by since.
    flat: f32,
    moved: f32,
}

impl Ear {
    /// The string has let go of the bow, which it does once a period.
    fn slip(&mut self) {
        let should = self.should - self.from;
        self.have += 1;
        if should < f64::from(LISTENS) && self.have > 0 {
            return;
        }
        // Only a note is listened to, and not a scrape: it has to be as flat
        // as it was the last time.
        let flat = 12.0 * (should / f64::from(self.have)).log2() as f32;
        if (flat - self.flat).abs() < 0.04 && flat.abs() < 0.5 {
            self.moved = (self.moved + 0.7 * flat).clamp(-0.6, 0.6);
            self.flat = 0.3 * flat;
        } else {
            self.flat = flat;
        }
        (self.from, self.have) = (self.should, 0);
    }
}

/// How many periods it takes to hear that a note is out of tune.
const LISTENS: u32 = 8;

/// Semitones a weight of `m` strings at `x` of the way along makes the first
/// partial flat by: the first `k` under pi with
/// `sin k = m k sin(k x) sin(k (1 - x))`.
fn flat_by(m: f32, x: f32) -> f32 {
    if m <= 0.0 {
        return 0.0;
    }
    let (m, x) = (f64::from(m), f64::from(x));
    let (mut lo, mut hi) = (0.01, std::f64::consts::PI);
    for _ in 0..40 {
        let k = 0.5 * (lo + hi);
        match k.sin() > m * k * (k * x).sin() * (k * (1.0 - x)).sin() {
            true => lo = k,
            false => hi = k,
        }
    }
    12.0 * (std::f64::consts::PI / lo).log2() as f32
}

impl Course {
    /// One that need never go below `lowest`, in semitones.
    pub fn new(rate: f64, seed: u32, lowest: f32) -> Self {
        Self::with(rate, seed, lowest, STRANDS)
    }

    /// The same, with room for no more than so many strands.
    pub fn with(rate: f64, seed: u32, lowest: f32, strands: usize) -> Self {
        let rate2 = if rate < TWICE_BELOW { 2.0 * rate } else { rate };
        // As `longest` will ask.
        let longest = (1.5 * rate2 / Self::hertz(lowest - 5.0)) as usize + 1;
        Course {
            path: Path::best(),
            waves: std::array::from_fn(|n| Wave::new(if n < strands { longest } else { 0 })),
            make: Make::default(),
            rate,
            damp: Damp::NONE,
            pitch: 60.0,
            held_at: 60.0,
            stopped: false,
            bent: 0.0,
            pulses: Default::default(),
            grip: Grip::default(),
            noise: Hiss(seed.wrapping_mul(0x9E37_79B9) | 1),
            hammer: Hammer::default(),
            hammer_at: Default::default(),
            hit: [1.0; STRANDS],
            bow: std::array::from_fn(|n| Bow::new(seed * 8 + n as u32 + 77)),
            bow_at: Default::default(),
            bow_place: 0.1,
            late: [0; STRANDS],
            speed: Ramp::default(),
            force: Ramp::default(),
            rough: 0.0,
            bowing: false,
            ear: Ear::default(),
            magnet: Default::default(),
            magnet_size: Ramp::default(),
            howl: Howl::default(),
            wall: Default::default(),
            wall_at: Default::default(),
            wall_place: 0.0,
            walled: false,
            close: false,
            bolt: Default::default(),
            bolt_at: Default::default(),
            bolted: (0.0, 0.0),
            hung: 0.0,
            pickup_at: Default::default(),
            poles: Default::default(),
            fields: Default::default(),
            lean: 1.0,
            cut: ([0.0; 2], 0.0),
            node: 0.0,
            halve: Halve::default(),
            thin: [0.0; 2],
            thins: (0.0, 0.0),
            awake: false,
            quiet: 0.0,
            loud: 0.0,
            power: 0.0,
            squares: 0.0,
            #[cfg(test)]
            one_by_one: false,
        }
    }

    /// Its samples a second, which may be twice what comes out.
    pub fn rate(&self) -> f64 {
        self.rate
    }

    pub fn make(&self) -> &Make {
        &self.make
    }

    /// How many of its waves are going.
    fn going(&self) -> usize {
        self.make.strands
    }

    /// Become another string, if this is one.
    pub fn become_like(&mut self, make: &Make) {
        if self.make == *make {
            return;
        }
        let rate = make.rate * if make.twice { 2.0 } else { 1.0 };
        let same = rate == self.rate && make.strands == self.make.strands;
        if make.above > 0.0 {
            let at = f64::from(make.above).min(0.2 * make.rate);
            let follows = 1.0 - (-std::f64::consts::TAU * at / make.rate).exp();
            self.thins = (follows as f32, 1.0 - make.thump.clamp(0.0, 1.0));
        }
        self.make = *make;
        self.rate = rate;
        self.fields = make
            .pickups
            .map(|p| Field::new(make.magnet, p.0, rate as f32));
        if !self.awake {
            return;
        }
        match same {
            true => {
                let (pitch, over) = (self.pitch, self.samples(0.005));
                let to = self.sounds() - self.ear.moved;
                self.refit(pitch, over);
                self.tune(to, over);
            }
            false => self.silence(),
        }
    }

    pub fn silence(&mut self) {
        self.awake = false;
        self.bowing = false;
        (self.loud, self.power, self.squares) = (0.0, 0.0, 0.0);
        self.hammer = Hammer::default();
        self.pulses = Default::default();
        self.magnet_size = Ramp::default();
        self.howl = Howl::default();
        self.walled = false;
        self.halve.past = [[0.0; 32]; 2];
        self.thin = [0.0; 2];
        self.poles = Default::default();
        self.cut.0 = [0.0; 2];
        (self.speed, self.force) = (Ramp::default(), Ramp::default());
    }

    pub fn awake(&self) -> bool {
        self.awake
    }

    pub fn bowing(&self) -> bool {
        self.bowing
    }

    /// A magnet or a loudspeaker is to go on pushing it.
    pub fn pushed(&self) -> bool {
        self.magnet_size.to != 0.0
    }

    /// A magnet or a loudspeaker pushes it, or is about to.
    pub fn driven(&self) -> bool {
        self.magnet_size.now != 0.0 || self.magnet_size.left > 0
    }

    fn samples(&self, seconds: f64) -> u32 {
        (seconds * self.rate) as u32 + 1
    }

    pub fn hertz(pitch: f32) -> f64 {
        440.0 * 2f64.powf((f64::from(pitch) - 69.0) / 12.0)
    }

    fn fit(&self, strand: usize, pitch: f32) -> Fit {
        let m = &self.make;
        let s = &m.strand[strand];
        let up = (pitch - m.open).max(-12.0);
        let pitch = (pitch + s.off + self.hung).min(127.0);
        let shorter = 2f32.powf(up / 12.0);
        // A shorter piece of the same string loses its highs as fast and its
        // lows a little faster, the more so under a finger.
        let held = if self.stopped { m.stopped } else { 1.0 };
        let ring = (m.ring * s.lasts * held / shorter.sqrt()).min(self.damp.ring);
        let high = (m.high * held).min(self.damp.high).min(ring);
        Wants {
            rate: self.rate,
            pitch: Self::hertz(pitch),
            stiff: f64::from(m.stiff * (1.0 + s.stiffer) * shorter * shorter).min(0.05),
            ring: f64::from(ring),
            high: f64::from(high),
            knee: if m.electric { KNEE } else { 0.0 },
            sections: m.sections,
        }
        .fit()
    }

    /// The longest delay a string may need: open, let down by a fourth, with a
    /// finger at the middle of it.
    fn longest(&self, strand: usize) -> f64 {
        let low = self.make.open.min(self.pitch) + self.make.strand[strand].off;
        let low = low - 5.0f32.max(self.make.slack);
        1.5 * self.rate / Self::hertz(low)
    }

    /// Wake it, at `pitch`, with nothing in it.
    fn begin(&mut self, pitch: f32, stopped: bool) {
        (self.pitch, self.stopped, self.held_at) = (pitch, stopped, pitch);
        for n in 0..self.going() {
            let fit = self.fit(n, pitch);
            let longest = self.longest(n);
            self.waves[n].begin(&fit, longest);
            self.wall[n] = Wall::default();
        }
        self.halve.past = [[0.0; 32]; 2];
        self.bent = 0.0;
        self.node = 0.0;
        self.grip = Grip::default();
        self.awake = true;
        self.quiet = 0.0;
        self.ear = Ear::default();
        self.place();
    }

    /// Where everything that touches it is, for the length it has now.
    fn place(&mut self) {
        let m = self.make;
        if self.howl.on() {
            self.howl.tune(self.waves[0].period().recip() as f32);
        }
        for n in 0..self.going() {
            let w = &self.waves[n];
            self.bow_at[n] = w.port(f64::from(self.bow_place));
            if self.walled {
                self.wall_at[n] = w.port(f64::from(self.wall_place));
            }
            if self.bolted.0 > 0.0 {
                self.bolt_at[n] = w.port(f64::from(self.bolted.1));
                let mass = self.bolted.0 * w.period() as f32 / 4.0;
                (self.bolt[n].mass, self.bolt[n].loss) = (mass, 0.003 * self.bolted.0);
            }
            if m.electric {
                // A pickup stays where it is when the string gets shorter.
                let whole = w.period() / (self.rate / Self::hertz(m.open + m.strand[n].off));
                for (k, (at, _)) in m.pickups.iter().enumerate() {
                    self.pickup_at[n][k] = w.port((f64::from(*at) / whole).min(0.96));
                }
            }
        }
    }

    /// Stop it at `pitch`, over `seconds`. A string at rest is only told.
    pub fn stop(&mut self, pitch: f32, stopped: bool, seconds: f64) {
        if !self.awake {
            self.begin(pitch, stopped);
            return;
        }
        (self.pitch, self.stopped, self.held_at) = (pitch, stopped, pitch);
        (self.ear.from, self.ear.have) = (self.ear.should, 0);
        let over = self.samples(seconds);
        for n in 0..self.going() {
            let fit = self.fit(n, pitch);
            self.waves[n].jump(&fit, over);
        }
        self.place();
        self.bent = 0.0;
    }

    /// Be stopped at `pitch`, where it has slid to: it is as long as that
    /// already, and a [`stop`](Self::stop) would move the middle of it under the
    /// bow and make that stumble.
    pub fn arrive(&mut self, pitch: f32, stopped: bool) {
        if !self.awake {
            return self.begin(pitch, stopped);
        }
        (self.pitch, self.stopped, self.held_at) = (pitch, stopped, pitch);
        let over = self.samples(0.005);
        self.refit(pitch, over);
        self.tune(pitch, over);
    }

    /// The same length, with other losses.
    fn refit(&mut self, pitch: f32, over: u32) {
        for n in 0..self.going() {
            let fit = self.fit(n, pitch);
            self.waves[n].settle(&fit, over);
        }
        self.bent = f32::NAN;
        self.place();
    }

    /// Lay a hand on it, or take it off.
    pub fn damp(&mut self, damp: Damp, seconds: f64) {
        if self.damp == damp {
            return;
        }
        self.damp = damp;
        if self.awake {
            let (over, to) = (self.samples(seconds), self.sounds() - self.ear.moved);
            self.refit(self.pitch, over);
            self.tune(to, over);
        }
    }

    pub fn damped(&self) -> Damp {
        self.damp
    }

    /// Sound at `to` semitones, wherever it is stopped, `over` samples of its
    /// own from now.
    pub fn tune(&mut self, to: f32, over: u32) {
        let by = to - self.pitch + self.ear.moved;
        // A fifth of a cent is not worth moving for.
        if !self.awake || (by - self.bent).abs() < 0.002 {
            return;
        }
        self.bent = by;
        self.ear.each = Self::hertz(to) / self.rate;
        let mut off_middle = false;
        for n in 0..self.going() {
            let f = Self::hertz(self.pitch + self.make.strand[n].off + self.hung + by);
            self.waves[n].tune(self.rate / f, over);
            off_middle |= self.waves[n].lopsided();
        }
        if off_middle {
            // It has slid a long way: that is where it is stopped now.
            self.stop_gently(self.pitch + by, self.stopped);
            self.bent = 0.0;
        }
        self.place();
    }

    fn stop_gently(&mut self, pitch: f32, stopped: bool) {
        (self.pitch, self.stopped) = (pitch, stopped);
        let over = self.samples(0.003);
        for n in 0..self.going() {
            let fit = self.fit(n, pitch);
            self.waves[n].jump(&fit, over);
        }
    }

    /// Semitones it is sharp by for swinging: a string that swings is longer,
    /// so it is tighter. `give` is for one whose mean square is a tenth, open at
    /// middle C.
    ///
    /// What counts is how steep the wave in it is, which for the same speed is
    /// as much more as the waves go slower: sixteen times as many cents on the
    /// low E of a guitar as on the high one. Measured there, 15 and 1.
    pub fn pulled(&self, give: f32) -> f32 {
        if !self.make.electric {
            return give * (self.loud * self.loud).min(1.5);
        }
        let slow = 2f32.powf((60.0 - self.make.open) / 6.0).min(40.0);
        let sharp = give * 10.0 * self.power * slow;
        // Nobody pulls a string so far that it is half a tone out.
        sharp / (1.0 + 2.0 * sharp)
    }

    /// Semitones it sounds at.
    pub fn sounds(&self) -> f32 {
        self.pitch + self.bent
    }

    /// Where a hand stopped it, however far it has been bent from there.
    pub fn held_at(&self) -> f32 {
        self.held_at
    }

    /// Seconds of hand on it before a new note can be plucked.
    fn grip(&mut self, keep: f32) -> f32 {
        if !self.awake || self.loud < 10.0 * SILENT || keep >= 1.0 {
            return 0.0;
        }
        let period = self.waves[0].period() as f32;
        let soft = ((0.0015 * self.rate) as f32).min(period);
        self.grip = Grip {
            t: 0.0,
            soft,
            until: soft + period,
            keep,
        };
        soft
    }

    fn wake(&mut self) {
        if !self.awake {
            let (pitch, stopped, at) = (self.pitch, self.stopped, self.held_at);
            self.begin(pitch, stopped);
            self.held_at = at;
        }
        self.quiet = 0.0;
    }

    fn pulse(&mut self, strand: usize, p: Pulse) {
        let two = &mut self.pulses[strand];
        let free = !two[0].on();
        two[usize::from(!free)] = p.round(self.waves[strand].period() as f32);
    }

    /// Pluck it: pulled aside by `size` at `at` of the way along and let go
    /// within `corner` seconds. `keep` is how much of what was ringing goes on.
    pub fn pluck(&mut self, size: f32, at: f32, corner: f32, hiss: f32, keep: f32) {
        self.wake();
        if self.make.electric {
            return self.let_go(size, at.clamp(0.004, 0.996), corner, hiss, keep);
        }
        let wait = self.grip(keep);
        let at = at.clamp(0.004, 0.996);
        for n in 0..self.going() {
            let period = self.waves[n].period() as f32;
            let share = self.make.strand[n].share;
            let corner = (corner * self.rate as f32).min(0.45 * period);
            let gap = (1.0 - at) * period;
            self.pulse(n, Pulse::pluck(size * share, corner, gap, hiss).after(wait));
            if self.walled {
                // The wave is put in at the bridge and is whole after it has
                // been round once, with the corner on its way through here.
                let x = self.wall_place;
                let aside = x.min(at) * (1.0 - x.max(at)) - (0.5 * x).min(at);
                let whole = period + wait + 0.5 * corner;
                self.wall[n].will_be(size * share * period * aside, whole);
            }
        }
    }

    /// The next pluck goes `by` times as much along the frets as it would.
    pub fn lean(&mut self, by: f32) {
        self.lean = by;
    }

    /// The same for a string over a pickup: it is at rest while it is held, so
    /// it can be let go all at once without a sound, and what is heard first is
    /// the corner coming by. (At a bridge, the pull of the hand would be heard.)
    fn let_go(&mut self, size: f32, at: f32, corner: f32, hiss: f32, keep: f32) {
        if keep < 1.0 {
            // The hand that plucks it stops it first.
            let was = self.heard();
            let left = (-1.0 / (0.000_6 * self.rate)).exp() as f32;
            let [l, r] = self.cut.0;
            self.cut = ([l + (1.0 - keep) * was[0], r + (1.0 - keep) * was[1]], left);
        }
        let mut aside = [0.0; 2];
        self.power *= keep * keep;
        for n in 0..self.going() {
            let w = &mut self.waves[n];
            let period = w.period() as f32;
            let strand = &self.make.strand[n];
            let share = match self.make.sideways && n == 1 {
                true => strand.share * self.lean,
                false => strand.share,
            };
            self.power += at * (1.0 - at) * (size * share).powi(2);
            let corner = (corner * self.rate as f32).min(0.45 * period);
            let held = Held::new(size * share, at, corner, hiss, period);
            w.let_go(held, keep, &mut self.noise);
            for (a, p) in aside.iter_mut().zip(&self.pickup_at[n]) {
                let out = 0.5 * (strand.heard[0] + strand.heard[1]);
                *a += out * held.aside(w.from_bridge(p));
            }
            if self.walled {
                let x = 0.5 * self.wall_place * period;
                self.wall[n].will_be(held.aside(x), 0.0);
            }
        }
        for ((p, a), f) in self.poles.iter_mut().zip(aside).zip(&self.fields) {
            p.held(a, f);
        }
    }

    /// What the pickups hear of it now.
    fn heard(&self) -> [f32; 2] {
        let mut out = [0.0; 2];
        for (w, (at, s)) in self.waves[..self.going()]
            .iter()
            .zip(self.pickup_at.iter().zip(&self.make.strand))
        {
            for (p, (_, level)) in at.iter().zip(&self.make.pickups) {
                // Towards the magnet is up.
                let y = -level * w.feel(p);
                out[0] += s.heard[0] * y;
                out[1] += s.heard[1] * y;
            }
        }
        out
    }

    /// Move an end of it: a finger coming down on it or leaving it, a tangent.
    /// `depth` is how far, in periods times velocity as a pluck's is: what is
    /// heard of it then does not hang on how quick it was, but for the highs.
    pub fn press(&mut self, depth: f32, seconds: f32, hiss: f32) {
        self.wake();
        for n in 0..self.going() {
            let share = self.make.strand[n].share;
            let period = self.waves[n].period() as f32;
            let width = (seconds * self.rate as f32).min(0.35 * period).max(5.0);
            // What is under one hump; a long string is not moved as far for its
            // length as a short one.
            let long = (period / self.rate as f32 * 260.0).max(0.1);
            let size = depth * share * period / (HUMP * width * long.sqrt());
            // It has the length of the string to go before the bridge hears it.
            // Without that every string of a chord arrives at the same moment.
            self.pulse(n, Pulse::push(size, width, hiss).after(0.5 * period));
        }
    }

    /// Throw something at it, at `at` of the way along, that weighs `weight`
    /// times what the whole course does.
    pub fn strike(&mut self, speed: f32, weight: f32, contact: f32, power: f32, at: f32) {
        self.strike_some(speed, weight, contact, power, at, [1.0; STRANDS]);
    }

    /// The same, with a hammer that gives each strand `hit` of itself.
    pub fn strike_some(
        &mut self,
        speed: f32,
        weight: f32,
        contact: f32,
        power: f32,
        at: f32,
        hit: [f32; STRANDS],
    ) {
        self.hit = hit;
        self.wake();
        // So near an end of so short a string that there is nothing to push.
        let least = (3.0 / self.waves[0].period() as f32).min(0.5);
        for n in 0..self.going() {
            self.hammer_at[n] = self.waves[n].port(f64::from(at.clamp(least, 0.99)));
        }
        let mass = weight * self.waves[0].period() as f32 / 4.0;
        self.hammer = Hammer::new(speed, mass, contact * self.rate as f32, 0.5, power);
    }

    /// Whether something thrown at it is still there.
    pub fn struck(&self) -> bool {
        self.hammer.on()
    }

    /// Put a bow on it, at `at` of the way along.
    pub fn bow(&mut self, at: f32) {
        self.wake();
        if !self.bowing {
            self.bowing = true;
            self.ear = Ear {
                have: -1,
                each: Self::hertz(self.sounds()) / self.rate,
                ..Ear::default()
            };
            self.force = Ramp::at(0.0);
        }
        self.bow_place = at;
        self.place();
    }

    /// Start the corner going round that a bow moving at `speed` keeps going.
    /// A player learns to have it there at once: the string is let go from
    /// under the bow at the right moment (Guettler 2002). Several players are
    /// up to `apart` seconds apart. How many seconds until the first of them
    /// is there; until then the bow is kept off the string.
    pub fn catch(&mut self, speed: f32, keep: f32, apart: f32) -> f32 {
        self.wake();
        let wait = self.grip(keep);
        let rate = self.rate as f32;
        let mut first = f32::MAX;
        for n in 0..self.going() {
            let period = self.waves[n].period() as f32;
            let size = speed / (2.0 * self.bow_place);
            let corner = (0.04 * period).max(0.000_12 * rate);
            let late = wait
                + match self.going() {
                    1 => 0.0,
                    _ => apart * rate * self.noise.draw().abs(),
                };
            self.pulse(n, Pulse::saw(size, corner, period).after(late));
            let on = late + 1.02 * period;
            self.late[n] = on as u32;
            first = first.min(on);
        }
        first / rate
    }

    pub fn bow_place(&self) -> f32 {
        self.bow_place
    }

    pub fn lift_bow(&mut self) {
        self.bowing = false;
    }

    /// Drive it with an electromagnet, or stop.
    pub fn drive(&mut self, size: f32, seconds: f64) {
        self.wake();
        let over = self.samples(seconds);
        self.magnet_size.go(size, over);
    }

    /// Let a loudspeaker push it at one of its partials, by `size` at the most and
    /// until it swings `most`, or stop.
    pub fn howl(&mut self, partial: f32, size: f32, most: f32, seconds: f64) {
        if size > 0.0 {
            self.howl.partial = partial;
            self.howl.most = most;
            // Where that partial swings furthest.
            self.bow_place = 0.5 / partial;
        }
        self.drive(size, seconds);
        self.place();
    }

    /// Something for it to knock against, at `at` of the way along, `gap` away
    /// in periods of the open string.
    pub fn wall(&mut self, at: f32, gap: f32, hard: f32, dull: f32) {
        self.wall_place = at;
        self.walled = true;
        let period = (self.rate / Self::hertz(self.make.open)) as f32;
        for n in 0..self.going() {
            let w = &mut self.wall[n];
            w.set(gap * period, hard, dull);
            w.drift = 0.125 / period;
        }
        if self.awake {
            self.place();
        }
    }

    /// The same for frets that the string is only to rattle against: what of
    /// it swings along them never gets there.
    pub fn frets(&mut self, at: f32, gap: f32, hard: f32, dull: f32) {
        self.wall(at, gap, hard, dull);
        if self.make.sideways {
            self.wall[1].set(f32::MAX, 0.0, 0.0);
        }
    }

    /// Where the string is over what it may knock against, in samples times
    /// velocity.
    pub fn aside(&self) -> f32 {
        self.wall[0].is_at()
    }

    /// Fix something to it that weighs `weight` times what the string does.
    ///
    /// What weighs a string down makes it flat; it is tuned up again by as
    /// much, so that its first partial is the note and the others are not.
    pub fn bolt(&mut self, weight: f32, at: f32) {
        let at = if weight > 0.0 { at } else { 0.0 };
        if self.bolted != (weight, at) {
            self.bolted = (weight, at);
            self.hung = flat_by(weight, at);
            if self.awake {
                self.stop_gently(self.pitch, self.stopped);
                self.place();
            }
        }
    }

    pub fn no_wall(&mut self) {
        if std::mem::take(&mut self.walled) {
            self.wall = Default::default();
        }
    }

    /// Rest a finger on the node at `at` of the way along.
    pub fn node(&mut self, at: f32, depth: f32, seconds: f32) {
        self.wake();
        for n in 0..self.going() {
            self.waves[n].finger_at(f64::from(at), depth);
        }
        self.node = seconds * self.rate as f32;
    }

    /// Take the finger off the node, if one is resting there.
    pub fn lift_node(&mut self) {
        if self.awake && self.node > 0.0 {
            self.node = 0.0;
            for n in 0..self.going() {
                self.waves[n].finger_at(0.5, 0.0);
            }
        }
    }

    /// The next samples of it, added to `out`.
    pub fn render(&mut self, out: [&mut [f32]; 2]) {
        // What is in there is many short sums one after another, and there is
        // more of them to be had side by side where there are eight.
        #[inline(always)]
        fn work<E: Eight>(course: &mut Course, out: [&mut [f32]; 2]) {
            course.go_on(out);
        }
        if self.awake {
            let (path, course) = (self.path, self);
            on_path!(path, work(course: &mut Course, out: [&mut [f32]; 2]));
        }
    }

    #[inline(always)]
    fn go_on(&mut self, out: [&mut [f32]; 2]) {
        let n = out[0].len();
        let twice = self.make.twice;
        let long = if twice { 2 * n } else { n };
        let mut heard: Heard = [[0.0; 2 * TICK + CHUNK]; 2];
        if self.walled {
            // It is never further aside than its speed for as long as a wave
            // takes to the nearer end and back, or a little longer where what
            // makes it stiff is.
            let far = self.loud * self.wall_place.min(1.3 * (1.0 - self.wall_place));
            let near = self.wall[0].gap * (Self::hertz(self.make.open) / self.rate) as f32;
            let waits = self.wall[..self.going()].iter().any(|w| !w.clear());
            let was = self.close;
            self.close = waits || far > near * if was { 0.4 } else { 0.9 };
            if self.close && !was {
                self.wall.iter_mut().for_each(Wall::lost);
            }
        } else {
            self.close = false;
        }
        let mut at = 0;
        let mut peak = 0.0f32;
        while at < long {
            let mut k = long - at;
            for (w, pickups) in self.waves[..self.going()].iter().zip(&self.pickup_at) {
                k = k.min(w.at_once());
                if self.make.electric {
                    // A pickup hears what is still to come to the bridge.
                    k = k.min(w.clear(&pickups[0])).min(w.clear(&pickups[1]));
                }
            }
            let p = match self.touched() {
                false => self.free_by(k, at, &mut heard),
                true => {
                    k = k.min(self.untouched());
                    match k {
                        0 => {
                            k = 1;
                            self.contacts();
                            self.free_by(k, at, &mut heard)
                        }
                        1..=8 => self.held::<8>(k, at, &mut heard),
                        9..=32 => self.held::<32>(k, at, &mut heard),
                        _ => self.held::<CHUNK>(k, at, &mut heard),
                    }
                }
            };
            peak = peak.max(p);
            at += k;
        }
        if self.make.above > 0.0 && !twice {
            let (follows, takes) = self.thins;
            for (side, low) in heard.iter_mut().zip(&mut self.thin) {
                for x in &mut side[..n] {
                    *low += follows * (*x - *low);
                    *x -= takes * *low;
                }
                if low.abs() < 1e-20 {
                    *low = 0.0;
                }
            }
        }
        let [l, r] = out;
        for (side, out) in [l, r].into_iter().enumerate() {
            match twice {
                true => self.halve.run(side, &heard[side][..long], out),
                false => out.iter_mut().zip(&heard[side]).for_each(|(y, x)| *y += x),
            }
        }
        self.age(long, peak);
    }

    /// Everything that is counted in time.
    fn age(&mut self, long: usize, peak: f32) {
        let fall = 1.0 - 3.0 * long as f32 / (0.1 * self.rate) as f32;
        self.loud = peak.max(self.loud * fall.max(0.0));
        let part = (long as f32 / (2.0 * self.waves[0].period() as f32)).min(1.0);
        self.power += part * (std::mem::take(&mut self.squares) / long as f32 - self.power);
        if self.node > 0.0 {
            self.node -= long as f32;
            if self.node <= 0.0 {
                for w in &mut self.waves {
                    w.finger_at(0.5, 0.0);
                }
            }
        }
        let still = peak < SILENT
            && !self.bowing
            && !self.hammer.on()
            && self.magnet_size.now == 0.0
            && self.magnet_size.left == 0
            && !self.pulses.iter().flatten().any(Pulse::on);
        match still {
            true => self.quiet += long as f64,
            false => self.quiet = 0.0,
        }
        if self.quiet > 1.2 * self.waves[0].period() + 64.0 {
            self.silence();
        }
    }

    #[inline(always)]
    fn touched(&self) -> bool {
        self.bowing || self.hammer.on() || self.close || self.bolted.0 > 0.0 || self.driven()
    }

    /// How many samples may go by before what touches it comes to the nut.
    #[inline(always)]
    fn untouched(&self) -> usize {
        let mut k = CHUNK;
        for (i, w) in self.waves[..self.going()].iter().enumerate() {
            let mut far = &self.bow_at[i];
            if self.hammer.on() && self.hammer_at[i].beyond(far) {
                far = &self.hammer_at[i];
            }
            if self.close && self.wall_at[i].beyond(far) {
                far = &self.wall_at[i];
            }
            if self.bolted.0 > 0.0 && self.bolt_at[i].beyond(far) {
                far = &self.bolt_at[i];
            }
            k = k.min(w.untouched(far));
        }
        k
    }

    /// How many samples of what touches it may be worked out before anything is
    /// done at the bridge or heard by a pickup, for it all to be as if each
    /// sample had been finished before the next was begun.
    ///
    /// All of the string goes past everything there is, one after another. So it
    /// is enough if nothing that goes past the bridge, or past a pickup, comes to
    /// where it is touched any later within that time.
    fn apart(&self) -> usize {
        #[cfg(test)]
        if self.one_by_one {
            return 1;
        }
        let mut k = CHUNK;
        for (i, w) in self.waves[..self.going()].iter().enumerate() {
            let touches = [
                Some(&self.bow_at[i]).filter(|_| self.bowing || self.driven()),
                Some(&self.hammer_at[i]).filter(|_| self.hammer.on()),
                Some(&self.wall_at[i]).filter(|_| self.close),
                Some(&self.bolt_at[i]).filter(|_| self.bolted.0 > 0.0),
            ];
            for p in touches.into_iter().flatten() {
                k = k.min(p.after(w.bridge));
                for pickup in self.pickups(i) {
                    k = k.min(p.after_all_of(pickup));
                }
            }
        }
        if self.hears_at_bridge() {
            k = 1;
        }
        k
    }

    /// Where the pickups that are heard are, for one of the waves.
    fn pickups(&self, wave: usize) -> impl Iterator<Item = &Port> {
        let all = self.pickup_at[wave].iter().zip(&self.make.pickups);
        all.filter(|(_, (_, level))| self.make.electric && *level != 0.0)
            .map(|(p, _)| p)
    }

    /// Whether what a pickup hears of what is on its way to the bridge is as good
    /// as at it.
    fn hears_at_bridge(&self) -> bool {
        let waves = self.waves[..self.going()].iter().enumerate();
        let mut at = waves.flat_map(|(i, w)| self.pickups(i).map(move |p| (w, p)));
        at.any(|(w, p)| w.is_at_bridge(p))
    }

    /// The next `k` samples with something touching the string, to `at` of
    /// `heard` and after it; how loud it was. What goes by at the nut can be had
    /// all at once as ever.
    #[inline(always)]
    fn held<const K: usize>(&mut self, k: usize, at: usize, heard: &mut Heard) -> f32 {
        let n = self.going();
        let pulsing = self.pulses[..n].iter().flatten().any(Pulse::on);
        let mut more = [[0.0f32; 2 * CHUNK]; STRANDS];
        for (i, more) in more[..n].iter_mut().enumerate() {
            self.waves[i].ahead::<K>(k);
            if pulsing {
                for p in &mut self.pulses[i] {
                    p.add(&mut more[..k], &mut self.noise);
                }
            }
        }
        let most = self.apart();
        let mut tops = [0.0f32; 8];
        let mut done = 0;
        let [l, r] = heard;
        while done < k {
            let some = most.min(k - done);
            let to = [&mut l[at + done..], &mut r[at + done..]];
            match some {
                0..=1 => self.past::<1>(some, done, &more, to, &mut tops),
                2..=4 => self.past::<4>(some, done, &more, to, &mut tops),
                5..=8 => self.past::<8>(some, done, &more, to, &mut tops),
                _ => self.past::<K>(some, done, &more, to, &mut tops),
            }
            done += some;
        }
        tops.into_iter().fold(0.0, f32::max)
    }

    /// `k` of those samples, no more than are [`apart`](Self::apart): first what
    /// touches it, then the bridge, then what is heard. `more` is what is put in
    /// at the bridge, `from` on, and `tops` the loudest there was.
    #[inline(always)]
    fn past<const K: usize>(
        &mut self,
        k: usize,
        from: usize,
        more: &[[f32; 2 * CHUNK]; STRANDS],
        [l, r]: [&mut [f32]; 2],
        tops: &mut [f32; 8],
    ) {
        let (Some(l), Some(r)) = (l.first_chunk_mut::<K>(), r.first_chunk_mut::<K>()) else {
            return;
        };
        (*l, *r) = ([0.0; K], [0.0; K]);
        let n = self.going();
        self.contacts();
        if K > 1 {
            for _ in 1..k {
                self.waves[..n].iter_mut().for_each(Wave::step);
                self.contacts();
            }
            self.waves[..n].iter_mut().for_each(|w| w.back(k - 1));
        }
        let mut grips = [1.0f32; K];
        if self.grip.until > 0.0 {
            for grip in &mut grips[..k] {
                if self.grip.until > 0.0 {
                    *grip = self.grip.next();
                }
            }
        }
        let electric = self.make.electric;
        let mut x = [[0.0f32; K]; STRANDS];
        let mut all = [0.0f32; K];
        for (i, x) in x[..n].iter_mut().enumerate() {
            *x = self.waves[i].arriving();
            let more = more[i][from..].iter();
            for (j, ((x, grip), more)) in x.iter_mut().zip(&grips).zip(more).enumerate() {
                *x = if j < k { *x * grip + more } else { 0.0 };
            }
            louder(tops, x);
            all.iter_mut().zip(&*x).for_each(|(all, x)| *all += x);
            if !electric {
                let [a, b] = self.make.strand[i].heard;
                for ((l, r), y) in l.iter_mut().zip(r.iter_mut()).zip(&*x) {
                    *l += a * y;
                    *r += b * y;
                }
            }
        }
        let join = if n > 1 { self.make.join } else { 0.0 };
        let mut near = [[[0.0f32; K]; 2]; STRANDS];
        if electric {
            // One after another, as they come.
            for j in 0..k {
                for x in &x[..n] {
                    self.squares += x[j] * x[j];
                }
            }
            self.nearer(&mut near);
        }
        for (w, x) in self.waves[..n].iter_mut().zip(&mut x) {
            x.iter_mut().zip(&all).for_each(|(x, all)| *x -= all * join);
            w.leaving(x, k);
        }
        if electric {
            if self.hears_at_bridge() {
                self.nearer(&mut near);
            }
            self.hear::<K>([l, r], k, &near);
            for (l, r) in l[..k].iter_mut().zip(r.iter_mut()) {
                self.cut(std::slice::from_mut(l), std::slice::from_mut(r));
            }
        }
        self.waves[..n].iter_mut().for_each(|w| w.on(k));
    }

    /// What is touching the string pushes it, for the sample to come.
    #[inline(always)]
    fn contacts(&mut self) {
        let n = self.going();
        if self.hammer.on() {
            let (mut v, mut give, mut all) = (0.0, 0.0, 0.0);
            let hit = self.hit;
            for ((w, p), hit) in self.waves[..n].iter().zip(&self.hammer_at).zip(hit) {
                v += hit * w.feel(p);
                give += hit * p.give;
                all += hit;
            }
            let each = 1.0 / all.max(0.05);
            let f = self.hammer.push(v * each, give * each);
            for ((w, p), hit) in self.waves[..n].iter_mut().zip(&self.hammer_at).zip(hit) {
                w.touch(p, hit * f);
            }
        }
        if self.bowing {
            let (speed, force) = (self.speed.step(), self.force.step());
            self.ear.should += self.ear.each;
            let b = Bowing {
                speed,
                force,
                rough: self.rough,
                slow: (18.0 * self.ear.each as f32).min(1.0),
            };
            for (k, w) in self.waves[..n].iter_mut().enumerate() {
                if self.late[k] > 0 {
                    self.late[k] -= 1;
                    continue;
                }
                let p = &self.bow_at[k];
                let was = self.bow[k].holds();
                let f = self.bow[k].push(w.feel(p), p.give, &b);
                w.touch(p, f);
                if k == 0 && was && !self.bow[0].holds() {
                    self.ear.slip();
                }
            }
        }
        let size = self.magnet_size.step();
        if size != 0.0 {
            let g = (6.0 * self.waves[0].period() as f32).recip() * 12.0;
            for (k, w) in self.waves[..n].iter_mut().enumerate() {
                let p = &self.bow_at[k];
                let f = match self.howl.on() {
                    // One plane of it: two a little apart would beat for ever.
                    true if k > 0 => 0.0,
                    true => self.howl.push(w.feel(p), size),
                    false => self.magnet[k].push(w.feel(p), size, g.min(1.0)),
                };
                w.touch(p, f);
            }
        }
        if self.bolted.0 > 0.0 {
            for (k, w) in self.waves[..n].iter_mut().enumerate() {
                let p = &self.bolt_at[k];
                let f = self.bolt[k].push(w.feel(p), p.give);
                w.touch(p, f);
            }
        }
        if self.close {
            for (k, w) in self.waves[..n].iter_mut().enumerate() {
                let p = &self.wall_at[k];
                let f = self.wall[k].push(w.feel(p), p.give);
                w.touch(p, f);
            }
        }
    }

    /// The next `k` samples with nothing touching the string, to `at` of `heard`
    /// and after it. How loud it was.
    #[inline(always)]
    fn free_by(&mut self, k: usize, at: usize, heard: &mut Heard) -> f32 {
        let [l, r] = heard;
        match k {
            0..=8 => self.free::<8>(k, [&mut l[at..], &mut r[at..]]),
            9..=16 => self.free::<16>(k, [&mut l[at..], &mut r[at..]]),
            17..=32 => self.free::<32>(k, [&mut l[at..], &mut r[at..]]),
            _ => self.free::<CHUNK>(k, [&mut l[at..], &mut r[at..]]),
        }
    }

    /// The bridge, and round again. All is done to `K` samples, however few of
    /// them there are, for a processor is quicker with a number of them that it
    /// need not count; what comes after the `k`th is nothing, or is not looked
    /// at.
    #[inline(always)]
    fn free<const K: usize>(&mut self, k: usize, [l, r]: [&mut [f32]; 2]) -> f32 {
        let (Some(l), Some(r)) = (l.first_chunk_mut::<K>(), r.first_chunk_mut::<K>()) else {
            return 0.0;
        };
        (*l, *r) = ([0.0; K], [0.0; K]);
        let n = self.going();
        let m = &self.make;
        let mut x = [[0.0f32; K]; STRANDS];
        let mut tops = [0.0f32; 8];
        for i in 0..n {
            let x = &mut x[i];
            let w = &mut self.waves[i];
            *x = w.arriving();
            if k < K {
                for (j, x) in x.iter_mut().enumerate() {
                    *x = if j < k { *x } else { 0.0 };
                }
            }
            let strand = &m.strand[i];
            if self.grip.until > 0.0 {
                let g = self.grip;
                for (j, x) in x[..k].iter_mut().enumerate() {
                    *x *= g.lets(g.t + j as f32);
                }
            }
            for p in &mut self.pulses[i] {
                p.add(&mut x[..k], &mut self.noise);
            }
            louder(&mut tops, x);
            if m.electric {
                let mut sum = [0.0f32; 8];
                for x in x.as_chunks::<8>().0 {
                    sum.iter_mut().zip(x).for_each(|(s, x)| *s += x * x);
                }
                self.squares += sum.iter().sum::<f32>();
                continue;
            }
            let mut y = *x;
            w.fade(&mut y[..k]);
            let [a, b] = strand.heard;
            for ((l, r), y) in l.iter_mut().zip(r.iter_mut()).zip(y) {
                *l += a * y;
                *r += b * y;
            }
        }
        if self.grip.until > 0.0 {
            self.grip.t += k as f32;
            if self.grip.t >= self.grip.until {
                self.grip.until = 0.0;
            }
        }
        if n > 1 && m.join > 0.0 {
            let mut all = [0.0f32; K];
            for x in &x[..n] {
                all.iter_mut().zip(x).for_each(|(a, x)| *a += x);
            }
            for x in &mut x[..n] {
                x.iter_mut().zip(&all).for_each(|(x, a)| *x -= m.join * a);
            }
        }
        for (w, x) in self.waves[..n].iter_mut().zip(&x) {
            w.leaving(x, k);
        }
        if self.make.electric {
            let mut near = [[[0.0f32; K]; 2]; STRANDS];
            self.nearer(&mut near);
            self.hear::<K>([l, r], k, &near);
            self.cut(&mut l[..k], &mut r[..k]);
        }
        Wave::go_together::<K>(&mut self.waves[..n], k);
        tops.into_iter().fold(0.0, f32::max)
    }

    /// What the pickups hear of the string on its way to the bridge.
    #[inline(always)]
    fn nearer<const K: usize>(&self, near: &mut [[[f32; K]; 2]; STRANDS]) {
        for (i, near) in near[..self.going()].iter_mut().enumerate() {
            let pickups = self.pickup_at[i].iter().zip(&self.make.pickups);
            for (near, (p, (_, level))) in near.iter_mut().zip(pickups) {
                if *level != 0.0 {
                    *near = self.waves[i].nearer(p);
                }
            }
        }
    }

    /// What the pickups hear of it over the next `k` samples, added to `l` and
    /// `r`: what is on its way to the bridge is in `near`.
    #[inline(always)]
    fn hear<const K: usize>(
        &mut self,
        [l, r]: [&mut [f32; K]; 2],
        k: usize,
        near: &[[[f32; K]; 2]; STRANDS],
    ) {
        let n = self.going();
        let m = &self.make;
        for (c, (_, level)) in m.pickups.iter().enumerate() {
            if *level == 0.0 {
                continue;
            }
            let field = &self.fields[c];
            let mut v = [[0.0f32; K]; STRANDS];
            for (i, v) in v[..n].iter_mut().enumerate() {
                // Towards the magnet is up.
                *v = self.waves[i].hear(&self.pickup_at[i][c], -level, &near[i][c]);
            }
            let mut all = [1.0f32; K];
            if !field.even() {
                all = [0.0; K];
                for (v, strand) in v[..n].iter().zip(&m.strand) {
                    let [a, b] = strand.heard;
                    let part = 0.5 * (a + b) / level;
                    all.iter_mut().zip(v).for_each(|(a, v)| *a += part * v);
                }
                self.poles[c].hear(&mut all, k, field);
            }
            for (v, strand) in v[..n].iter().zip(&m.strand) {
                let [a, b] = strand.heard;
                for (((l, r), v), g) in l.iter_mut().zip(r.iter_mut()).zip(v).zip(&all) {
                    *l += a * v * g;
                    *r += b * v * g;
                }
            }
        }
    }

    /// Add what is left of what was heard when a hand stopped it.
    #[inline(always)]
    fn cut(&mut self, l: &mut [f32], r: &mut [f32]) {
        if self.cut.0 == [0.0; 2] {
            return;
        }
        let (cut, left) = &mut self.cut;
        for (l, r) in l.iter_mut().zip(r.iter_mut()) {
            *l += cut[0];
            *r += cut[1];
            cut.iter_mut().for_each(|c| *c *= *left);
        }
        if cut[0].abs() + cut[1].abs() < 1e-7 {
            *cut = [0.0; 2];
        }
    }
}

/// The loudest of all so far, eight side by side if there are so many.
#[inline(always)]
fn louder<const K: usize>(tops: &mut [f32; 8], x: &[f32; K]) {
    let more = |top: f32, x: &f32| if x.abs() > top { x.abs() } else { top };
    if K < 8 {
        tops[0] = x.iter().fold(tops[0], more);
        return;
    }
    for x in x.as_chunks::<8>().0 {
        for (top, x) in tops.iter_mut().zip(x) {
            *top = more(*top, x);
        }
    }
}
