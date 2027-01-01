//! **Drum kits, end to end through the driver**: a kit on one track and on
//! many, one to the other and back, and hits that cross between tracks.

use applause_edit_shared as _;

use applause_edit::action::{Edit, Outcome, Value};
use applause_edit::drums::{map_of, Kit};
use applause_edit::ops::drums::{self as ops, Carried, Room, Split};
use applause_edit::{Cursor, Driver, Focus, PianoTarget, Selection};
use applause_model::automation::{AutomationCommand, AutomationTarget, Scale};
use applause_model::clip::{Clip, ClipCommand};
use applause_model::drums::{Drums, MapRef};
use applause_model::ids::{ClipId, KitId, TrackId};
use applause_model::note::{Expr, ExprPoint, Note, NoteCommand};
use applause_model::plugin::{BuiltinId, PluginCommand, PluginInstance, PluginRef, PluginSlot};
use applause_model::routing::Route;
use applause_model::track::{Track, TrackCommand, TrackKind};
use applause_model::{Command, Document};
use applause_session::{Config, Session};
use applause_time::MusicalTime;

const BEAT: MusicalTime = MusicalTime::BEAT;
const STEP: MusicalTime = MusicalTime(MusicalTime::BEAT.0 / 4);

struct Desk {
    driver: Driver,
    s: Session,
}

impl Desk {
    fn new() -> Self {
        Desk {
            driver: Driver::new(),
            s: Session::new(Config::default()),
        }
    }

    fn doc(&self) -> &Document {
        self.s.document()
    }

    /// Run an action, which must be there and whose commands must all be taken.
    fn act(&mut self, id: &str, value: &str) -> String {
        let value = (!value.is_empty()).then(|| Value::Text(value.into()));
        let done = self.driver.run(&mut self.s, id, value).expect(id);
        assert!(done.rejected().is_empty(), "{id}: {:?}", done.rejected());
        done.status.unwrap_or_default()
    }

    fn select(&mut self, f: impl FnOnce(&mut Selection)) {
        let mut sel = Selection::new();
        f(&mut sel);
        let out = Outcome {
            edits: vec![Edit::Selection(sel), Edit::Focus(Focus::Arrange)],
            ..Outcome::nothing()
        };
        self.driver.apply(&mut self.s, out);
    }

    fn select_track(&mut self, id: TrackId) {
        self.select(|s| s.select_track(id));
    }

    /// A track with `plugin` on it and one clip of `hits`: (pitch, sixteenth).
    fn track(&mut self, name: &str, plugin: BuiltinId, hits: &[(u8, i64)]) -> (TrackId, ClipId) {
        let ids = self.s.ids();
        let (id, clip) = (ids.track(), ids.clip());
        let mut t = Track::new(id, TrackKind::Midi, name.into());
        t.instrument = Some(PluginInstance::new(
            ids.processor(),
            PluginRef::Builtin(plugin),
        ));
        let mut c = Clip::new(clip, MusicalTime::ZERO, BEAT * 4);
        for (pitch, at) in hits {
            let (note, at) = (ids.note(), MusicalTime(STEP.0 * at));
            c.notes.push(Note::plain(note, *pitch, at, STEP, 0.8));
        }
        t.clips.push(c);
        let index = self.doc().tracks.len();
        self.s.edit(TrackCommand::Insert {
            track: Box::new(t),
            index,
        });
        (id, clip)
    }

    fn named(&self, name: &str) -> &Track {
        let found = self.doc().tracks.iter().find(|t| t.name == name);
        found.unwrap_or_else(|| panic!("no track {name}: {:?}", self.names()))
    }

    fn names(&self) -> Vec<&str> {
        self.doc().tracks.iter().map(|t| &t.name[..]).collect()
    }

    /// Two bars of the song.
    fn bounce(&mut self) -> Vec<f32> {
        let (l, mut r) = self.s.bounce(MusicalTime::ZERO, BEAT * 8);
        r.splice(0..0, l);
        r
    }
}

/// Kick, snare, closed and open hats, a tom.
const BEAT_ONE: &[(u8, i64)] = &[
    (36, 0),
    (36, 10),
    (38, 4),
    (38, 12),
    (42, 0),
    (42, 4),
    (46, 6),
    (42, 8),
    (45, 14),
];

/// Every hit of some tracks: (pitch, song time, length, velocity).
fn sounding(tracks: &[&Track]) -> Vec<(u8, i64, i64, u32)> {
    let mut out: Vec<_> = (tracks.iter().flat_map(|t| &t.clips))
        .flat_map(|c| {
            c.notes.iter().map(|n| {
                let at = (c.start + n.start).0;
                (n.pitch, at, n.len.0, (n.velocity * 1000.0) as u32)
            })
        })
        .collect();
    out.sort_unstable();
    out
}

fn loudest_difference(a: &[f32], b: &[f32]) -> f32 {
    assert_eq!(a.len(), b.len());
    a.iter()
        .zip(b)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f32::max)
}

// ---------------------------------------------------------------------------
// What is drums
// ---------------------------------------------------------------------------

