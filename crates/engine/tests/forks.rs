//! **A chain that forks**: every part has what is on it and nothing else, they
//! come together in time, and none of it allocates or is heard to jump when the
//! graph is swapped.

use std::sync::Arc;

use applause_engine::*;
use applause_plugin::Parts;
use applause_rt::alloc::{count_allocs, CountingAllocator};

#[global_allocator]
static ALLOC: CountingAllocator = CountingAllocator::system();

const N: usize = 64;

/// Takes the sound into one part times 1, one times 2 and two times 4.
struct Weights;

impl Plugin for Weights {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }
    fn name(&self) -> &str {
        "weights"
    }
    fn prepare(&mut self, _sr: f32, _b: usize) {}
    fn process(&mut self, _l: &mut [f32], _r: &mut [f32], _n: &[NoteEvent]) {
        panic!("it has something on its parts");
    }
    fn take_apart(&mut self, l: &[f32], r: &[f32], parts: &mut Parts<'_>) {
        for (part, by) in parts.iter_mut().zip([1.0, 2.0, 4.0, 4.0]) {
            for (to, from) in part.iter_mut().zip([l, r]) {
                to.iter_mut().zip(from).for_each(|(to, x)| *to = x * by);
            }
        }
    }
}

/// So much later, times so much.
struct Late(DelayLine, usize, f32);

impl Plugin for Late {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }
    fn name(&self) -> &str {
        "late"
    }
    fn prepare(&mut self, _sr: f32, _b: usize) {
        self.0.clear();
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _n: &[NoteEvent]) {
        self.0.process(self.1, l, r);
        l.iter_mut().chain(r).for_each(|x| *x *= self.2);
    }
    fn latency(&self) -> u32 {
        self.1 as u32
    }
}

const OUTER: ProcId = ProcId(9);
const INNER: ProcId = ProcId(4);

/// What is on what: id, the part it is on, how late it is and what it does to
/// the level.
type On = (u64, Option<(ProcId, u8)>, u32, f32);

/// A fork with a fork on its second part.
const FORKED: [On; 6] = [
    (1, None, 5, 1.0),
    (2, Some((OUTER, 0)), 30, 10.0),
    (3, Some((OUTER, 1)), 7, 1.0),
    (5, Some((INNER, 3)), 100, 100.0),
    (6, Some((INNER, 3)), 1, 1.0),
    (7, None, 3, 1.0),
];

fn program(on: &[On], out: &[ProcId], others: u64) -> Arc<Program> {
    let mut b = ProgramBuilder::new(1);
    let mut chain = vec![ProcId(1), OUTER];
    let mut parts = vec![PartOf { proc: INNER, split: OUTER, part: 1 }];
    for id in [OUTER, INNER] {
        b.proc(ProcSpec::new(id).bypassed(out.contains(&id)));
    }
    for &(id, within, late, _) in on {
        let proc = ProcId(id);
        b.proc(ProcSpec::new(proc).latency(late).bypassed(out.contains(&proc)));
        if id != 1 {
            chain.push(proc);
        }
        if id == 3 {
            chain.push(INNER);
        }
        parts.extend(within.map(|(split, part)| PartOf { proc, split, part }));
    }
    let mut ramp: Vec<f32> = vec![0.0; 9_000];
    ramp[100] = 1.0;
    ramp[5_000..].iter_mut().enumerate().for_each(|(k, x)| *x = (k as f32 * 0.01).sin());
    let clip = || ClipSpec::new(Source::mono(ramp.clone()), 0, 9_000);
    b.node(NodeSpec::new(NodeId(1)).clip(clip()).chain(chain).parts(parts));
    for id in 0..others {
        b.node(NodeSpec::new(NodeId(10 + id)));
    }
    b.build().unwrap()
}

fn made(id: ProcId, on: &[On]) -> Option<Box<dyn Plugin>> {
    let late = |o: &On| Late(DelayLine::new(o.2 as usize), o.2 as usize, o.3);
    match on.iter().find(|o| o.0 == id.0) {
        Some(o) => Some(Box::new(late(o))),
        None => Some(Box::new(Weights)),
    }
}

struct Rig {
    engine: Engine,
    handle: EngineHandle,
    _worker: DisposalWorker,
    out: Vec<f32>,
}

impl Rig {
    fn new(p: &Arc<Program>, on: &[On]) -> Self {
        let cfg = Config { max_block: 256, ..Config::default() };
        let (engine, handle, _worker) = Engine::new(cfg);
        let mut rig = Self { engine, handle, _worker, out: Vec::new() };
        let cells = Cells::for_program(p, &cfg, |_| false, |id| made(id, on));
        assert!(rig.publish(p, cells));
        rig.engine.set_playing(true);
        rig
    }

    fn publish(&mut self, p: &Arc<Program>, cells: Cells) -> bool {
        self.handle.publish(ProgramUpdate { program: Arc::clone(p), cells }).is_ok()
    }

