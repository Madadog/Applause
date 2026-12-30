//! **An effect that hears another track's notes.**
//!
//! A pitch corrector or a vocoder is told what to sing by a track it is not on.
//! What is worth proving is that a note gets there with the sound it belongs
//! to: whatever keeps that sound back keeps the note back as long. So one
//! processor here clicks when a note begins and the one that hears writes down
//! where it is told of notes, and where it hears clicks.

use std::sync::{Arc, Mutex};

use applause_engine::*;
use applause_rt::alloc::{count_allocs, CountingAllocator};

#[global_allocator]
static ALLOC: CountingAllocator = CountingAllocator::system();

/// One frame at a note's beginning.
struct Click;

impl Plugin for Click {
    fn kind(&self) -> PluginKind {
        PluginKind::Instrument
    }
    fn name(&self) -> &str {
        "click"
    }
    fn prepare(&mut self, _sr: f32, _b: usize) {}
    fn process(&mut self, l: &mut [f32], r: &mut [f32], notes: &[NoteEvent]) {
        l.fill(0.0);
        for ev in notes {
            if let NoteEvent::On { frame, .. } = ev {
                l[*frame as usize] = 1.0;
            }
        }
        r.copy_from_slice(l);
    }
}

/// Late by as much as it holds.
struct Late(std::collections::VecDeque<f32>);

impl Late {
    fn by(n: u32) -> Self {
        Self((0..n).map(|_| 0.0).collect())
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
            self.0.push_back(*l);
            *l = self.0.pop_front().unwrap_or(0.0);
            *r = *l;
        }
    }
}

/// What reached the one that hears, by the frames it has been through.
#[derive(Default)]
struct Told {
    at: usize,
    clicks: Vec<usize>,
    key: Vec<usize>,
    on: Vec<(usize, u8)>,
    off: Vec<(usize, u8)>,
    silenced: usize,
}

struct Ear {
    hears: bool,
    told: Arc<Mutex<Told>>,
}

impl Plugin for Ear {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }
    fn name(&self) -> &str {
        "ear"
    }
    fn prepare(&mut self, _sr: f32, _b: usize) {}
    fn hears_notes(&self) -> bool {
        self.hears
    }
    fn set_sidechain(&mut self, key: &[f32]) {
        let mut told = self.told.lock().unwrap();
        let at = told.at;
        let clicks = key.iter().enumerate().filter(|(_, x)| **x > 0.01);
        told.key.extend(clicks.map(|(f, _)| at + f));
    }
    fn process(&mut self, l: &mut [f32], _r: &mut [f32], notes: &[NoteEvent]) {
        let mut told = self.told.lock().unwrap();
        let at = told.at;
        for ev in notes {
            assert!((ev.frame() as usize) < l.len());
            match *ev {
                NoteEvent::On { frame, pitch, .. } => told.on.push((at + frame as usize, pitch)),
                NoteEvent::Off { frame, pitch, .. } => told.off.push((at + frame as usize, pitch)),
                _ => {}
            }
        }
        let clicks = l.iter().enumerate().filter(|(_, x)| **x > 0.01);
        told.clicks.extend(clicks.map(|(f, _)| at + f));
        told.at += l.len();
    }
    fn all_notes_off(&mut self) {
        self.told.lock().unwrap().silenced += 1;
    }
}

const NOTES: [(u64, u8); 5] = [(0, 60), (700, 62), (1_911, 64), (2_300, 65), (5_000, 67)];

fn tune() -> Vec<Event> {
    let mut all: Vec<Event> = NOTES
        .iter()
        .flat_map(|&(at, pitch)| {
            let velocity = 1.0;
            let on = NoteEvent::On {
                frame: 0,
                pitch,
                velocity,
                channel: 0,
            };
            let off = NoteEvent::Off { frame: 0, pitch, channel: 0 };
            [
                Event { at, ev: on },
                Event {
                    at: at + 300,
                    ev: off,
                },
            ]
        })
        .collect();
    all.sort_by_key(|e| e.at);
    all
}

const PLAYER: NodeId = NodeId(9);
const LISTENER: NodeId = NodeId(2);
const KEEPS: ProcId = ProcId(20);
const EAR: ProcId = ProcId(21);

/// The listener's own track plays the same clicks through something that keeps
/// them back by `late`; and it is the first of the two by its number, so that
/// nothing but the listening puts it second.
fn song(generation: u64, late: u32, hears: bool, player: NodeSpec) -> Arc<Program> {
    ProgramBuilder::new(generation)
        .proc(ProcSpec::new(ProcId(10)))
        .proc(ProcSpec::new(ProcId(11)))
        .proc(ProcSpec::new(KEEPS).latency(late))
        .proc(ProcSpec::new(EAR).sidechain(PLAYER).hears(hears))
        .node(
            NodeSpec::new(LISTENER)
                .chain([ProcId(10), KEEPS, EAR])
                .events(tune()),
        )
        .node(player.chain([ProcId(11)]).events(tune()))
        .build()
        .unwrap()
}

fn load(
    handle: &mut EngineHandle,
    program: Arc<Program>,
    late: u32,
    hears: bool,
    told: &Arc<Mutex<Told>>,
    fresh: bool,
) {
    let make = |id: ProcId| -> Box<dyn Plugin> {
        match id {
            KEEPS => Box::new(Late::by(late)),
            EAR => Box::new(Ear {
                hears,
                told: Arc::clone(told),
            }),
            _ => Box::new(Click),
        }
    };
    let cells = Cells::for_program(
        &program,
        &Config::default(),
        |_| !fresh,
        |id| fresh.then(|| make(id)),
    );
    assert!(handle.publish(ProgramUpdate { program, cells }).is_ok());
}

