//! **Probes hear what is there, and cost nothing where nobody listens.**
//!
//! The signal at each point, the timing between points, what happens when the
//! reader is slow, and the two laws the rest of the engine is held to: no
//! allocation in the callback, and offline identical to realtime.

/// The time this thread was given, which a busy machine does not stretch.
#[path = "../../dsp/tests/measure/clock.rs"]
mod clock;

use std::collections::HashSet;
use std::sync::Arc;

use applause_engine::*;
use applause_rt::alloc::{count_allocs, CountingAllocator};

#[global_allocator]
static ALLOC: CountingAllocator = CountingAllocator::system();

/// An instrument playing the numbers 1, 2, 3, … so a sample says when it was
/// made.
struct Count(f32);

impl Plugin for Count {
    fn kind(&self) -> PluginKind {
        PluginKind::Instrument
    }
    fn name(&self) -> &str {
        "count"
    }
    fn prepare(&mut self, _sr: f32, _b: usize) {}
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _n: &[NoteEvent]) {
        for (l, r) in l.iter_mut().zip(r) {
            self.0 += 1.0;
            *l = self.0;
            *r = -self.0;
        }
    }
}

/// An effect that multiplies by a number and really is as late as it says.
struct Late {
    gain: f32,
    held: std::collections::VecDeque<(f32, f32)>,
}

impl Late {
    fn new(gain: f32, by: usize) -> Self {
        Self {
            gain,
            held: std::iter::repeat_n((0.0, 0.0), by).collect(),
        }
    }
}

impl Plugin for Late {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }
    fn name(&self) -> &str {
        "late"
    }
    fn prepare(&mut self, _sr: f32, _b: usize) {}
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _n: &[NoteEvent]) {
        for (l, r) in l.iter_mut().zip(r) {
            self.held.push_back((*l, *r));
            let (a, b) = self.held.pop_front().unwrap();
            (*l, *r) = (a * self.gain, b * self.gain);
        }
    }
}

const PLAIN: NodeId = NodeId(1);
const FX: NodeId = NodeId(2);
const BUS: NodeId = NodeId(3);
const SOURCE: ProcId = ProcId(10);
const OTHER: ProcId = ProcId(11);
const HALVE: ProcId = ProcId(12);
const LIMIT: ProcId = ProcId(13);
const LATENCY: u32 = 96;

/// Two branches into a bus, one of them late: a source; and a source, a gain
/// of a half and a limiter 96 samples late. The bus sends to nothing and is
/// trimmed by 6 dB; the plain track also sends to the late one's bus.
fn graph(generation: u64, bypass: bool) -> Arc<Program> {
    let mut b = ProgramBuilder::new(generation);
    b.master(MasterPlan {
        pan_law: PanLaw::ZeroDb,
        gain_db: -6.0,
        ..MasterPlan::default()
    });
    b.proc(ProcSpec::new(SOURCE));
    b.proc(ProcSpec::new(OTHER));
    b.proc(ProcSpec::new(HALVE).bypassed(bypass));
    b.proc(ProcSpec::new(LIMIT).latency(LATENCY));
    b.node(NodeSpec::new(PLAIN).chain([SOURCE]).into_node(BUS));
    b.node(
        NodeSpec::new(FX)
            .chain([OTHER, HALVE, LIMIT])
            .gain_db(-20.0)
            .into_node(BUS),
    );
    b.node(NodeSpec::new(BUS));
    b.build().unwrap()
}

fn plugin(id: ProcId) -> Box<dyn Plugin> {
    match id {
        HALVE => Box::new(Late::new(0.5, 0)),
        LIMIT => Box::new(Late::new(1.0, LATENCY as usize)),
        _ => Box::new(Count(0.0)),
    }
}

struct Rig {
    cfg: Config,
    engine: Engine,
    handle: EngineHandle,
    live: HashSet<u64>,
    _worker: DisposalWorker,
}

