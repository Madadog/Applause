//! **The session with the engine on another thread.**
//!
//! `tests/session.rs` drives the assembled DAW with the session holding its own
//! engine, which is the bounce/CLI/test shape. These drive the *live* shape: the
//! engine is being rendered by somebody else, on another thread, and everything
//! the session does has to reach it over the two wires.
//!
//! The stand-in for the soundcard is a thread that takes the engine from the
//! [`EngineCell`] and renders, exactly as the real callback does. That is not a
//! mock of the interesting part — it *is* the interesting part, and it means
//! these run on a machine with no audio device, which CI is.
//!
//! The one test that opens real hardware is `#[ignore]`d, because a build
//! machine with no soundcard must not fail for it.

use applause_session_shared as _;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use applause_engine::Config;
use applause_model::clip::ClipCommand;
use applause_model::ids::{ClipId, NoteId, ProcessorId, TrackId};
use applause_model::note::NoteCommand;
use applause_model::plugin::{PluginCommand, PluginRef, PluginSlot};
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::{Command, TransientCommand};
use applause_plugin::BuiltinId;
use applause_session::{DeviceRequest, EngineCell, InputRequest, Session};
use applause_time::MusicalTime;

const BLOCK: usize = 64;

/// A session holding one MIDI track with a synth and a long note, so there is
/// something to hear for as long as a test needs to watch.
fn one_note() -> Session {
    let mut session = Session::new(Config::default());
    session.edit_all([
        Command::from(TrackCommand::Add {
            id: TrackId(1),
            kind: TrackKind::Midi,
            name: "synth".into(),
        }),
        PluginCommand::Insert {
            track: TrackId(1),
            slot: PluginSlot::Instrument,
            id: ProcessorId(1),
            plugin: PluginRef::Builtin(BuiltinId::PolySynth),
        }
        .into(),
        ClipCommand::AddMidi {
            track: TrackId(1),
            clip: ClipId(10),
            start: MusicalTime::ZERO,
            len: MusicalTime::BEAT * 64,
        }
        .into(),
        NoteCommand::Add {
            track: TrackId(1),
            clip: ClipId(10),
            note: NoteId(11),
            pitch: 60,
            start: MusicalTime::ZERO,
            len: MusicalTime::BEAT * 64,
            velocity: 1.0,
        }
        .into(),
    ]);
    session
}

/// A stand-in for the device callback: a thread that takes the engine and
/// renders, and counts the blocks it could not get because the session was
/// holding it.
struct FakeDevice {
    stop: Arc<AtomicBool>,
    blocks: Arc<AtomicU64>,
    thread: Option<JoinHandle<()>>,
}

impl FakeDevice {
    /// Start rendering `cell` on its own thread. `input` is fed to the engine
    /// each block, as a capture stream's ring would.
    fn start(cell: Arc<EngineCell>, input: Option<Vec<f32>>) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let blocks = Arc::new(AtomicU64::new(0));
        let thread = {
            let (stop, blocks) = (Arc::clone(&stop), Arc::clone(&blocks));
            std::thread::spawn(move || {
                let (mut l, mut r) = ([0.0f32; BLOCK], [0.0f32; BLOCK]);
                while !stop.load(Ordering::Relaxed) {
                    // `try_take`, never `take` — the audio thread's rule. A
                    // block it cannot get is a block of silence, not a wait,
                    // and it is counted where the real callback counts it.
                    match cell.try_take() {
                        Some(mut engine) => {
                            if let Some(input) = &input {
                                engine.write_input(input, 1);
                            }
                            engine.render(&mut l, &mut r);
                            blocks.fetch_add(1, Ordering::Relaxed);
                            // **Released before the wait.** A callback holds the
                            // engine for the block it is rendering and not one
                            // instant longer; holding it across the gap to the
                            // next period would mean the session almost never
                            // gets it, and every edit would wait on a soundcard.
                            drop(engine);
                            // Roughly a block's worth of wall clock at 48 k, so
                            // this paces like a device rather than pinning a core.
                            std::thread::sleep(Duration::from_micros(500));
                        }
                        None => {
                            cell.shared().note_freewheel();
                            std::thread::yield_now();
                        }
                    }
                }
            })
        };
        Self {
            stop,
            blocks,
            thread: Some(thread),
        }
    }

    fn blocks(&self) -> u64 {
        self.blocks.load(Ordering::Relaxed)
    }

    /// Wait until `f` is true, or give up. Returns whether it happened.
    fn until(&self, mut f: impl FnMut() -> bool) -> bool {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if f() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        false
    }
}

