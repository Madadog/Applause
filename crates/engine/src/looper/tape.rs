//! **What a loop is recorded onto**: memory made beforehand by the session,
//! written by the audio thread, and readable by both at once.
//!
//! Ordinary recording streams samples away to a worker, because nobody needs
//! them again until the take ends. A loop is needed again the sample after it
//! closes, and the picture of it is wanted while it is still being played, so
//! here the two threads look at the same memory. Every sample is a relaxed
//! atomic, which costs what a plain one does; a reader may see a sample that is
//! about to be added to, never half of one.
//!
//! A [`Tape`] is a row of chunks that the session goes on filling in while a
//! recording runs ([`Tape::extend`]), so how long a loop may be does not have
//! to be known when it starts. Running off the end of what has been filled in
//! is not a fault to be waited out: the recording closes there.

use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Arc, OnceLock};

use applause_plugin::NoteEvent;

/// Frames in a chunk: about two thirds of a second.
const CHUNK: usize = 1 << 15;
/// The most chunks a tape can have: a little over eleven minutes at 48 kHz.
const CHUNKS: usize = 1024;
/// Events a tape of notes holds. Past it new notes are refused and the ends of
/// the ones already there are still written.
const EVENTS: usize = 8192;
/// Room kept for those ends.
const ENDS: usize = 512;

type Chunk = Box<[AtomicU32]>;

/// Audio, one or two channels.
pub struct Tape {
    channels: usize,
    chunks: Box<[OnceLock<Chunk>]>,
    /// Chunks filled in so far.
    ready: AtomicUsize,
    /// Frames from the front that have been reached.
    written: AtomicUsize,
}

impl Tape {
    /// With memory for `frames` already there.
    pub fn new(channels: usize, frames: usize) -> Arc<Self> {
        let tape = Self {
            channels: channels.clamp(1, 2),
            chunks: (0..CHUNKS).map(|_| OnceLock::new()).collect(),
            ready: AtomicUsize::new(0),
            written: AtomicUsize::new(0),
        };
        tape.extend(frames);
        Arc::new(tape)
    }

    pub fn channels(&self) -> usize {
        self.channels
    }

    /// Make sure there is memory for `frames`, as far as a tape can go. Not on
    /// the audio thread.
    pub fn extend(&self, frames: usize) {
        let want = frames.div_ceil(CHUNK).min(CHUNKS);
        for k in self.ready.load(Acquire)..want {
            // Written to rather than only asked for, so the pages are there
            // before the audio thread touches them.
            let chunk: Chunk = (0..CHUNK * self.channels)
                .map(|_| AtomicU32::new(0))
                .collect();
            let _ = self.chunks[k].set(chunk);
            self.ready.store(k + 1, Release);
        }
    }

    /// How many frames there is memory for.
    pub fn ready(&self) -> usize {
        self.ready.load(Acquire) * CHUNK
    }

    /// How far it has been written.
    pub fn written(&self) -> usize {
        self.written.load(Acquire)
    }

    pub(crate) fn reach(&self, frames: usize) {
        self.written.fetch_max(frames, Release);
    }

    #[inline]
    fn chunk(&self, frame: usize) -> Option<(&[AtomicU32], usize)> {
        let chunk = self.chunks.get(frame / CHUNK)?.get()?;
        Some((chunk, frame % CHUNK))
    }

    /// The frame at `frame`, or silence where there is nothing.
    #[inline]
    pub fn frame(&self, frame: usize) -> (f32, f32) {
        let Some((chunk, at)) = self.chunk(frame) else {
            return (0.0, 0.0);
        };
        let read = |i: usize| f32::from_bits(chunk[i].load(Relaxed));
        match self.channels {
            1 => {
                let s = read(at);
                (s, s)
            }
            _ => (read(at * 2), read(at * 2 + 1)),
        }
    }

    /// Put `(l, r)` at `frame`, keeping `keep` of what is there. `false` if
    /// there is no memory there.
    #[inline]
    pub(crate) fn put(&self, frame: usize, (l, r): (f32, f32), keep: f32) -> bool {
        let Some((chunk, at)) = self.chunk(frame) else {
            return false;
        };
        let put = |i: usize, s: f32| {
            let was = match keep == 0.0 {
                true => 0.0,
                false => f32::from_bits(chunk[i].load(Relaxed)) * keep,
            };
            chunk[i].store((was + s).to_bits(), Relaxed);
        };
        match self.channels {
            1 => put(at, l),
            _ => {
                put(at * 2, l);
                put(at * 2 + 1, r);
            }
        }
        true
    }

