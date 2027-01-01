//! **Threads that help the audio thread**: what can be worked out side by side is, on as many
//! processor cores as there are.
//!
//! The audio thread hands out a list of things to do, does some of it itself, and goes on when
//! all of it is done ([`Crew::run`]). It never waits for a helper to turn up: one that is late
//! finds nothing left to do. It waits only for what a helper has begun, and so they run at the
//! audio thread's own priority, where the system allows that.
//!
//! Nothing here locks or allocates once the threads are there. A helper that has nothing to do
//! looks out for more for [`AWAKE`], since the next things come right after, and then sleeps
//! until it is woken.

use std::cell::UnsafeCell;
use std::hint::spin_loop;
use std::marker::PhantomData;
use std::ops::{Index, IndexMut};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread::{JoinHandle, Thread};
use std::time::{Duration, Instant};

/// What else whoever helps is to know of the thread it helps, where a processor asks the
/// thread it is run on: how long there is, for one.
pub trait Along: Send + Sync {
    /// A block begins on this thread, which others are going to help.
    fn begins(&self);
    /// This thread is about to help with it.
    fn helps(&self);
}

/// The same things for several threads, each of which sees to it that nobody else has the
/// one it changes: that is what whoever makes this answers for.
pub(crate) struct Reach<'a, T> {
    first: *mut T,
    many: usize,
    of: PhantomData<&'a mut [T]>,
}

impl<'a, T> Reach<'a, T> {
    /// # Safety
    ///
    /// While one of the copies has something out of it that it may change, none has the same.
    pub(crate) unsafe fn new(of: &'a mut [T]) -> Self {
        Self { first: of.as_mut_ptr(), many: of.len(), of: PhantomData }
    }
}

impl<T> Clone for Reach<'_, T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Reach<'_, T> {}

// SAFETY: as sending the things themselves, since each is one thread's at a time; what
// several look at has nothing in it that looking changes.
unsafe impl<T: Send> Send for Reach<'_, T> {}
// SAFETY: as above.
unsafe impl<T: Send> Sync for Reach<'_, T> {}

impl<T> Index<usize> for Reach<'_, T> {
    type Output = T;

    fn index(&self, i: usize) -> &T {
        assert!(i < self.many);
        // SAFETY: there is one, and nobody changes it: see `new`.
        unsafe { &*self.first.add(i) }
    }
}

impl<T> IndexMut<usize> for Reach<'_, T> {
    fn index_mut(&mut self, i: usize) -> &mut T {
        assert!(i < self.many);
        // SAFETY: there is one, and nobody else has it: see `new`.
        unsafe { &mut *self.first.add(i) }
    }
}

/// How long a helper looks out for more before it sleeps. What comes one after another in a
/// block is closer together, and two blocks are further apart.
const AWAKE: Duration = Duration::from_micros(40);

/// How often a helper looks at the clock while it does, in turns.
const TURNS: u32 = 64;

/// After how many blocks the audio thread is asked again what it runs at.
const ASK: u32 = 2000;

/// What a list is: a function to be called with each of `0..many` once, and which helper it
/// is, from 1. The audio thread is 0.
type Work<'a> = dyn Fn(usize, usize) + Sync + 'a;

struct Shared {
    /// Odd while there is a list to help with, and another number for each.
    round: AtomicUsize,
    /// The next of the list nobody has begun.
    next: AtomicUsize,
    many: AtomicUsize,
    /// How many helpers are where they can see the list.
    inside: AtomicUsize,
    work: UnsafeCell<Option<&'static Work<'static>>>,
    over: AtomicBool,
    /// What the audio thread runs at.
    policy: AtomicI32,
    priority: AtomicI32,
    asleep: Vec<AtomicBool>,
    along: Option<Arc<dyn Along>>,
}

// SAFETY: `work` is written only by `Crew::run`, while no helper is inside.
unsafe impl Sync for Shared {}
// SAFETY: as above; the function it points to can be called from any thread.
unsafe impl Send for Shared {}

/// The helpers. Dropped, they end.
pub(crate) struct Crew {
    shared: Arc<Shared>,
    threads: Vec<(Thread, Option<JoinHandle<()>>)>,
    runs: u32,
}

