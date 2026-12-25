//! **Recording** — arming, monitoring, punching, and where a take goes.
//!
//! The engine holds only a [`CaptureSink`](applause_rt::CaptureSink) —
//! producers, no consumer — so there is no buffer on the audio thread that a
//! careless drop could `free` inside the callback. The finished take meets its
//! metadata in [`EngineHandle::pop_take`], off-thread.
//!
//! Takes are **channel-counted**: a stereo take is a capture plan naming two
//! inputs.

use applause_engine_shared as _;

use std::sync::Arc;
use std::time::Duration;

use applause_engine::*;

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

    /// One 64-frame block, fed `input` interleaved.
    fn block(&mut self, input: &[f32], channels: usize) -> (Vec<f32>, Vec<f32>) {
        self.engine.write_input(input, channels);
        let (mut l, mut r) = (vec![0.0; 64], vec![0.0; 64]);
        self.engine.render(&mut l, &mut r);
        (l, r)
    }

    /// `count` blocks of a constant mono input.
    fn dc_blocks(&mut self, count: usize, level: f32) {
        let input = vec![level; 64];
        for _ in 0..count {
            self.block(&input, 1);
        }
    }

    /// Collect a finished take. The capture worker assembles it on its own
    /// thread and drains every millisecond, so this is a short wait, not a
    /// race — and waiting is the honest thing to test, since a take genuinely
    /// is not available the instant it closes.
    fn take(&mut self) -> FinishedTake {
        for _ in 0..3000 {
            if let Some(t) = self.handle.pop_take() {
                return t;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("no take came back");
    }

    fn no_take(&mut self) {
        std::thread::sleep(Duration::from_millis(50));
        assert!(
            self.handle.pop_take().is_none(),
            "expected nothing to have been recorded"
        );
    }
}

fn flat_master() -> MasterPlan {
    MasterPlan {
        pan_law: PanLaw::ZeroDb,
        ..MasterPlan::default()
    }
}

/// One armed node, straight to master.
fn armed(capture: CaptureSpec) -> Arc<Program> {
    ProgramBuilder::new(1)
        .node(NodeSpec::new(NodeId(1)).capture(capture))
        .master(flat_master())
        .build()
        .unwrap()
}

// ---------------------------------------------------------------------------
// Arming
// ---------------------------------------------------------------------------

#[test]
fn an_armed_node_meters_its_input_with_the_transport_stopped() {
    let mut rig = Rig::new();
    rig.load(armed(CaptureSpec::armed([0])));

    // Stopped on purpose: setting levels and spotting a dead microphone has to
    // work before anything is recorded.
    rig.block(&vec![0.75; 64], 1);
    assert!((rig.engine.take_input_peak(0) - 0.75).abs() < 1e-6);
    assert_eq!(
        rig.engine.take_input_peak(0),
        0.0,
        "reading a meter clears it"
    );
}

#[test]
fn arming_without_take_ids_monitors_and_meters_but_records_nothing() {
    let mut rig = Rig::new();
    rig.load(armed(CaptureSpec::armed([0])));
    rig.engine.set_playing(true);

    rig.dc_blocks(4, 0.5);
    assert!(rig.engine.take_input_peak(0) > 0.0, "still metered");
    rig.engine.set_playing(false);
    rig.no_take();
}

#[test]
fn input_monitoring_puts_the_performer_into_their_own_bus() {
    let mut rig = Rig::new();
    rig.load(armed(CaptureSpec::armed([0])));

    // Settle the fader, then read what comes out.
    rig.dc_blocks(40, 0.5);
    let (l, r) = rig.block(&vec![0.5; 64], 1);
    assert!(
        (l[63] - 0.5).abs() < 1e-3,
        "monitored through the fader, got {}",
        l[63]
    );
    assert!((r[63] - 0.5).abs() < 1e-3, "a mono input is centred");
}

#[test]
fn monitoring_can_be_turned_off_while_staying_armed() {
    let mut rig = Rig::new();
    rig.load(armed(CaptureSpec::armed([0]).monitoring(false)));

    rig.dc_blocks(40, 0.5);
    let (l, _) = rig.block(&vec![0.5; 64], 1);
    assert_eq!(l[63], 0.0, "no monitoring means no signal in the bus");
    assert!(
        rig.engine.take_input_peak(0) > 0.0,
        "but the meter still moves"
    );
}

#[test]
fn a_stereo_input_keeps_its_sides_when_monitored() {
    let mut rig = Rig::new();
    rig.load(armed(CaptureSpec::armed([0, 1])));

    // Interleaved: left 0.5, right -0.5.
    let input: Vec<f32> = (0..64).flat_map(|_| [0.5, -0.5]).collect();
    for _ in 0..40 {
        rig.block(&input, 2);
    }
    let (l, r) = rig.block(&input, 2);
    assert!((l[63] - 0.5).abs() < 1e-3, "got {}", l[63]);
    assert!((r[63] + 0.5).abs() < 1e-3, "got {}", r[63]);
}

#[test]
fn a_capture_plan_naming_a_channel_the_device_lacks_records_silence() {
    let mut rig = Rig::new();
    // Channel 1 of a one-channel device.
    rig.load(armed(CaptureSpec::armed([1])));
    rig.dc_blocks(4, 0.9);
    assert_eq!(
        rig.engine.take_input_peak(0),
        0.0,
        "no channel, no signal — and no panic"
    );
}

// ---------------------------------------------------------------------------
// Takes
// ---------------------------------------------------------------------------

#[test]
fn a_pass_comes_back_with_its_audio_and_where_it_belongs() {
    let mut rig = Rig::new();
    rig.load(armed(CaptureSpec::recording([0], vec![TakeId(7)])));
    rig.engine.set_playing(true);

    rig.dc_blocks(4, 0.25);
    rig.engine.set_playing(false); // stop closes the take

    let take = rig.take();
    assert_eq!(take.id, TakeId(7));
    assert_eq!(take.node, NodeId(1));
    assert_eq!(take.start, 0, "where the session should place the clip");
    assert_eq!(take.frames, 256, "four 64-frame blocks");
    assert_eq!(take.dropped, 0);
    assert_eq!(take.source.channels(), 1);
    assert_eq!(take.source.frames(), 256);
    assert!(
        take.source.channel(0).iter().all(|&s| s == 0.25),
        "the input, unmodified"
    );
}

#[test]
fn a_stereo_take_comes_back_as_two_channels_not_one_interleaved_muddle() {
    let mut rig = Rig::new();
    rig.load(armed(CaptureSpec::recording([0, 1], vec![TakeId(1)])));
    rig.engine.set_playing(true);

    let input: Vec<f32> = (0..64).flat_map(|_| [1.0, -1.0]).collect();
    for _ in 0..3 {
        rig.block(&input, 2);
    }
    rig.engine.set_playing(false);

    let take = rig.take();
    assert_eq!(take.source.channels(), 2);
    assert_eq!(take.source.frames(), 192);
    assert!(take.source.channel(0).iter().all(|&s| s == 1.0));
    assert!(take.source.channel(1).iter().all(|&s| s == -1.0));
}

#[test]
fn a_take_starts_where_the_playhead_was_not_where_the_timeline_starts() {
    let mut rig = Rig::new();
    rig.load(armed(CaptureSpec::recording([0], vec![TakeId(1)])));
    rig.engine.set_playing(true);
    rig.engine.seek(48_000);

    rig.dc_blocks(2, 0.5);
    rig.engine.set_playing(false);

    let take = rig.take();
    assert_eq!(take.start, 48_000);
    assert_eq!(take.frames, 128);
}

#[test]
fn a_block_the_host_gave_no_input_for_records_silence_rather_than_the_last_one() {
    let mut rig = Rig::new();
    rig.load(armed(CaptureSpec::recording([0], vec![TakeId(1)])));
    rig.engine.set_playing(true);

    rig.block(&vec![1.0; 64], 1);
    // A block with no `write_input` at all — a device hiccup, not a reason to
    // repeat audio or to let the take drift short of the time it covers.
    let (mut l, mut r) = (vec![0.0; 64], vec![0.0; 64]);
    rig.engine.render(&mut l, &mut r);
    rig.engine.set_playing(false);

    let take = rig.take();
    assert_eq!(take.frames, 128, "the take still spans the time it covers");
    assert!(take.source.channel(0)[..64].iter().all(|&s| s == 1.0));
    assert!(
        take.source.channel(0)[64..].iter().all(|&s| s == 0.0),
        "silence, not a repeat"
    );
}

// ---------------------------------------------------------------------------
// Where a take ends
// ---------------------------------------------------------------------------

#[test]
fn punch_in_and_out_bound_the_take_to_its_window() {
    let mut rig = Rig::new();
    rig.load(armed(
        CaptureSpec::recording([0], vec![TakeId(1)]).punch(64, 192),
    ));
    rig.engine.set_playing(true);

    rig.dc_blocks(5, 0.5); // blocks at 0, 64, 128, 192, 256
    let take = rig.take();
    assert_eq!(take.start, 64, "nothing before the punch-in");
    assert_eq!(
        take.frames, 128,
        "and nothing from the block at the punch-out"
    );
}

#[test]
fn a_loop_wrap_finalizes_the_pass_and_the_next_one_gets_the_next_id() {
    let mut rig = Rig::new();
    rig.load(armed(CaptureSpec::recording(
        [0],
        vec![TakeId(1), TakeId(2)],
    )));
    rig.engine.set_playing(true);

    // First pass.
    rig.dc_blocks(2, 0.25);
    // The wrap: a loop is a seek back to the top, and a take must not span one
    // — a single buffer holding two passes would be at the wrong place on the
    // timeline for both of them.
    rig.engine.seek(0);
    // Second pass, a different level so the two are distinguishable.
    rig.dc_blocks(3, 0.75);
    rig.engine.set_playing(false);

    let mut takes = [rig.take(), rig.take()];
    takes.sort_by_key(|t| t.id.0);
    assert_eq!(takes[0].id, TakeId(1));
    assert_eq!(takes[0].frames, 128);
    assert!(takes[0].source.channel(0).iter().all(|&s| s == 0.25));
    assert_eq!(
        takes[1].id,
        TakeId(2),
        "the next pass takes the next id, with no gap"
    );
    assert_eq!(takes[1].frames, 192);
    assert!(takes[1].source.channel(0).iter().all(|&s| s == 0.75));
}

#[test]
fn passes_stop_when_the_supply_of_take_ids_runs_out() {
    let mut rig = Rig::new();
    rig.load(armed(CaptureSpec::recording([0], vec![TakeId(1)])));
    rig.engine.set_playing(true);

    rig.dc_blocks(2, 0.5);
    rig.engine.seek(0); // ends take 1; there is no take 2
    rig.dc_blocks(2, 0.5);
    rig.engine.set_playing(false);

    let first = rig.take();
    assert_eq!(first.id, TakeId(1));
    // The engine never invents an identity — a take id is the name a recording
    // will be filed under, and the audio thread has no business choosing one.
    rig.no_take();
}

#[test]
fn an_offline_bounce_records_nothing() {
    let mut rig = Rig::new();
    rig.load(armed(CaptureSpec::recording([0], vec![TakeId(1)])));

    let (mut l, mut r) = (Vec::new(), Vec::new());
    rig.engine.render_offline(0, 512, &mut l, &mut r);
    assert_eq!(l.len(), 512);
    rig.no_take();
}

// ---------------------------------------------------------------------------
// Recording through a graph edit
// ---------------------------------------------------------------------------

#[test]
fn an_unrelated_recompile_does_not_split_the_recording() {
    let mut rig = Rig::new();
    let cap = || CaptureSpec::recording([0], vec![TakeId(1)]);
    rig.load(armed(cap()));
    rig.engine.set_playing(true);
    rig.dc_blocks(2, 0.5);

    // Same take id, different fader — the sort of edit that happens constantly
    // while someone is recording.
    let edited = ProgramBuilder::new(2)
        .node(NodeSpec::new(NodeId(1)).capture(cap()).gain_db(-6.0))
        .master(flat_master())
        .build()
        .unwrap();
    let cells = Cells::for_program(&edited, &rig.cfg, |_| true, |_| None);
    rig.handle
        .publish(ProgramUpdate {
            program: edited,
            cells,
        })
        .ok()
        .unwrap();

    rig.dc_blocks(2, 0.5);
    rig.engine.set_playing(false);

    let take = rig.take();
    assert_eq!(take.frames, 256, "one take across the edit, not two");
    rig.no_take();
}

/// The slot is an index into a list the *plan* owns, so a session that rebuilds
/// its list — queueing more passes ahead, say — can leave the index pointing at
/// a different entry than the one being written.
///
/// What decides continuity is the take's **identity**, not its position: still
/// in the list means the plan knows this pass, so it carries on from wherever
/// it now sits. Following the index instead would split a recording every time
/// the session queued another take id.
#[test]
fn a_take_that_moves_within_the_plans_list_is_followed_rather_than_restarted() {
    let mut rig = Rig::new();
    rig.load(armed(CaptureSpec::recording([0], vec![TakeId(1)])));
    rig.engine.set_playing(true);
    rig.dc_blocks(2, 0.5);

    // The running take is now at index 1, not 0.
    let requeued = ProgramBuilder::new(2)
        .node(NodeSpec::new(NodeId(1)).capture(CaptureSpec::recording(
            [0],
            vec![TakeId(5), TakeId(1), TakeId(6)],
        )))
        .master(flat_master())
        .build()
        .unwrap();
    let cells = Cells::for_program(&requeued, &rig.cfg, |_| true, |_| None);
    rig.handle
        .publish(ProgramUpdate {
            program: requeued,
            cells,
        })
        .ok()
        .unwrap();

    rig.dc_blocks(2, 0.5);
    rig.engine.set_playing(false);

    let take = rig.take();
    assert_eq!(take.id, TakeId(1));
    assert_eq!(take.frames, 256, "one unbroken pass across the requeue");
    rig.no_take();
}

#[test]
fn naming_a_different_take_ends_the_running_one_and_starts_the_new_one() {
    let mut rig = Rig::new();
    rig.load(armed(CaptureSpec::recording([0], vec![TakeId(1)])));
    rig.engine.set_playing(true);
    rig.dc_blocks(2, 0.25);

    // A deliberate change of take, as distinct from an incidental recompile:
    // the id the plan names no longer matches the one running.
    let switched = ProgramBuilder::new(2)
        .node(NodeSpec::new(NodeId(1)).capture(CaptureSpec::recording([0], vec![TakeId(9)])))
        .master(flat_master())
        .build()
        .unwrap();
    let cells = Cells::for_program(&switched, &rig.cfg, |_| true, |_| None);
    rig.handle
        .publish(ProgramUpdate {
            program: switched,
            cells,
        })
        .ok()
        .unwrap();

    rig.dc_blocks(2, 0.75);
    rig.engine.set_playing(false);

    let mut takes = [rig.take(), rig.take()];
    takes.sort_by_key(|t| t.id.0);
    assert_eq!(takes[0].id, TakeId(1));
    assert_eq!(takes[0].frames, 128);
    assert_eq!(takes[1].id, TakeId(9));
    assert_eq!(takes[1].frames, 128);
}

#[test]
fn disarming_a_node_closes_its_take() {
    let mut rig = Rig::new();
    rig.load(armed(CaptureSpec::recording([0], vec![TakeId(1)])));
    rig.engine.set_playing(true);
    rig.dc_blocks(3, 0.5);

    let disarmed = ProgramBuilder::new(2)
        .node(NodeSpec::new(NodeId(1)))
        .master(flat_master())
        .build()
        .unwrap();
    let cells = Cells::for_program(&disarmed, &rig.cfg, |_| true, |_| None);
    rig.handle
        .publish(ProgramUpdate {
            program: disarmed,
            cells,
        })
        .ok()
        .unwrap();
    rig.dc_blocks(2, 0.5);

    let take = rig.take();
    assert_eq!(take.frames, 192, "the pass ends where the arming did");
}

/// Deleting the track you are recording onto is not a normal thing to do, but
/// it is a reachable one. The cell is retired by the swap; if the take went
/// with it, the audio already captured would be stranded in the capture
/// worker's assembly buffer, waiting for an `end_take` that can never come.
#[test]
fn removing_the_node_mid_take_still_files_what_it_recorded() {
    let mut rig = Rig::new();
    rig.load(armed(CaptureSpec::recording([0], vec![TakeId(1)])));
    rig.engine.set_playing(true);
    rig.dc_blocks(3, 0.5);

    let gone = ProgramBuilder::new(2)
        .master(flat_master())
        .build()
        .unwrap();
    let cells = Cells::for_program(&gone, &rig.cfg, |_| true, |_| None);
    rig.handle
        .publish(ProgramUpdate {
            program: gone,
            cells,
        })
        .ok()
        .unwrap();
    rig.dc_blocks(1, 0.5);

    let take = rig.take();
    assert_eq!(take.node, NodeId(1));
    assert_eq!(
        take.frames, 192,
        "everything captured before the node went away"
    );
}

// ---------------------------------------------------------------------------
// Two nodes at once
// ---------------------------------------------------------------------------

#[test]
fn two_armed_nodes_record_their_own_channels_into_their_own_takes() {
    let mut rig = Rig::new();
    let program = ProgramBuilder::new(1)
        .node(NodeSpec::new(NodeId(1)).capture(CaptureSpec::recording([0], vec![TakeId(1)])))
        .node(NodeSpec::new(NodeId(2)).capture(CaptureSpec::recording([1], vec![TakeId(2)])))
        .master(flat_master())
        .build()
        .unwrap();
    rig.load(program);
    rig.engine.set_playing(true);

    let input: Vec<f32> = (0..64).flat_map(|_| [0.25, 0.75]).collect();
    for _ in 0..2 {
        rig.block(&input, 2);
    }
    rig.engine.set_playing(false);

    let mut takes = [rig.take(), rig.take()];
    takes.sort_by_key(|t| t.id.0);
    assert_eq!(takes[0].node, NodeId(1));
    assert!(takes[0].source.channel(0).iter().all(|&s| s == 0.25));
    assert_eq!(takes[1].node, NodeId(2));
    assert!(takes[1].source.channel(0).iter().all(|&s| s == 0.75));
}
