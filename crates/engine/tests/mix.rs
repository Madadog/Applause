//! **Mixer semantics.**
//!
//! Solo reachability, the VCA chain walk and the PDC delay plan are answers
//! the compiler computes once, not work the callback does per block, so these
//! tests are as much about that split as about the sound.
//!
//! Signals are DC (a processor that writes a constant) so a level can be read
//! straight off a sample. Where a fader is involved the block count is enough
//! for the one-pole ramp to settle, and the assertions use tolerances that a
//! settled ramp comfortably meets.

use applause_engine_shared as _;

use std::collections::HashSet;
use std::sync::Arc;

use applause_engine::*;

/// Writes a constant into both channels — a DC source, so levels read directly.
struct Dc(f32);

impl Plugin for Dc {
    fn kind(&self) -> PluginKind {
        PluginKind::Instrument
    }
    fn name(&self) -> &str {
        "dc"
    }
    fn prepare(&mut self, _sr: f32, _b: usize) {}
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _n: &[NoteEvent]) {
        l.fill(self.0);
        r.fill(self.0);
    }
}

/// Reports latency but passes audio through untouched — enough to drive PDC
/// without also changing the signal, so a misalignment is unambiguous.
struct Latent(u32);

impl Plugin for Latent {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }
    fn name(&self) -> &str {
        "latent"
    }
    fn prepare(&mut self, _sr: f32, _b: usize) {}
    fn process(&mut self, _l: &mut [f32], _r: &mut [f32], _n: &[NoteEvent]) {}
    fn latency(&self) -> u32 {
        self.0
    }
}

/// Multiplies by whatever its sidechain detector last said — a stand-in for a
/// compressor, chosen so the *keyed* signal is readable rather than merely
/// plausible.
struct KeyedGain {
    key: f32,
}

impl Plugin for KeyedGain {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }
    fn name(&self) -> &str {
        "keyed"
    }
    fn prepare(&mut self, _sr: f32, _b: usize) {}
    fn set_sidechain(&mut self, detector: &[f32]) {
        self.key = detector.first().copied().unwrap_or(0.0);
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _n: &[NoteEvent]) {
        for j in 0..l.len() {
            l[j] *= self.key;
            r[j] *= self.key;
        }
    }
}

/// Hard-clips at ±0.5. Non-linear on purpose: a linear processor commutes with
/// a gain, so only something like this can tell *where* in the strip a gain was
/// applied — which is the entire question about trim.
struct Clipper;

impl Plugin for Clipper {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }
    fn name(&self) -> &str {
        "clipper"
    }
    fn prepare(&mut self, _sr: f32, _b: usize) {}
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _n: &[NoteEvent]) {
        for j in 0..l.len() {
            l[j] = l[j].clamp(-0.5, 0.5);
            r[j] = r[j].clamp(-0.5, 0.5);
        }
    }
}

/// Silences the right, so that there is something between the sides.
struct LeftOnly;

impl Plugin for LeftOnly {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }
    fn name(&self) -> &str {
        "left only"
    }
    fn prepare(&mut self, _sr: f32, _b: usize) {}
    fn process(&mut self, _l: &mut [f32], r: &mut [f32], _n: &[NoteEvent]) {
        r.fill(0.0);
    }
}

/// Stands in for the session's compiler.
struct Rig {
    cfg: Config,
    engine: Engine,
    handle: EngineHandle,
    _worker: DisposalWorker,
    live_nodes: HashSet<u64>,
    live_procs: HashSet<u64>,
    generation: u64,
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
            generation: 0,
        }
    }

    fn generation(&mut self) -> u64 {
        self.generation += 1;
        self.generation
    }

    /// Publish a program, instantiating anything new via `make`.
    fn load(&mut self, program: Arc<Program>, mut make: impl FnMut(ProcId) -> Box<dyn Plugin>) {
        let cells = Cells::for_program(
            &program,
            &self.cfg,
            |id| self.live_nodes.contains(&id.0),
            |id| (!self.live_procs.contains(&id.0)).then(|| make(id)),
        );
        self.live_nodes = program.nodes().iter().map(|n| n.id.0).collect();
        self.live_procs = program.procs().iter().map(|p| p.id.0).collect();
        self.handle
            .publish(ProgramUpdate { program, cells })
            .ok()
            .expect("ring has room");
    }

    /// Render `blocks` blocks and return the last one's left channel.
    fn settle(&mut self, blocks: usize) -> Vec<f32> {
        let mut l = vec![0.0; 64];
        let mut r = vec![0.0; 64];
        for _ in 0..blocks {
            self.engine.render(&mut l, &mut r);
        }
        l
    }

    /// The steady-state master level, after the fader ramps have converged.
    fn level(&mut self) -> f32 {
        self.settle(600)[63]
    }

    /// The settled master level on **both** channels — for anything that treats
    /// the sides differently.
    fn stereo_level(&mut self) -> (f32, f32) {
        let mut l = vec![0.0; 64];
        let mut r = vec![0.0; 64];
        for _ in 0..600 {
            self.engine.render(&mut l, &mut r);
        }
        (l[63], r[63])
    }

    /// A node's peak, by index into the running program (which is id order).
    fn peak(&mut self, node: usize) -> f32 {
        self.engine.take_peak(node)
    }
}

