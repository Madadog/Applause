//! **What a node prints is on the timeline where the song was when it was
//! made**, to the sample: another node's output, a bus's, the master's,
//! however late the plugins on the way made it, at any block size.
//!
//! The song is a ramp whose value says where it is, so every recorded sample
//! says where it belongs.

use applause_engine_shared as _;

/// The time this thread was given, which a busy machine does not stretch.
#[path = "../../dsp/tests/measure/clock.rs"]
mod clock;

use std::collections::VecDeque;
use std::time::Duration;

use applause_engine::*;
use applause_plugin::{NoteEvent, Plugin, PluginKind};

const SONG: NodeId = NodeId(1);
const BUS: NodeId = NodeId(2);
const DRY: NodeId = NodeId(3);
const PRINTER: NodeId = NodeId(4);
/// What the bus's plugin keeps back.
const LATE: u32 = 137;

fn ramp(at: u64) -> f32 {
    (at + 1) as f32 / 65_536.0
}

/// Keeps what it is given for `n` samples, and says so.
struct Delay {
    n: u32,
    l: VecDeque<f32>,
    r: VecDeque<f32>,
}

impl Delay {
    fn new(n: u32) -> Self {
        let line = VecDeque::from(vec![0.0; n as usize]);
        Self {
            n,
            l: line.clone(),
            r: line,
        }
    }
}

impl Plugin for Delay {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }
    fn name(&self) -> &str {
        "delay"
    }
    fn prepare(&mut self, _sr: f32, _b: usize) {}
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _n: &[NoteEvent]) {
        for (s, line) in [(l, &mut self.l), (r, &mut self.r)] {
            for s in s.iter_mut() {
                line.push_back(*s);
                *s = line.pop_front().unwrap_or(0.0);
            }
        }
    }
    fn latency(&self) -> u32 {
        self.n
    }
}

struct Rig {
    engine: Engine,
    handle: EngineHandle,
    _worker: DisposalWorker,
}

/// The song goes through a bus that is late; beside it a dry track, with
/// another ramp half as loud, waits for it. `from` is printed, between `punch`
/// if there is one.
fn rig(from: PrintFrom, dry: bool, punch: Option<(u64, u64)>) -> Rig {
    let cfg = Config::default();
    let (engine, mut handle, worker) = Engine::new(cfg);
    let song: Vec<f32> = (0..60_000).map(ramp).collect();
    let half: Vec<f32> = song.iter().map(|s| s * 0.5).collect();
    let mut print = CaptureSpec::recording([0], (1..9).map(TakeId).collect()).print(from);
    if let Some((at, until)) = punch {
        print = print.punch(at, until);
    }
    let mut b = ProgramBuilder::new(1);
    b.proc(ProcSpec::new(ProcId(10)).latency(LATE))
        .node(
            NodeSpec::new(SONG)
                .clips([ClipSpec::whole(Source::mono(song), 0)])
                .into_node(BUS),
        )
        .node(NodeSpec::new(BUS).chain([ProcId(10)]))
        .node(NodeSpec::new(PRINTER).capture(print))
        .master(MasterPlan {
            pan_law: PanLaw::ZeroDb,
            ..MasterPlan::default()
        });
    if dry {
        b.node(NodeSpec::new(DRY).clips([ClipSpec::whole(Source::mono(half), 0)]));
    }
    let program = b.build().unwrap();
    let cells = Cells::for_program(
        &program,
        &cfg,
        |_| false,
        |_| Some(Box::new(Delay::new(LATE)) as Box<dyn Plugin>),
    );
    handle
        .publish(ProgramUpdate { program, cells })
        .ok()
        .expect("room");
    let mut rig = Rig {
        engine,
        handle,
        _worker: worker,
    };
    // Every fader to rest before anything is kept.
    rig.run(4_000, 50);
    rig
}

impl Rig {
    fn run(&mut self, frames: usize, block: usize) {
        for _ in 0..frames.div_ceil(block) {
            let (mut l, mut r) = (vec![0.0; block], vec![0.0; block]);
            self.engine.render(&mut l, &mut r);
        }
    }

