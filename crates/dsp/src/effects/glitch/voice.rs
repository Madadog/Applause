//! **One slice, sounding.**
//!
//! Everything a slice can be is a head going over [what was played](super::past)
//! in *pieces*: backwards for a reverse, over the same bit again and again for
//! a repeat, more and more slowly for a tape that is stopped. What is done to
//! the sound rather than to the tape (crushing it, sweeping it) comes after.
//!
//! # Nothing clicks, and nothing on the beat is dulled
//!
//! A slice is faded in *before* it begins and is all there on the beat, so a
//! drum struck on the beat keeps its edge. It can be, because where it will
//! begin is known: [`begin`](Voice::begin) is told how many samples before that
//! it is, and the head starts that much further back on the tape, coming up to
//! the place at the speed it will leave it. A head that will go backwards
//! spends the fade slowing down and turning. The same goes for every piece
//! within a slice. So nothing here has to look ahead, and there is no latency.
//!
//! # Places
//!
//! A head is `z` frames along the slice as it would be if nothing were done to
//! it: 0 is its first frame and −1 the last of the one before. Turned round as
//! a whole (*reverse all*), the slice is read from its end: the same `z`
//! counted the other way.

mod fx;

use self::fx::{Crush, Pass, Ring, Svf};
use super::past::Past;
use super::treat::Kind;
use crate::effects::common::ease;

pub(super) use self::fx::{corner, tone_hz, Tone};

/// Samples between one look at a moving speed or filter and the next.
const EVERY: i64 = 16;
/// How slow a tape is before it begins to fall silent.
const SLOW: f32 = 0.12;

/// How a slice is set, once: a knob turned while it sounds is for the next.
#[derive(Clone, Copy, Debug)]
pub(super) struct Set {
    pub kind: Kind,
    /// From 0 to 1.
    pub amount: f32,
    pub flip: bool,
    /// The tape that is being held, if any: its first frame and its length.
    pub held: Option<(i64, i64)>,
    /// Samples the slice is long.
    pub len: i64,
    /// Samples a fade takes.
    pub smooth: i64,
    pub start: f32,
    /// How much faster everything is played.
    pub speed: f64,
    pub fade_in: f32,
    pub fade_out: f32,
    pub curve: f32,
    pub length: f32,
    pub pan: f32,
    pub repeats: f32,
    pub pace: f32,
    pub repeat_pitch: f32,
    pub repeat_fade: f32,
    pub tape_curve: f32,
    pub spin: f32,
    pub interval: f32,
    pub intervals: usize,
    pub gates: f32,
    pub duty: f32,
    pub bits: f32,
    pub rate: f32,
    pub filter: usize,
    pub filter_freq: f32,
    pub sweep: f32,
    pub resonance: f32,
    pub comb: f32,
    pub comb_feedback: f32,
    pub pan_width: f32,
    pub reach: f32,
}

impl Set {
    /// Whether it is what is coming in, and nothing else.
    pub fn is_plain(&self) -> bool {
        self.kind == Kind::Nothing && !self.flip && self.held.is_none()
    }
}

/// A stretch of a slice in which the head goes one way.
#[derive(Clone, Copy, Debug)]
struct Piece {
    /// Samples into the slice.
    at: i64,
    long: i64,
    z: f64,
    speed: f64,
    gain: f32,
}

#[derive(Clone, Copy, Debug)]
struct Head {
    z: f64,
    speed: f64,
    /// What the speed grows by each sample.
    bend: f64,
    gain: f32,
}

const WHOLE: Piece = Piece {
    at: 0,
    long: 1,
    z: 0.0,
    speed: 1.0,
    gain: 1.0,
};

const STILL: Head = Head {
    z: 0.0,
    speed: 1.0,
    bend: 0.0,
    gain: 1.0,
};

