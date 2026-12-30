//! **What the looper costs the audio thread**: nothing while there is none, a
//! little for each loop going round, and never an allocation or a free.
//!
//! The limits are loose, because a test machine is busy; the numbers are
//! printed: `CARGO_PROFILE_TEST_OPT_LEVEL=3 cargo test -p applause-engine
//! --test looper_cost -- --nocapture`.

/// The time this thread was given, which a busy machine does not stretch.
#[path = "../../dsp/tests/measure/clock.rs"]
mod clock;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::Arc;
use std::time::Duration;

use applause_engine::looper::*;
use applause_engine::*;

/// Counts what is taken *and* what is given back on a thread that asks.
struct Both;

thread_local! {
    static COUNT: Cell<Option<usize>> = const { Cell::new(None) };
}

fn note() {
    let _ = COUNT.try_with(|c| c.set(c.get().map(|n| n + 1)));
}

unsafe impl GlobalAlloc for Both {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note();
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        note();
        System.dealloc(at, layout)
    }
}

#[global_allocator]
static ALLOC: Both = Both;

fn touching_the_heap(f: impl FnOnce()) -> usize {
    COUNT.with(|c| c.set(Some(0)));
    f();
    COUNT.with(Cell::take).unwrap_or(0)
}

const BLOCK: usize = 256;

struct Quiet;
impl Plugin for Quiet {
    fn kind(&self) -> PluginKind {
        PluginKind::Instrument
    }
    fn name(&self) -> &str {
        "quiet"
    }
    fn prepare(&mut self, _sr: f32, _b: usize) {}
    fn process(&mut self, _l: &mut [f32], _r: &mut [f32], _notes: &[NoteEvent]) {}
}

fn layer(take: u64, body: LoopBody) -> LoopLayer {
    LoopLayer {
        take,
        len: 4.0,
        gain: 0.5,
        body,
    }
}

fn audio(take: u64) -> LoopLayer {
    let samples = (0..96_000).map(|i| (i as f32 * 0.01).sin()).collect();
    let body = LoopBody::Audio {
        made: Box::new([LoopAudio::whole(Source::mono(samples))]),
        reversed: false,
    };
    layer(take, body)
}

fn notes(take: u64) -> LoopLayer {
    let notes: Vec<LoopNote> = (0..32)
        .map(|i| LoopNote {
            at: f64::from(i) / 8.0,
            len: 0.1,
            pitch: 40 + i as u8,
            velocity: 0.8,
            curve: Vec::new(),
            mark: String::new(),
            phrase: None,
            channel: 0,
        })
        .collect();
    layer(take, LoopBody::notes(4.0, 4.0, &notes))
}

struct Rig {
    cfg: Config,
    engine: Engine,
    handle: EngineHandle,
    loops: LoopHandle,
    _worker: DisposalWorker,
    generation: u64,
}

impl Rig {
    fn new() -> Self {
        let cfg = Config::default();
        let (engine, mut handle, worker) = Engine::new(cfg);
        let loops = handle.take_looper().unwrap();
        Self {
            cfg,
            engine,
            handle,
            loops,
            _worker: worker,
            generation: 0,
        }
    }

    fn publish(&mut self, tracks: u64, bpm: f64, loops: impl Fn(u64) -> Vec<Arc<LoopPlan>>) {
        self.generation += 1;
        let first = self.generation == 1;
        let mut b = ProgramBuilder::new(self.generation);
        b.song(SongMap::new(
            48_000,
            1920,
            vec![SongStretch {
                start: 0,
                beat: 0.0,
                tempo: bpm,
                meter: (4, 4),
                bar: 0,
                bar_start: 0.0,
            }],
        ));
        for t in 1..=tracks {
            let node = NodeSpec::new(NodeId(t)).chain([ProcId(t)]);
            b.node(node.loops(loops(t))).proc(ProcSpec::new(ProcId(t)));
        }
        let program = b.build().unwrap();
        let quiet = |_| first.then(|| Box::new(Quiet) as Box<dyn Plugin>);
        let cells = Cells::for_program(&program, &self.cfg, |_| !first, quiet);
        self.handle
            .publish(ProgramUpdate { program, cells })
            .ok()
            .unwrap();
    }

    /// The quickest of several goes, per block.
    fn per_block(&mut self) -> Duration {
        let (mut l, mut r) = ([0.0f32; BLOCK], [0.0f32; BLOCK]);
        (0..10)
            .map(|_| {
                let from = clock::now();
                for _ in 0..50 {
                    self.engine.render(&mut l, &mut r);
                }
                let took = from.elapsed() / 50;
                self.loops.events();
                took
            })
            .min()
            .unwrap()
    }
}

#[test]
fn no_loops_cost_nothing_and_each_costs_a_little() {
    const TRACKS: u64 = 32;
    let mut rig = Rig::new();
    let one = |t: u64| vec![LoopPlan::new(t, 4.0, 1.0, vec![audio(t)])];
    rig.publish(TRACKS, 120.0, |_| Vec::new());
    let none = rig.per_block();
    rig.publish(TRACKS, 120.0, one);
    let there = rig.per_block();
    let mut going = 0;
    let mut took = Vec::new();
    for loops in [8, 32] {
        for t in going + 1..=loops {
            assert!(rig.loops.launch(NodeId(t), t, When::Now));
        }
        going = loops;
        rig.per_block();
        assert_eq!(rig.loops.board().decks().count(), loops as usize);
        took.push(rig.per_block());
    }
    assert!(rig.loops.stop(None, When::Now, 0.0));
    rig.per_block();
    assert_eq!(rig.loops.board().decks().count(), 0);
    let after = rig.per_block();
    println!(
        "{BLOCK} samples of {TRACKS} tracks: no loops {none:?}, none going {there:?}, \
         8 {:?}, 32 {:?}, stopped {after:?}",
        took[0], took[1]
    );
    // A block is 5.3 ms.
    assert!(took[1] < Duration::from_millis(3), "{took:?}");
    assert!(after < none * 3 + Duration::from_micros(50), "{after:?}");
}

