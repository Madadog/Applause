//! **Several processor cores**: what comes out is the same to the last bit as from one,
//! whatever goes where; they do work side by side; and the audio thread allocates nothing for
//! it.

use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::ThreadId;
use std::time::{Duration, Instant};

use applause_engine::*;
use applause_plugin::{NoteEvent, Plugin, PluginKind};
use applause_rt::alloc::{count_allocs, CountingAllocator};

#[global_allocator]
static ALLOC: CountingAllocator = CountingAllocator::system();

/// The next of a row of numbers that looks like chance, under `n`.
fn chance(seed: &mut u64, n: u64) -> u64 {
    *seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
    (*seed >> 33) % n
}

/// Which threads have run one, if anybody wants to know.
type Seen = Arc<Mutex<HashSet<ThreadId>>>;

/// Something that keeps a good deal of what it was given before, and takes its time: an
/// instrument, or an effect worked by what it is keyed by.
struct Busy {
    plays: bool,
    hears: bool,
    late: DelayLine,
    latency: usize,
    left: f32,
    key: f32,
    held: f32,
    takes: Duration,
    seen: Option<Seen>,
}

impl Plugin for Busy {
    fn kind(&self) -> PluginKind {
        match self.plays {
            true => PluginKind::Instrument,
            false => PluginKind::Effect,
        }
    }
    fn name(&self) -> &str {
        "busy"
    }
    fn prepare(&mut self, _sr: f32, _b: usize) {}
    fn latency(&self) -> u32 {
        self.latency as u32
    }
    fn hears_notes(&self) -> bool {
        self.hears
    }
    fn set_sidechain(&mut self, key: &[f32]) {
        self.key = key.iter().fold(self.key, |k, x| k * 0.9 + x.clamp(-1.0, 1.0) * 0.1);
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], notes: &[NoteEvent]) {
        let since = Instant::now();
        for ev in notes {
            match ev {
                NoteEvent::On { pitch, .. } => self.held += f32::from(*pitch) / 1000.0,
                NoteEvent::Off { pitch, .. } => self.held -= f32::from(*pitch) / 1000.0,
                _ => {}
            }
        }
        for (k, (l, r)) in l.iter_mut().zip(r.iter_mut()).enumerate() {
            let x = if self.plays { self.held * ((k * 37 % 64) as f32 / 64.0 - 0.5) } else { *l };
            self.left = (self.left * 0.9 + x * (0.3 + self.key)).tanh() + self.held * 0.01;
            *l = self.left;
            *r = self.left * 0.7 - if self.plays { x } else { *r } * 0.2;
        }
        self.late.process(self.latency, l, r);
        while since.elapsed() < self.takes {
            std::hint::spin_loop();
        }
        if let Some(seen) = &self.seen {
            seen.lock().unwrap().insert(std::thread::current().id());
        }
    }
}

/// How many nodes a song of chance has, and how many of them are instruments.
const NODES: u64 = 26;
const PLAYED: u64 = 14;

