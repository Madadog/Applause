//! **Lights** — a keyboard that shows what an instrument is playing, whoever is
//! playing it, without costing the audio thread an allocation or, while nobody
//! is looking, anything.

/// The time this thread was given, which a busy machine does not stretch.
#[path = "../../dsp/tests/measure/clock.rs"]
mod clock;

use std::time::Duration;

use applause_engine::preview::*;
use applause_engine::*;
use applause_rt::alloc::{count_allocs, CountingAllocator};

#[global_allocator]
static ALLOC: CountingAllocator = CountingAllocator::system();

const BLOCK: usize = 256;

/// An instrument that costs next to nothing.
struct Hush;
impl Plugin for Hush {
    fn kind(&self) -> PluginKind {
        PluginKind::Instrument
    }
    fn name(&self) -> &str {
        "hush"
    }
    fn prepare(&mut self, _sr: f32, _b: usize) {}
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _notes: &[NoteEvent]) {
        l.fill(0.0);
        r.fill(0.0);
    }
}

/// The same, running late.
struct Late;
impl Plugin for Late {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }
    fn name(&self) -> &str {
        "late"
    }
    fn prepare(&mut self, _sr: f32, _b: usize) {}
    fn process(&mut self, _l: &mut [f32], _r: &mut [f32], _notes: &[NoteEvent]) {}
}

fn on(at: u64, pitch: u8, velocity: f32) -> Event {
    let ev = NoteEvent::On {
        frame: 0,
        pitch,
        velocity,
        channel: 0,
    };
    Event { at, ev }
}

fn off(at: u64, pitch: u8) -> Event {
    let ev = NoteEvent::Off { frame: 0, pitch, channel: 0 };
    Event { at, ev }
}

fn raw(status: u8, a: u8, b: u8) -> applause_midi::RawMidi {
    applause_midi::RawMidi {
        frame: 0,
        data: [status, a, b],
        len: 3,
    }
}

struct Rig {
    engine: Engine,
    handle: EngineHandle,
    _worker: DisposalWorker,
}

impl Rig {
    /// A track for each list of events, its instrument called what its node is.
    /// The first is armed.
    fn new(tracks: Vec<Vec<Event>>) -> Self {
        let cfg = Config::default();
        let (engine, mut handle, _worker) = Engine::new(cfg);
        let mut b = ProgramBuilder::new(1);
        for (i, events) in tracks.into_iter().enumerate() {
            let t = i as u64 + 1;
            let node = NodeSpec::new(NodeId(t)).chain([ProcId(t)]).events(events);
            b.proc(ProcSpec::new(ProcId(t))).node(match i {
                0 => node.capture(CaptureSpec::armed([]).midi(true)),
                _ => node,
            });
        }
        let program = b.build().unwrap();
        let hush = |_| Some(Box::new(Hush) as Box<dyn Plugin>);
        let cells = Cells::for_program(&program, &cfg, |_| false, hush);
        handle
            .publish(ProgramUpdate { program, cells })
            .ok()
            .unwrap();
        Self {
            engine,
            handle,
            _worker,
        }
    }

    fn run(&mut self, blocks: usize) {
        let (mut l, mut r) = ([0.0f32; BLOCK], [0.0f32; BLOCK]);
        for _ in 0..blocks {
            self.engine.render(&mut l, &mut r);
        }
    }
}

const A: ProcId = ProcId(1);
const B: ProcId = ProcId(2);

#[test]
fn the_timeline_lights_the_keys_it_plays_and_how_hard() {
    let mut rig = Rig::new(vec![
        vec![on(0, 60, 1.0), on(300, 64, 0.5), off(600, 60)],
        vec![on(0, 72, 0.25)],
    ]);
    let lights = rig.handle.watch_notes(&[A, B]).unwrap();
    rig.handle.control(Control::Play(true));
    rig.run(1);
    assert!(lights.key(A, 60).held && !lights.key(A, 64).held);
    assert_eq!(lights.key(A, 60).velocity, 127);
    assert!(lights.key(B, 72).held && !lights.key(B, 60).held);
    let before = lights.stirred(A);
    rig.run(1);
    assert_eq!(lights.key(A, 64).velocity, 63);
    assert_ne!(lights.stirred(A), before);
    rig.run(1);
    assert!(!lights.key(A, 60).held && lights.key(A, 64).held);
    // Nothing happened on the other, and one word says so.
    let quiet = lights.stirred(B);
    rig.run(4);
    assert_eq!(lights.stirred(B), quiet);
}

