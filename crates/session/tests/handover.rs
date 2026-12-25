//! **One device, two projects.**
//!
//! The device here is driven by hand (`Session::open_device_by_hand`): the test
//! is the callback. Everything the session does to a soundcard it does to this
//! one, so what is heard after a hand-over, what became of the project that
//! lost the sound, and that none of it allocates or frees on the audio thread,
//! are all things a machine with no soundcard can check.

use std::time::{Duration, Instant};

use applause_engine::Config;
use applause_model::ids::{ClipId, NoteId, ProcessorId, TrackId};
use applause_model::note::NoteCommand;
use applause_model::plugin::{PluginCommand, PluginRef, PluginSlot};
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::{Command, TransientCommand};
use applause_plugin::BuiltinId;
use applause_rt::alloc::{count_allocs, CountingAllocator};
use applause_session::{Player, Session};
use applause_time::MusicalTime;

#[global_allocator]
static ALLOC: CountingAllocator = CountingAllocator::system();

const FRAMES: usize = 256;

fn at_48k() -> Config {
    Config::default()
}

/// A synth holding one long note, named by its track.
fn synth(session: &mut Session, name: &str, pitch: u8) {
    session.edit_all([
        Command::from(TrackCommand::Add {
            id: TrackId(1),
            kind: TrackKind::Midi,
            name: name.into(),
        }),
        PluginCommand::Insert {
            track: TrackId(1),
            slot: PluginSlot::Instrument,
            id: ProcessorId(1),
            plugin: PluginRef::Builtin(BuiltinId::PolySynth),
        }
        .into(),
        applause_model::clip::ClipCommand::AddMidi {
            track: TrackId(1),
            clip: ClipId(1),
            start: MusicalTime::ZERO,
            len: MusicalTime::BEAT * 16,
        }
        .into(),
        NoteCommand::Add {
            track: TrackId(1),
            clip: ClipId(1),
            note: NoteId(1),
            pitch,
            start: MusicalTime::ZERO,
            len: MusicalTime::BEAT * 16,
            velocity: 0.9,
        }
        .into(),
    ]);
}

/// Play `blocks` callbacks and return the loudest sample.
fn hear(player: &mut Player, blocks: usize) -> f32 {
    let mut out = vec![0.0f32; FRAMES * 2];
    let mut peak = 0.0f32;
    for _ in 0..blocks {
        player.play(&mut out, 2, 48_000.0);
        peak = out.iter().fold(peak, |m, s| m.max(s.abs()));
    }
    peak
}

#[test]
fn the_device_plays_whichever_project_has_it_and_the_stream_never_stops() {
    let mut a = Session::new(at_48k());
    let (mut player, _) = a.open_device_by_hand(at_48k());
    synth(&mut a, "a", 60);
    let mut b = a.beside();
    synth(&mut b, "b", 72);

    a.transport(TransientCommand::Play);
    assert!(hear(&mut player, 20) > 0.01, "the first project is playing");
    assert!(b.device().is_none());

    a.hand_over(&mut b);
    assert!(a.device().is_none() && b.device().is_some());
    assert!(!a.transient().playing, "the one that lost it stopped");
    hear(&mut player, 1);
    assert_eq!(
        hear(&mut player, 20),
        0.0,
        "nothing plays until the new one is asked to"
    );

    b.transport(TransientCommand::Play);
    assert!(hear(&mut player, 20) > 0.01, "and now the second one plays");
    b.poll();
    assert!(b.transient().playhead > MusicalTime::ZERO);
    let parked = a.transient().playhead;
    a.poll();
    assert_eq!(a.transient().playhead, parked, "the first one stays put");

    // And back again, to a project that was edited meanwhile.
    b.hand_over(&mut a);
    a.edit(TrackCommand::SetMute {
        id: TrackId(1),
        mute: true,
    });
    a.transport(TransientCommand::Play);
    // A mute is a fader ramp, so it is a few blocks before it is silence.
    hear(&mut player, 12);
    assert!(hear(&mut player, 20) < 0.01, "muted, as it was left");
    a.edit(TrackCommand::SetMute {
        id: TrackId(1),
        mute: false,
    });
    assert!(hear(&mut player, 20) > 0.01);
}

