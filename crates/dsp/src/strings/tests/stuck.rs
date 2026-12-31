//! **Nothing is left on**: whatever is played and however, once every key is up
//! and the pedal is too, no key is taken to be down, no hand is on a string, no
//! bow is on one and no magnet pushes one, and soon nothing is heard.
//!
//! Played at random, on every instrument there is and in each way it can take
//! notes that overlap: every way of playing written on the notes and chosen by
//! key switches, chords, taps, keys that go down again before they are up, the
//! pedal on the same frame as the keys, alone and as several who share the notes
//! or divide them, in blocks of one sample to four thousand, at rates from 44.1
//! to 192 kHz, with settings moved and the rate changed while it plays.
//!
//! What is let ring is let ring: a note marked so, the top of a piano that has
//! no dampers, and an instrument that has none at all. Their strings are not
//! counted, and nothing is listened to after them.

use applause_plugin::{mark_events, NoteEvent, NoteExpr, Plugin};

use super::play::{range, values};
use crate::strings::instruments::{Instrument, INSTRUMENTS};
use crate::strings::params::{param as p, Hands, Values};
use crate::strings::{switches, ways_for, StringPlayer, WAYS};

/// A string that nobody holds and that is louder than this is still heard: -80 dB.
const FLOOR: f32 = 1e-4;
/// And all of it together, a moment later.
const QUIET: f32 = 1e-4;
const RATES: [f32; 4] = [44_100.0, 48_000.0, 96_000.0, 192_000.0];

/// Chance, the same every time.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }

    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// Which of [`WAYS`] lets a note ring.
fn ring_way() -> usize {
    WAYS.iter()
        .position(|w| w.word == "ring")
        .unwrap_or(usize::MAX)
}

/// One instrument, played at random.
struct Run {
    s: StringPlayer,
    dice: Dice,
    params: Vec<(u32, f32)>,
    rate: f32,
    /// Keys down, and whether the pedal is.
    down: Vec<u8>,
    pedal: bool,
    /// Something may be let ring, so what is heard is not listened to.
    rings: bool,
    /// What was done, last first, to say if it goes wrong.
    told: Vec<String>,
    /// How many things are done in a second.
    busy: f32,
    /// A hand strums: its settings are moved too, and the song goes, stops
    /// and changes its tempo under it.
    strums: bool,
    beat: f64,
}

impl Run {
    fn new(i: &Instrument, sets: &[(u32, f32)], seed: u64) -> Self {
        let mut params = i.params();
        params.extend(sets);
        let mut dice = Dice(seed | 1);
        let rate = match dice.below(6) {
            0 => RATES[dice.below(4)],
            _ => 48_000.0,
        };
        let busy = [6.0, 12.0, 12.0, 60.0][dice.below(4)];
        let mut s = StringPlayer::new();
        s.load(&params);
        s.prepare(rate, 4096);
        let mut run = Run {
            s,
            dice,
            params,
            rate,
            down: Vec::new(),
            pedal: false,
            rings: false,
            told: Vec::new(),
            busy,
            strums: false,
            beat: 0.0,
        };
        run.note_rings();
        run
    }

    fn values(&self) -> Values {
        let mut v = Values::default();
        for &(id, x) in &self.params {
            v.set(id, x);
        }
        v
    }

    fn set(&mut self, id: u32, x: f32) {
        self.params.push((id, x));
        self.s.set_param(id, x);
        self.told.push(format!("set {id} to {x}"));
        self.note_rings();
    }

    fn note_rings(&mut self) {
        let v = self.values();
        self.rings |= v.get(p::RELEASE) >= 29.0
            || v.get(p::UNDAMPED) < 128.0
            || v.get(p::WAY) as usize == ring_way();
    }

    /// A key it has a string for, or now and then one it has not.
    fn key(&mut self) -> u8 {
        let v = self.values();
        let (low, high) = range(&v);
        let (low, high) = (low.max(1), high.clamp(low.max(1) + 1, 126));
        match self.dice.one_in(12) {
            true => self.dice.below(128) as u8,
            false => low + self.dice.below(usize::from(high - low) + 1) as u8,
        }
    }

