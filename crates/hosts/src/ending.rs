//! **How a plugin ends**, whatever its format.
//!
//! An instance is in two halves: the engine's, which plays it, and the session's,
//! which has its editor and its state. Either may go first, and neither is the
//! one to take the plugin apart. The session's half comes here instead, and the
//! plugin ends by three rules. None of them is about any one plugin.
//!
//! 1. **On the thread that made it, once the engine's half has gone.** CLAP and
//!    VST3 say so, and toolkits insist: drumkv1 deletes a `QApplication` with its
//!    last instance, and on the engine's disposal thread that ended the program.
//! 2. **After a [rest](REST).** A plugin may have a thread of its own, still busy
//!    with what the last block set off. DrumSynth and EQinox look at their queue
//!    of moved knobs every 20 ms, and the knobs in it belonged to the instance.
//! 3. **Never the last one of its binary.** With the last one a toolkit shuts
//!    down, and starts again for the next, and few have tried that: JUCE in
//!    Conduit frees its fonts twice, the base of those same two goes on using a
//!    thread it has deleted, and TAL-Dub-3 came back to a heap it had damaged,
//!    one run in twenty. Other hosts hide it by unloading the binary. We
//!    cannot, because some leave a destructor to run when a thread ends (the x42
//!    ones do), and our audio threads come and go. So the last one waits for
//!    another to take its place. The cost is the memory of one instance for each
//!    plugin that was used and then removed.
//!
//! [`tidy`] does the ending, one plugin a call, so closing a project of forty is
//! not one long frame.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::ThreadId;
use std::time::{Duration, Instant};

/// How long a plugin nobody plays is left alone before it is taken apart.
const REST: Duration = Duration::from_millis(500);

/// What is left of a plugin when the session has let go of it. Its `Drop` is the
/// format's own teardown, and runs on the thread that made it.
pub trait Remains: Send {
    /// Whether the engine's half has gone too.
    fn alone(&mut self) -> bool;
}

/// Held by the engine's half, for [`Remains::alone`] to ask after. Declared last
/// there, so that it goes last.
#[cfg(any(feature = "clap", feature = "vst3"))]
pub(crate) type Half = Arc<()>;

/// Whether the half that had the other one has gone, and all it did is visible.
#[cfg(any(feature = "clap", feature = "vst3"))]
pub(crate) fn gone(half: &mut Half) -> bool {
    Arc::get_mut(half).is_some()
}

struct Leaving {
    home: ThreadId,
    binary: Arc<Path>,
    /// Since when nobody has had it.
    resting: Option<Instant>,
    remains: Box<dyn Remains>,
}

#[derive(Default)]
struct Book {
    /// How many instances there are of each binary, the leaving ones included.
    made: BTreeMap<Arc<Path>, usize>,
    leaving: Vec<Leaving>,
}

static BOOK: Mutex<Book> = Mutex::new(Book {
    made: BTreeMap::new(),
    leaving: Vec::new(),
});
/// Whether any are leaving, which is asked every frame.
static ANY: AtomicBool = AtomicBool::new(false);

fn book() -> MutexGuard<'static, Book> {
    BOOK.lock().unwrap_or_else(|e| e.into_inner())
}

/// Where an instance has to go to end. Every instance has one of its own.
pub(crate) struct Home {
    thread: ThreadId,
    binary: Arc<Path>,
}

impl Home {
    /// For an instance of `binary` that has just been made, on this thread.
    pub fn new(binary: impl Into<PathBuf>) -> Self {
        let binary: Arc<Path> = binary.into().into();
        *book().made.entry(Arc::clone(&binary)).or_default() += 1;
        Self {
            thread: std::thread::current().id(),
            binary,
        }
    }

    /// The instance is finished with. From any thread but the audio thread.
    pub fn send(&self, remains: Box<dyn Remains>) {
        book().leaving.push(Leaving {
            home: self.thread,
            binary: Arc::clone(&self.binary),
            resting: None,
            remains,
        });
        ANY.store(true, Ordering::Release);
    }
}

/// End a plugin that is due to, if this is its thread. Called every frame.
pub(crate) fn tidy() {
    if ANY.load(Ordering::Acquire) {
        let due = due(Instant::now());
        // With the book closed: this runs the plugin's own teardown.
        drop(due);
    }
}

