//! **Another space while it plays costs the audio thread nothing it may not
//! spend**: no memory taken and none given back, with every response waited for
//! so that it does arrive in the middle.
//!
//! Its own binary, because it installs a counting global allocator.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::time::Duration;

use applause_dsp::effects::convolution::{self, param as p, spaces};

thread_local! {
    static TOUCHED: Cell<usize> = const { Cell::new(0) };
}

/// The system's, counting on each thread what is taken and what is given back.
/// The one the other tests use lets the giving back be.
struct Counting;

fn touched() -> usize {
    TOUCHED.try_with(Cell::get).unwrap_or(0)
}

// SAFETY: every call goes to the system's as it came; the counting is in a
// `Cell` of the thread's own, which does not allocate.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = TOUCHED.try_with(|t| t.set(t.get() + 1));
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        let _ = TOUCHED.try_with(|t| t.set(t.get() + 1));
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOC: Counting = Counting;

#[test]
fn responses_come_and_go_without_the_audio_thread_taking_memory_or_giving_it_back() {
    let mut c = convolution::make();
    c.prepare(48_000.0, 512);
    let desk = c.takes_state().unwrap();
    let wait = || {
        while desk.waiting() > 0 {
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    wait();
    let mut changes = Vec::new();
    for name in [
        "Cathedral",
        "Car",
        "Bright Plate",
        "Telephone",
        "Medium Hall",
    ] {
        changes.push((p::SPACE, spaces::called(name).unwrap().number as f32));
        changes.extend([(p::DECAY, 1.7), (p::SIZE, 1.3), (p::REVERSE, 1.0)]);
        changes.extend([(p::DECAY, 1.0), (p::SIZE, 1.0), (p::REVERSE, 0.0)]);
    }
    let x: Vec<f32> = (0..256).map(|k| (k as f32 * 0.21).sin() * 0.4).collect();
    let (mut l, mut r) = (x.clone(), x.clone());
    let mut heard = 0.0f32;
    for (id, to) in changes {
        let before = touched();
        c.turn(id, to);
        assert_eq!(touched(), before, "{id} to {to}");
        for block in 0..60 {
            l.copy_from_slice(&x);
            r.copy_from_slice(&x);
            let before = touched();
            c.process(&mut l, &mut r, &[]);
            assert_eq!(touched(), before, "{id} to {to}, block {block}");
            heard = l.iter().fold(heard, |m, x| m.max(x.abs()));
            wait();
        }
    }
    assert!(heard > 0.01 && heard < 20.0);
}