    /// What is written on a note: a way of playing or two that the instrument
    /// has, now and then.
    fn mark(&mut self) -> String {
        let params: Vec<(u32, f64)> = self
            .params
            .iter()
            .map(|&(i, x)| (i, f64::from(x)))
            .collect();
        let ways: Vec<&str> = ways_for(&params).map(|w| w.word).collect();
        let mut words = Vec::new();
        let n = [0, 0, 1, 1, 1, 2, 3][self.dice.below(7)];
        for _ in 0..n {
            let w = ways[self.dice.below(ways.len())];
            if w == "ring" && !self.dice.one_in(8) {
                continue;
            }
            self.rings |= w == "ring";
            words.push(w);
        }
        words.join(" ")
    }

    fn on(&mut self, out: &mut Vec<NoteEvent>, key: u8) {
        // A key that is a key switch may be the one that lets notes ring.
        let ring = ring_way();
        self.rings |= switches(&self.values()).any(|s| s.0 == key && s.1 == ring);
        let mark = self.mark();
        out.extend(mark_events(key, &mark));
        if self.dice.one_in(3) {
            // How long it is to be: not always how long it is.
            let samples = (self.rate * (0.02 + 1.5 * self.dice.unit())) as u32;
            out.push(NoteEvent::Length {
                frame: 0,
                pitch: key,
                samples,
            });
        }
        let velocity = 0.05 + 0.95 * self.dice.unit();
        out.push(NoteEvent::On {
            frame: 0,
            pitch: key,
            velocity,
            channel: 0,
        });
        if !self.down.contains(&key) {
            self.down.push(key);
        }
        self.told.push(format!("on {key} {mark:?}"));
    }

    fn off(&mut self, out: &mut Vec<NoteEvent>, key: u8) {
        out.push(match self.dice.one_in(10) {
            true => NoteEvent::On {
                frame: 0,
                pitch: key,
                velocity: 0.0,
                channel: 0,
            },
            false => NoteEvent::Off {
                frame: 0,
                pitch: key,
                channel: 0,
            },
        });
        self.down.retain(|k| *k != key);
        self.told.push(format!("off {key}"));
    }

    fn cc(&mut self, out: &mut Vec<NoteEvent>, controller: u8, value: u8) {
        out.push(NoteEvent::Cc {
            frame: 0,
            controller,
            value,
            channel: 0,
        });
        self.told.push(format!("cc {controller} {value}"));
    }

    fn pedal(&mut self, out: &mut Vec<NoteEvent>, down: bool) {
        self.pedal = down;
        let value = if down {
            64 + self.dice.below(64)
        } else {
            self.dice.below(64)
        };
        self.cc(out, 64, value as u8);
    }

    fn a_down_key(&mut self) -> Option<u8> {
        let n = self.down.len();
        (n > 0).then(|| self.down[self.dice.below(n)])
    }

