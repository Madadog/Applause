//! **Automation**: lanes flattened off-thread into sorted corners, read along
//! the straight lines between them by binary search at the playhead.
//!
//! A lane being written by a live Touch/Latch/Write pass is suppressed by
//! **not emitting it** — when a graph change means recompiling anyway, no
//! side-channel suppression list is needed. See
//! [`a_lane_the_compiler_omits_leaves_the_static_value_in_charge`].
//!
//! Automation needs nothing from reconcile. The event cursor has to be
//! re-seeked on every swap because it indexes the old program's list; a binary
//! search at the playhead is stateless, so a lane can be added, moved or
//! removed mid-note for free.

use applause_engine_shared as _;

use std::collections::HashSet;
use std::sync::Arc;

use applause_engine::*;

/// A DC source, so a fader level reads straight off a sample.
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

/// An effect that multiplies by parameter 0, so a param lane is audible.
struct ParamGain(f32);

impl Plugin for ParamGain {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }
    fn name(&self) -> &str {
        "param-gain"
    }
    fn prepare(&mut self, _sr: f32, _b: usize) {}
    fn set_param(&mut self, _id: u32, value: f32) {
        self.0 = value;
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _n: &[NoteEvent]) {
        for j in 0..l.len() {
            l[j] *= self.0;
            r[j] *= self.0;
        }
    }
}

struct Rig {
    cfg: Config,
    engine: Engine,
    handle: EngineHandle,
    _worker: DisposalWorker,
    live_nodes: HashSet<u64>,
    live_procs: HashSet<u64>,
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
            live_nodes: HashSet::new(),
            live_procs: HashSet::new(),
        }
    }

    fn load(&mut self, program: Arc<Program>) {
        let cells = Cells::for_program(
            &program,
            &self.cfg,
            |id| self.live_nodes.contains(&id.0),
            |id| {
                (!self.live_procs.contains(&id.0)).then(|| -> Box<dyn Plugin> {
                    if id.0 % 2 == 0 {
                        Box::new(Dc)
                    } else {
                        Box::new(ParamGain(1.0))
                    }
                })
            },
        );
        self.live_nodes = program.nodes().iter().map(|n| n.id.0).collect();
        self.live_procs = program.procs().iter().map(|p| p.id.0).collect();
        self.handle
            .publish(ProgramUpdate { program, cells })
            .ok()
            .expect("ring has room");
    }

    /// Settle the fader ramps at `at` and read the level there.
    fn level_at(&mut self, at: u64) -> f32 {
        let (mut l, mut r) = (vec![0.0; 64], vec![0.0; 64]);
        for _ in 0..600 {
            self.engine.seek(at);
            self.engine.render(&mut l, &mut r);
        }
        l[63]
    }
}

fn flat_master() -> MasterPlan {
    MasterPlan {
        pan_law: PanLaw::ZeroDb,
        ..MasterPlan::default()
    }
}

/// One DC track through a param-gain effect, with whatever lanes are given.
fn track(generation: u64, lanes: Vec<(AutoTargetSpec, Vec<AutoPoint>)>) -> Arc<Program> {
    let mut node = NodeSpec::new(NodeId(10)).chain([ProcId(100), ProcId(101)]);
    for (target, points) in lanes {
        node = node.automate(target, points);
    }
    ProgramBuilder::new(generation)
        .proc(ProcSpec::new(ProcId(100))) // even -> Dc
        .proc(ProcSpec::new(ProcId(101))) // odd  -> ParamGain
        .node(node)
        .master(flat_master())
        .build()
        .unwrap()
}

fn steps(points: &[(u64, f64)]) -> Vec<AutoPoint> {
    points
        .iter()
        .map(|&(at, value)| AutoPoint { at, value })
        .collect()
}

/// A gain lane replaces the static fader, and runs straight from each corner
/// to the next: a step is two corners on one sample.
#[test]
fn a_gain_lane_drives_the_fader_along_the_lines_between_its_corners() {
    let mut rig = Rig::new();
    rig.load(track(
        1,
        vec![(
            AutoTargetSpec::Gain,
            steps(&[
                (0, 0.0),
                (10_000, 0.0),
                (10_000, -6.0206),
                (20_000, -6.0206),
                (30_000, -18.0618),
                (40_000, -60.0),
            ]),
        )],
    ));

    assert!((rig.level_at(0) - 1.0).abs() < 1e-2);
    assert!(
        (rig.level_at(9_000) - 1.0).abs() < 1e-2,
        "flat up to the step"
    );
    assert!((rig.level_at(10_200) - 0.5).abs() < 1e-2, "and down it");
    assert!((rig.level_at(20_000) - 0.5).abs() < 1e-2);
    assert!(
        (rig.level_at(25_000) - 0.25).abs() < 1e-2,
        "half way down a ramp is half way in decibels"
    );
    assert!((rig.level_at(30_000) - 0.125).abs() < 1e-2);
    assert!(rig.level_at(45_000) < 1e-2);
}

