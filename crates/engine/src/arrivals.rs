//! **When a key was struck**, for whoever writes it down.
//!
//! What a keyboard says between two callbacks is played on the first sample of
//! the next, which is as soon as it can be. Written down there as well, a
//! performance would be rounded to the callback: at 1024 samples a run of
//! sixteenths has up to twenty milliseconds of limp in it. So each message says
//! when it came ([`RawMidi::frame`](applause_midi::RawMidi::frame)), the device
//! says when it asked for a buffer ([`Arrivals::called`]), and what is recorded
//! goes by the difference.
//!
//! Half a buffer after it was struck, that is: as far behind as it was heard,
//! taking one note with another, so a recording is where the performer heard it
//! and the same at every size of buffer.
//!
//! # Early
//!
//! Nobody comes in to the sample. A first note struck a little before the end of
//! the count, or before a punch, or before a loop comes round, was meant for
//! what follows; so what was struck lately is remembered, and a recording that
//! begins asks for it ([`Arrivals::early`]).

use applause_plugin::NoteEvent;

/// How early a note may be and still belong to what begins then, in quarter
/// notes: a thirty-second. The looper goes by the same.
pub const EARLY: f64 = 0.125;

/// The stamps go round, being 32 bits of microseconds.
const ROUND: f64 = 4_294_967_296.0;

/// Further out than a buffer and this, in microseconds, and the clock has not
/// wandered: the device stopped for a while, or another is open.
const LOST: f64 = 20_000.0;

/// How much of what a callback is out by is believed. One is late by whatever
/// the machine was doing, and the next is not.
const PULL: f64 = 0.05;

/// A key, and when it was last struck.
#[derive(Clone, Copy, Default)]
struct Struck {
    /// On [`Arrivals::now`]'s clock: when it is put, and the block it came in.
    at: i64,
    block: i64,
    velocity: f32,
    /// The last it was struck on: a key is one key here, whichever that is.
    channel: u8,
    /// When it was let go, if it has been.
    until: Option<i64>,
}

/// A note that was struck before the recording it belongs to began.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Early {
    pub pitch: u8,
    pub velocity: f32,
    pub channel: u8,
    /// How long it was held, if it has been let go.
    pub held: Option<u64>,
}

pub(crate) struct Arrivals {
    /// Samples to a microsecond.
    rate: f64,
    /// When the block being rendered was asked for, on the clock of the stamps,
    /// once a device has said.
    due: Option<f64>,
    /// Half of what the device asks for at a time, in samples.
    half: f64,
    /// Samples rendered so far, live.
    now: i64,
    struck: [Struck; 128],
}

/// `a` after `b`, on a clock that goes round.
fn since(a: f64, b: f64) -> f64 {
    let d = a - b;
    d - (d / ROUND).round() * ROUND
}

