//! **What is written on a note reaches its instrument** with the note, from
//! the timeline and from a loop, whatever the block and however many begin at
//! once.

use applause_engine_shared as _;

use std::sync::{Arc, Mutex};

use applause_engine::looper::*;
use applause_engine::*;
use applause_plugin::{mark_events, Marks};

const NODE: NodeId = NodeId(1);
const READER: ProcId = ProcId(9);

/// When, which note, what was on it, and how long it said it would be.
type Read = Arc<Mutex<Vec<(u64, u8, String, Option<u32>)>>>;

/// An instrument that reads what is written on every note it is told to play.
struct Reader {
    at: u64,
    marks: Marks,
    read: Read,
}

impl Plugin for Reader {
    fn kind(&self) -> PluginKind {
        PluginKind::Instrument
    }
    fn name(&self) -> &str {
        "reader"
    }
    fn prepare(&mut self, _sr: f32, _b: usize) {}
    fn process(&mut self, l: &mut [f32], _r: &mut [f32], notes: &[NoteEvent]) {
        for ev in notes {
            self.marks.hear(ev);
            if let NoteEvent::On { frame, pitch, .. } = *ev {
                let mark = self.marks.of(frame, pitch).to_string();
                let at = self.at + u64::from(frame);
                let lasts = self.marks.length(frame, pitch);
                self.read.lock().unwrap().push((at, pitch, mark, lasts));
            }
        }
        self.marks.forget();
        self.at += l.len() as u64;
    }
}

struct Rig {
    engine: Engine,
    loops: LoopHandle,
    handle: EngineHandle,
    _worker: DisposalWorker,
    read: Read,
}

impl Rig {
    fn new(events: Vec<Event>, loops: Vec<Arc<LoopPlan>>) -> Self {
        let cfg = Config::default();
        let (engine, mut handle, worker) = Engine::new(cfg);
        let took = handle.take_looper().expect("there is one");
        let mut b = ProgramBuilder::new(1);
        b.song(SongMap::new(
            48_000,
            1920,
            vec![SongStretch {
                start: 0,
                beat: 0.0,
                tempo: 120.0,
                meter: (4, 4),
                bar: 0,
                bar_start: 0.0,
            }],
        ));
        b.proc(ProcSpec::new(READER));
        b.node(
            NodeSpec::new(NODE)
                .chain([READER])
                .loops(loops)
                .events(events),
        );
        let program = b.build().unwrap();
        let read = Read::default();
        let cells = Cells::for_program(
            &program,
            &cfg,
            |_| false,
            |_| {
                Some(Box::new(Reader {
                    at: 0,
                    marks: Marks::default(),
                    read: Arc::clone(&read),
                }) as Box<dyn Plugin>)
            },
        );
        handle
            .publish(ProgramUpdate { program, cells })
            .ok()
            .expect("room");
        Self {
            engine,
            loops: took,
            handle,
            _worker: worker,
            read,
        }
    }

    fn run(&mut self, frames: usize, block: usize) {
        let (mut l, mut r) = (vec![0.0; block], vec![0.0; block]);
        for _ in 0..frames / block {
            self.engine.render(&mut l, &mut r);
        }
    }

    fn read(&self) -> Vec<(u8, String)> {
        let read = self.read.lock().unwrap();
        read.iter().map(|(_, p, m, _)| (*p, m.clone())).collect()
    }
}

fn written(at: u64, pitch: u8, mark: &str) -> Vec<Event> {
    let velocity = 0.8;
    let on = NoteEvent::On {
        frame: 0,
        pitch,
        velocity,
        channel: 0,
    };
    let events = mark_events(pitch, mark).chain([on]);
    let mut out: Vec<_> = events.map(|ev| Event { at, ev }).collect();
    out.push(Event {
        at: at + 5_000,
        ev: NoteEvent::Off { frame: 0, pitch, channel: 0 },
    });
    out
}

#[test]
fn a_note_on_the_timeline_is_played_with_what_is_written_on_it() {
    for block in [64, 441, 512] {
        let mut events = written(1_000, 60, "[HH AH0 L OW1 W ER1 L D]");
        events.extend(written(7_000, 60, ""));
        events.extend(written(13_000, 60, "mute"));
        let mut rig = Rig::new(events, Vec::new());
        rig.handle.control(Control::Play(true));
        rig.run(24_000, block);
        let expected = ["[HH AH0 L OW1 W ER1 L D]", "", "mute"].map(|m| (60, m.to_string()));
        assert_eq!(rig.read(), expected, "in blocks of {block}");
    }
}

#[test]
fn every_note_of_a_chord_in_a_loop_is_played_with_its_own() {
    let words = ["strummed", "up", "", "harmonic twelve", "mute", "slide"];
    let notes: Vec<_> = (0u8..)
        .zip(words)
        .map(|(i, mark)| LoopNote {
            at: 1.0,
            len: 0.5,
            pitch: 60 + i,
            velocity: 0.8,
            curve: vec![(0.0, applause_plugin::NoteExpr::Tuning, 1.0)],
            mark: mark.into(),
            phrase: None,
            channel: 0,
        })
        .collect();
    let layer = LoopLayer {
        take: 0,
        len: 4.0,
        gain: 1.0,
        body: LoopBody::notes(4.0, 4.0, &notes),
    };
    let mut rig = Rig::new(Vec::new(), vec![LoopPlan::new(5, 4.0, 1.0, vec![layer])]);
    rig.run(64, 64);
    assert!(rig.loops.launch(NODE, 5, When::Now));
    // Round twice and a bit.
    rig.run(48_000 * 5, 128);
    let mut read = rig.read();
    assert!(read.len() >= 12, "{read:?}");
    let mut lap: Vec<_> = read.drain(..6).collect();
    lap.sort();
    let expected: Vec<_> = (60u8..).zip(words.map(String::from)).collect();
    assert_eq!(lap, expected);
    let mut lap: Vec<_> = read.drain(..6).collect();
    lap.sort();
    assert_eq!(lap, expected, "and the next time round");
    let read = rig.read.lock().unwrap();
    let lengths: Vec<_> = read.iter().map(|r| r.3).collect();
    assert!(
        lengths.iter().all(|l| *l == Some(12_000)),
        "half a beat at 120, in samples: {lengths:?}"
    );
}
