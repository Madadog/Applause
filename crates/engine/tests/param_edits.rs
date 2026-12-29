//! **A parameter the plugin moved**, on its way back off the audio thread.
//!
//! The other direction from every other parameter test here. A lane, a fader
//! and a `SetParam` all push a value *into* a plugin; this is what happens when
//! the plugin says one changed by itself — a knob in its own editor, a preset it
//! loaded — and the host has to find out.
//!
//! It has to be streamed, for the reason a recorded note does: while a device
//! callback owns the engine, the session cannot reach a live plugin at all. So
//! the engine drains each plugin after it runs and pushes what it finds into a
//! ring, exactly as `midi_record.rs` describes for note events.

use applause_engine_shared as _;

use std::collections::HashSet;

use applause_engine::*;

/// An effect that reports a parameter move on its next block — a plugin whose
/// own editor was touched, in the smallest possible form.
///
/// It also *takes* values, so a test can prove the two directions do not cross:
/// what the host sets is not what comes back.
#[derive(Default)]
struct Knob {
    /// What the host set, and what the plugin multiplies by.
    value: f32,
    /// Moves to report on the next drain.
    pending: Vec<(u32, f32)>,
    /// How many times the engine asked. A plugin is asked once per block, and
    /// this is how a test can tell "reported nothing" from "was never asked".
    asked: std::sync::Arc<std::sync::atomic::AtomicU64>,
}

impl Plugin for Knob {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }
    fn name(&self) -> &str {
        "knob"
    }
    fn prepare(&mut self, _sr: f32, _b: usize) {}
    fn set_param(&mut self, _id: u32, value: f32) {
        self.value = value;
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _n: &[NoteEvent]) {
        for j in 0..l.len() {
            l[j] *= self.value;
            r[j] *= self.value;
        }
    }
    fn take_param_edits(&mut self, report: &mut dyn FnMut(u32, f32)) {
        self.asked
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        for (id, value) in self.pending.drain(..) {
            report(id, value);
        }
    }
}

/// A DC source, so the chain has something to process.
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
    live_nodes: HashSet<u64>,
    live_procs: HashSet<u64>,
    asked: std::sync::Arc<std::sync::atomic::AtomicU64>,
}

impl Rig {
    /// An engine running one node whose chain is a DC source and `knobs`
    /// reporting plugins, one per `ProcId` in `ids`.
    fn new(edits: Vec<(u32, Vec<(u32, f32)>)>) -> Self {
        let cfg = Config::default();
        let (mut engine, mut handle, worker) = Engine::new(cfg);
        let asked = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));

        let mut builder = ProgramBuilder::new(1);
        builder.proc(ProcSpec::new(ProcId(100)));
        let mut chain = vec![ProcId(100)];
        for (id, _) in &edits {
            builder.proc(ProcSpec::new(ProcId(*id as u64)));
            chain.push(ProcId(*id as u64));
        }
        let program = builder
            .node(NodeSpec::new(NodeId(10)).chain(chain))
            .master(MasterPlan {
                pan_law: PanLaw::ZeroDb,
                ..MasterPlan::default()
            })
            .build()
            .unwrap();

        let pending = edits.clone();
        let made = std::sync::Arc::clone(&asked);
        let cells = Cells::for_program(
            &program,
            &cfg,
            |_| false,
            |id| -> Option<Box<dyn Plugin>> {
                if id.0 == 100 {
                    return Some(Box::new(Dc));
                }
                let mine = pending
                    .iter()
                    .find(|(pid, _)| *pid as u64 == id.0)
                    .map(|(_, evs)| evs.clone())
                    .unwrap_or_default();
                Some(Box::new(Knob {
                    value: 1.0,
                    pending: mine,
                    asked: std::sync::Arc::clone(&made),
                }))
            },
        );
        let live_nodes = program.nodes().iter().map(|n| n.id.0).collect();
        let live_procs = program.procs().iter().map(|p| p.id.0).collect();
        handle
            .publish(ProgramUpdate { program, cells })
            .ok()
            .expect("ring has room");
        let (mut l, mut r) = (vec![0.0; 64], vec![0.0; 64]);
        engine.render(&mut l, &mut r);
        Self {
            cfg,
            engine,
            handle,
            _worker: worker,
            live_nodes,
            live_procs,
            asked,
        }
    }

    fn blocks(&mut self, n: usize) {
        let (mut l, mut r) = (vec![0.0; 64], vec![0.0; 64]);
        for _ in 0..n {
            self.engine.render(&mut l, &mut r);
        }
    }
}

#[test]
fn a_parameter_the_plugin_moved_reaches_the_handle() {
    // The whole path: the plugin reports, the engine drains it after the call
    // that could have produced it, the ring carries it, the session side picks
    // it up — with the *processor's* id on it, which is the only thing that
    // makes it addressable in a document.
    let mut rig = Rig::new(vec![(200, vec![(7, 0.25)])]);
    rig.blocks(2);

    let edits = rig.handle.pop_param_edits();
    assert_eq!(
        edits,
        vec![ParamEdit {
            proc: ProcId(200),
            param: 7,
            value: 0.25
        }]
    );
    assert!(
        rig.handle.pop_param_edits().is_empty(),
        "draining must consume"
    );
}

