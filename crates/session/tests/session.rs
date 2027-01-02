//! **The headless DAW, driven.**
//!
//! Every other test in this crate looks at a *part*: the compiler's output, the
//! park's bookkeeping. These drive the assembled thing and listen — which is the
//! only way to catch the failures that live in the seams, where each piece is
//! individually correct and the wiring between two of them isn't.
//!
//! No device is opened. The session owns its engine and renders on demand, so
//! "play it and listen" is a loop in a test rather than a soundcard.

use applause_session_shared as _;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use applause_engine::Config;
use applause_midi::RawMidi;
use applause_model::clip::{AudioSource, ClipCommand};
use applause_model::ids::{ClipId, NoteId, ProcessorId, TrackId};
use applause_model::note::NoteCommand;
use applause_model::plugin::{PluginCommand, PluginRef, PluginSlot};
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::transport::TransportCommand;
use applause_model::{Command, PrefsCommand, TransientCommand};
use applause_plugin::BuiltinId;
use applause_session::{Audition, Session};
use applause_time::MusicalTime;

/// A small block, so a test can watch a few hundred milliseconds go by without
/// rendering a million samples.
const BLOCK: usize = 64;

/// A folder of this test's own, gone when the test is.
///
/// One per test thread, which is one per test — the harness gives each its
/// own — and removed as the thread ends. So two runs of the suite at once
/// (two checkouts, two people on one machine) are never reading each other's
/// files, and nothing is left in the temp directory.
fn scratch(tag: &str) -> PathBuf {
    thread_local! {
        static ROOT: tempfile::TempDir = tempfile::Builder::new()
            .prefix("applause-session-")
            .tempdir()
            .expect("a scratch folder");
    }
    let dir = ROOT.with(|root| root.path().join(tag));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch dir");
    dir
}

/// The 1.0 fixture corpus, frozen in the model crate — literal files 1.0 wrote.
fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../model/tests/fixtures/1.0")
        .join(name)
}

/// A session holding one MIDI track with a synth on it, and a note.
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
            len: MusicalTime::BEAT * 4,
        }
        .into(),
        NoteCommand::Add {
            track: TrackId(1),
            clip: ClipId(10),
            note: NoteId(11),
            pitch: 60,
            start: MusicalTime::ZERO,
            len: MusicalTime::BEAT * 2,
            velocity: 1.0,
        }
        .into(),
    ]);
    session
}

/// Play `blocks` blocks and return the loudest sample in the **last quarter**
/// of them.
///
/// The window matters: a fader glides rather than stepping, so a peak taken
/// across the whole run would mostly report what the mix was passing through on
/// its way to the level being asserted about.
fn loudest(session: &mut Session, blocks: usize) -> f32 {
    let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
    let measure_from = blocks - (blocks / 4).max(1);
    let mut peak = 0.0f32;
    for b in 0..blocks {
        session.render(&mut l, &mut r);
        if b >= measure_from {
            for j in 0..BLOCK {
                peak = peak.max(l[j].abs()).max(r[j].abs());
            }
        }
    }
    peak
}

// ---------------------------------------------------------------------------
// An edit is heard
// ---------------------------------------------------------------------------

/// The whole crate in one test: a document is edited, compiled, given to an
/// engine with a real plugin instance in it, and makes a sound.
#[test]
fn a_note_in_the_document_comes_out_of_the_engine() {
    let mut session = one_note();
    session.transport(TransientCommand::Play);
    assert!(
        loudest(&mut session, 50) > 0.01,
        "the synth should be sounding"
    );
}

/// An edit changes what is *playing*, not just what is stored — and an undo
/// changes it back. This is the "every edit is followed by a publish" rule,
/// stated as something audible.
#[test]
fn muting_a_track_is_heard_and_undoing_it_is_heard_too() {
    let mut session = one_note();
    session.transport(TransientCommand::Play);
    assert!(loudest(&mut session, 50) > 0.01);

    session.edit(TrackCommand::SetMute {
        id: TrackId(1),
        mute: true,
    });
    // Past the fader's ramp: a mute glides rather than clicking.
    assert!(
        loudest(&mut session, 200) < 0.001,
        "the mute reached the engine"
    );

    session.undo();
    assert!(loudest(&mut session, 200) > 0.01, "and the undo did too");
}

/// A plugin inserted mid-playback arrives as an instance the engine can run —
/// the park's handover, seen from the outside.
#[test]
fn a_plugin_inserted_while_playing_takes_effect() {
    let mut session = one_note();
    session.transport(TransientCommand::Play);
    let clean = loudest(&mut session, 50);

    session.edit(PluginCommand::Insert {
        track: TrackId(1),
        slot: PluginSlot::Fx(0),
        id: ProcessorId(2),
        plugin: PluginRef::Builtin(BuiltinId::Gain),
    });
    // The gain's parameter is whatever it constructs at; what matters is that
    // the chain still runs and the note is still audible through it.
    assert!(
        loudest(&mut session, 50) > 0.01,
        "the note survives the new insert: {clean}"
    );
    assert!(session.missing_plugins().is_empty());
}

// ---------------------------------------------------------------------------
// A plugin parameter is heard
// ---------------------------------------------------------------------------

/// One track, a note, and a built-in gain after the synth.
fn with_a_gain() -> Session {
    let mut session = one_note();
    session.edit(PluginCommand::Insert {
        track: TrackId(1),
        slot: PluginSlot::Fx(0),
        id: ProcessorId(2),
        plugin: PluginRef::Builtin(BuiltinId::Gain),
    });
    session
}

fn set_gain_param(session: &mut Session, db: f64) {
    session.edit(PluginCommand::SetParam {
        track: TrackId(1),
        slot: PluginSlot::Fx(0),
        param: 0, // `applause_dsp::Gain::DB`
        value: db,
    });
}

/// **The bug this whole path exists for.** The document held the value, the
/// inspector drew it, and the sound was whatever the plugin was *built* with —
/// because a parameter change recompiles a program that has never carried
/// parameter values, and the running instance is deliberately handed across the
/// swap untouched.
#[test]
fn a_parameter_edit_is_heard_without_restarting_the_plugin() {
    let mut session = with_a_gain();
    session.transport(TransientCommand::Play);
    let clean = loudest(&mut session, 60);
    assert!(clean > 0.01, "the note is audible through the gain");

    set_gain_param(&mut session, -40.0);
    let quiet = loudest(&mut session, 60);
    assert!(
        quiet < clean * 0.2,
        "-40 dB should be much quieter: {clean} -> {quiet}"
    );
}

#[test]
fn undoing_a_parameter_edit_is_heard_too() {
    let mut session = with_a_gain();
    session.transport(TransientCommand::Play);
    let clean = loudest(&mut session, 60);

    set_gain_param(&mut session, -40.0);
    assert!(loudest(&mut session, 60) < clean * 0.2);

    session.undo();
    let back = loudest(&mut session, 60);
    assert!(
        back > clean * 0.5,
        "the undo reached the plugin too: {clean} -> {back}"
    );
}

/// The instance is **carried**, not rebuilt — which is the reason the message
/// is needed and also a thing that must stay true. A rebuild would take the
/// synth's voices with it, so a note held across the edit is the audible proof:
/// it must not restart, and a `prepare` on the synth would silence it.
#[test]
fn a_parameter_edit_does_not_restart_the_instrument() {
    let mut session = with_a_gain();
    session.transport(TransientCommand::Play);
    // Mid-note: the clip is four beats and the note two, so this is inside it.
    loudest(&mut session, 30);
    let before = loudest(&mut session, 4);

    // A parameter change on the *effect* must not disturb the instrument.
    set_gain_param(&mut session, 0.0);
    let after = loudest(&mut session, 4);
    assert!(
        after > before * 0.5,
        "the held note should still be sounding: {before} -> {after}"
    );
}

/// A bounce reuses the live engine, so it inherits whatever that engine has
/// been told — and a value still sitting in the control ring is part of the
/// project just as much as a program is.
///
/// Headless, the ring is already drained by `Session::deliver`, which runs
/// because there is no device to drain it instead. `bounce` drains again for
/// the case this test cannot reach: with a soundcard open, `deliver` is a
/// no-op and the callback that would have drained is about to be freewheeled
/// out of the way. Same reason `drain_updates` is there.
#[test]
fn a_bounce_hears_a_parameter_edit_the_engine_has_not_applied_yet() {
    let mut session = with_a_gain();
    let (loud, _) = session.bounce(MusicalTime::ZERO, MusicalTime::BEAT * 2);
    let before = loud.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    assert!(before > 0.01, "audible to begin with");

    // No render in between: the move is in the ring and nowhere else.
    set_gain_param(&mut session, -40.0);
    let (quiet, _) = session.bounce(MusicalTime::ZERO, MusicalTime::BEAT * 2);
    let after = quiet.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    assert!(
        after < before * 0.2,
        "the bounce heard the edit: {before} -> {after}"
    );
}

/// **The assertion that pins the design.** Pushing on every `ParamChanged`
/// event would be the obvious implementation and would put one message per
/// parameter per plugin into a 64-slot ring the moment a project opened —
/// every one of them redundant, because those instances are being rebuilt from
/// the document anyway. Reporting a *delta from the park* costs nothing here.
#[test]
fn opening_a_project_does_not_flood_the_control_ring() {
    let dir = scratch("param-flood");
    let path = dir.join("loud.applause");

    let mut session = with_a_gain();
    for param in 0..1 {
        set_gain_param(&mut session, -6.0 - param as f64);
    }
    session.save(&path).expect("save");

    let mut opened = Session::new(Config::default());
    opened.open(&path, &dir).expect("open");
    assert_eq!(
        opened.health().control_dropped,
        0,
        "opening a project must not overflow the control ring"
    );
}

// ---------------------------------------------------------------------------
// Bouncing
// ---------------------------------------------------------------------------

/// A bounce is reproducible. Two renders of one project are the same bytes —
/// which is what makes a regression test against a reference render possible at
/// all (see the CLI's render corpus).
#[test]
fn two_bounces_of_the_same_project_are_identical() {
    let mut session = one_note();
    let (a_l, a_r) = session.bounce(MusicalTime::ZERO, MusicalTime::BEAT * 2);
    let (b_l, b_r) = session.bounce(MusicalTime::ZERO, MusicalTime::BEAT * 2);
    assert_eq!(a_l, b_l, "left channel differs between two bounces");
    assert_eq!(a_r, b_r, "right channel differs between two bounces");
    assert!(a_l.iter().any(|s| s.abs() > 0.01), "…and it isn't silence");
}

/// `end()` is what "bounce the song" means by the song.
#[test]
fn the_projects_end_is_the_last_thing_in_it() {
    let mut session = one_note();
    assert_eq!(session.end(), MusicalTime::BEAT * 4, "the clip's end");

    session.edit(ClipCommand::AddMidi {
        track: TrackId(1),
        clip: ClipId(20),
        start: MusicalTime::BEAT * 8,
        len: MusicalTime::BEAT,
    });
    assert_eq!(session.end(), MusicalTime::BEAT * 9);
}

#[test]
fn an_export_writes_a_wav_that_reads_back() {
    let dir = scratch("export");
    let path = dir.join("mix.wav");
    let mut session = one_note();
    session
        .export(&path, MusicalTime::ZERO, MusicalTime::BEAT)
        .expect("export");

    let (channels, rate) = applause_audio_file::read_channels(&path).expect("read back");
    assert_eq!(rate, 48_000);
    assert_eq!(channels.len(), 2, "a mixdown is stereo");
    assert_eq!(channels[0].len(), 24_000, "one beat at 120 bpm");
}

// ---------------------------------------------------------------------------
// On disk
// ---------------------------------------------------------------------------

#[test]
fn a_project_survives_a_save_and_reopen() {
    let dir = scratch("save-open");
    let path = dir.join("Song.applause");

    let mut session = one_note();
    session.edit(TrackCommand::SetGain {
        id: TrackId(1),
        db: -4.5,
    });
    assert!(session.is_dirty());

    let report = session.save(&path).expect("save");
    assert!(report.is_complete(), "nothing was left out: {report:?}");
    assert!(!session.is_dirty(), "saving is what makes it clean");
    assert_eq!(session.path(), Some(path.as_path()));

    let mut reopened = Session::new(Config::default());
    reopened.open(&path, &dir.join("work")).expect("open");
    assert_eq!(reopened.document(), session.document());
    assert!(
        !reopened.is_dirty(),
        "a just-opened project has nothing to save"
    );

    // And it still plays.
    reopened.transport(TransientCommand::Play);
    assert!(loudest(&mut reopened, 50) > 0.01);
}

