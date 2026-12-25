//! **A thread that gets things ready**, in the order they are wanted, and lets
//! go of what is no longer.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

/// The thread's list. Dropping this ends the thread, when it has finished with
/// what it is at; nobody waits for it.
pub(crate) struct Worker<J> {
    desk: Arc<Desk<J>>,
}

struct Desk<J> {
    list: Mutex<List<J>>,
    bell: Condvar,
    /// Which list this is: one that has been replaced is not worth finishing.
    list_no: AtomicU64,
}

struct List<J> {
    jobs: VecDeque<J>,
    /// The one being done.
    doing: Option<J>,
    over: bool,
}

/// Whether a job is still wanted.
pub(crate) struct Wanted<'a> {
    no: u64,
    list_no: &'a AtomicU64,
}

impl Wanted<'_> {
    /// For whoever is going to wait for it.
    pub fn always() -> Self {
        static NEVER_CHANGES: AtomicU64 = AtomicU64::new(0);
        Self {
            no: 0,
            list_no: &NEVER_CHANGES,
        }
    }

    pub fn still(&self) -> bool {
        self.list_no.load(SeqCst) == self.no
    }
}

impl<J: Clone + Send + 'static> Worker<J> {
    /// `make` is run on the thread, and gives what does the work there.
    pub fn start<W>(name: &str, make: impl FnOnce() -> W + Send + 'static) -> Result<Self, String>
    where
        W: FnMut(J, &Wanted<'_>),
    {
        let desk = Arc::new(Desk {
            list: Mutex::new(List {
                jobs: VecDeque::new(),
                doing: None,
                over: false,
            }),
            bell: Condvar::new(),
            list_no: AtomicU64::new(0),
        });
        let mine = desk.clone();
        std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                stand_back();
                let mut work = make();
                while let Some((job, no)) = mine.next() {
                    // A voice that cannot do something is silent there; it
                    // does not take the thread with it.
                    let wanted = Wanted {
                        no,
                        list_no: &mine.list_no,
                    };
                    let run = std::panic::AssertUnwindSafe(|| work(job, &wanted));
                    let _ = std::panic::catch_unwind(run);
                    mine.lock().doing = None;
                }
            })
            .map_err(|e| format!("cannot start a thread for the voice: {e}"))?;
        Ok(Self { desk })
    }

    /// Do these now, instead of whatever else there was.
    pub fn replace(&self, jobs: impl IntoIterator<Item = J>) {
        let mut list = self.desk.lock();
        self.desk.list_no.fetch_add(1, SeqCst);
        list.jobs = jobs.into_iter().collect();
        drop(list);
        self.desk.bell.notify_one();
    }

    /// How many there are still to do, counting the one being done.
    pub fn left(&self) -> usize {
        self.left_that(|_| true)
    }

    /// The same, of only some of them.
    pub fn left_that(&self, counts: impl Fn(&J) -> bool) -> usize {
        let list = self.desk.lock();
        list.jobs
            .iter()
            .chain(&list.doing)
            .filter(|j| counts(j))
            .count()
    }
}

impl<J: Clone> Desk<J> {
    fn lock(&self) -> MutexGuard<'_, List<J>> {
        self.list.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn next(&self) -> Option<(J, u64)> {
        let mut list = self.lock();
        loop {
            if list.over {
                return None;
            }
            if let Some(job) = list.jobs.pop_front() {
                list.doing = Some(job.clone());
                return Some((job, self.list_no.load(SeqCst)));
            }
            list = self.bell.wait(list).unwrap_or_else(|e| e.into_inner());
        }
    }
}

impl<J> Drop for Worker<J> {
    fn drop(&mut self) {
        let mut list = self.desk.list.lock().unwrap_or_else(|e| e.into_inner());
        list.over = true;
        list.jobs.clear();
        self.desk.list_no.fetch_add(1, SeqCst);
        drop(list);
        self.desk.bell.notify_one();
    }
}

/// Let everything else on the machine go first: the screen, the disk, and a
/// sound thread that was not allowed real-time priority. Threads started from
/// this one stand as far back.
fn stand_back() {
    #[cfg(target_os = "linux")]
    // SAFETY: one system call that takes three numbers. On Linux "process 0"
    // is the calling thread.
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS, 0, 10);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn jobs_are_done_in_order_and_a_new_list_replaces_the_old() {
        let done = Arc::new(Mutex::new(Vec::new()));
        let gave_up = Arc::new(Mutex::new(Vec::new()));
        let (d, g) = (done.clone(), gave_up.clone());
        let worker = Worker::start("test", move || {
            move |job: u32, wanted: &Wanted<'_>| {
                if job == 13 {
                    panic!("cannot do that one");
                }
                let began = Instant::now();
                while began.elapsed() < Duration::from_millis(if job == 1 { 2000 } else { 1 }) {
                    if !wanted.still() {
                        g.lock().unwrap().push(job);
                        return;
                    }
                    std::thread::yield_now();
                }
                d.lock().unwrap().push(job);
            }
        })
        .unwrap();
        worker.replace([1, 2, 3]);
        assert_eq!(worker.left(), 3);
        while worker.left() == 3 && worker.desk.lock().doing.is_none() {
            std::thread::yield_now();
        }
        worker.replace([4, 13, 5]);
        let began = Instant::now();
        while worker.left() > 0 {
            assert!(began.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(*done.lock().unwrap(), [4, 5]);
        assert_eq!(*gave_up.lock().unwrap(), [1]);
    }
}