#[test]
fn a_track_is_drums_by_its_instrument_its_name_or_its_notes() {
    let mut d = Desk::new();
    let (machine, _) = d.track("Track 1", BuiltinId::DrumMachine, &[]);
    let (beat, _) = d.track("Track 2", BuiltinId::PolySynth, BEAT_ONE);
    let (kick, _) = d.track("Kick", BuiltinId::PolySynth, &[(60, 0), (60, 4)]);
    let tune = [
        (60, 0),
        (64, 2),
        (67, 4),
        (72, 6),
        (71, 8),
        (67, 10),
        (62, 12),
    ];
    let (keys, _) = d.track("Keys", BuiltinId::PolySynth, &tune);
    let gm = Some(MapRef::builtin("gm"));
    let map = |id| map_of(d.doc().track(id).unwrap());
    assert_eq!(map(machine), gm);
    assert_eq!(map(beat), gm);
    assert_eq!(map(keys), None);
    // One note and a drum's name: a track that is one lane, at that note.
    let one = map(kick).unwrap();
    let lanes: Vec<_> = one
        .get()
        .lanes
        .iter()
        .map(|l| (l.note, &l.name[..]))
        .collect();
    assert_eq!(lanes, [(60, "Kick")]);
}

#[test]
fn a_note_the_map_has_no_name_for_is_a_lane_all_the_same() {
    let mut d = Desk::new();
    let (id, _) = d.track(
        "Drums",
        BuiltinId::DrumMachine,
        &[(36, 0), (3, 2), (100, 4)],
    );
    let kit = Kit::of(d.doc(), id).unwrap();
    let strange: Vec<_> = (kit.lanes.iter().filter(|l| !l.known))
        .map(|l| (l.note, l.shows(true)))
        .collect();
    assert_eq!(strange, [(100, true), (3, true)]);
    // Nor does hiding a lane hide what is played on it.
    d.select_track(id);
    d.act("drums.hide-lane", "Kick, Snare");
    let kit = Kit::of(d.doc(), id).unwrap();
    assert!(kit.lane(id, 36).unwrap().shows(false), "played");
    assert!(!kit.lane(id, 38).unwrap().shows(false), "not played");
}

#[test]
fn showing_drums_as_a_piano_roll_is_remembered_with_their_map() {
    let mut d = Desk::new();
    let (id, _) = d.track("Drums", BuiltinId::DrumMachine, BEAT_ONE);
    d.select_track(id);
    d.act("drums.set-map", "bfd3");
    d.act("drums.toggle-roll", "");
    assert!(Kit::shown(d.doc(), id).is_none());
    d.act("drums.toggle-roll", "");
    let kit = Kit::shown(d.doc(), id).unwrap();
    assert_eq!(kit.parts[0].map, MapRef::builtin("bfd3"));
    // And a track that is nothing like drums can be shown as drums.
    let (keys, _) = d.track("Keys", BuiltinId::PolySynth, &[(60, 0), (64, 0)]);
    d.select_track(keys);
    d.act("drums.toggle-roll", "");
    assert!(Kit::shown(d.doc(), keys).is_some());
}

#[test]
fn a_roll_is_a_keyboard_until_somebody_asks_for_drums() {
    let mut d = Desk::new();
    // By its instrument, by its name and by its notes.
    let (machine, _) = d.track("Beat", BuiltinId::DrumMachine, BEAT_ONE);
    let (named, _) = d.track("Kick", BuiltinId::PolySynth, &[(36, 0)]);
    let (played, _) = d.track("Lead", BuiltinId::PolySynth, BEAT_ONE);
    for id in [machine, named, played] {
        assert!(Kit::shown(d.doc(), id).is_none(), "{id:?}");
    }
    // That it is a kit is still known, for its pads and for taking it apart.
    assert!(Kit::of(d.doc(), machine).is_some());
    d.select_track(machine);
    d.act("drums.toggle-roll", "");
    assert!(Kit::shown(d.doc(), machine).is_some());
    assert!(Kit::shown(d.doc(), named).is_none());
}

// ---------------------------------------------------------------------------
// Maps
// ---------------------------------------------------------------------------

#[test]
fn retargeting_rewrites_the_notes_and_setting_the_map_does_not() {
    let mut d = Desk::new();
    let (id, _) = d.track(
        "Drums",
        BuiltinId::DrumMachine,
        &[(36, 0), (42, 2), (39, 4)],
    );
    d.select_track(id);
    let pitches = |d: &Desk| {
        let clips = &d.doc().track(id).unwrap().clips;
        clips[0].notes.iter().map(|n| n.pitch).collect::<Vec<_>>()
    };
    d.act("drums.set-map", "Addictive Drums 2");
    assert_eq!(pitches(&d), [36, 42, 39]);
    d.s.undo();
    let said = d.act("drums.retarget", "addictive");
    // The clap has no place on that kit: the snare is nearest.
    assert_eq!(pitches(&d), [36, 51, 38]);
    assert!(said.contains("Addictive"), "{said}");
    d.s.undo();
    assert_eq!(pitches(&d), [36, 42, 39], "one step");
    assert!(d.act("drums.set-map", "nonsense").contains("no drum map"));
}