impl Rig {
    fn new() -> Self {
        let cfg = Config::default();
        let (engine, handle, _worker) = Engine::new(cfg);
        Self {
            cfg,
            engine,
            handle,
            live: HashSet::new(),
            _worker,
        }
    }

    /// Publish a program, carrying everything that is already running.
    fn publish(&mut self, program: Arc<Program>) {
        let live = &self.live;
        let cells = Cells::for_program(
            &program,
            &self.cfg,
            |id| live.contains(&id.0),
            |id| (!live.contains(&id.0)).then(|| plugin(id)),
        );
        let nodes = program.nodes().iter().map(|n| n.id.0);
        self.live = nodes
            .chain(program.procs().iter().map(|p| p.id.0))
            .collect();
        assert!(self
            .handle
            .publish(ProgramUpdate { program, cells })
            .is_ok());
    }

    fn render(&mut self, blocks: usize, n: usize) {
        let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
        for _ in 0..blocks {
            self.engine.render(&mut l, &mut r);
        }
    }
}

/// Everything a reader has, one signal a point, each shifted onto the common
/// time axis: index 0 is clock 0.
fn aligned(reader: &mut ProbeReader) -> Vec<Vec<f32>> {
    let mut out: Vec<Vec<f32>> = vec![Vec::new(); reader.points().len()];
    let mut lag = vec![0usize; out.len()];
    while let Some(block) = reader.read() {
        for (k, h) in block.heard().enumerate() {
            lag[k] = h.lag.unwrap_or(0) as usize;
            out[k].extend_from_slice(h.l);
        }
    }
    for (x, lag) in out.iter_mut().zip(lag) {
        x.drain(..lag);
    }
    out
}

#[test]
fn each_point_hears_the_signal_at_that_point() {
    let mut rig = Rig::new();
    rig.publish(graph(1, false));
    let mut reader = rig
        .handle
        .probe(&[
            ProbePoint::Input(PLAIN),
            ProbePoint::After(PLAIN, SOURCE),
            ProbePoint::After(FX, HALVE),
            ProbePoint::Master,
            ProbePoint::MasterOut,
        ])
        .unwrap();
    rig.render(40, 256);
    // Past the ring's depth nothing more is kept, which is enough for this.
    let x = aligned(&mut reader);
    let k = 8000;
    assert_eq!(x[0][k], 0.0, "nothing is routed into an instrument track");
    assert_eq!(x[1][k], k as f32 + 1.0);
    assert_eq!(x[2][k], (k as f32 + 1.0) * 0.5);
    let sum = x[3][k];
    // The plain branch whole and the other a half, 20 dB down.
    let want = (k as f32 + 1.0) * (1.0 + 0.5 * 0.1);
    assert!((sum - want).abs() < want * 1e-3, "{sum} against {want}");
    assert!((x[4][k] / sum - 0.5012).abs() < 1e-3, "after the fader");
}

#[test]
fn both_sides_of_a_late_plugin_and_parallel_branches_line_up() {
    let mut rig = Rig::new();
    rig.publish(graph(1, false));
    let points = [
        ProbePoint::After(FX, HALVE),
        ProbePoint::After(FX, LIMIT),
        ProbePoint::Output(PLAIN),
        ProbePoint::Output(FX),
        ProbePoint::Arriving(BUS),
    ];
    let mut reader = rig.handle.probe(&points).unwrap();
    rig.render(40, 256);
    let block = reader.read().unwrap();
    let lags: Vec<_> = block.heard().map(|h| h.lag.unwrap()).collect();
    // The plain branch is held back by the compensation to meet the late one,
    // and the bus hears both as late as the later.
    assert_eq!(lags, [0, LATENCY, LATENCY, LATENCY, LATENCY]);

    let mut rig = Rig::new();
    rig.publish(graph(1, false));
    let mut reader = rig.handle.probe(&points).unwrap();
    rig.render(40, 256);
    let x = aligned(&mut reader);
    for k in [0, 1, 500, 5000] {
        assert_eq!(x[0][k], x[1][k], "across the limiter, at {k}");
    }
    for k in [5000, 8000] {
        let (plain, fx) = (x[2][k], x[3][k]);
        assert!((plain - (k as f32 + 1.0)).abs() < 1.0, "{plain} at {k}");
        assert!((x[4][k] - (plain + fx)).abs() < 1e-2, "the sum, at {k}");
    }
}