/// What the interval of a jump of `by` (−1 to 1) is, in semitones.
pub fn interval(by: f32, range: f32, among: usize) -> f32 {
    /// Within an octave, for fourths and fifths.
    const OPEN: [f32; 4] = [0.0, 5.0, 7.0, 12.0];
    let want = (by * range).abs();
    let near = match among {
        0 => want,
        1 => want.round().max(1.0),
        3 => 12.0 * (want / 12.0).round().max(1.0),
        _ => {
            let octaves = (want / 12.0).floor();
            let rest = want - 12.0 * octaves;
            let off = |a: &&f32| (**a - rest).abs();
            let near = OPEN.iter().min_by(|a, b| off(a).total_cmp(&off(b)));
            (12.0 * octaves + near.copied().unwrap_or(0.0)).max(5.0)
        }
    };
    match by {
        b if b == 0.0 => 0.0,
        b => near * b.signum(),
    }
}

/// Where the `n`th of `count` repeats begins, from 0 to 1, at a pace that ends
/// 16 times as fast (1) or as slow (−1) as it began.
pub fn repeat_at(n: usize, count: usize, pace: f32) -> f64 {
    let (n, count) = (n as f64, count.max(1) as f64);
    let ratio = 16f64.powf(-f64::from(pace) / (count - 1.0).max(1.0));
    match (ratio - 1.0).abs() < 1e-6 {
        true => n / count,
        false => (1.0 - ratio.powf(n)) / (1.0 - ratio.powf(count)),
    }
}

/// How many repeats an amount is, out of at most `most`.
pub fn repeats(amount: f32, most: f32) -> usize {
    2 + (amount * (most - 2.0).max(0.0)).round() as usize
}

/// From 0 to 1, bent: late for a curve above nothing, early for one below.
pub fn bent(x: f32, curve: f32) -> f32 {
    match curve == 0.0 {
        true => x,
        false => x / (x + (1.0 - x) * (4.0 * curve).exp2()),
    }
}

pub(super) struct Voice {
    set: Set,
    rate: f32,
    /// Samples since the slice began; less than nothing before it has.
    pub u: i64,
    /// Where on the tape the slice is read from, forwards, and from which end
    /// it is read when it is turned round.
    from: i64,
    end: i64,
    head: Head,
    /// The piece the head is in, which it is, and the one after it.
    piece: usize,
    now: Piece,
    next: Option<Piece>,
    /// When the next begins to be heard.
    edge: i64,
    /// The head of the next piece, while it is faded in, how far that has got
    /// and by how much a sample.
    coming: Option<Head>,
    fade: f32,
    fade_by: f32,
    count: usize,
    /// How loud the tape is for going as fast as it does.
    level: f32,
    level_by: f32,
    crush: Crush,
    filter: Svf,
    g: f32,
    g_by: f32,
    k: f32,
    pass: Pass,
    makeup: f32,
    ring: Ring,
    comb: (usize, f32, f32),
    tone: [Svf; 2],
    /// Whether they are in use: from when they are first turned until the end
    /// of the slice, since even wide open they are not quite nothing.
    toned: bool,
    /// How many samples of the slice there have been, and, of those, before
    /// they were.
    run: i64,
    untoned: i64,
    sides: [f32; 2],
}