    /// Something a hand or a foot does, all at one moment.
    fn act(&mut self, out: &mut Vec<NoteEvent>) {
        match self.dice.below(20) {
            0..=3 => {
                let k = self.key();
                self.on(out, k);
            }
            4 | 5 => {
                for _ in 0..2 + self.dice.below(6) {
                    let k = self.key();
                    self.on(out, k);
                }
            }
            6..=9 => {
                if let Some(k) = self.a_down_key() {
                    self.off(out, k);
                }
            }
            10 => {
                for k in self.down.clone() {
                    self.off(out, k);
                }
            }
            11 => {
                // A tap.
                let k = self.key();
                self.on(out, k);
                self.off(out, k);
            }
            12 => {
                // Up and down again; down again before it was up; and both.
                if let Some(k) = self.a_down_key() {
                    match self.dice.below(3) {
                        0 => self.off(out, k),
                        1 => {}
                        _ => {
                            self.on(out, k);
                            self.off(out, k);
                        }
                    }
                    self.on(out, k);
                }
            }
            13 | 14 => {
                // The pedal, before or after a key at the same moment.
                let k = self.a_down_key();
                let first = self.dice.one_in(2);
                if let (Some(k), true) = (k, first) {
                    self.off(out, k);
                }
                let down = !self.pedal;
                self.pedal(out, down);
                if let (Some(k), false) = (k, first) {
                    self.off(out, k);
                }
            }
            15 => {
                let v = self.dice.below(128) as u8;
                match self.dice.below(3) {
                    0 => self.cc(out, 1, v),
                    1 => out.push(NoteEvent::ChannelPressure { frame: 0, value: v, channel: 0 }),
                    _ => out.push(NoteEvent::PitchBend {
                        frame: 0,
                        value: (self.dice.below(16384) as i32 - 8192) as i16,
                        channel: 0,
                    }),
                }
            }
            16 => {
                if let Some(k) = self.a_down_key() {
                    let which = match self.dice.one_in(2) {
                        true => NoteExpr::Tuning,
                        false => NoteExpr::Modulation,
                    };
                    out.push(NoteEvent::Expression {
                        frame: 0,
                        pitch: k,
                        which,
                        value: 2.0 * self.dice.unit() - 0.5,
                    });
                }
            }
            17 | 18 => {
                // A key switch, held or let go at once.
                let all: Vec<(u8, usize)> = switches(&self.values()).map(|s| (s.0, s.1)).collect();
                if !all.is_empty() {
                    let (k, _) = all[self.dice.below(all.len())];
                    self.on(out, k);
                    if self.dice.one_in(2) {
                        self.off(out, k);
                    }
                }
            }
            _ => {
                if self.dice.one_in(4) {
                    // Everybody stops, with the keys still down.
                    let which = 120 + 3 * self.dice.below(2) as u8;
                    self.cc(out, which, 0);
                }
            }
        }
    }

    /// Settings moved while it plays.
    fn change(&mut self) {
        let x = |d: &mut Dice, n: usize| d.below(n) as f32;
        if self.strums && self.dice.one_in(2) {
            let (id, value) = match self.dice.below(10) {
                0 | 1 => (p::HAND, x(&mut self.dice, 4)),
                2 | 3 => (p::HAND_PATTERN, x(&mut self.dice, 40)),
                4 => (p::HAND_SPEED, x(&mut self.dice, 3)),
                5 => (p::HAND_SWING, x(&mut self.dice, 101)),
                6 => (p::HAND_VOICE, x(&mut self.dice, 2)),
                7 => (p::HAND_FRET, x(&mut self.dice, 16)),
                8 => (p::HAND_KEYS, x(&mut self.dice, 128)),
                _ => (p::STRUM, x(&mut self.dice, 121)),
            };
            return self.set(id, value);
        }
        let (id, value) = match self.dice.below(19) {
            0 | 1 => (p::OVERLAP, x(&mut self.dice, 3)),
            2 => (p::WAY, x(&mut self.dice, WAYS.len())),
            3 | 4 => (p::PLAYERS, 1.0 + x(&mut self.dice, 4)),
            5 => (p::DIVIDE, x(&mut self.dice, 2)),
            6 => (p::EACH, 1.0 + x(&mut self.dice, 2)),
            7 => (p::TRANSPOSE, x(&mut self.dice, 25) - 12.0),
            8 => (p::SWITCHES, x(&mut self.dice, 2)),
            9 => (p::STROKE, x(&mut self.dice, 4)),
            10 => (p::TOOL, x(&mut self.dice, 9)),
            11 => (p::HANDS, x(&mut self.dice, 3)),
            12 => (p::DRONES, x(&mut self.dice, 3)),
            13 => (p::KIND, x(&mut self.dice, 5)),
            14 => (p::ONE_KEY, x(&mut self.dice, 7)),
            15 => (p::CHUG, x(&mut self.dice, 3)),
            16 => (p::WHEEL, x(&mut self.dice, 9)),
            17 => (p::PRESSURE, x(&mut self.dice, 9)),
            _ => (p::FEEDBACK, x(&mut self.dice, 2) * 60.0),
        };
        self.set(id, value);
    }