#[test]
fn nothing_a_loop_does_touches_the_heap() {
    let mut rig = Rig::new();
    let plans = |first: u64| {
        move |t: u64| match t {
            1 => vec![LoopPlan::new(first, 4.0, 1.0, vec![audio(0), audio(1)])],
            2 => vec![LoopPlan::new(20, 4.0, 1.0, vec![notes(0)])],
            _ => Vec::new(),
        }
    };
    rig.publish(4, 120.0, plans(10));
    let (mut l, mut r) = ([0.0f32; BLOCK], [0.0f32; BLOCK]);
    let heard = [0.1f32; BLOCK * 2];
    let mut run = |rig: &mut Rig, what: &str, frames: usize| {
        for _ in 0..frames.div_ceil(BLOCK) {
            let n = touching_the_heap(|| {
                rig.engine.write_input(&heard, 2);
                rig.engine.render(&mut l, &mut r);
            });
            assert_eq!(n, 0, "{what} took or gave back memory on the audio thread");
        }
        rig.loops.events().len()
    };
    let (a, n) = (NodeId(1), NodeId(2));
    let tape = || Reel::Audio(Tape::new(2, 200_000));
    let ask = |node, id, take, reel| RecordLoop::new(node, id, Take { take, reel });
    run(&mut rig, "nothing", 4096);
    assert!(rig.loops.launch(a, 10, When::Now));
    assert!(rig.loops.launch(n, 20, When::Beat));
    run(&mut rig, "launching", 100_000);
    assert!(rig.loops.dub(ask(a, 10, 5, tape())));
    assert!(rig.loops.dub(ask(n, 20, 6, Reel::Notes(NoteTape::new()))));
    run(&mut rig, "recording on top", 150_000);
    assert!(rig.loops.end_dub(a) && rig.loops.end_dub(n));
    run(&mut rig, "ending it", 50_000);
    // A new version of the loops, with the recording in it.
    rig.publish(4, 120.0, |t| match t {
        1 => vec![LoopPlan::new(10, 4.0, 1.0, vec![audio(0), audio(5)])],
        2 => vec![LoopPlan::new(20, 4.0, 1.0, vec![notes(0), notes(6)])],
        _ => Vec::new(),
    });
    run(&mut rig, "a new version", 50_000);
    let mut rec = ask(NodeId(3), 30, 7, tape());
    (rec.bars, rec.after) = (Some(1.0), After::Dub);
    rec.spare = Some(Take {
        take: 8,
        reel: tape(),
    });
    assert!(rig.loops.record(rec));
    run(&mut rig, "a first time round", 300_000);
    assert!(rig.loops.mute(a, true) && rig.loops.discard(NodeId(3)));
    run(&mut rig, "muting and taking back", 20_000);
    rig.handle.control(Control::Play(true));
    run(&mut rig, "the song coming in", 150_000);
    rig.handle.control(Control::Locate(12_345));
    rig.handle.control(Control::Panic);
    run(&mut rig, "a locate", 50_000);
    // The tracks go from under them, while one is being recorded.
    assert!(rig.loops.record(ask(NodeId(3), 31, 9, tape())));
    run(&mut rig, "starting another", 10_000);
    rig.publish(1, 93.0, |_| Vec::new());
    run(&mut rig, "losing the tracks", 50_000);
    rig.handle.control(Control::Play(false));
    run(&mut rig, "stopping", 50_000);
    assert_eq!(rig.loops.board().decks().count(), 0);
}

/// Nobody looks at what comes back, for far longer than there is room for it.
#[test]
fn a_session_that_is_not_looking_is_waited_for() {
    let mut rig = Rig::new();
    let one = |t: u64| vec![LoopPlan::new(t, 1.0, 1.0, vec![notes(t)])];
    rig.publish(1, 120.0, one);
    let (mut l, mut r) = ([0.0f32; BLOCK], [0.0f32; BLOCK]);
    for _ in 0..1500 {
        assert!(rig.loops.launch(NodeId(1), 1, When::Now));
        let n = touching_the_heap(|| rig.engine.render(&mut l, &mut r));
        assert_eq!(n, 0);
    }
    // What comes back is in order, and the last of it is the last there was.
    let first = rig.loops.events();
    rig.engine.render(&mut l, &mut r);
    let rest = rig.loops.events();
    assert!(
        !first.is_empty() && !rest.is_empty(),
        "the rest comes after"
    );
    let ats: Vec<i64> = first.iter().chain(&rest).map(|e| e.at).collect();
    assert!(ats.is_sorted(), "{ats:?}");
}

/// Loops of notes, as dense as a drum part on every track and three layers
/// deep, whose notes are handed over sorted on the audio thread.
#[test]
fn loops_of_notes_cost_a_little_too() {
    const TRACKS: u64 = 32;
    let mut rig = Rig::new();
    let dense = |t: u64| {
        vec![LoopPlan::new(
            t,
            4.0,
            1.0,
            vec![notes(0), notes(0), notes(0)],
        )]
    };
    rig.publish(TRACKS, 120.0, dense);
    let none = rig.per_block();
    for t in 1..=TRACKS {
        assert!(rig.loops.launch(NodeId(t), t, When::Now));
    }
    rig.per_block();
    let going = rig.per_block();
    println!("{BLOCK} samples of {TRACKS} tracks of notes: none going {none:?}, all {going:?}");
    // A block is 5.3 ms.
    assert!(going < Duration::from_millis(3), "{going:?}");
}