#[test]
fn a_new_project_empties_the_document_and_leaves_the_machine_alone() {
    // What this replaced was `*session = Session::new(cfg)`, which is the
    // obvious way to start again and takes the *computer* with it: the open
    // soundcard, the open MIDI port and the scanned plugin catalogue are all
    // owned by the session and none of them is part of the project. File > New
    // went silent, and the only symptom was silence.
    let dir = scratch("new-project");
    let mut session = one_note();
    session.save(&dir.join("Song.applause")).expect("save");

    // The catalogue stands in for the machine here: it is the one piece of it a
    // test can have without a soundcard, and it is sealed, so a session that
    // quietly replaced itself would arrive back at the unsealed default and
    // rescan the author's plugin folder.
    session.set_catalogue(applause_session::Catalogue::builtins_only());
    let offers = session.catalogue().offers().len();
    assert!(session.catalogue().is_scanned());

    // Something to lose, so the events are not the empty diff.
    session.edit(TrackCommand::SetGain {
        id: TrackId(1),
        db: -4.5,
    });
    let events = session.new_project();

    assert!(session.document().tracks.is_empty(), "the project is empty");
    assert!(!events.is_empty(), "and it said so");
    assert_eq!(
        session.path(),
        None,
        "an empty project is not the file it came from"
    );
    assert!(!session.is_dirty(), "there is nothing in it to save");
    assert!(
        session.undo().is_empty(),
        "and nothing to undo back into it"
    );

    assert!(
        session.catalogue().is_scanned(),
        "the plugin scan was thrown away"
    );
    assert_eq!(session.catalogue().offers().len(), offers);

    // And it is still a working DAW: the same engine, given a project built
    // from ids that start again, plays it.
    session.edit_all([
        Command::from(TrackCommand::Add {
            id: TrackId(1),
            kind: TrackKind::Midi,
            name: "again".into(),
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
            len: MusicalTime::BEAT * 4,
        }
        .into(),
        NoteCommand::Add {
            track: TrackId(1),
            clip: ClipId(10),
            note: NoteId(11),
            pitch: 60,
            start: MusicalTime::ZERO,
            len: MusicalTime::BEAT * 2,
            velocity: 1.0,
        }
        .into(),
    ]);
    // Bounced rather than played, and the reason is worth writing down: the
    // engine applies **one program per block**, and New queued one program
    // (empty) before these edits queued another. Pressing play with both still
    // in flight starts the transport under the empty one, and by the time the
    // node arrives the note's onset is behind the playhead — which does not
    // sound, correctly. An offline render takes every queued program first, so
    // it asks about the project rather than about the queue.
    let (l, r) = session.bounce(MusicalTime::ZERO, MusicalTime::BEAT);
    let peak = l.iter().chain(r.iter()).fold(0f32, |a, s| a.max(s.abs()));
    assert!(peak > 0.01, "the new project makes no sound");
}

/// Opening a 1.0 project into a session, from the frozen corpus — the file on
/// disk is literally one 1.0 wrote, so this is the migration path end to end
/// rather than a round trip through types we control.
#[test]
fn a_1_0_project_opens_into_a_session_and_renders() {
    let dir = scratch("import-1-0");
    let mut session = Session::new(Config::default());
    session
        .open(&fixture("song.json"), &dir)
        .expect("the 1.0 fixture opens");

    assert!(!session.document().tracks.is_empty(), "the project arrived");
    assert!(
        matches!(session.origin(), applause_model::Origin::Imported { .. }),
        "the session knows it did not come from a 2.0 file"
    );

    // Its audio clips point at files that were never in the corpus, so the
    // compiler drops them — the project still plays, which is the behaviour a
    // user needs when a project outlives its media.
    let (l, r) = session.bounce(MusicalTime::ZERO, MusicalTime::BEAT * 2);
    // Two beats at the fixture's own tempo, whatever that is — the point is
    // that a 1.0 project renders at all.
    let beats = session
        .document()
        .tempo
        .ticks_to_samples(MusicalTime::BEAT * 2, 48_000);
    assert_eq!(l.len() as u64, beats);
    assert_eq!(r.len(), l.len());
}

/// A 1.0 project saved from a session becomes an `.applause` package, and the
/// original is untouched.
#[test]
fn saving_an_imported_project_writes_a_2_0_package_elsewhere() {
    let dir = scratch("import-save");
    let mut session = Session::new(Config::default());
    session.open(&fixture("song.json"), &dir).expect("open");
    let before = std::fs::read_to_string(fixture("song.json")).expect("fixture readable");

    let path = dir.join("Song.applause");
    session.save(&path).expect("save");
    assert_eq!(
        session.origin(),
        applause_model::Origin::Native,
        "it is a 2.0 project now"
    );

    let after = std::fs::read_to_string(fixture("song.json")).expect("fixture still there");
    assert_eq!(
        before, after,
        "saving must not touch the file it was imported from"
    );
}

// ---------------------------------------------------------------------------
// Recording
// ---------------------------------------------------------------------------

/// Record a pass through the whole stack — arm, roll, feed input, stop — and
/// watch the take land on the timeline as a clip that plays.
#[test]
fn a_recorded_pass_becomes_a_clip_on_the_timeline() {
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
    // Let the arming reach the engine before rolling. The engine takes at most
    // one program per block, so a session that publishes and immediately plays
    // starts recording a few blocks late — real, and not what this test is
    // about.
    let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
    for _ in 0..8 {
        session.render(&mut l, &mut r);
    }
    session.transport(TransientCommand::Play);

    // A second of a steady tone into input 0.
    let input = vec![0.5f32; BLOCK];
    for _ in 0..100 {
        session.write_input(&input, 1);
        session.render(&mut l, &mut r);
    }
    session.transport(TransientCommand::Stop);

    // The capture worker assembles the take on its own thread, so this is a
    // short wait rather than a race — a take genuinely is not there the instant
    // it closes.
    let deadline = Instant::now() + Duration::from_secs(3);
    while session.document().tracks[0].audio_clips.is_empty() && Instant::now() < deadline {
        session.absorb_takes();
        std::thread::sleep(Duration::from_millis(1));
    }

    let clip = session.document().tracks[0].audio_clips.first().cloned();
    let clip = clip.expect("the pass landed as a clip");
    assert_eq!(
        session.document().tracks[0].audio_clips.len(),
        1,
        "exactly one"
    );
    assert_eq!(clip.start, MusicalTime::ZERO, "where the transport was");
    assert!(clip.len > MusicalTime::ZERO, "and it has a length");
    assert!(matches!(clip.source, AudioSource::Take(_)));

    // It is undoable like any other edit — and one undo takes the whole pass.
    session.undo();
    assert!(session.document().tracks[0].audio_clips.is_empty());
    session.redo();
    assert_eq!(session.document().tracks[0].audio_clips.len(), 1);

    // And it plays: the recorded tone is in the source park, so a bounce of the
    // take is the tone.
    session.transport(TransientCommand::SetRecording { recording: false });
    let (l, _) = session.bounce(MusicalTime::ZERO, clip.len.min(MusicalTime::BEAT));
    assert!(l.iter().any(|s| s.abs() > 0.1), "the take plays back");
}

/// A track that records another's output: the take, played back with what it
/// was printed from muted, is that track again, sample for sample where the
/// song was.
#[test]
fn a_track_prints_another_and_the_take_is_what_was_heard() {
    use applause_session::Printed;
    let mut session = silent_synth();
    let (clip, note) = (ClipId(50), applause_model::ids::NoteId(51));
    session.edit_all([
        Command::from(ClipCommand::AddMidi {
            track: TrackId(1),
            clip,
            start: MusicalTime::ZERO,
            len: MusicalTime::BEAT * 4,
        }),
        NoteCommand::Add {
            track: TrackId(1),
            clip,
            note,
            pitch: 57,
            start: MusicalTime(MusicalTime::BEAT.0 / 2),
            len: MusicalTime::BEAT,
            velocity: 0.8,
        }
        .into(),
        TrackCommand::Add {
            id: TrackId(2),
            kind: TrackKind::Audio,
            name: "print".into(),
        }
        .into(),
        TrackCommand::SetArm {
            id: TrackId(2),
            arm: true,
        }
        .into(),
    ]);
    let until = MusicalTime::BEAT * 2;
    let (before, _) = session.bounce(MusicalTime::ZERO, until);
    assert!(before.iter().any(|s| s.abs() > 0.05), "the synth is heard");

    session.set_track_input(TrackId(2), Some(Printed::Track(TrackId(1)).channels()));
    assert_eq!(session.record_plan().printed_for(TrackId(2)), Some(Printed::Track(TrackId(1))));
    assert_eq!(session.record_plan().width(), 0, "a print asks the device for nothing");
    session.transport(TransientCommand::SetRecording { recording: true });
    let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
    for _ in 0..8 {
        session.render(&mut l, &mut r);
    }
    session.transport(TransientCommand::Play);
    let blocks = (before.len() + 4_000) / BLOCK;
    for _ in 0..blocks {
        session.render(&mut l, &mut r);
    }
    session.transport(TransientCommand::Stop);
    let deadline = Instant::now() + Duration::from_secs(3);
    while session.document().tracks[1].audio_clips.is_empty() && Instant::now() < deadline {
        session.render(&mut l, &mut r);
        session.absorb_takes();
        std::thread::sleep(Duration::from_millis(1));
    }
    let take = session.document().tracks[1].audio_clips.first().cloned();
    let take = take.expect("the print landed as a clip");
    assert_eq!(take.start, MusicalTime::ZERO);

    // The synth muted, the take is all there is: and it is the synth.
    session.transport(TransientCommand::SetRecording { recording: false });
    session.edit_all([
        Command::from(TrackCommand::SetMute {
            id: TrackId(1),
            mute: true,
        }),
        TrackCommand::SetArm {
            id: TrackId(2),
            arm: false,
        }
        .into(),
    ]);
    let (after, _) = session.bounce(MusicalTime::ZERO, until);
    assert_eq!(after.len(), before.len());
    let worst = (before.iter().zip(&after))
        .skip(600)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0f32, f32::max);
    assert!(worst < 1e-4, "the take is {worst} away from what it printed");

    // The track it printed gone, it prints nothing in particular any more.
    session.edit(TrackCommand::Remove { id: TrackId(1) });
    assert_eq!(session.record_plan().printed_for(TrackId(2)), None);
}

/// A second pass over the first **joins** it in a comp group: the new take is
/// on the timeline, the old is stashed. N passes make one group, not N rival
/// clips — which is the entire reason to loop-record.
#[test]
fn a_second_pass_over_the_first_forms_a_comp_group() {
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

    let record_a_pass = |session: &mut Session| {
        session.transport(TransientCommand::Locate {
            at: MusicalTime::ZERO,
        });
        session.transport(TransientCommand::SetRecording { recording: true });
        session.transport(TransientCommand::Play);
        let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
        let input = vec![0.5f32; BLOCK];
        for _ in 0..100 {
            session.write_input(&input, 1);
            session.render(&mut l, &mut r);
        }
        session.transport(TransientCommand::Stop);
        session.transport(TransientCommand::SetRecording { recording: false });

        let want = session.document().tracks[0].audio_clips.len() + 1;
        let deadline = Instant::now() + Duration::from_secs(3);
        while session.document().tracks[0].takes.len()
            + session.document().tracks[0].audio_clips.len()
            < want
            && Instant::now() < deadline
        {
            session.absorb_takes();
            std::thread::sleep(Duration::from_millis(1));
        }
    };

    record_a_pass(&mut session);
    let first = session.document().tracks[0].audio_clips[0].id;
    record_a_pass(&mut session);

    let track = &session.document().tracks[0];
    assert_eq!(
        track.audio_clips.len(),
        1,
        "one take is active on the timeline"
    );
    assert_eq!(track.takes.len(), 1, "the other is stashed");
    assert_eq!(
        track.takes[0].id, first,
        "the *first* pass is the one stashed"
    );
    assert!(
        track.audio_clips[0].comp.is_some(),
        "both are in a comp group"
    );
    assert_eq!(
        track.audio_clips[0].comp, track.takes[0].comp,
        "the same one"
    );
}

// ---------------------------------------------------------------------------
// The loop
// ---------------------------------------------------------------------------

/// The region is in the document, in ticks; the engine wraps on samples. This
/// is the whole chain, from the command a menu item sends to a playhead that
/// went backwards.
#[test]
fn a_loop_region_wraps_the_transport() {
    let mut session = one_note();
    session.edit(TransportCommand::SetLoop {
        start: MusicalTime::ZERO,
        end: MusicalTime::BEAT,
    });
    session.transport(TransientCommand::Play);

    // Well past one beat at the default tempo: a beat is half a second, and
    // 400 blocks of 64 frames is over half a second at any sane rate.
    loudest(&mut session, 400);
    session.poll();
    assert!(
        session.transient().playhead < MusicalTime::BEAT,
        "the playhead should be back inside the loop, not at {:?}",
        session.transient().playhead
    );
}

/// Clearing it lets the transport run on. The counterpart to the test above,
/// and the one that catches a loop that was published once and then remembered
/// by the engine for ever.
#[test]
fn clearing_the_loop_lets_the_transport_run_on() {
    let mut session = one_note();
    session.edit(TransportCommand::SetLoop {
        start: MusicalTime::ZERO,
        end: MusicalTime::BEAT,
    });
    session.transport(TransientCommand::Play);
    loudest(&mut session, 200);

    session.edit(TransportCommand::ClearLoop);
    loudest(&mut session, 400);
    session.poll();
    assert!(
        session.transient().playhead > MusicalTime::BEAT,
        "with no loop the transport keeps going, not {:?}",
        session.transient().playhead
    );
}

/// **The reason the loop is compiled rather than pushed.** It is stored in
/// ticks, so halving the tempo doubles where it ends in samples — and because
/// a tempo edit recompiles like any other, nobody had to remember to re-send
/// anything.
#[test]
fn a_tempo_change_moves_the_loop_with_it() {
    use applause_model::tempo::TempoCommand;

    let wrapped_by = |bpm: f64, blocks: usize| {
        let mut session = one_note();
        session.edit(TempoCommand::Set { bpm });
        session.edit(TransportCommand::SetLoop {
            start: MusicalTime::ZERO,
            end: MusicalTime::BEAT,
        });
        session.transport(TransientCommand::Play);
        let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
        let mut wraps = 0;
        let mut last = 0u64;
        for _ in 0..blocks {
            session.render(&mut l, &mut r);
            session.poll();
            let now = session.transient().playhead.0 as u64;
            if now < last {
                wraps += 1;
            }
            last = now;
        }
        wraps
    };

    // A beat at 240 bpm is half as long as a beat at 120, so the same number of
    // samples goes round it about twice as often.
    let slow = wrapped_by(120.0, 600);
    let fast = wrapped_by(240.0, 600);
    assert!(slow > 0, "the slow tempo looped at all");
    assert!(
        fast >= slow * 2 - 1,
        "a beat at 240 bpm is half a beat at 120: {slow} wraps became {fast}"
    );
}

/// **Each pass is its own take, however many there are.** `plan_takes` mints
/// two ids ahead — one wrap's worth — so without `top_up_takes` the third pass
/// finds no identity waiting and records silence. Three passes, so the test
/// fails on exactly that.
#[test]
fn every_loop_pass_is_its_own_take() {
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
    // Short, so a few hundred blocks is several passes.
    session.edit(TransportCommand::SetLoop {
        start: MusicalTime::ZERO,
        end: MusicalTime::BEAT / 2,
    });

    let passes = |session: &Session| {
        let track = &session.document().tracks[0];
        track.audio_clips.len() + track.takes.len()
    };
    /// Poll until `enough` passes are on the track, or three seconds are up.
    fn wait_for(session: &mut Session, enough: usize, passes: impl Fn(&Session) -> usize) {
        let deadline = Instant::now() + Duration::from_secs(3);
        while passes(session) < enough && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
            session.absorb_takes();
        }
    }

    session.transport(TransientCommand::SetRecording { recording: true });
    session.transport(TransientCommand::Play);
    let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
    let input = vec![0.5f32; BLOCK];
    // A finished pass comes back from the engine's capture thread, and the id
    // for the pass after next is minted when it does. A real loop lasts
    // hundreds of milliseconds and that thread needs a few; these blocks are
    // rendered as fast as the machine goes, so on a busy one — a dozen copies
    // of this suite at once — the third pass can begin before the first
    // has come back, and find nothing to record into. So at each wrap the
    // test waits for the pass that just ended, as the clock would have.
    let (mut wraps, mut was_at) = (0, 0);
    for _ in 0..400 {
        session.write_input(&input, 1);
        session.render(&mut l, &mut r);
        session.absorb_takes();
        let at = session.engine_playhead();
        if at < was_at {
            wraps += 1;
            wait_for(&mut session, wraps, passes);
        }
        was_at = at;
    }
    assert!(
        wraps >= 2,
        "400 blocks were meant to go round the loop twice"
    );
    session.transport(TransientCommand::Stop);
    session.transport(TransientCommand::SetRecording { recording: false });
    wait_for(&mut session, 3, passes);

    let track = &session.document().tracks[0];
    let passes = passes(&session);
    assert!(
        passes >= 3,
        "three passes over the loop should be three takes, got {passes}"
    );
    // The last pass was stopped part of the way round, so the one before it is
    // heard from there on: the loop is played once, from end to end.
    let mut heard: Vec<_> = track.audio_clips.iter().collect();
    heard.sort_by_key(|c| c.start);
    let near = |a: MusicalTime, b: MusicalTime| (a - b).0.abs() <= MusicalTime::BEAT.0 / 16;
    assert!(near(heard[0].start, MusicalTime::ZERO));
    assert!(heard.windows(2).all(|w| near(w[0].start + w[0].len, w[1].start)));
    let last = heard[heard.len() - 1];
    assert!(near(last.start + last.len, MusicalTime::BEAT / 2));
    assert!(
        heard.iter().all(|c| c.comp.is_some()),
        "and each part of it has the other passes to choose from"
    );
}