impl Voice {
    pub fn new() -> Self {
        let set = Set {
            kind: Kind::Nothing,
            amount: 0.0,
            flip: false,
            held: None,
            len: 1,
            smooth: 0,
            start: 0.0,
            speed: 1.0,
            fade_in: 0.0,
            fade_out: 0.0,
            curve: 0.0,
            length: 1.0,
            pan: 0.0,
            repeats: 8.0,
            pace: 0.0,
            repeat_pitch: 0.0,
            repeat_fade: 0.0,
            tape_curve: 0.0,
            spin: 4.0,
            interval: 12.0,
            intervals: 2,
            gates: 8.0,
            duty: 0.5,
            bits: 8.0,
            rate: 8_000.0,
            filter: 0,
            filter_freq: 8_000.0,
            sweep: 4.0,
            resonance: 0.0,
            comb: 1.0,
            comb_feedback: 0.0,
            pan_width: 1.0,
            reach: 1.0,
        };
        Voice {
            set,
            rate: 48_000.0,
            u: 0,
            from: 0,
            end: 0,
            head: STILL,
            piece: 0,
            now: WHOLE,
            next: None,
            edge: 0,
            coming: None,
            fade: 0.0,
            fade_by: 0.0,
            count: 1,
            level: 1.0,
            level_by: 0.0,
            crush: Crush::default(),
            filter: Svf::default(),
            g: 0.1,
            g_by: 0.0,
            k: 1.0,
            pass: Pass::Low,
            makeup: 1.0,
            ring: Ring {
                all: vec![[0.0; 2]; 8],
                mask: 7,
                at: 0,
                filled: 0,
            },
            comb: (1, 0.0, 1.0),
            tone: [Svf::default(); 2],
            toned: false,
            run: 0,
            untoned: 0,
            sides: [1.0; 2],
        }
    }

    /// Room for the longest comb at `rate`. Allocates.
    pub fn prepare(&mut self, rate: f32) {
        self.rate = rate;
        let size = ((0.051 * rate) as usize + 2).next_power_of_two();
        self.ring.all = vec![[0.0; 2]; size];
        self.ring.mask = size - 1;
    }

    /// Be `n` samples further on without having been heard, which a slice that
    /// is only what is coming in can be.
    pub fn skip(&mut self, n: usize) {
        self.u += n as i64;
        self.head.z += n as f64;
    }

    /// The tape it goes round on, if it is held.
    pub fn held(&self) -> Option<(i64, i64)> {
        self.set.held
    }

    /// Whether `set` would play the same tape the same way round.
    pub fn same_tape(&self, set: &Set) -> bool {
        self.set.held == set.held && self.set.flip == set.flip
    }

    /// Whether it is what is coming in, and nothing else.
    pub fn is_plain(&self) -> bool {
        self.set.is_plain()
    }

    /// Be a slice that begins `−u` samples from now, or began `u` ago. `here`
    /// is the place on the tape of what is being played now.
    pub fn begin(&mut self, u: i64, here: i64, set: Set, past: &Past) {
        self.set = set;
        self.u = u;
        let first = here - u;
        (self.from, self.end) = match set.held {
            Some((from, long)) => (from, from + long),
            None => (first, first),
        };
        if set.held.is_none() && !self.is_plain() {
            let by = (set.start * set.len as f32) as i64;
            (self.from, self.end) = (self.from - by, self.end - by);
            if set.kind == Kind::Shuffle {
                let room = (past.len() * 3 / 4 / set.len.max(1) - 1).max(1);
                let by = self.slices_back().min(room) * set.len;
                (self.from, self.end) = (self.from - by, self.end - by);
            }
        }
        self.count = self.pieces();
        self.coming = None;
        self.prepare_fx();
        self.go_to_piece(u);
        self.level = self.level_at(u);
        self.g = self.g_at(u);
        self.look();
    }

    fn slices_back(&self) -> i64 {
        1 + (self.set.amount * (self.set.reach - 1.0)).round() as i64
    }

    /// How far ahead of the slice a head must start so as not to run out of
    /// tape before `long` samples at `speed` are over.
    fn lead(&self, speed: f64, long: i64) -> f64 {
        match self.set.held.is_none() && !self.set.flip && speed > 1.0 {
            true => (speed - 1.0) * long as f64,
            false => 0.0,
        }
    }

    /// How many samples of a jump in pitch go by between one splice and the
    /// next.
    fn grain(&self) -> i64 {
        let len = self.set.len;
        let grains = (len as f32 / (0.05 * self.rate)).round().max(1.0) as i64;
        (len / grains).max(1)
    }