/// The transport rolling over a ramp follows it to the sample, not a block at
/// a time: the level a sample is given is the lane's value where it sits.
#[test]
fn a_ramp_is_followed_inside_a_block() {
    let mut rig = Rig::new();
    // From silence to unity over eight blocks' worth of samples.
    let block = rig.cfg.max_block as u64;
    rig.load(track(
        1,
        vec![(
            AutoTargetSpec::Gain,
            steps(&[(0, -60.0), (block * 4, -60.0), (block * 12, 0.0)]),
        )],
    ));
    rig.level_at(block * 4);
    rig.engine.seek(block * 4);
    rig.engine.set_playing(true);
    let (mut l, mut r) = (vec![0.0; block as usize], vec![0.0; block as usize]);
    let db = |x: f32| 20.0 * x.max(1e-9).log10();
    for k in 0..8 {
        rig.engine.render(&mut l, &mut r);
        assert!(l.windows(2).all(|w| w[1] >= w[0]), "it never steps back");
        // Past the first block, where the ramp is still getting under way; and
        // to within the half decibel by which the fader rounds a corner.
        for j in [0, block as usize / 3, block as usize - 1] {
            let want = -60.0 + 60.0 * (k as f32 + j as f32 / block as f32) / 8.0;
            let got = db(l[j]);
            assert!(
                k == 0 || (got - want).abs() < 0.5,
                "block {k}, sample {j}: the lane says {want} dB and the fader is at {got}"
            );
        }
    }
}

/// A pan lane, a mute lane and a send lane each do what the control does.
#[test]
fn pan_mute_and_send_lanes_drive_what_the_controls_do() {
    let bus = NodeId(20);
    let build = |lanes: Vec<(AutoTargetSpec, Vec<AutoPoint>)>| {
        let mut node = NodeSpec::new(NodeId(10))
            .chain([ProcId(100), ProcId(101)])
            .unrouted()
            .send(bus, 0.0, false);
        for (target, points) in lanes {
            node = node.automate(target, points);
        }
        ProgramBuilder::new(1)
            .proc(ProcSpec::new(ProcId(100)))
            .proc(ProcSpec::new(ProcId(101)))
            .node(node)
            .node(NodeSpec::new(bus))
            .master(flat_master())
            .build()
            .unwrap()
    };

    // The send: shut, then open, then −6 dB.
    let mut rig = Rig::new();
    rig.load(build(vec![(
        AutoTargetSpec::Send { dest: bus },
        steps(&[(0, -60.0), (10_000, -60.0), (10_000, 0.0), (20_000, 0.0), (20_000, -6.0206)]),
    )]));
    assert!(rig.level_at(5_000) < 1e-4, "a send at its floor is shut");
    assert!((rig.level_at(15_000) - 1.0).abs() < 1e-2);
    assert!((rig.level_at(25_000) - 0.5).abs() < 1e-2);

    // The mute: on from a half up, and it shuts the send with the track.
    let mut rig = Rig::new();
    rig.load(build(vec![(
        AutoTargetSpec::Mute,
        steps(&[(0, 0.0), (10_000, 0.0), (10_000, 1.0), (20_000, 1.0), (20_000, 0.0)]),
    )]));
    assert!((rig.level_at(5_000) - 1.0).abs() < 1e-2);
    assert!(rig.level_at(15_000) < 1e-3, "muted");
    assert!((rig.level_at(25_000) - 1.0).abs() < 1e-2, "and let go");

    // The pan: hard right leaves nothing on the left.
    let mut rig = Rig::new();
    rig.load(build(vec![(
        AutoTargetSpec::Pan,
        steps(&[(0, 0.0), (10_000, 0.0), (10_000, 1.0)]),
    )]));
    assert!((rig.level_at(5_000) - 1.0).abs() < 1e-2, "centre, at 0 dB law");
    assert!(rig.level_at(15_000) < 1e-3, "nothing left on the left");
}

/// A send lane naming a bus the node does not send to is a build error, as a
/// parameter lane on a processor that is not there is.
#[test]
fn a_send_lane_with_no_send_is_a_build_error() {
    let err = ProgramBuilder::new(1)
        .node(NodeSpec::new(NodeId(10)).automate(
            AutoTargetSpec::Send { dest: NodeId(99) },
            steps(&[(0, 0.0)]),
        ))
        .build()
        .unwrap_err();
    assert_eq!(
        err,
        BuildError::DanglingRoute {
            node: NodeId(10),
            dest: NodeId(99)
        }
    );
}

