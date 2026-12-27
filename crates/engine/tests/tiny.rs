//! **What is left of a sound that has died away** costs nothing: numbers so
//! small that a processor is slow with them are zero while a block is rendered,
//! and only then.

use applause_engine_shared as _;

use std::hint::black_box;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use applause_engine::*;

/// Something that dies away for ever, and says what is left of it.
struct Dying {
    left: f32,
    told: Arc<AtomicU32>,
}

impl Plugin for Dying {
    fn kind(&self) -> PluginKind {
        PluginKind::Instrument
    }
    fn name(&self) -> &str {
        "dying"
    }
    fn prepare(&mut self, _sr: f32, _b: usize) {}
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _n: &[NoteEvent]) {
        for (l, r) in l.iter_mut().zip(r) {
            self.left *= black_box(0.9);
            (*l, *r) = (self.left, self.left);
        }
        self.told.store(self.left.to_bits(), Ordering::Relaxed);
    }
}

/// Whether a number that is too small to matter is still one here.
fn is_kept() -> bool {
    (black_box(1e-30f32) * black_box(1e-10)).to_bits() != 0
}

#[test]
fn what_is_left_of_a_sound_is_nothing_in_the_end_and_the_thread_is_as_it_was() {
    let cfg = Config::default();
    let (mut engine, mut handle, _worker) = Engine::new(cfg);
    let program = ProgramBuilder::new(1)
        .proc(ProcSpec::new(ProcId(1)))
        .node(NodeSpec::new(NodeId(10)).chain([ProcId(1)]))
        .build()
        .unwrap();
    let told = Arc::new(AtomicU32::new(1));
    let mut dying = Some(Dying {
        left: 1.0,
        told: Arc::clone(&told),
    });
    let cells = Cells::for_program(
        &program,
        &cfg,
        |_| false,
        |_| dying.take().map(|p| Box::new(p) as Box<dyn Plugin>),
    );
    let update = ProgramUpdate { program, cells };
    assert!(handle.publish(update).is_ok(), "the ring has room");
    assert!(is_kept(), "the test's own thread has them");
    // To 1e-38 takes some 830 samples, and where there are smaller ones it
    // would stay at the smallest for ever.
    let (mut l, mut r) = (vec![0.0; 256], vec![0.0; 256]);
    for _ in 0..3 {
        engine.render(&mut l, &mut r);
        assert!(is_kept(), "it is left as it was found");
    }
    let left = f32::from_bits(told.load(Ordering::Relaxed));
    assert!(left > 0.0, "it has not got there yet: {left}");
    for _ in 0..3 {
        engine.render(&mut l, &mut r);
        assert!(is_kept(), "it is left as it was found");
    }
    let left = told.load(Ordering::Relaxed);
    assert_eq!(left, 0, "{} is left", f32::from_bits(left));
}