    /// What `blocks` more allocated.
    fn run(&mut self, blocks: usize) -> usize {
        let mut count = 0;
        for _ in 0..blocks {
            let (mut l, mut r) = ([0.0; N], [0.0; N]);
            let (_, report) = count_allocs(|| self.engine.render(&mut l, &mut r));
            count += report.count;
            self.out.extend(l);
        }
        assert_eq!(self.engine.stats().faults, 0);
        count
    }
}

/// Where the impulse came out, and how loud against `one`.
fn found(out: &[f32]) -> Vec<(usize, f32)> {
    let there = out[..4_000].iter().enumerate().filter(|(_, x)| x.abs() > 1e-6);
    there.map(|(k, x)| (k, *x)).collect()
}

#[test]
fn the_parts_have_what_is_on_them_and_come_together_in_time() {
    let p = program(&FORKED, &[], 0);
    // The latest way through is the outer's second part, the inner's fourth.
    let whole = 5 + 7 + 101 + 3;
    assert_eq!(p.nodes()[0].spent, whole);
    let late = |point| p.lateness(point);
    let after = |id| late(ProbePoint::After(NodeId(1), ProcId(id)));
    assert_eq!([after(1), after(2), after(3)], [Some(5), Some(35), Some(12)]);
    assert_eq!([after(5), after(6), after(4)], [Some(112), Some(113), Some(113)]);
    assert_eq!([after(9), after(7)], [Some(113), Some(whole)]);
    assert_eq!(late(ProbePoint::Part(NodeId(1), INNER, 3)), Some(12));
    assert_eq!(late(ProbePoint::Output(NodeId(1))), Some(whole));
    assert_eq!(p.lateness_before_fader(NodeId(1)), Some(whole));

    let mut rig = Rig::new(&p, &FORKED);
    assert_eq!(rig.run(65), 0, "nothing is allocated");
    let heard = found(&rig.out);
    // 1×10 of the first, 2×(1 + 2 + 4 + 4×100) of the second, and 4 + 4.
    let want = 10.0 + 2.0 * 407.0 + 8.0;
    assert_eq!(heard.len(), 1, "one impulse, not several: {heard:?}");
    let centre = std::f32::consts::FRAC_1_SQRT_2;
    assert_eq!(heard[0].0, 100 + whole as usize);
    // The fader opens in the first few hundredths of a second.
    let opened = 1.0 - 0.99f32.powi(100 + whole as i32 + 1);
    let level = heard[0].1 / centre / opened;
    assert!((level / want - 1.0).abs() < 1e-3, "{level}, {want}");
}

#[test]
fn one_that_is_out_takes_what_is_on_it_out_as_well() {
    let p = program(&FORKED, &[OUTER], 0);
    assert_eq!(p.nodes()[0].spent, 8);
    let mut rig = Rig::new(&p, &FORKED);
    rig.run(65);
    assert_eq!(found(&rig.out).iter().map(|f| f.0).collect::<Vec<_>>(), [108]);
    // Only the inner: its part goes by as it came.
    let p = program(&FORKED, &[INNER], 0);
    assert_eq!(p.nodes()[0].spent, 5 + 30 + 3);
}

/// Another track comes in the middle of it: what is on its way in the lines the
/// parts wait in stays there.
#[test]
fn a_swap_is_not_heard_and_does_not_allocate() {
    let (one, two) = (program(&FORKED, &[], 0), program(&FORKED, &[], 3));
    let run = |swap: bool| {
        let mut rig = Rig::new(&one, &FORKED);
        rig.run(85);
        if swap {
            let cfg = Config { max_block: 256, ..Config::default() };
            let cells = Cells::for_program(&two, &cfg, |id| id == NodeId(1), |_| None);
            assert!(rig.publish(&two, cells.carrying_forks(|_| true)));
        }
        let count = rig.run(40);
        (rig.out, count)
    };
    let ((plain, _), (swapped, count)) = (run(false), run(true));
    assert_eq!(count, 0);
    assert!(plain[85 * N..].iter().any(|x| x.abs() > 1.0));
    let off = plain.iter().zip(&swapped).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
    assert!(off < 1e-3, "{off}");
}

/// Bounced twice, it is the same twice: nothing is left in the lines.
#[test]
fn it_begins_again_with_nothing_in_it() {
    let p = program(&FORKED, &[], 0);
    let mut rig = Rig::new(&p, &FORKED);
    rig.run(90);
    let mut again = || {
        rig.engine.settle();
        rig.engine.seek(4_000);
        rig.out.clear();
        rig.run(40);
        rig.out.clone()
    };
    let (one, two) = (again(), again());
    assert!(one[..900].iter().all(|x| *x == 0.0), "nothing of what was before");
    assert!(one == two && one.iter().any(|x| x.abs() > 1.0));
}
