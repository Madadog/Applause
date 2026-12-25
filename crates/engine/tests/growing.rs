//! **A recording while it is being made**: that it is, where it is, and what
//! has arrived of it.

use applause_engine_shared as _;

use std::sync::Arc;
use std::time::Duration;

use applause_engine::*;
use applause_midi::RawMidi;
use rtrb::{Producer, RingBuffer};

struct Rig {
    engine: Engine,
    handle: EngineHandle,
    _worker: DisposalWorker,
    keys: Producer<RawMidi>,
}

impl Rig {
    fn recording(capture: CaptureSpec) -> Self {
        let cfg = Config::default();
        let (mut engine, mut handle, worker) = Engine::new(cfg);
        let (keys, rx) = RingBuffer::new(64);
        engine.set_midi_input(Some(rx));
        let program: Arc<Program> = ProgramBuilder::new(1)
            .node(NodeSpec::new(NodeId(1)).capture(capture))
            .build()
            .unwrap();
        let cells = Cells::for_program(&program, &cfg, |_| false, |_| None);
        assert!(handle.publish(ProgramUpdate { program, cells }).is_ok());
        engine.set_playing(true);
        Self {
            engine,
            handle,
            _worker: worker,
            keys,
        }
    }

    fn block(&mut self, level: f32) {
        self.engine.write_input(&[level; 64], 1);
        let (mut l, mut r) = (vec![0.0; 64], vec![0.0; 64]);
        self.engine.render(&mut l, &mut r);
    }

    /// Which takes are being made, after looking for finished ones.
    fn growing(&mut self) -> Vec<(TakeId, u64)> {
        assert!(self.handle.pop_midi_take().is_none());
        self.handle.growing().map(|g| (g.id, g.start)).collect()
    }
}

#[test]
fn a_take_is_seen_from_its_first_block_until_it_is_handed_over() {
    let mut rig = Rig::recording(CaptureSpec::recording([0], vec![TakeId(7), TakeId(8)]));
    assert!(rig.growing().is_empty(), "nothing has played yet");
    rig.block(0.5);
    assert_eq!(rig.growing(), [(TakeId(7), 0)]);
    rig.block(-0.25);

    let mut pairs = Vec::new();
    for tries in 0.. {
        assert!(tries < 2000, "nothing was drawn of it");
        if rig.handle.sketch(TakeId(7), &mut pairs) == Some(128) {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(pairs, [(0.5, 0.5), (-0.25, -0.25)]);

    // Round the loop: the second pass begins while the first is still being
    // put together, and neither is missing for a moment.
    rig.engine.seek(0);
    rig.block(0.1);
    let mut seen = rig.growing();
    for tries in 0.. {
        assert!(tries < 2000, "the first pass never came");
        assert!(
            seen.contains(&(TakeId(7), 0)) && seen.contains(&(TakeId(8), 0)),
            "{seen:?}"
        );
        if let Some(take) = rig.handle.pop_take() {
            assert_eq!(take.id, TakeId(7));
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
        seen = rig.growing();
    }
    assert_eq!(rig.growing(), [(TakeId(8), 0)]);

    rig.engine.set_playing(false);
    rig.block(0.0);
    for tries in 0.. {
        assert!(tries < 2000, "the second pass never came");
        if rig.handle.pop_take().is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(rig.growing().is_empty(), "nothing is being recorded");
}

#[test]
fn what_is_played_into_a_midi_take_can_be_seen_at_once() {
    let cap = CaptureSpec::recording([], vec![TakeId(1)]).midi(true);
    let mut rig = Rig::recording(cap);
    rig.block(0.0);
    let key = RawMidi {
        frame: 0,
        data: [0x90, 64, 100],
        len: 3,
    };
    rig.keys.push(key).unwrap();
    rig.block(0.0);
    assert_eq!(rig.growing(), [(TakeId(1), 0)]);
    let g = rig.handle.growing().next().unwrap();
    assert!(g.midi);
    assert_eq!(g.events.len(), 1);
    assert_eq!(g.events[0].0, 64, "in the second block");
}