/// Master at unity with no centre dip, so a level is the sum of what reached it.
fn flat_master() -> MasterPlan {
    MasterPlan {
        pan_law: PanLaw::ZeroDb,
        ..MasterPlan::default()
    }
}

fn dc_source(id: u64, proc: u64) -> NodeSpec {
    NodeSpec::new(NodeId(id)).chain([ProcId(proc)])
}

// ---------------------------------------------------------------------------
// Aux sends
// ---------------------------------------------------------------------------

/// A post-fader send delivers a scaled copy to the bus **in addition to** the
/// main route. −6 dB is half the amplitude, so the bus should carry half.
#[test]
fn a_post_fader_send_feeds_the_bus_without_stealing_from_the_route() {
    let mut rig = Rig::new();
    let gen = rig.generation();
    let program = ProgramBuilder::new(gen)
        .proc(ProcSpec::new(ProcId(10)))
        // The bus is unrouted, so the master carries only the direct path.
        .node(NodeSpec::new(NodeId(2)).unrouted())
        .node(dc_source(1, 10).send(NodeId(2), -6.0206, false))
        .master(flat_master())
        .build()
        .unwrap();
    rig.load(program, |_| Box::new(Dc(1.0)));

    let master = rig.level();
    assert!(
        (master - 1.0).abs() < 1e-3,
        "the direct route is untouched: {master}"
    );

    rig.peak(1); // clear
    rig.settle(1);
    let bus = rig.peak(1);
    assert!(
        (bus - 0.5).abs() < 1e-2,
        "the bus should carry -6 dB of the source: {bus}"
    );
}

/// A **pre**-fader send ignores the fader — that is the whole point of it
/// (a cue mix that doesn't move when the engineer rides the channel).
#[test]
fn a_pre_fader_send_is_unaffected_by_the_fader() {
    let mut rig = Rig::new();
    let gen = rig.generation();
    let program = ProgramBuilder::new(gen)
        .proc(ProcSpec::new(ProcId(10)))
        .node(NodeSpec::new(NodeId(2)).unrouted())
        // Fader all the way down; the pre-fader send taps ahead of it.
        .node(dc_source(1, 10).gain_db(-60.0).send(NodeId(2), 0.0, true))
        .master(flat_master())
        .build()
        .unwrap();
    rig.load(program, |_| Box::new(Dc(1.0)));

    assert!(
        rig.level().abs() < 1e-2,
        "the fader is down, so the master is silent"
    );
    rig.peak(1);
    rig.settle(1);
    let bus = rig.peak(1);
    assert!(
        (bus - 1.0).abs() < 1e-3,
        "but the pre-fader send is at full level: {bus}"
    );
}

/// Muting must silence the sends too, **including pre-fader ones**, which the
/// fader by definition cannot do — a pre-fader send must not leak a non-soloed
/// track into a kept aux bus. That is the reason `NodePlan::audible` exists
/// separately from a zero gain.
#[test]
fn muting_a_track_silences_its_pre_fader_send_too() {
    let mut rig = Rig::new();
    let gen = rig.generation();
    let program = ProgramBuilder::new(gen)
        .proc(ProcSpec::new(ProcId(10)))
        .node(NodeSpec::new(NodeId(2)).unrouted())
        .node(dc_source(1, 10).muted(true).send(NodeId(2), 0.0, true))
        .master(flat_master())
        .build()
        .unwrap();
    rig.load(program, |_| Box::new(Dc(1.0)));

    rig.settle(600);
    rig.peak(1);
    rig.settle(1);
    assert_eq!(
        rig.peak(1),
        0.0,
        "a muted track must not leak into its cue bus"
    );
}

/// Send destinations are graph edges: a send into a bus that renders *before*
/// the source would arrive a block late. The builder's topological order counts
/// send edges for exactly this reason.
#[test]
fn a_send_orders_its_destination_after_its_source() {
    // Declared so that id order puts the bus first — without send edges in the
    // sort, the bus would render before the track feeding it.
    let program = ProgramBuilder::new(1)
        .proc(ProcSpec::new(ProcId(10)))
        .node(NodeSpec::new(NodeId(1)).unrouted()) // the bus
        .node(dc_source(2, 10).send(NodeId(1), 0.0, false))
        .build()
        .unwrap();

    let order: Vec<u64> = program
        .order()
        .iter()
        .map(|&k| program.nodes()[k as usize].id.0)
        .collect();
    assert_eq!(order, vec![2, 1], "the send's source must render first");
}

/// A send that would feed its own node is rejected by the builder rather than
/// silently skipped at render time.
#[test]
fn a_self_send_is_a_build_error() {
    let err = ProgramBuilder::new(1)
        .node(NodeSpec::new(NodeId(1)).send(NodeId(1), 0.0, false))
        .build()
        .unwrap_err();
    assert!(matches!(err, BuildError::Cycle { .. }));
}