impl Crew {
    /// So many helpers. Fewer if the system will not give as many.
    pub(crate) fn new(helpers: usize, along: Option<Arc<dyn Along>>) -> Self {
        let shared = Arc::new(Shared {
            round: AtomicUsize::new(0),
            next: AtomicUsize::new(0),
            many: AtomicUsize::new(0),
            inside: AtomicUsize::new(0),
            work: UnsafeCell::new(None),
            over: AtomicBool::new(false),
            policy: AtomicI32::new(0),
            priority: AtomicI32::new(0),
            asleep: (0..helpers).map(|_| AtomicBool::new(false)).collect(),
            along,
        });
        let start = |k: usize| {
            let shared = Arc::clone(&shared);
            let thread = std::thread::Builder::new().name(format!("sound {}", k + 2));
            let thread = thread.spawn(move || help(&shared, k)).ok()?;
            Some((thread.thread().clone(), Some(thread)))
        };
        let threads = (0..helpers).map_while(start).collect();
        Self { shared, threads, runs: 0 }
    }

    pub(crate) fn helpers(&self) -> usize {
        self.threads.len()
    }

    /// A block begins on this thread. Before the first [`run`](Self::run) of it.
    pub(crate) fn begin(&mut self) {
        if let Some(along) = &self.shared.along {
            along.begins();
        }
        if self.runs.is_multiple_of(ASK) {
            let (policy, priority) = runs_at();
            self.shared.policy.store(policy, Ordering::Relaxed);
            self.shared.priority.store(priority, Ordering::Relaxed);
        }
        self.runs = self.runs.wrapping_add(1);
    }

    /// Call `work` with each of `0..many`, side by side, and return when all are done. The
    /// second number is who is doing it: no two at once have the same. This thread, which is
    /// 0, does `first` before it does any of them, while the others have begun.
    pub(crate) fn run(&mut self, many: usize, first: &mut dyn FnMut(), work: &Work<'_>) {
        let s = &*self.shared;
        // SAFETY: nobody is inside: the last run waited for that, and a helper that comes in
        // now sees an even round and goes out again without looking. That it lives long
        // enough is seen to below, where this does not return while anybody is inside.
        unsafe {
            *s.work.get() = Some(std::mem::transmute::<&Work<'_>, &'static Work<'static>>(work));
        }
        s.next.store(0, Ordering::Relaxed);
        s.many.store(many, Ordering::Relaxed);
        s.round.fetch_add(1, Ordering::SeqCst);
        // Everybody out again, even if the work panics here.
        let _closed = Closing(s);
        let wanted = many.min(self.threads.len());
        for (asleep, (thread, _)) in s.asleep.iter().zip(&self.threads).take(wanted) {
            if asleep.swap(false, Ordering::SeqCst) {
                thread.unpark();
            }
        }
        first();
        take(s, work, 0);
    }
}

/// The list is closed when this is dropped: nobody comes in any more, and whoever is in has
/// finished.
struct Closing<'a>(&'a Shared);

impl Drop for Closing<'_> {
    fn drop(&mut self) {
        // Nothing more is begun.
        self.0.next.store(usize::MAX / 2, Ordering::SeqCst);
        self.0.round.fetch_add(1, Ordering::SeqCst);
        let mut turns = 0u32;
        while self.0.inside.load(Ordering::SeqCst) != 0 {
            turns += 1;
            // A helper that the system has put aside needs a core to go on.
            match turns < 20_000 {
                true => spin_loop(),
                false => std::thread::yield_now(),
            }
        }
    }
}

impl Drop for Crew {
    fn drop(&mut self) {
        self.shared.over.store(true, Ordering::SeqCst);
        for (thread, _) in &self.threads {
            thread.unpark();
        }
        for (_, thread) in &mut self.threads {
            if let Some(thread) = thread.take() {
                let _ = thread.join();
            }
        }
    }
}

/// Do what nobody has begun until there is nothing.
fn take(s: &Shared, work: &Work<'_>, who: usize) {
    let many = s.many.load(Ordering::Relaxed);
    loop {
        let k = s.next.fetch_add(1, Ordering::SeqCst);
        if k >= many {
            return;
        }
        work(k, who);
    }
}