/// A song of chance: which goes where, when, how late and how loud.
fn song(mut seed: u64, generation: u64) -> Arc<Program> {
    let s = &mut seed;
    let mut b = ProgramBuilder::new(generation);
    for id in 1..=NODES {
        let mut node = NodeSpec::new(NodeId(id));
        let first = id * 10;
        for k in 0..1 + chance(s, 3) {
            let proc = ProcId(first + k);
            node.chain.push(proc);
            let plays = k == 0 && id <= PLAYED;
            let mut spec = ProcSpec::new(proc).plays(plays).latency(latency(proc) as u32);
            if !plays && chance(s, 3) == 0 {
                // Also one that comes later, or itself.
                spec = spec.sidechain(NodeId(1 + chance(s, NODES))).hears(hears(proc));
            }
            b.proc(spec.bypassed(chance(s, 12) == 0));
        }
        node.gain_db = -(chance(s, 12) as f32);
        node.pan = chance(s, 200) as f32 / 100.0 - 1.0;
        node.width = chance(s, 200) as f32 / 100.0;
        node.mute = chance(s, 10) == 0;
        node.shelves_db = (chance(s, 3) as f32, -(chance(s, 2) as f32));
        // Further down only, so that nothing goes round.
        if id < NODES && chance(s, 2) == 0 {
            let to = (id + 1).max(PLAYED + 1);
            node = node.into_node(NodeId(to + chance(s, NODES + 1 - to)));
        }
        for _ in 0..chance(s, 4) {
            let to = (id + 1).max(PLAYED + 1);
            if to > NODES {
                break;
            }
            let dest = NodeId(to + chance(s, NODES + 1 - to));
            let level_db = -(chance(s, 20) as f32);
            if node.sends.iter().all(|s| s.dest != dest) {
                node.sends.push(SendSpec { dest, level_db, pre: chance(s, 2) == 0 });
            }
        }
        let mut targets = vec![AutoTargetSpec::Gain, AutoTargetSpec::Mute, AutoTargetSpec::Pan];
        targets.extend([AutoTargetSpec::Width, AutoTargetSpec::LowShelf]);
        targets.extend(node.sends.first().map(|s| AutoTargetSpec::Send { dest: s.dest }));
        for target in targets {
            if chance(s, 4) == 0 {
                let points = [(0, 0.0), (4_000, -6.0), (9_000, 1.0), (9_000, 0.0), (20_000, 0.7)];
                let points = points.map(|(at, value)| AutoPoint { at, value });
                node.automation.push(LaneSpec { target, ride: Ride::new(points.to_vec()) });
            }
        }
        if id <= PLAYED {
            let mut events = Vec::new();
            let mut at = chance(s, 700);
            while at < 30_000 {
                let pitch = 30 + chance(s, 60) as u8;
                events.push(Event { at, ev: NoteEvent::On { frame: 0, pitch, velocity: 0.8, channel: 0 } });
                at += 50 + chance(s, 2_000);
                events.push(Event { at, ev: NoteEvent::Off { frame: 0, pitch, channel: 0 } });
                at += chance(s, 900);
            }
            node.score = Score::new(events);
        }
        b.node(node);
    }
    b.build().unwrap()
}

fn latency(proc: ProcId) -> usize {
    [0, 0, 64, 0, 300][proc.0 as usize % 5]
}

fn hears(proc: ProcId) -> bool {
    proc.0 % 2 == 1
}

fn busy(proc: ProcId, takes: Duration, seen: Option<&Seen>) -> Box<dyn Plugin> {
    Box::new(Busy {
        plays: proc.0 % 10 == 0 && proc.0 <= PLAYED * 10,
        hears: hears(proc),
        late: DelayLine::new(1_000),
        latency: latency(proc),
        left: 0.0,
        key: 0.0,
        held: 0.0,
        takes,
        seen: seen.cloned(),
    })
}

/// An engine that plays songs of chance, one after another.
struct Plays {
    engine: Engine,
    handle: EngineHandle,
    _bin: DisposalWorker,
    cfg: Config,
    procs: HashSet<u64>,
    /// The longest any node can wait, and 0 before there are any.
    room: u32,
    takes: Duration,
    seen: Seen,
}

impl Plays {
    fn new(cores: usize, takes: Duration) -> Self {
        let cfg = Config::default();
        let (mut engine, handle, _bin) = Engine::new(cfg);
        drop(engine.set_helpers(Helpers::new(cores, &cfg, None)));
        assert_eq!(engine.cores(), cores);
        let (procs, seen) = (HashSet::new(), Seen::default());
        Self { engine, handle, _bin, cfg, procs, room: 0, takes, seen }
    }

    fn publish(&mut self, program: Arc<Program>) {
        // As long as there is room in what is there for what it is late by now.
        let room = program.nodes()[0].delay_capacity;
        let carries = room <= self.room;
        self.room = self.room.max(room);
        let (running, seen) = (&self.procs, &self.seen);
        let cells = Cells::for_program(
            &program,
            &self.cfg,
            |_| carries,
            |id| (!running.contains(&id.0)).then(|| busy(id, self.takes, Some(seen))),
        );
        self.procs = program.procs().iter().map(|p| p.id.0).collect();
        assert!(self.handle.publish(ProgramUpdate { program, cells }).is_ok());
    }
}

const BLOCK: usize = 256;

/// What a dozen songs of chance sound like, each taking over from the last while it plays.
fn heard(cores: usize, takes: Duration) -> (Vec<u32>, usize) {
    let mut p = Plays::new(cores, takes);
    let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
    let mut out = Vec::new();
    p.handle.control(Control::Play(true));
    for k in 0..12 {
        p.publish(song(k * 77 + 5, k + 1));
        if k % 4 == 3 {
            p.handle.control(Control::Locate(k * 500));
        }
        let node = NodeId(1 + k);
        p.handle.control(Control::Audition(Some(Audition { node, pitch: 50, velocity: 0.5, channel: 0 })));
        for _ in 0..12 {
            p.engine.render(&mut l, &mut r);
            out.extend(l.iter().chain(&r).map(|x| x.to_bits()));
        }
    }
    assert_eq!(p.engine.stats().faults, 0);
    let seen = p.seen.lock().unwrap().len();
    (out, seen)
}