/// Two tracks feeding one bus through sends is still a DAG, not a cycle.
#[test]
fn several_sends_into_one_bus_are_not_mistaken_for_a_cycle() {
    let program = ProgramBuilder::new(1)
        .node(NodeSpec::new(NodeId(9)).unrouted())
        .node(NodeSpec::new(NodeId(1)).send(NodeId(9), 0.0, false))
        .node(NodeSpec::new(NodeId(2)).send(NodeId(9), 0.0, false))
        .build()
        .unwrap();
    assert_eq!(program.order().len(), 3);
}

// ---------------------------------------------------------------------------
// Solo
// ---------------------------------------------------------------------------

/// Soloing one track silences the others — and the walk is done by the
/// compiler, so the block that applies it does no graph work at all.
#[test]
fn solo_silences_everything_it_does_not_reach() {
    let mut rig = Rig::new();
    let gen = rig.generation();
    let program = ProgramBuilder::new(gen)
        .proc(ProcSpec::new(ProcId(10)))
        .proc(ProcSpec::new(ProcId(11)))
        .node(dc_source(1, 10).soloed(true))
        .node(dc_source(2, 11))
        .master(flat_master())
        .build()
        .unwrap();
    rig.load(program, |_| Box::new(Dc(1.0)));

    let level = rig.level();
    assert!(
        (level - 1.0).abs() < 1e-2,
        "only the soloed track should reach master: {level}"
    );
}

/// Soloing a track must not mute the bus it routes through, or the solo would
/// silence itself. Downstream is reachable, so downstream stays audible.
#[test]
fn solo_keeps_the_bus_the_soloed_track_routes_through() {
    let mut rig = Rig::new();
    let gen = rig.generation();
    let program = ProgramBuilder::new(gen)
        .proc(ProcSpec::new(ProcId(10)))
        .node(NodeSpec::new(NodeId(9))) // the bus, to master
        .node(dc_source(1, 10).soloed(true).into_node(NodeId(9)))
        .master(flat_master())
        .build()
        .unwrap();
    rig.load(program, |_| Box::new(Dc(1.0)));

    let level = rig.level();
    assert!(
        (level - 1.0).abs() < 1e-2,
        "the soloed track's own bus must stay open: {level}"
    );
}

/// Reachability follows **send** edges too, so soloing a dry track doesn't kill
/// the reverb it is feeding.
#[test]
fn solo_follows_send_edges_so_an_aux_return_survives() {
    let mut rig = Rig::new();
    let gen = rig.generation();
    let program = ProgramBuilder::new(gen)
        .proc(ProcSpec::new(ProcId(10)))
        .node(NodeSpec::new(NodeId(9))) // aux return -> master
        .node(
            dc_source(1, 10)
                .soloed(true)
                .unrouted()
                .send(NodeId(9), 0.0, false),
        )
        .master(flat_master())
        .build()
        .unwrap();
    rig.load(program, |_| Box::new(Dc(1.0)));

    let level = rig.level();
    assert!(
        (level - 1.0).abs() < 1e-2,
        "the aux return is only reachable through a send; solo must keep it: {level}"
    );
}

/// Solo-isolate: audible even while something else is soloed. What an aux
/// return or a talkback is marked with.
#[test]
fn solo_isolate_stays_audible_while_another_track_is_soloed() {
    let mut rig = Rig::new();
    let gen = rig.generation();
    let program = ProgramBuilder::new(gen)
        .proc(ProcSpec::new(ProcId(10)))
        .proc(ProcSpec::new(ProcId(11)))
        .proc(ProcSpec::new(ProcId(12)))
        .node(dc_source(1, 10).soloed(true))
        .node(dc_source(2, 11).solo_isolated(true))
        .node(dc_source(3, 12)) // neither: silenced
        .master(flat_master())
        .build()
        .unwrap();
    rig.load(program, |_| Box::new(Dc(1.0)));

    let level = rig.level();
    assert!(
        (level - 2.0).abs() < 1e-2,
        "soloed + isolated should both sound: {level}"
    );
}

// ---------------------------------------------------------------------------
// VCA
// ---------------------------------------------------------------------------

/// A VCA master's fader adds to its slaves' in dB. −6 dB on the master halves
/// a slave sitting at unity.
#[test]
fn a_vca_master_scales_its_slaves() {
    let mut rig = Rig::new();
    let gen = rig.generation();
    let program = ProgramBuilder::new(gen)
        .proc(ProcSpec::new(ProcId(10)))
        // The VCA itself carries no audio — it is a control, not a bus.
        .node(NodeSpec::new(NodeId(9)).unrouted().gain_db(-6.0206))
        .node(dc_source(1, 10).vca(NodeId(9)))
        .master(flat_master())
        .build()
        .unwrap();
    rig.load(program, |_| Box::new(Dc(1.0)));

    let level = rig.level();
    assert!(
        (level - 0.5).abs() < 1e-2,
        "the VCA should take 6 dB off its slave: {level}"
    );
}