fn due(now: Instant) -> Option<Leaving> {
    let here = std::thread::current().id();
    let mut book = book();
    let Book { made, leaving } = &mut *book;
    for l in leaving.iter_mut().filter(|l| l.home == here) {
        if l.resting.is_none() && l.remains.alone() {
            l.resting = Some(now);
        }
    }
    let k = leaving.iter().position(|l| {
        l.home == here
            && l.resting.is_some_and(|since| now - since >= REST)
            && made.get(&l.binary).is_some_and(|&n| n > 1)
    })?;
    let out = leaving.remove(k);
    if let Some(n) = made.get_mut(&out.binary) {
        *n -= 1;
    }
    ANY.store(!leaving.is_empty(), Ordering::Release);
    Some(out)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::atomic::AtomicU32;

    /// A plugin that counts how often it is taken apart.
    struct Counted(Arc<AtomicU32>, Half);
    impl Remains for Counted {
        fn alone(&mut self) -> bool {
            gone(&mut self.1)
        }
    }
    impl Drop for Counted {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// End everything of this thread's that may end, as if time had passed.
    pub(crate) fn settle() {
        let now = Instant::now();
        drop(due(now));
        while let Some(it) = due(now + REST) {
            drop(it);
        }
    }

    /// How many of this thread's are still waiting to.
    pub(crate) fn left() -> usize {
        let here = std::thread::current().id();
        let book = book();
        book.leaving.iter().filter(|l| l.home == here).count()
    }

    /// `made` instances of a binary only this test knows, all let go of by the
    /// session, and the engine's half of each.
    fn let_go(name: &str, made: usize) -> (Arc<AtomicU32>, Vec<Half>) {
        let ended = Arc::new(AtomicU32::new(0));
        let homes: Vec<Home> = (0..made).map(|_| Home::new(name)).collect();
        let halves = homes.iter().map(|home| {
            let half = Half::default();
            home.send(Box::new(Counted(Arc::clone(&ended), Arc::clone(&half))));
            half
        });
        let halves = halves.collect();
        (ended, halves)
    }

    #[test]
    fn a_plugin_the_engine_still_plays_is_not_taken_apart() {
        let (ended, mut halves) = let_go("/ending/played", 2);
        settle();
        assert_eq!(ended.load(Ordering::SeqCst), 0);
        halves.pop();
        settle();
        assert_eq!(ended.load(Ordering::SeqCst), 1, "only the one let go of");
    }

    #[test]
    fn a_plugin_rests_before_it_ends() {
        let (ended, halves) = let_go("/ending/rests", 2);
        drop(halves);
        let now = Instant::now();
        assert!(
            due(now).is_none(),
            "its rest begins here, not when it was sent"
        );
        assert!(due(now + REST / 2).is_none());
        drop(due(now + REST));
        assert_eq!(ended.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn the_last_of_a_binary_waits_for_another_to_take_its_place() {
        let (ended, halves) = let_go("/ending/last", 1);
        drop(halves);
        settle();
        assert_eq!(ended.load(Ordering::SeqCst), 0);
        let _next = Home::new("/ending/last");
        settle();
        assert_eq!(ended.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_plugin_ends_on_the_thread_that_made_it_and_no_other() {
        let (ended, halves) = let_go("/ending/home", 2);
        drop(halves);
        std::thread::spawn(settle).join().unwrap();
        assert_eq!(ended.load(Ordering::SeqCst), 0);
        settle();
        assert_eq!(ended.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn closing_a_project_ends_one_plugin_a_frame() {
        let (ended, halves) = let_go("/ending/many", 40);
        drop(halves);
        let now = Instant::now();
        drop(due(now));
        for frame in 1..=39 {
            drop(due(now + REST));
            assert_eq!(ended.load(Ordering::SeqCst), frame);
        }
    }

    /// Asked every frame, with the last of every plugin ever used waiting.
    #[test]
    fn a_frame_with_nothing_to_end_costs_no_allocation() {
        let (_ended, halves) = let_go("/ending/idle", 1);
        drop(halves);
        settle();
        let (_, report) = applause_rt::alloc::count_allocs(tidy);
        assert_eq!(report.count, 0, "{report}");
    }
}
