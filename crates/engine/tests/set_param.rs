//! **A parameter the host set**, on its way *to* the audio thread.
//!
//! `param_edits.rs` is the other direction — what a plugin says about itself.
//! This is the one that did not exist, and whose absence was silent: a program
//! carries no parameter values and never has, and `reconcile` deliberately
//! hands a running instance across a swap untouched, so an edit to a parameter
//! recompiled a program that did not mention it and changed nothing at all. The
//! document held the new value, an inspector drew it, and the sound was
//! whatever the plugin had been *built* with.
//!
//! Two things are being proved. The obvious one is that the value arrives. The
//! less obvious one is that it arrives even when it **outruns its program** —
//! control is drained once per callback and programs land one per block, so a
//! client that inserts a plugin and moves its knob in the same frame sends the
//! message first, every time.

use applause_engine_shared as _;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use applause_engine::*;

/// An effect that multiplies by whatever the host last set, so what reached it
/// is readable straight off the output. Counts its `set_param` calls, which is
/// how "was never told" is told apart from "was told the same thing twice".
struct Gain {
    value: f32,
    sets: Arc<AtomicU64>,
}

impl Plugin for Gain {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }
    fn name(&self) -> &str {
        "gain"
    }
    fn prepare(&mut self, _sr: f32, _b: usize) {}
    fn set_param(&mut self, _id: u32, value: f32) {
        self.value = value;
        self.sets.fetch_add(1, Ordering::Relaxed);
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _n: &[NoteEvent]) {
        for j in 0..l.len() {
            l[j] *= self.value;
            r[j] *= self.value;
        }
    }
}

/// A DC source, so the chain has something to scale.
struct Dc;

impl Plugin for Dc {
    fn kind(&self) -> PluginKind {
        PluginKind::Instrument
    }
    fn name(&self) -> &str {
        "dc"
    }
    fn prepare(&mut self, _sr: f32, _b: usize) {}
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _n: &[NoteEvent]) {
        l.fill(1.0);
        r.fill(1.0);
    }
}

struct Rig {
    cfg: Config,
    engine: Engine,
    handle: EngineHandle,
    _worker: DisposalWorker,
    sets: Arc<AtomicU64>,
    /// Processors, and nodes, the engine already has.
    ///
    /// The rig has to keep this because a real session does: `Handover::cells`
    /// leaves a **hole** for anything already running, and the hole is what
    /// tells `reconcile` to carry it. A test that handed a fresh plugin on
    /// every publish would be testing a build, not a carry — and the carry is
    /// the thing that makes this whole message necessary. Nodes matter for a
    /// duller reason: a fresh node cell fades in from silence, so a level read
    /// just after a swap would be the fade rather than the parameter.
    live: std::collections::HashSet<u64>,
    live_nodes: std::collections::HashSet<u64>,
}

impl Rig {
    fn new() -> Self {
        let cfg = Config::default();
        let (engine, handle, worker) = Engine::new(cfg);
        Self {
            cfg,
            engine,
            handle,
            _worker: worker,
            sets: Arc::new(AtomicU64::new(0)),
            live: std::collections::HashSet::new(),
            live_nodes: std::collections::HashSet::new(),
        }
    }

    /// A program whose one node is a DC source through a `Gain` at `proc`.
    fn program(&self, generation: u64, proc: u64) -> Arc<Program> {
        ProgramBuilder::new(generation)
            .proc(ProcSpec::new(ProcId(100)))
            .proc(ProcSpec::new(ProcId(proc)))
            .node(NodeSpec::new(NodeId(10)).chain([ProcId(100), ProcId(proc)]))
            .master(MasterPlan {
                pan_law: PanLaw::ZeroDb,
                ..MasterPlan::default()
            })
            .build()
            .unwrap()
    }

    fn publish(&mut self, program: Arc<Program>) {
        let sets = Arc::clone(&self.sets);
        let live = self.live.clone();
        let nodes = self.live_nodes.clone();
        let cells = Cells::for_program(
            &program,
            &self.cfg,
            move |id| nodes.contains(&id.0),
            move |id| {
                if live.contains(&id.0) {
                    return None; // already running — carry it
                }
                let p: Box<dyn Plugin> = match id.0 {
                    100 => Box::new(Dc),
                    _ => Box::new(Gain {
                        value: 1.0,
                        sets: Arc::clone(&sets),
                    }),
                };
                Some(p)
            },
        );
        self.live.extend(program.procs().iter().map(|p| p.id.0));
        self.live_nodes
            .extend(program.nodes().iter().map(|n| n.id.0));
        self.handle
            .publish(ProgramUpdate { program, cells })
            .ok()
            .expect("ring has room");
    }

