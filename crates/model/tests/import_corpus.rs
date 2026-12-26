//! **The 1.0 compatibility gate.**
//!
//! `tests/fixtures/1.0/` holds real files written by Applause 1.0. They are
//! **frozen**: nothing regenerates them, and nothing in this test derives an
//! expectation from a current type. Every number below was read off the JSON by
//! hand, which is the whole point — a test that asks the model what it thinks
//! the model says would pass no matter what drifted.
//!
//! What that buys, concretely: the importer shares a dozen types with the
//! current model (`TempoMap`, `Route`, `PluginInstance`, `AutomationTarget`, the
//! foundation enums) rather than mirroring them, on the grounds that their wire
//! shape is identical in both generations. This corpus is what makes that
//! assumption *checked* instead of assumed. The day someone renames a field on
//! one of those types, a fixture stops loading here — and not, months later, on
//! a user's machine holding the only copy of a song.
//!
//! The files were written once, by 1.0's own serializer, and 1.0 is no longer
//! in the tree, so they are the only record of its format — which is why they
//! are literal bytes rather than a generator. See `fixtures/1.0/README.md`.

use std::path::PathBuf;

use applause_dsp::PanLaw;
use applause_model::automation::{AutoMode, AutomationTarget};
use applause_model::clip::AudioSource;
use applause_model::curve::Interp;
use applause_model::file::{read_json, Origin, PackageError};
use applause_model::ids::{ClipId, CompId, LaneId, MarkerId, NoteId, ProcessorId, TrackId};
use applause_model::routing::{Route, SoloMode};
use applause_model::{Document, TrackKind};
use applause_plugin::{BuiltinId, PluginRef};
use applause_stretch::StretchAlgo;
use applause_time::{MusicalTime, PPQN};

/// Every fixture in the corpus. A file present in the directory but missing
/// here fails [`the_corpus_is_fully_covered`] — a fixture nothing asserts about
/// is decoration.
const CORPUS: &[&str] = &[
    "empty.json",
    "song.json",
    "pre-processor-ids.json",
    "bare-curve-lane.json",
];

fn fixture_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/1.0")
}

fn raw(name: &str) -> String {
    let path = fixture_dir().join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

/// Import a fixture, asserting it is recognised as a 1.0 file of `version`.
fn import(name: &str, version: u32) -> Document {
    let (doc, origin) = read_json(&raw(name)).unwrap_or_else(|e| panic!("{name} must import: {e}"));
    assert_eq!(origin, Origin::Imported { version }, "{name}");
    doc
}

/// Beats, as they are on disk, to the ticks they must become.
fn beats(b: f64) -> MusicalTime {
    MusicalTime((b * PPQN as f64).round() as i64)
}

// --- the whole-corpus properties -------------------------------------------

#[test]
fn the_corpus_is_fully_covered() {
    let mut found: Vec<String> = std::fs::read_dir(fixture_dir())
        .expect("the corpus directory exists")
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".json"))
        .collect();
    found.sort();
    let mut expected: Vec<String> = CORPUS.iter().map(|s| s.to_string()).collect();
    expected.sort();
    assert_eq!(
        found, expected,
        "the fixture directory and the CORPUS list disagree — add the new fixture to CORPUS \
         together with the assertions that say what it is supposed to import to"
    );
    assert!(
        !CORPUS.is_empty(),
        "a compatibility gate with no fixtures gates nothing"
    );
}