    fn pitch(&self) -> f64 {
        let s = &self.set;
        let by = interval(2.0 * s.amount - 1.0, s.interval, s.intervals);
        s.speed * f64::from(by / 12.0).exp2()
    }

    /// The speed of a slice that has one.
    fn speed(&self) -> f64 {
        let s = &self.set;
        match s.kind {
            Kind::HalfSpeed => s.speed * f64::from(-s.amount).exp2(),
            Kind::DoubleSpeed => s.speed * f64::from(s.amount).exp2(),
            Kind::Pitch => self.pitch(),
            _ => s.speed,
        }
    }

    /// Whether the tape is stopped, started or spun.
    fn is_tape(&self) -> bool {
        use Kind::*;
        matches!(self.set.kind, TapeStop | TapeStart | SpinBack)
    }

    /// The forward part of a slice that is not all turned round.
    fn forward(&self) -> i64 {
        ((1.0 - self.set.amount) * self.set.len as f32) as i64
    }

    fn pieces(&self) -> usize {
        let s = &self.set;
        let len = s.len.max(1);
        match s.kind {
            Kind::Repeat => {
                let most = (len / 48).max(2) as usize;
                repeats(s.amount, s.repeats).min(most)
            }
            Kind::Reverse if self.forward() < 48 => 1,
            Kind::Reverse => 2,
            Kind::Pitch => (len / self.grain()).max(1) as usize,
            _ if self.is_tape() => 1,
            // What is held goes round.
            kind => match s.held {
                Some((_, long)) => {
                    let one = (long as f64 / self.speed()).max(48.0);
                    let n = (len as f64 / one).ceil().max(1.0) as usize;
                    n + (kind == Kind::Shuffle) as usize
                }
                None => 1,
            },
        }
    }

    /// Piece `n`, if there is one, from where the head sets out on it. One that
    /// goes slowly or backwards from there will have been slowing down, or
    /// turning, for as long as the fade into it takes, and could not until then
    /// have been further on than the sound had got. So it sets out from a
    /// little less far on. Were it to do so at once from where it was, there
    /// would be a corner in the sound.
    fn piece(&self, n: usize) -> Option<Piece> {
        let mut piece = self.piece_as_it_is(n)?;
        if let Some(speed) = self.slows(&piece) {
            let by = 0.5 * (1.0 - speed) * self.fade_into(piece.long) as f64;
            piece.z -= self.way() * by;
        }
        Some(piece)
    }

    /// The speed a head slows down to on its way to `piece`, if it does. One
    /// that only changes its pitch has room to be at its own speed all along.
    fn slows(&self, piece: &Piece) -> Option<f64> {
        let speed = self.way() * piece.speed;
        (speed < 1.0 && self.set.kind != Kind::Pitch).then_some(speed)
    }

