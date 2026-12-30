//! **What a program swap must and must not do**, as tests.
//!
//! The reconcile design is only worth anything if a swap is inaudible when the
//! edit was inaudible. These tests are written to observe that from outside —
//! through the rendered samples — rather than by inspecting the state, because
//! the state agreeing with itself proves nothing a user would notice.
//!
//! The probe is [`Ramp`], an instrument whose output is a counter: it emits
//! `n, n+1, n+2, …` where `n` is how many samples it has produced in its life.
//! Carry it across a swap and the ramp continues; rebuild it and the ramp
//! restarts at zero. So "did this keep its state?" becomes "what is the first
//! sample after the swap?", which is exactly the question a click is the
//! audible form of.

use applause_engine_shared as _;

use std::cell::Cell;
use std::collections::HashSet;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use applause_engine::*;

// ---------------------------------------------------------------------------
// Probes
// ---------------------------------------------------------------------------

/// An instrument that emits its own lifetime sample counter, and reports when
/// it is dropped.
struct Ramp {
    n: u64,
    drops: Arc<AtomicU32>,
}

impl Ramp {
    fn boxed(drops: &Arc<AtomicU32>) -> Box<dyn Plugin> {
        Box::new(Ramp {
            n: 0,
            drops: Arc::clone(drops),
        })
    }
}

thread_local! {
    /// How many were dropped by the thread that is asking.
    static DROPPED_HERE: Cell<u32> = const { Cell::new(0) };
}

impl Drop for Ramp {
    fn drop(&mut self) {
        DROPPED_HERE.set(DROPPED_HERE.get() + 1);
        self.drops.fetch_add(1, Ordering::Release);
    }
}

impl Plugin for Ramp {
    fn kind(&self) -> PluginKind {
        PluginKind::Instrument
    }
    fn name(&self) -> &str {
        "ramp"
    }
    fn prepare(&mut self, _sr: f32, _b: usize) {}
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _notes: &[NoteEvent]) {
        for j in 0..l.len() {
            let v = self.n as f32;
            l[j] = v;
            r[j] = v;
            self.n += 1;
        }
    }
}

/// An instrument that holds a note: 1.0 while any note is on, 0.0 otherwise.
/// Its state is *whether a note is sounding*, so a swap that resets it is
/// audible as a dropped note.
#[derive(Default)]
struct Held {
    on: u32,
}

impl Plugin for Held {
    fn kind(&self) -> PluginKind {
        PluginKind::Instrument
    }
    fn name(&self) -> &str {
        "held"
    }
    fn prepare(&mut self, _sr: f32, _b: usize) {}
    fn process(&mut self, l: &mut [f32], r: &mut [f32], notes: &[NoteEvent]) {
        for j in 0..l.len() {
            for e in notes {
                match *e {
                    NoteEvent::On { frame, .. } if frame as usize == j => self.on += 1,
                    NoteEvent::Off { frame, .. } if frame as usize == j => {
                        self.on = self.on.saturating_sub(1)
                    }
                    _ => {}
                }
            }
            let v = if self.on > 0 { 1.0 } else { 0.0 };
            l[j] = v;
            r[j] = v;
        }
    }
}

/// Counts note-ons it is handed. Silent — what it observes is *delivery*, not
/// sound, which is the right resolution for cursor questions.
struct CountNoteOns {
    seen: Arc<AtomicU32>,
}

