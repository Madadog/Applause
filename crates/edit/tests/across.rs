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
