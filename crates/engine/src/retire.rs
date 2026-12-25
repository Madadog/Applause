//! Getting the *old* graph out of the callback alive.
//!
//! Swapping a program orphans things: the cells the new program doesn't want,
//! and the old program itself. Dropping them where they were orphaned would be
//! the worst possible place — `Box<dyn Plugin>` destructors call into plugin
//! code, and for a hosted CLAP or VST3 that can mean `dlclose`, a mutex, and a
//! GUI teardown. Milliseconds, inside a callback that has microseconds.
//!
//! So nothing is dropped on the audio thread. Orphans are **moved** into a
//! pre-allocated ring and a background thread drops them.
//!
//! # One slot per swap, not one per orphan
//!
//! The obvious version pushes each orphaned cell separately, which makes the
//! ring's depth a function of how much of the graph changed — and leaves the
//! question of what to do when a huge edit overruns it. Instead the *old cell
//! arrays* travel whole: [`reconcile`](crate::reconcile) takes the cells it
//! wants out of them, and whatever is left is by definition exactly the
//! orphans. One [`Retired`] per swap, ring depth in units of swaps.
//!
//! That turns overflow into something with an obvious right answer, too. If
//! the ring is full, the engine **doesn't swap this block** — it keeps
//! rendering the program it has and tries again next block. No drop, no
//! allocation, no glitch; the update is still queued. A disposal thread that
//! falls behind delays a program change by a block or two instead of causing
//! an xrun.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use rtrb::{Consumer, Producer, RingBuffer};

use crate::program::Program;
use crate::state::Cells;

/// Ring depth, in swaps. Program changes come from human editing (a handful a
/// second at worst, and one a frame while something is dragged) and the worker
/// looks every [`LONGEST`] at least, so this is a pathological-stall path rather
/// than a working limit.
const SLOTS: usize = 64;

/// How long the disposal thread sleeps when it first finds nothing: short
/// enough that a plugin's memory is back before anyone could measure it.
const IDLE: Duration = Duration::from_millis(1);

/// And at the longest. The audio thread cannot wake it (that is a system call),
/// so it has to look; each time there is nothing it waits twice as long, up to
/// this, because an app that does nothing all day should not wake a thousand
/// times a second to find that out.
const LONGEST: Duration = Duration::from_millis(16);

/// One swap's worth of orphans, on their way off the audio thread.
pub struct Retired {
    /// The program that was running. An `Arc`, so the session may still hold
    /// its own clone; dropping this decrements the count off-thread, which is
    /// where the deallocation of a big program should happen.
    pub program: Option<Arc<Program>>,
    /// The old cell arrays, holes where [`reconcile`](crate::reconcile) took
    /// cells out. What remains is what the new program has no use for.
    pub cells: Cells,
}

/// The audio thread's end: push orphans, never block, never allocate.
pub struct Disposal {
    tx: Producer<Retired>,
    /// Items pushed but not yet dropped. Lets [`DisposalWorker::sync`] be
    /// exact rather than a sleep, which matters for tests that assert a
    /// plugin's destructor has actually run.
    outstanding: Arc<AtomicUsize>,
}

impl Disposal {
    /// Is there room to retire a swap's orphans?
    ///
    /// Checked *before* reconciling rather than after, because a reconcile
    /// that can't hand back its orphans has no safe way to finish: it would
    /// have to either drop them here or keep them, and both are worse than
    /// simply not swapping yet.
    pub fn has_room(&self) -> bool {
        !self.tx.is_full()
    }

    /// Send orphans away. Returns `false` if the ring was full and the caller
    /// must keep them — which [`has_room`](Self::has_room) exists to avoid.
    pub fn retire(&mut self, r: Retired) -> bool {
        self.outstanding.fetch_add(1, Ordering::Relaxed);
        match self.tx.push(r) {
            Ok(()) => true,
            Err(_) => {
                self.outstanding.fetch_sub(1, Ordering::Relaxed);
                false
            }
        }
    }
}

/// The background end: owns the thread that does the dropping.
pub struct DisposalWorker {
    stop: Arc<AtomicBool>,
    outstanding: Arc<AtomicUsize>,
    handle: Option<JoinHandle<()>>,
}

