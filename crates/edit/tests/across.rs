//! **Copy in one project, paste in another** — one driver, two sessions, as a
//! client with two projects open has.
//!
//! What is checked is always the same question asked of the *target*: does it
//! have the music, does it sound, and is that still true once it has been
//! saved and opened again by somebody with no memory of the first project.

use applause_edit_shared as _;

use applause_edit::action::{Edit, Outcome};
use applause_edit::focus::Focus;
use applause_edit::{Clipboard, Cursor, Driver, Selection};
use applause_model::clip::{AudioSource, ClipCommand};
use applause_model::ids::{ClipId, TrackId};
use applause_model::note::NoteCommand;
use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
use applause_model::routing::{Route, RoutingCommand};
use applause_model::track::{Colour, TrackCommand, TrackKind};
use applause_model::{Command, TransientCommand};
use applause_session::{Config, Session};
use applause_time::MusicalTime;

const BEAT: MusicalTime = MusicalTime::BEAT;

/// Two projects and one client, which is in the first.
struct Desk {
    driver: Driver,
    here: Session,
    there: Session,
    other: Cursor,
}

impl Desk {
    fn new() -> Self {
        let here = Session::new(Config::default());
        let there = here.beside();
        Desk {
            driver: Driver::new(),
            other: Cursor::on(&there),
            here,
            there,
        }
    }

    /// Go to the other project, as changing tabs does.
    fn cross(&mut self) {
        self.driver.carry(&mut self.here).expect("carries");
        self.driver.swap_cursor(&mut self.other);
        std::mem::swap(&mut self.here, &mut self.there);
    }

    fn act(&mut self, id: &str) -> Option<String> {
        let done = self.driver.run(&mut self.here, id, None).expect(id);
        assert!(done.rejected().is_empty(), "{id}: {:?}", done.rejected());
        assert!(done.unavailable.is_empty(), "{id}: {:?}", done.unavailable);
        done.status
    }

    fn select(&mut self, f: impl FnOnce(&mut Selection)) {
        let mut sel = Selection::new();
        f(&mut sel);
        let out = Outcome {
            edits: vec![Edit::Selection(sel), Edit::Focus(Focus::Arrange)],
            ..Outcome::nothing()
        };
        self.driver.apply(&mut self.here, out);
    }

    /// A synth called `name`, with a low gain-free part on it.
    fn synth(&mut self, name: &str) -> TrackId {
        let ids = self.here.ids();
        let (track, clip, note, processor) = (ids.track(), ids.clip(), ids.note(), ids.processor());
        self.here.edit_all([
            Command::from(TrackCommand::Add {
                id: track,
                kind: TrackKind::Midi,
                name: name.into(),
            }),
            PluginCommand::Insert {
                track,
                slot: PluginSlot::Instrument,
                id: processor,
                plugin: PluginRef::Builtin(BuiltinId::PolySynth),
            }
            .into(),
            ClipCommand::AddMidi {
                track,
                clip,
                start: MusicalTime::ZERO,
                len: BEAT * 4,
            }
            .into(),
            NoteCommand::Add {
                track,
                clip,
                note,
                pitch: 60,
                start: MusicalTime::ZERO,
                len: BEAT * 4,
                velocity: 0.9,
            }
            .into(),
        ]);
        track
    }

    /// An audio track holding two seconds of a tone recorded in this session
    /// and never saved.
    fn take(&mut self, name: &str) -> (TrackId, ClipId) {
        let ids = self.here.ids();
        let (track, clip) = (ids.track(), ids.clip());
        self.here.adopt_take(41, vec![vec![0.5; 96_000]]);
        self.here.edit_all([
            Command::from(TrackCommand::Add {
                id: track,
                kind: TrackKind::Audio,
                name: name.into(),
            }),
            ClipCommand::AddAudio {
                track,
                clip,
                source: AudioSource::Take(41),
                start: MusicalTime::ZERO,
                len: BEAT * 4,
                offset_samples: 0,
            }
            .into(),
        ]);
        (track, clip)
    }
}

fn loudness(session: &mut Session) -> f32 {
    let (l, _) = session.bounce(MusicalTime::ZERO, BEAT * 4);
    l.iter().fold(0.0f32, |m, s| m.max(s.abs()))
}

