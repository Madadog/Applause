//! **What the preview player costs the audio thread**: nothing while nothing
//! is being previewed, and a small fixed amount while something is, however
//! big the project.
//!
//! The limits are loose, because a test machine is busy; the numbers are
//! printed: `CARGO_PROFILE_TEST_OPT_LEVEL=3 cargo test -p applause-engine
//! --test preview_speed -- --nocapture`.

use applause_engine_shared as _;

/// The time this thread was given, which a busy machine does not stretch.
#[path = "../../dsp/tests/measure/clock.rs"]
mod clock;

use std::time::Duration;

use applause_engine::preview::*;
use applause_engine::*;

const BLOCK: usize = 256;
const BLOCKS: usize = 500;
/// How many goes those are rendered in. Many short ones: what is looked at is
/// the difference between two quickest, and on a busy machine only a go of a
/// few milliseconds is ever left alone.
const GOES: usize = 125;

/// An instrument that costs next to nothing, so that what is measured is the
/// engine.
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

fn song(tracks: u64) -> (Engine, EngineHandle, DisposalWorker) {
    let cfg = Config::default();
    let (engine, mut handle, worker) = Engine::new(cfg);
    let mut b = ProgramBuilder::new(1);
    for t in 1..=tracks {
        let node = NodeSpec::new(NodeId(t)).chain([ProcId(t)]);
        b.node(node).proc(ProcSpec::new(ProcId(t)));
    }
    let program = b.build().unwrap();
    let hush = |_| Some(Box::new(Hush) as Box<dyn Plugin>);
    let cells = Cells::for_program(&program, &cfg, |_| false, hush);
    let update = ProgramUpdate { program, cells };
    handle.publish(update).ok().unwrap();
    (engine, handle, worker)
}

/// The quickest of several goes at rendering [`BLOCKS`], per block.
fn per_block(engine: &mut Engine, mut each: impl FnMut()) -> Duration {
    let (mut l, mut r) = ([0.0f32; BLOCK], [0.0f32; BLOCK]);
    (0..GOES)
        .map(|_| {
            let from = clock::now();
            for _ in 0..BLOCKS / GOES {
                engine.render(&mut l, &mut r);
            }
            each();
            from.elapsed() / (BLOCKS / GOES) as u32
        })
        .min()
        .unwrap()
}

#[test]
fn nothing_previewing_costs_nothing_and_something_costs_a_little() {
    for tracks in [1, 50] {
        let (mut engine, mut handle, _worker) = song(tracks);
        let mut preview = handle.take_preview().unwrap();
        let idle = per_block(&mut engine, || {});

        let long = Source::mono(vec![0.1; BLOCK * BLOCKS * 2]);
        let body = PreviewBody::Audio {
            looped: false,
            source: long,
            start: None,
        };
        preview.play(PreviewCell::new(1, body));
        let audio = per_block(&mut engine, || {});
        assert_eq!(preview.reading().state, PreviewState::Playing);

        // A busy loop: sixteen notes a second, for ever.
        let events: Vec<(f64, NoteEvent)> = (0..64u32)
            .flat_map(|i| {
                let at = f64::from(i) * 3000.0;
                let pitch = 40 + (i % 32) as u8;
                let on = NoteEvent::On {
                    frame: 0,
                    pitch,
                    velocity: 1.0,
                    channel: 0,
                };
                [(at, on), (at + 1500.0, NoteEvent::Off { frame: 0, pitch, channel: 0 })]
            })
            .collect();
        let body = |voice| PreviewBody::Notes {
            pattern: PreviewPattern::new(events, 64.0 * 3000.0, true),
            voice,
            clock: PreviewClock {
                per_unit: 1.0,
                grid: None,
            },
        };
        preview.play(PreviewCell::new(2, body(PreviewVoice::Own(Box::new(Hush)))));
        let notes = per_block(&mut engine, || {});
        assert_eq!(preview.reading().state, PreviewState::Playing);
        preview.stop();
        per_block(&mut engine, || {});
        preview.tidy();
        let after = per_block(&mut engine, || {});
        println!(
            "{tracks} track(s), a block of {BLOCK}: idle {idle:.2?}, audio {audio:.2?}, \
             notes {notes:.2?}, idle again {after:.2?}"
        );
        let budget = Duration::from_secs_f64(BLOCK as f64 / 48_000.0);
        for (what, took) in [("audio", audio), ("notes", notes)] {
            let cost = took.saturating_sub(idle);
            assert!(cost < budget / 20, "{what}: {cost:?} of a {budget:?} block");
        }
        assert!(after < idle * 2 + Duration::from_micros(5));
    }
}
