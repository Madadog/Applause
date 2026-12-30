//! **A browser's devices**, in the shape of the ones everywhere else.
//!
//! The rest of this crate is written against `cpal` and `midir`. Neither knows
//! this build's system (Emscripten, with threads), so what is used of them is
//! here again by the same names, on Web Audio and Web MIDI, and nothing else in
//! the crate can tell.
//!
//! The JavaScript half is `web/devices.js`, which runs on the page's own
//! thread. The sound itself does not go through it: a [`Ring`] of samples lies
//! in the program's memory, which the browser's audio thread shares
//! (`web/worklet.js`). The engine runs on a thread of ours and keeps that ring
//! filled, so that a late block has what was queued to hide behind.

pub mod cpal;
pub mod midir;

use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

/// Frames in a ring. A power of two, so that positions can go round.
const FRAMES: u32 = 32_768;

/// Samples on their way between two threads, one of which is the browser's.
///
/// `web/worklet.js` reads this by offset: the order of the fields is agreed
/// with it.
#[repr(C)]
pub(crate) struct Ring {
    /// Frames ever written and ever read, going round.
    wrote: AtomicU32,
    read: AtomicU32,
    frames: u32,
    channels: u32,
    data: *mut f32,
}

// SAFETY: `data` is written by one side and read by the other, and `wrote` and
// `read` say which frames are whose.
unsafe impl Sync for Ring {}
unsafe impl Send for Ring {}

impl Ring {
    /// One that is never given back. The browser's audio thread may look at it
    /// once more after it was told to stop, and does not say when it has.
    fn new(channels: u16) -> &'static Self {
        let data = vec![0.0f32; FRAMES as usize * channels as usize].leak();
        Box::leak(Box::new(Self {
            wrote: AtomicU32::new(0),
            read: AtomicU32::new(0),
            frames: FRAMES,
            channels: channels.into(),
            data: data.as_mut_ptr(),
        }))
    }

    fn queued(&self) -> u32 {
        let wrote = self.wrote.load(Ordering::Acquire);
        wrote.wrapping_sub(self.read.load(Ordering::Acquire))
    }

    /// The sample `at`, counted from frame `from`.
    fn slot(&self, from: u32, at: usize) -> *mut f32 {
        let channels = self.channels as usize;
        let frame = (from as usize).wrapping_add(at / channels) % self.frames as usize;
        // SAFETY: within what `new` made.
        unsafe { self.data.add(frame * channels + at % channels) }
    }

    /// Whole frames, for which there has to be room.
    fn put(&self, samples: &[f32]) {
        let wrote = self.wrote.load(Ordering::Relaxed);
        for (at, sample) in samples.iter().enumerate() {
            // SAFETY: not published yet, so this side's.
            unsafe { self.slot(wrote, at).write(*sample) };
        }
        let frames = samples.len() as u32 / self.channels;
        self.wrote
            .store(wrote.wrapping_add(frames), Ordering::Release);
    }

    /// Whole frames, which have to be there.
    fn take(&self, samples: &mut [f32]) {
        let read = self.read.load(Ordering::Relaxed);
        for (at, sample) in samples.iter_mut().enumerate() {
            // SAFETY: published, so this side's until it says it has read it.
            *sample = unsafe { self.slot(read, at).read() };
        }
        let frames = samples.len() as u32 / self.channels;
        self.read
            .store(read.wrapping_add(frames), Ordering::Release);
    }
}

extern "C" {
    fn emscripten_futex_wait(at: *const AtomicU32, value: u32, ms: f64) -> i32;
}

/// Sleep until `at` is something other than `value`, or for so long.
fn wait(at: &AtomicU32, value: u32, most: Duration) {
    // SAFETY: `at` is there for as long as this is.
    unsafe { emscripten_futex_wait(at, value, most.as_secs_f64() * 1e3) };
}