    /// One block of `n` samples, with what happens in it. The loudest it was.
    fn block(&mut self, n: usize, busy: bool) -> f32 {
        let mut events: Vec<(u32, NoteEvent)> = Vec::new();
        if busy {
            // Some dozen things a second, or many more, wherever the blocks
            // fall.
            let many = n as f32 / self.rate * self.busy;
            let acts = many as usize + usize::from(self.dice.unit() < many.fract());
            let mut frames: Vec<u32> = (0..acts).map(|_| self.dice.below(n) as u32).collect();
            frames.sort_unstable();
            for frame in frames {
                let mut now = Vec::new();
                self.act(&mut now);
                events.extend(now.into_iter().map(|e| (frame, e)));
            }
            if self.dice.unit() < n as f32 / self.rate * 0.6 {
                self.change();
            }
            if self.dice.unit() < n as f32 / self.rate * 0.05 {
                self.rate = RATES[self.dice.below(4)];
                self.s.prepare(self.rate, 4096);
                self.told.push(format!("prepared at {}", self.rate));
            }
        }
        let events: Vec<NoteEvent> = events.into_iter().map(|(f, e)| at(e, f)).collect();
        let (mut l, mut r) = (vec![0.0f32; n], vec![0.0f32; n]);
        if self.strums && !self.dice.one_in(5) {
            self.song(n);
        }
        self.s.process(&mut l, &mut r, &events);
        l.iter().chain(&r).fold(0.0f32, |m, x| m.max(x.abs()))
    }

    /// Where the song is over the next `n` samples: going or not, at any
    /// tempo, now and then somewhere else, and changing in the middle.
    fn song(&mut self, n: usize) {
        use applause_plugin::SongPosition;
        let mut all = Vec::new();
        let mut frame = 0;
        while frame < n {
            let tempo = [20.0, 90.0, 120.0, 300.0, 999.0][self.dice.below(5)];
            let playing = !self.dice.one_in(4);
            if self.dice.one_in(6) {
                self.beat = f64::from(self.dice.unit()) * 64.0 - 2.0;
            }
            let meter = [(4, 4), (3, 4), (6, 8), (7, 8), (1, 16)][self.dice.below(5)];
            let long = f64::from(meter.0) * 4.0 / f64::from(meter.1);
            all.push(SongPosition {
                frame: frame as u32,
                playing,
                recording: false,
                sample: 0,
                beat: self.beat,
                tempo,
                meter,
                bar: (self.beat / long).floor() as i32,
                bar_start: long * (self.beat / long).floor(),
                looping: None,
            });
            let next = match self.dice.one_in(3) {
                true => frame + 1 + self.dice.below(n),
                false => n,
            };
            if playing {
                self.beat += (next.min(n) - frame) as f64 * tempo / (60.0 * f64::from(self.rate));
            }
            frame = next;
        }
        self.s.set_song(&all);
    }

    fn some_samples(&mut self) -> usize {
        match self.dice.below(12) {
            0 => 1 + self.dice.below(16),
            1 => 4096,
            2 => 1 + self.dice.below(4096),
            3 => 333,
            4 | 5 => 64,
            6 | 7 => 256,
            _ => 512,
        }
    }

