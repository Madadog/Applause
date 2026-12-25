//! Catching allocations on the audio thread — by counting them, in a test.
//!
//! An audio callback must not allocate: `malloc` can take a lock, and a lock on
//! the audio thread is an xrun. The rule is easy to state and impossible to
//! keep by review alone, because the allocation is usually three layers down in
//! something that looks like arithmetic (a `Vec` that grew, a `HashMap` that
//! rehashed, a `format!` in a log line nobody expected to be reached).
//!
//! # Using it
//!
//! Install [`CountingAllocator`] as the global allocator **in a test binary**
//! — an integration test is ideal, since it gets its own binary and cannot
//! affect a release build — then wrap the code under test in [`count_allocs`]:
//!
//! ```
//! use applause_rt::alloc::{count_allocs, CountingAllocator};
//!
//! #[global_allocator]
//! static ALLOC: CountingAllocator = CountingAllocator::system();
//!
//! # fn main() {
//! let (_out, report) = count_allocs(|| {
//!     // pretend this is your process() call
//!     std::hint::black_box(0u8);
//! });
//! assert_eq!(report.count, 0, "the callback allocated: {report}");
//! # }
//! ```
//!
//! # Why counting, not panicking
//!
//! The obvious design aborts on the first allocation. That is the right end
//! state and the wrong migration tool: an engine that allocates in eight known
//! places can't adopt an assertion that fires on the first one, so the
//! assertion doesn't get adopted. A **count** can be asserted against a budget
//! that starts at today's real number and is ratcheted down — every fix moves
//! it, and no new allocation can slip in unnoticed in the meantime.
//!
//! # Scope
//!
//! Everything is **per-thread**: both the arming and the counters. A background
//! worker allocating — which is exactly what the workers in this crate are
//! *for* — cannot pollute a measurement, and two threads may measure at the
//! same time without seeing each other. That matters more than it sounds: with
//! process-global counters, a test file with four measurements in it fails
//! under `cargo test`'s default parallelism and "works" only if every future
//! caller remembers `--test-threads=1`.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::fmt;

thread_local! {
    /// This thread's `(armed, count, bytes)`. `const` init so touching it never
    /// itself allocates, and `Cell` of a `Copy` tuple so there is no destructor
    /// and hence no teardown registration.
    static STATE: Cell<(bool, usize, usize)> = const { Cell::new((false, 0, 0)) };
}

/// A [`GlobalAlloc`] that counts allocations made on armed threads and
/// otherwise forwards straight through. Zero cost when not armed beyond one
/// thread-local read.
pub struct CountingAllocator<A = System>(pub A);

impl CountingAllocator<System> {
    /// The usual case: count on top of the system allocator.
    pub const fn system() -> Self {
        CountingAllocator(System)
    }
}

impl<A> CountingAllocator<A> {
    fn note(size: usize) {
        // `try_with`, not `with`: a thread-local access during thread teardown
        // returns `Err` rather than panicking, and panicking inside the global
        // allocator would abort the process.
        let _ = STATE.try_with(|s| {
            let (armed, count, bytes) = s.get();
            if armed {
                s.set((true, count + 1, bytes + size));
            }
        });
    }
}

// SAFETY: every method forwards to the wrapped allocator with the same
// arguments and returns its result unchanged; the counting is a side effect on
// a `Cell` thread-local, which does not allocate.
unsafe impl<A: GlobalAlloc> GlobalAlloc for CountingAllocator<A> {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        Self::note(layout.size());
        unsafe { self.0.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        Self::note(layout.size());
        unsafe { self.0.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // A realloc is an allocation for our purposes — growing a `Vec` inside a
        // callback is the single most common way this rule gets broken.
        Self::note(new_size);
        unsafe { self.0.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // Frees are not counted: `free` can also take a lock, but a callback that
        // only ever drops is a much rarer shape than one that allocates, and
        // counting both makes the budget harder to reason about.
        unsafe { self.0.dealloc(ptr, layout) }
    }
}

/// What [`count_allocs`] observed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct AllocReport {
    /// Number of allocations (including reallocs).
    pub count: usize,
    /// Total bytes requested across them.
    pub bytes: usize,
}

impl fmt::Display for AllocReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} allocation(s), {} bytes", self.count, self.bytes)
    }
}

/// Run `f` with allocation counting armed **on this thread**, returning its
/// result and what was counted.
///
/// Nesting is safe: an inner region restores the outer one's armed state, and
/// the outer report includes the inner region's allocations.
pub fn count_allocs<R>(f: impl FnOnce() -> R) -> (R, AllocReport) {
    let (was_armed, before_count, before_bytes) = STATE.with(|s| {
        let prev = s.get();
        s.set((true, prev.1, prev.2));
        prev
    });
    let out = f();
    let (_, count, bytes) = STATE.with(|s| {
        let now = s.get();
        // Restore the outer region's armed flag while KEEPING the counts, so an
        // enclosing `count_allocs` still sees what the inner one allocated.
        s.set((was_armed, now.1, now.2));
        now
    });
    let report = AllocReport {
        count: count - before_count,
        bytes: bytes - before_bytes,
    };
    (out, report)
}