#[test]
fn every_fixture_imports_and_is_a_well_formed_document() {
    for name in CORPUS {
        let (doc, origin) = read_json(&raw(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(
            matches!(origin, Origin::Imported { .. }),
            "{name} is a 1.0 file"
        );

        // 1. Importing is a function of the bytes, not of anything ambient.
        let (again, _) = read_json(&raw(name)).unwrap();
        assert_eq!(again, doc, "{name} imported differently the second time");

        // 2. It survives the current format, which is what saving it will do.
        let (reread, o) = read_json(&applause_model::file::to_json(&doc))
            .unwrap_or_else(|e| panic!("{name} re-read: {e}"));
        assert_eq!(
            (reread, o),
            (doc.clone(), Origin::Native),
            "{name} round-trip"
        );

        // 3. It is reachable as an event stream — which is how a project
        //    actually gets to the engine and to every connected client. A
        //    document the differ cannot express would open here and be silently
        //    wrong everywhere else.
        let mut built = Document::default();
        for ev in applause_model::diff(&Document::default(), &doc) {
            built.fold(&ev);
        }
        assert_eq!(built, doc, "{name} is not reachable by diff+fold");

        // 4. And no fixture carries a playhead across.
        assert!(
            !applause_model::file::to_json(&doc).contains("playhead"),
            "{name} leaked a playhead into the document"
        );
    }
}

#[test]
fn importing_never_touches_the_fixture_files() {
    // Cheap, and the failure it catches is unrecoverable: a test that rewrites
    // the corpus turns the gate into a mirror.
    let before: Vec<String> = CORPUS.iter().map(|n| raw(n)).collect();
    for name in CORPUS {
        let _ = import_any(name);
    }
    for (name, was) in CORPUS.iter().zip(before) {
        assert_eq!(raw(name), was, "{name} changed on disk");
    }
}

fn import_any(name: &str) -> Document {
    read_json(&raw(name))
        .unwrap_or_else(|e| panic!("{name}: {e}"))
        .0
}

/// A scratch directory for one test, removed on the way out.
fn scratch(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!(
        "applause_corpus_{tag}_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&p).unwrap();
    p
}

#[test]
fn saving_a_fixture_repeatedly_reaches_a_fixed_point() {
    // The corpus references audio nobody ever created, which is exactly the case
    // where a save is tempted to "helpfully" rewrite a path it cannot resolve.
    //
    // The property is a fixed point rather than a plain round-trip, because open
    // and save are not inverses: opening *always* roots a package-relative path
    // against the folder (without asking the filesystem — a path on an unplugged
    // drive should still read back as what it is), and saving relativizes it
    // again. What must be true is that doing it twice changes nothing, on disk
    // and in memory. Drift here would mean a project that mutates every time it
    // is opened, which is how a path eventually walks off the end of a folder.
    let dir = scratch("fixpoint");
    for (i, name) in CORPUS.iter().enumerate() {
        let imported = import_any(name);
        let folder = dir.join(format!("{i}/Song.applause"));

        applause_model::package::save_folder(&imported, &Default::default(), &folder)
            .unwrap_or_else(|e| panic!("{name} save: {e}"));
        let first_bytes = std::fs::read_to_string(folder.join("project.json")).unwrap();
        let first = applause_model::package::open_folder(&folder)
            .unwrap_or_else(|e| panic!("{name} open: {e}"));
        assert_eq!(first.origin, Origin::Native, "{name} is now a 2.0 package");

        applause_model::package::save_folder(&first.document, &Default::default(), &folder)
            .unwrap_or_else(|e| panic!("{name} re-save: {e}"));
        let second_bytes = std::fs::read_to_string(folder.join("project.json")).unwrap();
        let second = applause_model::package::open_folder(&folder).unwrap();

        assert_eq!(
            first_bytes, second_bytes,
            "{name}: re-saving changed the file"
        );
        assert_eq!(
            first.document, second.document,
            "{name}: re-opening changed the document"
        );

        // And everything that is not a path came through the import untouched.
        assert_eq!(
            strip_audio(&first.document),
            strip_audio(&imported),
            "{name} lost content"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_1_0_project_folder_migrates_into_a_2_0_archive_with_its_audio() {
    // The migration a user actually performs, end to end: a 1.0 project folder
    // with audio in it, opened, saved as an archive, and opened again
    // somewhere else entirely.
    let dir = scratch("migrate");

    // 1. Stage a 1.0 project folder: the fixture document plus the audio it
    //    names. (The bytes stand in for WAVs; nothing here decodes them.)
    let old = dir.join("Song.applause");
    std::fs::create_dir_all(old.join("audio")).unwrap();
    std::fs::write(old.join("project.json"), raw("song.json")).unwrap();
    let audio: [(&str, &[u8]); 3] = [
        ("vox.wav", b"VOX"),
        ("take-a.wav", b"TAKE-A"),
        ("take-b.wav", b"TAKE-B"),
    ];
    for (name, bytes) in audio {
        std::fs::write(old.join("audio").join(name), bytes).unwrap();
    }

    // 2. Open it. The relative paths resolve into the folder it is sitting in.
    let opened = applause_model::package::open_folder(&old).expect("the 1.0 folder opens");
    assert_eq!(opened.origin, Origin::Imported { version: 5 });
    let vox = &opened.document.track(TrackId(2)).unwrap().audio_clips[0];
    assert_eq!(vox.source, AudioSource::File(old.join("audio/vox.wav")));

    // 3. Save it as an archive — one file, nothing left behind.
    let archive = dir.join("Song2.applause");
    let report =
        applause_model::package::save_archive(&opened.document, &Default::default(), &archive)
            .expect("save");
    assert!(
        report.is_complete(),
        "every source was packaged: {report:?}"
    );
    assert_eq!(
        applause_model::package::classify(&archive),
        applause_model::package::Kind::Archive
    );

    // 4. Open the archive somewhere that has never seen the original.
    let work = dir.join("far/away");
    let back = applause_model::package::open_archive(&archive, &work).expect("the archive opens");
    assert_eq!(back.origin, Origin::Native);

    // The audio came with it, byte for byte, including the stashed take.
    for (name, bytes) in audio {
        assert_eq!(
            std::fs::read(work.join("audio").join(name)).unwrap(),
            bytes,
            "{name} did not survive the migration"
        );
    }
    let vox = &back.document.track(TrackId(2)).unwrap().audio_clips[0];
    assert_eq!(vox.source, AudioSource::File(work.join("audio/vox.wav")));
    let stash = &back.document.track(TrackId(2)).unwrap().takes[0];
    assert_eq!(
        stash.source,
        AudioSource::File(work.join("audio/take-a.wav"))
    );

    // And nothing but the audio paths moved — the document is the same piece.
    assert_eq!(strip_audio(&back.document), strip_audio(&opened.document));

    let _ = std::fs::remove_dir_all(&dir);
}

/// A copy of `doc` with every audio source reduced to its file name, so two
/// documents can be compared for everything *except* where their audio lives.
fn strip_audio(doc: &Document) -> Document {
    let mut doc = doc.clone();
    for track in &mut doc.tracks {
        for clip in track.audio_clips.iter_mut().chain(track.takes.iter_mut()) {
            if let AudioSource::File(p) = &clip.source {
                let name = p.file_name().map(PathBuf::from).unwrap_or_default();
                clip.source = AudioSource::File(name);
            }
        }
    }
    doc
}

// --- what each fixture must import to ---------------------------------------

#[test]
fn empty_is_the_default_document() {
    assert_eq!(import("empty.json", 5), Document::default());
}

#[test]
fn song_tempo_transport_and_master() {
    let d = import("song.json", 5);

    let segs = d.tempo.segments();
    assert_eq!(segs.len(), 3);
    assert_eq!(
        (
            segs[0].start_beat,
            segs[0].bpm,
            segs[0].numer,
            segs[0].denom
        ),
        (0.0, 132.0, 4, 4)
    );
    assert_eq!((segs[1].start_beat, segs[1].bpm), (16.0, 90.0));
    assert_eq!(
        (
            segs[2].start_beat,
            segs[2].bpm,
            segs[2].numer,
            segs[2].denom
        ),
        (32.0, 90.0, 3, 4),
        "a meter change inherits the tempo in force"
    );

    assert_eq!(d.loop_region, Some((MusicalTime::ZERO, beats(16.0))));
    assert_eq!(d.master.strip.gain_db, -1.5);
    assert_eq!(d.master.strip.pan, 0.1);
    assert!(!d.master.strip.mute);
    assert_eq!(d.master.pan_law, PanLaw::Minus6dB);
    assert_eq!(d.master.solo_mode, SoloMode::Afl);
}

#[test]
fn song_markers_arrive_in_timeline_order() {
    // On disk they are 500@0, 501@16, 502@8 — insertion order, as 1.0 kept them.
    let d = import("song.json", 5);
    let got: Vec<(MarkerId, MusicalTime, &str)> = d
        .markers
        .iter()
        .map(|m| (m.id, m.at, m.name.as_str()))
        .collect();
    assert_eq!(
        got,
        vec![
            (MarkerId(500), MusicalTime::ZERO, "intro"),
            (MarkerId(502), beats(8.0), "verse"),
            (MarkerId(501), beats(16.0), "chorus"),
        ]
    );
}

#[test]
fn song_tracks_routing_and_mixer_state() {
    let d = import("song.json", 5);
    let ids: Vec<TrackId> = d.tracks.iter().map(|t| t.id).collect();
    assert_eq!(
        ids,
        vec![TrackId(1), TrackId(2), TrackId(3), TrackId(4)],
        "order is preserved"
    );

    let lead = d.track(TrackId(1)).unwrap();
    assert_eq!((lead.name.as_str(), lead.kind), ("lead", TrackKind::Midi));
    assert_eq!((lead.gain_db, lead.pan, lead.solo), (-3.0, -0.25, true));
    assert_eq!(lead.route, Route::Track(TrackId(3)));
    assert_eq!(lead.vca, Some(TrackId(4)));
    assert_eq!(lead.sends.len(), 1);
    assert_eq!(
        (
            lead.sends[0].dest,
            lead.sends[0].level_db,
            lead.sends[0].pre
        ),
        (TrackId(3), -12.0, false)
    );

    let vox = d.track(TrackId(2)).unwrap();
    assert_eq!(
        (vox.kind, vox.input_trim_db, vox.polarity, vox.solo_isolate),
        (TrackKind::Audio, 4.5, true, true)
    );
    assert_eq!(
        (vox.sends[0].dest, vox.sends[0].level_db, vox.sends[0].pre),
        (TrackId(3), -6.0, true)
    );

    assert!(d.track(TrackId(3)).unwrap().mute);
    assert_eq!(d.track(TrackId(3)).unwrap().kind, TrackKind::Bus);
}

#[test]
fn song_plugins_keep_their_ids_params_and_state_chunk() {
    let d = import("song.json", 5);
    let lead = d.track(TrackId(1)).unwrap();

    let inst = lead.instrument.as_ref().expect("an instrument");
    assert_eq!(inst.id, ProcessorId(100));
    assert_eq!(inst.plugin, PluginRef::Builtin(BuiltinId::PolySynth));
    // The opaque patch: 300 bytes through base64 and back, byte for byte. This
    // is the "losing plugin state on save" trap, checked across generations.
    let state = inst.state.as_ref().expect("a state chunk");
    assert_eq!(state.len(), 300);
    assert_eq!((state[0], state[299]), (11, 66));

    assert_eq!(lead.fx.len(), 2);
    assert_eq!(lead.fx[0].id, ProcessorId(101));
    assert_eq!(lead.fx[0].plugin, PluginRef::Builtin(BuiltinId::Filter));
    assert_eq!(
        lead.fx[0].params,
        vec![(0, 0.35), (1, 0.8)],
        "params keep their order"
    );
    assert!(!lead.fx[0].bypass);
    assert_eq!(lead.fx[1].id, ProcessorId(102));
    assert!(lead.fx[1].bypass);

    let vox = d.track(TrackId(2)).unwrap();
    assert_eq!(vox.fx[0].plugin, PluginRef::Builtin(BuiltinId::Compressor));
    assert_eq!(
        vox.fx[0].sidechain,
        Some(TrackId(1)),
        "the side-chain source survives"
    );
}

#[test]
fn song_midi_clips_and_notes_land_on_exact_ticks() {
    let d = import("song.json", 5);
    let lead = d.track(TrackId(1)).unwrap();

    let riff = lead.clips.iter().find(|c| c.id == ClipId(200)).unwrap();
    assert_eq!((riff.start, riff.len), (MusicalTime::ZERO, beats(8.0)));
    assert_eq!(riff.name.as_deref(), Some("riff"));
    assert!(!riff.muted);

    let notes: Vec<(NoteId, u8, MusicalTime, MusicalTime)> = riff
        .notes
        .iter()
        .map(|n| (n.id, n.pitch, n.start, n.len))
        .collect();
    assert_eq!(
        notes,
        vec![
            (NoteId(210), 60, MusicalTime(0), MusicalTime(2400)),
            (NoteId(211), 64, MusicalTime(2880), MusicalTime(2400)),
            (NoteId(212), 67, MusicalTime(5760), MusicalTime(2400)),
            (NoteId(213), 72, MusicalTime(8640), MusicalTime(2400)),
        ],
        "1.5 beats is 2880 ticks and 1.25 is 2400 — both exact"
    );
    assert_eq!(riff.notes[0].velocity, 0.6);
}

#[test]
fn song_comping_keeps_the_active_take_on_the_timeline_and_the_rest_stashed() {
    let d = import("song.json", 5);

    let lead = d.track(TrackId(1)).unwrap();
    assert_eq!(
        lead.clips.iter().map(|c| c.id).collect::<Vec<_>>(),
        vec![ClipId(200), ClipId(202)]
    );
    assert_eq!(
        lead.clips[1].comp,
        Some(CompId(220)),
        "the active MIDI take"
    );
    assert_eq!(lead.midi_takes.len(), 1);
    assert_eq!(
        (lead.midi_takes[0].id, lead.midi_takes[0].comp),
        (ClipId(201), Some(CompId(220)))
    );
    assert!(lead.midi_takes[0].muted, "the stashed take kept its mute");

    let vox = d.track(TrackId(2)).unwrap();
    assert_eq!(
        vox.audio_clips.iter().map(|c| c.id).collect::<Vec<_>>(),
        vec![ClipId(300), ClipId(302)]
    );
    assert_eq!(vox.audio_clips[1].comp, Some(CompId(320)));
    assert_eq!(vox.takes.len(), 1);
    assert_eq!(
        (vox.takes[0].id, vox.takes[0].comp),
        (ClipId(301), Some(CompId(320)))
    );
}

#[test]
fn song_audio_clip_mix_warp_and_source() {
    let d = import("song.json", 5);
    let clip = &d.track(TrackId(2)).unwrap().audio_clips[0];

    assert_eq!(clip.id, ClipId(300));
    assert_eq!(clip.source, AudioSource::File("audio/vox.wav".into()));
    assert_eq!((clip.start, clip.len), (MusicalTime::ZERO, beats(8.0)));
    assert_eq!(
        clip.offset_samples, 2048,
        "a sample offset is not musical time and does not convert"
    );
    assert_eq!(clip.gain_db, -2.0);
    assert_eq!((clip.fade_in, clip.fade_out), (beats(0.5), beats(1.0)));
    assert_eq!((clip.stretch, clip.pitch_semitones), (1.25, -2.0));
    assert!(clip.reversed);
    assert_eq!(clip.algo, StretchAlgo::Wsola);
}

#[test]
fn song_automation_lanes_and_breakpoints() {
    let d = import("song.json", 5);
    let lanes = &d.track(TrackId(1)).unwrap().lanes;
    assert_eq!(
        lanes.iter().map(|l| l.id).collect::<Vec<_>>(),
        vec![LaneId(400), LaneId(402), LaneId(403)]
    );

    let gain = &lanes[0];
    assert_eq!(gain.target, AutomationTarget::TrackGain);
    assert_eq!(gain.default, -3.0);
    assert_eq!(gain.mode, AutoMode::Read);
    // 1.0 held this as one clip over the first sixteen beats; it is the
    // lane's own curve now, back at the lane's default where the clip ended.
    assert!(gain.clips.is_empty());
    let pts: Vec<(MusicalTime, f64, Interp)> = gain
        .curve
        .points()
        .iter()
        .map(|p| (p.at, p.value, p.interp))
        .collect();
    assert_eq!(
        pts,
        vec![
            (MusicalTime(0), -12.0, Interp::Linear),
            // A third of a beat: 0.3333333333333333 on disk, 640 ticks exactly.
            // This is what the conversion was for.
            (MusicalTime(640), -6.0, Interp::Linear),
            (MusicalTime(15360), 0.0, Interp::Hold),
            (beats(16.0), -3.0, Interp::Hold),
        ]
    );
    assert_eq!(gain.curve.default_value(), -3.0);

    // A plugin-param lane addressed by processor id, with a live-record mode.
    assert_eq!(
        lanes[1].target,
        AutomationTarget::PluginParam {
            processor: ProcessorId(101),
            param: 0
        }
    );
    assert_eq!(lanes[1].mode, AutoMode::Touch);
    assert_eq!(lanes[1].default, 0.35);
    // And a MIDI CC lane.
    assert_eq!(lanes[2].target, AutomationTarget::MidiCc { controller: 74 });
    assert_eq!(lanes[2].default, 64.0);
}

#[test]
fn song_cc_bindings_and_mixer_scenes() {
    let d = import("song.json", 5);

    assert_eq!(d.cc_bindings.len(), 2);
    let b = &d.cc_bindings[0];
    assert_eq!((b.cc, b.track), (7, TrackId(1)));
    assert_eq!(
        b.target,
        AutomationTarget::PluginParam {
            processor: ProcessorId(101),
            param: 1
        }
    );
    assert_eq!((b.min, b.max), (0.0, 1.0));
    assert_eq!(d.cc_bindings[1].target, AutomationTarget::TrackPan);

    assert_eq!(d.scenes.len(), 2);
    assert_eq!(d.scenes[0].name, "verse mix");
    assert_eq!(d.scenes[1].name, "chorus mix");
    // A scene captures every track that existed, and the two differ by the one
    // fader moved between them.
    assert_eq!(d.scenes[0].tracks.len(), 4);
    let gain_of = |s: usize, t: u64| {
        d.scenes[s]
            .tracks
            .iter()
            .find(|x| x.track == TrackId(t))
            .unwrap()
            .gain_db
    };
    assert_eq!((gain_of(0, 2), gain_of(1, 2)), (0.0, -8.0));
    assert_eq!((gain_of(0, 1), gain_of(1, 1)), (-3.0, -3.0));
    // Sends travel in the snapshot too.
    let lead_sends = &d.scenes[0]
        .tracks
        .iter()
        .find(|x| x.track == TrackId(1))
        .unwrap()
        .sends;
    assert_eq!(lead_sends.len(), 1);
    assert_eq!(
        (lead_sends[0].dest, lead_sends[0].level_db),
        (TrackId(3), -12.0)
    );
}

#[test]
fn a_pre_v4_file_migrates_positional_plugin_slots_to_stable_ids() {
    // The data-critical one. The file addresses plugins by position; an off-by-
    // one here automates the wrong plugin, silently, forever.
    let d = import("pre-processor-ids.json", 3);
    let t = d.track(TrackId(1)).unwrap();

    // One counter, instrument first, then fx in order.
    assert_eq!(t.instrument.as_ref().unwrap().id, ProcessorId(1));
    assert_eq!(
        t.fx.iter().map(|f| f.id).collect::<Vec<_>>(),
        vec![ProcessorId(2), ProcessorId(3)]
    );
    assert_eq!(t.fx[0].plugin, PluginRef::Builtin(BuiltinId::Gain));
    assert_eq!(t.fx[1].plugin, PluginRef::Builtin(BuiltinId::Delay));

    let target = |lane: u64| {
        t.lanes
            .iter()
            .find(|l| l.id == LaneId(lane))
            .unwrap()
            .target
    };
    assert_eq!(
        target(10),
        AutomationTarget::PluginParam {
            processor: ProcessorId(3),
            param: 0
        },
        "the lane on Fx(1) now names the Delay's id"
    );
    assert_eq!(
        target(11),
        AutomationTarget::PluginParam {
            processor: ProcessorId(1),
            param: 2
        },
        "the lane on Instrument now names the synth's id"
    );

    let binding = |cc: u8| d.cc_bindings.iter().find(|b| b.cc == cc).unwrap().target;
    assert_eq!(
        binding(7),
        AutomationTarget::PluginParam {
            processor: ProcessorId(2),
            param: 1
        }
    );
    // The orphan: 1.0's RemoveTrack didn't prune bindings, so this one names a
    // track that no longer exists. It still has to lose its positional `slot` —
    // otherwise the typed target cannot deserialize and the *whole project*
    // fails to open over a binding that does nothing.
    assert_eq!(
        binding(8),
        AutomationTarget::PluginParam {
            processor: ProcessorId(0),
            param: 0
        },
        "an unresolvable slot becomes the 0 sentinel, naming no plugin"
    );
}

#[test]
fn a_pre_clip_automation_lane_becomes_the_lanes_curve() {
    // Before automation had clips, a lane was one bare curve over the timeline.
    let d = import("bare-curve-lane.json", 2);
    let lane = &d.track(TrackId(1)).unwrap().lanes[0];

    assert_eq!(lane.id, LaneId(7));
    assert_eq!(lane.target, AutomationTarget::TrackGain);
    assert_eq!(
        lane.default, -6.0,
        "the curve's own default is promoted to the lane's"
    );
    assert_eq!(
        lane.mode,
        AutoMode::Read,
        "a file predating the mode field reads as Read"
    );

    assert!(lane.clips.is_empty());
    let pts: Vec<(MusicalTime, f64, Interp)> = lane
        .curve
        .points()
        .iter()
        .map(|p| (p.at, p.value, p.interp))
        .collect();
    assert_eq!(
        pts,
        vec![
            (MusicalTime(0), -6.0, Interp::Linear),
            (MusicalTime(7680), 0.0, Interp::Linear),
            (MusicalTime(23040), -24.0, Interp::Hold),
            // 1.0 went back to the default at the last breakpoint, which is
            // where its one clip ended; two points cannot share a position.
            (MusicalTime(23041), -6.0, Interp::Hold),
        ]
    );
}

// --- what must NOT load -----------------------------------------------------

/// One "this must be refused" case: what it is, the bytes, and a predicate the
/// error has to satisfy.
struct Refusal {
    what: &'static str,
    json: String,
    expected: fn(&PackageError) -> bool,
}

#[test]
fn a_2_0_reader_refuses_rather_than_guesses() {
    // Each of these is a file someone could plausibly hand us, and each has one
    // right answer that is not "a silently wrong project".
    let cases = [
        Refusal {
            what: "a 1.0 file claiming a version 1.0 never wrote",
            json: raw("empty.json").replace("\"version\": 5", "\"version\": 6"),
            expected: |e| {
                matches!(
                    e,
                    PackageError::Version {
                        found: 6,
                        supported: 5
                    }
                )
            },
        },
        Refusal {
            what: "someone else's JSON",
            json: r#"{"tracks": [], "tempo": 120}"#.to_string(),
            expected: |e| matches!(e, PackageError::NotAProject),
        },
        Refusal {
            what: "not JSON at all",
            json: "<?xml version=\"1.0\"?>".to_string(),
            expected: |e| matches!(e, PackageError::Json(_)),
        },
        Refusal {
            what: "a project truncated mid-write",
            json: raw("song.json")[..400].to_string(),
            expected: |e| matches!(e, PackageError::Json(_)),
        },
    ];
    for case in cases {
        match read_json(&case.json) {
            Err(e) if (case.expected)(&e) => {}
            other => panic!("{}: unexpected result {other:?}", case.what),
        }
    }
}
