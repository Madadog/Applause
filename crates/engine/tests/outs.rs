//! **An instrument whose outputs go to nodes of their own.**
//!
//! One here has a whole of 1 and an output for each of its keys, which is that key as a
//! number. So whatever a node is fed can be read off as digits.

use applause_engine::*;
use applause_rt::alloc::{count_allocs, CountingAllocator};

#[global_allocator]
static ALLOC: CountingAllocator = CountingAllocator::system();

/// With `clicks`, only where a note begins.
struct Digits {
    clicks: bool,
}

impl Plugin for Digits {
    fn kind(&self) -> PluginKind {
        PluginKind::Instrument
    }
    fn name(&self) -> &str {
        "digits"
    }
    fn prepare(&mut self, _sr: f32, _b: usize) {}
    fn process(&mut self, l: &mut [f32], r: &mut [f32], notes: &[NoteEvent]) {
        self.process_outs(l, r, notes, &mut Outs::none());
    }
    fn process_outs(
        &mut self,
        l: &mut [f32],
        r: &mut [f32],
        notes: &[NoteEvent],
        outs: &mut Outs<'_>,
    ) {
        (l.fill(0.0), r.fill(0.0));
        let n = l.len();
        for (id, much) in [(0, 0.001), (1, 0.01), (2, 0.02), (3, 0.04)] {
            let [l, _] = outs.or(id, 0, [&mut *l, &mut *r]);
            match self.clicks {
                false => l[..n].iter_mut().for_each(|x| *x += much),
                true => notes.iter().for_each(|e| l[e.frame() as usize] += much),
            }
        }
    }
}

/// Late by as much as it holds.
struct Late(std::collections::VecDeque<f32>);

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
            self.0.push_back(*l);
            *l = self.0.pop_front().unwrap_or(0.0);
            *r = *l;
        }
    }
}

const KIT: NodeId = NodeId(5);
const ONE: NodeId = NodeId(1);
const TWO: NodeId = NodeId(9);
const PLAYS: ProcId = ProcId(50);
const KEEPS: ProcId = ProcId(51);
const LATE: u32 = 100;

/// A kit and two others, which hear its outputs 1 and 2 if they take them.
fn song(
    generation: u64,
    takes: bool,
    change: impl Fn(NodeSpec) -> NodeSpec,
) -> std::sync::Arc<Program> {
    let hears = |id, out| NodeSpec::new(id).hears(takes.then_some((PLAYS, out)));
    ProgramBuilder::new(generation)
        .proc(ProcSpec::new(PLAYS))
        .proc(ProcSpec::new(KEEPS).latency(LATE))
        .node(change(NodeSpec::new(KIT).chain([PLAYS])))
        .node(change(hears(ONE, 1)))
        .node(change(hears(TWO, 2)))
        .build()
        .expect("it goes round nowhere")
}

fn load(handle: &mut EngineHandle, program: std::sync::Arc<Program>, clicks: bool, fresh: bool) {
    let make = |id| -> Box<dyn Plugin> {
        match id {
            KEEPS => Box::new(Late((0..LATE).map(|_| 0.0).collect())),
            _ => Box::new(Digits { clicks }),
        }
    };
    let to = Config::default();
    let cells = Cells::for_program(&program, &to, |_| !fresh, |id| fresh.then(|| make(id)));
    assert!(handle.publish(ProgramUpdate { program, cells }).is_ok());
}

/// What comes out at last, in thousandths.
fn heard(program: std::sync::Arc<Program>) -> i32 {
    let (mut engine, mut handle, _worker) = Engine::new(Config::default());
    load(&mut handle, program, false, true);
    engine.set_playing(true);
    let (mut l, mut r) = (vec![0.0; 256], vec![0.0; 256]);
    for _ in 0..40 {
        engine.render(&mut l, &mut r);
    }
    // As the middle of the pan law has it.
    (l[255] * 1_000.0 * 2f32.sqrt()).round() as i32
}