impl Drop for FakeDevice {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

// ---------------------------------------------------------------------------

/// Transport reaches an engine the session no longer holds: nothing here can
/// call `set_playing`, so if the ring didn't carry the command the transport
/// would never start.
#[test]
fn transport_reaches_an_engine_on_another_thread() {
    let mut session = one_note();
    let device = FakeDevice::start(session.cell(), None);
    assert!(
        device.until(|| device.blocks() > 4),
        "the device thread is rendering"
    );

    session.transport(TransientCommand::Play);
    assert!(
        device.until(|| session.health().generation > 0 && session.engine_playhead() > 0),
        "play crossed the ring and the transport rolled"
    );

    let rolled = session.engine_playhead();
    assert!(rolled > 0, "the transport really moved");
    session.transport(TransientCommand::Stop);
    assert!(
        device.until(|| !session.engine_playing()),
        "and stop crossed it too"
    );

    // A stop is now *two* messages — `Play(false)`, then the `Locate` that
    // `OnStop::ReturnToPlayStart` asks for — so this also proves the second one
    // crossed the ring. This pass began at zero, which is where it returns to.
    assert!(
        device.until(|| session.engine_playhead() == 0),
        "the stop returned to where the pass began"
    );
    let stopped = session.engine_playhead();
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(session.engine_playhead(), stopped, "and stayed stopped");
}

/// The model's playhead follows the audio thread's, through `poll`.
///
/// With a device open nothing else pulls the session forward: there is no
/// `render` call to hang the follow-up off, so a client that never polls has a
/// playhead frozen at zero while the music plays.
#[test]
fn polling_moves_the_model_playhead() {
    let mut session = one_note();
    let device = FakeDevice::start(session.cell(), None);
    session.transport(TransientCommand::Play);

    assert!(
        device.until(|| session.engine_playhead() > 48_000),
        "half a second of audio"
    );
    assert_eq!(
        session.transient().playhead,
        MusicalTime::ZERO,
        "not without being asked"
    );
    session.poll();
    assert!(
        session.transient().playhead > MusicalTime::ZERO,
        "and now it has caught up"
    );
}

/// Meters come back from the device thread.
#[test]
fn meters_come_back_from_the_device_thread() {
    let mut session = one_note();
    let device = FakeDevice::start(session.cell(), None);
    session.transport(TransientCommand::Play);

    let heard = device.until(|| session.peak(TrackId(1)) > 0.01);
    assert!(
        heard,
        "the track's meter moved without the session ever touching the engine"
    );
}

#[test]
fn a_meter_reading_has_both_channels_an_average_and_the_master() {
    // What the mixer draws: per channel, the peak and the 300 ms RMS under it,
    // for every track and for the master after its fader.
    let mut session = one_note();
    let device = FakeDevice::start(session.cell(), None);
    session.transport(TransientCommand::Play);

    let mut seen = None;
    let heard = device.until(|| {
        // Not every read: the RMS needs a moment to rise.
        std::thread::sleep(Duration::from_millis(5));
        let levels = session.meters();
        let master = session.master_level();
        match levels.iter().find(|l| l.track == TrackId(1)) {
            Some(l) if l.out.rms[0] > 0.01 && master.max_peak() > 0.01 => {
                seen = Some((*l, master));
                true
            }
            _ => false,
        }
    });
    assert!(heard, "no level came back");
    let (track, master) = seen.unwrap();
    assert_eq!(track.out.channels, 2);
    assert!(track.out.rms[1] > 0.0, "the right channel is measured too");
    assert_eq!(track.input.channels, 0, "nothing is capturing");
    assert_eq!(master.channels, 2);
}

#[test]
fn an_armed_tracks_input_is_metered_on_the_channels_it_records() {
    // A mono input meters as one channel. And it comes back from `meters()`
    // itself: a second read through `input_peak`, after `meters()` has
    // cleared it, would show armed strips silent.
    let mut session = Session::new(Config::default());
    session.edit(TrackCommand::Add {
        id: TrackId(1),
        kind: TrackKind::Audio,
        name: "vox".into(),
    });
    session.edit(TrackCommand::SetArm {
        id: TrackId(1),
        arm: true,
    });
    session.set_inputs(vec![0]);
    let device = FakeDevice::start(session.cell(), Some(vec![0.5; BLOCK]));
    let mut input = None;
    let heard = device.until(|| {
        std::thread::sleep(Duration::from_millis(2));
        input = session
            .meters()
            .into_iter()
            .find(|l| l.track == TrackId(1) && l.input.max_peak() > 0.4)
            .map(|l| l.input);
        input.is_some()
    });
    assert!(
        heard,
        "an armed input with the transport stopped is metered"
    );
    let input = input.unwrap();
    assert_eq!(input.channels, 1, "one microphone, one column");
    assert!((input.peak[0] - 0.5).abs() < 1e-4);
}

/// An edit lands on a running engine, and the session can tell that it has.
///
/// The generation coming back is the only synchronisation there is once the
/// engine is on the other side of a callback — "has my change been heard yet?"
/// has no other answer.
#[test]
fn an_edit_lands_while_the_device_is_playing() {
    let mut session = one_note();
    let device = FakeDevice::start(session.cell(), None);
    session.transport(TransientCommand::Play);
    assert!(device.until(|| session.health().generation > 0));

    let before = session.health().generation;
    session.edit(TrackCommand::SetGain {
        id: TrackId(1),
        db: -60.0,
    });
    assert!(
        device.until(|| session.health().generation > before),
        "the edit reached the engine"
    );
    assert!(
        device.until(|| {
            session.peak(TrackId(1));
            std::thread::sleep(Duration::from_millis(30));
            session.peak(TrackId(1)) < 0.01
        }),
        "and it is what is being played"
    );
}

/// A bounce takes the engine back, and the device goes quiet while it runs.
///
/// Freewheeling is not a mode here — it is what a device does when the session
/// is holding the engine. The count is how anyone finds out that the audio
/// stopping was deliberate.
#[test]
fn a_bounce_takes_the_engine_back_from_the_device() {
    let mut session = one_note();
    // Play before there is a device. A session that has not been told of one
    // (and this one has not: the device here is a thread of the test's)
    // hands a transport command to the engine itself, since nobody else
    // would, and holds the engine for as long as that takes; a device
    // already running that asked for it in that moment was refused, and that
    // was counted as the interruption this is about to say there has not
    // been: three times in 576 with the machine busy, as 48 copies of this
    // test at once and eight loops beside them make it.
    session.transport(TransientCommand::Play);
    let device = FakeDevice::start(session.cell(), None);
    assert!(device.until(|| device.blocks() > 8));
    assert_eq!(
        session.health().freewheels,
        0,
        "nothing has interrupted it yet"
    );

    let (l, r) = session.bounce(MusicalTime::ZERO, MusicalTime::BEAT * 8);
    assert_eq!(l.len(), r.len());
    assert!(
        l.iter().any(|s| s.abs() > 0.01),
        "the bounce rendered the project"
    );
    assert!(
        session.health().freewheels > 0,
        "and the device found the engine taken"
    );

    // And the device gets it back.
    let after = device.blocks();
    assert!(
        device.until(|| device.blocks() > after + 4),
        "playback resumed"
    );
}

/// Two bounces of one project match, even with a device thread interleaving
/// blocks against them.
///
/// A bounce is a function of the project, even with the engine shared. If it
/// weren't, "render the song" would depend on how far the transport happened
/// to have got.
#[test]
fn bouncing_under_a_running_device_is_still_deterministic() {
    let mut session = one_note();
    let device = FakeDevice::start(session.cell(), None);
    session.transport(TransientCommand::Play);
    assert!(device.until(|| device.blocks() > 8));

    let (first, _) = session.bounce(MusicalTime::ZERO, MusicalTime::BEAT);
    assert!(
        device.until(|| device.blocks() > 24),
        "let it play on in between"
    );
    let (second, _) = session.bounce(MusicalTime::ZERO, MusicalTime::BEAT);
    assert_eq!(first, second, "the same project, the same render");
}

/// A recording made while the device thread is driving is filed by the session.
///
/// The end-to-end: capture arrives on the audio thread, the take is assembled
/// off it, and `poll` puts it on the timeline as an ordinary undoable edit.
#[test]
fn a_take_captured_by_the_device_thread_reaches_the_timeline() {
    let mut session = Session::new(Config::default());
    session.edit(TrackCommand::Add {
        id: TrackId(1),
        kind: TrackKind::Audio,
        name: "vox".into(),
    });
    session.edit(TrackCommand::SetArm {
        id: TrackId(1),
        arm: true,
    });
    session.set_inputs(vec![0]);
    session.transport(TransientCommand::SetRecording { recording: true });

    let device = FakeDevice::start(session.cell(), Some(vec![0.5; BLOCK]));
    assert!(
        device.until(|| session.health().generation > 0),
        "armed before rolling"
    );
    session.transport(TransientCommand::Play);
    assert!(
        device.until(|| session.engine_playhead() > 12_000),
        "record a quarter-second"
    );
    session.transport(TransientCommand::Stop);

    let filed = device.until(|| {
        session.poll();
        !session.document().tracks[0].audio_clips.is_empty()
    });
    assert!(filed, "the pass landed on the timeline");
    let clip = &session.document().tracks[0].audio_clips[0];
    assert!(clip.len > MusicalTime::ZERO);
}

/// Closing the device leaves the session able to drive the engine itself again.
#[test]
fn the_session_can_take_the_engine_back_for_good() {
    let mut session = one_note();
    {
        let device = FakeDevice::start(session.cell(), None);
        session.transport(TransientCommand::Play);
        assert!(device.until(|| session.engine_playhead() > 4_000));
    }
    // The device thread is gone. The session is the driver again, and the
    // engine is exactly where it was left.
    let before = session.engine_playhead();
    let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
    for _ in 0..8 {
        session.render(&mut l, &mut r);
    }
    assert_eq!(session.engine_playhead(), before + 8 * BLOCK as u64);
    assert!(
        l.iter().any(|s| s.abs() > 0.001),
        "and it is still making sound"
    );
}

/// The engine can be replaced under a running device without stopping it.
///
/// This is what a sample-rate change is. Replacing the *cell* would leave the
/// callback holding one nothing else can reach — audio that keeps playing but
/// can never be edited again — so the swap happens inside it.
#[test]
fn a_new_engine_can_be_installed_under_a_running_device() {
    let cfg = Config::default();
    let (cell, _handle, _worker) = EngineCell::new(cfg);
    let shared = Arc::clone(cell.shared());
    let device = FakeDevice::start(Arc::clone(&cell), None);
    assert!(device.until(|| device.blocks() > 4));

    let (mut handle, _worker) = cell.install(Config {
        sample_rate: 96_000.0,
        ..cfg
    });
    let after = device.blocks();
    assert!(
        device.until(|| device.blocks() > after + 4),
        "the device kept rendering"
    );
    assert!(
        Arc::ptr_eq(&shared, cell.shared()),
        "and a display holding the readout is still holding the right one"
    );

    // Still holding it is not enough — the *new* engine has to be publishing
    // into it. An engine given a readout of its own leaves every meter and the
    // playhead frozen at whatever the old one last wrote, which looks exactly
    // like a transport that won't roll.
    handle.control(applause_engine::Control::Play(true));
    let moving = device.until(|| shared.playhead() > 0);
    assert!(
        moving,
        "the new engine publishes into the readout everyone already holds"
    );
}

/// Changing the sample rate rebuilds everything and the project still plays.
///
/// This is what opening a device that runs at a different rate does, reachable
/// without one. The failure it exists for is quiet and specific: rebuilding the
/// plugin park **and then** publishing does the reconcile twice, so the park
/// believes it handed over instances that went into a `Handover` nobody sent,
/// the real publish carries cells the new engine has never seen, and the track
/// is silent. Nothing about that reads as wrong except the silence.
#[test]
fn changing_the_sample_rate_keeps_the_project_playing() {
    let mut session = one_note();
    session.transport(TransientCommand::Play);
    let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
    for _ in 0..40 {
        session.render(&mut l, &mut r);
    }
    assert!(
        l.iter().any(|s| s.abs() > 0.001),
        "playing at the original rate"
    );
    assert_eq!(session.health().faults, 0);

    session.set_sample_rate(96_000);
    assert_eq!(session.config().sample_rate as u32, 96_000);
    session.transport(TransientCommand::Locate {
        at: MusicalTime::ZERO,
    });
    for _ in 0..40 {
        session.render(&mut l, &mut r);
    }
    assert!(
        l.iter().any(|s| s.abs() > 0.001),
        "and still playing at the new one"
    );
    assert_eq!(
        session.health().faults,
        0,
        "no cell was carried that the engine hasn't got"
    );

    // A beat is a beat: twice the rate is twice the samples.
    let (bounced, _) = session.bounce(MusicalTime::ZERO, MusicalTime::BEAT);
    assert_eq!(bounced.len(), 48_000, "one beat at 120 bpm and 96 kHz");
}

/// A MIDI input survives the engine being replaced under it.
///
/// The ring's consuming end went into the old engine and cannot be taken back
/// out of it, so the producer left behind is writing into nothing. Nothing
/// fails and nothing is reported — the keyboard simply stops working, which
/// looks exactly like a broken controller because everything else still plays.
/// The port path has the same hole and the same fix; this is the half a test
/// can reach without hardware.
#[test]
fn a_midi_input_survives_a_sample_rate_change() {
    use applause_session::RawMidi;

    let mut session = one_note();
    session.edit_all([Command::from(TrackCommand::SetArm {
        id: TrackId(1),
        arm: true,
    })]);
    let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);