/// VCA chains compose additively in dB, and a muted master silences its whole
/// subtree — standard desk behaviour.
#[test]
fn vca_chains_compose_and_a_muted_master_silences_the_subtree() {
    let mut rig = Rig::new();
    let gen = rig.generation();
    let program = ProgramBuilder::new(gen)
        .proc(ProcSpec::new(ProcId(10)))
        .node(NodeSpec::new(NodeId(8)).unrouted().gain_db(-6.0206)) // grand-master
        .node(
            NodeSpec::new(NodeId(9))
                .unrouted()
                .gain_db(-6.0206)
                .vca(NodeId(8)),
        )
        .node(dc_source(1, 10).vca(NodeId(9)))
        .master(flat_master())
        .build()
        .unwrap();
    rig.load(program, |_| Box::new(Dc(1.0)));
    let level = rig.level();
    assert!(
        (level - 0.25).abs() < 1e-2,
        "-6 dB twice is a quarter: {level}"
    );

    // Now mute the grand-master.
    let gen = rig.generation();
    let program = ProgramBuilder::new(gen)
        .proc(ProcSpec::new(ProcId(10)))
        .node(
            NodeSpec::new(NodeId(8))
                .unrouted()
                .gain_db(-6.0206)
                .muted(true),
        )
        .node(
            NodeSpec::new(NodeId(9))
                .unrouted()
                .gain_db(-6.0206)
                .vca(NodeId(8)),
        )
        .node(dc_source(1, 10).vca(NodeId(9)))
        .master(flat_master())
        .build()
        .unwrap();
    rig.load(program, |_| unreachable!("nothing new"));
    assert!(
        rig.level().abs() < 1e-2,
        "a muted VCA master silences everything under it"
    );
}

/// A VCA cycle is caught by the builder rather than by a step-limited loop on
/// the audio thread.
#[test]
fn a_vca_cycle_is_a_build_error() {
    let err = ProgramBuilder::new(1)
        .node(NodeSpec::new(NodeId(1)).vca(NodeId(2)))
        .node(NodeSpec::new(NodeId(2)).vca(NodeId(1)))
        .build()
        .unwrap_err();
    assert!(matches!(err, BuildError::Cycle { .. }));
}

// ---------------------------------------------------------------------------
// Plugin-delay compensation
// ---------------------------------------------------------------------------

/// Two branches into the master, one carrying a latent plugin: the *other* one
/// gets delayed to match. The compiler computes the plan; the block just reads
/// a number out of it.
#[test]
fn pdc_delays_the_shorter_branch_to_match_the_latent_one() {
    let program = ProgramBuilder::new(1)
        .proc(ProcSpec::new(ProcId(10)).latency(128))
        .proc(ProcSpec::new(ProcId(11)))
        .node(NodeSpec::new(NodeId(1)).chain([ProcId(10)]))
        .node(NodeSpec::new(NodeId(2)).chain([ProcId(11)]))
        .build()
        .unwrap();

    let latent = &program.nodes()[0];
    let clean = &program.nodes()[1];
    assert_eq!(latent.delay, 0, "the latent branch is already the late one");
    assert_eq!(clean.delay, 128, "so the clean branch waits for it");
    assert_eq!(
        clean.delay_capacity, 128,
        "and its line is sized for the graph's worst case"
    );
}

/// Latency accumulates down a chain and through buses, and every node is sized
/// to the graph's worst case so an unrelated change doesn't force a rebuild.
#[test]
fn pdc_accumulates_along_a_chain_and_through_a_bus() {
    let program = ProgramBuilder::new(1)
        .proc(ProcSpec::new(ProcId(10)).latency(64))
        .proc(ProcSpec::new(ProcId(11)).latency(32))
        .proc(ProcSpec::new(ProcId(12)))
        .node(
            NodeSpec::new(NodeId(1))
                .chain([ProcId(10), ProcId(11)])
                .into_node(NodeId(9)),
        )
        .node(
            NodeSpec::new(NodeId(2))
                .chain([ProcId(12)])
                .into_node(NodeId(9)),
        )
        .node(NodeSpec::new(NodeId(9)))
        .build()
        .unwrap();

    let by_id = |id: u64| program.nodes().iter().find(|n| n.id.0 == id).unwrap();
    assert_eq!(by_id(1).delay, 0, "96 samples of latency: the late branch");
    assert_eq!(by_id(2).delay, 96, "the clean branch waits the full 96");
    assert_eq!(
        by_id(9).delay,
        0,
        "the bus itself has nothing to align against"
    );
    assert!(program.nodes().iter().all(|n| n.delay_capacity == 96));
}