fn only(id: NodeId, with: impl Fn(NodeSpec) -> NodeSpec) -> impl Fn(NodeSpec) -> NodeSpec {
    move |n| if n.id == id { with(n) } else { n }
}

#[test]
fn what_is_taken_is_not_in_the_whole_and_all_of_it_is_heard_once() {
    assert_eq!(heard(song(1, false, |n| n)), 71);
    assert_eq!(heard(song(1, true, |n| n)), 71);
    let without = |id, takes| heard(song(1, takes, only(id, |n| n.muted(true))));
    assert_eq!(without(ONE, false), 71);
    assert_eq!(without(ONE, true), 61);
    assert_eq!(without(TWO, true), 51);
    assert_eq!(without(KIT, true), 0, "muting the kit mutes all of it");
    let down = only(KIT, |n| n.gain_db(-200.0));
    assert_eq!(heard(song(1, true, down)), 30, "its fader is for the rest of it");
}

#[test]
fn soloing_one_is_hearing_it_alone_and_soloing_the_kit_is_hearing_all_of_it() {
    let solo = |id| heard(song(1, true, only(id, |n| n.soloed(true))));
    assert_eq!((solo(ONE), solo(TWO), solo(KIT)), (10, 20, 71));
}

#[test]
fn what_keeps_one_back_keeps_all_of_them_back() {
    let (mut engine, mut handle, _worker) = Engine::new(Config::default());
    let ev = NoteEvent::On { frame: 0, pitch: 60, velocity: 1.0, channel: 0 };
    let at = 6_000;
    let change = |n: NodeSpec| match n.id {
        KIT => n.events(vec![Event { at, ev }]),
        ONE => n.chain([KEEPS]),
        _ => n,
    };
    load(&mut handle, song(1, true, change), true, true);
    engine.set_playing(true);
    let (mut l, mut r) = (vec![0.0; 97], vec![0.0; 97]);
    let mut all = Vec::new();
    while all.len() < 8_000 {
        engine.render(&mut l, &mut r);
        all.extend_from_slice(&l);
    }
    let there: Vec<usize> = (0..all.len()).filter(|i| all[*i].abs() > 1e-4).collect();
    assert_eq!(there, [at as usize + LATE as usize]);
    let much = all[there[0]] * 1_000.0 * 2f32.sqrt();
    assert!((much - 71.0).abs() < 0.5, "{much}");
}

#[test]
fn an_output_of_nothing_is_silence_and_one_that_goes_round_is_refused() {
    let gone = only(ONE, |n| n.hears(Some((ProcId(999), 1))));
    assert_eq!(heard(song(1, true, gone)), 71, "what nobody takes stays in the whole");
    let round = ProgramBuilder::new(1)
        .proc(ProcSpec::new(PLAYS))
        .node(NodeSpec::new(KIT).chain([PLAYS]))
        .node(NodeSpec::new(ONE).hears(Some((PLAYS, 1))).into_node(KIT))
        .build();
    assert!(matches!(round, Err(BuildError::Cycle { .. })));
}

#[test]
fn taking_one_while_it_plays_allocates_nothing() {
    let (mut engine, mut handle, _worker) = Engine::new(Config::default());
    load(&mut handle, song(1, false, |n| n), false, true);
    engine.set_playing(true);
    let (mut l, mut r) = (vec![0.0; 256], vec![0.0; 256]);
    for _ in 0..40 {
        engine.render(&mut l, &mut r);
    }
    load(&mut handle, song(2, true, |n| n), false, false);
    let ((), report) = count_allocs(|| {
        for _ in 0..40 {
            engine.render(&mut l, &mut r);
            let now = l.iter().map(|x| (x * 1_000.0 * 2f32.sqrt()).round());
            assert!(now.into_iter().all(|x| x == 71.0), "and it is not heard to happen");
        }
    });
    assert_eq!(report.count, 0, "{report}");
}