#[test]
fn a_part_lands_on_the_selected_track_of_the_other_project() {
    let mut d = Desk::new();
    let bass = d.synth("Bass");
    let clip = d.here.document().tracks[0].clips[0].id;
    d.select(|s| s.select_clip(bass, clip));
    d.act("edit.copy");

    d.cross();
    let lead = d.synth("Lead");
    let own = d.here.document().tracks[0].clips[0].id;
    d.here.edit(ClipCommand::Remove {
        track: lead,
        clip: own,
    });
    d.here.edit(TrackCommand::Add {
        id: TrackId(9),
        kind: TrackKind::Audio,
        name: "vox".into(),
    });
    assert_eq!(loudness(&mut d.here), 0.0);
    d.select(|s| s.select_track(lead));
    d.act("edit.paste");
    let doc = d.here.document();
    assert_eq!(doc.tracks.len(), 2, "no track was needed");
    assert_eq!(doc.tracks[0].clips.len(), 1);
    assert!(loudness(&mut d.here) > 0.01, "and it plays");

    // One undo takes it all back, and nothing happened to the first project.
    d.act("edit.undo");
    assert!(d.here.document().tracks[0].clips.is_empty());
    assert_eq!(d.there.document().tracks[0].clips.len(), 1);
}

#[test]
fn an_unsaved_recording_travels_plays_and_survives_a_save() {
    let mut d = Desk::new();
    let (track, clip) = d.take("Vox");
    d.here.edit(TrackCommand::SetColour {
        id: track,
        colour: Some(Colour(200, 40, 40)),
    });
    d.select(|s| s.select_clip(track, clip));
    d.act("edit.copy");
    assert!(
        matches!(
            d.here.document().tracks[0].audio_clips[0].source,
            AudioSource::Take(41)
        ),
        "the project it was copied from is left alone"
    );

    d.cross();
    d.act("edit.paste");
    let made = &d.here.document().tracks[0];
    assert_eq!((made.name.as_str(), made.kind), ("Vox", TrackKind::Audio));
    assert_eq!(made.colour, Some(Colour(200, 40, 40)));
    assert!(matches!(made.audio_clips[0].source, AudioSource::File(_)));
    assert!(loudness(&mut d.here) > 0.1);

    // Saved, and opened by a session that has never heard of either, after
    // everything that was open has gone.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("second.applause");
    let report = d.here.save(&path).expect("saves");
    assert!(report.unpackaged.is_empty(), "{report:?}");
    drop(d);
    let mut again = Session::new(Config::default());
    again.open(&path, &dir.path().join("work")).expect("opens");
    assert!(
        loudness(&mut again) > 0.1,
        "the recording did not come along"
    );
}

#[test]
fn a_track_travels_with_its_sound_and_loses_only_what_is_not_there() {
    let mut d = Desk::new();
    let keys = d.synth("Keys");
    let bus = d.here.ids().track();
    let gain = d.here.ids().processor();
    d.here.edit_all([
        Command::from(TrackCommand::Add {
            id: bus,
            kind: TrackKind::Bus,
            name: "Group".into(),
        }),
        PluginCommand::Insert {
            track: keys,
            slot: PluginSlot::Fx(0),
            id: gain,
            plugin: PluginRef::Builtin(BuiltinId::Gain),
        }
        .into(),
        PluginCommand::SetParam {
            track: keys,
            slot: PluginSlot::Fx(0),
            param: 0,
            value: -12.0,
        }
        .into(),
    ]);
    // Measured straight to the master, where the copy will be: a group has a
    // pan law of its own.
    let before = loudness(&mut d.here);
    d.here.edit(RoutingCommand::SetRoute {
        id: keys,
        route: Route::Track(bus),
    });
    d.select(|s| s.select_track(keys));
    assert_eq!(d.act("edit.copy").as_deref(), Some("Copied the track"));

    d.cross();
    d.act("edit.paste");
    let t = &d.here.document().tracks[0];
    assert_eq!(t.name, "Keys");
    assert_eq!(t.route, Route::Master, "the group is not in this project");
    assert_eq!(t.fx[0].params, [(0, -12.0)]);
    let here = loudness(&mut d.here);
    assert!((here - before).abs() < 1e-4, "{here} is not {before}");

    // With its group, it keeps it — the copy of it.
    d.cross();
    d.select(|s| {
        s.select_track(keys);
        s.add_track(bus);
    });
    d.act("edit.copy");
    d.cross();
    d.act("edit.paste");
    let doc = d.here.document();
    assert_eq!(doc.tracks.len(), 3);
    assert_eq!(doc.tracks[1].route, Route::Track(doc.tracks[2].id));
}