#[test]
fn lanes_are_renamed_added_moved_and_taken_out() {
    let mut d = Desk::new();
    let (id, _) = d.track("Drums", BuiltinId::DrumMachine, BEAT_ONE);
    d.select_track(id);
    d.act("drums.rename-lane", &format!("{}/36=Boom", id.0));
    d.act("drums.add-lane", "100 Anvil");
    d.act("drums.lane-down", "Boom");
    d.act("drums.remove-lane", "Vibraslap");
    let kit = Kit::of(d.doc(), id).unwrap();
    let names: Vec<&str> = kit.lanes.iter().map(|l| &l.name[..]).collect();
    assert_eq!(&names[..2], ["Acoustic Kick", "Boom"]);
    assert_eq!(*names.last().unwrap(), "Anvil");
    assert!(!names.contains(&"Vibraslap"));
    assert_eq!(kit.parts[0].map.get().name, "General MIDI (edited)");
    assert!(d
        .act("drums.rename-lane", "Nothing = x")
        .contains("no drum lane"));
}

#[test]
fn a_map_goes_out_to_a_file_and_comes_back() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("kit").to_string_lossy().into_owned();
    let mut d = Desk::new();
    let (id, _) = d.track("Drums", BuiltinId::DrumMachine, BEAT_ONE);
    d.select_track(id);
    d.act("drums.learn-map", "");
    d.act("drums.rename-lane", "Low Tom=Thunder");
    let map = map_of(d.doc().track(id).unwrap()).unwrap();
    assert_eq!(map.get().lanes.len(), 5, "the notes played");
    d.act("drums.export-map", &file);
    let (other, _) = d.track("Keys", BuiltinId::PolySynth, &[(60, 0)]);
    d.select_track(other);
    d.act("drums.import-map", &format!("{file}.txt"));
    let there = map_of(d.doc().track(other).unwrap()).unwrap();
    assert_eq!(there.get().lanes, map.get().lanes);
    assert!(d
        .act("drums.import-map", "/nowhere.txt")
        .contains("nowhere"));
}

// ---------------------------------------------------------------------------
// One track, many tracks
// ---------------------------------------------------------------------------

#[test]
fn a_split_kit_is_one_step_and_the_same_lanes_and_hits() {
    let mut d = Desk::new();
    let (id, _) = d.track("Drums", BuiltinId::DrumMachine, BEAT_ONE);
    let before = d.doc().clone();
    let all = sounding(&[before.track(id).unwrap()]);
    d.select_track(id);
    d.act("drums.split-each", "");
    // The hats are one track: the closed one chokes the open one.
    assert_eq!(d.names(), ["Drums", "Kick", "Snare", "Hats", "Low Tom"]);
    let bus = d.named("Drums").clone();
    assert_eq!((bus.id, bus.kind), (id, TrackKind::Bus));
    assert!(bus.clips.is_empty() && bus.instrument.is_none());
    let children: Vec<&Track> = d.doc().tracks.iter().skip(1).collect();
    assert!(children.iter().all(|t| t.route == Route::Track(id)));
    assert!(children.iter().all(|t| t.instrument.is_some()));
    assert_eq!(sounding(&children), all);
    let kit = Kit::of(d.doc(), children[0].id).unwrap();
    assert_eq!(kit.parts.len(), 4, "one kit on the screen");
    assert!(kit.lane(children[2].id, 44).is_some(), "the pedal hat too");
    assert_eq!(kit.lanes.iter().filter(|l| l.note == 36).count(), 1);
    d.s.undo();
    assert_eq!(*d.doc(), before);
}

#[test]
fn a_kit_split_by_family_or_by_hand() {
    let mut d = Desk::new();
    let (id, _) = d.track("Drums", BuiltinId::DrumMachine, BEAT_ONE);
    d.select_track(id);
    d.act("drums.split-families", "");
    assert_eq!(d.names(), ["Drums", "Kick", "Snare", "Hats", "Toms"]);
    d.s.undo();
    d.select_track(id);
    d.act("drums.split", "kick + snare, hats");
    assert_eq!(d.names(), ["Drums", "Kick + snare", "Hats", "Rest"]);
    d.s.undo();
    d.select_track(id);
    assert!(d.act("drums.split", "kick, kazoo").contains("kazoo"));
}

/// One hit of each drum, all ringing together. The synth starts a voice where
/// the voice's last note left its wave, so only a first note is the same on a
/// synth of its own; with nothing but first notes, any difference is the mix's.
fn ringing(d: &mut Desk) -> TrackId {
    let (id, clip) = d.track("Drums", BuiltinId::PolySynth, &[]);
    for (i, pitch) in [36, 38, 42, 46, 45].into_iter().enumerate() {
        let note = d.s.ids().note();
        d.s.edit(NoteCommand::Add {
            track: id,
            clip,
            note,
            pitch,
            start: MusicalTime(STEP.0 * i as i64),
            len: BEAT * 2,
            velocity: 0.8,
        });
    }
    id
}