/// Taking up another engine is a pointer out of one ring and another into the
/// next: nothing is allocated, and the old engine is not freed here.
#[test]
fn changing_projects_costs_the_audio_thread_no_allocation() {
    let mut a = Session::new(at_48k());
    let (mut player, _) = a.open_device_by_hand(at_48k());
    synth(&mut a, "a", 60);
    let mut b = a.beside();
    synth(&mut b, "b", 72);
    hear(&mut player, 8);

    let mut out = vec![0.0f32; FRAMES * 2];
    a.hand_over(&mut b);
    // The last reference to the first project's engine is now the callback's.
    drop(a);
    let ((), report) = count_allocs(|| {
        for _ in 0..4 {
            player.play(&mut out, 2, 48_000.0);
        }
    });
    assert_eq!(report.count, 0, "the swap allocated: {report}");

    // Freed on the session's thread, at its next look.
    b.poll();
    b.transport(TransientCommand::Play);
    assert!(hear(&mut player, 20) > 0.01);
}

/// A callback that is not running — a stalled device — must not make a project
/// impossible to switch to, however often somebody switches.
#[test]
fn switching_past_a_stalled_callback_ends_on_the_last_project() {
    let mut a = Session::new(at_48k());
    let (mut player, _) = a.open_device_by_hand(at_48k());
    let mut b = a.beside();
    synth(&mut b, "b", 72);
    for _ in 0..20 {
        a.hand_over(&mut b);
        b.hand_over(&mut a);
    }
    a.hand_over(&mut b);
    b.transport(TransientCommand::Play);
    // Each side clears what the other has finished with as they come round.
    for _ in 0..6 {
        hear(&mut player, 2);
        b.poll();
    }
    assert!(hear(&mut player, 20) > 0.01);
}

/// Leaving a project that is recording ends the pass, and keeps it.
#[test]
fn a_pass_in_progress_is_closed_and_its_take_kept() {
    let mut a = Session::new(at_48k());
    let cfg = Config {
        max_in_channels: 1,
        ..at_48k()
    };
    let (mut player, mut input) = a.open_device_by_hand(cfg);
    a.edit(TrackCommand::Add {
        id: TrackId(1),
        kind: TrackKind::Audio,
        name: "vox".into(),
    });
    a.edit(TrackCommand::SetArm {
        id: TrackId(1),
        arm: true,
    });
    a.set_inputs(vec![0]);
    a.set_monitoring(true);
    let mut b = a.beside();

    a.transport(TransientCommand::SetRecording { recording: true });
    hear(&mut player, 8);
    a.transport(TransientCommand::Play);
    for _ in 0..100 {
        for _ in 0..FRAMES {
            let _ = input.push(0.5);
        }
        hear(&mut player, 1);
    }

    let events = a.hand_over(&mut b);
    assert!(!events.is_empty(), "the take is reported");
    let clips = &a.document().tracks[0].audio_clips;
    assert_eq!(clips.len(), 1, "one pass, one clip");
    assert!(clips[0].len > MusicalTime::BEAT / 2);
    assert!(!a.transient().recording, "and record is off");
    assert!(b.document().tracks.is_empty(), "the take went nowhere else");

    // What is the machine's went across.
    assert_eq!(b.record_plan().inputs, vec![0]);
    assert!(b.record_plan().monitor);
}

/// The keyboard follows the sound, with nothing unplugged.
#[test]
fn a_midi_input_goes_with_the_device() {
    let mut a = Session::new(at_48k());
    let (mut player, _) = a.open_device_by_hand(at_48k());
    let mut b = a.beside();
    b.edit_all([
        Command::from(TrackCommand::Add {
            id: TrackId(1),
            kind: TrackKind::Midi,
            name: "keys".into(),
        }),
        PluginCommand::Insert {
            track: TrackId(1),
            slot: PluginSlot::Instrument,
            id: ProcessorId(1),
            plugin: PluginRef::Builtin(BuiltinId::PolySynth),
        }
        .into(),
    ]);
    b.set_midi_target(Some(TrackId(1)));
    // The first message is what makes `a` have an input at all.
    let note = |on: bool| key(on);
    a.write_midi(note(false));
    assert!(a.has_midi_input());

    a.hand_over(&mut b);
    assert!(!a.has_midi_input() && b.has_midi_input());
    b.write_midi(note(true));
    assert!(
        hear(&mut player, 20) > 0.01,
        "the key is heard in the new one"
    );
}