#[test]
fn a_send_is_heard_at_its_level_and_a_bypassed_plugin_passes_through() {
    let mut rig = Rig::new();
    let mut b = ProgramBuilder::new(1);
    b.proc(ProcSpec::new(SOURCE));
    b.proc(ProcSpec::new(HALVE).bypassed(true));
    b.node(
        NodeSpec::new(PLAIN)
            .chain([SOURCE, HALVE])
            .gain_db(-40.0)
            .send(BUS, -6.0, true),
    );
    b.node(NodeSpec::new(BUS));
    rig.publish(b.build().unwrap());
    let mut reader = rig
        .handle
        .probe(&[
            ProbePoint::After(PLAIN, SOURCE),
            ProbePoint::After(PLAIN, HALVE),
            ProbePoint::Send {
                from: PLAIN,
                to: BUS,
            },
            ProbePoint::Arriving(BUS),
        ])
        .unwrap();
    rig.render(4, 256);
    let x = aligned(&mut reader);
    assert_eq!(x[0], x[1], "bypassed is a wire");
    assert!((x[2][900] / x[0][900] - 0.5012).abs() < 1e-3);
    assert_eq!(x[2], x[3], "and it is all the bus is sent");
}

#[test]
fn a_probe_stays_on_its_plugin_while_the_graph_changes_under_it() {
    let mut rig = Rig::new();
    rig.publish(graph(1, false));
    let mut reader = rig.handle.probe(&[ProbePoint::After(FX, OTHER)]).unwrap();
    rig.render(2, 256);

    // A node that sorts before every other, so every index moves.
    let mut b = ProgramBuilder::new(2);
    b.proc(ProcSpec::new(OTHER));
    b.proc(ProcSpec::new(LIMIT).latency(LATENCY));
    b.node(NodeSpec::new(NodeId(0)));
    b.node(NodeSpec::new(FX).chain([LIMIT, OTHER]));
    rig.publish(b.build().unwrap());
    rig.render(2, 256);

    // And gone.
    let mut b = ProgramBuilder::new(3);
    b.node(NodeSpec::new(PLAIN));
    rig.publish(b.build().unwrap());
    rig.render(1, 256);

    let mut heard = Vec::new();
    while let Some(block) = reader.read() {
        let h = block.heard().next().unwrap();
        heard.push((block.clock, h.lag, h.l[255]));
    }
    assert_eq!(
        heard,
        [
            (0, Some(0), 256.0),
            (256, Some(0), 512.0),
            // The same instance, still counting, now behind the limiter —
            // which lets out the 96 samples it held long before the last one.
            (512, Some(LATENCY), 768.0),
            (768, Some(LATENCY), 1024.0),
            (1024, None, 0.0),
        ]
    );
}

#[test]
fn a_reader_that_stops_reading_loses_whole_blocks_and_is_told() {
    let mut rig = Rig::new();
    rig.publish(graph(1, false));
    let mut reader = rig
        .handle
        .probe(&[ProbePoint::After(PLAIN, SOURCE)])
        .unwrap();
    // Two seconds into a third of a second of ring.
    rig.render(375, 256);
    let mut clock = 0;
    while let Some(block) = reader.read() {
        assert_eq!(block.clock, clock, "no hole before the ring filled");
        clock += block.frames as u64;
    }
    assert!(clock > 10_000 && clock < 30_000, "kept {clock}");
    rig.render(2, 256);
    let block = reader.read().unwrap();
    assert_eq!(block.clock, 375 * 256, "the lost ones are in the count");
    let h = block.heard().next().unwrap();
    assert_eq!(h.l[0], block.clock as f32 + 1.0, "and the block is whole");
}