#[test]
fn every_plugin_is_asked_every_block_and_a_quiet_one_reports_nothing() {
    // "Nothing came back" has to mean "nothing moved" rather than "nobody
    // asked" — the drain is what a plugin's own editor depends on, and a host
    // that only asked when it thought something had changed would never ask.
    let mut rig = Rig::new(vec![(200, Vec::new())]);
    rig.blocks(4);
    assert!(rig.handle.pop_param_edits().is_empty());
    assert_eq!(
        rig.asked.load(std::sync::atomic::Ordering::Relaxed),
        5,
        "one drain per block, including the one the rig renders to settle"
    );
}

#[test]
fn each_plugin_in_a_chain_reports_under_its_own_id() {
    // Two processors on one node: the edit names the *processor*, not the node,
    // or a chain of four would report four parameters onto whichever one the
    // host guessed.
    let mut rig = Rig::new(vec![(200, vec![(1, 0.5)]), (201, vec![(1, 0.75)])]);
    rig.blocks(2);

    let mut edits = rig.handle.pop_param_edits();
    edits.sort_by_key(|e| e.proc.0);
    assert_eq!(
        edits,
        vec![
            ParamEdit {
                proc: ProcId(200),
                param: 1,
                value: 0.5
            },
            ParamEdit {
                proc: ProcId(201),
                param: 1,
                value: 0.75
            },
        ]
    );
}

#[test]
fn a_bypassed_plugin_reports_nothing_because_it_did_not_run() {
    // Bypass skips the whole slot — including the drain, which is the honest
    // answer: a plugin the engine never called cannot have moved anything, and
    // its editor is not being pumped by this path either.
    let cfg = Config::default();
    let (mut engine, mut handle, _worker) = Engine::new(cfg);
    let program = ProgramBuilder::new(1)
        .proc(ProcSpec::new(ProcId(100)))
        .proc(ProcSpec::new(ProcId(200)).bypassed(true))
        .node(NodeSpec::new(NodeId(10)).chain([ProcId(100), ProcId(200)]))
        .master(MasterPlan {
            pan_law: PanLaw::ZeroDb,
            ..MasterPlan::default()
        })
        .build()
        .unwrap();
    let cells = Cells::for_program(
        &program,
        &cfg,
        |_| false,
        |id| -> Option<Box<dyn Plugin>> {
            match id.0 {
                100 => Some(Box::new(Dc)),
                _ => Some(Box::new(Knob {
                    value: 1.0,
                    pending: vec![(3, 0.9)],
                    asked: Default::default(),
                })),
            }
        },
    );
    handle
        .publish(ProgramUpdate { program, cells })
        .ok()
        .expect("ring has room");
    let (mut l, mut r) = (vec![0.0; 64], vec![0.0; 64]);
    for _ in 0..4 {
        engine.render(&mut l, &mut r);
    }
    assert!(handle.pop_param_edits().is_empty());
}

#[test]
fn edits_the_ring_refuses_are_counted_rather_than_silently_lost() {
    // A plugin can report faster than a session polls — a knob dragged while
    // the ui is stalled. The overflow is dropped, deliberately: the *last*
    // value of a gesture is the one that matters, and blocking the audio
    // thread on a ui is the one thing that must not happen. But it is counted,
    // because a number in the readout is how "why did my knob jump" gets
    // answered.
    let mut rig = Rig::new(vec![(200, Vec::new())]);
    // More than the ring holds, a block at a time, with nobody draining.
    const FLOOD: usize = 10_000;
    let flood: Vec<(u32, f32)> = (0..FLOOD).map(|i| (i as u32, i as f32)).collect();
    for chunk in flood.chunks(200) {
        rig.reload(chunk.to_vec());
        rig.blocks(1);
    }
    let stats = rig.engine.stats();
    let taken = rig.handle.pop_param_edits().len();
    assert!(taken > 0 && taken < FLOOD, "{taken} of {FLOOD} arrived");
    assert_eq!(stats.param_edits_dropped, (FLOOD - taken) as u64);
}

impl Rig {
    /// Give the running plugin a new batch to report, by publishing a fresh
    /// cell for it.
    fn reload(&mut self, pending: Vec<(u32, f32)>) {
        let program = ProgramBuilder::new(2)
            .proc(ProcSpec::new(ProcId(100)))
            .proc(ProcSpec::new(ProcId(200)))
            .node(NodeSpec::new(NodeId(10)).chain([ProcId(100), ProcId(200)]))
            .master(MasterPlan {
                pan_law: PanLaw::ZeroDb,
                ..MasterPlan::default()
            })
            .build()
            .unwrap();
        let live = std::mem::take(&mut self.live_procs);
        let asked = std::sync::Arc::clone(&self.asked);
        let cells = Cells::for_program(
            &program,
            &self.cfg,
            |id| self.live_nodes.contains(&id.0),
            |id| -> Option<Box<dyn Plugin>> {
                if id.0 == 100 {
                    return (!live.contains(&id.0)).then(|| Box::new(Dc) as Box<dyn Plugin>);
                }
                Some(Box::new(Knob {
                    value: 1.0,
                    pending: pending.clone(),
                    asked: std::sync::Arc::clone(&asked),
                }))
            },
        );
        self.live_procs = program.procs().iter().map(|p| p.id.0).collect();
        self.handle
            .publish(ProgramUpdate { program, cells })
            .ok()
            .expect("ring has room");
    }
}
