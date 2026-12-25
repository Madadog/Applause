//! **A trim for a socket** is in what is heard of the input, and in what is
//! recorded only when that is asked for; the take is otherwise as it came in.

use applause_engine_shared as _;

use std::time::Duration;

use applause_engine::*;

const TRACK: NodeId = NodeId(1);

struct Rig {
    engine: Engine,
    handle: EngineHandle,
    _worker: DisposalWorker,
}

fn rig() -> Rig {
    let cfg = Config::default();
    let (engine, mut handle, worker) = Engine::new(cfg);
    let takes = (1..9).map(TakeId).collect();
    let program = ProgramBuilder::new(1)
        .node(NodeSpec::new(TRACK).capture(CaptureSpec::recording([0, 1], takes)))
        .master(MasterPlan {
            pan_law: PanLaw::ZeroDb,
            ..MasterPlan::default()
        })
        .build()
        .unwrap();
    let cells = Cells::for_program(&program, &cfg, |_| false, |_| None);
    handle
        .publish(ProgramUpdate { program, cells })
        .ok()
        .expect("room");
    Rig {
        engine,
        handle,
        _worker: worker,
    }
}

impl Rig {
    /// A steady half on the left socket and a quarter on the right, for
    /// `blocks` of 100; what is heard at the end, either side.
    fn run(&mut self, blocks: usize) -> (f32, f32) {
        let input: Vec<f32> = (0..100).flat_map(|_| [0.5, 0.25]).collect();
        let (mut l, mut r) = (vec![0.0; 100], vec![0.0; 100]);
        for _ in 0..blocks {
            self.engine.write_input(&input, 2);
            self.engine.render(&mut l, &mut r);
        }
        (l[99], r[99])
    }

    fn take(&mut self) -> FinishedTake {
        for _ in 0..3_000 {
            if let Some(take) = self.handle.pop_take() {
                return take;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("no take");
    }
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

#[test]
fn a_trim_is_heard_and_is_not_in_the_take_unless_it_is_asked_to_be() {
    let mut rig = rig();
    let shared = rig.handle.shared().clone();
    let (l, r) = rig.run(80);
    assert!(near(l, 0.5) && near(r, 0.25), "untrimmed, as it came: {l} {r}");

    // The right socket up to meet the left.
    shared.trim_input(1, 2.0);
    assert_eq!(shared.input_trim(1), 2.0);
    rig.handle.control(Control::Play(true));
    let (l, r) = rig.run(80);
    assert!(near(l, 0.5) && near(r, 0.5), "heard with its trim: {l} {r}");
    rig.handle.control(Control::Play(false));
    rig.run(4);
    let take = rig.take();
    assert!(take.source.channel(1).iter().all(|s| near(*s, 0.25)), "and recorded as it came");

    // Asked for in the take as well: there once, not twice.
    shared.record_trims(true);
    rig.handle.control(Control::Play(true));
    let (l, r) = rig.run(80);
    assert!(near(l, 0.5) && near(r, 0.5), "{l} {r}");
    rig.handle.control(Control::Play(false));
    rig.run(4);
    let take = rig.take();
    assert!(take.source.channel(0).iter().all(|s| near(*s, 0.5)));
    assert!(take.source.channel(1).iter().all(|s| near(*s, 0.5)), "recorded with its trim");

    // Back at rest it is nothing again.
    shared.trim_input(1, 1.0);
    let (_, r) = rig.run(80);
    assert!(near(r, 0.25));
}