#[test]
fn changing_the_points_loses_nothing_between_the_two_readers() {
    let mut rig = Rig::new();
    rig.publish(graph(1, false));
    let points = [ProbePoint::After(PLAIN, SOURCE)];
    let mut first = rig.handle.probe(&points).unwrap();
    rig.render(3, 256);
    let mut second = rig.handle.probe(&points).unwrap();
    assert!(!second.ready());
    rig.render(3, 256);
    let mut clocks = Vec::new();
    while let Some(b) = first.read() {
        clocks.push(b.clock);
    }
    while let Some(b) = second.read() {
        clocks.push(b.clock);
    }
    assert_eq!(clocks, [0, 256, 512, 768, 1024, 1280]);
    assert!(rig.handle.stop_probing());
    rig.render(1, 256);
    assert!(!second.ready(), "nobody is listening");
}

/// Sixty-four points, changes of points, swaps of the whole graph, and a
/// reader that lets the ring fill: not one allocation among them.
#[test]
fn probing_does_not_allocate_on_the_audio_thread() {
    let mut rig = Rig::new();
    rig.publish(graph(1, false));
    rig.engine.set_playing(true);
    let every = all_points();
    let mut kept = vec![rig.handle.probe(&every).unwrap()];
    let (mut l, mut r) = (vec![0.0; 256], vec![0.0; 256]);
    rig.engine.render(&mut l, &mut r);
    for round in 0..4 {
        rig.publish(graph(2 + round, round % 2 == 0));
        kept.push(rig.handle.probe(&every[round as usize..]).unwrap());
        let (_, report) = count_allocs(|| {
            for _ in 0..64 {
                rig.engine.render(&mut l, &mut r);
            }
        });
        assert_eq!(report.count, 0, "{report}");
    }
    assert!(rig.handle.stop_probing());
    let (_, report) = count_allocs(|| rig.engine.render(&mut l, &mut r));
    assert_eq!(report.count, 0, "{report}");
}

/// Every point of the graph, over and over, up to the limit.
fn all_points() -> Vec<ProbePoint> {
    let every = [
        ProbePoint::Arriving(BUS),
        ProbePoint::Input(FX),
        ProbePoint::After(FX, OTHER),
        ProbePoint::After(FX, HALVE),
        ProbePoint::After(FX, LIMIT),
        ProbePoint::Output(FX),
        ProbePoint::After(PLAIN, SOURCE),
        ProbePoint::Output(PLAIN),
        ProbePoint::Output(BUS),
        ProbePoint::Master,
        ProbePoint::MasterOut,
    ];
    every.iter().copied().cycle().take(MAX_PROBES).collect()
}

#[test]
fn listening_changes_nothing_and_offline_hears_what_realtime_heard() {
    const BLOCKS: usize = 24;
    let points = all_points();
    let cfg = Config::default();
    let n = cfg.max_block;

    let live = |probing: bool| {
        let mut rig = Rig::new();
        rig.publish(graph(1, false));
        let mut reader = probing.then(|| rig.handle.probe(&points).unwrap());
        rig.engine.drain_updates();
        rig.engine.settle();
        rig.engine.set_playing(true);
        let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
        let mut mix = Vec::new();
        let mut heard = vec![(Vec::new(), Vec::new()); points.len()];
        for _ in 0..BLOCKS {
            rig.engine.render(&mut l, &mut r);
            mix.extend_from_slice(&l);
            if let Some(block) = reader.as_mut().and_then(ProbeReader::read) {
                for (h, (l, r)) in block.heard().zip(&mut heard) {
                    l.extend_from_slice(h.l);
                    r.extend_from_slice(h.r);
                }
            }
        }
        (mix, heard)
    };
    let (quiet, _) = live(false);
    let (mix, heard) = live(true);
    assert!(quiet.iter().any(|x| *x != 0.0));
    assert!(quiet == mix, "a probe changed the mix");

    let mut rig = Rig::new();
    rig.publish(graph(1, false));
    rig.engine.drain_updates();
    rig.engine.settle();
    let mut run = rig.engine.offline(0);
    run.probe(&points);
    let (mut l, mut r) = (Vec::new(), Vec::new());
    // In two pieces, as a long one would be.
    run.render((n * 16) as u64, &mut l, &mut r);
    run.render((n * (BLOCKS - 16)) as u64, &mut l, &mut r);
    assert!(l == mix, "offline is not realtime");
    for (p, (l, r)) in run.probed().iter().zip(&heard) {
        assert!(p.l == *l && p.r == *r, "{:?} differs", p.point);
        assert!(p.lag.is_some());
    }
}