    session.write_midi(RawMidi {
        frame: 0,
        data: [0x90, 60, 100],
        len: 3,
    });
    session.render(&mut l, &mut r);
    assert_eq!(
        session.health().midi_in,
        1,
        "the note never reached the engine"
    );

    session.set_sample_rate(96_000);
    // A new engine, so a new counter — and it has to render once before it has
    // published anything about itself. What matters is that it moves at all.
    session.render(&mut l, &mut r);
    assert_eq!(
        session.health().midi_in,
        0,
        "the new engine kept the old one's count"
    );

    session.write_midi(RawMidi {
        frame: 0,
        data: [0x90, 64, 100],
        len: 3,
    });
    session.render(&mut l, &mut r);
    assert_eq!(
        session.health().midi_in,
        1,
        "the input was left writing into a dropped engine"
    );
}

// ---------------------------------------------------------------------------
// Real hardware
// ---------------------------------------------------------------------------

/// Open an actual soundcard and play through it.
///
/// `#[ignore]`d: a build machine with no audio device would fail it, and the
/// thing it proves — that cpal, JACK, the period arithmetic and the parked
/// engine agree — cannot be proven without one. Run it with
/// `cargo test -p applause-session --test live -- --ignored --nocapture`.
#[test]
#[ignore = "needs an audio device"]
fn opens_a_real_device_and_plays() {
    let mut session = one_note();
    let device = session
        .open_device(DeviceRequest {
            period: Some(256),
            // Capture too, so the multichannel input path is exercised against
            // a real driver rather than only against a ring in a test.
            input: Some(InputRequest::default()),
            ..DeviceRequest::default()
        })
        .expect("an output device");
    println!(
        "output: {} @ {} Hz, period {:?}, input: {:?} x{}",
        device.output_name,
        device.sample_rate,
        device.period,
        device.input_name,
        device.input_channels
    );
    let rate = device.sample_rate;
    assert_eq!(
        session.config().sample_rate as u32,
        rate,
        "the session runs at the device's rate"
    );

    session.transport(TransientCommand::Play);
    std::thread::sleep(Duration::from_millis(500));
    session.poll();

    let health = session.health();
    println!("{health:?}  load {:.0}%", session.dsp_load() * 100.0);
    assert!(
        session.engine_playhead() > rate as u64 / 4,
        "half a second of audio went out"
    );
    assert!(session.peak(TrackId(1)) > 0.0, "and it was not silence");
    assert_eq!(health.control_dropped, 0);
    assert_eq!(health.faults, 0);

    session.close_device();
}