#[test]
fn splitting_a_kit_leaves_the_mix_as_it_was() {
    for law in applause_edit_laws() {
        let mut d = Desk::new();
        let id = ringing(&mut d);
        let delay = d.s.ids().processor();
        let cmds: [Command; 6] = [
            applause_model::routing::RoutingCommand::SetPanLaw { law }.into(),
            TrackCommand::SetGain { id, db: -7.0 }.into(),
            TrackCommand::SetPan { id, pan: 0.4 }.into(),
            TrackCommand::SetInputTrim { id, db: 5.0 }.into(),
            TrackCommand::SetPolarity { id, invert: true }.into(),
            PluginCommand::Insert {
                track: id,
                slot: PluginSlot::Fx(0),
                id: delay,
                plugin: PluginRef::Builtin(BuiltinId::Delay),
            }
            .into(),
        ];
        d.s.edit_all(cmds);
        let before = d.bounce();
        assert!(before.iter().any(|x| x.abs() > 0.05), "it sounds");
        d.select_track(id);
        d.act("drums.split-each", "");
        let after = d.bounce();
        let off = loudest_difference(&before, &after);
        assert!(off < 2e-4, "{law:?}: off by {off}");

        d.act("drums.merge", "");
        assert_eq!(d.names(), ["Drums"]);
        let off = loudest_difference(&before, &d.bounce());
        assert!(off < 2e-4, "{law:?}, merged again: off by {off}");
    }
}

#[test]
fn merging_a_split_kit_gives_the_track_it_was() {
    let mut d = Desk::new();
    let (id, clip) = d.track("Drums", BuiltinId::DrumMachine, BEAT_ONE);
    let (lane, processor) = {
        let p = d.doc().track(id).unwrap().instrument.as_ref().unwrap().id;
        let ids = d.s.ids();
        (ids.lane(), p)
    };
    let note = d.doc().track(id).unwrap().clips[0].notes[0].id;
    let bend = vec![ExprPoint::new(MusicalTime(40), 0.5)];
    let target = AutomationTarget::PluginParam {
        processor,
        param: 1,
    };
    d.s.edit_all([
        Command::from(TrackCommand::SetGain { id, db: -3.0 }),
        AutomationCommand::AddLane {
            track: id,
            lane,
            target,
            default: 0.5,
            scale: Some(Scale::new(0.0, 1.0)),
        }
        .into(),
        AutomationCommand::SetPoint {
            track: id,
            lane,
            at: BEAT * 2,
            value: 0.75,
            interp: applause_model::curve::Interp::Smooth,
            tension: 0.5,
        }
        .into(),
        NoteCommand::SetExpression {
            track: id,
            clip,
            note,
            which: Expr::Pitch,
            points: bend.clone(),
        }
        .into(),
        ClipCommand::SetName {
            track: id,
            clip,
            name: Some("Verse".into()),
        }
        .into(),
    ]);
    let before = d.doc().track(id).unwrap().clone();
    d.select_track(id);
    d.act("drums.split-each", "");
    for t in d.doc().tracks.iter().skip(1) {
        assert_eq!(t.lanes.len(), 1, "{} is played the same way", t.name);
        assert_ne!(t.lanes[0].target, target, "its own instrument, not the old");
    }
    assert_eq!(
        d.named("Kick").clips[0].notes[0]
            .expression
            .get(Expr::Pitch),
        bend
    );

    let said = d.act("drums.merge", "");
    assert_eq!(said, "4 tracks merged");
    let after = d.doc().track(id).unwrap().clone();
    assert_eq!(d.doc().tracks.len(), 1);
    assert_eq!(sounding(&[&after]), sounding(&[&before]));
    assert_eq!((after.kind, after.gain_db), (before.kind, before.gain_db));
    assert_eq!(after.input_trim_db, 0.0);
    assert_eq!(after.clips[0].name, before.clips[0].name);
    assert_eq!(after.lanes.len(), 1);
    assert_eq!(after.lanes[0].curve, before.lanes[0].curve);
    let kick = after.clips[0].notes.iter().find(|n| n.pitch == 36).unwrap();
    assert_eq!(kick.expression.get(Expr::Pitch), bend);
    let p = |t: &Track| t.instrument.clone().map(|p| (p.plugin, p.params));
    assert_eq!(p(&after), p(&before));
}

#[test]
fn tracks_with_different_sounds_merge_only_onto_the_one_that_is_chosen() {
    let mut d = Desk::new();
    let (kit, _) = d.track("Kit", BuiltinId::DrumMachine, &[(36, 0)]);
    let (snare, _) = d.track("Snare", BuiltinId::PolySynth, &[(60, 4), (60, 12)]);
    d.select(|s| [kit, snare].into_iter().for_each(|id| s.add_track(id)));
    let said = d.act("drums.merge", "");
    assert!(said.contains("whose to keep"), "{said}");
    d.act("drums.merge-keeping", "Kit");
    assert_eq!(d.names(), ["Kit"]);
    // The sampler's middle C was its snare, and the kit's is 38.
    let got = sounding(&[d.named("Kit")]);
    let got: Vec<_> = got.iter().map(|n| n.0).collect();
    assert_eq!(got, [36, 38, 38]);
}