#[test]
fn a_track_is_cut_and_pasted_at_home_too() {
    let mut d = Desk::new();
    let (a, b) = (d.synth("A"), d.synth("B"));
    d.select(|s| s.select_track(a));
    d.act("edit.copy");
    d.act("edit.paste");
    let names = |d: &Desk| -> Vec<String> {
        let tracks = &d.here.document().tracks;
        tracks.iter().map(|t| t.name.clone()).collect()
    };
    assert_eq!(names(&d), ["A", "A copy", "B"], "beside the one selected");
    d.act("edit.undo");

    d.select(|s| s.select_track(a));
    d.act("edit.cut");
    assert_eq!(names(&d), ["B"]);
    d.select(|s| s.select_track(b));
    d.act("edit.paste");
    assert_eq!(names(&d), ["B", "A"], "moved, so it is still called A");
}

#[test]
fn the_clipboard_outlives_the_project_it_was_copied_in() {
    // With tabs switched off, New and Open put another document where this one
    // was: the copy has to survive that as well, recording and all.
    let mut d = Desk::new();
    let (track, clip) = d.take("Vox");
    d.select(|s| s.select_clip(track, clip));
    d.act("edit.copy");
    d.act("project.new");
    assert!(d.here.document().tracks.is_empty());
    assert!(matches!(d.driver.edit.clipboard, Clipboard::Clips(_)));
    d.act("edit.paste");
    assert_eq!(d.here.document().tracks[0].name, "Vox");
    assert!(loudness(&mut d.here) > 0.1);
}

#[test]
fn a_recording_lasts_as_long_at_another_tempo() {
    let mut d = Desk::new();
    let (track, _) = d.take("Vox");
    d.select(|s| s.select_track(track));
    d.act("edit.copy");
    d.cross();
    d.here
        .edit(applause_model::tempo::TempoCommand::Set { bpm: 60.0 });
    d.act("edit.paste");
    // Four beats at 120 are two at 60.
    assert_eq!(d.here.document().tracks[0].audio_clips[0].len, BEAT * 2);
    d.here.transport(TransientCommand::Stop);
}

/// Ids are handed out from 1 in every project, so this is what would happen if
/// a paste believed the id: the clip would go to whatever has that number.
#[test]
fn a_paste_never_believes_an_id_from_another_project() {
    let mut d = Desk::new();
    let bass = d.synth("Bass");
    let clip = d.here.document().tracks[0].clips[0].id;
    d.select(|s| s.select_clip(bass, clip));
    d.act("edit.copy");
    d.cross();
    let lead = d.synth("Lead");
    assert_eq!(lead, bass, "the same id, and not the same track");
    d.select(|_| {});
    d.act("edit.paste");
    let doc = d.here.document();
    assert_eq!(doc.tracks[0].clips.len(), 1, "Lead was not touched");
    assert_eq!(doc.tracks[1].name, "Bass");
}

/// Clicking a header leaves the clips selected, for the piano roll's sake. It
/// is still the header that was clicked.
#[test]
fn copy_after_clicking_a_header_takes_the_track_and_after_a_clip_the_clip() {
    let mut d = Desk::new();
    let keys = d.synth("Keys");
    let clip = d.here.document().tracks[0].clips[0].id;
    d.select(|s| {
        s.select_clip(keys, clip);
        s.select_track(keys);
    });
    d.act("edit.copy");
    assert!(matches!(d.driver.edit.clipboard, Clipboard::Tracks(_)));
    d.select(|s| {
        s.select_track(keys);
        s.select_clip(keys, clip);
    });
    d.act("edit.copy");
    assert!(matches!(d.driver.edit.clipboard, Clipboard::Clips(_)));
}

/// A bypass lane names an effect as a parameter's lane does: the copy's is the
/// copy's own, and it outlives the track it was copied from.
#[test]
fn a_copied_tracks_bypass_lane_switches_the_copys_own_effect() {
    use applause_model::automation::{AutomationCommand, AutomationTarget};
    use applause_model::curve::Interp;
    let mut d = Desk::new();
    let keys = d.synth("Keys");
    let (fx, lane) = (d.here.ids().processor(), d.here.ids().lane());
    d.here.edit_all([
        Command::from(PluginCommand::Insert {
            track: keys,
            slot: PluginSlot::Fx(0),
            id: fx,
            plugin: PluginRef::Builtin(BuiltinId::Gain),
        }),
        AutomationCommand::AddLane {
            track: keys,
            lane,
            target: AutomationTarget::PluginBypass { processor: fx },
            default: 0.0,
            scale: None,
        }
        .into(),
        AutomationCommand::SetPoint {
            track: keys,
            lane,
            at: MusicalTime::ZERO,
            value: 1.0,
            interp: Interp::Hold,
            tension: 0.0,
        }
        .into(),
    ]);
    d.select(|s| s.select_track(keys));
    d.act("edit.duplicate");
    let copy = &d.here.document().tracks[1];
    let (target, own) = (copy.lanes[0].target, copy.fx[0].id);
    d.here.edit(TrackCommand::Remove { id: keys });
    assert!(d.here.last_error().is_none(), "{:?}", d.here.last_error());
    assert_eq!(target, AutomationTarget::PluginBypass { processor: own });
}