    /// Play for `seconds`, let go of everything, and wait. What is left on.
    fn play(&mut self, seconds: f32) -> Vec<String> {
        let mut t = 0.0;
        while t < seconds {
            let n = self.some_samples();
            // A few hundred samples at a time when they are very short.
            let times = if n < 32 { 512 / n } else { 1 };
            for _ in 0..times {
                self.block(n, true);
            }
            t += (n * times) as f32 / self.rate;
        }
        // Everything up, in some order, at some moments of one block.
        let mut out = Vec::new();
        let mut keys = std::mem::take(&mut self.down);
        while !keys.is_empty() {
            let k = keys.swap_remove(self.dice.below(keys.len()));
            self.down.push(k);
            self.off(&mut out, k);
        }
        if self.pedal || self.dice.one_in(2) {
            self.pedal(&mut out, false);
        }
        let n = 512;
        let mut events: Vec<(u32, NoteEvent)> = out
            .into_iter()
            .map(|e| (self.dice.below(n) as u32, e))
            .collect();
        events.sort_by_key(|e| e.0);
        let events: Vec<NoteEvent> = events.into_iter().map(|(f, e)| at(e, f)).collect();
        let (mut l, mut r) = (vec![0.0f32; n], vec![0.0f32; n]);
        self.s.process(&mut l, &mut r, &events);
        // Time to let go: the bow is lifted, and a damper rings on for
        // `release`, longer at the bottom. More than enough of it.
        let v = self.values();
        let most = 2.0 + v.get(p::LIFT) + 3.0 * 2.83 * v.get(p::RELEASE).min(2.0);
        // A bolt keeps the highs of a low string between itself and the
        // bridge, out of the damper's reach, and they die away in their own
        // time: what is heard is not listened to, but what holds is.
        let bolted = v.get(p::BOLT) > 0.0;
        let mut t = 0.0;
        loop {
            // Those that only ring along do as they should, for as long as
            // they ring: nobody plays them, and nothing else is to be heard.
            if !self.rings {
                self.s.hush_along();
            }
            let mut loudest = 0.0f32;
            let mut s = 0.0;
            while s < 0.1 {
                let n = self.some_samples().clamp(64, 1024);
                loudest = loudest.max(self.block(n, false));
                s += n as f32 / self.rate;
            }
            t += s;
            let mut left = self.s.left_on(FLOOR);
            if self.s.holding() != (0, 0) {
                left.push(format!("holding {:?}", self.s.holding()));
            }
            if !self.rings && loudest > QUIET {
                left.push(format!("heard at {loudest:.1e}"));
            }
            if bolted {
                left.retain(|l| !l.contains(" at "));
            }
            if left.is_empty() || t > most {
                return left;
            }
        }
    }
}

fn at(mut e: NoteEvent, to: u32) -> NoteEvent {
    match &mut e {
        NoteEvent::On { frame, .. }
        | NoteEvent::Off { frame, .. }
        | NoteEvent::Cc { frame, .. }
        | NoteEvent::PitchBend { frame, .. }
        | NoteEvent::ChannelPressure { frame, .. }
        | NoteEvent::ProgramChange { frame, .. }
        | NoteEvent::Expression { frame, .. }
        | NoteEvent::Mark { frame, .. }
        | NoteEvent::Slur { frame, .. }
        | NoteEvent::Length { frame, .. }
        | NoteEvent::Lift { frame, .. } => *frame = to,
    }
    e
}

/// The ways an instrument can be asked to take notes that overlap: on a neck,
/// each of them; otherwise it makes no difference.
fn overlaps(i: &Instrument) -> Vec<Option<f32>> {
    match values(i).hands() {
        Hands::Neck => vec![Some(0.0), Some(1.0), Some(2.0)],
        _ => vec![None],
    }
}

/// `i` played at random from `seed`, taking notes that overlap as `overlap`
/// says if it says: what is left on, and what was done last.
fn one(
    i: &Instrument,
    overlap: Option<f32>,
    seed: u64,
    seconds: f32,
) -> (Vec<String>, Vec<String>) {
    one_with(i, overlap, seed, seconds, false)
}

/// The same, with a hand that strums if `strums`.
fn one_with(
    i: &Instrument,
    overlap: Option<f32>,
    seed: u64,
    seconds: f32,
    strums: bool,
) -> (Vec<String>, Vec<String>) {
    let mut sets: Vec<(u32, f32)> = overlap.map(|o| (p::OVERLAP, o)).into_iter().collect();
    let mut dice = Dice(seed);
    if strums {
        sets.extend([
            (p::HAND, 1.0 + dice.below(3) as f32),
            (p::HAND_PATTERN, dice.below(40) as f32),
            (p::HAND_SPEED, dice.below(3) as f32),
            (p::HAND_SWING, 100.0 * dice.unit()),
            (p::HAND_VOICE, dice.below(2) as f32),
        ]);
    }
    if dice.one_in(4) {
        // Several of them.
        sets.extend([
            (p::PLAYERS, 2.0 + dice.below(3) as f32),
            (p::DIVIDE, dice.below(2) as f32),
            (p::EACH, 1.0 + dice.below(2) as f32),
        ]);
    }
    let mut run = Run::new(i, &sets, dice.next());
    run.strums = strums;
    let left = run.play(seconds);
    (left, run.told)
}

