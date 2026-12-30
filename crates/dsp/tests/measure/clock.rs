//! **Time that a busy machine does not stretch**, for the tests that say what
//! something costs.
//!
//! A test that reads the clock on the wall before and after is measuring
//! everything else the machine did meanwhile, and a full `cargo test` is four
//! or sixteen other tests at once: a limit that holds alone fails there, and
//! a limit loose enough to hold there says nothing. Two things here instead.
//!
//! [`now`] reads the time this *thread* was given, so what was taken away
//! from it to run something else is not counted at all.
//!
//! What is left is a machine that is slower while it is busy: caches shared,
//! two threads to a core, a clock turned down. [`Pace`] runs a piece of sums
//! that is always the same, turn and turn about with what is measured, and
//! says how many times slower than at rest this machine is doing them *now*;
//! a limit in nanoseconds is a limit times that. On a machine at rest that is
//! as fast as the one the limits were written on it is 1, and the limit is
//! the number written.
//!
//! This file is used by tests of several crates, each with
//! `#[path = ".../dsp/tests/measure/clock.rs"] mod clock;`, and none of them
//! uses all of it.
#![allow(dead_code)]

use std::time::Duration;

/// A moment, in the time this thread has had.
#[derive(Clone, Copy)]
pub struct Began(Duration);

/// Now, as [`std::time::Instant::now`] is written.
pub fn now() -> Began {
    Began(thread_time())
}

impl Began {
    /// How long this thread has run since.
    pub fn elapsed(&self) -> Duration {
        thread_time().saturating_sub(self.0)
    }
}

#[cfg(unix)]
fn thread_time() -> Duration {
    #[repr(C)]
    struct Timespec {
        seconds: i64,
        nanos: i64,
    }
    extern "C" {
        fn clock_gettime(clock: i32, time: *mut Timespec) -> i32;
    }
    // `CLOCK_THREAD_CPUTIME_ID`.
    #[cfg(target_os = "macos")]
    const THREAD: i32 = 16;
    #[cfg(not(target_os = "macos"))]
    const THREAD: i32 = 3;
    let mut t = Timespec {
        seconds: 0,
        nanos: 0,
    };
    // SAFETY: the C library's own function, which every Rust program on a
    // Unix is linked with, writing one `timespec` (two 64-bit numbers on
    // every 64-bit Unix) where it is told to.
    let done = unsafe { clock_gettime(THREAD, &mut t) };
    assert_eq!(done, 0, "no clock for the thread");
    Duration::new(t.seconds as u64, t.nanos as u32)
}

/// Where a thread's own time is not to be had: the clock on the wall.
#[cfg(not(unix))]
fn thread_time() -> Duration {
    use std::sync::OnceLock;
    static FIRST: OnceLock<std::time::Instant> = OnceLock::new();
    FIRST.get_or_init(std::time::Instant::now).elapsed()
}

/// Nanoseconds the yardstick takes on the machine the limits were written on
/// (a Ryzen 7 5800X) with nothing else to do.
const AT_REST: f64 = 52_000.0;

/// The yardstick: numbers read out of text by the C library, a few thousand
/// of them. That code was built once and is as fast in a test of a crate that
/// is not optimised as in one that is (what is ours here, the loop, is a
/// hundredth of it), so that one figure for the machine at rest does for all
/// of them. Its time in nanoseconds.
#[cfg(unix)]
fn yard() -> f64 {
    extern "C" {
        fn strtod(text: *const u8, end: *mut *mut u8) -> f64;
    }
    // Every one of them ends in a nought, which is where reading stops.
    const TEXT: &[u8] = b"3.14159265358979323846264338327950288 \
        2.71828182845904523536028747135266249e-3 \
        602214076000000000000000.000000000000001 \
        0.000000000000000000000001660539066605 \
        12345.67890123456789012345678901234567 \
        4503599627370497.500000000000000000001 \
        9.999999999999999999999999999999999999 \
        1.000000000000000000000000000000000001e-300\0";
    let mut sum = 0.0f64;
    let began = now();
    for _ in 0..60 {
        let mut at = std::hint::black_box(TEXT).as_ptr();
        for _ in 0..8 {
            let mut end = std::ptr::null_mut();
            // SAFETY: the C library's own function, reading text that ends in
            // a nought and saying where it stopped, which is inside it.
            sum += unsafe { strtod(at, &mut end) };
            at = end;
        }
    }
    std::hint::black_box(sum);
    began.elapsed().as_nanos() as f64
}

/// Where there is no C library to ask: sums of our own.
#[cfg(not(unix))]
fn yard() -> f64 {
    let mut sum = 0.0f64;
    let began = now();
    for n in 0..1_000 {
        let x = std::hint::black_box(0.1 + 0.003_7 * f64::from(n));
        sum += x.sin() + x.powf(1.37) + (x + 1.0).ln() + x.atan2(sum);
    }
    std::hint::black_box(sum);
    began.elapsed().as_nanos() as f64
}

/// How fast the machine is doing sums while something is measured: have it
/// [`look`](Self::look) between one measurement and the next.
pub struct Pace {
    best: f64,
}

impl Default for Pace {
    fn default() -> Self {
        Self::new()
    }
}

impl Pace {
    pub fn new() -> Self {
        let mut pace = Pace { best: f64::MAX };
        pace.look();
        pace
    }

    /// The yardstick a few times, and the least of them is kept: as the
    /// least of what is measured beside it is.
    pub fn look(&mut self) {
        for _ in 0..4 {
            self.best = self.best.min(yard());
        }
    }

    /// How many times slower than the machine at rest the sums have been
    /// going, and never less than once: a faster machine does not make a
    /// limit tighter.
    pub fn slow(&self) -> f64 {
        (self.best / AT_REST).max(1.0)
    }

    /// The yardstick's own time, for whoever sets [`AT_REST`].
    pub fn yard_ns(&self) -> f64 {
        self.best
    }
}

/// The least of `turns` measurements of `what`, which says how long it took
/// in whatever unit, and how slow the machine was while they were made.
pub fn least(turns: usize, mut what: impl FnMut() -> f64) -> (f64, f64) {
    let mut pace = Pace::new();
    let mut best = f64::MAX;
    for _ in 0..turns {
        best = best.min(what());
        pace.look();
    }
    (best, pace.slow())
}

/// What something costs over the same without it, for a limit of `limit` on a
/// machine at rest: `both` measures the one without and the one with, each the
/// quickest of a few. That cost, and the limit as this machine is just now.
///
/// It is measured again while it is over, a few times, and the least of each
/// is kept. Another machine on the same processor slows this one in spells of
/// a second or so, and what is drawn by far more than sums that fit in the
/// smallest cache; what is dear by itself is over every time.
pub fn over(
    limit: Duration,
    mut both: impl FnMut() -> (Duration, Duration),
) -> (Duration, Duration) {
    const TURNS: usize = 6;
    let mut pace = Pace::new();
    let (mut without, mut with) = (Duration::MAX, Duration::MAX);
    let mut turn = 0;
    loop {
        let (a, b) = both();
        (without, with) = (without.min(a), with.min(b));
        pace.look();
        let cost = with.saturating_sub(without);
        let most = limit.mul_f64(pace.slow());
        turn += 1;
        if cost < most || turn == TURNS {
            return (cost, most);
        }
    }
}