    fn set(&mut self, proc: u64, value: f32) {
        self.handle.control(Control::SetParam {
            proc: ProcId(proc),
            param: 0,
            value,
        });
    }

    /// One block, returning the level that came out. The fader is settled
    /// first, so what is left is the parameter.
    fn level(&mut self) -> f32 {
        let (mut l, mut r) = (vec![0.0; 64], vec![0.0; 64]);
        self.engine.render(&mut l, &mut r);
        l[63]
    }

    fn settle(&mut self) {
        for _ in 0..60 {
            self.level();
        }
    }
}

// ---------------------------------------------------------------------------
// It arrives
// ---------------------------------------------------------------------------

#[test]
fn a_parameter_set_by_the_session_reaches_a_running_plugin() {
    // The whole point, in six lines. Before this, the second `level()` was the
    // same as the first for ever.
    let mut rig = Rig::new();
    let program = rig.program(1, 1);
    rig.publish(program);
    rig.settle();
    assert!((rig.level() - 1.0).abs() < 1e-3, "unity to start with");

    rig.set(1, 0.25);
    assert!(
        (rig.level() - 0.25).abs() < 1e-3,
        "the value reached the plugin"
    );
}

#[test]
fn the_value_survives_a_program_swap() {
    // A carried instance keeps its own state — that is what carrying is for —
    // so the value must not need re-sending on every recompile. This is also
    // the assertion that says the park may report a *delta* rather than every
    // value on every publish.
    let mut rig = Rig::new();
    let program = rig.program(1, 1);
    rig.publish(program);
    rig.settle();
    rig.set(1, 0.5);
    rig.level();

    let again = rig.program(2, 1);
    rig.publish(again);
    rig.level(); // the swap
    assert!((rig.level() - 0.5).abs() < 1e-3, "still where it was put");
}

// ---------------------------------------------------------------------------
// It arrives even when it outruns its program
// ---------------------------------------------------------------------------

#[test]
fn a_value_that_arrives_before_its_program_lands_when_the_program_does() {
    // Reachable in an ordinary frame, not only under a race: `pump_control`
    // runs once per callback and `pump_update` takes one program per block, so
    // "insert a plugin and move its knob" delivers the value first.
    let mut rig = Rig::new();
    let program = rig.program(1, 7);
    rig.set(7, 0.25); // before the program that names ProcId(7) exists
    rig.publish(program);

    rig.settle();
    assert!(
        (rig.level() - 0.25).abs() < 1e-3,
        "the pending value was applied"
    );
}

#[test]
fn a_value_two_programs_early_still_lands() {
    // The engine takes at most one program per block on purpose, so a value can
    // be waiting for longer than one.
    let mut rig = Rig::new();
    rig.set(7, 0.125);
    rig.publish(rig.program(1, 7));
    rig.publish(rig.program(2, 7));

    rig.settle();
    assert!((rig.level() - 0.125).abs() < 1e-3, "got {}", rig.level());
}

#[test]
fn a_value_for_a_processor_that_never_arrives_is_dropped_rather_than_hoarded() {
    // The buffer is fixed and lives on the audio thread, so "wait for ever" is
    // not one of the options. A plugin inserted and removed again in one
    // gesture is how this happens honestly.
    let mut rig = Rig::new();
    rig.publish(rig.program(1, 1));
    rig.settle();

    // One per block, so each really reaches the pending buffer: the control
    // *ring* is 64 deep too, and a burst sent without rendering would be
    // refused there instead, which is a different counter and a different bug.
    for k in 0..300 {
        rig.set(999, k as f32);
        rig.level();
    }
    assert!(
        rig.engine.stats().param_sets_lost > 0,
        "values for a processor no program names must be counted, not kept"
    );
    assert!(
        (rig.level() - 1.0).abs() < 1e-3,
        "and the real chain is untouched"
    );
}

#[test]
fn nothing_is_set_on_a_plugin_that_was_told_nothing() {
    // The counter that makes every other test in this file mean something: a
    // `set_param` that happens on every block would satisfy the level
    // assertions and be a bug.
    let mut rig = Rig::new();
    rig.publish(rig.program(1, 1));
    rig.settle();
    assert_eq!(rig.sets.load(Ordering::Relaxed), 0, "built, never told");

    rig.set(1, 0.5);
    rig.level();
    assert_eq!(rig.sets.load(Ordering::Relaxed), 1, "told exactly once");
    rig.settle();
    assert_eq!(
        rig.sets.load(Ordering::Relaxed),
        1,
        "and not again every block"
    );
}