impl Arrivals {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            rate: f64::from(sample_rate) / 1e6,
            due: None,
            half: 0.0,
            now: 0,
            struck: [Struck { at: i64::MIN / 2, ..Struck::default() }; 128],
        }
    }

    /// The device asked for `frames` at `at`, on the clock of the stamps.
    pub fn called(&mut self, at: u32, frames: usize) {
        self.half = frames as f64 / 2.0;
        let at = f64::from(at);
        let far = LOST + frames as f64 / self.rate;
        self.due = Some(match self.due {
            Some(due) if since(at, due).abs() < far => due + since(at, due) * PULL,
            _ => at,
        });
    }

    /// `n` samples have been rendered.
    pub fn went_on(&mut self, n: usize) {
        self.now += n as i64;
        if let Some(due) = &mut self.due {
            *due = (*due + n as f64 / self.rate).rem_euclid(ROUND);
        }
    }

    /// Where a message is written down that came at `stamp`: how many samples
    /// from the beginning of this block, below zero for before it. With no
    /// stamp it came just now.
    pub fn place(&self, stamp: u32) -> i64 {
        let Some(due) = self.due.filter(|_| stamp != 0) else {
            return 0;
        };
        let ago = since(due, f64::from(stamp)) * self.rate;
        (self.half - ago).clamp(-1e6 * self.rate, self.half) as i64
    }

    /// When the sample that is `at` samples into this block is due, as a stamp, or `0`
    /// if no device has said.
    pub fn due(&self, at: i64) -> u32 {
        let due = self.due.map(|due| (due + at as f64 / self.rate).rem_euclid(ROUND));
        due.map_or(0, |due| applause_midi::stamp(due as u64))
    }

    /// A key has said `ev`, which is written down at `place`.
    pub fn heard(&mut self, ev: &NoteEvent, place: i64) {
        let at = self.now + place;
        match *ev {
            NoteEvent::On { pitch, velocity, channel, .. } => {
                let (block, until) = (self.now, None);
                self.struck[usize::from(pitch & 127)] = Struck { at, block, velocity, channel, until };
            }
            NoteEvent::Off { pitch, .. } => {
                let s = &mut self.struck[usize::from(pitch & 127)];
                s.until = s.until.or(Some(at));
            }
            _ => {}
        }
    }

    /// Nothing that was struck is early for anything.
    pub fn forget(&mut self) {
        self.struck.iter_mut().for_each(|s| s.at = i64::MIN / 2);
    }

    /// The clock [`went_on`](Self::went_on) turns, `into` this block.
    pub fn moment(&self, into: usize) -> i64 {
        self.now + into as i64
    }

    /// The notes that belong to a recording that begins `into` this block:
    /// those struck no more than `within` samples before. Not those that come
    /// with the block it begins with, which it hears for itself.
    ///
    /// One that `follows` another recording without a gap has only what is
    /// still held: what was let go again is a note of the one before.
    pub fn early(&self, into: usize, within: f64, follows: bool) -> impl Iterator<Item = Early> + '_ {
        let begins = self.moment(into);
        (0u8..).zip(&self.struck).filter_map(move |(pitch, s)| {
            let before = s.block < self.now || into > 0;
            let near = (begins - s.at) as f64 <= within;
            let ours = s.until.is_none() || !follows;
            (before && near && ours).then(|| Early {
                pitch,
                velocity: s.velocity,
                channel: s.channel,
                held: s.until.map(|until| (until - s.at).max(1) as u64),
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f32 = 48_000.0;

    fn on(pitch: u8) -> NoteEvent {
        NoteEvent::On { frame: 0, pitch, velocity: 0.5, channel: 0 }
    }

    fn off(pitch: u8) -> NoteEvent {
        NoteEvent::Off { frame: 0, pitch, channel: 0 }
    }

    /// Microseconds of so many samples.
    fn us(samples: f64) -> f64 {
        samples / 0.048
    }

    #[test]
    fn a_message_with_no_time_of_its_own_came_just_now() {
        let mut a = Arrivals::new(RATE);
        assert_eq!(a.place(500), 0, "and so did one with nothing to go by");
        a.called(1_000, 256);
        assert_eq!(a.place(0), 0);
    }

    #[test]
    fn notes_are_as_far_apart_as_they_were_struck_however_the_buffers_fall() {
        // Every 5000 samples, into buffers of 1024 that are up to three
        // milliseconds late, over the moment the clock goes round.
        let mut a = Arrivals::new(RATE);
        let base = ROUND - 2e6;
        let mut placed = Vec::new();
        let mut next = 300.0;
        for k in 0..400 {
            let begins = k as f64 * 1024.0;
            let jitter = f64::from((k * 7919) % 13) / 13.0 * 3_000.0;
            let at = (base + us(begins) + jitter).rem_euclid(ROUND);
            a.called(at as u32, 1024);
            while next < begins {
                let stamp = (base + us(next)).rem_euclid(ROUND) as u32;
                placed.push(begins + a.place(stamp) as f64 - next);
                next += 5_000.0;
            }
            a.went_on(1024);
        }
        let late = &placed[20..];
        let (least, most) = late.iter().fold((f64::MAX, f64::MIN), |(a, b), x| (a.min(*x), b.max(*x)));
        assert!(most - least < 48.0, "within a millisecond: {least} to {most}");
        assert!((least + most) / 2.0 > 350.0 && (least + most) / 2.0 < 600.0, "half a buffer: {least} to {most}");
    }

    #[test]
    fn what_was_struck_a_little_before_is_early_and_what_was_long_before_is_not() {
        let mut a = Arrivals::new(RATE);
        a.heard(&on(40), 0);
        a.went_on(5_000);
        a.heard(&on(60), 0);
        a.went_on(1_000);
        a.heard(&off(60), 0);
        a.heard(&on(64), 0);
        a.went_on(1_000);
        a.heard(&on(67), 0);
        let early = |into, follows| a.early(into, 3_000.0, follows).map(|e| (e.pitch, e.held)).collect::<Vec<_>>();
        assert_eq!(early(0, false), [(60, Some(1_000)), (64, None)]);
        assert_eq!(early(0, true), [(64, None)], "what was let go was the one before's");
        assert_eq!(early(10, true), [(64, None), (67, None)], "and what came with the block, if it begins later");
        a.forget();
        assert_eq!(a.early(10, 3_000.0, false).count(), 0);
    }
}
