//! **Handing a running processor something new** that is not a number.
//!
//! A parameter reaches the audio thread as an id and a value. A drawn wave, or
//! a table of steps, does not fit in one, and has to be worked out before it
//! can be played. So the thread that did the drawing does the working out, and
//! leaves the finished thing in an [`Inbox`]; the processor looks there at the
//! start of a block, takes what it finds, and leaves what it had been using
//! behind to be freed by whoever comes next. Neither waits for the other, and
//! the audio thread neither allocates nor frees.
//!
//! [`TakesState`] is the same thing seen from a session, which has only bytes:
//! the state a project keeps for the processor.

use std::sync::atomic::{AtomicPtr, Ordering};
use std::sync::Arc;

/// A recording that has been read, for a processor that plays some. It is
/// whoever read it that holds it: a processor keeps the `Arc` and copies
/// nothing.
pub trait Recording: Send + Sync {
    /// One is played to both sides; past two are not heard.
    fn channels(&self) -> usize;

    /// Every channel is as long as this.
    fn frames(&self) -> usize;

    /// Its samples, at the rate the processor was prepared for unless
    /// [`rate`](Self::rate) says another; nothing for a channel it does not
    /// have.
    fn channel(&self, c: usize) -> &[f32];

    /// Samples a second. Nought, which is what most are given, is the rate the
    /// processor was prepared for; the sampler, which reads a recording at every
    /// pitch, is given it as it was recorded, and turns it only once.
    fn rate(&self) -> f32 {
        0.0
    }
}

/// A processor whose state is more than its parameters, and which can be given
/// a new one while it plays. See
/// [`Plugin::takes_state`](crate::Plugin::takes_state).
pub trait TakesState: Send + Sync {
    /// Play from this from now on; `None` is how the processor starts out.
    /// Off the audio thread.
    fn put_state(&self, state: Option<&[u8]>);

    /// The recordings it plays, in the order the project lists them, which is
    /// how a state names one. `None` is one that could not be read: its place
    /// is kept, and it is silent. Off the audio thread; whenever they are not
    /// what they were, and always before the [`put_state`](Self::put_state)
    /// that goes with them, so nothing need be made of them until then.
    fn put_sounds(&self, _sounds: &[Option<Arc<dyn Recording>>]) {}

    /// Whether [`foretell`](Self::foretell) does anything. Asked once, when the
    /// processor is made; one that says no is never told.
    fn looks_ahead(&self) -> bool {
        false
    }

    /// The notes its track will send it, from the beginning of the song to the
    /// end, each time they change: for a voice that needs longer to work a
    /// phrase out than the time between being asked for it and having to sing
    /// it. Off the audio thread, and not to be kept waiting: whatever takes
    /// long is for a thread of its own.
    ///
    /// It is told what is written down. What is played on a keyboard, or by the
    /// looper, comes unannounced.
    fn foretell(&self, _notes: &[Foretold]) {}

    /// How much of what it was [foretold](Self::foretell) is still being worked
    /// out. Played now, that would be silent; a render to a file waits until
    /// there is none. Off the audio thread.
    fn waiting(&self) -> usize {
        0
    }

    /// Whether something a parameter asked for in the block just gone is still
    /// being worked out. While the song plays nobody asks, and it comes when it
    /// comes; a render to a file does after every block, and waits until it is
    /// there, so that a parameter that is automated lands in the same place each
    /// time. Off the audio thread, or on what stands in for it.
    fn catching_up(&self) -> bool {
        false
    }

    /// Itself, for an editor that knows which processor this is and has more to
    /// ask it.
    fn any(&self) -> Option<&dyn std::any::Any> {
        None
    }
}

/// A note that is coming. See [`TakesState::foretell`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Foretold {
    /// When it begins, in samples from the beginning of the song.
    pub at: u64,
    pub pitch: u8,
    /// How long it lasts, in samples: what its
    /// [`NoteEvent::Length`](crate::NoteEvent::Length) will say.
    pub samples: u32,
    /// What is written on it.
    pub mark: String,
    /// Whether it is one phrase with a note before it, and goes on from that:
    /// see [`NoteEvent::Slur`](crate::NoteEvent::Slur).
    pub slurred: bool,
}

/// Where one thing is left for the audio thread. The newest is the one that
/// counts: what was never collected is dropped by the next delivery.
pub struct Inbox<T> {
    next: AtomicPtr<T>,
    spent: AtomicPtr<T>,
}