    fn piece_as_it_is(&self, n: usize) -> Option<Piece> {
        if n >= self.count {
            return None;
        }
        let s = &self.set;
        let len = s.len;
        let one = |z: f64, speed: f64| Piece {
            at: 0,
            long: len,
            z,
            speed,
            gain: 1.0,
        };
        let speed = self.speed();
        Some(match s.kind {
            Kind::Repeat => {
                let at = |n: usize| (repeat_at(n, self.count, s.pace) * len as f64).round() as i64;
                let up = |n: usize| {
                    let by = f64::from(s.repeat_pitch) * n as f64 / 12.0;
                    s.speed * by.clamp(-4.0, 4.0).exp2()
                };
                Piece {
                    at: at(n),
                    long: at(n + 1) - at(n),
                    z: -self.lead(up(0), at(1)),
                    speed: up(n),
                    gain: 10f32.powf(-s.repeat_fade * n as f32 / 20.0),
                }
            }
            Kind::Reverse => {
                let turn = if self.count == 1 { 0 } else { self.forward() };
                let end = match (turn, s.held) {
                    (0, Some((_, long))) => long,
                    _ => turn,
                };
                match n + 1 == self.count {
                    true => Piece {
                        at: turn,
                        long: len - turn,
                        ..one(end as f64 - 1.0, -s.speed)
                    },
                    false => Piece {
                        long: turn,
                        ..one(-self.lead(s.speed, turn), s.speed)
                    },
                }
            }
            Kind::Pitch => {
                let grain = self.grain();
                let at = n as i64 * grain;
                // Room to be moved about in, and for a slow head to come up to
                // its place in without overtaking the sound.
                let fade = self.fade_into(grain).max(s.smooth);
                let room = (1.0 - speed).max(0.0) * fade as f64;
                let back = match self.set.held.is_none() && !s.flip {
                    true => self.lead(speed, grain) + self.search() as f64 + room,
                    false => 0.0,
                };
                Piece {
                    at,
                    long: grain,
                    z: at as f64 - back,
                    speed,
                    gain: 1.0,
                }
            }
            _ if self.is_tape() => one(0.0, s.speed),
            kind => match s.held {
                None => one(-self.lead(speed, len), speed),
                Some((_, long)) => {
                    let round = (long as f64 / speed).max(48.0);
                    // Another slice, of what is held, is it begun elsewhere.
                    let turned = match kind {
                        Kind::Shuffle => long * ((self.slices_back() - 1) % 3 + 1) / 4,
                        _ => 0,
                    };
                    let first = ((long - turned) as f64 / speed).round();
                    let at = match n {
                        0 => 0.0,
                        n => (first + (n - 1) as f64 * round).round(),
                    };
                    Piece {
                        at: at as i64,
                        long: if n == 0 { first } else { round } as i64,
                        z: if n == 0 { turned as f64 } else { 0.0 },
                        speed,
                        gain: 1.0,
                    }
                }
            },
        })
    }

    /// How long the fade into the piece at `at` is, `long` being the shorter of
    /// the two it is between.
    fn fade_into(&self, long: i64) -> i64 {
        match self.set.kind {
            Kind::Pitch => long * 3 / 10,
            _ => self.set.smooth.min(long / 4),
        }
    }

    /// Which way along the slice is forwards on the tape.
    fn way(&self) -> f64 {
        match self.set.flip {
            true => -1.0,
            false => 1.0,
        }
    }

    /// A head that will be at the beginning of `piece` in `to` samples: at the
    /// speed it will go on at, or slowing down to that from the tape's own.
    fn coming_to(&self, piece: Piece, to: i64) -> Head {
        let (way, over) = (self.way(), to.max(1) as f64);
        let (up, bend, by) = match self.slows(&piece) {
            Some(speed) => {
                let less = speed - 1.0;
                (1.0, less / over, over + 0.5 * less * (over - 1.0))
            }
            None => {
                let up = way * piece.speed;
                (up, 0.0, up * over)
            }
        };
        Head {
            z: piece.z - way * by,
            speed: way * up,
            bend: way * bend,
            gain: piece.gain,
        }
    }

    /// Put the head where it is `u` samples into the slice.
    fn go_to_piece(&mut self, u: i64) {
        self.piece = 0;
        self.now = self.piece(0).unwrap_or(WHOLE);
        while let Some(next) = self.piece(self.piece + 1).filter(|p| p.at <= u) {
            self.now = next;
            self.piece += 1;
        }
        let now = self.now;
        self.head = match u < 0 {
            true => self.coming_to(now, -u),
            false => Head {
                z: now.z + now.speed * (u - now.at) as f64,
                speed: now.speed,
                bend: 0.0,
                gain: now.gain,
            },
        };
        if self.is_tape() && u > 0 {
            // As far as the tape has gone by itself.
            let step = (u / 64).max(EVERY);
            let mut z = 0.0;
            let mut at = 0;
            while at < u {
                let on = step.min(u - at);
                z += self.tape_at(at + on / 2) * on as f64;
                at += on;
            }
            self.head.z = z;
        }
        self.see();
    }

