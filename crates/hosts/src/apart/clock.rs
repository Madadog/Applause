//! **Whether anybody is waiting for the block, and until when.**
//!
//! A plugin cannot tell from being played whether a sound card wants the block
//! or a bounce does, and here it matters: one has to have it in time, whatever it
//! is, and the other has to have it right, however long that takes. The thread
//! knows. A sound card's callback says so with [`live`] as it begins; one that
//! has said nothing is in no hurry, which is the safe way round to forget it.

use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// How much of a callback's time may be spent waiting for plugins.
const SHARE: f32 = 0.9;

/// How much of one plugins may wait for after that, all of them together: that the
/// time is gone is the doing of one of them, and the others mostly need a
/// hundredth of it.
const SPARE: f32 = 0.25;

/// And how much each of them may still wait when that is gone too. Little, because
/// there can be forty in the process that does not answer.
const LEAST: f32 = 0.02;

/// How many plugins there are in processes of their own. With none a callback
/// is spared even the question of what it is scheduled as.
static APART: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone, Copy)]
struct Callback {
    since: Instant,
    long: Duration,
    /// Scheduling policy and priority.
    runs_as: (i32, i32),
}

thread_local! {
    static CALLBACK: Cell<Option<Callback>> = const { Cell::new(None) };
}

/// One more or one fewer of them.
pub(super) fn count(up: bool) {
    match up {
        true => APART.fetch_add(1, Ordering::Relaxed),
        false => APART.fetch_sub(1, Ordering::Relaxed),
    };
}

/// For as long as this is kept, this thread is a sound card's callback and has
/// `frames` at `rate` to fill.
pub fn live(frames: usize, rate: f32) -> Live {
    if APART.load(Ordering::Relaxed) > 0 {
        CALLBACK.set(Some(Callback {
            since: Instant::now(),
            long: Duration::from_secs_f32(frames as f32 / rate.max(1.0)),
            runs_as: scheduling(),
        }));
    }
    Live(())
}

/// See [`live`].
#[must_use]
pub struct Live(());

impl Drop for Live {
    fn drop(&mut self) {
        CALLBACK.set(None);
    }
}

pub(super) fn is_live() -> bool {
    CALLBACK.get().is_some()
}

/// How long a plugin may be waited for, from now; `None` for as long as it
/// takes.
pub(super) fn until() -> Option<Instant> {
    Some(CALLBACK.get()?.until(Instant::now()))
}

impl Callback {
    fn until(&self, now: Instant) -> Instant {
        let part = |of: f32| self.long.mul_f32(of);
        let spare = (now + part(SPARE)).min(self.since + part(SHARE + SPARE));
        spare.max(self.since + part(SHARE)).max(now + part(LEAST))
    }
}

/// What whoever plays for this thread should run at: the same, in a callback,
/// and nothing special otherwise.
pub(super) fn scheduled() -> (i32, i32) {
    CALLBACK.get().map_or((libc::SCHED_OTHER, 0), |c| c.runs_as)
}

/// What this thread runs at.
fn scheduling() -> (i32, i32) {
    let mut param = libc::sched_param { sched_priority: 0 };
    // SAFETY: both ask about the calling thread, and one has somewhere to write.
    unsafe {
        let policy = libc::sched_getscheduler(0);
        libc::sched_getparam(0, &mut param);
        (policy & !libc::SCHED_RESET_ON_FORK, param.sched_priority)
    }
}

/// Run this thread at that, if the system allows it. What it runs at now.
pub(super) fn run_as(policy: i32, priority: i32) -> (i32, i32) {
    let param = libc::sched_param {
        sched_priority: priority,
    };
    // SAFETY: about the calling thread. Refused where the user may not have
    // real-time threads, and then the sound card's is not one either.
    unsafe { libc::sched_setscheduler(0, policy, &param) };
    scheduling()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forty_that_do_not_answer_hold_a_callback_up_twice_as_long_as_it_has_and_not_ten_times() {
        let since = Instant::now();
        let long = Duration::from_millis(10);
        let runs_as = (libc::SCHED_OTHER, 0);
        let c = Callback {
            since,
            long,
            runs_as,
        };
        let mut now = since;
        let mut waited = Vec::new();
        for _ in 0..40 {
            let until = c.until(now);
            waited.push(until - now);
            now = until;
        }
        assert_eq!(waited[0], Duration::from_millis(9));
        assert!(waited[1] > Duration::from_millis(2), "{waited:?}");
        assert!(waited.iter().all(|w| *w >= Duration::from_micros(199)));
        assert!(now - since < long * 2, "{:?}", now - since);
    }
}