/// Record from an actual soundcard, and check what lands on the timeline.
///
/// `#[ignore]`d for the same reason as the test above. The fake-device version
/// (`a_take_captured_by_the_device_thread_reaches_the_timeline`) proves the
/// capture ring, the absorb and the comping policy against a thread this file
/// controls; this one proves the same path against a real driver's callback,
/// its own clock and whatever period it decided on — which is where the
/// arithmetic actually goes wrong.
///
/// It asserts a clip and not a level: the input may be connected to nothing, and
/// "silence was recorded" is a fact about the patchbay rather than about this
/// program. What must be true either way is that a pass produces a take, the
/// take becomes an audio clip on the armed track, and its length is roughly the
/// time the transport was rolling.
#[test]
#[ignore = "needs an audio device"]
fn records_from_a_real_device_onto_the_timeline() {
    let mut session = Session::new(Config::default());
    session.edit_all([
        Command::from(TrackCommand::Add {
            id: TrackId(1),
            kind: TrackKind::Audio,
            name: "in".into(),
        }),
        TrackCommand::SetArm {
            id: TrackId(1),
            arm: true,
        }
        .into(),
    ]);
    let device = session
        .open_device(DeviceRequest {
            period: Some(256),
            input: Some(InputRequest::default()),
            ..DeviceRequest::default()
        })
        .expect("an output device");
    println!(
        "recording from {:?} x{} @ {} Hz",
        device.input_name, device.input_channels, device.sample_rate
    );
    assert!(
        device.input_channels > 0,
        "no capture channels, so nothing to record"
    );
    let rate = device.sample_rate;
    session.set_inputs(vec![0]);

    session.transport(TransientCommand::SetRecording { recording: true });
    session.transport(TransientCommand::Play);
    std::thread::sleep(Duration::from_millis(600));
    session.transport(TransientCommand::Stop);
    session.transport(TransientCommand::SetRecording { recording: false });
    // Two polls: the first adopts the playhead and lets the engine hand the
    // finished take over, the second absorbs whatever arrived with it.
    session.poll();
    std::thread::sleep(Duration::from_millis(100));
    session.poll();

    let track = session
        .document()
        .track(TrackId(1))
        .expect("the armed track");
    assert_eq!(
        track.audio_clips.len(),
        1,
        "a pass over an empty track is one clip"
    );
    let clip = &track.audio_clips[0];
    let tempo = &session.document().tempo;
    let samples = tempo.ticks_to_samples(clip.start + clip.len, rate)
        - tempo.ticks_to_samples(clip.start, rate);
    let secs = samples as f64 / rate as f64;
    println!("recorded {:.2}s at {} — {:?}", secs, rate, session.health());
    assert!(
        (0.3..1.2).contains(&secs),
        "recorded {secs}s, which is not the half second we rolled"
    );

    let health = session.health();
    assert_eq!(health.takes_lost, 0, "a take went missing");
    assert_eq!(health.faults, 0);

    session.close_device();
}

