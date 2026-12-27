//! **Numbers too small to matter are none**, for as long as a block takes.
//!
//! What is left of a sound in a filter or an echo gets smaller for ever. Under
//! 1.2e-38 the processor keeps such a number in a form that it needs a hundred
//! times as long to work with, and there it may stay: a compressor on a track
//! that has gone silent would cost more than one that is working. That far down
//! is 750 dB under anything heard, so the processor is asked to make it zero.

/// Asks for it until it is dropped, and puts back what there was: the thread
/// is the audio device's or the session's, and what else it does with its
/// numbers is not up to the engine.
pub(crate) struct Tiny {
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    was: Mode,
}

#[cfg(target_arch = "x86_64")]
type Mode = u32;
/// What is worked out, and what is read.
#[cfg(target_arch = "x86_64")]
const NONE: Mode = 1 << 15 | 1 << 6;

#[cfg(target_arch = "aarch64")]
type Mode = u64;
/// Both of them.
#[cfg(target_arch = "aarch64")]
const NONE: Mode = 1 << 24;

#[cfg(target_arch = "x86_64")]
fn mode() -> Mode {
    let mut mode = 0;
    // SAFETY: it writes the four bytes it is pointed at, and nothing else.
    unsafe {
        std::arch::asm!("stmxcsr [{}]", in(reg) &mut mode, options(nostack, preserves_flags));
    }
    mode
}

#[cfg(target_arch = "x86_64")]
fn set(mode: Mode) {
    // SAFETY: `mode` is what `mode()` said, but for the two bits of `NONE`:
    // how it rounds is as it was, and nothing traps that did not.
    unsafe {
        std::arch::asm!("ldmxcsr [{}]", in(reg) &mode, options(nostack, preserves_flags));
    }
}

#[cfg(target_arch = "aarch64")]
fn mode() -> Mode {
    let mode;
    // SAFETY: it reads a register that every thread has.
    unsafe {
        std::arch::asm!("mrs {}, fpcr", out(reg) mode, options(nomem, nostack, preserves_flags));
    }
    mode
}

#[cfg(target_arch = "aarch64")]
fn set(mode: Mode) {
    // SAFETY: `mode` is what `mode()` said, but for the bit of `NONE`: how it
    // rounds is as it was, and nothing traps that did not.
    unsafe {
        std::arch::asm!("msr fpcr, {}", in(reg) mode, options(nomem, nostack, preserves_flags));
    }
}

impl Tiny {
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    pub(crate) fn none() -> Self {
        let was = mode();
        set(was | NONE);
        Self { was }
    }

    /// On anything else they are what they are, and only slow.
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    pub(crate) fn none() -> Self {
        Self {}
    }
}

#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
impl Drop for Tiny {
    fn drop(&mut self) {
        set(self.was);
    }
}