/// A block ends where a parameter's lane has to move it and nowhere else.
#[test]
fn blocks_end_where_a_parameter_is_moving_and_nowhere_else() {
    let param = AutoTargetSpec::Param {
        proc: ProcId(101),
        param: 0,
    };
    let program = track(
        1,
        vec![
            (param, steps(&[(0, 1.0), (1000, 1.0), (1300, 0.5), (5000, 0.5), (5000, 0.2)])),
            // A fader's lane is read by the sample and cuts nothing.
            (AutoTargetSpec::Gain, steps(&[(0, 0.0), (9000, -6.0)])),
        ],
    );
    assert_eq!(program.control(), &[(1000, 1300), (5000, 5000)]);
    assert_eq!(program.ends_at(0, 512), 512, "nothing is moving yet");
    assert_eq!(program.ends_at(900, 512), 100, "up to where it starts");
    assert_eq!(program.ends_at(1000, 512), 24, "then on the grid");
    assert_eq!(program.ends_at(1024, 512), 64);
    assert_eq!(program.ends_at(1280, 512), 20, "to where it stops");
    assert_eq!(program.ends_at(1300, 512), 512);
    assert_eq!(program.ends_at(4990, 512), 10, "and on the sample of a step");
    assert_eq!(program.ends_at(5000, 512), 512);
    // Where a block that began off the grid reads it from.
    assert_eq!(program.read_at(500), 500);
    assert_eq!(program.read_at(1010), 1000);
    assert_eq!(program.read_at(1100), 1088);
    assert_eq!(program.read_at(1300), 1300);
}

/// Before the first breakpoint, the first value is in force (the lookup clamps
/// rather than returning nothing), so a lane that starts at bar 2 still governs
/// bar 1.
#[test]
fn a_playhead_before_the_first_breakpoint_uses_it_anyway() {
    let mut rig = Rig::new();
    rig.load(track(
        1,
        vec![(AutoTargetSpec::Gain, steps(&[(48_000, -6.0206)]))],
    ));
    assert!(
        (rig.level_at(0) - 0.5).abs() < 1e-2,
        "the first breakpoint governs everything before it"
    );
}

/// A lane with no points drives nothing, leaving the static value alone —
/// rather than, say, driving it to zero.
#[test]
fn an_empty_lane_leaves_the_static_value_alone() {
    let mut rig = Rig::new();
    let node = NodeSpec::new(NodeId(10))
        .chain([ProcId(100), ProcId(101)])
        .gain_db(-6.0206)
        .automate(AutoTargetSpec::Gain, Vec::new());
    let program = ProgramBuilder::new(1)
        .proc(ProcSpec::new(ProcId(100)))
        .proc(ProcSpec::new(ProcId(101)))
        .node(node)
        .master(flat_master())
        .build()
        .unwrap();
    rig.load(program);
    assert!(
        (rig.level_at(0) - 0.5).abs() < 1e-2,
        "the static -6 dB still applies"
    );
}

/// A parameter lane reaches the plugin, and does so **before** it processes —
/// otherwise every automated parameter would be one block late.
#[test]
fn a_param_lane_moves_the_plugins_knob_before_it_processes() {
    let mut rig = Rig::new();
    rig.load(track(
        1,
        vec![(
            AutoTargetSpec::Param {
                proc: ProcId(101),
                param: 0,
            },
            steps(&[(0, 1.0), (10_000, 0.25)]),
        )],
    ));

    assert!((rig.level_at(0) - 1.0).abs() < 1e-2);
    assert!(
        (rig.level_at(12_000) - 0.25).abs() < 1e-2,
        "the param lane reached the plugin"
    );
}

/// Automation composes with the VCA chain rather than replacing it: the lane
/// substitutes for the node's own fader, and the VCA's dB still adds on top.
/// This is why the plan keeps `gain_db` and `vca_db` apart instead of one
/// pre-multiplied number.
#[test]
fn a_gain_lane_still_composes_with_the_vca_chain() {
    let mut rig = Rig::new();
    let program = ProgramBuilder::new(1)
        .proc(ProcSpec::new(ProcId(100)))
        .proc(ProcSpec::new(ProcId(101)))
        .node(NodeSpec::new(NodeId(5)).unrouted().gain_db(-6.0206)) // the VCA
        .node(
            NodeSpec::new(NodeId(10))
                .chain([ProcId(100), ProcId(101)])
                .vca(NodeId(5))
                .gain_db(-40.0) // must be ignored: the lane replaces it
                .automate(AutoTargetSpec::Gain, steps(&[(0, -6.0206)])),
        )
        .master(flat_master())
        .build()
        .unwrap();
    rig.load(program);

    let level = rig.level_at(0);
    assert!(
        (level - 0.25).abs() < 1e-2,
        "lane -6 dB plus VCA -6 dB should be a quarter, got {level}"
    );
}