/// A bypassed plugin contributes no latency, so bypassing it must re-plan the
/// compensation — which is just what the next program says.
#[test]
fn bypassing_a_latent_plugin_removes_its_compensation() {
    let build = |bypass: bool| {
        ProgramBuilder::new(1)
            .proc(ProcSpec::new(ProcId(10)).latency(128).bypassed(bypass))
            .proc(ProcSpec::new(ProcId(11)))
            .node(NodeSpec::new(NodeId(1)).chain([ProcId(10)]))
            .node(NodeSpec::new(NodeId(2)).chain([ProcId(11)]))
            .build()
            .unwrap()
    };
    assert_eq!(build(false).nodes()[1].delay, 128);
    assert_eq!(
        build(true).nodes()[1].delay,
        0,
        "a bypassed plugin has no latency to compensate"
    );
}

/// The delay actually happens to the audio: a step through a compensated
/// branch comes out late by exactly the planned number of samples.
#[test]
fn the_compensating_delay_shifts_the_signal_by_the_planned_amount() {
    let mut rig = Rig::new();
    let gen = rig.generation();
    // Node 2 is clean and will be delayed by 100 to match node 1's latency.
    // Node 1 is unrouted, so the master hears only the delayed branch.
    let program = ProgramBuilder::new(gen)
        .proc(ProcSpec::new(ProcId(10)).latency(100))
        .proc(ProcSpec::new(ProcId(11)))
        .node(NodeSpec::new(NodeId(1)).chain([ProcId(10)]))
        .node(NodeSpec::new(NodeId(2)).chain([ProcId(11)]))
        .master(flat_master())
        .build()
        .unwrap();
    assert_eq!(program.nodes()[1].delay, 100);

    rig.load(program, |id| {
        if id.0 == 10 {
            Box::new(Latent(100))
        } else {
            Box::new(Dc(1.0))
        }
    });

    // Node 1's chain is a pass-through effect on a bus with no instrument, so
    // everything the master hears arrives through node 2's 100-sample line:
    // output[t] == input[t - 100], and the source starts at t == 0.
    let block = |rig: &mut Rig| {
        let mut l = vec![0.0; 64];
        let mut r = vec![0.0; 64];
        rig.engine.render(&mut l, &mut r);
        l
    };
    let first = block(&mut rig); // t = 0..63, all still inside the line
    assert!(
        first.iter().all(|&s| s == 0.0),
        "nothing has come out of a 100-sample line yet"
    );

    let second = block(&mut rig); // t = 64..127, so t == 100 is index 36
    assert_eq!(second[35], 0.0, "silent one sample before the line empties");
    assert!(
        second[36] > 0.0,
        "and the signal appears exactly 100 samples late"
    );
}

// ---------------------------------------------------------------------------
// Sidechain
// ---------------------------------------------------------------------------

/// A processor keyed off another node reads that node's post-fader signal.
#[test]
fn a_sidechain_reads_the_source_nodes_post_fader_signal() {
    let mut rig = Rig::new();
    let gen = rig.generation();
    let program = ProgramBuilder::new(gen)
        .proc(ProcSpec::new(ProcId(10))) // key source
        .proc(ProcSpec::new(ProcId(20))) // the signal
        .proc(ProcSpec::new(ProcId(21)).sidechain(NodeId(1))) // keyed off node 1
        .node(dc_source(1, 10).unrouted()) // key track, silent at master
        .node(NodeSpec::new(NodeId(2)).chain([ProcId(20), ProcId(21)]))
        .master(flat_master())
        .build()
        .unwrap();
    rig.load(program, |id| match id.0 {
        10 => Box::new(Dc(0.5)), // the key level
        20 => Box::new(Dc(1.0)),
        _ => Box::new(KeyedGain { key: 0.0 }),
    });

    let level = rig.level();
    assert!(
        (level - 0.5).abs() < 1e-2,
        "the keyed gain should be riding the source's level (0.5): {level}"
    );
}

/// The tap survives the block-start bus clear, so a sidechain works even when
/// the source renders *after* the processor keyed off it — at most one block
/// stale, which is inaudible for a detector.
#[test]
fn a_sidechain_works_against_the_render_order() {
    let mut rig = Rig::new();
    let gen = rig.generation();
    // The key source (node 5) renders after the sink (node 2), since the sink
    // feeds it: not that there is anything to hear of that.
    let program = ProgramBuilder::new(gen)
        .proc(ProcSpec::new(ProcId(20)))
        .proc(ProcSpec::new(ProcId(21)).sidechain(NodeId(5)))
        .proc(ProcSpec::new(ProcId(50)))
        .node(NodeSpec::new(NodeId(2)).chain([ProcId(20), ProcId(21)]).send(NodeId(5), -200.0, false))
        .node(dc_source(5, 50).unrouted())
        .master(flat_master())
        .build()
        .unwrap();
    assert_eq!(
        program
            .order()
            .iter()
            .map(|&k| program.nodes()[k as usize].id.0)
            .collect::<Vec<_>>(),
        vec![2, 5],
        "the sink really does render first — that is the case under test"
    );
    rig.load(program, |id| match id.0 {
        20 => Box::new(Dc(1.0)),
        50 => Box::new(Dc(0.5)),
        _ => Box::new(KeyedGain { key: 0.0 }),
    });

    let level = rig.level();
    assert!(
        (level - 0.5).abs() < 1e-2,
        "a stale-by-one-block tap still keys correctly: {level}"
    );
}