/// Trimmed by the verb or by its edge, a clip keeps its other takes.
#[test]
fn trimming_the_start_of_a_clip_keeps_its_other_takes() {
    use applause_model::takes::TakeCommand;
    let mut d = Desk::new();
    let (track, first) = d.take("Vox");
    let (second, comp) = (d.here.ids().clip(), d.here.ids().comp());
    d.here.edit_all([
        Command::from(ClipCommand::AddAudio {
            track,
            clip: second,
            source: AudioSource::Take(41),
            start: MusicalTime::ZERO,
            len: BEAT * 4,
            offset_samples: 0,
        }),
        TakeCommand::Stash { track, comp, stash: first, active: second }.into(),
    ]);
    assert_eq!(d.here.document().tracks[0].takes.len(), 1);
    d.here.transport(TransientCommand::Locate { at: BEAT });
    d.select(|s| s.select_clip(track, second));
    d.act("clip.trim-start-to-playhead");
    let t = &d.here.document().tracks[0];
    assert_eq!(t.audio_clips[0].start, BEAT);
    assert_eq!(t.takes.len(), 1, "the other take went with the trim");
}

#[test]
fn the_last_control_touched_stays_with_its_project() {
    let mut d = Desk::new();
    let track = d.synth("Keys");
    let pan = Outcome::command(TrackCommand::SetPan { id: track, pan: 0.25 });
    d.driver.apply(&mut d.here, pan);
    let was = d.driver.touched;
    assert!(was.is_some());
    d.cross();
    assert_eq!(d.driver.touched, None, "nothing was touched in this project");
    d.cross();
    assert_eq!(d.driver.touched, was);
}

#[test]
fn a_project_opened_in_place_of_another_has_nothing_selected() {
    use applause_edit::action::Value;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("b.applause");
    let mut d = Desk::new();
    d.synth("Other");
    d.here.save(&path).expect("saves");
    d.cross();
    let track = d.synth("Mine");
    let clip = d.here.document().track(track).unwrap().clips[0].id;
    d.select(|s| s.select_clip(track, clip));
    let asked = Some(Value::Text(path.display().to_string()));
    d.driver.run(&mut d.here, "project.open", asked).expect("opens");
    assert_eq!(d.here.document().tracks[0].name, "Other");
    assert!(!d.driver.edit.selection.clips().contains(clip), "the last project's clip");
}

/// Run `id` on a file of this name in `dir`.
fn on_file(d: &mut Desk, id: &str, file: &std::path::Path) -> Option<String> {
    let value = applause_edit::action::Value::Text(file.display().to_string());
    let done = d.driver.run(&mut d.here, id, Some(value)).expect(id);
    assert!(done.rejected().is_empty(), "{id}: {:?}", done.rejected());
    assert!(done.unavailable.is_empty(), "{id}: {:?}", done.unavailable);
    done.status
}

