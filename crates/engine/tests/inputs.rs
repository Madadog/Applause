//! **The inputs themselves, and hearing them**: every channel the device hands
//! over measured for whoever is looking, and a track monitored the way a tape
//! machine monitors.

use applause_engine_shared as _;

use std::sync::Arc;

use applause_engine::*;

const BLOCK: usize = 64;

struct Rig {
    cfg: Config,
    engine: Engine,
    handle: EngineHandle,
    _worker: DisposalWorker,
}

impl Rig {
    fn wide(channels: usize) -> Self {
        let cfg = Config {
            max_in_channels: channels,
            ..Config::default()
        };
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

    /// `frames` of the same level on every one of `channels`.
    fn block(&mut self, level: f32, channels: usize, frames: usize) -> Vec<f32> {
        self.engine.write_input(&vec![level; frames * channels], channels);
        let (mut l, mut r) = (vec![0.0; frames], vec![0.0; frames]);
        self.engine.render(&mut l, &mut r);
        l
    }
}

fn track(capture: CaptureSpec) -> Arc<Program> {
    // A clip of 1.0 over the first second: what is "on the tape".
    let tape = ClipSpec::new(Source::mono(vec![1.0; 48_000]), 0, 48_000);
    ProgramBuilder::new(1)
        .node(NodeSpec::new(NodeId(1)).clip(tape).capture(capture))
        .master(MasterPlan {
            pan_law: PanLaw::ZeroDb,
            ..MasterPlan::default()
        })
        .build()
        .unwrap()
}

#[test]
fn every_input_is_measured_while_somebody_watches_and_none_while_nobody_does() {
    for channels in [1usize, 2, 3, 18, 64] {
        let mut rig = Rig::wide(channels);
        let shared = Arc::clone(rig.engine.shared());
        // Channel `c` carries a level of its own.
        let frame: Vec<f32> = (0..channels).map(|c| (c + 1) as f32 / 100.0).collect();
        let input: Vec<f32> = (0..BLOCK).flat_map(|_| frame.clone()).collect();

        rig.engine.write_input(&input, channels);
        assert!(
            shared.take_inputs().iter().all(|&(p, r)| p == 0.0 && r == 0.0),
            "nobody asked"
        );

        shared.watch_inputs(true);
        for _ in 0..4 {
            rig.engine.write_input(&input, channels);
        }
        let seen = shared.take_inputs();
        assert_eq!(seen.len(), channels);
        for (c, &(peak, rms)) in seen.iter().enumerate() {
            assert_eq!(peak, frame[c], "channel {c} of {channels}");
            assert!(rms > 0.0 && rms <= peak, "channel {c}: rms {rms}");
        }
        assert!(shared.take_inputs().iter().all(|&(p, _)| p == 0.0), "reading clears a peak");
    }
}

#[test]
fn a_device_wider_than_can_be_metered_is_metered_as_far_as_that_goes() {
    let mut rig = Rig::wide(80);
    let shared = Arc::clone(rig.engine.shared());
    shared.watch_inputs(true);
    rig.engine.write_input(&vec![0.5; 80 * BLOCK], 80);
    assert_eq!(shared.take_inputs().len(), MAX_INPUTS);
    // And one with none at all, or a block of nothing.
    let mut rig = Rig::wide(0);
    rig.engine.shared().watch_inputs(true);
    rig.engine.write_input(&[], 0);
    rig.engine.write_input(&[], 2);
    assert!(rig.engine.shared().take_inputs().is_empty());
}

#[test]
fn an_input_that_is_not_a_number_does_not_stay_in_the_meter() {
    let mut rig = Rig::wide(1);
    let shared = Arc::clone(rig.engine.shared());
    shared.watch_inputs(true);
    rig.engine.write_input(&[f32::NAN; BLOCK], 1);
    rig.engine.write_input(&[0.25; BLOCK], 1);
    let (_, rms) = shared.take_inputs()[0];
    assert!(rms.is_finite() && rms > 0.0, "{rms}");
}

/// Stopped, a tape machine plays what is at its input.
#[test]
fn a_taped_track_is_its_input_while_the_song_stands_still() {
    let mut rig = Rig::wide(1);
    rig.load(track(CaptureSpec::armed([0]).tape(true)));
    for _ in 0..40 {
        rig.block(0.5, 1, BLOCK);
    }
    let l = rig.block(0.5, 1, BLOCK);
    assert!((l[BLOCK - 1] - 0.5).abs() < 1e-3, "{}", l[BLOCK - 1]);
}

/// Rolling and not recording, it plays the tape, and the input is not on top.
#[test]
fn a_taped_track_is_what_is_on_it_while_the_song_rolls_unrecorded() {
    let mut rig = Rig::wide(1);
    rig.load(track(CaptureSpec::armed([0]).tape(true)));
    for _ in 0..40 {
        rig.block(0.0, 1, BLOCK);
    }
    rig.engine.set_playing(true);
    let l = rig.block(0.5, 1, BLOCK);
    assert!((l[BLOCK - 1] - 1.0).abs() < 1e-3, "the clip alone, got {}", l[BLOCK - 1]);

    // The other way of monitoring has both, as it always had.
    let mut rig = Rig::wide(1);
    rig.load(track(CaptureSpec::armed([0])));
    for _ in 0..40 {
        rig.block(0.0, 1, BLOCK);
    }
    rig.engine.set_playing(true);
    let l = rig.block(0.5, 1, BLOCK);
    assert!((l[BLOCK - 1] - 1.5).abs() < 1e-3, "{}", l[BLOCK - 1]);
}

/// Recording, it plays the input, from the sample the punch begins on to the
/// one it ends on, whatever the block is.
#[test]
fn a_taped_track_changes_over_on_the_sample_the_punch_does() {
    for frames in [1usize, 7, 64, 100, 256] {
        let mut rig = Rig::wide(1);
        let spec = CaptureSpec::recording([0], vec![TakeId(1), TakeId(2)])
            .tape(true)
            .punch(1_000, 1_300);
        rig.load(track(spec));
        for _ in 0..(40 * BLOCK).div_ceil(frames) {
            rig.block(0.0, 1, frames);
        }
        rig.engine.set_playing(true);
        let mut heard = Vec::new();
        while heard.len() < 2_000 {
            heard.extend(rig.block(0.25, 1, frames));
        }
        for (at, &x) in heard.iter().enumerate().take(2_000) {
            let want = if (1_000..1_300).contains(&at) { 0.25 } else { 1.0 };
            assert!((x - want).abs() < 1e-3, "block {frames}, sample {at}: {x}");
        }
    }
}

/// What is recorded as a layer is played to what is there, so both are heard,
/// and the input only while it records.
#[test]
fn a_taped_track_recording_over_what_is_on_it_plays_both() {
    let mut rig = Rig::wide(1);
    let spec = CaptureSpec::recording([0], vec![TakeId(1)]);
    rig.load(track(spec.tape(true).over(true).punch(1_000, 1_300)));
    for _ in 0..40 {
        rig.block(0.0, 1, BLOCK);
    }
    rig.engine.set_playing(true);
    let heard: Vec<f32> = (0..30).flat_map(|_| rig.block(0.25, 1, BLOCK)).collect();
    for (at, &x) in heard.iter().enumerate() {
        let want = if (1_000..1_300).contains(&at) { 1.25 } else { 1.0 };
        assert!((x - want).abs() < 1e-3, "sample {at}: {x}");
    }
}

/// With Record switched off the song rolls unrecorded, take numbers or not.
#[test]
fn a_taped_track_with_record_off_plays_the_tape() {
    let mut rig = Rig::wide(1);
    rig.load(track(
        CaptureSpec::recording([0], vec![TakeId(1), TakeId(2)]).tape(true),
    ));
    rig.handle.control(Control::Record(false));
    for _ in 0..40 {
        rig.block(0.0, 1, BLOCK);
    }
    rig.engine.set_playing(true);
    let l = rig.block(0.25, 1, BLOCK);
    assert!((l[BLOCK - 1] - 1.0).abs() < 1e-3, "{}", l[BLOCK - 1]);
}