/// **A lane being written is not emitted.**
///
/// While a live write pass is recording a lane, the performer's own hand is
/// authoritative. The compiler simply doesn't emit the lane, and the static
/// value it *does* emit is the one the performer is setting — zero per-block
/// cost, and no engine state that can get out of step with the model.
#[test]
fn a_lane_the_compiler_omits_leaves_the_static_value_in_charge() {
    let mut rig = Rig::new();
    rig.load(track(1, vec![(AutoTargetSpec::Gain, steps(&[(0, -60.0)]))]));
    assert!(rig.level_at(0) < 1e-2, "the lane is driving the fader down");

    // The pass starts: recompile without the lane, with the static gain set to
    // wherever the performer is holding the fader.
    let program = ProgramBuilder::new(2)
        .proc(ProcSpec::new(ProcId(100)))
        .proc(ProcSpec::new(ProcId(101)))
        .node(
            NodeSpec::new(NodeId(10))
                .chain([ProcId(100), ProcId(101)])
                .gain_db(0.0),
        )
        .master(flat_master())
        .build()
        .unwrap();
    rig.load(program);
    assert!(
        (rig.level_at(0) - 1.0).abs() < 1e-2,
        "with the lane withdrawn, the performer's static value wins"
    );
}

/// Automation is stateless, so a lane can appear, change or vanish across a
/// swap with nothing to reconcile — the property that makes a live write pass
/// cheap.
#[test]
fn lanes_can_change_across_a_swap_with_nothing_to_reconcile() {
    let mut rig = Rig::new();
    rig.load(track(1, vec![(AutoTargetSpec::Gain, steps(&[(0, 0.0)]))]));
    assert!((rig.level_at(0) - 1.0).abs() < 1e-2);

    rig.load(track(
        2,
        vec![(AutoTargetSpec::Gain, steps(&[(0, -6.0206)]))],
    ));
    assert!(
        (rig.level_at(0) - 0.5).abs() < 1e-2,
        "the new lane took effect"
    );
    assert_eq!(rig.engine.stats().faults, 0);
    // Nothing was rebuilt, so the swap was pure carrying.
    let swap = rig.engine.stats().last_swap;
    assert_eq!((swap.procs_carried, swap.procs_added), (2, 0));
}

/// Breakpoints out of order would make the binary search return an arbitrary
/// value, so the builder rejects them rather than the engine misreading them.
#[test]
fn unsorted_breakpoints_are_a_build_error() {
    let err = ProgramBuilder::new(1)
        .node(
            NodeSpec::new(NodeId(10))
                .automate(AutoTargetSpec::Gain, steps(&[(100, 0.0), (10, -6.0)])),
        )
        .build()
        .unwrap_err();
    assert_eq!(err, BuildError::UnsortedAutomation(NodeId(10)));
}

/// A param lane naming a processor that isn't in the program is caught at
/// build time, like every other dangling reference.
#[test]
fn a_param_lane_on_an_unknown_processor_is_a_build_error() {
    let err = ProgramBuilder::new(1)
        .node(NodeSpec::new(NodeId(10)).automate(
            AutoTargetSpec::Param {
                proc: ProcId(999),
                param: 0,
            },
            steps(&[(0, 1.0)]),
        ))
        .build()
        .unwrap_err();
    assert_eq!(
        err,
        BuildError::DanglingProc {
            node: NodeId(10),
            proc: ProcId(999)
        }
    );
}

/// The lookup itself, directly: on the line between the corners either side.
#[test]
fn value_at_reads_along_the_line_between_corners() {
    let points = steps(&[(10, 1.0), (20, 2.0), (20, 3.0), (30, 4.0)]);
    assert_eq!(value_at(&points, 0), Some(1.0), "clamps to the first");
    assert_eq!(value_at(&points, 10), Some(1.0));
    assert_eq!(value_at(&points, 15), Some(1.5));
    assert_eq!(value_at(&points, 19), Some(1.9));
    assert_eq!(
        value_at(&points, 20),
        Some(3.0),
        "the later of two at the same position wins"
    );
    assert_eq!(value_at(&points, 25), Some(3.5));
    assert_eq!(value_at(&points, 999), Some(4.0), "holds past the last");
    assert_eq!(value_at(&[], 0), None, "an empty lane drives nothing");
    assert_eq!(value_at(&steps(&[(7, 2.0)]), 7), Some(2.0));
    assert_eq!(value_at(&steps(&[(u64::MAX, 2.0)]), u64::MAX), Some(2.0));
}