#[test]
fn clips_that_overlap_merge_into_one_and_what_was_cut_off_stays_silent() {
    let mut d = Desk::new();
    let (a, _) = d.track("Kick", BuiltinId::PolySynth, &[(60, 0), (60, 15)]);
    let (b, clip) = d.track("Snare", BuiltinId::PolySynth, &[(62, 0), (62, 7)]);
    // The snare's clip starts half a bar later and stops before its last hit.
    d.s.edit_all([
        Command::from(ClipCommand::Move {
            track: b,
            clip,
            start: BEAT * 2,
        }),
        ClipCommand::Resize {
            track: b,
            clip,
            len: BEAT,
        }
        .into(),
    ]);
    d.select(|s| {
        s.add_track(a);
        s.add_track(b);
    });
    d.act("drums.group", "");
    d.act("drums.merge", "");
    let t = &d.doc().tracks[0];
    assert_eq!((t.clips.len(), t.clips[0].len), (1, BEAT * 4));
    let got: Vec<_> = sounding(&[t]).iter().map(|n| (n.0, n.1 / STEP.0)).collect();
    assert_eq!(got, [(60, 0), (60, 15), (62, 8)]);
    // Two one-lane maps are one of two lanes.
    let kit = Kit::of(d.doc(), a).unwrap();
    let names: Vec<_> = kit.lanes.iter().map(|l| &l.name[..]).collect();
    assert_eq!(names, ["Kick", "Snare"]);
}

#[test]
fn a_lane_moves_to_a_track_of_its_own_with_the_same_strip() {
    let mut d = Desk::new();
    let id = ringing(&mut d);
    let fx = d.s.ids().processor();
    d.s.edit_all([
        Command::from(TrackCommand::SetGain { id, db: -4.0 }),
        TrackCommand::SetPan { id, pan: -0.5 }.into(),
        PluginCommand::Insert {
            track: id,
            slot: PluginSlot::Fx(0),
            id: fx,
            plugin: PluginRef::Builtin(BuiltinId::Delay),
        }
        .into(),
    ]);
    let before = d.bounce();
    let hits = sounding(&[d.doc().track(id).unwrap()]);
    d.select_track(id);
    d.act("drums.move-lane-out", "Closed Hat, Open Hat");
    assert_eq!(d.names(), ["Drums", "Hats"]);
    let hats = d.named("Hats").clone();
    assert_eq!((hats.gain_db, hats.pan, hats.fx.len()), (-4.0, -0.5, 1));
    assert_ne!(hats.fx[0].id, fx);
    let both: Vec<&Track> = d.doc().tracks.iter().collect();
    assert_eq!(sounding(&both), hits);
    let kit = Kit::of(d.doc(), id).unwrap();
    assert_eq!(kit.parts.len(), 2);
    assert_eq!(kit.lanes.iter().filter(|l| l.note == 42).count(), 1);
    let off = loudest_difference(&before, &d.bounce());
    assert!(off < 2e-4, "off by {off}");
    d.select_track(hats.id);
    assert!(d
        .act("drums.move-lane-out", "Closed Hat, Open Hat")
        .contains("all"));
}

// ---------------------------------------------------------------------------
// Separate tracks as a kit
// ---------------------------------------------------------------------------

/// Three tracks: kick and snare at middle C and D, and a whole machine.
fn separate(d: &mut Desk) -> [TrackId; 3] {
    let (a, _) = d.track("Kick", BuiltinId::PolySynth, &[(60, 0), (60, 8)]);
    let (b, _) = d.track("Crunch", BuiltinId::PolySynth, &[(62, 4)]);
    let (c, _) = d.track("Machine", BuiltinId::DrumMachine, &[(42, 2)]);
    d.select(|s| [a, b, c].into_iter().for_each(|id| s.add_track(id)));
    d.act("drums.group", "");
    [a, b, c]
}

#[test]
fn separate_tracks_are_grouped_selected_and_ungrouped() {
    let mut d = Desk::new();
    let [a, b, c] = separate(&mut d);
    let kit = Kit::of(d.doc(), b).unwrap();
    assert_eq!(kit.tracks().collect::<Vec<_>>(), [a, b, c]);
    // A whole track, at the note it plays.
    let first: Vec<_> = kit.lanes[..2]
        .iter()
        .map(|l| (l.track, l.note, &l.name[..]))
        .collect();
    assert_eq!(first, [(a, 60, "Kick"), (b, 62, "Crunch")]);

    d.select_track(a);
    d.act("drums.select-kit", "");
    assert_eq!(d.driver.edit.selection.tracks().len(), 3);
    d.select_track(b);
    d.act("drums.leave-kit", "");
    assert_eq!(Kit::of(d.doc(), a).unwrap().parts.len(), 2);
    d.select_track(a);
    d.act("drums.ungroup", "");
    assert_eq!(Kit::of(d.doc(), a).unwrap().parts.len(), 1);
    assert_eq!(Kit::of(d.doc(), a).unwrap().lanes[0].name, "Kick");
}