    fn takes(&mut self, n: usize) -> Vec<FinishedTake> {
        let mut out = Vec::new();
        for _ in 0..3_000 {
            out.extend(std::iter::from_fn(|| self.handle.pop_take()));
            if out.len() >= n {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(out.len(), n);
        out.sort_by_key(|t| t.id.0);
        out
    }
}

/// The engine fades in where it starts to play, so as not to click.
const FADE: usize = 512;

/// Both sides of the take are `scale` times the song from `start`, sample for
/// sample, once the fade at the start of playing is over.
fn in_place(take: &FinishedTake, start: u64, frames: u64, scale: f32, what: &str) {
    assert_eq!((take.start, take.frames), (start, frames), "{what}");
    assert_eq!(take.source.channels(), 2, "{what}: a print is a pair");
    let step = ramp(1) - ramp(0);
    for side in 0..2 {
        let got = take.source.channel(side);
        assert_eq!(got.len() as u64, frames, "{what}");
        for (i, (s, at)) in got.iter().zip(start..).enumerate() {
            let want = ramp(at) * scale;
            let right = match (at as usize) < FADE {
                true => *s >= 0.0 && *s < want + step * 0.1,
                false => (s - want).abs() < step * 0.1,
            };
            assert!(right, "{what}: {s} at {i}, for {want}");
        }
    }
}

#[test]
fn a_print_is_sample_for_sample_where_the_song_was_at_any_block_size() {
    let cases = [
        // Before anything late: the track itself.
        (PrintFrom::Node(SONG), false, 1.0, "the track"),
        // After the plugin that keeps it back.
        (PrintFrom::Node(BUS), false, 1.0, "the late bus"),
        // The dry track, made to wait for the bus.
        (PrintFrom::Node(DRY), true, 0.5, "the track that waits"),
        // All of it: the bus and the dry track, lined up.
        (PrintFrom::Master, true, 1.5, "the master"),
    ];
    for (from, dry, scale, what) in cases {
        for block in [1, 32, 64, 100, 137, 480, 512] {
            let mut rig = rig(from, dry, None);
            rig.handle.control(Control::Play(true));
            let frames = (3_000usize).div_ceil(block) * block;
            rig.run(frames, block);
            rig.handle.control(Control::Play(false));
            rig.run(LATE as usize + 2 * block, block);
            let what = format!("{what} in blocks of {block}");
            in_place(&rig.takes(1)[0], 0, frames as u64, scale, &what);
        }
    }
}

#[test]
fn a_punched_print_is_exactly_the_punch() {
    for block in [64, 100, 512] {
        let mut rig = rig(PrintFrom::Master, false, Some((1_234, 3_456)));
        rig.handle.control(Control::Play(true));
        rig.run(6_000, block);
        in_place(&rig.takes(1)[0], 1_234, 2_222, 1.0, "a punch of the master");
    }
}

#[test]
fn printing_something_that_is_not_there_records_nothing_and_reads_no_input() {
    let mut rig = rig(PrintFrom::Node(NodeId(99)), false, None);
    rig.handle.control(Control::Play(true));
    for _ in 0..40 {
        rig.engine.write_input(&[0.5; 100], 1);
        rig.engine.render(&mut [0.0; 100], &mut [0.0; 100]);
    }
    rig.handle.control(Control::Play(false));
    rig.run(1_000, 100);
    std::thread::sleep(Duration::from_millis(30));
    assert!(rig.handle.pop_take().is_none(), "the socket is not what it asked for");
}

#[test]
fn a_node_that_prints_shows_what_it_prints_on_its_input_meter() {
    let mut rig = rig(PrintFrom::Node(BUS), false, None);
    rig.handle.control(Control::Locate(30_000));
    rig.handle.control(Control::Play(true));
    rig.run(4_000, 100);
    let peak = rig.handle.shared().take_input_peak(PRINTER);
    assert!(peak > 0.3, "{peak}");
}

/// What printing costs the audio thread: a pass with a node printing the bus
/// beside the same pass with nothing recorded.
#[test]
#[ignore = "a benchmark: prints, proves nothing"]
fn what_a_print_costs() {
        let pass = |print: bool| {
        let cfg = Config::default();
        let (mut engine, mut handle, _worker) = Engine::new(cfg);
        let song: Vec<f32> = (0..48_000 * 20).map(|i| ((i % 480) as f32 / 480.0) - 0.5).collect();
        let mut b = ProgramBuilder::new(1);
        b.node(
            NodeSpec::new(SONG)
                .clips([ClipSpec::whole(Source::mono(song), 0)])
                .into_node(BUS),
        )
        .node(NodeSpec::new(BUS));
        let takes = (1..9).map(TakeId).collect();
        match print {
            true => b.node(
                NodeSpec::new(PRINTER)
                    .capture(CaptureSpec::recording([0], takes).print(PrintFrom::Node(BUS))),
            ),
            false => b.node(NodeSpec::new(PRINTER)),
        };
        let program = b.build().unwrap();
        let cells = Cells::for_program(&program, &cfg, |_| false, |_| None);
        handle.publish(ProgramUpdate { program, cells }).ok().expect("room");
        let (mut l, mut r) = (vec![0.0; 512], vec![0.0; 512]);
        for _ in 0..20 {
            engine.render(&mut l, &mut r);
        }
        handle.control(Control::Play(true));
        let mut best = f64::MAX;
        for _ in 0..8 {
            let began = clock::now();
            for _ in 0..200 {
                engine.render(&mut l, &mut r);
                while handle.pop_take().is_some() {}
            }
            best = best.min(began.elapsed().as_secs_f64() / 200.0);
        }
        best * 1e6
    };
    // Turn and turn about, so a busy machine is busy for both.
    let (mut with, mut without) = (f64::MAX, f64::MAX);
    for _ in 0..5 {
        without = without.min(pass(false));
        with = with.min(pass(true));
    }
    println!(
        "a block of 512: {without:.2} µs with nothing recorded, {with:.2} µs printing a bus \
         ({:.2} µs, {:.1} ns a sample)",
        with - without,
        (with - without) * 1000.0 / 512.0
    );
}