/// A sidechain naming a node that isn't there is a build error, not a silent
/// zero detector at 3 a.m.
#[test]
fn a_dangling_sidechain_is_a_build_error() {
    let err = ProgramBuilder::new(1)
        .proc(ProcSpec::new(ProcId(10)).sidechain(NodeId(77)))
        .node(NodeSpec::new(NodeId(1)).chain([ProcId(10)]))
        .build()
        .unwrap_err();
    assert_eq!(
        err,
        BuildError::DanglingSidechain {
            proc: ProcId(10),
            source: NodeId(77)
        }
    );
}

// ---------------------------------------------------------------------------
// Continuity of the new state
// ---------------------------------------------------------------------------

/// The PDC line is state, so it carries: changing something unrelated must not
/// flush audio that is currently inside a compensating delay.
#[test]
fn a_swap_does_not_flush_the_compensating_delay_lines() {
    let mut rig = Rig::new();
    let build = |generation: u64, gain_db: f32| {
        ProgramBuilder::new(generation)
            .proc(ProcSpec::new(ProcId(10)).latency(100))
            .proc(ProcSpec::new(ProcId(11)))
            .node(NodeSpec::new(NodeId(1)).chain([ProcId(10)]))
            .node(
                NodeSpec::new(NodeId(2))
                    .chain([ProcId(11)])
                    .gain_db(gain_db),
            )
            .master(flat_master())
            .build()
            .unwrap()
    };
    let gen = rig.generation();
    rig.load(build(gen, 0.0), |id| {
        if id.0 == 10 {
            Box::new(Latent(100))
        } else {
            Box::new(Dc(1.0))
        }
    });
    rig.settle(600); // the line is full of signal

    let gen = rig.generation();
    rig.load(build(gen, 0.0), |_| unreachable!("nothing new"));
    let after = rig.settle(1);
    assert!(
        after.iter().all(|&s| s > 0.5),
        "the delay line was flushed by the swap — its first samples came back silent"
    );
}

// ---------------------------------------------------------------------------
// The input stage: trim and polarity
// ---------------------------------------------------------------------------

/// Trim is gain **staging**, so it has to land before the chain — the whole
/// point of it is how hard the processors are driven.
///
/// Read through a hard clipper, which is where the difference shows: +6 dB of
/// trim into a 0.4 signal presents 0.8 to a clipper that stops at 0.5, so the
/// output pins at 0.5. Applied *after* the chain instead, the same numbers give
/// 0.8 — a linear processor could not tell the two apart, which is why this test
/// uses one that isn't.
#[test]
fn trim_drives_the_chain_rather_than_riding_the_fader() {
    let build = |generation: u64, trim_db: f32| {
        ProgramBuilder::new(generation)
            .proc(ProcSpec::new(ProcId(10)))
            .proc(ProcSpec::new(ProcId(11)))
            // The source feeds the strip from outside, so the trim really is
            // acting on the node's input rather than on its own instrument.
            .node(dc_source(1, 10).into_node(NodeId(2)))
            .node(
                NodeSpec::new(NodeId(2))
                    .chain([ProcId(11)])
                    .trim(trim_db, false),
            )
            .master(flat_master())
            .build()
            .unwrap()
    };
    let make = |id: ProcId| -> Box<dyn Plugin> {
        if id.0 == 10 {
            Box::new(Dc(0.4))
        } else {
            Box::new(Clipper)
        }
    };

    let mut rig = Rig::new();
    let gen = rig.generation();
    rig.load(build(gen, 0.0), make);
    let clean = rig.level();
    assert!(
        (clean - 0.4).abs() < 1e-2,
        "under the clipping threshold, nothing happens: {clean}"
    );

    let mut rig = Rig::new();
    let gen = rig.generation();
    rig.load(build(gen, 6.0206), make);
    let driven = rig.level();
    assert!(
        (driven - 0.5).abs() < 1e-2,
        "trim should drive the clipper into limiting, giving 0.5; got {driven} \
         (0.8 would mean the trim landed after the chain)"
    );
}

/// Polarity inverts the input alongside the trim: same magnitude, flipped sign.
#[test]
fn polarity_inverts_the_input() {
    let mut rig = Rig::new();
    let gen = rig.generation();
    let program = ProgramBuilder::new(gen)
        .proc(ProcSpec::new(ProcId(10)))
        .node(dc_source(1, 10).into_node(NodeId(2)))
        .node(NodeSpec::new(NodeId(2)).trim(0.0, true))
        .master(flat_master())
        .build()
        .unwrap();
    rig.load(program, |_| Box::new(Dc(0.5)));

    let level = rig.level();
    assert!(
        (level + 0.5).abs() < 1e-2,
        "polarity should flip the sign: {level}"
    );
}

