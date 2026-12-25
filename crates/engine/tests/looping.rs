//! **The loop** — the transport falling back to where it started.
//!
//! A wrap is not one behaviour but four agreeing — the chunk is cut short so
//! the wrap lands on a *sample* rather than a period boundary, the playhead
//! goes backwards, every take in progress closes so the pass becomes its own
//! recording, and an offline render ignores the loop altogether, because a
//! bounce of the loop region has to reach the end of it.
//!
//! The probe throughout is a ramp source whose sample *value* is its position,
//! so "which part of the timeline did I just hear?" is readable straight off
//! the output — the same trick `clips.rs` uses, and the only way to tell a
//! wrap that landed on the right sample from one that landed a period late.

use applause_engine_shared as _;

use std::sync::Arc;
use std::time::Duration;

use applause_engine::*;

/// A source whose sample value is its index. See the module docs.
fn ramp(frames: usize) -> Arc<Source> {
    Source::mono((0..frames).map(|i| i as f32).collect())
}

fn flat_master() -> MasterPlan {
    MasterPlan {
        pan_law: PanLaw::ZeroDb,
        ..MasterPlan::default()
    }
}

/// Compare a position read through a fader.
///
/// Relative, not absolute: a settled unity fader converges to within an ULP of
/// 1.0 and stops there, so a ramp sample of 500 comes back as 499.9985. See
/// `clips.rs`, which explains the arithmetic — the tolerance has to scale with
/// the value, and here the values are timeline positions in the hundreds.
#[track_caller]
fn near(got: f32, want: f32) {
    let tol = 1e-4 * want.abs().max(1.0);
    assert!(
        (got - want).abs() <= tol,
        "expected position {want}, got {got}"
    );
}

struct Rig {
    cfg: Config,
    engine: Engine,
    handle: EngineHandle,
    _worker: DisposalWorker,
}

impl Rig {
    fn new() -> Self {
        let cfg = Config::default();
        let (engine, handle, worker) = Engine::new(cfg);
        Self {
            cfg,
            engine,
            handle,
            _worker: worker,
        }
    }

    fn load(&mut self, program: Arc<Program>) {
        let cells = Cells::for_program(&program, &self.cfg, |_| false, |_| None);
        self.handle
            .publish(ProgramUpdate { program, cells })
            .ok()
            .expect("ring has room");
    }

    /// Settle every fader ramp, so a level in the output is the clip's and not
    /// a fresh node's fade-in. `clips.rs` explains why this is necessary.
    fn settle(&mut self) {
        self.engine.set_playing(false);
        let (mut l, mut r) = (vec![0.0; 64], vec![0.0; 64]);
        for _ in 0..40 {
            self.engine.render(&mut l, &mut r);
        }
    }

    /// Roll from `from` for `frames`, in buffers of `buffer`.
    ///
    /// The buffer size is a parameter because it is the thing most likely to
    /// be wrong: a wrap implemented by testing the playhead *between* buffers
    /// passes at one size and overshoots at every other.
    fn roll(&mut self, from: u64, frames: usize, buffer: usize) -> Vec<f32> {
        self.settle();
        self.engine.seek(from);
        self.engine.set_playing(true);
        let mut out = Vec::with_capacity(frames);
        let (mut l, mut r) = (vec![0.0; buffer], vec![0.0; buffer]);
        let mut done = 0;
        while done < frames {
            let n = buffer.min(frames - done);
            self.engine.render(&mut l[..n], &mut r[..n]);
            out.extend_from_slice(&l[..n]);
            done += n;
        }
        out
    }