// ---------------------------------------------------------------------------
// Recording a performance
// ---------------------------------------------------------------------------

fn note_on(pitch: u8) -> RawMidi {
    RawMidi {
        frame: 0,
        data: [0x90, pitch, 100],
        len: 3,
    }
}

fn note_off(pitch: u8) -> RawMidi {
    RawMidi {
        frame: 0,
        data: [0x80, pitch, 0],
        len: 3,
    }
}

fn cc(controller: u8, value: u8) -> RawMidi {
    RawMidi {
        frame: 0,
        data: [0xB0, controller, value],
        len: 3,
    }
}

fn bend(value: i16) -> RawMidi {
    let raw = (value + 8192).clamp(0, 16383) as u16;
    RawMidi {
        frame: 0,
        data: [0xE0, (raw & 0x7F) as u8, (raw >> 7) as u8],
        len: 3,
    }
}

/// An armed MIDI track with a synth on it, ready to be played into.
fn armed_synth() -> Session {
    let mut session = Session::new(Config::default());
    session.edit_all([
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
        TrackCommand::SetArm {
            id: TrackId(1),
            arm: true,
        }
        .into(),
    ]);
    session
}

/// Roll, play `notes` (each entry is the block it lands on), stop, and file
/// whatever came back.
fn perform(session: &mut Session, blocks: usize, notes: &[(usize, RawMidi)]) {
    perform_at(session, MusicalTime::ZERO, blocks, notes)
}

/// The same, from a playhead that is not the beginning — which is the only way
/// to tell a position from a duration.
fn perform_at(session: &mut Session, at: MusicalTime, blocks: usize, notes: &[(usize, RawMidi)]) {
    session.transport(TransientCommand::Locate { at });
    session.transport(TransientCommand::SetRecording { recording: true });
    // The arming has to reach the audio thread before the transport rolls: the
    // engine takes at most one program per block, so a session that publishes
    // and immediately plays records a few blocks late. Real, and not what these
    // tests are about.
    let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
    for _ in 0..8 {
        session.render(&mut l, &mut r);
    }
    session.transport(TransientCommand::Play);
    for block in 0..blocks {
        for (at, msg) in notes {
            if *at == block {
                session.write_midi(*msg);
            }
        }
        session.render(&mut l, &mut r);
    }
    session.transport(TransientCommand::Stop);
    session.transport(TransientCommand::SetRecording { recording: false });
    // Filing a pass is a batch of ordinary commands, so it can be *refused* —
    // and a refusal leaves the timeline exactly as empty as a pass nobody
    // played. Asserting it here covers every test below at once.
    let events = session.absorb_takes();
    let rejected: Vec<_> = events.iter().filter(|e| e.is_rejection()).collect();
    assert!(
        rejected.is_empty(),
        "the recording was refused: {rejected:?}"
    );
}