#[test]
fn a_hit_moved_to_a_lane_of_another_track_goes_to_that_track() {
    let mut d = Desk::new();
    let [a, b, _] = separate(&mut d);
    let doc = d.doc().clone();
    let (clip, n) = (
        &doc.track(a).unwrap().clips[0],
        &doc.track(a).unwrap().clips[0].notes[1],
    );
    let hit = Carried {
        from: (a, clip.id, n.id),
        to: (b, 62),
        at: clip.start + n.start + STEP,
    };
    let kit = [a, b];
    let (cmds, now) = ops::carry_hits(&doc, d.s.ids(), &kit, &[hit], false);
    d.s.edit_all(cmds);
    let at = |d: &Desk, id| -> Vec<(u8, i64)> {
        let got = sounding(&[d.doc().track(id).unwrap()]);
        got.iter().map(|n| (n.0, n.1 / STEP.0)).collect()
    };
    assert_eq!(at(&d, a), [(60, 0)]);
    assert_eq!(at(&d, b), [(62, 4), (62, 9)]);
    assert_eq!(
        now[0].0,
        d.doc().track(b).unwrap().clips[0].id,
        "still selected"
    );
    d.s.undo();
    let (cmds, _) = ops::carry_hits(&doc, d.s.ids(), &kit, &[hit], true);
    d.s.edit_all(cmds);
    assert_eq!(at(&d, a).len(), 2, "a copy leaves the first where it was");
    assert_eq!(at(&d, b).len(), 2);
}

#[test]
fn a_hit_where_its_track_has_no_clip_gets_one_like_the_rest_of_the_kit() {
    let mut d = Desk::new();
    let (a, _) = d.track("Kick", BuiltinId::PolySynth, &[(60, 0)]);
    let (b, clip) = d.track("Snare", BuiltinId::PolySynth, &[(62, 0)]);
    d.s.edit(ClipCommand::Resize {
        track: b,
        clip,
        len: BEAT,
    });
    let ids = &mut d.s.ids().clone();
    let doc = d.doc().clone();
    let n = |at| Note::plain(applause_model::NoteId(0), 62, at, STEP, 0.8);

    // The clip it has is brought up to the others' bar line.
    let mut room = Room::new(&doc, [a, b]);
    assert_eq!(room.add(ids, b, &n(BEAT * 3)).unwrap().0, clip);
    assert_eq!(
        room.add(ids, b, &n(BEAT * 2)).unwrap().0,
        clip,
        "and only once"
    );
    let resizes = |c: &&Command| matches!(c, Command::Clip(ClipCommand::Resize { len, .. }) if *len == BEAT * 4);
    assert_eq!(room.commands.iter().filter(resizes).count(), 1);
    // After the last of the kit's bars it is made longer, to the end of a bar.
    assert_eq!(room.add(ids, b, &n(BEAT * 9)).unwrap().0, clip);
    let last = room.commands.iter().rev().find(|c| matches!(c, Command::Clip(_)));
    assert!(matches!(last, Some(Command::Clip(ClipCommand::Resize { len, .. })) if *len == BEAT * 12));

    // A track with nothing there gets a clip over the same bars.
    let mut bare = doc.clone();
    bare.apply(ClipCommand::Remove { track: b, clip });
    let mut room = Room::new(&bare, [a, b]);
    let (new, _) = room.add(ids, b, &n(BEAT * 3)).unwrap();
    for cmd in room.commands {
        bare.apply(cmd);
    }
    let c = &bare.track(b).unwrap().clips[0];
    assert_eq!((c.id, c.start, c.len), (new, MusicalTime::ZERO, BEAT * 4));
    assert_eq!(c.notes[0].start, BEAT * 3);
}

// ---------------------------------------------------------------------------
// Copies
// ---------------------------------------------------------------------------

fn kits(doc: &Document) -> Vec<KitId> {
    (doc.tracks.iter().filter_map(|t| t.drums.as_ref()))
        .map(|d| d.kit)
        .collect()
}

#[test]
fn a_copied_kit_is_another_kit_and_a_copied_track_of_it_is_not() {
    let mut d = Desk::new();
    let [a, b, c] = separate(&mut d);
    d.select(|s| [a, b, c].into_iter().for_each(|id| s.add_track(id)));
    d.act("track.duplicate-selected", "");
    let k = kits(d.doc());
    assert_eq!(k.len(), 6);
    let (old, new) = (k[0], k[1]);
    assert_ne!(old, new);
    assert_eq!(k, [old, new, old, new, old, new]);
    d.s.undo();
    d.select_track(a);
    d.act("track.duplicate-selected", "");
    let k = kits(d.doc());
    assert!(k.iter().all(|x| *x == old) && k.len() == 4);
    d.s.undo();
    d.select(|s| [a, b, c].into_iter().for_each(|id| s.add_track(id)));
    d.act("edit.copy", "");
    d.act("edit.paste", "");
    let k = kits(d.doc());
    assert_eq!(k.iter().filter(|x| **x == old).count(), 3);
    assert_eq!(k.len(), 6);
}

