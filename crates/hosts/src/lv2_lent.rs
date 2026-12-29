//! **An LV2 instance, lent to its editor.**
//!
//! Some editors will not open without a pointer to the running plugin
//! (`instance-access`): those built with JUCE, and those built with DPF that
//! read their plugin directly. That pointer is good for as long as the instance
//! is, and the instance belongs to the engine, which lets go of it whenever a
//! program retires it. An editor still open then would be reading freed memory.
//!
//! So neither side is trusted to be first. The engine's half holds the instance
//! in a [`Running`], an editor holds a [`Loan`], and the instance is let go of by
//! **whichever of the two goes last**. Every way a plugin can go (its slot
//! replaced, an undo, its track deleted, the project closed, a new sample rate,
//! quitting) ends in dropping a `Running`, so none of them can be forgotten.
//! The session closes the editor first in all of them, and this is for the one
//! it will not have thought of.
//!
//! **Threads.** The audio thread runs the instance and takes no lock here: a
//! `Running` locks only in its `Drop`, and nothing is dropped on the audio
//! thread. That the editor reads the instance while it runs is what the plugin
//! asked for, and is the plugin's to get right, as in every host.
//!
//! Where it goes from there, and when it is taken apart, is [`crate::ending`]'s.

use std::ffi::{c_char, c_void};
use std::mem::ManuallyDrop;
use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::ending::{Home, Remains};

/// `data_access` in `LV2_Extension_Data_Feature`, and `extension_data` in the
/// plugin's own descriptor, which is what goes there.
pub(crate) type ExtensionData = unsafe extern "C" fn(*const c_char) -> *const c_void;

/// What an editor is told of the instance.
#[derive(Clone, Copy)]
pub(crate) struct Address {
    /// `LV2_Handle`.
    pub handle: *mut c_void,
    pub extension_data: Option<ExtensionData>,
}

// SAFETY: two addresses. What is done with them is [`Loan`]'s business.
unsafe impl Send for Address {}
unsafe impl Sync for Address {}

/// Where the two meet. Parked with the plugin's handle, on the main thread.
pub struct Desk<T> {
    address: Address,
    home: Home,
    /// Whether it has been run.
    begun: AtomicBool,
    state: Mutex<State<T>>,
}

enum State<T> {
    /// The engine has it, and it is lent to an editor or not.
    Running {
        lent: bool,
    },
    /// The engine let go of it while an editor had it.
    Left(T),
    Gone,
}

impl<T: Remains + 'static> Desk<T> {
    /// The instance for an editor to point at. `None` if there is none any
    /// more, or if another editor has it.
    pub(crate) fn lend(self: &Arc<Self>) -> Option<Loan<T>> {
        match &mut *self.lock() {
            State::Running { lent } if !*lent => *lent = true,
            _ => return None,
        }
        Some(Loan {
            desk: Arc::clone(self),
        })
    }

    /// Do `f` with the instance there for as long as it takes, and whether the
    /// engine may be running it by now. `None` if there is none any more.
    pub(crate) fn hold<R>(&self, f: impl FnOnce(Address, bool) -> R) -> Option<R> {
        // Who lets go of it waits for this.
        let state = self.lock();
        match &*state {
            State::Gone => None,
            _ => Some(f(self.address, self.begun.load(Ordering::Acquire))),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State<T>> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The instance, with whoever runs it.
pub(crate) struct Running<T: Remains + 'static> {
    instance: ManuallyDrop<T>,
    desk: Arc<Desk<T>>,
}

impl<T: Remains + 'static> Running<T> {
    /// `address` has to be good for as long as `instance` is, moved or not.
    pub fn new(instance: T, address: Address, home: Home) -> Self {
        Self {
            instance: ManuallyDrop::new(instance),
            desk: Arc::new(Desk {
                address,
                home,
                begun: AtomicBool::new(false),
                state: Mutex::new(State::Running { lent: false }),
            }),
        }
    }

    /// It is about to be run.
    pub fn begin(&self) {
        if !self.desk.begun.load(Ordering::Relaxed) {
            self.desk.begun.store(true, Ordering::Release);
        }
    }

    pub fn desk(&self) -> Arc<Desk<T>> {
        Arc::clone(&self.desk)
    }
}