#[test]
fn a_note_shorter_than_a_look_is_still_there_to_see() {
    // Two strikes of one key inside one block, and up by the end of it.
    let mut rig = Rig::new(vec![vec![
        on(10, 60, 0.9),
        off(40, 60),
        on(80, 60, 0.7),
        off(120, 60),
    ]]);
    let lights = rig.handle.watch_notes(&[A]).unwrap();
    rig.handle.control(Control::Play(true));
    let before = lights.key(A, 60).strikes;
    rig.run(1);
    let key = lights.key(A, 60);
    assert!(!key.held);
    assert_eq!(key.strikes.wrapping_sub(before), 2);
}

#[test]
fn an_auditioned_chord_sounds_and_stops_with_its_note_and_does_not_strike_twice() {
    let mut rig = Rig::new(vec![vec![], vec![]]);
    let lights = rig.handle.watch_notes(&[A, B]).unwrap();
    let held = Audition {
        node: NodeId(2),
        pitch: 48,
        velocity: 0.8,
        channel: 0,
    };
    // The chord is said first and means nothing until there is a note.
    rig.handle.control(Control::AuditionWith(With::of(&[52, 55])));
    rig.run(1);
    assert!(!lights.key(B, 52).held);
    rig.handle.control(Control::Audition(Some(held)));
    rig.run(1);
    assert!([48, 52, 55].iter().all(|p| lights.key(B, *p).held));
    let strikes = |p: u8| lights.key(B, p).strikes;
    let before = (strikes(48), strikes(52));
    // Another note joins while they are held: the others go on as they were.
    rig.handle.control(Control::AuditionWith(With::of(&[52, 55, 59])));
    rig.run(2);
    assert!(lights.key(B, 59).held);
    assert_eq!((strikes(48), strikes(52)), before, "struck once");
    // One leaves.
    rig.handle.control(Control::AuditionWith(With::of(&[55, 59])));
    rig.run(1);
    assert!(!lights.key(B, 52).held && lights.key(B, 55).held);
    // Let go of, all of it stops, and the next single note is single.
    rig.handle.control(Control::Audition(None));
    rig.run(1);
    assert!([48, 52, 55, 59].iter().all(|p| !lights.key(B, *p).held));
    rig.handle.control(Control::AuditionWith(With::default()));
    rig.handle.control(Control::Audition(Some(held)));
    rig.run(1);
    assert!(lights.key(B, 48).held && !lights.key(B, 55).held);
}

#[test]
fn a_key_on_the_live_keyboard_says_how_hard_it_is_held() {
    let mut rig = Rig::new(vec![vec![], vec![]]);
    let (mut keys, rx) = rtrb::RingBuffer::new(8);
    rig.engine.set_midi_input(Some(rx));
    let shared = rig.handle.shared().clone();
    assert_eq!(shared.key_held(61), None);
    keys.push(raw(0x90, 61, 100)).unwrap();
    rig.run(1);
    assert_eq!(shared.presses(Trigger::Note(61)), 1);
    assert!((shared.key_held(61).unwrap() - 100.0 / 127.0).abs() < 1e-6);
    keys.push(raw(0x80, 61, 0)).unwrap();
    rig.run(1);
    assert_eq!(shared.key_held(61), None);
}