    /// `frames` of it from `from`, a vector a channel, for whoever is making a
    /// take of it.
    pub fn read(&self, from: usize, frames: usize) -> Vec<Vec<f32>> {
        let mut out = vec![Vec::with_capacity(frames); self.channels];
        for f in from..from + frames {
            let (l, r) = self.frame(f);
            out[0].push(l);
            if let Some(right) = out.get_mut(1) {
                right.push(r);
            }
        }
        out
    }
}

/// Notes, each at a position in beats from the top of the loop they were
/// played over, not wrapped: one played two laps in is two laps along.
pub struct NoteTape {
    events: Box<[(AtomicU64, AtomicU64)]>,
    len: AtomicUsize,
}

impl Default for NoteTape {
    fn default() -> Self {
        Self {
            events: (0..EVENTS)
                .map(|_| (AtomicU64::new(0), AtomicU64::new(0)))
                .collect(),
            len: AtomicUsize::new(0),
        }
    }
}

impl NoteTape {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn len(&self) -> usize {
        self.len.load(Acquire)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The `i`th event and where it is.
    #[inline]
    pub fn get(&self, i: usize) -> Option<(f64, NoteEvent)> {
        if i >= self.len() {
            return None;
        }
        let (at, ev) = &self.events[i];
        let word = ev.load(Relaxed);
        let (pitch, velocity) = ((word >> 32) as u8, f32::from_bits(word as u32));
        let channel = (word >> 41) as u8;
        let ev = match word >> 40 & 1 {
            0 => NoteEvent::Off { frame: 0, pitch, channel },
            _ => NoteEvent::On {
                frame: 0,
                pitch,
                velocity,
                channel,
            },
        };
        Some((f64::from_bits(at.load(Relaxed)), ev))
    }

    pub fn events(&self) -> impl Iterator<Item = (f64, NoteEvent)> + '_ {
        (0..self.len()).filter_map(|i| self.get(i))
    }

    /// A note begins. `false` if there is no more room for one.
    pub(crate) fn on(&self, at: f64, (channel, pitch): (u8, u8), velocity: f32) -> bool {
        let kind = 1 << 40 | u64::from(channel) << 41;
        self.len() < EVENTS - ENDS && self.push(at, kind, pitch, velocity)
    }

    pub(crate) fn off(&self, at: f64, (channel, pitch): (u8, u8)) -> bool {
        self.push(at, u64::from(channel) << 41, pitch, 0.0)
    }

    /// Move the `i`th event.
    pub(crate) fn shift(&self, i: usize, to: f64) {
        self.events[i].0.store(to.to_bits(), Relaxed);
    }

    fn push(&self, at: f64, kind: u64, pitch: u8, velocity: f32) -> bool {
        let i = self.len.load(Relaxed);
        let Some(slot) = self.events.get(i) else {
            return false;
        };
        slot.0.store(at.to_bits(), Relaxed);
        let word = kind | u64::from(pitch) << 32 | u64::from(velocity.to_bits());
        slot.1.store(word, Relaxed);
        self.len.store(i + 1, Release);
        true
    }
}

/// Whichever of the two a recording is made on.
#[derive(Clone)]
pub enum Reel {
    Audio(Arc<Tape>),
    Notes(Arc<NoteTape>),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tape_grows_while_it_is_shared() {
        let tape = Tape::new(2, 10);
        assert_eq!(tape.ready(), CHUNK);
        assert!(tape.put(CHUNK - 1, (0.5, -0.5), 0.0));
        assert!(!tape.put(CHUNK, (0.5, -0.5), 0.0), "no memory there yet");
        tape.extend(CHUNK + 1);
        assert!(tape.put(CHUNK, (0.25, 0.0), 0.0));
        assert_eq!(
            tape.read(CHUNK - 1, 2),
            [vec![0.5, 0.25], vec![-0.5, 0.0]],
            "across the join"
        );
    }

    #[test]
    fn what_is_put_on_a_tape_can_be_added_to() {
        let tape = Tape::new(1, 10);
        tape.put(3, (0.5, 9.0), 0.0);
        tape.put(3, (0.25, 9.0), 0.5);
        assert_eq!(tape.frame(3), (0.5, 0.5));
    }

    #[test]
    fn notes_come_back_as_they_went_in() {
        let tape = NoteTape::new();
        tape.on(1.5, (9, 60), 0.75);
        tape.off(2.5, (9, 60));
        let got: Vec<_> = tape.events().collect();
        let on = NoteEvent::On {
            frame: 0,
            pitch: 60,
            velocity: 0.75,
            channel: 9,
        };
        let off = NoteEvent::Off {
            frame: 0,
            pitch: 60,
            channel: 9,
        };
        assert_eq!(got, [(1.5, on), (2.5, off)]);
    }

    #[test]
    fn a_full_tape_still_ends_its_notes() {
        let tape = NoteTape::new();
        while tape.on(0.0, (0, 60), 1.0) {}
        assert!(tape.off(1.0, (0, 60)));
    }
}