impl Plugin for CountNoteOns {
    fn kind(&self) -> PluginKind {
        PluginKind::Instrument
    }
    fn name(&self) -> &str {
        "count"
    }
    fn prepare(&mut self, _sr: f32, _b: usize) {}
    fn process(&mut self, l: &mut [f32], r: &mut [f32], notes: &[NoteEvent]) {
        l.fill(0.0);
        r.fill(0.0);
        for e in notes {
            if matches!(e, NoteEvent::On { .. }) {
                self.seen.fetch_add(1, Ordering::Release);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// A stand-in for the session's compiler
// ---------------------------------------------------------------------------

/// Tracks which ids the engine is running, so `Cells` can be built the way the
/// real session will build them: holes for what is live, fresh cells for what
/// is new. Every test that swaps goes through here, which is also a check that
/// the API is usable without a comment next to every call.
struct Compiler {
    cfg: Config,
    live_nodes: HashSet<u64>,
    live_procs: HashSet<u64>,
    generation: u64,
}

impl Compiler {
    fn new() -> Self {
        Self {
            cfg: Config::default(),
            live_nodes: HashSet::new(),
            live_procs: HashSet::new(),
            generation: 0,
        }
    }

    fn next_generation(&mut self) -> u64 {
        self.generation += 1;
        self.generation
    }

    /// Build an update, instantiating a plugin for every processor that isn't
    /// already running.
    fn update(
        &mut self,
        program: Arc<Program>,
        mut make: impl FnMut(ProcId) -> Box<dyn Plugin>,
    ) -> ProgramUpdate {
        let cells = Cells::for_program(
            &program,
            &self.cfg,
            |id| self.live_nodes.contains(&id.0),
            |id| (!self.live_procs.contains(&id.0)).then(|| make(id)),
        );
        self.live_nodes = program.nodes().iter().map(|n| n.id.0).collect();
        self.live_procs = program.procs().iter().map(|p| p.id.0).collect();
        ProgramUpdate { program, cells }
    }

    /// Force a rebuild of every processor instance, keeping every id — what a
    /// sample-rate change looks like from here.
    fn rebuild_all(
        &mut self,
        program: Arc<Program>,
        mut make: impl FnMut(ProcId) -> Box<dyn Plugin>,
    ) -> ProgramUpdate {
        let cells = Cells::for_program(
            &program,
            &self.cfg,
            |id| self.live_nodes.contains(&id.0),
            |id| Some(make(id)),
        );
        self.live_nodes = program.nodes().iter().map(|n| n.id.0).collect();
        self.live_procs = program.procs().iter().map(|p| p.id.0).collect();
        ProgramUpdate { program, cells }
    }
}

/// One node, one instrument, straight to master.
fn one_track(generation: u64, node: u64, proc: u64) -> Arc<Program> {
    ProgramBuilder::new(generation)
        .proc(ProcSpec::new(ProcId(proc)))
        .node(NodeSpec::new(NodeId(node)).chain([ProcId(proc)]))
        .build()
        .unwrap()
}

/// Render one block and return it. Gains are smoothed from silence, so tests
/// that care about the *signal* rather than the ramp divide it back out.
fn block(engine: &mut Engine, n: usize) -> Vec<f32> {
    let mut l = vec![0.0; n];
    let mut r = vec![0.0; n];
    engine.render(&mut l, &mut r);
    l
}

// ---------------------------------------------------------------------------
// Carrying
// ---------------------------------------------------------------------------

/// **The whole point.** A processor that survives an edit keeps running. If
/// this fails, every fader nudge restarts every reverb tail in the session.
#[test]
fn a_processor_in_both_programs_keeps_its_running_state() {
    let mut c = Compiler::new();
    let (mut engine, mut handle, worker) = Engine::new(c.cfg);
    let drops = Arc::new(AtomicU32::new(0));

    let gen = c.next_generation();
    let u = c.update(one_track(gen, 1, 10), |_| Ramp::boxed(&drops));
    handle.publish(u).ok().unwrap();
    block(&mut engine, 64); // swap lands, ramp emits 0..63
    block(&mut engine, 64); // 64..127

    // A new program: same node, same processor, only the gain differs.
    let gen = c.next_generation();
    let program = ProgramBuilder::new(gen)
        .proc(ProcSpec::new(ProcId(10)))
        .node(NodeSpec::new(NodeId(1)).chain([ProcId(10)]).gain_db(-6.0))
        .build()
        .unwrap();
    handle
        .publish(c.update(program, |_| panic!("nothing should be rebuilt")))
        .ok()
        .unwrap();

    let out = block(&mut engine, 64);
    assert!(
        out[0] > 0.0,
        "the carried instrument should still be producing signal"
    );
    assert_eq!(engine.stats().last_swap.procs_carried, 1);
    assert_eq!(engine.stats().last_swap.procs_added, 0);
    assert_eq!(engine.stats().faults, 0);

    worker.sync();
    assert_eq!(
        drops.load(Ordering::Acquire),
        0,
        "nothing was orphaned, so nothing was dropped"
    );
}

/// The ramp read exactly: after a swap the counter continues rather than
/// restarting, which is the difference between a seamless edit and a click.
#[test]
fn the_carried_counter_continues_rather_than_restarting() {
    let mut c = Compiler::new();
    let (mut engine, mut handle, _w) = Engine::new(c.cfg);
    let drops = Arc::new(AtomicU32::new(0));

    // Unity gain, no pan law dip, no mute: node output == instrument output.
    let program = ProgramBuilder::new(1)
        .proc(ProcSpec::new(ProcId(10)))
        .node(NodeSpec::new(NodeId(1)).chain([ProcId(10)]).pan(-1.0))
        .master(MasterPlan {
            pan_law: PanLaw::ZeroDb,
            ..MasterPlan::default()
        })
        .build()
        .unwrap();
    handle
        .publish(c.update(program, |_| Ramp::boxed(&drops)))
        .ok()
        .unwrap();

    // Let the smoothers settle so the fader is at unity and the sample IS the
    // counter.
    for _ in 0..200 {
        block(&mut engine, 64);
    }
    let before = block(&mut engine, 64);
    let last = *before.last().unwrap();

    let program = ProgramBuilder::new(2)
        .proc(ProcSpec::new(ProcId(10)))
        .node(NodeSpec::new(NodeId(1)).chain([ProcId(10)]).pan(-1.0))
        .master(MasterPlan {
            pan_law: PanLaw::ZeroDb,
            ..MasterPlan::default()
        })
        .build()
        .unwrap();
    handle
        .publish(c.update(program, |_| panic!("nothing should be rebuilt")))
        .ok()
        .unwrap();

    let after = block(&mut engine, 64);
    assert_eq!(
        after[0],
        last + 1.0,
        "the ramp must continue across the swap: {last} then {}",
        after[0]
    );
}

/// A clip that is changed where it is not heard changes nothing where it is, to the
/// last bit.
#[test]
fn a_clip_changed_elsewhere_is_not_heard_to_change() {
    let wave = Source::mono((0..30_000).map(|i| (i as f32 * 0.05).sin()).collect());
    let build = |gen: u64, later: u64| {
        let clip = |at, len| ClipSpec::new(Arc::clone(&wave), at, len);
        let node = NodeSpec::new(NodeId(1)).clips([clip(0, 20_000), clip(later, 5_000)]);
        ProgramBuilder::new(gen).node(node).build().unwrap()
    };
    let play = |swapped: bool| {
        let mut c = Compiler::new();
        let (mut engine, mut handle, _w) = Engine::new(c.cfg);
        let mut have = |program| {
            let update = c.update(program, |_| panic!("there are no plugins"));
            handle.publish(update).ok().unwrap();
        };
        have(build(1, 25_000));
        engine.set_playing(true);
        let mut out = Vec::new();
        for i in 0..100 {
            if swapped && i == 50 {
                have(build(2, 28_000));
            }
            out.extend(block(&mut engine, 64));
        }
        out
    };
    let once = play(false);
    assert!(once.iter().any(|x| x.abs() > 0.1));
    assert_eq!(once, play(true));
}

/// Editing clips is an ordinary program change, so the node they sit on keeps
/// everything it was doing.
///
/// This is also the shape of the WSOLA handoff: a pitch-preserving warp is
/// rendered on a worker, and the rendered buffer is simply the source in the
/// next program — nothing to drain on the audio thread, nothing to cap, nothing
/// to stamp. A late program is superseded by the next one, which is a property
/// the swap already had.
#[test]
fn swapping_a_clips_source_leaves_the_rest_of_the_node_running() {
    let mut c = Compiler::new();
    let (mut engine, mut handle, _w) = Engine::new(c.cfg);
    let drops = Arc::new(AtomicU32::new(0));

    let build = |gen: u64, level: f32| {
        ProgramBuilder::new(gen)
            .proc(ProcSpec::new(ProcId(10)))
            .node(
                NodeSpec::new(NodeId(1))
                    .chain([ProcId(10)])
                    .pan(-1.0)
                    // The instrument sums in on top of the clip, so the clip's
                    // contribution is readable as an offset on the ramp.
                    // Long enough to still be playing after the settling run
                    // below has advanced the playhead.
                    .clip(ClipSpec::new(Source::mono(vec![level; 30_000]), 0, 30_000)),
            )
            .master(MasterPlan {
                pan_law: PanLaw::ZeroDb,
                ..MasterPlan::default()
            })
            .build()
            .unwrap()
    };

    handle
        .publish(c.update(build(1, 100.0), |_| Ramp::boxed(&drops)))
        .ok()
        .unwrap();
    engine.set_playing(true);
    for _ in 0..200 {
        block(&mut engine, 64);
    }
    let before = block(&mut engine, 64);
    let last = *before.last().unwrap();

    // A different source under the same clip — what a finished warp render is.
    handle
        .publish(c.update(build(2, 500.0), |_| panic!("nothing should be rebuilt")))
        .ok()
        .unwrap();
    // The clip under the transport is another from one sample to the next, so the new
    // one comes in over 256 of them and not at once. Not exact: a settled one-pole
    // fader sits within an f32 ULP of unity rather than at it, so a level read through
    // one carries that scale.
    let after: Vec<f32> = (0..5).flat_map(|_| block(&mut engine, 64)).collect();
    let mut was = last;
    for (i, x) in after.iter().enumerate() {
        let step = x - was;
        let want = if i <= 256 { 1.0 + 400.0 / 257.0 } else { 1.0 };
        assert!((step - want).abs() < 0.05, "at {i}: {was} then {x}, a step of {step}");
        was = *x;
    }
    assert_eq!(
        drops.load(Ordering::Acquire),
        0,
        "the instrument was carried, not rebuilt"
    );
}

/// A note sounding when the program changes keeps sounding. This is the
/// user-visible statement of the same property, and the one that would be
/// reported as a bug.
#[test]
fn a_note_sounding_through_a_swap_is_not_cut_off() {
    let mut c = Compiler::new();
    let (mut engine, mut handle, _w) = Engine::new(c.cfg);

    let program = ProgramBuilder::new(1)
        .proc(ProcSpec::new(ProcId(10)))
        .node(
            NodeSpec::new(NodeId(1))
                .chain([ProcId(10)])
                .pan(-1.0)
                .events([Event {
                    at: 0,
                    ev: NoteEvent::On {
                        frame: 0,
                        pitch: 60,
                        velocity: 1.0,
                        channel: 0,
                    },
                }]),
        )
        .master(MasterPlan {
            pan_law: PanLaw::ZeroDb,
            ..MasterPlan::default()
        })
        .build()
        .unwrap();
    handle
        .publish(c.update(program, |_| Box::new(Held::default())))
        .ok()
        .unwrap();
    engine.set_playing(true);
    for _ in 0..400 {
        block(&mut engine, 64);
    }
    assert!(
        block(&mut engine, 64)[0] > 0.9,
        "the note should be sounding before the swap"
    );

    // Now change something unrelated — and, importantly, publish a program
    // whose event list no longer contains the note-on, because it is in the
    // past. That is what a real recompile produces.
    let program = ProgramBuilder::new(2)
        .proc(ProcSpec::new(ProcId(10)))
        .node(
            NodeSpec::new(NodeId(1))
                .chain([ProcId(10)])
                .pan(-1.0)
                .events([Event {
                    at: 0,
                    ev: NoteEvent::On {
                        frame: 0,
                        pitch: 60,
                        velocity: 1.0,
                        channel: 0,
                    },
                }]),
        )
        .master(MasterPlan {
            pan_law: PanLaw::ZeroDb,
            ..MasterPlan::default()
        })
        .build()
        .unwrap();
    handle
        .publish(c.update(program, |_| panic!("nothing should be rebuilt")))
        .ok()
        .unwrap();

    let after = block(&mut engine, 64);
    assert!(
        after[0] > 0.9,
        "the held note must survive the swap; got {} — the voice was reset",
        after[0]
    );
}

/// The cursor cannot be carried: it indexes the *old* program's event list,
/// and the new one may be longer, shorter, or differently spaced. It is
/// re-derived at the playhead instead.
///
/// The hazard is specific, so the test is too: the new program has far more
/// past events than the old one. A carried cursor would sit in the middle of
/// the new list and flush everything after it into the next block — a whole
/// bar of notes firing at once because someone dragged a fader.
#[test]
fn a_swap_does_not_replay_events_that_are_already_in_the_past() {
    let mut c = Compiler::new();
    let (mut engine, mut handle, _w) = Engine::new(c.cfg);
    let ons = Arc::new(AtomicU32::new(0));

    // Program A: two events, right at the start.
    let sparse = vec![
        Event {
            at: 0,
            ev: NoteEvent::On {
                frame: 0,
                pitch: 60,
                velocity: 1.0,
                channel: 0,
            },
        },
        Event {
            at: 10,
            ev: NoteEvent::Off {
                frame: 0,
                pitch: 60,
                channel: 0,
            },
        },
    ];
    let program = ProgramBuilder::new(1)
        .proc(ProcSpec::new(ProcId(10)))
        .node(NodeSpec::new(NodeId(1)).chain([ProcId(10)]).events(sparse))
        .build()
        .unwrap();
    let counter = Arc::clone(&ons);
    handle
        .publish(c.update(program, move |_| -> Box<dyn Plugin> {
            Box::new(CountNoteOns {
                seen: Arc::clone(&counter),
            })
        }))
        .ok()
        .unwrap();
    engine.set_playing(true);
    for _ in 0..64 {
        block(&mut engine, 64); // playhead 4096; both events long past
    }
    assert_eq!(ons.load(Ordering::Acquire), 1, "one note-on played");

    // Program B: 200 events, ALL before the playhead. The correct cursor is
    // 200; a carried one would be 2.
    let dense: Vec<Event> = (0..100)
        .flat_map(|k| {
            [
                Event {
                    at: k * 20,
                    ev: NoteEvent::On {
                        frame: 0,
                        pitch: 60,
                        velocity: 1.0,
                        channel: 0,
                    },
                },
                Event {
                    at: k * 20 + 10,
                    ev: NoteEvent::Off {
                        frame: 0,
                        pitch: 60,
                        channel: 0,
                    },
                },
            ]
        })
        .collect();
    let program = ProgramBuilder::new(2)
        .proc(ProcSpec::new(ProcId(10)))
        .node(NodeSpec::new(NodeId(1)).chain([ProcId(10)]).events(dense))
        .build()
        .unwrap();
    handle
        .publish(c.update(program, |_| panic!("nothing should be rebuilt")))
        .ok()
        .unwrap();

    block(&mut engine, 64);
    assert_eq!(
        ons.load(Ordering::Acquire),
        1,
        "the swap replayed events from the past — the cursor was carried instead of re-seeked"
    );

    // And the converse: locating backwards *does* make them play again.
    engine.seek(0);
    block(&mut engine, 64);
    assert!(
        ons.load(Ordering::Acquire) > 1,
        "seeking back to the start must re-arm the events, not skip them"
    );
}

// ---------------------------------------------------------------------------
// Adding and retiring
// ---------------------------------------------------------------------------

/// Removing a processor retires it **off the audio thread**. The two
/// assertions around `sync()` are the test: not dropped by the swap, dropped
/// by the worker.
#[test]
fn a_removed_processor_is_dropped_by_the_disposal_thread_not_the_callback() {
    let mut c = Compiler::new();
    let (mut engine, mut handle, worker) = Engine::new(c.cfg);
    let drops = Arc::new(AtomicU32::new(0));

    handle
        .publish(c.update(one_track(1, 1, 10), |_| Ramp::boxed(&drops)))
        .ok()
        .unwrap();
    block(&mut engine, 64);

    // Same node, different processor id: the old instance is orphaned.
    handle
        .publish(c.update(one_track(2, 1, 11), |_| Ramp::boxed(&drops)))
        .ok()
        .unwrap();
    block(&mut engine, 64);

    // The callback is this thread. The disposal thread may have dropped it by
    // now, and is welcome to.
    assert_eq!(
        DROPPED_HERE.get(),
        0,
        "the orphan must leave the callback alive — dropping a plugin there can mean dlclose"
    );
    let swap = engine.stats().last_swap;
    assert_eq!(
        (swap.procs_added, swap.procs_retired, swap.procs_carried),
        (1, 1, 0)
    );

    worker.sync();
    assert_eq!(
        drops.load(Ordering::Acquire),
        1,
        "and then actually be dropped"
    );
}

/// The whole graph going away retires all of it, and the engine keeps
/// rendering silence rather than faulting.
#[test]
fn emptying_the_graph_retires_everything_and_renders_silence() {
    let mut c = Compiler::new();
    let (mut engine, mut handle, worker) = Engine::new(c.cfg);
    let drops = Arc::new(AtomicU32::new(0));

    let program = ProgramBuilder::new(1)
        .proc(ProcSpec::new(ProcId(10)))
        .proc(ProcSpec::new(ProcId(11)))
        .node(NodeSpec::new(NodeId(1)).chain([ProcId(10)]))
        .node(NodeSpec::new(NodeId(2)).chain([ProcId(11)]))
        .build()
        .unwrap();
    handle
        .publish(c.update(program, |_| Ramp::boxed(&drops)))
        .ok()
        .unwrap();
    block(&mut engine, 64);

    handle
        .publish(c.update(ProgramBuilder::new(2).build().unwrap(), |_| unreachable!()))
        .ok()
        .unwrap();
    let out = block(&mut engine, 64);

    assert!(
        out.iter().all(|&s| s == 0.0),
        "an empty program renders silence"
    );
    let swap = engine.stats().last_swap;
    assert_eq!((swap.nodes_retired, swap.procs_retired), (2, 2));
    worker.sync();
    assert_eq!(drops.load(Ordering::Acquire), 2);
}

/// A brand-new node starts from silence and fades in, rather than appearing at
/// full level, because a track that pops into existence mid-take is a click on
/// the render.
#[test]
fn a_new_node_fades_in_instead_of_popping() {
    let mut c = Compiler::new();
    let (mut engine, mut handle, _w) = Engine::new(c.cfg);
    let drops = Arc::new(AtomicU32::new(0));

    let program = ProgramBuilder::new(1)
        .proc(ProcSpec::new(ProcId(10)))
        .node(NodeSpec::new(NodeId(1)).chain([ProcId(10)]).pan(-1.0))
        .master(MasterPlan {
            pan_law: PanLaw::ZeroDb,
            ..MasterPlan::default()
        })
        .build()
        .unwrap();
    handle
        .publish(c.update(program, |_| Ramp::boxed(&drops)))
        .ok()
        .unwrap();

    let out = block(&mut engine, 64);
    assert_eq!(out[0], 0.0, "the first sample of a new node is silent");
    assert!(out[63] > 0.0, "and it ramps up");
    assert!(
        out.windows(2).all(|w| w[0] <= w[1]),
        "monotonic fade-in, no step"
    );
}

/// The compiler is allowed to demand a fresh instance for an id that is
/// already running — which is how a sample-rate change is expressed. The old
/// instance is retired even though its id survived.
#[test]
fn a_forced_rebuild_replaces_instances_while_keeping_their_ids() {
    let mut c = Compiler::new();
    let (mut engine, mut handle, worker) = Engine::new(c.cfg);
    let drops = Arc::new(AtomicU32::new(0));

    handle
        .publish(c.update(one_track(1, 1, 10), |_| Ramp::boxed(&drops)))
        .ok()
        .unwrap();
    block(&mut engine, 64);

    let rebuilt = c.rebuild_all(one_track(2, 1, 10), |_| Ramp::boxed(&drops));
    handle.publish(rebuilt).ok().unwrap();
    block(&mut engine, 64);

    let swap = engine.stats().last_swap;
    assert_eq!(
        (swap.procs_carried, swap.procs_added, swap.procs_retired),
        (0, 1, 1),
        "the id matched, but the compiler pre-filled the slot, so the old instance goes"
    );
    assert_eq!(swap.faults, 0);
    worker.sync();
    assert_eq!(drops.load(Ordering::Acquire), 1);
}

// ---------------------------------------------------------------------------
// The merge itself
// ---------------------------------------------------------------------------

/// Interleaved id sets — the case the merge join exists for. Ids 3 and 9
/// survive, 7 goes, 11 arrives, and none of that depends on declaration order.
#[test]
fn interleaved_id_sets_carry_add_and_retire_in_one_pass() {
    let mut c = Compiler::new();
    let (mut engine, mut handle, worker) = Engine::new(c.cfg);
    let drops = Arc::new(AtomicU32::new(0));

    let mut b = ProgramBuilder::new(1);
    for id in [3u64, 7, 9] {
        b.proc(ProcSpec::new(ProcId(id)));
        b.node(NodeSpec::new(NodeId(100 + id)).chain([ProcId(id)]));
    }
    handle
        .publish(c.update(b.build().unwrap(), |_| Ramp::boxed(&drops)))
        .ok()
        .unwrap();
    block(&mut engine, 64);

    // Declared out of order on purpose: the builder sorts, the merge relies on it.
    let mut b = ProgramBuilder::new(2);
    for id in [11u64, 3, 9] {
        b.proc(ProcSpec::new(ProcId(id)));
        b.node(NodeSpec::new(NodeId(100 + id)).chain([ProcId(id)]));
    }
    handle
        .publish(c.update(b.build().unwrap(), |_| Ramp::boxed(&drops)))
        .ok()
        .unwrap();
    block(&mut engine, 64);

    let swap = engine.stats().last_swap;
    assert_eq!(
        (swap.procs_carried, swap.procs_added, swap.procs_retired),
        (2, 1, 1)
    );
    assert_eq!(
        (swap.nodes_carried, swap.nodes_added, swap.nodes_retired),
        (2, 1, 1)
    );
    assert_eq!(swap.faults, 0);
    worker.sync();
    assert_eq!(drops.load(Ordering::Acquire), 1, "only id 7 was orphaned");
}

/// A compiler that asks the engine to carry something it isn't running cannot
/// be obeyed — building the missing cell would mean allocating. The engine
/// counts the fault, skips that processor, and keeps rendering. Degrading
/// beats an xrun, and beats a panic considerably.
#[test]
fn a_carry_for_something_not_running_is_counted_not_fatal() {
    let cfg = Config::default();
    let (mut engine, mut handle, _w) = Engine::new(cfg);

    // Hand-build an update that lies: it claims node 1 and proc 10 are already
    // live, on an engine that has never seen either.
    let program = one_track(1, 1, 10);
    let cells = Cells::for_program(&program, &cfg, |_| true, |_| None);
    handle
        .publish(ProgramUpdate { program, cells })
        .ok()
        .unwrap();

    let out = block(&mut engine, 64);
    assert_eq!(
        engine.stats().faults,
        2,
        "one node and one processor were unbuildable"
    );
    assert!(
        out.iter().all(|&s| s == 0.0),
        "the faulted node renders silence"
    );

    // And it recovers: a correct program afterwards works normally.
    let mut c = Compiler::new();
    let drops = Arc::new(AtomicU32::new(0));
    handle
        .publish(c.update(one_track(2, 1, 10), |_| Ramp::boxed(&drops)))
        .ok()
        .unwrap();
    block(&mut engine, 64);
    assert!(
        block(&mut engine, 64).iter().any(|&s| s != 0.0),
        "back to producing signal"
    );
}

// ---------------------------------------------------------------------------
// Back-pressure
// ---------------------------------------------------------------------------

/// A rejected publish comes back rather than vanishing, so the session can
/// coalesce it into the next program instead of losing the plugin instances
/// inside it.
#[test]
fn a_full_update_ring_hands_the_update_back() {
    let mut c = Compiler::new();
    let (_engine, mut handle, _w) = Engine::new(c.cfg);
    let drops = Arc::new(AtomicU32::new(0));

    let mut rejected = None;
    for g in 0..64 {
        let u = c.update(one_track(g, 1, 10), |_| Ramp::boxed(&drops));
        if let Err(back) = handle.publish(u) {
            rejected = Some(back);
            break;
        }
    }
    let back = rejected.expect("the ring is bounded, so this must happen");
    assert_eq!(
        back.program.nodes().len(),
        1,
        "the update came back intact, not dropped"
    );
}

/// Routing still works after a swap that rearranges it: this is the check that
/// resolved indices were rebuilt rather than carried.
/// One swap a block is for an engine that is playing. A song that is started is
/// started as it is now, not as it was some edits ago.
#[test]
fn a_song_starts_with_everything_that_is_waiting_and_then_takes_one_a_block() {
    let (mut engine, mut handle, _disposal) = Engine::new(Config::default());
    let mut c = Compiler::new();
    let edit = |c: &mut Compiler, handle: &mut EngineHandle| {
        let program = one_track(c.next_generation(), 1, 10);
        let update = c.update(program, |_| Box::new(Held::default()));
        assert!(handle.publish(update).is_ok());
    };
    for _ in 0..5 {
        edit(&mut c, &mut handle);
    }
    handle.control(Control::Play(true));
    block(&mut engine, 64);
    assert_eq!(engine.stats().swaps, 5);
    assert_eq!(engine.program().generation(), 5);
    for _ in 0..3 {
        edit(&mut c, &mut handle);
    }
    for k in 6..=8 {
        block(&mut engine, 64);
        assert_eq!(engine.stats().swaps, k);
    }
}

#[test]
fn rerouting_a_node_into_a_bus_takes_effect_on_the_next_block() {
    let mut c = Compiler::new();
    let (mut engine, mut handle, _w) = Engine::new(c.cfg);
    let drops = Arc::new(AtomicU32::new(0));

    // Track 1 -> master; bus 2 exists but is fed by nothing.
    let program = ProgramBuilder::new(1)
        .proc(ProcSpec::new(ProcId(10)))
        .node(NodeSpec::new(NodeId(1)).chain([ProcId(10)]))
        .node(NodeSpec::new(NodeId(2)))
        .build()
        .unwrap();
    handle
        .publish(c.update(program, |_| Ramp::boxed(&drops)))
        .ok()
        .unwrap();
    for _ in 0..200 {
        block(&mut engine, 64);
    }
    engine.take_peak(1);
    block(&mut engine, 64);
    assert_eq!(engine.take_peak(1), 0.0, "the bus is fed by nothing yet");

    // Now route track 1 into the bus, muting the bus so nothing reaches master
    // — the only way signal shows up is through the bus's own meter.
    let program = ProgramBuilder::new(2)
        .proc(ProcSpec::new(ProcId(10)))
        .node(
            NodeSpec::new(NodeId(1))
                .chain([ProcId(10)])
                .into_node(NodeId(2)),
        )
        .node(NodeSpec::new(NodeId(2)))
        .build()
        .unwrap();
    handle
        .publish(c.update(program, |_| panic!("nothing should be rebuilt")))
        .ok()
        .unwrap();
    for _ in 0..10 {
        block(&mut engine, 64);
    }
    assert!(engine.take_peak(1) > 0.0, "the bus now carries the track");
}