/// Every instrument from `from`, every `step`th, each way: what is left on.
fn sweep(from: usize, step: usize, seconds: f32, round: u64) -> Vec<String> {
    let mut stuck = Vec::new();
    for (n, i) in INSTRUMENTS.iter().enumerate().skip(from).step_by(step) {
        for (k, overlap) in overlaps(i).into_iter().enumerate() {
            let seed = 0x9E37_79B9_7F4A_7C15u64.wrapping_mul(1 + (n * 4 + k) as u64 + 1000 * round);
            let run = std::panic::catch_unwind(|| one(i, overlap, seed, seconds));
            let Ok((left, told)) = run else {
                stuck.push(format!("{} {overlap:?} seed {seed:#x}: panicked", i.name));
                continue;
            };
            if !left.is_empty() {
                let last: Vec<_> = told.iter().rev().take(12).collect();
                stuck.push(format!(
                    "{} {overlap:?} seed {seed:#x}: {left:?}\n  after {last:?}",
                    i.name
                ));
            }
        }
    }
    stuck
}

#[test]
fn nothing_is_left_on_whatever_is_played_first_quarter() {
    let stuck = sweep(0, 4, 1.5, 0);
    assert!(stuck.is_empty(), "{}", stuck.join("\n"));
}

#[test]
fn nothing_is_left_on_whatever_is_played_second_quarter() {
    let stuck = sweep(1, 4, 1.5, 0);
    assert!(stuck.is_empty(), "{}", stuck.join("\n"));
}

#[test]
fn nothing_is_left_on_whatever_is_played_third_quarter() {
    let stuck = sweep(2, 4, 1.5, 0);
    assert!(stuck.is_empty(), "{}", stuck.join("\n"));
}

#[test]
fn nothing_is_left_on_whatever_is_played_fourth_quarter() {
    let stuck = sweep(3, 4, 1.5, 0);
    assert!(stuck.is_empty(), "{}", stuck.join("\n"));
}

/// A hand that strums a chord lets go of every string once the chord and the
/// pedal are up: struck, in every pattern, from keys of its own, with the
/// song going, stopping, jumping and changing its tempo, and with the hand's
/// own settings moved while it plays.
#[test]
fn nothing_is_left_on_by_a_hand_that_strums() {
    let mut stuck = Vec::new();
    let necks = INSTRUMENTS.iter().filter(|i| values(i).hands() == Hands::Neck);
    for (n, i) in necks.enumerate() {
        for round in 0..2u64 {
            let seed = 0xD1B5_4A32_D192_ED03u64.wrapping_mul(1 + n as u64 + 500 * round);
            let overlap = Some((n % 3) as f32);
            let run = std::panic::catch_unwind(|| one_with(i, overlap, seed, 1.5, true));
            let Ok((left, told)) = run else {
                stuck.push(format!("{} seed {seed:#x}: panicked", i.name));
                continue;
            };
            if !left.is_empty() {
                let last: Vec<_> = told.iter().rev().take(12).collect();
                stuck.push(format!("{} seed {seed:#x}: {left:?}\n  after {last:?}", i.name));
            }
        }
    }
    assert!(stuck.is_empty(), "{}", stuck.join("\n"));
}

#[test]
#[ignore = "one seed again"]
fn replay() {
    let name = std::env::var("REPLAY_NAME").unwrap();
    let seed = u64::from_str_radix(
        std::env::var("REPLAY_SEED")
            .unwrap()
            .trim_start_matches("0x"),
        16,
    )
    .unwrap();
    let overlap = std::env::var("REPLAY_OVERLAP")
        .ok()
        .map(|o| o.parse::<f32>().unwrap());
    let i = Instrument::named(&name).unwrap();
    let strums = std::env::var("REPLAY_STRUMS").is_ok();
    let (left, told) = one_with(i, overlap, seed, 1.5, strums);
    for t in &told {
        println!("{t}");
    }
    println!("left: {left:?}");
}
