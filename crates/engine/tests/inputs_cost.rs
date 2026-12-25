//! **What the inputs cost the audio thread**: measuring every channel for a
//! window of meters, and keeping the last while of them in case it was the
//! take. Each against the same block without it, measured here and now, so
//! that the figure travels with the machine.

use applause_engine_shared as _;

/// The time this thread was given, which a busy machine does not stretch.
#[path = "../../dsp/tests/measure/clock.rs"]
mod clock;

use std::sync::Arc;

use applause_engine::memory::Memory;
use applause_engine::*;

const BLOCK: usize = 256;

struct Rig {
    engine: Engine,
    handle: EngineHandle,
    _worker: DisposalWorker,
    input: Vec<f32>,
    wide: usize,
}

impl Rig {
    /// A device `wide` inputs wide with one armed track on its first pair,
    /// rolling.
    fn new(wide: usize) -> Self {
        let cfg = Config {
            max_in_channels: wide,
            ..Config::default()
        };
        let (mut engine, mut handle, worker) = Engine::new(cfg);
        let capture = CaptureSpec::armed(vec![0, 1.min(wide as u32 - 1)]).monitoring(true);
        let program = ProgramBuilder::new(1)
            .node(NodeSpec::new(NodeId(1)).capture(capture))
            .build()
            .unwrap();
        let cells = Cells::for_program(&program, &cfg, |_| false, |_| None);
        handle.publish(ProgramUpdate { program, cells }).ok().unwrap();
        engine.set_playing(true);
        let input = (0..BLOCK * wide).map(|i| ((i % 97) as f32 / 97.0) - 0.5).collect();
        Self {
            engine,
            handle,
            _worker: worker,
            input,
            wide,
        }
    }

    /// Nanoseconds a block over a short run.
    fn turn(&mut self, blocks: usize) -> f64 {
        let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
        let began = clock::now();
        for _ in 0..blocks {
            self.engine.write_input(&self.input, self.wide);
            self.engine.render(&mut l, &mut r);
        }
        began.elapsed().as_nanos() as f64 / blocks as f64
    }
}

/// Reading a block of input once and doing sums on it: the least that looking
/// at every sample of it could cost.
fn reading(input: &[f32]) -> f64 {
    let turn = || {
        let began = clock::now();
        let mut all = 0.0f32;
        for _ in 0..20 {
            let (mut peak, mut ms) = (0.0f32, 0.0f32);
            for x in std::hint::black_box(input) {
                peak = peak.max(x.abs());
                ms += x * x;
            }
            all += std::hint::black_box(peak + ms);
        }
        std::hint::black_box(all);
        began.elapsed().as_nanos() as f64 / 20.0
    };
    turn()
}

#[test]
fn looking_at_every_input_costs_about_what_reading_it_does_and_nothing_unlooked_at() {
    for wide in [2usize, 18, 64] {
        let mut rig = Rig::new(wide);
        let memory = Arc::new(Memory::new(wide, 4.0, 48_000.0));
        // The three ways turn and turn about, and the least of each: a
        // machine busy with something else is busy for all three alike, and
        // what is left is what the engine itself took.
        let (mut plain, mut watched, mut remembered, mut read) =
            (f64::MAX, f64::MAX, f64::MAX, f64::MAX);
        rig.turn(50);
        for _ in 0..40 {
            plain = plain.min(rig.turn(60));
            rig.handle.shared().watch_inputs(true);
            watched = watched.min(rig.turn(60));
            rig.handle.shared().watch_inputs(false);
            rig.turn(1);
            rig.engine.set_memory(Some(memory.clone()));
            remembered = remembered.min(rig.turn(60));
            rig.engine.set_memory(None);
            read = read.min(reading(&rig.input));
        }
        // Unlooked at again, it is what it was.
        let after = (0..40).map(|_| rig.turn(60)).fold(f64::MAX, f64::min);
        println!(
            "{wide} inputs, a block of {BLOCK}: plain {plain:.0} ns, metered {watched:.0} ns \
             (+{:.0}), remembered {remembered:.0} ns (+{:.0}); reading it once {read:.0} ns; \
             a block is {:.0} ns long",
            watched - plain,
            remembered - plain,
            BLOCK as f64 / 48_000.0 * 1e9,
        );
        // Generous: these are sums over the same few thousand samples, and a
        // loaded machine moves all of them together.
        let slack = 4_000.0;
        assert!(
            watched - plain < read * 1.5 + slack,
            "{wide} inputs: metering them cost {:.0} ns a block, and reading them {read:.0}",
            watched - plain
        );
        assert!(
            remembered - plain < read * 2.5 + slack,
            "{wide} inputs: remembering them cost {:.0} ns a block, and reading them {read:.0}",
            remembered - plain
        );
        assert!(
            (after - plain).abs() < plain * 0.5 + slack,
            "{wide} inputs: looked at once, they still cost {after:.0} ns against {plain:.0}"
        );
    }
}