#[test]
fn a_bounce_leaves_the_live_probes_as_they_were() {
    let mut rig = Rig::new();
    rig.publish(graph(1, false));
    let mut reader = rig.handle.probe(&[ProbePoint::Master]).unwrap();
    rig.render(1, 256);
    let (mut l, mut r) = (Vec::new(), Vec::new());
    rig.engine.render_offline(0, 4096, &mut l, &mut r);
    rig.render(1, 256);
    let clocks: Vec<u64> = std::iter::from_fn(|| reader.read().map(|b| b.clock)).collect();
    assert_eq!(clocks, [0, 256], "and nothing of the bounce in between");
}

/// What it costs. Not an assertion — a number, and only an optimised build's
/// means anything:
///
/// ```text
/// CARGO_PROFILE_TEST_OPT_LEVEL=3 cargo test -p applause-engine --test probes -- --ignored --nocapture
/// ```
#[test]
#[ignore = "a measurement"]
fn what_probing_costs() {
    for tracks in [8u64, 40] {
        let cost = |probes: usize| {
            let cfg = Config::default();
            let (mut engine, mut handle, _w) = Engine::new(cfg);
            let mut b = ProgramBuilder::new(1);
            for t in 0..tracks {
                let (a, f) = (ProcId(100 + t * 2), ProcId(101 + t * 2));
                b.proc(ProcSpec::new(a));
                b.proc(ProcSpec::new(f));
                b.node(NodeSpec::new(NodeId(1 + t)).chain([a, f]));
            }
            let program = b.build().unwrap();
            let cells = Cells::for_program(
                &program,
                &cfg,
                |_| false,
                |id| {
                    Some(match id.0 % 2 {
                        0 => Box::new(Count(0.0)) as Box<dyn Plugin>,
                        _ => Box::new(Late::new(0.5, 0)),
                    })
                },
            );
            assert!(handle.publish(ProgramUpdate { program, cells }).is_ok());
            let points: Vec<ProbePoint> = (0..tracks)
                .flat_map(|t| {
                    [
                        ProbePoint::Output(NodeId(1 + t)),
                        ProbePoint::After(NodeId(1 + t), ProcId(100 + t * 2)),
                        ProbePoint::Input(NodeId(1 + t)),
                        ProbePoint::After(NodeId(1 + t), ProcId(101 + t * 2)),
                    ]
                })
                .cycle()
                .take(probes)
                .collect();
            let mut reader = (probes > 0).then(|| handle.probe(&points).unwrap());
            let (mut l, mut r) = ([0.0f32; 128], [0.0f32; 128]);
            let mut best = f64::MAX;
            for _ in 0..200 {
                let began = clock::now();
                for _ in 0..20 {
                    engine.render(&mut l, &mut r);
                }
                best = best.min(began.elapsed().as_nanos() as f64 / 20.0);
                while reader.as_mut().is_some_and(|r| r.read().is_some()) {}
            }
            best
        };
        let base = cost(0);
        for probes in [0, 8, 64] {
            let ns = cost(probes);
            println!(
                "{tracks:>3} tracks, {probes:>2} probes: {ns:>7.0} ns a 128-frame block ({:+.0})",
                ns - base
            );
        }
    }
}