/// Two tracks summing into a bus, one of them polarity-inverted, cancel. This is
/// what the knob is *for* — the phase check on a two-mic source — and it is the
/// test that would catch polarity being applied somewhere the sum can't see.
#[test]
fn an_inverted_copy_cancels_against_the_original() {
    let mut rig = Rig::new();
    let gen = rig.generation();
    let program = ProgramBuilder::new(gen)
        .proc(ProcSpec::new(ProcId(10)))
        .proc(ProcSpec::new(ProcId(11)))
        .node(dc_source(1, 10))
        .node(dc_source(2, 11).trim(0.0, true))
        .master(flat_master())
        .build()
        .unwrap();
    rig.load(program, |_| Box::new(Dc(0.5)));

    // Node 2's instrument is inside its chain, so the polarity applies to the
    // node's input — which is silent. The instrument's own output is not
    // inverted, and the two therefore *add*.
    let level = rig.level();
    assert!(
        (level - 1.0).abs() < 1e-2,
        "an instrument sits downstream of the input stage: {level}"
    );

    // Routed in from outside, the same signal *is* the node's input, and now it
    // cancels.
    let gen = rig.generation();
    let program = ProgramBuilder::new(gen)
        .proc(ProcSpec::new(ProcId(10)))
        .proc(ProcSpec::new(ProcId(11)))
        .node(dc_source(1, 10))
        .node(dc_source(2, 11).into_node(NodeId(3)))
        .node(NodeSpec::new(NodeId(3)).trim(0.0, true))
        .master(flat_master())
        .build()
        .unwrap();
    let mut rig = Rig::new();
    rig.load(program, |_| Box::new(Dc(0.5)));
    let level = rig.level();
    assert!(
        level.abs() < 1e-2,
        "the inverted copy should cancel the original: {level}"
    );
}

// ---------------------------------------------------------------------------
// The master strip
// ---------------------------------------------------------------------------

/// Master pan is a **balance**: unity on both sides at centre, the far side
/// fading out as it moves. Not the desk's pan law — an equal-power master would
/// drop the finished mix 3 dB just for being centred.
#[test]
fn master_pan_balances_without_dipping_the_centre() {
    let build = |generation: u64, pan: f32, pan_law: PanLaw| {
        ProgramBuilder::new(generation)
            .proc(ProcSpec::new(ProcId(10)))
            .node(dc_source(1, 10))
            .master(MasterPlan {
                pan,
                pan_law,
                ..MasterPlan::default()
            })
            .build()
            .unwrap()
    };

    // Centred, under the *equal-power* desk law: the law applies to the channel,
    // never to the master, so the master itself contributes no attenuation. The
    // node's own pan is centred, so the −3 dB centre dip visible here is the
    // channel's, on both sides equally.
    let mut rig = Rig::new();
    let gen = rig.generation();
    rig.load(build(gen, 0.0, PanLaw::Minus3dB), |_| Box::new(Dc(1.0)));
    let (l, r) = rig.stereo_level();
    assert!(
        (l - r).abs() < 1e-3,
        "a centred master is symmetric: {l} vs {r}"
    );
    let centred = l;

    // Hard left: the right side goes, the left is untouched.
    let mut rig = Rig::new();
    let gen = rig.generation();
    rig.load(build(gen, -1.0, PanLaw::Minus3dB), |_| Box::new(Dc(1.0)));
    let (l, r) = rig.stereo_level();
    assert!(r.abs() < 1e-3, "hard left silences the right: {r}");
    assert!(
        (l - centred).abs() < 1e-3,
        "and leaves the left where it was: {l} vs {centred}"
    );

    // Half right: the left is halved, the right still untouched.
    let mut rig = Rig::new();
    let gen = rig.generation();
    rig.load(build(gen, 0.5, PanLaw::Minus3dB), |_| Box::new(Dc(1.0)));
    let (l, r) = rig.stereo_level();
    assert!(
        (l - centred * 0.5).abs() < 1e-2,
        "half right halves the left: {l}"
    );
    assert!(
        (r - centred).abs() < 1e-3,
        "the near side stays at unity: {r}"
    );
}

/// The width is what is left of the difference between the sides, and it comes
/// before the pan: mono and hard left is all of both on the left.
#[test]
fn a_nodes_width_is_the_difference_between_its_sides_and_comes_before_its_pan() {
    let build = |generation: u64, width: f32, pan: f32| {
        ProgramBuilder::new(generation)
            .proc(ProcSpec::new(ProcId(10)))
            .proc(ProcSpec::new(ProcId(11)))
            .node(dc_source(1, 10).chain([ProcId(10), ProcId(11)]).width(width).pan(pan))
            .master(MasterPlan {
                pan_law: PanLaw::ZeroDb,
                ..MasterPlan::default()
            })
            .build()
            .unwrap()
    };
    let make = |id: ProcId| -> Box<dyn Plugin> {
        match id {
            ProcId(10) => Box::new(Dc(0.6)),
            _ => Box::new(LeftOnly),
        }
    };
    // 0.6 on the left and nothing on the right: 0.3 of middle, 0.3 of side.
    for (width, pan, want) in [
        (1.0, 0.0, (0.6, 0.0)),
        (0.0, 0.0, (0.3, 0.3)),
        (2.0, 0.0, (0.9, -0.3)),
        (0.0, -1.0, (0.3, 0.0)),
    ] {
        let mut rig = Rig::new();
        let gen = rig.generation();
        rig.load(build(gen, width, pan), make);
        let (l, r) = rig.stereo_level();
        let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
        assert!(near(l, want.0) && near(r, want.1), "{width} {pan}: {l} {r}");
    }
}