#[test]
fn a_kit_pasted_in_another_project_is_one_kit_there() {
    let mut d = Desk::new();
    let all = separate(&mut d);
    let clips: Vec<(TrackId, ClipId)> = (d.doc().tracks.iter())
        .map(|t| (t.id, t.clips[0].id))
        .collect();
    for whole in [true, false] {
        d.select(|s| match whole {
            true => all.into_iter().for_each(|id| s.add_track(id)),
            false => clips.iter().for_each(|(t, c)| s.add_clip(*t, *c)),
        });
        d.act("edit.copy", "");
        let mut there = d.s.beside();
        let mut cursor = Cursor::on(&there);
        d.driver.carry(&mut d.s).unwrap();
        d.driver.swap_cursor(&mut cursor);
        d.driver.run(&mut there, "edit.paste", None).unwrap();
        let doc = there.document();
        let k = kits(doc);
        assert_eq!(k.len(), 3, "whole tracks: {whole}");
        assert!(k.iter().all(|x| *x == k[0]));
        let kit = Kit::of(doc, doc.tracks[1].id).unwrap();
        assert_eq!(kit.lanes[1].name, "Crunch");
        d.driver.swap_cursor(&mut cursor);
    }
}

#[test]
fn a_kit_is_saved_and_opened_again_and_its_id_is_not_used_twice() {
    let dir = tempfile::tempdir().unwrap();
    let mut d = Desk::new();
    let [a, ..] = separate(&mut d);
    let k = Kit::of(d.doc(), a).unwrap().id.unwrap();
    let path = dir.path().join("song.applause");
    d.act("project.save-as", &path.to_string_lossy());
    let mut other = Desk::new();
    other.act("project.open", &path.to_string_lossy());
    assert_eq!(
        Kit::of(other.doc(), a).unwrap(),
        Kit::of(d.doc(), a).unwrap()
    );
    assert_ne!(other.s.ids().kit(), k);
}

// ---------------------------------------------------------------------------
// Hits
// ---------------------------------------------------------------------------

#[test]
fn accents_flams_and_rolls() {
    let mut d = Desk::new();
    let (id, clip) = d.track("Drums", BuiltinId::DrumMachine, &[(38, 4), (38, 8)]);
    let first = d.doc().track(id).unwrap().clips[0].notes[0].id;
    let select = |d: &mut Desk| {
        d.select(|s| s.select_note(clip, first));
        let focus = Focus::Piano(PianoTarget { track: id, clip });
        let out = Outcome::edit(Edit::Focus(focus));
        d.driver.apply(&mut d.s, out);
    };
    let hits = |d: &Desk| sounding(&[d.doc().track(id).unwrap()]);
    select(&mut d);
    d.act("drums.accent", "");
    assert_eq!(hits(&d)[0].3, 1000);
    d.act("drums.accent", "");
    assert_eq!(hits(&d)[0].3, 800);
    d.act("drums.flam", "");
    let h = hits(&d);
    assert_eq!((h.len(), h[0].1), (3, STEP.0 * 4 - 96));
    assert!(h[0].3 < h[1].3, "the grace note is softer");
    d.s.undo();
    d.act("edit.set-snap", "1/16");
    d.act("drums.fill", "");
    let h = hits(&d);
    // Thirty-seconds from one hit to the next.
    assert_eq!(h.len(), 2 + 7);
    assert!(h.windows(2).all(|w| w[1].1 - w[0].1 == STEP.0 / 2));
}

/// The document refuses what no grid could draw.
#[test]
fn a_map_that_has_a_note_twice_is_refused() {
    let mut d = Desk::new();
    let (id, _) = d.track("Drums", BuiltinId::DrumMachine, &[]);
    let mut map = MapRef::builtin("gm").edited();
    map.lanes.push(map.lanes[0].clone());
    let drums = Some(Box::new(Drums::new(KitId(9), MapRef::own(map))));
    let events = d.s.edit(TrackCommand::SetDrums { id, drums });
    assert!(format!("{events:?}").contains("twice"), "{events:?}");
    assert!(d.doc().track(id).unwrap().drums.is_none());
}

/// Splitting and merging ten thousand hits. Prints how long each took
/// (`--nocapture`), and fails only if somebody would have to wait for it.
#[test]
fn a_long_part_is_split_and_merged_while_you_wait() {
    let mut d = Desk::new();
    let hits: Vec<(u8, i64)> = (0..10_000)
        .map(|i| ([36, 42, 38, 46, 45][i % 5], i as i64 / 2))
        .collect();
    let (id, clip) = d.track("Drums", BuiltinId::DrumMachine, &hits);
    d.s.edit(ClipCommand::Resize {
        track: id,
        clip,
        len: MusicalTime(STEP.0 * 5_000),
    });
    let all = sounding(&[d.doc().track(id).unwrap()]);
    d.select_track(id);
    let t0 = std::time::Instant::now();
    d.act("drums.split-each", "");
    let split = t0.elapsed();
    assert_eq!(d.doc().tracks.len(), 5);
    let t0 = std::time::Instant::now();
    d.act("drums.merge", "");
    let merge = t0.elapsed();
    let t0 = std::time::Instant::now();
    d.s.undo();
    d.s.undo();
    let undo = t0.elapsed();
    eprintln!("10,000 hits: split {split:?}, merge {merge:?}, undo both {undo:?}");
    assert_eq!(sounding(&[d.doc().track(id).unwrap()]), all);
    assert!(split.as_secs_f32() < 5.0, "split took {split:?}");
    assert!(merge.as_secs_f32() < 10.0, "merge took {merge:?}");
}