impl<T: Send> Inbox<T> {
    pub fn new() -> Self {
        Self {
            next: AtomicPtr::default(),
            spent: AtomicPtr::default(),
        }
    }

    /// Leave `thing` to be taken. Allocates and frees: never on the audio
    /// thread.
    pub fn put(&self, thing: Box<T>) {
        free(&self.next, Box::into_raw(thing));
        // After, so that there is always room for the processor to leave what
        // it was using: it will not take `next` until there is.
        free(&self.spent, std::ptr::null_mut());
    }

    /// Whether anything is there to be taken.
    pub fn waits(&self) -> bool {
        !self.next.load(Ordering::Relaxed).is_null()
    }

    /// Change `mine` for what was left, if anything was. Whether it was. On one
    /// thread at a time, the one that plays.
    pub fn take(&self, mine: &mut Box<T>) -> bool {
        if self.next.load(Ordering::Relaxed).is_null()
            || !self.spent.load(Ordering::Acquire).is_null()
        {
            return false;
        }
        let new = self.next.swap(std::ptr::null_mut(), Ordering::Acquire);
        if new.is_null() {
            return false;
        }
        // SAFETY: `new` came from `Box::into_raw` in `put`, and the swap that
        // took it out of `next` makes this its only owner.
        let old = std::mem::replace(mine, unsafe { Box::from_raw(new) });
        // Only this thread fills `spent`, and it was empty above.
        self.spent.store(Box::into_raw(old), Ordering::Release);
        true
    }
}

impl<T: Send> Default for Inbox<T> {
    fn default() -> Self {
        Self::new()
    }
}

/// Put `new` in `slot` and drop what was there.
fn free<T>(slot: &AtomicPtr<T>, new: *mut T) {
    let old = slot.swap(new, Ordering::AcqRel);
    if !old.is_null() {
        // SAFETY: everything in a slot came from `Box::into_raw`, and the swap
        // that took it out makes this its only owner.
        drop(unsafe { Box::from_raw(old) });
    }
}

impl<T> Drop for Inbox<T> {
    fn drop(&mut self) {
        free(&self.next, std::ptr::null_mut());
        free(&self.spent, std::ptr::null_mut());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::sync::Arc;

    /// Counts itself.
    struct Thing(u32, Arc<AtomicUsize>);
    impl Thing {
        fn new(n: u32, alive: &Arc<AtomicUsize>) -> Box<Self> {
            alive.fetch_add(1, Ordering::SeqCst);
            Box::new(Thing(n, alive.clone()))
        }
    }
    impl Drop for Thing {
        fn drop(&mut self) {
            self.1.fetch_sub(1, Ordering::SeqCst);
        }
    }

    #[test]
    fn the_newest_is_taken_once_and_nothing_is_lost_or_kept() {
        let alive = Arc::new(AtomicUsize::new(0));
        let inbox = Inbox::new();
        let mut mine = Thing::new(0, &alive);
        assert!(!inbox.take(&mut mine));
        for n in 1..=3 {
            inbox.put(Thing::new(n, &alive));
        }
        assert!(inbox.take(&mut mine));
        assert_eq!(mine.0, 3);
        assert!(!inbox.take(&mut mine));
        // What it was using waits to be freed by the next to come.
        assert_eq!(alive.load(Ordering::SeqCst), 2);
        inbox.put(Thing::new(4, &alive));
        assert!(inbox.take(&mut mine));
        drop((inbox, mine));
        assert_eq!(alive.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn two_threads_can_be_at_it_at_once() {
        let alive = Arc::new(AtomicUsize::new(0));
        let inbox = Arc::new(Inbox::new());
        let mut mine = Thing::new(0, &alive);
        let putting = {
            let (inbox, alive) = (inbox.clone(), alive.clone());
            std::thread::spawn(move || {
                for n in 1..=20_000 {
                    inbox.put(Thing::new(n, &alive));
                }
            })
        };
        let mut last = 0;
        while !putting.is_finished() || inbox.take(&mut mine) {
            inbox.take(&mut mine);
            assert!(mine.0 >= last);
            last = mine.0;
        }
        putting.join().unwrap();
        assert_eq!(mine.0, 20_000);
        drop((inbox, mine));
        assert_eq!(alive.load(Ordering::SeqCst), 0);
    }
}