    /// Look up what comes after the piece the head is in.
    fn see(&mut self) {
        self.next = self.piece(self.piece + 1);
        if let Some(next) = self.next {
            let long = next.long.min(next.at - self.now.at);
            self.edge = next.at - self.fade_into(long);
        }
    }

    /// How fast the tape goes `u` samples in.
    fn tape_at(&self, u: i64) -> f64 {
        let s = &self.set;
        let along = u.max(0) as f64 / s.len as f64;
        let bend = f64::from(2.0 * s.tape_curve).exp2();
        let amount = f64::from(s.amount);
        s.speed
            * match s.kind {
                Kind::TapeStop => {
                    // All of the slice for none, and an eighth of it for all.
                    let over = 0.125f64.powf(amount);
                    (1.0 - along / over).max(0.0).powf(bend)
                }
                Kind::TapeStart if u < 0 => 0.0,
                Kind::TapeStart => {
                    let over = 0.125f64.powf(1.0 - amount);
                    (along / over).min(1.0).powf(bend)
                }
                Kind::SpinBack => {
                    let fast = 1.0 + amount * (f64::from(s.spin) - 1.0);
                    let back = -fast * (1.0 - along).max(0.0).powf(1.5 * bend);
                    let turn = (along * 16.0).min(1.0);
                    1.0 + (back - 1.0) * turn
                }
                _ => 1.0,
            }
    }

    /// How loud the tape is `u` samples in: silent by the time it stands still,
    /// but for the moment it does so on its way back.
    fn level_at(&self, u: i64) -> f32 {
        let turning = match self.set.kind {
            Kind::SpinBack => u < self.set.len / 16,
            Kind::TapeStop => u < 0,
            _ => false,
        };
        match self.is_tape() {
            true if turning => 1.0,
            true => ease((self.tape_at(u).abs() as f32 / SLOW).min(1.0)),
            false => 1.0,
        }
    }

    /// Aim everything that moves at where it will be at the next look.
    fn look(&mut self) {
        let to = (self.u.div_euclid(EVERY) + 1) * EVERY;
        let over = (to - self.u) as f32;
        if self.is_tape() && self.u >= 0 {
            let now = self.tape_at(self.u);
            self.head.speed = now;
            self.head.bend = (self.tape_at(to) - now) / f64::from(over);
        }
        self.level_by = (self.level_at(to) - self.level) / over;
        self.g_by = (self.g_at(to) - self.g) / over;
    }

    /// Samples each way a splice is moved to where the two waves fit.
    fn search(&self) -> i64 {
        ((0.006 * self.rate) as i64).min(self.grain() / 4)
    }

    /// Where near `z` the tape goes on best from where the head is: the shift,
    /// within [`search`](Self::search) either way, at which what came before
    /// both is most alike.
    fn fit(&self, z: f64, past: &Past, newest: i64) -> i64 {
        const LOOKS: i64 = 48;
        let far = self.search();
        let every = (self.rate / 12_000.0).round().max(1.0) as i64;
        let place = |z: f64| match self.set.flip {
            true => self.end - 1 - z.round() as i64,
            false => self.from + z.round() as i64,
        };
        let way = if self.set.flip { 1 } else { -1 };
        let mono = |at: i64| {
            let [l, r] = match at <= newest {
                true => past.frame(at),
                false => [0.0; 2],
            };
            l + r
        };
        let mut had = [0.0f32; LOOKS as usize];
        let here = place(self.head.z);
        for (k, h) in had.iter_mut().enumerate() {
            *h = mono(here + way * k as i64 * every);
        }
        let mut best = (0, f32::MIN);
        let there = place(z);
        let mut by = -far;
        while by <= far {
            let (mut both, mut own) = (0.0f32, 1e-9f32);
            for (k, h) in had.iter().enumerate() {
                let x = mono(there + by + way * k as i64 * every);
                both += h * x;
                own += x * x;
            }
            let like = both / own.sqrt();
            if like > best.1 {
                best = (by, like);
            }
            by += every;
        }
        // In frames along the slice, which run the other way when it is turned.
        match self.set.flip {
            true => -best.0,
            false => best.0,
        }
    }