fn applause_edit_laws() -> [applause_model::routing::PanLaw; 2] {
    use applause_model::routing::PanLaw;
    [PanLaw::Minus3dB, PanLaw::Minus4_5dB]
}

#[test]
fn a_split_says_which_tracks_it_would_make() {
    let mut d = Desk::new();
    let (id, _) = d.track("Drums", BuiltinId::DrumMachine, BEAT_ONE);
    let plan = ops::plan(d.doc(), id, &Split::Family);
    let names: Vec<&str> = plan.iter().map(|(n, _)| &n[..]).collect();
    assert_eq!(names, ["Kick", "Snare", "Hats", "Toms"]);
}

#[test]
fn the_note_verbs_mean_lanes_and_the_whole_kit_on_drums() {
    let mut d = Desk::new();
    let (id, _) = d.track("Drums", BuiltinId::DrumMachine, BEAT_ONE);
    d.select_track(id);
    d.act("drums.split-each", "");
    let (kick, snare) = (d.named("Kick").clone(), d.named("Snare").clone());
    let open = |d: &mut Desk, t: &Track| {
        let (track, clip) = (t.id, t.clips[0].id);
        let focus = Focus::Piano(PianoTarget { track, clip });
        d.driver.apply(&mut d.s, Outcome::edit(Edit::Focus(focus)));
    };
    d.select(|s| s.select_note(kick.clips[0].id, kick.clips[0].notes[0].id));
    open(&mut d, &kick);

    // Down from the kick is the next lane, on the next track.
    d.act("note.nudge-down", "");
    assert_eq!(d.named("Kick").clips[0].notes.len(), 1);
    assert_eq!(sounding(&[d.named("Snare")])[0].0, 38);
    d.act("note.nudge-up", "");
    assert_eq!(d.named("Kick").clips[0].notes.len(), 2, "and back");
    assert!(d.act("note.nudge-up", "").contains("no lane"));

    // All of it, copied and pasted two bars on, each hit on its own track.
    d.act("edit.select-all", "");
    assert_eq!(d.driver.edit.selection.note_count(), BEAT_ONE.len());
    d.act("edit.copy", "");
    for t in d.doc().tracks.clone() {
        for c in &t.clips {
            d.s.edit(ClipCommand::Resize {
                track: t.id,
                clip: c.id,
                len: BEAT * 8,
            });
        }
    }
    d.s.transport(applause_model::TransientCommand::Locate { at: BEAT * 4 });
    open(&mut d, &snare);
    d.act("edit.paste", "");
    assert_eq!(sounding(&[d.named("Kick")]).len(), 4);
    assert_eq!(sounding(&[d.named("Hats")]).len(), 8);
}

#[test]
fn a_hit_copied_past_the_end_of_its_clip_is_still_heard() {
    let mut d = Desk::new();
    let (id, clip) = d.track("Drums", BuiltinId::DrumMachine, &[(36, 14)]);
    let note = d.doc().track(id).unwrap().clips[0].notes[0].id;
    let hit = Carried {
        from: (id, clip, note),
        to: (id, 36),
        at: BEAT * 5,
    };
    let doc = d.doc().clone();
    let (cmds, _) = ops::carry_hits(&doc, d.s.ids(), &[id], &[hit], true);
    d.s.edit_all(cmds);
    let c = &d.doc().track(id).unwrap().clips[0];
    assert_eq!((c.notes.len(), c.len), (2, BEAT * 8));
}

#[test]
fn a_plugin_that_names_no_notes_is_not_made_a_map_of() {
    let mut d = Desk::new();
    let (id, _) = d.track("Drums", BuiltinId::DrumMachine, BEAT_ONE);
    d.select_track(id);
    let before = d.doc().clone();
    d.driver.run(&mut d.s, "drums.plugin-map", None);
    assert_eq!(*d.doc(), before, "the drum machine is no plugin to ask");
    let instrument = d.doc().track(id).unwrap().instrument.as_ref().unwrap().id;
    assert!(d.s.note_names(instrument).is_empty());
}

#[test]
fn lanes_moved_out_take_a_bypass_lane_that_is_their_own_effects() {
    let mut d = Desk::new();
    let (kit, _) = d.track("Kit", BuiltinId::DrumMachine, BEAT_ONE);
    let (fx, lane) = (d.s.ids().processor(), d.s.ids().lane());
    d.s.edit_all([
        Command::from(PluginCommand::Insert {
            track: kit,
            slot: PluginSlot::Fx(0),
            id: fx,
            plugin: PluginRef::Builtin(BuiltinId::Gain),
        }),
        AutomationCommand::AddLane {
            track: kit,
            lane,
            target: AutomationTarget::PluginBypass { processor: fx },
            default: 0.0,
            scale: None,
        }
        .into(),
    ]);
    let doc = d.doc().clone();
    let (cmds, new) = ops::move_out(&doc, d.s.ids(), kit, &[42, 46]).unwrap();
    d.s.edit_all(cmds);
    let t = d.doc().track(new).unwrap();
    let own = t.fx[0].id;
    assert_eq!(t.lanes[0].target, AutomationTarget::PluginBypass { processor: own });
}