/// Record switched off after each pass, as most people work: the take numbers
/// are new ones every time, and the engine has to find its way in them however
/// many passes there have been. The third was lost, and every one after it.
#[test]
fn every_pass_is_recorded_however_often_record_is_switched_off() {
    let mut session = armed_synth();
    session.edit_all([
        Command::from(TrackCommand::Add {
            id: TrackId(2),
            kind: TrackKind::Audio,
            name: "vox".into(),
        }),
        TrackCommand::SetArm {
            id: TrackId(2),
            arm: true,
        }
        .into(),
    ]);
    session.set_inputs(vec![0]);
    let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
    for pass in 1..=6 {
        let at = MusicalTime::BEAT * (16 * pass);
        perform_at(&mut session, at, 40, &[(0, note_on(60)), (20, note_off(60))]);
        assert_eq!(session.document().tracks[0].clips.len() as i64, pass, "MIDI pass {pass}");
        // Sound is put together on a thread of its own.
        let deadline = Instant::now() + Duration::from_secs(3);
        let filed = |s: &Session| s.document().tracks[1].audio_clips.len() as i64;
        while filed(&session) < pass && Instant::now() < deadline {
            session.render(&mut l, &mut r);
            session.poll();
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(filed(&session), pass, "audio pass {pass}");
        session.poll();
    }
}

/// Play the synth with the tape rolling and watch what was played arrive as a
/// clip full of notes.
#[test]
fn a_performance_becomes_a_midi_clip_on_the_timeline() {
    let mut session = armed_synth();
    perform(&mut session, 40, &[(0, note_on(60)), (20, note_off(60))]);

    let track = &session.document().tracks[0];
    assert_eq!(track.clips.len(), 1, "the pass landed as one clip");
    let clip = &track.clips[0];
    assert_eq!(clip.start, MusicalTime::ZERO, "where the transport was");
    // The clip covers the *pass*, not the notes: the performer heard 40 blocks
    // go by and the clip is that long, so a performance ending on a held rest
    // does not come back shorter than it was played.
    assert!(clip.len > MusicalTime::ZERO);

    assert_eq!(clip.notes.len(), 1, "one note played, one note recorded");
    assert_eq!(clip.notes[0].pitch, 60);
    assert_eq!(
        clip.notes[0].start,
        MusicalTime::ZERO,
        "relative to the clip"
    );
    assert!(clip.notes[0].len > MusicalTime::ZERO);
    assert!(
        (clip.notes[0].velocity - 100.0 / 127.0).abs() < 1e-3,
        "velocity survived"
    );

    // Undoable like any other edit, and one undo takes the whole performance —
    // the clip and every note in it.
    session.undo();
    assert!(session.document().tracks[0].clips.is_empty());
    session.redo();
    assert_eq!(session.document().tracks[0].clips[0].notes.len(), 1);

    // And it plays. This is the assertion that fails if the note went into the
    // document at the wrong position or the wrong length: a clip that looks
    // right and sounds like nothing.
    session.transport(TransientCommand::Locate {
        at: MusicalTime::ZERO,
    });
    let (l, _) = session.bounce(MusicalTime::ZERO, MusicalTime::BEAT);
    assert!(
        l.iter().any(|s| s.abs() > 0.01),
        "the recorded note plays back"
    );
}

#[test]
fn a_chord_comes_back_as_a_chord() {
    let mut session = armed_synth();
    perform(
        &mut session,
        30,
        &[
            (2, note_on(60)),
            (2, note_on(64)),
            (2, note_on(67)),
            (18, note_off(60)),
            (18, note_off(64)),
            (18, note_off(67)),
        ],
    );

    let clip = &session.document().tracks[0].clips[0];
    let mut pitches: Vec<u8> = clip.notes.iter().map(|n| n.pitch).collect();
    pitches.sort();
    assert_eq!(pitches, vec![60, 64, 67]);
    assert!(
        clip.notes.iter().all(|n| n.start == clip.notes[0].start),
        "three notes struck together start together"
    );
}

#[test]
fn a_note_still_held_when_the_transport_stops_is_still_a_note() {
    // The hand does not leave the keys because someone pressed stop. Without a
    // rule for this the note has no end, and the honest options are "drop it"
    // (the performance is missing its last chord) or "close it at the end".
    let mut session = armed_synth();
    perform(&mut session, 20, &[(0, note_on(60))]);

    let clip = &session.document().tracks[0].clips[0];
    assert_eq!(clip.notes.len(), 1);
    assert!(
        clip.notes[0].len > MusicalTime::ZERO,
        "a note with no end is not a note"
    );
}

#[test]
fn a_pass_nobody_played_into_leaves_no_clip() {
    // Rolling with a track armed and touching nothing is not a recording. An
    // empty clip left behind every time the transport ran would be litter, and
    // the comp policy would then stash real takes underneath it.
    let mut session = armed_synth();
    perform(&mut session, 20, &[]);
    assert!(session.document().tracks[0].clips.is_empty());
}

#[test]
fn nothing_is_recorded_from_a_track_that_is_not_armed() {
    let mut session = armed_synth();
    session.edit(TrackCommand::SetArm {
        id: TrackId(1),
        arm: false,
    });
    perform(&mut session, 20, &[(0, note_on(60)), (10, note_off(60))]);
    assert!(session.document().tracks[0].clips.is_empty());
}

/// The same comping policy the audio side has: a second performance over the
/// first joins it in a group rather than fighting it for the timeline.
#[test]
fn a_second_performance_over_the_first_forms_a_comp_group() {
    let mut session = armed_synth();
    perform(&mut session, 30, &[(0, note_on(60)), (10, note_off(60))]);
    let first = session.document().tracks[0].clips[0].id;
    perform(&mut session, 30, &[(0, note_on(67)), (10, note_off(67))]);

    let track = &session.document().tracks[0];
    assert_eq!(track.clips.len(), 1, "one take is active on the timeline");
    assert_eq!(track.midi_takes.len(), 1, "the other is stashed");
    assert_eq!(
        track.midi_takes[0].id, first,
        "the *first* pass is the one stashed"
    );
    assert!(track.clips[0].comp.is_some(), "both are in a comp group");
    assert_eq!(
        track.clips[0].comp, track.midi_takes[0].comp,
        "the same one"
    );
    assert_eq!(
        track.clips[0].notes[0].pitch, 67,
        "the newest pass is the one you hear"
    );
}

/// A keyboard plays the track the user is working on, without arming it — and
/// therefore without recording on it.
///
/// The case is a new project: nothing armed and a keyboard plugged in. Key
/// presses going nowhere would be indistinguishable from broken MIDI.
#[test]
fn a_keyboard_plays_the_selected_track_without_arming_it() {
    let mut session = armed_synth();
    let track = session.document().tracks[0].id;
    session.edit(TrackCommand::SetArm {
        id: track,
        arm: false,
    });
    assert_eq!(
        session.midi_plays(),
        None,
        "nothing selected, nothing playing"
    );

    session.set_midi_target(Some(track));
    assert_eq!(session.midi_plays(), Some(track));

    // It sounds, with the transport stopped, which is the whole point.
    // Several blocks first: the engine takes at most one program per block, and
    // three edits are queued behind this. A note that arrives before the routing
    // does is a note that goes nowhere — real, and not what this is about.
    let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
    for _ in 0..8 {
        session.render(&mut l, &mut r);
    }
    session.write_midi(note_on(60));
    let mut peak = 0.0f32;
    for _ in 0..40 {
        session.render(&mut l, &mut r);
        for j in 0..BLOCK {
            peak = peak.max(l[j].abs()).max(r[j].abs());
        }
    }
    assert!(
        peak > 0.01,
        "the selected track's instrument never sounded ({peak})"
    );

    // And it is not armed, so pressing record and rolling records nothing on it.
    assert!(
        !session.document().tracks[0].arm,
        "playing a track must not arm it"
    );
    perform(&mut session, 20, &[(0, note_on(64)), (10, note_off(64))]);
    assert!(
        session.document().tracks[0].clips.is_empty(),
        "selecting a track to play it also recorded on it"
    );
}

/// Arming is still the routing: a track someone armed on purpose keeps the
/// keyboard however the selection moves.
#[test]
fn an_armed_track_keeps_the_keyboard_when_the_selection_moves() {
    let mut session = armed_synth(); // track 1, armed
    let armed = session.document().tracks[0].id;
    session.edit(TrackCommand::Add {
        id: TrackId(2),
        kind: TrackKind::Midi,
        name: "pad".into(),
    });

    session.set_midi_target(Some(TrackId(2)));
    assert_eq!(
        session.midi_plays(),
        Some(armed),
        "the selection stole an armed keyboard"
    );

    session.edit(TrackCommand::SetArm {
        id: armed,
        arm: false,
    });
    assert_eq!(
        session.midi_plays(),
        Some(TrackId(2)),
        "and gives it back on disarm"
    );
}

/// A note whose length spans a tempo change is that long **in time**, not that
/// many ticks at the tempo it started at.
///
/// The engine records frames and the document holds ticks, so somewhere the two
/// have to meet. Converting the note's *duration* is the wrong meeting: the same
/// number of samples is a different number of ticks at each end of a tempo
/// change, and the note comes out the wrong length by exactly how much the
/// tempo moved. Converting both ends at their own positions and subtracting is
/// the right one, and at constant tempo the two are indistinguishable — which
/// is why this test has a tempo change in it.
#[test]
fn a_note_played_across_a_tempo_change_is_the_length_it_was_held_for() {
    use applause_model::tempo::TempoCommand;

    let mut session = armed_synth();
    // 120 bpm to beat 1, then twice as fast: a beat is 24 000 frames, then
    // 12 000.
    session.edit(TempoCommand::SetSegment {
        at: MusicalTime::BEAT,
        bpm: 240.0,
    });

    // Held from frame 24 000 to frame 48 000 — one beat at the old tempo, two
    // at the new one, and the note is entirely inside the fast half.
    perform(
        &mut session,
        800,
        &[(375, note_on(60)), (750, note_off(60))],
    );

    let note = &session.document().tracks[0].clips[0].notes[0];
    assert_eq!(note.start, MusicalTime::BEAT, "it began on beat 1");
    let slack = MusicalTime::BEAT / 8;
    assert!(
        note.len > MusicalTime::BEAT * 2 - slack && note.len < MusicalTime::BEAT * 2 + slack,
        "half a second at 240 bpm is two beats, not {:?}",
        note.len
    );
}

/// A MIDI performance must never be stashed under an *audio* clip, or the comp
/// group holds two things that cannot be swapped for each other.
#[test]
fn a_performance_does_not_join_a_comp_group_of_audio() {
    let mut session = armed_synth();
    session.edit(ClipCommand::AddAudio {
        track: TrackId(1),
        clip: ClipId(99),
        source: AudioSource::Take(0),
        start: MusicalTime::ZERO,
        len: MusicalTime::BEAT * 8,
        offset_samples: 0,
    });
    perform(&mut session, 30, &[(0, note_on(60)), (10, note_off(60))]);

    let track = &session.document().tracks[0];
    assert_eq!(track.clips.len(), 1);
    assert!(
        track.clips[0].comp.is_none(),
        "a MIDI take was comped against audio"
    );
    assert!(
        track.takes.is_empty(),
        "the audio clip was stashed under a MIDI take"
    );
}

// ---------------------------------------------------------------------------
// Live automation writing
// ---------------------------------------------------------------------------

/// A lane being written is silenced for the duration, so the value the
/// performer's hand is setting has nothing to fight with — and comes back when
/// the pass ends.
#[test]
fn writing_a_lane_suspends_it_and_ending_the_pass_restores_it() {
    use applause_model::automation::{AutomationCommand, AutomationTarget};
    use applause_model::ids::LaneId;

    let mut session = one_note();
    session.edit(AutomationCommand::AddLane {
        track: TrackId(1),
        lane: LaneId(30),
        target: AutomationTarget::TrackGain,
        default: -60.0,
        scale: None,
    });
    session.edit(AutomationCommand::SetPoint {
        track: TrackId(1),
        lane: LaneId(30),
        at: MusicalTime::ZERO,
        value: -60.0,
        interp: applause_model::curve::Interp::Hold,
        tension: 0.0,
    });
    session.transport(TransientCommand::Play);
    assert!(
        loudest(&mut session, 200) < 0.01,
        "the lane holds the fader down"
    );

    session.begin_write(LaneId(30));
    assert!(
        loudest(&mut session, 200) > 0.01,
        "with the lane suspended, the fader is the track's"
    );

    session.end_write(LaneId(30));
    assert!(
        loudest(&mut session, 200) < 0.01,
        "and the lane takes over again"
    );
}

/// Saving folds every plugin's own patch into the document — a change to it,
/// but not one the user made. So the undo stack must neither grow by it nor be
/// cleared, and what the user *did* do must still be undoable afterwards.
#[test]
fn saving_does_not_disturb_the_undo_history() {
    let dir = scratch("save-history");
    let mut session = one_note();
    session.edit(TrackCommand::SetGain {
        id: TrackId(1),
        db: -4.5,
    });
    let depth = session.history().depth();

    session.save(&dir.join("Song.applause")).expect("save");
    assert_eq!(session.history().depth(), depth, "saving is not an edit");

    session.undo();
    assert_eq!(
        session.document().tracks[0].gain_db,
        0.0,
        "and the edit is still undoable"
    );
}

/// Opening a project continues its id sequence rather than restarting it.
///
/// The file carries ids but not the allocator, so a session that started
/// minting from 1 would hand out an id something in the project already has —
/// and the collision surfaces as one clip's edits landing on another.
#[test]
fn opening_a_project_continues_its_id_sequence() {
    let dir = scratch("ids");
    let mut session = Session::new(Config::default());
    session.open(&fixture("song.json"), &dir).expect("open");

    let existing: Vec<ClipId> = session
        .document()
        .tracks
        .iter()
        .flat_map(|t| {
            t.clips
                .iter()
                .map(|c| c.id)
                .chain(t.audio_clips.iter().map(|c| c.id))
        })
        .collect();
    assert!(
        !existing.is_empty(),
        "the fixture has clips to collide with"
    );

    // Past *every* id in the project, not merely past the one it happened to
    // collide with — the allocator's whole invariant is that it never looks
    // back.
    let highest = existing.iter().max().copied().expect("clips exist");
    let minted = session.ids().clip();
    assert!(
        minted > highest,
        "minted {minted}, but the project already reaches {highest}"
    );
}

/// A hand on the wheel while the other one plays: the notes land as a clip and
/// the wheel lands as a lane, out of the same pass.
#[test]
fn a_performance_keeps_the_wheels_and_the_pedals_too() {
    use applause_model::automation::AutomationTarget;

    let mut session = armed_synth();
    perform(
        &mut session,
        40,
        &[
            (0, note_on(60)),
            (2, cc(1, 0)),
            (6, cc(1, 40)),
            (10, cc(1, 90)),
            (12, bend(-4000)),
            (16, cc(64, 127)), // sustain down
            (20, note_off(60)),
        ],
    );

    let track = &session.document().tracks[0];
    assert_eq!(track.clips.len(), 1, "the notes still land as a clip");
    assert_eq!(track.clips[0].notes.len(), 1);

    let targets: Vec<AutomationTarget> = track.lanes.iter().map(|l| l.target).collect();
    assert_eq!(
        targets,
        vec![
            AutomationTarget::MidiCc { controller: 1 },
            AutomationTarget::PitchBend,
            AutomationTarget::MidiCc { controller: 64 },
        ],
        "one lane per controller touched, in the order they were touched"
    );

    // The mod wheel's three values are three breakpoints on the lane, in the
    // units the lane is measured in, between the rest either side of the pass.
    let wheel = &track.lanes[0];
    let values: Vec<f64> = wheel.curve.points().iter().map(|p| p.value).collect();
    assert!(
        values.windows(3).any(|w| w == [0.0, 40.0, 90.0]),
        "{values:?}"
    );
    assert_eq!(
        (values.first(), values.last()),
        (Some(&0.0), Some(&0.0)),
        "the lane rests where a wheel rests either side of the pass, not where it began"
    );

    // …and the bend kept its resolution rather than being squeezed into 0–127.
    let bend_lane = &track.lanes[1];
    let bent: Vec<f64> = bend_lane.curve.points().iter().map(|p| p.value).collect();
    assert!(bent.contains(&-4000.0), "{bent:?}");
}

/// A wheel moved with nothing played is still a pass — and it lands where it
/// was played rather than at the start of the song.
#[test]
fn a_controller_pass_with_no_notes_lands_where_the_transport_was() {
    let mut session = armed_synth();
    let from = MusicalTime::BEAT * 8;
    perform_at(&mut session, from, 40, &[(4, cc(1, 90)), (20, cc(1, 20))]);

    let track = &session.document().tracks[0];
    assert!(
        track.clips.is_empty(),
        "nothing was played, so there is no clip"
    );
    assert_eq!(
        track.lanes.len(),
        1,
        "but the wheel was moved, so there is a lane"
    );

    let lane = &track.lanes[0];
    assert_eq!(
        lane.default, 0.0,
        "a lane rests where a wheel rests — resting at the first value recorded \
         would mean the wheel was already up before the take"
    );
    // Where a move *lands* is the number that has to be where the wheel was
    // moved: a lane's points are in track time.
    let moved: Vec<_> = lane.curve.points().iter().filter(|p| p.value != 0.0).collect();
    assert!(moved.iter().any(|p| p.value == 90.0), "{moved:?}");
    assert!(moved.iter().any(|p| p.value == 20.0), "{moved:?}");
    let first = moved[0].at;
    assert!(
        first >= from,
        "the points were placed as if the pass had started at zero: {first:?}"
    );
    assert!(
        first < from + MusicalTime::BEAT,
        "…or somewhere else entirely: {first:?}"
    );
    assert_eq!(
        lane.value_at(from - MusicalTime::BEAT),
        Some(0.0),
        "and before the pass the wheel is where it was"
    );
}

/// Recording a controller twice writes the same lane twice, rather than growing
/// a second lane for the same wheel — two lanes on one controller is two curves
/// fighting over one message.
#[test]
fn a_second_pass_writes_the_lane_the_first_one_made() {
    let mut session = armed_synth();
    perform(&mut session, 30, &[(4, cc(1, 90))]);
    assert_eq!(session.document().tracks[0].lanes.len(), 1);
    let lane = session.document().tracks[0].lanes[0].id;

    perform_at(&mut session, MusicalTime::BEAT * 16, 30, &[(4, cc(1, 10))]);
    let track = &session.document().tracks[0];
    assert_eq!(track.lanes.len(), 1, "the second pass added a second lane");
    assert_eq!(track.lanes[0].id, lane, "…or replaced the first one");
    let lane = &track.lanes[0];
    let has = |v: f64| lane.curve.points().iter().any(|p| p.value == v);
    assert!(has(90.0) && has(10.0), "two passes on the one lane");
    assert_eq!(
        lane.value_at(MusicalTime::BEAT * 12),
        Some(0.0),
        "and at rest between them"
    );
}

#[test]
fn audio_that_arrives_can_be_looked_at() {
    // The waveform is made when the audio arrives, not when a surface asks: a
    // timeline draws sixty times a second and must never be the thing that
    // decodes a file.
    let mut session = Session::new(Config::default());
    let take = 7;
    let mut samples = vec![0.0f32; 4800];
    samples[1000] = 0.9;
    samples[1001] = -0.5;
    session.adopt_take(take, vec![samples]);

    let source = AudioSource::Take(take);
    let peaks = session
        .waveforms()
        .of(&source)
        .expect("no waveform for a take just adopted");
    assert_eq!(peaks.frames(), 4800);

    let (lo, hi) = peaks.span(0, 4800);
    assert_eq!(
        (lo, hi),
        (-0.5, 0.9),
        "the whole take's extremes are the samples put in it"
    );
    let quiet = peaks.span(2000, 4800);
    assert_eq!(quiet, (0.0, 0.0), "the silent half is drawn as silence");

    // Audio this session is not holding has no waveform, and that is the same
    // answer for "not loaded yet" and "the file is gone" — a caller draws an
    // empty clip either way, which is what an unreadable source sounds like.
    assert!(session.waveforms().of(&AudioSource::Take(8)).is_none());
    assert!(session
        .waveforms()
        .of(&AudioSource::File("/nowhere.wav".into()))
        .is_none());
}

#[test]
fn audio_read_from_disk_is_summarised_too() {
    // The other way audio arrives. A file is read on the republish that first
    // names it, and the waveform has to be made there rather than the first
    // time somebody draws the clip — which is inside a frame.
    let dir = scratch("wave-file");
    let path = dir.join("tone.wav");
    let samples: Vec<f32> = (0..4800)
        .map(|i| if i == 100 { 0.75 } else { 0.0 })
        .collect();
    applause_audio_file::write(&path, &samples, 48_000).expect("write the wav");

    let mut session = Session::new(Config::default());
    let track = TrackId(1);
    session.edit_all([
        TrackCommand::Add {
            id: track,
            kind: TrackKind::Audio,
            name: "Gtr".into(),
        }
        .into(),
        ClipCommand::AddAudio {
            track,
            clip: ClipId(1),
            source: AudioSource::File(path.clone()),
            start: MusicalTime::ZERO,
            len: MusicalTime::BEAT * 4,
            offset_samples: 0,
        }
        .into(),
    ]);

    let peaks = session
        .waveforms()
        .of(&AudioSource::File(path))
        .expect("a file the project names and the session read has no waveform");
    assert_eq!(peaks.frames(), 4800);
    let (_, hi) = peaks.span(0, 4800);
    assert!(
        (hi - 0.75).abs() < 0.01,
        "the spike in the file is not in its waveform: {hi}"
    );
}

#[test]
fn an_input_choice_does_not_outlive_its_track() {
    // Ids come from a counter, so a stale entry is not harmless: a later track
    // handed the same number would inherit a routing nobody chose for it, and
    // would record from the wrong socket with nothing on screen to say why.
    let mut session = Session::new(Config::default());
    let track = TrackId(1);
    session.edit(TrackCommand::Add {
        id: track,
        kind: TrackKind::Audio,
        name: "Vox".into(),
    });
    session.set_track_input(track, Some(vec![4, 5]));
    assert_eq!(session.record_plan().inputs_for(track), [4, 5]);

    session.edit(TrackCommand::Remove { id: track });
    assert!(
        session.record_plan().track_inputs.is_empty(),
        "the choice outlived the track it was about"
    );

    // And an undo brings the track back with the *default* input rather than
    // with a routing it silently kept.
    session.undo();
    assert_eq!(
        session.record_plan().inputs_for(track),
        session.record_plan().inputs,
        "a track that came back kept a choice the plan had already forgotten"
    );
}

#[test]
fn an_input_choice_does_not_follow_the_user_into_another_project() {
    // Every project numbers its tracks from 1, so "drop the choices whose
    // track is gone" keeps them all when the next project is opened: its
    // track 1 recorded from wherever the last project's track 1 did.
    let dir = scratch("inputs-open");
    let path = dir.join("Other.applause");
    let mut other = Session::new(Config::default());
    other.edit(TrackCommand::Add {
        id: TrackId(1),
        kind: TrackKind::Audio,
        name: "Guitar".into(),
    });
    other.save(&path).expect("save");

    let mut session = Session::new(Config::default());
    session.edit(TrackCommand::Add {
        id: TrackId(1),
        kind: TrackKind::Audio,
        name: "Vox".into(),
    });
    session.set_track_input(TrackId(1), Some(vec![4]));
    let before = session.documents();

    session.open(&path, &dir.join("work")).expect("open");
    assert!(
        session.record_plan().track_inputs.is_empty(),
        "the opened project inherited the last one's routing: {:?}",
        session.record_plan().track_inputs
    );
    assert_eq!(session.documents(), before + 1, "an open is a new document");

    // A save is not: the frontend tells "saved elsewhere" from "a different
    // project" by this count.
    session.set_track_input(TrackId(1), Some(vec![2]));
    session.save(&dir.join("Renamed.applause")).expect("save");
    assert_eq!(session.documents(), before + 1);
    assert_eq!(session.record_plan().inputs_for(TrackId(1)), [2]);

    session.new_project();
    assert!(session.record_plan().track_inputs.is_empty());
    assert_eq!(session.documents(), before + 2);
}

// ---------------------------------------------------------------------------
// Audition — a note under a pointer
// ---------------------------------------------------------------------------

/// A synth on a track with nothing on the timeline, so anything heard here was
/// played by hand.
fn silent_synth() -> Session {
    let mut session = Session::new(Config::default());
    session.edit_all([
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
    session
}

/// Render `blocks` and report the loudest sample anywhere in them.
///
/// Not [`loudest`], which measures only the tail: a preview is asked about
/// while it is being held, and its attack is part of the answer.
fn peak_over(session: &mut Session, blocks: usize) -> f32 {
    let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
    let mut peak = 0.0f32;
    for _ in 0..blocks {
        session.render(&mut l, &mut r);
        for j in 0..BLOCK {
            peak = peak.max(l[j].abs()).max(r[j].abs());
        }
    }
    peak
}

#[test]
fn a_key_clicked_in_a_roll_sounds_without_arming_or_rolling() {
    // Neither armed nor playing, which is the state a piano roll is used in.
    // Anything that made a preview depend on either would be a preview you have
    // to prepare for, and preparing for it changes what the next take contains.
    let mut session = silent_synth();
    let track = session.document().tracks[0].id;
    assert!(!session.transient().playing);
    assert!(!session.document().tracks[0].arm);

    session.audition(Some(Audition {
        track,
        pitch: 60,
        velocity: 0.8,
        channel: 0,
    }));
    assert!(
        peak_over(&mut session, 40) > 0.01,
        "clicking a key made no sound"
    );

    // Letting go stops it. Measured on the *tail* (`loudest` looks at the last
    // quarter of what it renders), because the samples right after a release
    // are the note that was correctly sounding a moment ago.
    session.audition(None);
    assert!(
        loudest(&mut session, 400) < 0.001,
        "the note went on sounding after the key came up"
    );
}

#[test]
fn holding_the_same_key_says_nothing_new() {
    // The contract that lets a surface call this every frame: a repeat is not
    // an event. Observable from here as the level being *kept* rather than as
    // a message not sent, which is the same fact from the only side that can
    // see it.
    let mut session = silent_synth();
    let track = session.document().tracks[0].id;
    let note = Audition {
        track,
        pitch: 60,
        velocity: 0.8,
        channel: 0,
    };

    for _ in 0..60 {
        session.audition(Some(note));
    }
    assert_eq!(session.auditioning(), Some(note));

    session.audition(None);
    assert_eq!(session.auditioning(), None);
}

#[test]
fn a_preview_played_during_a_pass_is_not_recorded() {
    // Drawing or clicking a note while the tape rolls must not put an extra
    // note in the take.
    let mut session = armed_synth();
    let track = session.document().tracks[0].id;
    session.transport(TransientCommand::SetRecording { recording: true });
    let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
    for _ in 0..8 {
        session.render(&mut l, &mut r);
    }
    session.transport(TransientCommand::Play);

    session.audition(Some(Audition {
        track,
        pitch: 72,
        velocity: 0.8,
        channel: 0,
    }));
    for _ in 0..20 {
        session.render(&mut l, &mut r);
    }
    // It really did sound — this is not a test of a broken preview.
    assert!(
        peak_over(&mut session, 20) > 0.01,
        "the preview never sounded"
    );
    session.audition(None);

    session.transport(TransientCommand::Stop);
    session.transport(TransientCommand::SetRecording { recording: false });
    session.absorb_takes();

    let notes: Vec<_> = session.document().tracks[0]
        .clips
        .iter()
        .flat_map(|c| c.notes.iter())
        .collect();
    assert!(
        notes.is_empty(),
        "a previewed note was recorded into the take: {notes:?}"
    );
}

#[test]
fn panic_silences_a_held_key_until_it_is_let_go() {
    // Panic wins for as long as the gesture lasts, and the two sides agree
    // about that without saying anything to each other: neither forgets the
    // level, so a client still holding the key is still *asking* for a note the
    // engine has stopped — and asking again changes nothing. Letting go and
    // pressing again is a change, and a change is heard.
    let mut session = silent_synth();
    let track = session.document().tracks[0].id;
    let note = Audition {
        track,
        pitch: 60,
        velocity: 0.8,
        channel: 0,
    };

    session.audition(Some(note));
    assert!(peak_over(&mut session, 40) > 0.01);
    session.panic();
    assert!(
        loudest(&mut session, 400) < 0.001,
        "panic did not silence the preview"
    );
    // **Neither side forgets.** This field mirrors the engine's, and a panic
    // that cleared one of them would make the next identical level look like a
    // change to this side and like a repeat to the other — a key that cannot be
    // pressed again until it has been let go, for reasons nothing on screen
    // could explain.
    assert_eq!(
        session.auditioning(),
        Some(note),
        "panic forgot a key still being held"
    );

    session.audition(Some(note));
    assert!(
        peak_over(&mut session, 40) < 0.001,
        "the preview came back after a panic"
    );

    // With a block rendered in between, because that is the resolution
    // everything here has: a release and a press that both land between two
    // blocks are one unchanged level, and the audio thread hears nothing. That
    // is 1.3 ms at this block size, which is faster than a hand.
    session.audition(None);
    peak_over(&mut session, 2);
    session.audition(Some(note));
    assert!(
        peak_over(&mut session, 40) > 0.01,
        "the key could not be pressed again"
    );
}

#[test]
fn a_preview_of_a_track_that_is_not_there_is_simply_not_heard() {
    // A surface can ask for a track that has just been deleted — an undo lands
    // between the press and the frame that reports it. Nothing sounds, and
    // nothing goes wrong.
    let mut session = silent_synth();
    session.audition(Some(Audition {
        track: TrackId(99),
        pitch: 60,
        velocity: 0.8,
        channel: 0,
    }));
    assert!(peak_over(&mut session, 40) < 0.001);
}

// ---------------------------------------------------------------------------
// Where the playhead goes when you stop
// ---------------------------------------------------------------------------

/// Roll a while from `from`, then stop, and say where the playhead ended up.
fn play_then_stop(mode: applause_model::prefs::OnStop, from: MusicalTime) -> MusicalTime {
    let mut session = one_note();
    session.prefer(applause_model::prefs::PrefsCommand::SetOnStop { mode });
    session.transport(TransientCommand::Locate { at: from });
    session.transport(TransientCommand::Play);
    loudest(&mut session, 60);
    session.poll();
    let rolled = session.transient().playhead;
    assert!(rolled > from, "the transport moved before it was stopped");
    session.transport(TransientCommand::Stop);
    session.transient().playhead
}

#[test]
fn stopping_can_stay_where_it_stopped() {
    use applause_model::prefs::OnStop;
    let at = play_then_stop(OnStop::KeepGoing, MusicalTime::BEAT);
    assert!(
        at > MusicalTime::BEAT,
        "KeepGoing leaves the playhead alone, got {at:?}"
    );
}

#[test]
fn stopping_can_return_to_where_the_pass_began() {
    // The default, and the one a musician working on a passage wants: press
    // play, listen, stop, press play again and hear the same thing.
    use applause_model::prefs::OnStop;
    let at = play_then_stop(OnStop::ReturnToPlayStart, MusicalTime::BEAT * 2);
    assert_eq!(at, MusicalTime::BEAT * 2, "back to where this pass started");
}

#[test]
fn stopping_can_return_to_the_start_of_the_song() {
    use applause_model::prefs::OnStop;
    let at = play_then_stop(OnStop::ReturnToStart, MusicalTime::BEAT * 2);
    assert_eq!(at, MusicalTime::ZERO);
}

#[test]
fn stopping_a_transport_that_was_not_rolling_moves_nothing() {
    // A stop pressed when already stopped is not a rewind — otherwise the
    // button becomes a second "return to start" by accident.
    use applause_model::prefs::OnStop;
    let mut session = one_note();
    session.prefer(applause_model::prefs::PrefsCommand::SetOnStop {
        mode: OnStop::ReturnToStart,
    });
    session.transport(TransientCommand::Locate {
        at: MusicalTime::BEAT * 4,
    });
    session.transport(TransientCommand::Stop);
    assert_eq!(session.transient().playhead, MusicalTime::BEAT * 4);
}

#[test]
fn the_projects_preferences_are_saved_with_it() {
    // The metronome, the count-in, the monitor folds, the grid and the
    // quantize size are saved with the project.
    use applause_model::prefs::{OnStop, PrefsCommand};
    let dir = scratch("prefs-round-trip");
    let path = dir.join("song.applause");

    let mut session = one_note();
    session.prefer(PrefsCommand::SetMetronome { on: true });
    session.prefer(PrefsCommand::SetSnap {
        grid: MusicalTime::note(32),
    });
    session.prefer(PrefsCommand::SetOnStop {
        mode: OnStop::KeepGoing,
    });
    session.save(&path).expect("save");

    let mut opened = Session::new(Config::default());
    opened.open(&path, &dir).expect("open");
    assert!(
        opened.prefs().metronome,
        "the metronome did not travel with the project"
    );
    assert_eq!(opened.prefs().snap, MusicalTime::note(32));
    assert_eq!(opened.prefs().on_stop, OnStop::KeepGoing);
}

#[test]
fn a_project_written_before_preferences_existed_opens_with_the_defaults() {
    // Missing is not an error, and neither is malformed: older projects have
    // no `prefs.json`, and a preference file is never worth refusing to open a
    // song over.
    let dir = scratch("prefs-absent");
    let path = dir.join("old.applause");
    let mut session = one_note();
    session.prefer(applause_model::prefs::PrefsCommand::SetMetronome { on: true });
    session.save(&path).expect("save");

    // Corrupt the sidecar the way a half-written file or a hand edit would.
    let work = scratch("prefs-absent-work");
    applause_model::package::open(&path, &work).expect("opens");
    std::fs::write(work.join("prefs.json"), b"{ not json").ok();

    let mut opened = Session::new(Config::default());
    opened.open(&path, &work).expect("still opens");
    assert!(
        opened.document().tracks.len() == 1,
        "the song is what matters and it loaded"
    );
}

// ---------------------------------------------------------------------------
// What the operator hears: the metronome, the count-in, the monitor section
// ---------------------------------------------------------------------------

/// Play `blocks` blocks and hand back the left channel.
fn listen(session: &mut Session, blocks: usize) -> Vec<f32> {
    let (mut l, mut r) = ([0.0f32; BLOCK], [0.0f32; BLOCK]);
    let mut out = Vec::with_capacity(blocks * BLOCK);
    for _ in 0..blocks {
        session.render(&mut l, &mut r);
        out.extend_from_slice(&l);
    }
    out
}

/// Where each click starts: it opens on `sin(0)`, so the sound begins one
/// sample after, and between clicks an empty project is exactly silent.
fn clicks(x: &[f32]) -> Vec<usize> {
    (1..x.len())
        .filter(|&i| x[i] != 0.0 && x[i - 1] == 0.0)
        .map(|i| i - 1)
        .collect()
}

/// At 120 bpm and 48 kHz, one beat.
const BEAT_SAMPLES: usize = 24_000;

#[test]
fn the_metronome_clicks_on_every_beat_once_it_is_on() {
    let mut session = Session::new(Config::default());
    session.transport(TransientCommand::Play);
    assert!(
        listen(&mut session, 800).iter().all(|&s| s == 0.0),
        "off unless asked for"
    );
    session.transport(TransientCommand::Stop);
    session.transport(TransientCommand::Locate {
        at: MusicalTime::ZERO,
    });

    session.prefer(PrefsCommand::SetMetronome { on: true });
    session.transport(TransientCommand::Play);
    let heard = listen(&mut session, 1600); // 102 400 samples: five beats
    assert_eq!(
        clicks(&heard),
        [
            0,
            BEAT_SAMPLES,
            2 * BEAT_SAMPLES,
            3 * BEAT_SAMPLES,
            4 * BEAT_SAMPLES
        ]
    );

    session.prefer(PrefsCommand::SetMetronome { on: false });
    assert!(
        listen(&mut session, 800).iter().all(|&s| s == 0.0),
        "and off again"
    );
}

#[test]
fn the_click_is_not_in_a_bounce() {
    let mut session = Session::new(Config::default());
    session.prefer(PrefsCommand::SetMetronome { on: true });
    let (l, r) = session.bounce(MusicalTime::ZERO, MusicalTime::BEAT * 4);
    assert!(!l.is_empty());
    assert!(l.iter().chain(&r).all(|&s| s == 0.0));
}

#[test]
fn a_recording_pass_counts_in_then_rolls() {
    let mut session = Session::new(Config::default());
    session.prefer(PrefsCommand::SetCountIn { bars: 1 });
    session.transport(TransientCommand::SetRecording { recording: true });
    session.transport(TransientCommand::Play);

    // A bar of 4/4 at 120 bpm is 96 000 samples — 1500 blocks.
    let count = listen(&mut session, 1400);
    assert!(!session.engine_playing(), "held for the count");
    assert_eq!(session.engine_playhead(), 0);
    assert!(
        session.transient().playing,
        "while the session already says rolling — the pass has begun"
    );
    assert_eq!(
        clicks(&count),
        [0, BEAT_SAMPLES, 2 * BEAT_SAMPLES, 3 * BEAT_SAMPLES],
        "the metronome is off, and the count clicks anyway"
    );

    listen(&mut session, 200);
    assert!(session.engine_playing(), "the count is over");
    assert_eq!(session.engine_playhead(), 100 * BLOCK as u64);
}

#[test]
fn only_a_recording_pass_counts_in() {
    let mut session = Session::new(Config::default());
    session.prefer(PrefsCommand::SetCountIn { bars: 2 });
    session.transport(TransientCommand::Play);
    listen(&mut session, 2);
    assert!(session.engine_playing(), "playback starts at once");
    assert_eq!(
        session.engine_playhead(),
        2 * BLOCK as u64,
        "from the first block"
    );
}

#[test]
fn cutting_the_monitor_silences_the_speakers_and_not_the_bounce() {
    let mut session = one_note();
    session.transport(TransientCommand::Play);
    let open = listen(&mut session, 150);
    assert!(open.iter().any(|&s| s.abs() > 0.01), "the note is heard");

    session.prefer(PrefsCommand::SetMonitorMute { on: true });
    listen(&mut session, 75); // the cut glides rather than clicks
    assert!(
        listen(&mut session, 75).iter().all(|&s| s == 0.0),
        "and then the speakers are silent"
    );

    let (l, _) = session.bounce(MusicalTime::ZERO, MusicalTime::BEAT * 2);
    assert!(
        l.iter().any(|&s| s.abs() > 0.01),
        "a bounce renders the mix, not the monitor"
    );
}

#[test]
fn a_project_opens_with_its_metronome() {
    let dir = scratch("metronome-saved");
    let path = dir.join("Click.applause");
    let mut session = Session::new(Config::default());
    session.prefer(PrefsCommand::SetMetronome { on: true });
    session.save(&path).expect("save");

    let mut opened = Session::new(Config::default());
    opened.open(&path, &dir).expect("open");
    assert!(opened.prefs().metronome, "the preference came back");
    opened.transport(TransientCommand::Play);
    assert_eq!(
        clicks(&listen(&mut opened, 400)),
        [0, BEAT_SAMPLES],
        "and so did the click — the program was rebuilt with it"
    );
}

// ---------------------------------------------------------------------------
// Recorded audio, saved
// ---------------------------------------------------------------------------

/// **A session keeps to itself.** Nothing told it where takes go, so it does
/// not go looking: the file is in a temp folder of the session's own, and goes
/// when the session does.
#[test]
fn a_take_is_given_a_file_in_the_sessions_own_folder_which_goes_with_it() {
    let dir = scratch("take-own-folder");
    let mut session = Session::new(Config::default());
    session.edit(TrackCommand::Add {
        id: TrackId(1),
        kind: TrackKind::Audio,
        name: "vox".into(),
    });
    session.adopt_take(7, vec![vec![0.5f32; 4_800]]);
    session.edit(ClipCommand::AddAudio {
        track: TrackId(1),
        clip: ClipId(2),
        source: AudioSource::Take(7),
        start: MusicalTime::ZERO,
        len: MusicalTime::BEAT,
        offset_samples: 0,
    });
    session.save(&dir.join("Song.applause")).expect("save");

    let AudioSource::File(file) = session.document().tracks[0].audio_clips[0].source.clone() else {
        panic!("saving gives the take a file");
    };
    assert!(file.is_file(), "{} was written", file.display());
    assert!(
        file.starts_with(std::env::temp_dir()),
        "a session nobody told about the machine wrote a take outside the temp \
         directory: {}",
        file.display()
    );
    assert!(
        !file.starts_with(applause_session::sources::cache_dir()),
        "…into the user's cache, which is the application's: {}",
        file.display()
    );

    // Another session's folder is another folder.
    let other = Session::new(Config::default());
    drop(other);
    assert!(
        file.is_file(),
        "one session going does not take another's takes"
    );

    drop(session);
    assert!(!file.exists(), "the folder goes with its session");
}

/// A take is audio the session recorded — it exists in memory until a save
/// gives it a file. Saving has to do that, or reopening the project finds the
/// clip and not the audio.
#[test]
fn a_recorded_take_survives_a_save_and_reopen() {
    for name in ["Take.applause", "TakeFolder.applause"] {
        let dir = scratch(&format!("take-saved-{name}"));
        let path = dir.join(name);
        if name.contains("Folder") {
            std::fs::create_dir_all(&path).expect("a folder package");
        }

        let mut session = Session::new(Config::default());
        session.set_takes_dir(dir.join("takes"));
        session.edit(TrackCommand::Add {
            id: TrackId(1),
            kind: TrackKind::Audio,
            name: "vox".into(),
        });
        let take = 7;
        session.adopt_take(take, vec![vec![0.5f32; 48_000], vec![-0.25f32; 48_000]]);
        session.edit(ClipCommand::AddAudio {
            track: TrackId(1),
            clip: ClipId(2),
            source: AudioSource::Take(take),
            start: MusicalTime::ZERO,
            len: MusicalTime::BEAT * 2,
            offset_samples: 0,
        });
        let before = session.bounce(MusicalTime::ZERO, MusicalTime::BEAT);
        assert!(before.0.iter().any(|&s| s.abs() > 0.1), "the take plays");
        let report = session.save(&path).expect("save");
        assert!(
            report.is_complete(),
            "{name}: the take was left out of the package: {:?}",
            report.unpackaged
        );
        assert_eq!(
            session.bounce(MusicalTime::ZERO, MusicalTime::BEAT),
            before,
            "{name}: saving changed what the open project sounds like"
        );

        let mut opened = Session::new(Config::default());
        opened.open(&path, &dir.join("work")).expect("open");
        assert_eq!(
            opened.bounce(MusicalTime::ZERO, MusicalTime::BEAT),
            before,
            "{name}: the take did not come back with the project"
        );
    }
}

// ---------------------------------------------------------------------------
// Stems and freezing
// ---------------------------------------------------------------------------

/// An audio track playing a constant from a take, so levels are readable.
fn steady(session: &mut Session, id: u64, name: &str, level: f32) {
    session.edit(TrackCommand::Add {
        id: TrackId(id),
        kind: TrackKind::Audio,
        name: name.into(),
    });
    session.adopt_take(id, vec![vec![level; 96_000], vec![level; 96_000]]);
    session.edit(ClipCommand::AddAudio {
        track: TrackId(id),
        clip: ClipId(100 + id),
        source: AudioSource::Take(id),
        start: MusicalTime::ZERO,
        len: MusicalTime::BEAT * 4,
        offset_samples: 0,
    });
}

#[test]
fn stems_are_each_tracks_output_and_add_up_to_the_mix() {
    let dir = scratch("stems");
    let mut session = Session::new(Config::default());
    steady(&mut session, 1, "Bass", 0.5);
    steady(&mut session, 2, "Keys/Pad", 0.25);
    session.edit(TrackCommand::SetGain {
        id: TrackId(1),
        db: -6.0,
    });

    let (mix_l, mix_r) = session.bounce(MusicalTime::ZERO, MusicalTime::BEAT);
    let paths = session
        .export_stems(&dir, MusicalTime::ZERO, MusicalTime::BEAT)
        .expect("stems");
    let names: Vec<String> = paths
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["01-Bass.wav", "02-Keys_Pad.wav"], "in track order");

    let stems: Vec<Vec<Vec<f32>>> = paths
        .iter()
        .map(|p| {
            applause_audio_file::read_channels(p)
                .expect("a stem reads")
                .0
        })
        .collect();
    for stem in &stems {
        assert_eq!(stem.len(), 2, "stereo");
        assert_eq!(stem[0].len(), mix_l.len(), "as long as the bounce");
    }
    for j in 0..mix_l.len() {
        assert!((stems[0][0][j] + stems[1][0][j] - mix_l[j]).abs() < 1e-6);
        assert!((stems[0][1][j] + stems[1][1][j] - mix_r[j]).abs() < 1e-6);
    }
    assert!(
        stems[0][0][1000] < stems[1][0][1000] * 2.0 + 1e-3 && stems[0][0][1000] > 0.0,
        "the bass is a stem after its −6 dB fader"
    );
}

/// The largest difference between two renders.
fn worst(a: &[f32], b: &[f32]) -> f32 {
    assert_eq!(a.len(), b.len());
    a.iter().zip(b).fold(0.0, |m, (x, y)| m.max((x - y).abs()))
}

#[test]
fn a_frozen_track_sounds_the_same_and_thaws_on_undo() {
    let mut session = one_note();
    // A fader and a pan the freeze must leave working rather than bake in.
    session.edit(TrackCommand::SetGain {
        id: TrackId(1),
        db: -6.0,
    });
    let before = session.bounce(MusicalTime::ZERO, MusicalTime::BEAT * 4);
    assert!(before.0.iter().any(|&s| s.abs() > 0.01), "the note plays");

    let events = session.freeze(TrackId(1)).expect("freeze");
    assert!(!events.is_empty());
    let track = session.document().tracks[0].clone();
    assert!(
        track.instrument.as_ref().unwrap().bypass,
        "the synth is bypassed"
    );
    assert!(
        track.clips.iter().all(|c| c.muted),
        "the MIDI is kept, muted"
    );
    assert_eq!(track.audio_clips.len(), 1, "and the render is on the track");
    assert_eq!(track.gain_db, -6.0, "the fader is untouched");

    let after = session.bounce(MusicalTime::ZERO, MusicalTime::BEAT * 4);
    assert!(
        worst(&before.0, &after.0) < 1e-4 && worst(&before.1, &after.1) < 1e-4,
        "a frozen track sounds the same: {}",
        worst(&before.0, &after.0)
    );

    session.undo();
    let thawed = session.document().tracks[0].clone();
    assert!(!thawed.instrument.as_ref().unwrap().bypass);
    assert!(thawed.audio_clips.is_empty());
    assert!(thawed.clips.iter().all(|c| !c.muted));
}

#[test]
fn a_track_other_tracks_feed_is_not_frozen() {
    use applause_model::routing::{Route, RoutingCommand};
    let mut session = one_note();
    session.edit(TrackCommand::Add {
        id: TrackId(2),
        kind: TrackKind::Bus,
        name: "verb".into(),
    });
    session.edit(PluginCommand::Insert {
        track: TrackId(2),
        slot: PluginSlot::Fx(0),
        id: ProcessorId(2),
        plugin: PluginRef::Builtin(BuiltinId::Reverb),
    });
    session.edit(RoutingCommand::SetRoute {
        id: TrackId(1),
        route: Route::Track(TrackId(2)),
    });
    let why = session.freeze(TrackId(2)).expect_err("refused");
    assert!(why.contains("fed by other tracks"), "{why}");
    assert!(
        !session.document().tracks[1].fx[0].bypass,
        "and nothing was changed"
    );
}

// ---------------------------------------------------------------------------
// MIDI files
// ---------------------------------------------------------------------------

#[test]
fn midi_goes_out_to_a_file_and_comes_back_with_its_tempo() {
    use applause_model::tempo::TempoCommand;
    let dir = scratch("midi-round-trip");
    let path = dir.join("song.mid");
    let mut session = one_note();
    session.edit(TempoCommand::Set { bpm: 128.0 });
    session.edit(TempoCommand::SetTimeSignature {
        at: MusicalTime::BEAT * 4,
        numer: 7,
        denom: 8,
    });
    session.export_midi(&path).expect("export");

    let mut fresh = Session::new(Config::default());
    let events = fresh.import_midi(&path).expect("import");
    assert!(!events.is_empty());
    let doc = fresh.document();
    assert_eq!(doc.tracks.len(), 1);
    let track = &doc.tracks[0];
    assert_eq!(track.name, "synth", "the track's own name came back");
    assert_eq!(track.kind, TrackKind::Midi);
    let clip = &track.clips[0];
    assert_eq!(clip.start, MusicalTime::ZERO);
    assert_eq!(clip.len, MusicalTime::BEAT * 4, "a whole bar");
    assert_eq!(clip.notes.len(), 1);
    let note = &clip.notes[0];
    assert_eq!(
        (note.pitch, note.start, note.len),
        (60, MusicalTime::ZERO, MusicalTime::BEAT * 2),
        "on exactly the ticks it left from"
    );
    assert!((note.velocity - 1.0).abs() < 0.01);
    assert_eq!(
        doc.tempo,
        session.document().tempo,
        "an empty project takes the file's tempo map"
    );

    // One undo step takes the whole import away.
    fresh.undo();
    assert!(fresh.document().tracks.is_empty());
}

#[test]
fn the_pedal_and_the_wheel_in_a_midi_file_are_lanes() {
    let path = scratch("midi-pedal").join("song.mid");
    let mut bytes = b"MThd\0\0\0\x06\0\0\0\x01\0\x60MTrk\0\0\0".to_vec();
    let track = [
        0, 0x90, 60, 100, 0, 0xB0, 64, 127, 48, 0xE0, 0, 96, 48, 0xB0, 64, 0, 0, 0x80, 60, 0, 0,
        0xFF, 0x2F, 0,
    ];
    bytes.push(track.len() as u8);
    bytes.extend(track);
    std::fs::write(&path, bytes).unwrap();

    let mut session = Session::new(Config::default());
    session.import_midi(&path).expect("import");
    let lanes = &session.document().tracks[0].lanes;
    let targets: Vec<_> = lanes.iter().map(|l| l.target).collect();
    assert_eq!(
        targets,
        [
            applause_model::automation::AutomationTarget::MidiCc { controller: 64 },
            applause_model::automation::AutomationTarget::PitchBend
        ]
    );
    let at = |lane: usize, beats: f64| lanes[lane].value_at(MusicalTime::from_beats(beats)).unwrap();
    assert_eq!((at(0, 0.0), at(0, 0.9), at(0, 1.5)), (127.0, 127.0, 0.0));
    assert_eq!((at(1, 0.6), at(1, 3.0)), (4096.0, 4096.0));
}

#[test]
fn a_midi_file_holds_what_is_heard() {
    // A clip laid over the first one: the file gets the top one's note where
    // they overlap, as the speakers do.
    let dir = scratch("midi-heard");
    let path = dir.join("heard.mid");
    let mut session = one_note();
    session.edit(ClipCommand::AddMidi {
        track: TrackId(1),
        clip: ClipId(20),
        start: MusicalTime::BEAT,
        len: MusicalTime::BEAT * 4,
    });
    session.edit(NoteCommand::Add {
        track: TrackId(1),
        clip: ClipId(20),
        note: NoteId(21),
        pitch: 67,
        start: MusicalTime::ZERO,
        len: MusicalTime::BEAT,
        velocity: 1.0,
    });
    session.export_midi(&path).expect("export");

    let song = applause_midi::smf::read(&std::fs::read(&path).unwrap()).unwrap();
    let notes: Vec<(u8, f64, f64)> = song.tracks[0]
        .notes
        .iter()
        .map(|n| (n.pitch, n.start_beats, n.len_beats))
        .collect();
    assert_eq!(notes, [(60, 0.0, 1.0), (67, 1.0, 1.0)]);
}

#[test]
fn a_midi_file_keeps_what_is_drawn_on_each_note_both_ways() {
    use applause_model::note::{Expr, ExprPoint};
    let dir = scratch("midi-bends");
    let path = dir.join("bends.mid");
    let mut source = one_note();
    let clip = source.document().tracks[0].clips[0].id;
    let (track, len) = (TrackId(1), MusicalTime::BEAT);
    for (note, pitch) in [(NoteId(21), 64), (NoteId(22), 67)] {
        source.edit(NoteCommand::Add { track, clip, note, pitch, start: MusicalTime::ZERO, len, velocity: 1.0 });
    }
    // One up by two semitones, one tuned a little under, and one as it is.
    let points = vec![ExprPoint::new(MusicalTime::ZERO, 0.0), ExprPoint::new(len * 3 / 4, 2.0)];
    for which in [Expr::Pitch, Expr::Modulation] {
        let points = points.iter().map(|p| ExprPoint::new(p.at, p.value.min(which.range().1))).collect();
        source.edit(NoteCommand::SetExpression { track, clip, note: NoteId(21), which, points });
    }
    source.edit(NoteCommand::SetTune { track, clip, note: NoteId(22), cents: -14.0 });
    source.export_midi(&path).expect("export");

    let mut into = Session::new(Config::default());
    into.import_midi(&path).expect("import");
    let doc = into.document();
    let notes = &doc.tracks.last().unwrap().clips[0].notes;
    let of = |pitch| &notes.iter().find(|n| n.pitch == pitch).unwrap().expression;
    assert_eq!(notes.len(), 3);
    let (bent, tuned, plain) = (of(64), of(67), of(60));
    for (beat, up) in [(0.0, 0.0), (0.375, 1.0), (0.75, 2.0), (0.9, 2.0)] {
        let is = bent.value(Expr::Pitch, MusicalTime::from_beats(beat));
        assert!((is - up).abs() < 0.1, "{is} at {beat}");
    }
    assert!(bent.value(Expr::Modulation, len) > 0.95);
    // A few points, and not the hundred that the file is made of.
    assert!(bent.pitch.len() < 6, "{:?}", bent.pitch);
    assert_eq!((tuned.tune, tuned.pitch.len()), (-14.0, 0));
    assert!(plain.pitch.is_empty() && plain.modulation.is_empty() && plain.tune == 0.0);
}

#[test]
fn a_midi_file_keeps_the_channels_of_the_notes_both_ways() {
    let dir = scratch("midi-channels");
    let path = dir.join("channels.mid");
    let mut source = one_note();
    let first = source.document().tracks[0].clips[0].clone();
    source.edit(NoteCommand::Add {
        track: TrackId(1),
        clip: first.id,
        note: NoteId(21),
        pitch: 67,
        start: MusicalTime::ZERO,
        len: MusicalTime::BEAT,
        velocity: 1.0,
    });
    source.edit(NoteCommand::SetChannel {
        track: TrackId(1),
        clip: first.id,
        note: NoteId(21),
        channel: 9,
    });
    source.export_midi(&path).expect("export");

    let mut song = one_note();
    song.import_midi(&path).expect("import");
    let tracks = &song.document().tracks;
    assert_eq!(tracks.len(), 2, "one track, whatever the channels of its notes");
    let mut channels: Vec<(u8, u8)> = (tracks[1].clips[0].notes.iter())
        .map(|n| (n.pitch, n.expression.channel))
        .collect();
    channels.sort_unstable();
    assert_eq!(channels, [(60, 0), (67, 9)]);
}

/// Every other message goes out to a file and comes back where it was.
#[test]
fn a_midi_file_keeps_controllers_programs_and_how_keys_were_held_both_ways() {
    use applause_model::automation::{AutomationCommand, Message};
    use applause_model::curve::Interp;
    use applause_model::note::{Expr, ExprPoint, Join};
    let path = scratch("midi-messages").join("all.mid");
    let mut source = one_note();
    let (track, clip) = (TrackId(1), source.document().tracks[0].clips[0].id);
    let note = NoteId(21);
    source.edit(NoteCommand::Add {
        track,
        clip,
        note,
        pitch: 67,
        start: MusicalTime::ZERO,
        len: MusicalTime::BEAT,
        velocity: 1.0,
    });
    source.edit(NoteCommand::SetChannel { track, clip, note, channel: 4 });
    source.edit(NoteCommand::SetRelease { track, clip, note, release: 100.0 / 127.0 });
    let held = Join { interp: Interp::Hold, ..Join::STRAIGHT };
    let points = [(0.0, 0.0), (0.25, 20.0 / 127.0), (0.5, 90.0 / 127.0)];
    let points = points.map(|(at, v)| ExprPoint::new(MusicalTime::from_beats(at), v).joined(held));
    let which = Expr::Pressure;
    source.edit(NoteCommand::SetExpression { track, clip, note, which, points: points.into() });
    let lanes = [
        (Message::Program.on(Some(4)), [40.0, 41.0]),
        (Message::Cc { controller: 74 }.on(Some(4)), [1.0, 2.0]),
        (Message::PitchBend.on(Some(4)), [-8192.0, 100.0]),
        (Message::Aftertouch.on(None), [3.0, 90.0]),
    ];
    for (n, (target, values)) in lanes.into_iter().enumerate() {
        let lane = applause_model::ids::LaneId(100 + n as u64);
        source.edit(AutomationCommand::AddLane { track, lane, target, default: 0.0, scale: None });
        for (beat, value) in values.into_iter().enumerate() {
            source.edit(AutomationCommand::SetPoint {
                track,
                lane,
                at: MusicalTime::BEAT * beat as i64,
                value,
                interp: Interp::Hold,
                tension: 0.0,
            });
        }
    }
    source.export_midi(&path).expect("export");

    let mut song = Session::new(Config::default());
    song.import_midi(&path).expect("import");
    let t = &song.document().tracks[0];
    let n = t.clips[0].notes.iter().find(|n| n.pitch == 67).unwrap();
    assert!((n.expression.release - 100.0 / 127.0).abs() < 1e-6);
    assert_eq!(n.expression.pressure, points);
    let read = |target| {
        let lane = t.lanes.iter().find(|l| l.target == target);
        let lane = lane.unwrap_or_else(|| panic!("no {target:?} in {:?}", t.lanes));
        [0.0, 1.0].map(|b| lane.value_at(MusicalTime::from_beats(b)).unwrap())
    };
    for (target, values) in &lanes[..3] {
        assert_eq!(read(*target), *values);
    }
    // One that was for every channel is for each of those there are.
    for channel in [0, 4] {
        assert_eq!(read(Message::Aftertouch.on(Some(channel))), [3.0, 90.0]);
    }
}

#[test]
fn importing_into_a_song_keeps_the_songs_tempo() {
    use applause_model::tempo::TempoCommand;
    let dir = scratch("midi-into-a-song");
    let path = dir.join("part.mid");
    let mut source = one_note();
    source.edit(TempoCommand::Set { bpm: 90.0 });
    source.export_midi(&path).expect("export");

    let mut song = one_note();
    let tempo = song.document().tempo.clone();
    song.import_midi(&path).expect("import");
    assert_eq!(song.document().tracks.len(), 2, "a track beside the song's");
    assert_eq!(
        song.document().tempo,
        tempo,
        "the song's tempo stays; the notes land on the same bars"
    );
}

#[test]
fn a_midi_file_dropped_on_a_track_is_one_clip_where_it_was_dropped() {
    let dir = scratch("midi-onto");
    let path = dir.join("riff.mid");
    one_note().export_midi(&path).expect("export");

    let mut song = one_note();
    let tracks = song.document().tracks.len();
    let clips = song.document().tracks[0].clips.len();
    let at = MusicalTime::BEAT * 8;
    song.import_midi_onto(&path, TrackId(1), at)
        .expect("import");
    let t = &song.document().tracks[0];
    assert_eq!(song.document().tracks.len(), tracks, "no new track");
    assert_eq!(t.clips.len(), clips + 1);
    let clip = t.clips.iter().find(|c| c.start == at).expect("at the drop");
    assert!(!clip.notes.is_empty());
    assert_eq!(clip.len.0 % (MusicalTime::BEAT * 4).0, 0, "whole bars");

    // One undo takes it all back.
    song.undo();
    assert_eq!(song.document().tracks[0].clips.len(), clips);

    // Not onto an audio track.
    song.edit(TrackCommand::Add {
        id: TrackId(50),
        kind: TrackKind::Audio,
        name: "vox".into(),
    });
    let why = song
        .import_midi_onto(&path, TrackId(50), at)
        .expect_err("refused");
    assert!(why.contains("not a MIDI track"), "{why}");
}

#[test]
fn a_file_that_is_not_midi_is_refused_out_loud() {
    let dir = scratch("midi-bad");
    let path = dir.join("notes.mid");
    std::fs::write(&path, b"not a midi file").unwrap();
    let mut session = Session::new(Config::default());
    let why = session.import_midi(&path).expect_err("refused");
    assert!(why.contains("not a MIDI file"), "{why}");
    let why = session
        .import_midi(&dir.join("nowhere.mid"))
        .expect_err("refused");
    assert!(why.contains("could not read"), "{why}");
}

// ---------------------------------------------------------------------------
// Audio files in
// ---------------------------------------------------------------------------

#[test]
fn an_imported_file_lands_where_asked_as_long_as_it_is() {
    let dir = scratch("import-audio");
    let wav = dir.join("hit.wav");
    // One second at 48 kHz: two beats at 120 bpm.
    applause_audio_file::write_stereo_f32(&wav, &[0.5; 48_000], &[0.5; 48_000], 48_000).unwrap();

    let mut session = Session::new(Config::default());
    session.edit(TrackCommand::Add {
        id: TrackId(1),
        kind: TrackKind::Audio,
        name: "drums".into(),
    });
    session
        .import_audio(TrackId(1), &wav, MusicalTime::BEAT * 2)
        .expect("import");
    let clip = &session.document().tracks[0].audio_clips[0];
    assert_eq!(clip.start, MusicalTime::BEAT * 2);
    assert_eq!(clip.len, MusicalTime::BEAT * 2, "the file's own length");

    let (l, _) = session.bounce(MusicalTime::ZERO, MusicalTime::BEAT * 4);
    let beat = 24_000;
    assert!(l[..2 * beat].iter().all(|&s| s == 0.0), "silent before it");
    assert!(
        l[2 * beat + 100..4 * beat - 100]
            .iter()
            .all(|&s| s.abs() > 0.1),
        "and heard where it is"
    );

    session.undo();
    assert!(
        session.document().tracks[0].audio_clips.is_empty(),
        "one undo step"
    );
}

#[test]
fn a_file_imported_onto_a_midi_track_gets_an_audio_track_of_its_own() {
    let dir = scratch("import-audio-midi");
    let wav = dir.join("Vocal Take.wav");
    applause_audio_file::write_stereo_f32(&wav, &[0.1; 4800], &[0.1; 4800], 48_000).unwrap();
    let mut session = one_note();
    session
        .import_audio(TrackId(1), &wav, MusicalTime::ZERO)
        .expect("import");
    let doc = session.document();
    assert_eq!(doc.tracks.len(), 2);
    assert!(
        doc.tracks[0].audio_clips.is_empty(),
        "not on the MIDI track"
    );
    assert_eq!(doc.tracks[1].kind, TrackKind::Audio);
    assert_eq!(doc.tracks[1].name, "Vocal Take");
    assert_eq!(doc.tracks[1].audio_clips.len(), 1);
}

#[test]
fn a_file_that_cannot_be_read_is_refused_with_the_reason() {
    let mut session = Session::new(Config::default());
    session.edit(TrackCommand::Add {
        id: TrackId(1),
        kind: TrackKind::Audio,
        name: "a".into(),
    });
    let why = session
        .import_audio(
            TrackId(1),
            std::path::Path::new("/nowhere/at/all.wav"),
            MusicalTime::ZERO,
        )
        .expect_err("refused");
    assert!(
        why.starts_with("could not read /nowhere/at/all.wav"),
        "{why}"
    );
    assert!(session.document().tracks[0].audio_clips.is_empty());
}

// ---------------------------------------------------------------------------
// Autosave and recovery
// ---------------------------------------------------------------------------

#[test]
fn an_autosave_recovers_as_unsaved_work_belonging_to_its_project() {
    let dir = scratch("autosave");
    let project = dir.join("Song.applause");

    let mut session = one_note();
    session.set_takes_dir(dir.join("takes"));
    session.save(&project).expect("save");
    // Work done since the save — including a recording, which only exists in
    // memory until something writes it.
    steady(&mut session, 2, "vox", 0.5);
    session.edit(TrackCommand::SetGain {
        id: TrackId(1),
        db: -3.0,
    });
    assert!(session.is_dirty());
    let heard = session.bounce(MusicalTime::ZERO, MusicalTime::BEAT);
    session.autosave(&dir.join("aside")).expect("autosave");
    assert!(session.is_dirty(), "an autosave is not a save");
    assert_eq!(session.path(), Some(project.as_path()));

    let found = applause_session::Recoverable::read(&dir.join("aside")).expect("readable");
    assert_eq!(found.project.as_deref(), Some(project.as_path()));

    let mut after_the_crash = Session::new(Config::default());
    after_the_crash
        .recover(&dir.join("aside"))
        .expect("recover");
    assert!(after_the_crash.is_dirty(), "recovered work is unsaved work");
    assert_eq!(
        after_the_crash.path(),
        Some(project.as_path()),
        "and Save puts it back where it came from"
    );
    assert_eq!(after_the_crash.document().tracks.len(), 2);
    assert_eq!(after_the_crash.document().tracks[0].gain_db, -3.0);
    assert_eq!(
        after_the_crash.bounce(MusicalTime::ZERO, MusicalTime::BEAT),
        heard,
        "it sounds as it did, the recording included"
    );
}

#[test]
fn an_untitled_project_recovers_untitled() {
    let dir = scratch("autosave-untitled");
    let mut session = one_note();
    session.autosave(&dir).expect("autosave");
    assert_eq!(
        applause_session::Recoverable::read(&dir).unwrap().project,
        None
    );
    let mut again = Session::new(Config::default());
    again.recover(&dir).expect("recover");
    assert_eq!(again.path(), None);
    assert!(again.is_dirty());
    assert!(applause_session::Recoverable::read(&dir.join("nothing-here")).is_none());
}

// ---------------------------------------------------------------------------
// Presets
// ---------------------------------------------------------------------------

/// The synth's first parameter, set.
fn tweak(session: &mut Session, value: f64) {
    session.edit(PluginCommand::SetParam {
        track: TrackId(1),
        slot: PluginSlot::Instrument,
        param: 0,
        value,
    });
}

#[test]
fn a_patch_taken_and_loaded_back_sounds_as_it_did_and_undoes_in_one_step() {
    let mut session = one_note();
    tweak(&mut session, 0.25);
    let kept = session.patch(ProcessorId(1)).expect("a patch");
    let heard = session.bounce(MusicalTime::ZERO, MusicalTime::BEAT);
    // How long a new one's release is, is said as it is put there.
    let release = (4, f64::from(0.05f32));
    assert_eq!(kept.params, [release, (0, 0.25)]);

    tweak(&mut session, 0.75);
    session.edit(PluginCommand::SetParam {
        track: TrackId(1),
        slot: PluginSlot::Instrument,
        param: 1,
        value: 0.5,
    });
    let events = session.load_patch(ProcessorId(1), kept.clone());
    assert!(!events.is_empty());
    let synth = session.document().tracks[0].instrument.clone().unwrap();
    assert_eq!(
        synth.params, kept.params,
        "every parameter is the patch's — the one it never set goes back to default"
    );
    assert_eq!(session.bounce(MusicalTime::ZERO, MusicalTime::BEAT), heard);

    session.undo();
    let synth = session.document().tracks[0].instrument.clone().unwrap();
    let before = [release, (0, 0.75), (1, 0.5)];
    assert_eq!(synth.params, before, "one undo puts it back");
    assert!(
        session.patch(ProcessorId(42)).is_none(),
        "no such processor"
    );
}

// ---------------------------------------------------------------------------
// The SoundFont player
// ---------------------------------------------------------------------------

/// [`one_note`], played by a SoundFont player on a bank written into this
/// test's own folder.
///
/// Built in one edit rather than by swapping the synth out of [`one_note`]:
/// the engine takes one program per block, so a swap queued behind the first
/// program would leave the note at time zero to the synth.
fn soundfont_note(tag: &str) -> (Session, PathBuf) {
    let dir = scratch(tag);
    let bank = dir.join("bank.sf2");
    applause_dsp::soundfont::testing::basic(&bank).expect("write a bank");
    let mut session = Session::new(Config::default());
    session.edit_all([
        Command::from(TrackCommand::Add {
            id: TrackId(1),
            kind: TrackKind::Midi,
            name: "bank".into(),
        }),
        PluginCommand::Insert {
            track: TrackId(1),
            slot: PluginSlot::Instrument,
            id: ProcessorId(2),
            plugin: PluginRef::soundfont(&bank),
        }
        .into(),
        ClipCommand::AddMidi {
            track: TrackId(1),
            clip: ClipId(10),
            start: MusicalTime::ZERO,
            len: MusicalTime::BEAT * 4,
        }
        .into(),
        NoteCommand::Add {
            track: TrackId(1),
            clip: ClipId(10),
            note: NoteId(11),
            pitch: 60,
            start: MusicalTime::ZERO,
            len: MusicalTime::BEAT * 2,
            velocity: 1.0,
        }
        .into(),
    ]);
    (session, dir)
}

#[test]
fn a_soundfont_in_the_document_is_played_by_the_engine() {
    let (mut session, _dir) = soundfont_note("sf-plays");
    assert!(session.missing_plugins().is_empty());
    session.transport(TransientCommand::Play);
    assert!(
        loudest(&mut session, 50) > 0.01,
        "the bank should be sounding"
    );
}

#[test]
fn a_soundfont_offers_its_presets_by_name() {
    let (session, _dir) = soundfont_note("sf-presets");
    let params = session.params(ProcessorId(2));
    let preset = params
        .iter()
        .find(|p| p.id == applause_dsp::soundfont::param::PRESET)
        .expect("a preset parameter");
    let names: Vec<&str> = preset.choices.iter().map(|(_, n)| n.as_str()).collect();
    assert_eq!(names, ["000:000 Sine", "128:000 Drum"]);
}

#[test]
fn another_soundfont_file_in_the_slot_keeps_the_patch() {
    // Heard rather than asked: what the list of parameters says is from before
    // the document's values were put on the new player.
    let repointed = |name: &str, cutoff: f64| {
        let (mut session, dir) = soundfont_note(name);
        session.edit(PluginCommand::SetParam {
            track: TrackId(1),
            slot: PluginSlot::Instrument,
            param: applause_dsp::soundfont::param::CUTOFF,
            value: cutoff,
        });
        let other = dir.join("other.sf2");
        applause_dsp::soundfont::testing::basic(&other).unwrap();
        session.edit(PluginCommand::SetSoundFont {
            track: TrackId(1),
            slot: PluginSlot::Instrument,
            path: other,
        });
        // Let the swap land before the note is due (see `soundfont_note`).
        let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
        for _ in 0..4 {
            session.render(&mut l, &mut r);
        }
        session.transport(TransientCommand::Play);
        loudest(&mut session, 50)
    };
    let open = repointed("sf-repoint-open", 20_000.0);
    let shut = repointed("sf-repoint-shut", 40.0);
    assert!(open > 0.01, "the other bank should be sounding: {open}");
    assert!(
        shut < open / 4.0,
        "the rebuilt player was not given the document's cutoff: {shut} and {open}"
    );
}

#[test]
fn a_missing_soundfont_is_named_rather_than_silent() {
    let mut session = one_note();
    session.edit(PluginCommand::Insert {
        track: TrackId(1),
        slot: PluginSlot::Instrument,
        id: ProcessorId(2),
        plugin: PluginRef::soundfont("/nowhere/gone.sf2"),
    });
    let missing = session.missing_plugins();
    assert_eq!(missing.len(), 1);
    assert!(missing[0].1.contains("gone.sf2"), "{}", missing[0].1);
}

#[test]
fn the_words_on_notes_go_into_a_midi_file_and_come_back() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sung.mid");
    let mut session = Session::new(Config::default());
    let (track, clip) = (TrackId(1), ClipId(2));
    let mut cmds: Vec<Command> = vec![
        TrackCommand::Add {
            id: track,
            kind: TrackKind::Midi,
            name: "voice".into(),
        }
        .into(),
        ClipCommand::AddMidi {
            track,
            clip,
            start: MusicalTime::ZERO,
            len: MusicalTime::BEAT * 4,
        }
        .into(),
    ];
    // A chord sings one word, which is in the file once.
    let notes = [(0, 60, "hel-"), (1, 62, "lo"), (1, 65, "lo"), (2, 64, "")];
    for (i, (beat, pitch, word)) in notes.into_iter().enumerate() {
        let note = NoteId(10 + i as u64);
        cmds.push(
            NoteCommand::Add {
                track,
                clip,
                note,
                pitch,
                start: MusicalTime::BEAT * beat,
                len: MusicalTime::BEAT,
                velocity: 0.8,
            }
            .into(),
        );
        cmds.push(
            NoteCommand::SetMark {
                track,
                clip,
                note,
                mark: word.into(),
            }
            .into(),
        );
    }
    session.edit_all(cmds);
    session.export_midi(&path).expect("export");
    let song = applause_midi::smf::read(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(
        song.tracks[0].lyrics,
        [(0.0, "hel-".to_string()), (1.0, "lo".to_string())]
    );

    let mut fresh = Session::new(Config::default());
    fresh.import_midi(&path).expect("import");
    let notes = &fresh.document().tracks[0].clips[0].notes;
    let mut back: Vec<(u8, &str)> = notes
        .iter()
        .map(|n| (n.pitch, n.expression.mark.as_str()))
        .collect();
    back.sort();
    assert_eq!(back, [(60, "hel-"), (62, "lo"), (64, ""), (65, "lo")]);
}

/// A project keeps the audio it has been saved with, whatever becomes of the
/// file it was imported from.
#[test]
fn saving_again_keeps_audio_whose_original_has_gone() {
    let dir = scratch("original-gone");
    let wav = dir.join("vox.wav");
    applause_audio_file::write_stereo_f32(&wav, &[0.5; 48_000], &[0.5; 48_000], 48_000).unwrap();
    let project = dir.join("Song.applause");

    let mut session = Session::new(Config::default());
    session.edit(TrackCommand::Add {
        id: TrackId(1),
        kind: TrackKind::Audio,
        name: "vox".into(),
    });
    session.import_audio(TrackId(1), &wav, MusicalTime::ZERO).expect("import");
    assert!(session.save(&project).expect("save").is_complete());

    std::fs::remove_file(&wav).unwrap();
    session.edit(TrackCommand::SetGain { id: TrackId(1), db: -3.0 });
    session.save(&project).expect("save again");

    let mut again = Session::new(Config::default());
    again.open(&project, &dir.join("open")).expect("open");
    assert!(again.missing_audio().is_empty(), "{:?}", again.missing_audio());
    let (l, _) = again.bounce(MusicalTime::ZERO, MusicalTime::BEAT);
    assert!(l.iter().any(|s| s.abs() > 0.1), "the audio was dropped by the second save");
}

#[cfg(unix)]
#[test]
fn a_file_with_a_name_that_is_not_utf_8_can_be_autosaved() {
    use std::os::unix::ffi::OsStrExt;
    let dir = scratch("latin-1");
    let wav = dir.join(std::ffi::OsStr::from_bytes(b"caf\xe9.wav"));
    applause_audio_file::write_stereo_f32(&wav, &[0.5; 4800], &[0.5; 4800], 48_000).unwrap();
    let mut session = Session::new(Config::default());
    session.set_takes_dir(dir.join("takes"));
    session.edit(TrackCommand::Add {
        id: TrackId(1),
        kind: TrackKind::Audio,
        name: "a".into(),
    });
    session.import_audio(TrackId(1), &wav, MusicalTime::ZERO).expect("import");
    session.autosave(&dir.join("aside")).expect("autosave");
}

/// The first plugin that looks ahead gives every track a longer delay line, and
/// so a new cell. Which take is next goes along with it.
#[test]
fn a_plugin_that_looks_ahead_put_in_between_two_passes_leaves_the_first_take_alone() {
    let mut session = Session::new(Config::default());
    let add = |id| TrackCommand::Add { id, kind: TrackKind::Audio, name: "t".into() };
    session.edit_all([
        Command::from(add(TrackId(1))),
        add(TrackId(2)).into(),
        TrackCommand::SetArm { id: TrackId(1), arm: true }.into(),
    ]);
    session.set_inputs(vec![0]);
    session.transport(TransientCommand::SetRecording { recording: true });
    let pass = |session: &mut Session, at: MusicalTime, level: f32| {
        let want = session.document().tracks[0].audio_clips.len() + 1;
        session.transport(TransientCommand::Locate { at });
        session.transport(TransientCommand::Play);
        let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
        for _ in 0..100 {
            session.write_input(&vec![level; BLOCK], 1);
            session.render(&mut l, &mut r);
        }
        session.transport(TransientCommand::Stop);
        let deadline = Instant::now() + Duration::from_secs(3);
        while session.document().tracks[0].audio_clips.len() < want && Instant::now() < deadline {
            session.absorb_takes();
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    pass(&mut session, MusicalTime::ZERO, 0.5);
    session.edit(PluginCommand::Insert {
        track: TrackId(2),
        slot: PluginSlot::Fx(0),
        id: ProcessorId(9),
        plugin: PluginRef::Builtin(BuiltinId::Limiter),
    });
    session.edit(TrackCommand::SetGain { id: TrackId(2), db: -1.0 });
    pass(&mut session, MusicalTime::BEAT * 8, 0.25);
    let clips = &session.document().tracks[0].audio_clips;
    assert_eq!(clips.len(), 2);
    assert_ne!(clips[0].source, clips[1].source, "the second pass took the first one's number");
}

#[test]
fn a_take_being_recorded_when_the_sample_rate_changes_is_kept() {
    let mut session = Session::new(Config::default());
    session.edit(TrackCommand::Add { id: TrackId(1), kind: TrackKind::Audio, name: "vox".into() });
    session.edit(TrackCommand::SetArm { id: TrackId(1), arm: true });
    session.set_inputs(vec![0]);
    session.transport(TransientCommand::SetRecording { recording: true });
    session.transport(TransientCommand::Play);
    let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
    for _ in 0..400 {
        session.write_input(&vec![0.5; BLOCK], 1);
        session.render(&mut l, &mut r);
    }
    session.set_sample_rate(44_100);
    let deadline = Instant::now() + Duration::from_secs(3);
    while session.document().tracks[0].audio_clips.is_empty() && Instant::now() < deadline {
        session.absorb_takes();
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(session.document().tracks[0].audio_clips.len(), 1, "what was recorded is gone");
}

#[test]
fn a_recorded_pedal_is_down_until_it_was_let_up() {
    let mut session = armed_synth();
    perform(&mut session, 140, &[(0, note_on(60)), (10, cc(64, 127)), (100, cc(64, 0))]);
    let lane = &session.document().tracks[0].lanes[0];
    // 120 bpm at 48 kHz: 24 000 samples to a beat.
    let at = |block: usize| MusicalTime::from_beats((block * BLOCK) as f64 / 24_000.0);
    assert_eq!(lane.value_at(at(5)), Some(0.0), "before it was pressed");
    assert_eq!(lane.value_at(at(80)), Some(127.0), "still held");
}

#[test]
fn a_plugin_that_looks_ahead_is_made_up_for_from_the_first() {
    use applause_engine::NodeId;
    let mut session = Session::new(Config::default());
    let add = |id| TrackCommand::Add { id, kind: TrackKind::Audio, name: "t".into() };
    session.edit_all([Command::from(add(TrackId(1))), add(TrackId(2)).into()]);
    session.edit(PluginCommand::Insert {
        track: TrackId(1),
        slot: PluginSlot::Fx(0),
        id: ProcessorId(9),
        plugin: PluginRef::Builtin(BuiltinId::Limiter),
    });
    let cell = session.cell();
    let mut engine = cell.take();
    engine.drain_updates();
    let program = std::sync::Arc::clone(engine.program());
    let other = program.node_index(NodeId(2)).expect("the other track");
    assert!(program.nodes()[other].delay > 0, "the other track does not wait for it");
}

/// A copied track was saved with its bypass lane on the effect it was copied
/// from until 2026-12-27. That effect gone, the lane drives nothing, and the
/// song is played all the same.
#[test]
fn a_lane_for_an_effect_that_is_not_there_does_not_stop_the_song() {
    use applause_model::automation::{AutomationCommand, AutomationTarget};
    let mut session = Session::new(Config::default());
    let (track, lane) = (TrackId(1), session.ids().lane());
    session.edit(TrackCommand::Add { id: track, kind: TrackKind::Audio, name: "t".into() });
    session.edit(AutomationCommand::AddLane {
        track,
        lane,
        target: AutomationTarget::PluginBypass { processor: ProcessorId(77) },
        default: 0.0,
        scale: None,
    });
    session.edit(AutomationCommand::SetPoint {
        track,
        lane,
        at: MusicalTime::ZERO,
        value: 1.0,
        interp: applause_model::curve::Interp::Hold,
        tension: 0.0,
    });
    assert_eq!(session.document().tracks[0].lanes.len(), 1);
    assert_eq!(session.last_error(), None);
}

#[test]
fn a_punch_over_a_take_leaves_the_rest_of_it_playing() {
    let mut session = Session::new(Config::default());
    session.edit(TrackCommand::Add { id: TrackId(1), kind: TrackKind::Audio, name: "vox".into() });
    session.edit(TrackCommand::SetArm { id: TrackId(1), arm: true });
    session.set_inputs(vec![0]);
    let pass = |session: &mut Session| {
        let count = |s: &Session| {
            let t = &s.document().tracks[0];
            t.audio_clips.len() + t.takes.len()
        };
        let want = count(session) + 1;
        session.transport(TransientCommand::Locate { at: MusicalTime::ZERO });
        session.transport(TransientCommand::SetRecording { recording: true });
        session.transport(TransientCommand::Play);
        let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
        for _ in 0..1_500 {
            session.write_input(&vec![0.5; BLOCK], 1);
            session.render(&mut l, &mut r);
        }
        session.transport(TransientCommand::Stop);
        session.transport(TransientCommand::SetRecording { recording: false });
        let deadline = Instant::now() + Duration::from_secs(3);
        while count(session) < want && Instant::now() < deadline {
            session.absorb_takes();
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    pass(&mut session); // four beats
    session.set_punch(Some((MusicalTime::BEAT, MusicalTime::BEAT * 2)));
    pass(&mut session);
    let (l, _) = session.bounce(MusicalTime::ZERO, MusicalTime::BEAT * 4);
    assert!(l[36_000].abs() > 0.1, "the punch itself");
    assert!(l[12_000].abs() > 0.1, "what was before it has gone");
    assert!(l[84_000].abs() > 0.1, "what was after it has gone");
}

#[test]
fn a_freeze_goes_on_until_what_rings_has_rung_out() {
    let mut session = one_note();
    let fx = PluginSlot::Fx(0);
    session.edit_all([
        Command::from(PluginCommand::Insert {
            track: TrackId(1),
            slot: fx,
            id: ProcessorId(2),
            plugin: PluginRef::Builtin(BuiltinId::Delay),
        }),
    ]);
    let params = session.params(ProcessorId(2)).to_vec();
    let up = params.iter().find(|p| p.name.to_lowercase().contains("feedback")).expect("a feedback knob");
    let (param, value) = (up.id, f64::from(up.min + (up.max - up.min) * 0.85));
    session.edit(PluginCommand::SetParam { track: TrackId(1), slot: fx, param, value });
    session.freeze(TrackId(1)).expect("it can be frozen");
    let doc = session.document();
    let ends = doc.tracks.iter().flat_map(|t| &t.audio_clips).map(|c| c.start + c.len).max().unwrap();
    let seconds = doc.tempo.ticks_to_samples(ends, 48_000) as f64 / 48_000.0;
    // The clip is two seconds, and the tail was two more and then cut off.
    assert!(seconds > 5.0, "{seconds}");
}

#[test]
fn a_track_nobody_played_on_is_named_when_the_pass_ends() {
    let mut session = one_note();
    session.edit(TrackCommand::SetArm { id: TrackId(1), arm: true });
    session.transport(TransientCommand::SetRecording { recording: true });
    session.transport(TransientCommand::Play);
    let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
    for _ in 0..50 {
        session.render(&mut l, &mut r);
    }
    session.transport(TransientCommand::Stop);
    session.render(&mut l, &mut r);
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut who = Vec::new();
    while who.is_empty() && Instant::now() < deadline {
        session.absorb_takes();
        who = session.take_unplayed();
    }
    assert_eq!(who, [TrackId(1)]);
    assert_eq!(session.document().tracks[0].clips.len(), 1, "and nothing was added");
}