#[test]
fn an_audition_a_keyboard_and_a_preview_light_it_too() {
    let mut rig = Rig::new(vec![vec![], vec![]]);
    let lights = rig.handle.watch_notes(&[A, B]).unwrap();
    let held = Audition {
        node: NodeId(2),
        pitch: 50,
        velocity: 0.8,
        channel: 0,
    };
    rig.handle.control(Control::Audition(Some(held)));
    rig.run(1);
    assert!(lights.key(B, 50).held && !lights.key(A, 50).held);
    rig.handle.control(Control::Audition(None));
    rig.run(1);
    assert!(!lights.key(B, 50).held);

    // The first track is armed, so it is the one a keyboard plays.
    let (mut keys, rx) = rtrb::RingBuffer::new(8);
    rig.engine.set_midi_input(Some(rx));
    keys.push(raw(0x90, 61, 100)).unwrap();
    rig.run(1);
    assert!(lights.key(A, 61).held && !lights.key(B, 61).held);
    // Its panic button.
    keys.push(raw(0xb0, 123, 0)).unwrap();
    rig.run(1);
    assert!(!lights.key(A, 61).held);

    let mut preview = rig.handle.take_preview().unwrap();
    let notes = vec![(0.0, on(0, 55, 0.5).ev), (4000.0, off(0, 55).ev)];
    let body = PreviewBody::Notes {
        pattern: PreviewPattern::new(notes, 8000.0, false),
        voice: PreviewVoice::Node(NodeId(2), Alone::Yes),
        clock: PreviewClock {
            per_unit: 1.0,
            grid: None,
        },
    };
    preview.play(PreviewCell::new(1, body));
    rig.run(2);
    assert!(lights.key(B, 55).held);
}

#[test]
fn nothing_stays_lit_that_will_never_be_told_to_stop() {
    let long = || vec![on(0, 60, 1.0), off(1_000_000, 60)];
    for how in 0..3 {
        let mut rig = Rig::new(vec![long()]);
        let lights = rig.handle.watch_notes(&[A]).unwrap();
        rig.handle.control(Control::Play(true));
        rig.run(2);
        assert!(lights.key(A, 60).held);
        match how {
            0 => rig.handle.control(Control::Play(false)),
            1 => rig.handle.control(Control::Panic),
            _ => rig.handle.control(Control::Locate(500_000)),
        }
        rig.run(1);
        assert!(!lights.key(A, 60).held, "way {how}");
    }
    // A bypassed instrument is handed nothing, the note's end included.
    let mut rig = Rig::new(vec![long()]);
    let lights = rig.handle.watch_notes(&[A]).unwrap();
    rig.handle.control(Control::Play(true));
    rig.run(2);
    let program = ProgramBuilder::new(2)
        .proc(ProcSpec::new(A).bypassed(true))
        .node(NodeSpec::new(NodeId(1)).chain([A]).events(long()))
        .build()
        .unwrap();
    let cells = Cells::for_program(&program, &Config::default(), |_| true, |_| None);
    rig.handle
        .publish(ProgramUpdate { program, cells })
        .ok()
        .unwrap();
    rig.run(1);
    assert!(!lights.key(A, 60).held);
}

#[test]
fn watching_one_more_does_not_put_the_others_out() {
    let long = |pitch| vec![on(0, pitch, 1.0), off(1_000_000, pitch)];
    let mut rig = Rig::new(vec![long(60), long(62)]);
    let one = rig.handle.watch_notes(&[A]).unwrap();
    rig.handle.control(Control::Play(true));
    rig.run(2);
    assert!(one.key(A, 60).held);
    let both = rig.handle.watch_notes(&[B, A]).unwrap();
    assert!(one.taken() && !both.taken(), "still the one to read");
    let struck = one.key(A, 60).strikes;
    rig.run(1);
    assert!(both.taken());
    assert_eq!(both.key(A, 60).strikes, struck);
    assert!(both.key(A, 60).held, "still held, in another place");
    // And stopping finds it there.
    rig.handle.control(Control::Play(false));
    rig.run(1);
    assert!(!both.key(A, 60).held);
    assert!(rig.handle.stop_watching());
    rig.handle.control(Control::Play(true));
    let before = both.stirred(A);
    rig.run(4);
    assert_eq!(both.stirred(A), before, "nobody is being told any more");
}