#[test]
fn saved_tracks_bring_their_sound_and_wiring_to_another_song_and_no_music() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("Bass and Room.applause");
    let mut d = Desk::new();
    let bass = d.synth("Bass");
    let ids = d.here.ids();
    let (room, dry, reverb) = (ids.track(), ids.track(), ids.processor());
    let bus = |id, name: &str| {
        let (kind, name) = (TrackKind::Bus, name.into());
        Command::from(TrackCommand::Add { id, kind, name })
    };
    let send = |dest| RoutingCommand::AddSend {
        id: bass,
        dest,
        level_db: -9.0,
        pre: false,
    };
    d.here.edit_all([
        bus(room, "Room"),
        bus(dry, "Left behind"),
        send(room).into(),
        send(dry).into(),
        PluginCommand::Insert {
            track: room,
            slot: PluginSlot::Fx(0),
            id: reverb,
            plugin: PluginRef::Builtin(BuiltinId::Reverb),
        }
        .into(),
    ]);
    d.select(|s| {
        s.add_track(bass);
        s.add_track(room);
    });
    let before = d.here.document().clone();
    let status = on_file(&mut d, "track.save-selected", &file);
    assert_eq!(status.as_deref(), Some("Saved 2 tracks as Bass and Room.applause"));
    assert_eq!(d.here.document().tracks, before.tracks, "the song itself is left alone");
    assert!(d.here.is_dirty() && d.here.path().is_none(), "and is not what was saved");

    d.cross();
    let own = d.synth("Own");
    d.select(|s| s.select_track(own));
    on_file(&mut d, "track.add-saved", &file);
    let doc = d.here.document();
    let names: Vec<&str> = doc.tracks.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["Own", "Bass", "Room"]);
    let (bass, room) = (&doc.tracks[1], &doc.tracks[2]);
    assert!(bass.clips.is_empty());
    assert_eq!(bass.instrument.as_ref().unwrap().params, before.tracks[0].instrument.as_ref().unwrap().params);
    assert_eq!(bass.sends.len(), 1);
    assert_eq!(bass.sends[0].dest, room.id);
    assert_ne!(bass.id, own);
    assert_eq!(room.fx.len(), 1);
    // They are in hand, and go in one step.
    let (bass, room) = (bass.id, room.id);
    let picked = d.driver.edit.selection.tracks();
    assert!(picked.contains(bass) && picked.contains(room) && !picked.contains(own));
    d.act("edit.undo");
    assert_eq!(d.here.document().tracks.len(), 1);
}

#[test]
fn the_tracks_of_a_whole_project_come_with_what_is_on_them() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("Song.applause");
    let mut d = Desk::new();
    d.take("Vox");
    on_file(&mut d, "project.save-as", &file);
    d.cross();
    on_file(&mut d, "track.add-saved", &file);
    assert_eq!(d.here.document().tracks[0].audio_clips.len(), 1);
    assert!(loudness(&mut d.here) > 0.1, "and it is heard");
    assert!(d.here.path().is_none(), "this is not that project");
}

#[test]
fn a_song_begun_from_a_template_is_nobodys_yet() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("Band.applause");
    let mut d = Desk::new();
    d.synth("Bass");
    d.take("Vox");
    on_file(&mut d, "project.save-as-template", &file);
    assert!(d.here.is_dirty() && d.here.path().is_none());
    let template = std::fs::read(&file).unwrap();

    d.cross();
    on_file(&mut d, "project.new-from-template", &file);
    assert_eq!(d.here.document().tracks.len(), 2);
    assert!(d.here.path().is_none() && !d.here.is_dirty());
    assert!(loudness(&mut d.here) > 0.1);
    // Saved, it is a file of its own, recording and all.
    let song = dir.path().join("Song.applause");
    on_file(&mut d, "project.save-as", &song);
    assert_eq!(std::fs::read(&file).unwrap(), template);
    std::fs::remove_file(&file).unwrap();
    on_file(&mut d, "project.open", &song);
    assert!(loudness(&mut d.here) > 0.1);
}

#[test]
fn an_empty_song_goes_at_the_tempo_of_the_one_it_is_begun_from() {
    use applause_model::tempo::TempoCommand;
    let mut desk = Desk::new();
    let at = MusicalTime::ZERO;
    desk.here.edit(TempoCommand::Set { bpm: 92.0 });
    desk.here.edit(TempoCommand::SetTimeSignature { at, numer: 3, denom: 4 });
    let (track, clip) = desk.take("Voice");
    let len = |s: &Session| {
        let mut all = s.document().tracks.iter().flat_map(|t| t.audio_clips.iter());
        all.next_back().unwrap().len
    };
    let was = len(&desk.here);
    desk.select(|s| s.select_clip(track, clip));
    desk.act("edit.copy");
    desk.cross();
    let (empty, steps) = (desk.here.document().clone(), desk.here.history().depth().0);
    let said = desk.act("edit.paste").unwrap();
    assert!(said.contains("92 bpm"), "{said}");
    let first = desk.here.document().tempo.segments()[0];
    assert_eq!((first.bpm, first.numer), (92.0, 3));
    assert_eq!(len(&desk.here), was, "as many beats of the same");
    assert_eq!(desk.here.history().depth().0, steps + 1);
    desk.act("edit.undo");
    assert_eq!(*desk.here.document(), empty);
    // A song that is begun keeps its own.
    desk.synth("Keys");
    desk.act("edit.paste");
    assert_eq!(desk.here.document().tempo.segments()[0].bpm, 120.0);
    assert_ne!(len(&desk.here), was);
}
