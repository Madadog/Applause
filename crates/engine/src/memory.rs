//! **What was just played**, kept whether or not anybody was recording it.
//!
//! The best take is the one played before Record was pressed. So while a
//! device with inputs is open the engine keeps the last while of everything
//! that came in — every input channel, and every note from a keyboard — going
//! round in a [`Memory`], together with what the transport was doing as it
//! came. Asked afterwards, the session reads it out and makes a take of it
//! that lands where it was played ([`Snapshot`]).
//!
//! It is also where anything that only wants to *look* at an input finds it:
//! a tuner reads the last few thousand samples of one channel from here, with
//! no track armed and nothing heard.
//!
//! # Words, not a ring
//!
//! The audio thread only ever stores: samples, stamps and keys are words in
//! arrays made beforehand, and three counters say how far each has got. A
//! reader copies what it wants and then looks at the counters again; whatever
//! the writer has come round to in the meantime is thrown away. Nobody waits
//! for anybody and nothing is allocated or dropped on the audio thread, which
//! is handed the memory whole and gives the old one back the same way.
//!
//! The clock is the frames the engine has rendered since the memory was put
//! in, not the song: the song stops and goes round, and this does not.

use std::sync::atomic::{
    AtomicU32, AtomicU64,
    Ordering::{Acquire, Relaxed, Release},
};

use applause_midi::RawMidi;

/// How many changes of what the transport was doing are remembered.
const STAMPS: usize = 1024;
/// How many messages from a keyboard.
const KEYS: usize = 16_384;

const PLAYING: u64 = 1 << 63;

/// As long as the transport did one thing, on the memory's clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stretch {
    /// The frame it began on.
    pub from: u64,
    /// The frame it ended before.
    pub until: u64,
    pub playing: bool,
    /// Where the song was when it began (and, standing still, throughout).
    pub playhead: u64,
}

impl Stretch {
    pub fn len(&self) -> u64 {
        self.until - self.from
    }

    pub fn is_empty(&self) -> bool {
        self.until == self.from
    }
}

/// The last while of what came in. See the module.
pub struct Memory {
    channels: usize,
    frames: usize,
    rate: u32,
    /// `frames` × `channels`, interleaved, as `f32` bits.
    samples: Box<[AtomicU32]>,
    /// Frames written, ever.
    written: AtomicU64,
    /// Each stamp: the frame it begins on, and where the song was, with the
    /// top bit for rolling.
    stamps: Box<[[AtomicU64; 2]]>,
    stamped: AtomicU64,
    /// Each key: the frame, and the message.
    keys: Box<[[AtomicU64; 2]]>,
    keyed: AtomicU64,
}

impl Memory {
    /// Room for `seconds` of `channels` inputs at `rate`. At least a block's
    /// worth, and no input at all is still a memory of the keys.
    pub fn new(channels: usize, seconds: f32, rate: f32) -> Self {
        let (frames, rate) = Self::room(seconds, rate);
        let words = |n: usize| (0..n).map(|_| AtomicU32::new(0)).collect::<Box<[_]>>();
        let pairs = |n: usize| {
            (0..n)
                .map(|_| [AtomicU64::new(0), AtomicU64::new(0)])
                .collect::<Box<[_]>>()
        };
        Self {
            channels,
            frames,
            rate,
            samples: words(frames * channels),
            written: AtomicU64::new(0),
            stamps: pairs(STAMPS),
            stamped: AtomicU64::new(0),
            keys: pairs(KEYS),
            keyed: AtomicU64::new(0),
        }
    }

    /// How many frames `seconds` at `rate` are, and that rate.
    fn room(seconds: f32, rate: f32) -> (usize, u32) {
        let rate = if rate.is_finite() && rate >= 1.0 { rate } else { 48_000.0 };
        let seconds = if seconds.is_finite() { seconds.clamp(0.0, 3_600.0) } else { 0.0 };
        let frames = ((seconds * rate) as usize).max(crate::MAX_BLOCK * 2);
        (frames, rate as u32)
    }

    /// Whether [`new`](Self::new) would make another like it of these.
    pub fn suits(&self, channels: usize, seconds: f32, rate: f32) -> bool {
        self.channels == channels && (self.frames, self.rate) == Self::room(seconds, rate)
    }

    pub fn channels(&self) -> usize {
        self.channels
    }