impl<T: Remains + 'static> Deref for Running<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.instance
    }
}

impl<T: Remains + 'static> DerefMut for Running<T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.instance
    }
}

impl<T: Remains + 'static> Drop for Running<T> {
    fn drop(&mut self) {
        // SAFETY: once, here, and nothing looks at the field again.
        let instance = unsafe { ManuallyDrop::take(&mut self.instance) };
        let mut state = self.desk.lock();
        match &*state {
            State::Running { lent: true } => *state = State::Left(instance),
            _ => {
                *state = State::Gone;
                drop(state);
                self.desk.home.send(Box::new(instance));
            }
        }
    }
}

/// The instance, with an editor. It is there until this is dropped.
pub(crate) struct Loan<T: Remains + 'static> {
    desk: Arc<Desk<T>>,
}

impl<T: Remains + 'static> Loan<T> {
    pub fn address(&self) -> Address {
        self.desk.address
    }
}

impl<T: Remains + 'static> Drop for Loan<T> {
    fn drop(&mut self) {
        let mut state = self.desk.lock();
        let next = match &*state {
            State::Running { .. } => State::Running { lent: false },
            _ => State::Gone,
        };
        let was = std::mem::replace(&mut *state, next);
        drop(state);
        if let State::Left(instance) = was {
            self.desk.home.send(Box::new(instance));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ending::tests::settle;
    use std::sync::atomic::AtomicU32;

    /// Counts how often it was taken apart.
    struct Instance(Arc<AtomicU32>);

    impl Remains for Instance {
        fn alone(&mut self) -> bool {
            true
        }
    }

    impl Drop for Instance {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    const NOWHERE: Address = Address {
        handle: std::ptr::null_mut(),
        extension_data: None,
    };

    /// One, and how often it has been taken apart by now.
    fn running() -> (Running<Instance>, impl Fn() -> u32) {
        static MADE: AtomicU32 = AtomicU32::new(0);
        let binary = format!("/lent/{}", MADE.fetch_add(1, Ordering::SeqCst));
        // Another of the same, or it would wait for one.
        Home::new(&binary);
        let drops = Arc::new(AtomicU32::new(0));
        let running = Running::new(Instance(Arc::clone(&drops)), NOWHERE, Home::new(binary));
        (running, move || {
            settle();
            drops.load(Ordering::SeqCst)
        })
    }

    #[test]
    fn a_plugin_nobody_is_looking_at_goes_when_it_is_let_go_of() {
        let (running, drops) = running();
        let desk = running.desk();
        drop(desk.lend().expect("it is there"));
        assert_eq!(drops(), 0, "an editor that closed took it along");
        drop(running);
        assert_eq!(drops(), 1);
        assert!(desk.lend().is_none(), "there is nothing to point at");
    }

    #[test]
    fn a_plugin_let_go_of_under_its_editor_goes_when_the_editor_does() {
        let (running, drops) = running();
        let desk = running.desk();
        let loan = desk.lend().unwrap();
        // On another thread, as a retired program's plugins may be.
        std::thread::spawn(move || drop(running)).join().unwrap();
        assert_eq!(drops(), 0, "the editor is reading this");
        assert!(desk.lend().is_none(), "nobody else may start to");
        drop(loan);
        assert_eq!(drops(), 1);
        assert!(desk.lend().is_none());
        drop(desk);
        assert_eq!(drops(), 1, "once");
    }

    #[test]
    fn one_editor_at_a_time_has_it_and_the_next_can() {
        let (running, drops) = running();
        let desk = running.desk();
        let loan = desk.lend().unwrap();
        assert!(desk.lend().is_none());
        drop(loan);
        let loan = desk.lend().expect("given back");
        drop(running);
        drop(loan);
        assert_eq!(drops(), 1);
    }

    /// Both at once, from two threads, in whatever order they get there.
    #[test]
    fn however_the_two_race_it_goes_once() {
        for _ in 0..500 {
            let (running, drops) = running();
            let loan = running.desk().lend().unwrap();
            let engine = std::thread::spawn(move || drop(running));
            drop(loan);
            engine.join().unwrap();
            assert_eq!(drops(), 1);
        }
    }
}