    fn take(&mut self) -> FinishedTake {
        for _ in 0..3000 {
            if let Some(t) = self.handle.pop_take() {
                return t;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("no take came back");
    }
}

/// One node playing a long ramp from the start of the timeline, so every
/// output sample names the position it was read from.
fn ramped(loop_region: Option<(u64, u64)>) -> Arc<Program> {
    ProgramBuilder::new(1)
        .node(NodeSpec::new(NodeId(1)).clips(vec![ClipSpec::new(ramp(4000), 0, 4000)]))
        .master(flat_master())
        .looping(loop_region)
        .build()
        .unwrap()
}

// ---------------------------------------------------------------------------
// The wrap
// ---------------------------------------------------------------------------

#[test]
fn a_rolling_transport_wraps_at_the_loop_end() {
    let mut rig = Rig::new();
    rig.load(ramped(Some((100, 300))));

    // Long enough to go round several times.
    rig.roll(100, 1000, 64);
    assert!(
        (100..300).contains(&rig.engine.playhead()),
        "the playhead should be inside the loop, not at {}",
        rig.engine.playhead()
    );
}

#[test]
fn the_wrap_lands_on_the_sample_the_loop_ends_on() {
    // The test the whole design turns on. A loop of 200 frames against a 64
    // frame buffer does not divide, so an implementation that checks the
    // playhead between buffers overshoots by up to 63 frames — and the loop is
    // a different 200 frames on every pass, which is what "the loop drifts"
    // sounds like.
    for buffer in [16, 64, 100, 128, 512] {
        let mut rig = Rig::new();
        rig.load(ramped(Some((100, 300))));

        let out = rig.roll(100, 1000, buffer);
        for (i, &sample) in out.iter().enumerate() {
            let want = 100.0 + (i % 200) as f32;
            let tol = 1e-4 * want;
            assert!(
                (sample - want).abs() <= tol,
                "at buffer {buffer}, frame {i}: heard position {sample}, expected {want}"
            );
        }
    }
}

#[test]
fn a_stopped_transport_does_not_wrap() {
    let mut rig = Rig::new();
    rig.load(ramped(Some((100, 300))));

    rig.settle();
    rig.engine.seek(290);
    let (mut l, mut r) = (vec![0.0; 64], vec![0.0; 64]);
    rig.engine.render(&mut l, &mut r); // stopped: the playhead does not move
    assert_eq!(
        rig.engine.playhead(),
        290,
        "a stopped transport goes nowhere, loop or no loop"
    );
}

#[test]
fn locating_past_the_loop_end_plays_straight_on() {
    // A wrap can only ever happen from *inside*, which is why the engine tests
    // `playhead == end` rather than `>=`. Dragging a transport that was parked
    // beyond the region backwards into it would be a locate the user did not
    // ask for.
    let mut rig = Rig::new();
    rig.load(ramped(Some((100, 300))));

    let out = rig.roll(500, 128, 64);
    near(out[0], 500.0); // started where it was put
    assert_eq!(rig.engine.playhead(), 628, "and ran on past the loop");
}

#[test]
fn an_empty_or_inverted_region_is_no_loop() {
    // Decided once, in `ProgramBuilder::looping`, so nothing downstream has to
    // second-guess an answer. A selection of nothing produces `(n, n)` quite
    // naturally, and it must mean "no loop" rather than "stall".
    for region in [(300, 300), (300, 100)] {
        assert_eq!(
            ramped(Some(region)).loop_region(),
            None,
            "{region:?} is not a loop"
        );
        let mut rig = Rig::new();
        rig.load(ramped(Some(region)));
        rig.roll(100, 512, 64);
        assert_eq!(rig.engine.playhead(), 612, "ran straight on");
    }
}

// ---------------------------------------------------------------------------
// Offline
// ---------------------------------------------------------------------------

#[test]
fn an_offline_bounce_plays_straight_through_a_loop() {
    // Exporting the loop region is an ordinary thing to ask for — `file.
    // export-wav` bounces exactly that when one is set — and a render that
    // looped inside its own range would never reach the end of what it was
    // asked for. So the guard lives in `active_loop` and covers every offline
    // path at once.
    let mut with = Rig::new();
    with.load(ramped(Some((100, 300))));
    let (mut wl, mut wr) = (Vec::new(), Vec::new());
    with.settle(); // so the position read back is the clip's and not a fade's
    with.engine.render_offline(100, 600, &mut wl, &mut wr);

    let mut without = Rig::new();
    without.load(ramped(None));
    let (mut nl, mut nr) = (Vec::new(), Vec::new());
    without.settle();
    without.engine.render_offline(100, 600, &mut nl, &mut nr);

    assert_eq!(wl, nl, "a loop must make no difference at all to a bounce");
    assert_eq!(wr, nr);
    near(wl[599], 699.0); // the bounce reached the end of what it was asked for
}

// ---------------------------------------------------------------------------
// Recording
// ---------------------------------------------------------------------------

#[test]
fn a_loop_wrap_closes_one_take_and_opens_the_next() {
    // The arrangement comping wants, and the reason `CaptureSpec::takes` is a
    // list: each pass over the loop is its own recording, so the session can
    // stack them into a comp group rather than splicing two passes into one
    // buffer whose timeline position is then a lie.
    let mut rig = Rig::new();
    let program = ProgramBuilder::new(1)
        .node(
            NodeSpec::new(NodeId(1))
                .capture(CaptureSpec::recording([0], vec![TakeId(7), TakeId(8)])),
        )
        .master(flat_master())
        .looping(Some((0, 256)))
        .build()
        .unwrap();
    rig.load(program);

    rig.engine.set_playing(true);
    let input = vec![0.5; 64];
    for _ in 0..6 {
        rig.engine.write_input(&input, 1);
        let (mut l, mut r) = (vec![0.0; 64], vec![0.0; 64]);
        rig.engine.render(&mut l, &mut r);
    }

    let first = rig.take();
    assert_eq!(first.id, TakeId(7), "the first pass is the first take");
    assert_eq!(first.start, 0);
    assert_eq!(
        first.frames, 256,
        "a pass is exactly one time round the loop"
    );

    rig.engine.set_playing(false); // stop closes the second pass
    let second = rig.take();
    assert_eq!(second.id, TakeId(8), "the second pass got its own identity");
    assert_eq!(
        second.start, 0,
        "and it starts at the loop start, not after the first"
    );
}