/// A helper's life.
fn help(s: &Shared, k: usize) {
    let _none = crate::tiny::Tiny::none();
    let mut runs_as = (0, 0);
    let mut seen = 0;
    loop {
        // Look out for a list that has not been seen, and then sleep.
        let since = Instant::now();
        let mut turns = 0u32;
        let round = loop {
            if s.over.load(Ordering::Relaxed) {
                return;
            }
            let round = s.round.load(Ordering::SeqCst);
            if round % 2 == 1 && round != seen {
                break round;
            }
            turns += 1;
            if turns.is_multiple_of(TURNS) && since.elapsed() > AWAKE {
                s.asleep[k].store(true, Ordering::SeqCst);
                // One that was put up before that was not told to wake us.
                let round = s.round.load(Ordering::SeqCst);
                let missed = round % 2 == 1 && round != seen;
                while !missed && s.asleep[k].load(Ordering::SeqCst) {
                    if s.over.load(Ordering::SeqCst) {
                        return;
                    }
                    std::thread::park();
                }
                s.asleep[k].store(false, Ordering::SeqCst);
                break s.round.load(Ordering::SeqCst);
            }
            spin_loop();
        };
        seen = round;
        let wanted = (s.policy.load(Ordering::Relaxed), s.priority.load(Ordering::Relaxed));
        if runs_as != wanted {
            runs_as = wanted;
            run_at(wanted);
        }
        s.inside.fetch_add(1, Ordering::SeqCst);
        // Whoever closes the list waits for those inside after that: so either it is open
        // still, or this sees that it is not.
        let now = s.round.load(Ordering::SeqCst);
        if now % 2 == 1 {
            seen = now;
            // SAFETY: the list is open, and is not taken away while this is inside.
            if let Some(work) = unsafe { *s.work.get() } {
                let out = Out(s);
                if let Some(along) = &s.along {
                    along.helps();
                }
                take(s, work, k + 1);
                drop(out);
                continue;
            }
        }
        s.inside.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Out again, whatever happened.
struct Out<'a>(&'a Shared);

impl Drop for Out<'_> {
    fn drop(&mut self) {
        self.0.inside.fetch_sub(1, Ordering::SeqCst);
    }
}

/// What this thread runs at.
#[cfg(target_os = "linux")]
fn runs_at() -> (i32, i32) {
    let mut param = libc::sched_param { sched_priority: 0 };
    // SAFETY: both ask about the calling thread, and one has somewhere to write.
    unsafe {
        let policy = libc::sched_getscheduler(0);
        libc::sched_getparam(0, &mut param);
        (policy & !libc::SCHED_RESET_ON_FORK, param.sched_priority)
    }
}

/// Run this thread at that, if the system allows it.
#[cfg(target_os = "linux")]
fn run_at((policy, priority): (i32, i32)) {
    let param = libc::sched_param { sched_priority: priority };
    // SAFETY: about the calling thread. Refused, it runs as it did.
    unsafe { libc::sched_setscheduler(0, policy | libc::SCHED_RESET_ON_FORK, &param) };
}

#[cfg(not(target_os = "linux"))]
fn runs_at() -> (i32, i32) {
    (0, 0)
}

#[cfg(not(target_os = "linux"))]
fn run_at(_: (i32, i32)) {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU32;

    #[test]
    fn everything_is_done_once_and_before_it_goes_on() {
        let mut crew = Crew::new(3, None);
        assert_eq!(crew.helpers(), 3);
        let busy: Vec<AtomicBool> = (0..4).map(|_| AtomicBool::new(false)).collect();
        for round in 0..20_000usize {
            let many = round % 9;
            let done: Vec<AtomicU32> = (0..many).map(|_| AtomicU32::new(0)).collect();
            crew.run(many, &mut || {}, &|k, who| {
                assert!(!busy[who].swap(true, Ordering::SeqCst), "two are {who}");
                done[k].fetch_add(1, Ordering::SeqCst);
                busy[who].store(false, Ordering::SeqCst);
            });
            assert!(done.iter().all(|d| d.load(Ordering::SeqCst) == 1), "{round}");
            if round % 1000 == 0 {
                // Long enough for them to go to sleep.
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    }

    #[test]
    fn things_are_done_side_by_side() {
        let mut crew = Crew::new(1, None);
        let met = AtomicU32::new(0);
        // Each waits for the other to have begun.
        crew.run(2, &mut || {}, &|_, _| {
            met.fetch_add(1, Ordering::SeqCst);
            let since = Instant::now();
            while met.load(Ordering::SeqCst) < 2 && since.elapsed() < Duration::from_secs(10) {
                std::thread::yield_now();
            }
        });
        assert_eq!(met.load(Ordering::SeqCst), 2);
    }
}