fn key(on: bool) -> applause_session::RawMidi {
    applause_session::RawMidi {
        frame: 0,
        data: [if on { 0x90 } else { 0x80 }, 60, 100],
        len: 3,
    }
}

/// A project left behind when the soundcard changed is brought to the new rate
/// as it takes the device, and a take that exists only in memory comes along.
#[test]
fn a_project_meets_the_devices_rate_when_it_gets_the_device() {
    let mut a = Session::new(at_48k());
    let mut b = a.beside();
    b.edit(TrackCommand::Add {
        id: TrackId(1),
        kind: TrackKind::Audio,
        name: "vox".into(),
    });
    b.adopt_take(7, vec![vec![0.5; 48_000]]);
    b.edit(applause_model::clip::ClipCommand::AddAudio {
        track: TrackId(1),
        clip: ClipId(1),
        source: applause_model::clip::AudioSource::Take(7),
        start: MusicalTime::ZERO,
        len: MusicalTime::BEAT * 2,
        offset_samples: 0,
    });
    let cfg = Config {
        sample_rate: 44_100.0,
        ..at_48k()
    };
    let (mut player, _) = a.open_device_by_hand(cfg);
    assert_eq!(b.config().sample_rate, 48_000.0, "nobody told it");

    a.hand_over(&mut b);
    assert_eq!(b.config().sample_rate, 44_100.0);
    b.transport(TransientCommand::Play);
    assert!(
        hear(&mut player, 20) > 0.1,
        "the unsaved take survived the change of rate"
    );
}

#[test]
fn a_take_still_in_the_capture_thread_is_waited_for() {
    // `hand_over` returns with the take filed, not merely on its way.
    let mut a = Session::new(at_48k());
    let cfg = Config {
        max_in_channels: 1,
        ..at_48k()
    };
    let (mut player, _input) = a.open_device_by_hand(cfg);
    a.edit(TrackCommand::Add {
        id: TrackId(1),
        kind: TrackKind::Audio,
        name: "vox".into(),
    });
    a.edit(TrackCommand::SetArm {
        id: TrackId(1),
        arm: true,
    });
    a.set_inputs(vec![0]);
    a.transport(TransientCommand::SetRecording { recording: true });
    hear(&mut player, 8);
    a.transport(TransientCommand::Play);
    hear(&mut player, 400);
    let mut b = a.beside();
    let started = Instant::now();
    a.hand_over(&mut b);
    assert_eq!(a.document().tracks[0].audio_clips.len(), 1);
    assert!(started.elapsed() < Duration::from_secs(1));
}

/// More edits than the ring between the session and the engine holds, so the
/// last of them is refused.
fn edit_until_refused(session: &mut Session) {
    for i in 0..40 {
        session.edit(TrackCommand::SetGain {
            id: TrackId(1),
            db: -(i as f32) * 0.1,
        });
    }
}

/// What ten polls allocate, which is how a compile shows without a clock.
fn ten_polls(session: &mut Session) -> usize {
    let poll = |_| drop(session.poll());
    count_allocs(|| (0..10).for_each(poll)).1.count
}

/// A project in a background tab, or on a machine with no soundcard, is asked
/// on every frame whether it has anything to do. Compiling it again is the
/// wrong answer, and a silent one: it costs milliseconds and changes nothing.
#[test]
fn an_engine_nothing_is_rendering_is_not_compiled_for_on_every_poll() {
    let mut session = Session::new(at_48k());
    synth(&mut session, "Idle", 60);
    edit_until_refused(&mut session);
    let (_, first) = count_allocs(|| session.poll());
    assert!(first.count > 0, "the refused edit was never sent");
    let idle = ten_polls(&mut session);
    assert_eq!(idle, 0, "polling an idle project did work");

    // Nor for a device that has stopped calling back; and when it calls again
    // the newest edit is what it plays.
    let (mut player, _input) = session.open_device_by_hand(at_48k());
    session.transport(TransientCommand::Play);
    edit_until_refused(&mut session);
    let stalled = ten_polls(&mut session);
    assert_eq!(stalled, 0, "polling behind a stalled device did work");
    session.edit(TrackCommand::SetMute {
        id: TrackId(1),
        mute: true,
    });
    for _ in 0..40 {
        hear(&mut player, 1);
        session.poll();
    }
    let left = hear(&mut player, 1);
    assert!(left < 1e-6, "the last edit never arrived: {left}");
}