    /// How many frames it holds.
    pub fn frames(&self) -> usize {
        self.frames
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// Bytes of sound it holds, for somebody deciding how long it may be.
    pub fn bytes(channels: usize, seconds: f32, rate: f32) -> usize {
        (seconds.max(0.0) * rate.max(0.0)) as usize * channels * 4
    }

    /// The frame the next one written will be: now, on its clock.
    pub fn now(&self) -> u64 {
        self.written.load(Acquire)
    }

    // --- the audio thread's half -------------------------------------------

    /// A block of `n` frames: what came in (`input`, interleaved `stride`
    /// wide, of which `have` frames are real), what the transport is doing,
    /// and what was played on a keyboard.
    pub(crate) fn remember(
        &self,
        n: usize,
        input: &[f32],
        stride: usize,
        have: usize,
        playing: bool,
        playhead: u64,
        cut: bool,
        last: &mut Last,
    ) {
        let at = self.written.load(Relaxed);
        if cut || !last.carries_on(playing, playhead) {
            let slot = &self.stamps[(self.stamped.load(Relaxed) % STAMPS as u64) as usize];
            slot[0].store(at, Relaxed);
            slot[1].store(playhead | if playing { PLAYING } else { 0 }, Relaxed);
            self.stamped.fetch_add(1, Release);
        }
        *last = Last {
            any: true,
            playing,
            next: if playing { playhead + n as u64 } else { playhead },
        };
        if self.channels > 0 {
            let have = have.min(n);
            let wide = self.channels.min(stride);
            let mut w = (at % self.frames as u64) as usize;
            let mut f = 0;
            while f < n {
                // As far as the end of the memory, then round to its start.
                let run = (n - f).min(self.frames - w);
                let rows = self.samples[w * self.channels..(w + run) * self.channels]
                    .chunks_exact(self.channels);
                for (k, row) in rows.enumerate() {
                    let (real, rest) = row.split_at(wide);
                    match input.get((f + k) * stride..).filter(|_| f + k < have && stride > 0) {
                        Some(frame) => {
                            for (slot, x) in real.iter().zip(frame) {
                                slot.store(x.to_bits(), Relaxed);
                            }
                        }
                        None => real.iter().for_each(|slot| slot.store(0, Relaxed)),
                    }
                    rest.iter().for_each(|slot| slot.store(0, Relaxed));
                }
                f += run;
                w = (w + run) % self.frames;
            }
        }
        self.written.store(at + n as u64, Release);
    }

    /// A message from a keyboard, `place` samples from the beginning of the
    /// block about to be remembered. None is put before the one it came after.
    pub(crate) fn key(&self, raw: &RawMidi, place: i64) {
        let n = self.keyed.load(Relaxed);
        let before = n.checked_sub(1).map(|b| &self.keys[(b % KEYS as u64) as usize]);
        let least = before.map_or(0, |slot| slot[0].load(Relaxed));
        let at = self.written.load(Relaxed).saturating_add_signed(place).max(least);
        let slot = &self.keys[(n % KEYS as u64) as usize];
        let word = u64::from(raw.data[0])
            | u64::from(raw.data[1]) << 8
            | u64::from(raw.data[2]) << 16
            | u64::from(raw.len) << 24;
        slot[0].store(at, Relaxed);
        slot[1].store(word, Relaxed);
        self.keyed.fetch_add(1, Release);
    }

    // --- anybody's half ----------------------------------------------------

    /// The oldest frame that can still be read, with a block to spare for
    /// what the writer does meanwhile.
    pub fn oldest(&self) -> u64 {
        let keep = (self.frames - crate::MAX_BLOCK.min(self.frames / 2)) as u64;
        self.now().saturating_sub(keep)
    }

    /// Channel `channel` over `[from, until)`, appended to `out`. Returns the
    /// frame the copy really begins at: later than `from` if that has been
    /// gone over since, and `until` if nothing of it is left.
    pub fn read(&self, channel: usize, from: u64, until: u64, out: &mut Vec<f32>) -> u64 {
        let until = until.min(self.now());
        if channel >= self.channels || from >= until {
            return until;
        }
        let began = out.len();
        let from = from.max(self.oldest());
        for f in from..until {
            let w = (f % self.frames as u64) as usize;
            out.push(f32::from_bits(
                self.samples[w * self.channels + channel].load(Relaxed),
            ));
        }
        // What was gone over while it was being copied is not what was asked
        // for.
        let safe = self.oldest().min(until);
        if safe > from {
            out.drain(began..began + (safe - from) as usize);
            return safe;
        }
        from.min(until)
    }

    /// The last `n` frames of one channel, oldest first: for something that
    /// looks at an input, a tuner say. Fewer if fewer have come.
    pub fn latest(&self, channel: usize, n: usize, out: &mut Vec<f32>) {
        let now = self.now();
        let n = (n as u64).min(self.frames as u64 / 2);
        self.read(channel, now.saturating_sub(n), now, out);
    }

    /// What the transport was doing over everything that can still be read,
    /// oldest first, up to now. Before the first thing known it is taken to
    /// have stood still.
    pub fn stretches(&self) -> Vec<Stretch> {
        let now = self.now();
        let n = self.stamped.load(Acquire);
        let first = n.saturating_sub(STAMPS as u64 - 1);
        let mut marks: Vec<(u64, bool, u64)> = (first..n)
            .map(|i| {
                let slot = &self.stamps[(i % STAMPS as u64) as usize];
                let word = slot[1].load(Relaxed);
                (slot[0].load(Relaxed), word & PLAYING != 0, word & !PLAYING)
            })
            .collect();
        // Written over while they were read: the oldest, as many as were.
        let gone = (self.stamped.load(Acquire).saturating_sub(STAMPS as u64 - 1))
            .saturating_sub(first) as usize;
        marks.drain(..gone.min(marks.len()));
        // A stamp read half written, or out of order, is not believed.
        marks.retain(|m| m.0 <= now);
        marks.dedup_by(|b, a| b.0 < a.0);
        let oldest = self.oldest();
        let mut out = Vec::with_capacity(marks.len());
        for (i, &(from, playing, playhead)) in marks.iter().enumerate() {
            let until = marks.get(i + 1).map_or(now, |m| m.0);
            if until <= oldest || until <= from {
                continue;
            }
            // One that began before what is left of the sound begins there.
            let late = oldest.saturating_sub(from);
            out.push(Stretch {
                from: from + late,
                until,
                playing,
                playhead: playhead + if playing { late } else { 0 },
            });
        }
        out
    }

    /// Every message from a keyboard in `[from, until)`, in order, with the
    /// frame it came on.
    pub fn keys(&self, from: u64, until: u64) -> Vec<(u64, RawMidi)> {
        let n = self.keyed.load(Acquire);
        let first = n.saturating_sub(KEYS as u64 - 1);
        let mut out: Vec<(u64, RawMidi)> = Vec::new();
        for i in first..n {
            let slot = &self.keys[(i % KEYS as u64) as usize];
            let (at, word) = (slot[0].load(Relaxed), slot[1].load(Relaxed));
            if at < from || at >= until {
                continue;
            }
            // In order, or it was written over on the way past.
            if out.last().is_some_and(|l| l.0 > at) {
                out.clear();
            }
            out.push((
                at,
                RawMidi {
                    frame: 0,
                    data: [word as u8, (word >> 8) as u8, (word >> 16) as u8],
                    len: (word >> 24) as u8,
                },
            ));
        }
        out
    }
}

/// What the transport did in the block before, for telling whether this one
/// carries straight on. The engine's, since a memory may be put in at any time.
#[derive(Clone, Copy, Default)]
pub(crate) struct Last {
    any: bool,
    playing: bool,
    next: u64,
}

impl Last {
    fn carries_on(&self, playing: bool, playhead: u64) -> bool {
        self.any && self.playing == playing && self.next == playhead
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(m: &Memory, last: &mut Last, n: usize, level: f32, playing: bool, playhead: u64) {
        let input = vec![level; n * m.channels().max(1)];
        m.remember(n, &input, m.channels().max(1), n, playing, playhead, false, last);
    }

    #[test]
    fn what_came_in_can_be_read_back_with_what_the_song_was_doing() {
        let m = Memory::new(2, 1.0, 48_000.0);
        let mut last = Last::default();
        block(&m, &mut last, 100, 0.1, false, 0);
        block(&m, &mut last, 100, 0.2, true, 5_000);
        block(&m, &mut last, 50, 0.3, true, 5_100);
        block(&m, &mut last, 100, 0.4, true, 9_000);
        block(&m, &mut last, 10, 0.5, false, 9_100);
        assert_eq!(m.now(), 360);
        let stretch = |from, until, playing, playhead| Stretch {
            from,
            until,
            playing,
            playhead,
        };
        assert_eq!(
            m.stretches(),
            [
                stretch(0, 100, false, 0),
                stretch(100, 250, true, 5_000),
                stretch(250, 350, true, 9_000),
                stretch(350, 360, false, 9_100),
            ]
        );
        let mut out = Vec::new();
        assert_eq!(m.read(1, 90, 110, &mut out), 90);
        assert_eq!(out.len(), 20);
        assert!(out[..10].iter().all(|x| *x == 0.1) && out[10..].iter().all(|x| *x == 0.2));
        out.clear();
        m.latest(0, 20, &mut out);
        assert!(out[..10].iter().all(|x| *x == 0.4) && out[10..].iter().all(|x| *x == 0.5));
    }

    #[test]
    fn what_has_been_gone_over_is_not_handed_back() {
        let m = Memory::new(1, 0.0, 48_000.0);
        let frames = m.frames() as u64;
        let mut last = Last::default();
        let mut at = 0u64;
        while at < frames * 3 {
            // The sample says which frame it is.
            let input: Vec<f32> = (0..64).map(|k| (at + k) as f32).collect();
            m.remember(64, &input, 1, 64, true, at, false, &mut last);
            at += 64;
        }
        let mut out = Vec::new();
        let from = m.read(0, 0, at, &mut out);
        assert!(from >= at - frames, "{from}");
        assert_eq!(out.len() as u64, at - from);
        for (k, x) in out.iter().enumerate() {
            assert_eq!(*x, (from + k as u64) as f32);
        }
        let s = m.stretches();
        assert_eq!(s.len(), 1);
        assert_eq!((s[0].from, s[0].playhead), (m.oldest(), m.oldest()));
        // Wholly gone, and beyond the end.
        out.clear();
        assert_eq!(m.read(0, 0, 10, &mut out), 10);
        assert_eq!(m.read(0, at, at + 99, &mut out), at);
        assert_eq!(m.read(5, 0, at, &mut out), at, "a channel it has not got");
        assert!(out.is_empty());
    }

    #[test]
    fn keys_are_kept_with_the_frame_they_came_on() {
        let m = Memory::new(0, 1.0, 44_100.0);
        let mut last = Last::default();
        let on = RawMidi {
            frame: 0,
            data: [0x90, 60, 100],
            len: 3,
        };
        block(&m, &mut last, 64, 0.0, false, 0);
        m.key(&on, 0);
        block(&m, &mut last, 64, 0.0, false, 0);
        let keys = m.keys(0, 1_000);
        assert_eq!(keys.len(), 1);
        assert_eq!((keys[0].0, keys[0].1.data, keys[0].1.len), (64, on.data, 3));
        assert!(m.keys(65, 1_000).is_empty());
        // More than it holds: the newest are the ones kept, in order.
        for _ in 0..KEYS * 2 {
            m.key(&on, 0);
            block(&m, &mut last, 1, 0.0, false, 0);
        }
        let keys = m.keys(0, u64::MAX);
        assert!(keys.len() < KEYS && keys.len() > KEYS / 2);
        assert!(keys.windows(2).all(|w| w[0].0 < w[1].0));
    }

    #[test]
    fn odd_shapes_are_a_memory_and_not_a_panic() {
        for (channels, seconds, rate) in [
            (0, 0.0, 0.0),
            (1, f32::NAN, f32::NAN),
            (64, 0.01, 8_000.0),
            (2, -5.0, 192_000.0),
        ] {
            let m = Memory::new(channels, seconds, rate);
            let mut last = Last::default();
            // Narrower and wider than it was made for, and short of frames.
            m.remember(7, &[0.5; 21], 3, 7, true, 0, false, &mut last);
            m.remember(9, &[0.5; 2], 1, 2, true, 7, true, &mut last);
            m.remember(1, &[], 0, 0, false, 16, false, &mut last);
            assert_eq!(m.now(), 17);
            assert_eq!(m.stretches().len(), 3);
            let mut out = Vec::new();
            m.latest(0, 4096, &mut out);
            assert_eq!(out.len(), if channels > 0 { 17 } else { 0 });
        }
    }
}