/// The shelves are the end of the chain, so a pre-fader send has them too. The
/// source is as low as there is, so the low one is all of it and the high one
/// none.
#[test]
fn a_nodes_shelves_come_before_whatever_is_sent_from_it() {
    let bus = NodeId(2);
    let build = |generation: u64, shelves: (f32, f32), sent: bool| {
        let mut source = dc_source(1, 10).shelves(shelves.0, shelves.1);
        if sent {
            // Heard by the send alone.
            source = source.gain_db(-120.0).send(bus, 0.0, true);
        }
        ProgramBuilder::new(generation)
            .proc(ProcSpec::new(ProcId(10)))
            .node(source)
            .node(NodeSpec::new(bus))
            .master(flat_master())
            .build()
            .unwrap()
    };
    for (shelves, want) in [((6.0206, 0.0), 0.5), ((-6.0206, 0.0), 0.125), ((0.0, 12.0), 0.25)] {
        for sent in [false, true] {
            let mut rig = Rig::new();
            let gen = rig.generation();
            rig.load(build(gen, shelves, sent), |_| Box::new(Dc(0.25)));
            let level = rig.level();
            assert!((level - want).abs() < 1e-3, "{shelves:?} {sent}: {level}");
        }
    }
}

// ---------------------------------------------------------------------------
// What the whole mix goes through
// ---------------------------------------------------------------------------

/// Two sources, and what they go through on the way to the master if `through`.
fn into(gen: u64, through: Option<NodeSpec>) -> Arc<Program> {
    let mut b = ProgramBuilder::new(gen);
    for id in 1..3 {
        let source = dc_source(id, id);
        b.proc(ProcSpec::new(ProcId(id))).node(match &through {
            Some(node) => source.into_node(node.id),
            None => source,
        });
    }
    if let Some(node) = through {
        b.proc(ProcSpec::new(ProcId(9)).latency(LATE)).node(node);
    }
    // The project's own law, which takes 3 dB off a strip at the centre.
    b.build().unwrap()
}

const LATE: u32 = 30;

/// Put into the way of a mix that is playing, it changes nothing it was not
/// asked to: it neither fades in nor takes the pan law's dip a second time.
#[test]
fn a_mix_that_starts_going_through_something_does_not_dip() {
    let mut rig = Rig::new();
    let make = |id: ProcId| -> Box<dyn Plugin> {
        match id.0 {
            9 => Box::new(Latent(LATE)),
            _ => Box::new(Dc(0.3)),
        }
    };
    let gen = rig.generation();
    rig.load(into(gen, None), make);
    let before = rig.level();
    assert!(before > 0.4);

    let gen = rig.generation();
    let node = NodeSpec::new(NodeId(u64::MAX)).chain([ProcId(9)]).through();
    let program = into(gen, Some(node));
    assert_eq!(program.master_arrival(), LATE, "its lateness is the mix's");
    assert_eq!(program.nodes()[0].delay, 0, "and nothing waits for it");
    rig.load(program, make);
    for _ in 0..20 {
        let block = rig.settle(1);
        assert!(block.iter().all(|&s| s == before), "{block:?}");
    }

    let gen = rig.generation();
    rig.load(into(gen, None), make);
    assert!(rig.settle(1).iter().all(|&s| s == before), "nor on the way out");
}

/// It is no strip that could be soloed, and it is where every soloed strip goes.
#[test]
fn soloing_a_strip_does_not_silence_what_the_mix_goes_through() {
    let mut rig = Rig::new();
    let through = NodeId(u64::MAX);
    let build = |gen, mode| {
        let mut b = ProgramBuilder::new(gen);
        for id in 1..3 {
            b.proc(ProcSpec::new(ProcId(id)))
                .node(dc_source(id, id).into_node(through).soloed(id == 2));
        }
        b.proc(ProcSpec::new(ProcId(9)));
        b.node(NodeSpec::new(through).chain([ProcId(9)]).through());
        b.master(MasterPlan {
            solo_mode: mode,
            ..flat_master()
        });
        b.build().unwrap()
    };
    let make = |id: ProcId| -> Box<dyn Plugin> {
        match id.0 {
            9 => Box::new(Clipper),
            id => Box::new(Dc(id as f32 * 0.4)),
        }
    };
    let gen = rig.generation();
    rig.load(build(gen, SoloMode::Sip), make);
    assert!((rig.level() - 0.5).abs() < 1e-4, "heard, and clipped by it");
    // Listened to, a strip is heard as it is and not as the mix treats it.
    let gen = rig.generation();
    rig.load(build(gen, SoloMode::Afl), make);
    assert!((rig.level() - 0.8).abs() < 1e-4);
}