    /// Whatever happens on this very sample: a piece begins, or begins to be
    /// heard coming.
    fn turn(&mut self, past: &Past, newest: i64) {
        let land = |p: Piece| Head {
            z: p.z,
            speed: p.speed,
            bend: 0.0,
            gain: p.gain,
        };
        if self.u == 0 && self.piece == 0 {
            self.head = land(self.now);
        }
        let Some(next) = self.next else { return };
        if self.u >= next.at {
            self.head = land(next);
            self.coming = None;
            self.now = next;
            self.piece += 1;
            self.see();
        } else if self.coming.is_none() && self.u >= self.edge {
            let to = next.at - self.u;
            let mut next = next;
            if self.set.kind == Kind::Pitch {
                let there = self.coming_to(next, to).z;
                next.z += self.fit(there, past, newest) as f64;
                self.next = Some(next);
            }
            self.coming = Some(self.coming_to(next, to));
            (self.fade, self.fade_by) = (0.0, 1.0 / to as f32);
        }
    }

    /// Samples until something happens that is not only more of the same.
    fn until(&self) -> i64 {
        let look = EVERY - self.u.rem_euclid(EVERY);
        let edge = match (self.next, self.coming) {
            (Some(next), Some(_)) => next.at,
            (Some(_), None) => self.edge,
            (None, _) => return look,
        };
        look.min((edge - self.u).max(1))
    }

    /// The next `out.len()` samples of the slice. `newest` is the place of the
    /// frame that goes with the first of them, and `rolling` whether the next
    /// go with the next.
    pub fn run(
        &mut self,
        past: &Past,
        newest: i64,
        rolling: bool,
        tone: Tone,
        out: &mut [[f32; 2]],
    ) {
        let mut done = 0;
        while done < out.len() {
            self.turn(past, newest + if rolling { done as i64 } else { 0 });
            if self.u.rem_euclid(EVERY) == 0 {
                self.look();
            }
            let n = (self.until() as usize).min(out.len() - done);
            let newest = newest + if rolling { done as i64 } else { 0 };
            let tone = tone.after(done);
            self.stretch(past, newest, rolling, tone, &mut out[done..done + n]);
            self.u += n as i64;
            self.run += n as i64;
            done += n;
        }
    }

    fn stretch(
        &mut self,
        past: &Past,
        newest: i64,
        rolling: bool,
        tone: Tone,
        out: &mut [[f32; 2]],
    ) {
        let (base, way) = match self.set.flip {
            true => (self.end - 1, -1.0),
            false => (self.from, 1.0),
        };
        let limit = |k: usize| newest + if rolling { k as i64 } else { 0 };
        let head = &mut self.head;
        for (k, out) in out.iter_mut().enumerate() {
            let x = past.read_at(base, way * head.z, way * head.speed, limit(k));
            *out = [x[0] * head.gain, x[1] * head.gain];
            head.z += head.speed;
            head.speed += head.bend;
        }
        if let Some(head) = &mut self.coming {
            for (k, out) in out.iter_mut().enumerate() {
                let x = past.read_at(base, way * head.z, way * head.speed, limit(k));
                head.z += head.speed;
                head.speed += head.bend;
                self.fade += self.fade_by;
                let f = ease(self.fade.min(1.0));
                for s in 0..2 {
                    out[s] += (x[s] * head.gain - out[s]) * f;
                }
            }
        }
        self.treat(out);
        if (tone.on || self.toned) && !self.is_plain() {
            self.tone(tone, out);
        }
        self.weigh(out);
    }
}