fn run(late: u32, hears: bool, player: NodeSpec, block: usize) -> Told {
    let (mut engine, mut handle, _worker) = Engine::new(Config::default());
    let told = Arc::new(Mutex::new(Told::default()));
    load(
        &mut handle,
        song(1, late, hears, player),
        late,
        hears,
        &told,
        true,
    );
    engine.set_playing(true);
    let (mut l, mut r) = (vec![0.0; block], vec![0.0; block]);
    for _ in 0..12_000 / block {
        engine.render(&mut l, &mut r);
    }
    drop(engine);
    drop(_worker);
    Arc::try_unwrap(told)
        .ok()
        .expect("nobody else has it")
        .into_inner()
        .unwrap()
}

#[test]
fn a_note_is_heard_with_the_sound_it_was_played_with_however_late_that_is() {
    for late in [0, 1, 100, 1_280, 3_000] {
        for block in [1, 64, 97, 256] {
            let told = run(late, true, NodeSpec::new(PLAYER), block);
            let due = |more: usize| NOTES.map(|(at, _)| at as usize + late as usize + more);
            let on: Vec<usize> = told.on.iter().map(|n| n.0).collect();
            let off: Vec<usize> = told.off.iter().map(|n| n.0).collect();
            assert_eq!(told.clicks, due(0), "the sound, {late} late in {block}s");
            assert_eq!(on, due(0), "{late} late in {block}s");
            assert_eq!(off, due(300), "{late} late in {block}s");
            assert_eq!(
                told.on.iter().map(|n| n.1).collect::<Vec<_>>(),
                NOTES.map(|n| n.1)
            );
        }
    }
}

#[test]
fn the_track_that_plays_is_made_first_so_its_sound_is_not_a_block_behind() {
    let at = NOTES.map(|n| n.0 as usize);
    assert_eq!(run(0, true, NodeSpec::new(PLAYER), 64).key, at);
    // For anybody else the order is what it always was; and they hear what
    // comes out of the fader, which is still on its way up for the very first.
    let was = run(0, false, NodeSpec::new(PLAYER), 64);
    assert_eq!(was.key, at.map(|a| a + 64)[1..]);
    assert!(
        was.on.is_empty(),
        "and one that did not ask is told nothing"
    );
}

#[test]
fn a_track_that_is_muted_is_still_heard_by_the_one_that_listens() {
    let at = NOTES.map(|n| n.0 as usize);
    let muted = || NodeSpec::new(PLAYER).muted(true);
    assert_eq!(run(0, true, muted(), 64).key, at);
    assert!(run(0, false, muted(), 64).key.is_empty(), "and by no other");
}

#[test]
fn where_the_listener_feeds_the_one_that_plays_it_hears_it_a_block_later() {
    let program = ProgramBuilder::new(1)
        .proc(ProcSpec::new(ProcId(11)))
        .proc(ProcSpec::new(EAR).sidechain(PLAYER).hears(true))
        .node(NodeSpec::new(LISTENER).chain([EAR]).into_node(PLAYER))
        .node(NodeSpec::new(PLAYER).chain([ProcId(11)]).events(tune()))
        .build()
        .expect("listening closes no circle");
    let (mut engine, mut handle, _worker) = Engine::new(Config::default());
    let told = Arc::new(Mutex::new(Told::default()));
    load(&mut handle, program, 0, true, &told, true);
    engine.set_playing(true);
    let (mut l, mut r) = (vec![0.0; 64], vec![0.0; 64]);
    for _ in 0..100 {
        engine.render(&mut l, &mut r);
    }
    let on: Vec<usize> = told.lock().unwrap().on.iter().map(|n| n.0).collect();
    assert_eq!(on, NOTES.map(|(at, _)| at as usize + 64));
}

#[test]
fn stopping_and_another_player_end_what_was_held_and_nothing_allocates() {
    let (mut engine, mut handle, _worker) = Engine::new(Config::default());
    let told = Arc::new(Mutex::new(Told::default()));
    load(
        &mut handle,
        song(1, 1_280, true, NodeSpec::new(PLAYER)),
        1_280,
        true,
        &told,
        true,
    );
    told.lock().unwrap().on.reserve(64);
    told.lock().unwrap().off.reserve(64);
    told.lock().unwrap().key.reserve(64);
    told.lock().unwrap().clicks.reserve(64);
    engine.set_playing(true);
    let (mut l, mut r) = (vec![0.0; 100], vec![0.0; 100]);
    let mut go = |engine: &mut Engine, blocks: usize| {
        for _ in 0..blocks {
            engine.render(&mut l, &mut r);
        }
    };
    go(&mut engine, 2);
    let (_, report) = count_allocs(|| go(&mut engine, 13));
    assert_eq!(report.count, 0, "{report}");
    assert_eq!(told.lock().unwrap().on.len(), 1, "the second is on its way");
    let before = told.lock().unwrap().silenced;
    engine.set_playing(false);
    go(&mut engine, 60);
    let now = told.lock().unwrap();
    assert!(now.silenced > before);
    assert_eq!(now.on.len(), 1, "and never comes: the song has stopped");
}
