//! **Watching a processor work** — what it is doing to the sound right now, in
//! its own numbers, for an editor to draw.
//!
//! How far a compressor has turned the sound down, or where a delay's echo has
//! got to, cannot be read off the audio: it has to be told. A processor that
//! has something to tell owns a [`Watch`] and hands it out once, before it goes
//! live ([`Plugin::watch`](crate::Plugin::watch)); from then on the audio
//! thread writes into it and an editor reads, with nothing between them but
//! atomics.
//!
//! * **Off until somebody looks.** [`on`](Watch::on) is one relaxed load a
//!   block, and a processor that finds it false does nothing more. Looking is
//!   a level, not an event: an editor says so every frame it is open, through
//!   the session, and it goes off when nobody does.
//! * **Wait-free both ways.** Readings go round a ring of plain words. The
//!   writer never waits for a reader; a reader who falls a whole ring behind
//!   loses the oldest, and one who is overtaken while reading throws that part
//!   away.
//! * **One word back.** An editor can [`ask`](Watch::ask) for something that
//!   is not a setting and must not be saved or undone (an equalizer's "let me
//!   hear only this band" while a key is held). It is gone the moment nobody
//!   is watching.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;

/// Readings kept: at one every 128 samples, five seconds at 48 kHz.
pub const READINGS: usize = 2048;

/// One processor's readings. See the [module](self).
#[derive(Debug)]
pub struct Watch {
    on: AtomicBool,
    asked: AtomicU32,
    width: usize,
    /// Readings written since the beginning.
    written: AtomicU64,
    ring: Box<[AtomicU32]>,
}

impl Watch {
    /// For readings of `width` numbers each.
    pub fn new(width: usize) -> Arc<Self> {
        let width = width.max(1);
        Arc::new(Self {
            on: AtomicBool::new(false),
            asked: AtomicU32::new(0),
            width,
            written: AtomicU64::new(0),
            ring: (0..width * READINGS).map(|_| AtomicU32::new(0)).collect(),
        })
    }

    /// How many numbers a reading has.
    pub fn width(&self) -> usize {
        self.width
    }

    // -- the processor's side, on the audio thread --

    /// Whether anybody is looking.
    #[inline]
    pub fn on(&self) -> bool {
        self.on.load(Ordering::Relaxed)
    }

    /// What the editor is asking for, 0 being nothing. What the numbers mean
    /// is between the processor and its editor.
    #[inline]
    pub fn asked(&self) -> u32 {
        match self.on() {
            true => self.asked.load(Ordering::Relaxed),
            false => 0,
        }
    }

    /// Put a reading in the ring. One thread at a time, which is the audio
    /// thread's nature. Anything past [`width`](Self::width) is left out.
    pub fn tell(&self, reading: &[f32]) {
        let n = self.written.load(Ordering::Relaxed);
        let at = (n % READINGS as u64) as usize * self.width;
        for (cell, x) in self.ring[at..at + self.width].iter().zip(reading) {
            cell.store(x.to_bits(), Ordering::Relaxed);
        }
        self.written.store(n + 1, Ordering::Release);
    }

    // -- the editor's side --

    /// Look, and ask for `asked` — or stop looking.
    pub fn look(&self, on: bool, asked: u32) {
        self.asked.store(asked, Ordering::Relaxed);
        self.on.store(on, Ordering::Relaxed);
    }

    /// Readings written since the processor was made.
    pub fn written(&self) -> u64 {
        self.written.load(Ordering::Acquire)
    }

    /// Every reading since `seen`, oldest first, and `seen` moved up to now.
    /// The ones a slow reader has lost are skipped.
    pub fn read(&self, seen: &mut u64, mut each: impl FnMut(&[f32])) {
        let now = self.written();
        // A margin for the writer, who may be in the oldest one already.
        let kept = READINGS as u64 - 8;
        let mut k = (*seen).min(now).max(now.saturating_sub(kept));
        let mut reading = vec![0.0f32; self.width];
        while k < now {
            let at = (k % READINGS as u64) as usize * self.width;
            for (x, cell) in reading.iter_mut().zip(&self.ring[at..at + self.width]) {
                *x = f32::from_bits(cell.load(Ordering::Relaxed));
            }
            // Written over while it was being read: not a reading any more.
            if self.written() - k < READINGS as u64 {
                each(&reading);
            }
            k += 1;
        }
        *seen = now;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readings_arrive_in_order_and_once() {
        let w = Watch::new(2);
        let mut seen = 0;
        let mut got = Vec::new();
        for k in 0..5 {
            w.tell(&[k as f32, -(k as f32)]);
        }
        w.read(&mut seen, |r| got.push((r[0], r[1])));
        assert_eq!(got.len(), 5);
        assert_eq!(got[3], (3.0, -3.0));
        w.tell(&[5.0, -5.0]);
        got.clear();
        w.read(&mut seen, |r| got.push((r[0], r[1])));
        assert_eq!(got, [(5.0, -5.0)]);
    }

    #[test]
    fn a_reader_far_behind_gets_the_newest_there_are() {
        let w = Watch::new(1);
        for k in 0..READINGS * 3 {
            w.tell(&[k as f32]);
        }
        let (mut seen, mut got) = (0, Vec::new());
        w.read(&mut seen, |r| got.push(r[0]));
        assert!(got.len() > READINGS - 16 && got.len() <= READINGS);
        assert_eq!(got.last(), Some(&((READINGS * 3 - 1) as f32)));
        assert!(got.windows(2).all(|w| w[1] == w[0] + 1.0));
    }

    #[test]
    fn nothing_is_asked_once_nobody_is_looking() {
        let w = Watch::new(1);
        assert!(!w.on());
        w.look(true, 3);
        assert_eq!(w.asked(), 3);
        w.look(false, 3);
        assert_eq!(w.asked(), 0);
    }
}