#[test]
fn it_sounds_the_same_to_the_last_bit_however_many_there_are() {
    let (one, by) = heard(1, Duration::ZERO);
    assert_eq!(by, 1);
    let loud = one.iter().filter(|x| f32::from_bits(**x).abs() > 1e-3).count();
    assert!(loud > one.len() / 2, "{loud} of {}", one.len());
    // Long enough each that the others are woken.
    for cores in [2, 4] {
        let (many, by) = heard(cores, Duration::from_micros(30));
        assert!(by > 1, "nobody helped");
        let first = one.iter().zip(&many).position(|(a, b)| a != b);
        assert_eq!(first, None, "{cores} cores");
    }
}

#[test]
fn no_two_of_a_wave_have_anything_to_do_with_one_another() {
    for seed in 0..50 {
        let p = song(seed, 1);
        let mut wave_of = vec![usize::MAX; p.nodes().len()];
        let mut next = 0;
        for (k, wave) in p.waves().iter().enumerate() {
            assert_eq!(wave.start, next);
            next = wave.end;
            p.order()[wave.clone()].iter().for_each(|&i| wave_of[i as usize] = k);
        }
        assert_eq!(next, p.nodes().len());
        for (i, node) in p.nodes().iter().enumerate() {
            if let Route::Node(to) = node.route {
                assert!(wave_of[i] < wave_of[to as usize]);
            }
            for send in &node.sends {
                assert!(wave_of[i] < wave_of[send.dest as usize]);
            }
            for &proc in &node.chain {
                if let Some(key) = p.procs()[proc as usize].sidechain {
                    assert!(key as usize == i || wave_of[i] != wave_of[key as usize]);
                }
            }
        }
        // It is of some use, too.
        assert!(p.waves().len() < p.nodes().len(), "{:?}", p.waves());
    }
}

/// Held for as long as another is waited for, which comes only if they run side by side.
struct Meets(Arc<AtomicUsize>, bool);

impl Plugin for Meets {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }
    fn name(&self) -> &str {
        "meets"
    }
    fn prepare(&mut self, _sr: f32, _b: usize) {}
    fn process(&mut self, _l: &mut [f32], _r: &mut [f32], _n: &[NoteEvent]) {
        // Long enough at first for it to be known that they are worth it.
        if !self.1 {
            self.1 = true;
            std::thread::sleep(Duration::from_millis(2));
            return;
        }
        self.0.fetch_add(1, Ordering::SeqCst);
        let since = Instant::now();
        while self.0.load(Ordering::SeqCst) < 2 {
            assert!(since.elapsed() < Duration::from_secs(20), "it is by itself");
            std::thread::yield_now();
        }
    }
}

#[test]
fn two_tracks_are_worked_out_at_the_same_time() {
    let cfg = Config::default();
    let (mut engine, mut handle, _bin) = Engine::new(cfg);
    drop(engine.set_helpers(Helpers::new(2, &cfg, None)));
    let mut b = ProgramBuilder::new(1);
    for id in 1..=2 {
        let mut node = NodeSpec::new(NodeId(id));
        node.chain.push(ProcId(id));
        b.node(node).proc(ProcSpec::new(ProcId(id)));
    }
    let program = b.build().unwrap();
    let met = Arc::new(AtomicUsize::new(0));
    let make = |_| Some(Box::new(Meets(Arc::clone(&met), false)) as Box<dyn Plugin>);
    let cells = Cells::for_program(&program, &cfg, |_| false, make);
    assert!(handle.publish(ProgramUpdate { program, cells }).is_ok());
    let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
    engine.render(&mut l, &mut r);
    engine.render(&mut l, &mut r);
    assert_eq!(met.load(Ordering::SeqCst), 2);
}

#[test]
fn the_audio_thread_allocates_nothing_for_it() {
    let mut p = Plays::new(3, Duration::from_micros(30));
    let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
    p.seen.lock().unwrap().reserve(64);
    p.handle.control(Control::Play(true));
    for k in 0..4 {
        p.publish(song(k * 77 + 5, k + 1));
        let ((), report) = count_allocs(|| {
            for _ in 0..8 {
                p.engine.render(&mut l, &mut r);
            }
        });
        assert_eq!(report.count, 0, "song {k}");
    }
    assert!(p.seen.lock().unwrap().len() > 1);
}