#[test]
fn it_says_how_much_later_than_the_note_the_sound_is() {
    let cfg = Config::default();
    let (mut engine, mut handle, _worker) = Engine::new(cfg);
    let program = ProgramBuilder::new(1)
        .proc(ProcSpec::new(A))
        .proc(ProcSpec::new(ProcId(9)).latency(1200))
        .node(NodeSpec::new(NodeId(1)).chain([A]))
        .node(NodeSpec::new(NodeId(2)).chain([ProcId(9)]))
        .build()
        .unwrap();
    let cells = Cells::for_program(
        &program,
        &cfg,
        |_| false,
        |id| {
            Some(match id {
                A => Box::new(Hush) as Box<dyn Plugin>,
                _ => Box::new(Late),
            })
        },
    );
    handle
        .publish(ProgramUpdate { program, cells })
        .ok()
        .unwrap();
    let lights = handle.watch_notes(&[A]).unwrap();
    let (mut l, mut r) = ([0.0f32; BLOCK], [0.0f32; BLOCK]);
    engine.render(&mut l, &mut r);
    // Another track's look-ahead holds this one back.
    assert_eq!(lights.late(), 1200);
}

#[test]
fn a_bounce_lights_nothing() {
    let mut rig = Rig::new(vec![vec![on(0, 60, 1.0), off(5000, 60)]]);
    let lights = rig.handle.watch_notes(&[A]).unwrap();
    rig.run(1);
    let before = (lights.stirred(A), lights.key(A, 60).strikes);
    let (mut l, mut r) = (Vec::new(), Vec::new());
    rig.engine.render_offline(0, 8192, &mut l, &mut r);
    assert_eq!((lights.stirred(A), lights.key(A, 60).strikes), before);
}

fn busy(tracks: usize) -> Rig {
    // Sixteen notes a block on every track, on the first 2,000 blocks.
    let notes = (0..2_000 * 8u64)
        .flat_map(|k| {
            let at = k * BLOCK as u64 / 8;
            let pitch = 30 + (k % 60) as u8;
            [on(at, pitch, 0.8), off(at + 16, pitch)]
        })
        .collect::<Vec<_>>();
    Rig::new(vec![notes; tracks])
}

#[test]
fn neither_the_notes_nor_a_change_of_what_is_watched_allocates() {
    let mut rig = busy(4);
    let _first = rig.handle.watch_notes(&[A]).unwrap();
    rig.handle.control(Control::Play(true));
    rig.run(4);
    let _second = rig.handle.watch_notes(&[A, B, ProcId(3)]).unwrap();
    let (mut l, mut r) = ([0.0f32; BLOCK], [0.0f32; BLOCK]);
    let engine = &mut rig.engine;
    let (_, report) = count_allocs(|| {
        for _ in 0..64 {
            engine.render(&mut l, &mut r);
        }
    });
    assert_eq!(report.count, 0, "{report}");
    rig.handle.stop_watching();
    let engine = &mut rig.engine;
    let (_, report) = count_allocs(|| engine.render(&mut l, &mut r));
    assert_eq!(report.count, 0, "{report}");
}

#[test]
fn watching_costs_nothing_until_somebody_does_and_little_then() {
    let mut rig = busy(16);
    let mut time = |watched: u64| -> Duration {
        let procs: Vec<_> = (1..=watched).map(ProcId).collect();
        let _lights = match watched {
            0 => {
                rig.handle.stop_watching();
                None
            }
            _ => rig.handle.watch_notes(&procs),
        };
        rig.handle.control(Control::Locate(0));
        rig.handle.control(Control::Play(true));
        rig.run(8);
        (0..8)
            .map(|_| {
                let from = clock::now();
                rig.run(50);
                from.elapsed() / 50
            })
            .min()
            .unwrap()
    };
    // In turn, several times over, so that a busy moment falls on all of them.
    let mut best = [Duration::MAX; 3];
    for _ in 0..4 {
        for (best, watched) in best.iter_mut().zip([0, 1, 8]) {
            *best = (*best).min(time(watched));
        }
    }
    let [none, one, eight] = best;
    let per = |d: Duration| d.as_nanos() as f64 / BLOCK as f64;
    println!(
        "lights, 16 busy tracks: none {none:?} a block ({:.2} ns a sample), 1 watched {one:?} \
         ({:.2}), 8 watched {eight:?} ({:.2})",
        per(none),
        per(one),
        per(eight)
    );
    // 128 events more written down is microseconds, in any build.
    assert!(eight < none + none / 2 + Duration::from_micros(60));
}