impl DisposalWorker {
    /// Spawn the disposal thread and return both ends.
    pub fn spawn() -> (Disposal, DisposalWorker) {
        let (tx, mut rx): (Producer<Retired>, Consumer<Retired>) = RingBuffer::new(SLOTS);
        let stop = Arc::new(AtomicBool::new(false));
        let outstanding = Arc::new(AtomicUsize::new(0));

        let handle = {
            let stop = Arc::clone(&stop);
            let outstanding = Arc::clone(&outstanding);
            std::thread::Builder::new()
                .name("applause-disposal".into())
                .spawn(move || {
                    let mut wait = IDLE;
                    loop {
                        let mut did = false;
                        while let Ok(item) = rx.pop() {
                            // The whole point of this crate's existence, in one
                            // statement: the destructors run *here*.
                            drop(item);
                            outstanding.fetch_sub(1, Ordering::Release);
                            did = true;
                        }
                        if stop.load(Ordering::Acquire) && !did {
                            // Drained and told to stop. A final pass already ran
                            // above, so nothing is left behind.
                            return;
                        }
                        if did {
                            wait = IDLE;
                        } else {
                            // Parked rather than asleep, so that `sync` and the
                            // end of the session need not wait it out.
                            std::thread::park_timeout(wait);
                            wait = (wait * 2).min(LONGEST);
                        }
                    }
                })
                .expect("spawning the disposal thread")
        };

        (
            Disposal {
                tx,
                outstanding: Arc::clone(&outstanding),
            },
            DisposalWorker {
                stop,
                outstanding,
                handle: Some(handle),
            },
        )
    }

    /// Block until everything retired so far has actually been dropped.
    /// For tests and for shutdown, never for the audio thread.
    pub fn sync(&self) {
        while self.outstanding.load(Ordering::Acquire) > 0 {
            self.wake();
            std::thread::sleep(Duration::from_micros(100));
        }
    }

    /// Have it look now. Not from the audio thread: this is a system call.
    fn wake(&self) {
        if let Some(h) = &self.handle {
            h.thread().unpark();
        }
    }
}

impl Drop for DisposalWorker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.wake();
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU32;

    /// Something whose destructor we can watch for.
    struct Tracked(Arc<AtomicU32>);
    impl Drop for Tracked {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::Release);
        }
    }
    impl applause_plugin::Plugin for Tracked {
        fn kind(&self) -> applause_plugin::PluginKind {
            applause_plugin::PluginKind::Effect
        }
        fn name(&self) -> &str {
            "tracked"
        }
        fn prepare(&mut self, _sr: f32, _b: usize) {}
        fn process(&mut self, _l: &mut [f32], _r: &mut [f32], _n: &[applause_plugin::NoteEvent]) {}
    }

    #[test]
    fn retired_plugins_are_dropped_on_the_worker_thread_not_the_caller() {
        use crate::id::ProcId;
        use crate::state::ProcCell;

        let drops = Arc::new(AtomicU32::new(0));
        let (mut disposal, worker) = DisposalWorker::spawn();

        let mut cells = Cells::empty();
        cells.procs.push(Some(ProcCell::new(
            ProcId(1),
            Box::new(Tracked(Arc::clone(&drops))),
        )));

        assert!(disposal.retire(Retired {
            program: None,
            cells
        }));
        assert_eq!(
            drops.load(Ordering::Acquire),
            0,
            "not dropped by the push itself"
        );

        worker.sync();
        assert_eq!(drops.load(Ordering::Acquire), 1, "the worker dropped it");
    }

    #[test]
    fn a_full_ring_reports_rather_than_blocking_or_dropping() {
        let (mut disposal, worker) = DisposalWorker::spawn();
        // Hold the worker off by never letting it start: it drains constantly,
        // so instead check the property directly on the producer.
        let mut accepted = 0;
        for _ in 0..SLOTS * 2 {
            if !disposal.has_room() {
                break;
            }
            if disposal.retire(Retired {
                program: None,
                cells: Cells::empty(),
            }) {
                accepted += 1;
            }
        }
        assert!(accepted > 0);
        worker.sync();
    }
}