// ---------------------------------------------------------------------------
// MIDI in
// ---------------------------------------------------------------------------

#[test]
fn a_port_that_is_not_there_is_refused_rather_than_half_opened() {
    // Not `#[ignore]`d: it needs no hardware, and the state it checks is the one
    // an error path is most likely to leave behind — a session that reports a
    // port open because it assigned the field before the connection failed.
    let mut session = Session::new(Config::default());
    assert!(session.midi_port().is_none());
    assert!(session.open_midi_port("no such keyboard").is_err());
    assert!(
        session.midi_port().is_none(),
        "a failed open left a port behind"
    );

    // Closing what was never opened is not an error — the same rule the device
    // and the plugin editors follow.
    session.close_midi_port();
    assert!(session.midi_port().is_none());
}

/// Play into the session through a real ALSA sequencer, and hear it come out.
///
/// `#[ignore]`d like its neighbours above: it needs a MIDI port. It uses
/// **Midi Through**, the kernel's loopback, so it needs no keyboard plugged in —
/// what it proves is the part no in-process test can, which is that `midir`'s
/// callback thread, the ring, the engine's per-block drain and the instrument
/// are one working chain rather than four things that each pass their own test.
#[test]
#[ignore = "needs a MIDI port"]
fn a_note_played_on_a_real_port_reaches_the_instrument() {
    use midir::{MidiOutput, MidiOutputConnection};

    let ports = applause_session::midi_ports();
    println!("MIDI in: {ports:?}");
    let Some(port) = ports.iter().find(|p| p.contains("Midi Through")) else {
        panic!("no loopback port to play into; ports were {ports:?}");
    };

    let mut session = one_note();
    // Armed: arming is the routing, so a track that is not armed hears nothing
    // however well the port works.
    session.edit_all([TrackCommand::SetArm {
        id: TrackId(1),
        arm: true,
    }
    .into()]);
    let opened = session.open_midi_port(port).expect("the loopback port");
    println!("opened {opened:?}");

    // The sending half. `midir` again, but the *other* direction and a separate
    // client, so what is being tested is the sequencer between them.
    let out = MidiOutput::new("applause-test-out").expect("an ALSA client");
    let dest = out
        .ports()
        .into_iter()
        .find(|p| {
            out.port_name(p)
                .map(|n| n.contains("Midi Through"))
                .unwrap_or(false)
        })
        .expect("the loopback port, as a destination");
    let mut conn: MidiOutputConnection = out.connect(&dest, "applause-test").expect("connect");

    // Render in the background while the note is sent, because the drain
    // happens per block and a session that never renders never drains.
    conn.send(&[0x90, 60, 100]).expect("note on");
    let (mut l, mut r) = ([0.0f32; 64], [0.0f32; 64]);
    let mut heard = 0;
    for _ in 0..200 {
        session.render(&mut l, &mut r);
        heard = session.health().midi_in;
        if heard > 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    conn.send(&[0x80, 60, 0]).expect("note off");
    for _ in 0..20 {
        session.render(&mut l, &mut r);
    }

    assert!(heard > 0, "nothing arrived from the loopback port");
    println!("{} message(s) decoded", session.health().midi_in);
    // And it was audible: the synth is on the armed track, so a held note is a
    // signal in the master even with the transport stopped.
    let peak = l.iter().chain(r.iter()).fold(0.0f32, |m, s| m.max(s.abs()));
    assert!(peak > 0.0, "the note was decoded but nothing sounded");

    // There is one MIDI input, so writing a message by hand takes it over — and
    // says so. Without the handover the session goes on reporting a port that
    // has been silently disconnected from the engine, which is the "a failed
    // open still reports a port" bug wearing a different hat.
    session.write_midi(applause_session::RawMidi {
        frame: 0,
        data: [0x90, 62, 100],
        len: 3,
    });
    assert!(
        session.midi_port().is_none(),
        "a port is still reported open after write_midi"
    );

    session.close_midi_port();
    assert!(session.midi_port().is_none());
}

/// Two ports open at once, both reaching the instrument, and one closed without
/// the other. `#[ignore]`d with its neighbours: it needs Midi Through and one
/// more MIDI input of any kind (nothing need be played on the second).
#[test]
#[ignore = "needs two MIDI ports"]
fn two_ports_play_together_and_close_apart() {
    use midir::MidiOutput;

    let ports = applause_session::midi_ports();
    let through = ports
        .iter()
        .find(|p| p.contains("Midi Through"))
        .expect("the loopback port")
        .clone();
    let other = ports
        .iter()
        .find(|p| !p.contains("Midi Through"))
        .unwrap_or_else(|| panic!("a second port besides the loopback; ports were {ports:?}"))
        .clone();

    let mut session = one_note();
    session.edit_all([TrackCommand::SetArm {
        id: TrackId(1),
        arm: true,
    }
    .into()]);
    session.open_midi_port(&other).expect("the other port");
    session.open_midi_port(&through).expect("the loopback port");
    // Asking again opens nothing twice.
    session
        .open_midi_port(&through)
        .expect("still the loopback port");
    assert_eq!(
        session.midi_ports_open(),
        vec![other.clone(), through.clone()]
    );

    // A note into the loopback still arrives with the other port open beside
    // it, through the shared ring.
    let out = MidiOutput::new("applause-test-out").expect("an ALSA client");
    let dest = out
        .ports()
        .into_iter()
        .find(|p| {
            out.port_name(p)
                .map(|n| n.contains("Midi Through"))
                .unwrap_or(false)
        })
        .expect("the loopback port, as a destination");
    let mut conn = out.connect(&dest, "applause-test").expect("connect");
    conn.send(&[0x90, 60, 100]).expect("note on");
    let (mut l, mut r) = ([0.0f32; 64], [0.0f32; 64]);
    let mut heard = 0;
    for _ in 0..200 {
        session.render(&mut l, &mut r);
        heard = session.health().midi_in;
        if heard > 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    conn.send(&[0x80, 60, 0]).expect("note off");
    assert!(
        heard > 0,
        "nothing arrived from the loopback beside another port"
    );

    session.close_midi_port_named(&through);
    assert_eq!(session.midi_ports_open(), vec![other.clone()]);
    session.close_midi_port();
    assert!(session.midi_ports_open().is_empty());
}

/// The same note, but with a **device open** — which is how a frontend runs.
///
/// The difference matters: with a device, the engine is rendered by the audio
/// callback rather than by this thread, so everything about the live-MIDI path
/// happens somewhere the test cannot step through. It is the configuration the
/// app is actually in, and therefore the one worth asserting.
#[test]
#[ignore = "needs a MIDI port and an audio device"]
fn a_note_played_while_a_device_is_open_still_sounds() {
    use midir::MidiOutput;

    let mut session = one_note();
    session.edit_all([TrackCommand::SetArm {
        id: TrackId(1),
        arm: true,
    }
    .into()]);
    session
        .open_device(DeviceRequest {
            period: Some(256),
            input: Some(InputRequest::default()),
            ..DeviceRequest::default()
        })
        .expect("an output device");

    let ports = applause_session::midi_ports();
    let port = ports
        .iter()
        .find(|p| p.contains("Midi Through"))
        .expect("a loopback port");
    session.open_midi_port(port).expect("the loopback port");

    let out = MidiOutput::new("applause-test-out").expect("an ALSA client");
    let dest = out
        .ports()
        .into_iter()
        .find(|p| {
            out.port_name(p)
                .map(|n| n.contains("Midi Through"))
                .unwrap_or(false)
        })
        .expect("the loopback port, as a destination");
    let mut conn = out.connect(&dest, "applause-test").expect("connect");

    conn.send(&[0x90, 60, 100]).expect("note on");
    let mut peak = 0.0f32;
    for _ in 0..100 {
        std::thread::sleep(Duration::from_millis(10));
        session.poll();
        peak = peak.max(session.peak(TrackId(1)));
        if peak > 0.0 {
            break;
        }
    }
    conn.send(&[0x80, 60, 0]).expect("note off");

    println!("{:?}  peak {peak}", session.health());
    assert!(session.health().midi_in > 0, "the port delivered nothing");
    assert!(
        peak > 0.0,
        "the note was decoded but the track never sounded"
    );
    session.close_device();
}

/// Record a real port's notes onto the timeline.
///
/// `#[ignore]`d for the same reason as its neighbours. What it adds over the
/// headless recording tests (`tests/session.rs`, which write MIDI by hand) is
/// the only part they cannot reach: that the messages arriving on `midir`'s own
/// thread are stamped against the *transport's* position rather than against
/// whenever the session happened to notice them.
#[test]
#[ignore = "needs a MIDI port"]
fn a_performance_on_a_real_port_lands_on_the_timeline() {
    use midir::MidiOutput;

    let ports = applause_session::midi_ports();
    let port = ports
        .iter()
        .find(|p| p.contains("Midi Through"))
        .expect("a loopback port");

    let mut session = one_note();
    session.edit_all([Command::from(TrackCommand::SetArm {
        id: TrackId(1),
        arm: true,
    })]);
    // Off the existing clip, so what lands is unambiguously the new pass.
    session.transport(TransientCommand::Locate {
        at: MusicalTime::BEAT * 8,
    });
    session.open_midi_port(port).expect("the loopback port");

    let out = MidiOutput::new("applause-test-out").expect("an ALSA client");
    let dest = out
        .ports()
        .into_iter()
        .find(|p| {
            out.port_name(p)
                .map(|n| n.contains("Midi Through"))
                .unwrap_or(false)
        })
        .expect("the loopback port, as a destination");
    let mut conn = out.connect(&dest, "applause-test").expect("connect");

    session.transport(TransientCommand::SetRecording { recording: true });
    let (mut l, mut r) = ([0.0f32; 64], [0.0f32; 64]);
    for _ in 0..8 {
        session.render(&mut l, &mut r);
    }
    session.transport(TransientCommand::Play);

    conn.send(&[0x90, 67, 100]).expect("note on");
    for _ in 0..200 {
        session.render(&mut l, &mut r);
        if session.health().midi_in > 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    // A hand on the wheel while the note is held — through the same real port,
    // so the controller half of a performance is proved on hardware too and not
    // only through `write_midi`.
    for v in [20u8, 60, 100] {
        conn.send(&[0xB0, 1, v]).expect("mod wheel");
        for _ in 0..30 {
            session.render(&mut l, &mut r);
        }
    }
    conn.send(&[0x80, 67, 0]).expect("note off");
    for _ in 0..200 {
        session.render(&mut l, &mut r);
    }
    session.transport(TransientCommand::Stop);
    session.absorb_takes();

    let wheel = session.document().tracks[0]
        .lanes
        .iter()
        .find(|l| {
            l.target == applause_model::automation::AutomationTarget::MidiCc { controller: 1 }
        })
        .expect("the mod wheel was played and not recorded");
    assert!(
        !wheel.clips.is_empty(),
        "the wheel's pass wrote no automation clip"
    );

    let recorded = session
        .document()
        .tracks
        .iter()
        .find(|t| t.id == TrackId(1))
        .and_then(|t| t.clips.iter().find(|c| c.start >= MusicalTime::BEAT * 8))
        .cloned();
    println!("{:?}", session.health());
    let recorded = recorded.expect("the performance landed as a clip");
    assert_eq!(
        recorded.notes.len(),
        1,
        "one note played, one note recorded"
    );
    assert_eq!(recorded.notes[0].pitch, 67);

    session.close_midi_port();
}

#[test]
#[ignore = "not decided: offsets are in samples, and the project does not say of what rate"]
fn a_trimmed_clip_plays_the_same_audio_at_another_sample_rate() {
    use applause_model::clip::AudioSource;
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("a.wav");
    // A second of silence, then a second of sound.
    let mut x = vec![0.0f32; 48_000];
    x.extend(vec![0.5f32; 48_000]);
    applause_audio_file::write_stereo_f32(&wav, &x, &x, 48_000).unwrap();

    let mut session = Session::new(Config { sample_rate: 48_000.0, ..Config::default() });
    session.edit_all([
        Command::from(TrackCommand::Add {
            id: TrackId(1),
            kind: TrackKind::Audio,
            name: "a".into(),
        }),
        ClipCommand::AddAudio {
            track: TrackId(1),
            clip: ClipId(10),
            source: AudioSource::File(wav),
            start: MusicalTime::ZERO,
            len: MusicalTime::BEAT,
            offset_samples: 48_000, // trimmed to where the sound begins
        }
        .into(),
    ]);
    let peak = |s: &mut Session| {
        let (l, _) = s.bounce(MusicalTime::ZERO, MusicalTime(applause_time::PPQN / 2));
        l.iter().fold(0.0f32, |m, v| m.max(v.abs()))
    };
    assert!(peak(&mut session) > 0.1);
    session.set_sample_rate(96_000);
    assert!(peak(&mut session) > 0.1, "the clip reads from half as far into the file");
}
