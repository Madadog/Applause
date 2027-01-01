//! **The master channel in the document**: that it is a strip like the others
//! where that is wanted and is none of the tracks where it is not, and that a
//! project which puts nothing on it is written as it was before it could.

use std::path::PathBuf;

use applause_model::automation::{AutomationCommand, AutomationTarget};
use applause_model::clip::{AudioSource, ClipCommand};
use applause_model::document::{Command, Event};
use applause_model::file::{read_json, to_json};
use applause_model::ids::{ClipId, IdAlloc, LaneId, ProcessorId, TrackId};
use applause_model::learn::LearnCommand;
use applause_model::plugin::{Patch, PluginCommand, PluginRef, PluginSlot};
use applause_model::routing::{Route, RoutingCommand};
use applause_model::track::{Track, TrackCommand, TrackKind};
use applause_model::{Document, History};
use applause_plugin::{BuiltinId, Scale};
use applause_time::MusicalTime;

const MASTER: TrackId = TrackId::MASTER;
const KICK: TrackId = TrackId(1);
const COMP: ProcessorId = ProcessorId(1);
const EQ: ProcessorId = ProcessorId(2);

fn insert(track: TrackId, at: usize, id: ProcessorId, plugin: BuiltinId) -> Command {
    PluginCommand::Insert {
        track,
        slot: PluginSlot::Fx(at),
        id,
        plugin: PluginRef::Builtin(plugin),
    }
    .into()
}

fn add(id: TrackId, name: &str) -> Command {
    TrackCommand::Add {
        id,
        kind: TrackKind::Audio,
        name: name.into(),
    }
    .into()
}

/// A lane on a knob of the EQ on the master.
fn lane(id: u64, target: AutomationTarget) -> Command {
    let scale = target.needs_scale().then(|| Scale::new(0.0, 1.0));
    AutomationCommand::AddLane {
        track: MASTER,
        lane: LaneId(id),
        target,
        default: 0.0,
        scale,
    }
    .into()
}

fn knob(processor: ProcessorId) -> AutomationTarget {
    AutomationTarget::PluginParam {
        processor,
        param: 1,
    }
}

/// A kick, and on the master a compressor that listens to it and an EQ with a
/// lane on a knob.
fn song() -> History {
    let mut h = History::new(Document::default());
    for cmd in [
        add(KICK, "kick"),
        insert(MASTER, 0, COMP, BuiltinId::Compressor),
        insert(MASTER, 1, EQ, BuiltinId::Eq),
        PluginCommand::SetSidechain {
            track: MASTER,
            slot: PluginSlot::Fx(0),
            source: KICK,
        }
        .into(),
        lane(9, knob(EQ)),
    ] {
        done(&h.edit(cmd));
    }
    h
}

fn done(events: &[Event]) {
    assert!(!events.is_empty());
    assert!(!events.iter().any(Event::is_rejection), "{events:?}");
}

fn refused(doc: &Document, cmd: impl Into<Command>) {
    let (mut after, cmd) = (doc.clone(), cmd.into());
    let events = after.apply(cmd.clone());
    assert!(
        matches!(events.as_slice(), [Event::Rejected { .. }]),
        "{cmd:?} was let through: {events:?}"
    );
    assert_eq!(&after, doc, "{cmd:?} changed something and was refused");
}

fn order(doc: &Document) -> Vec<ProcessorId> {
    doc.master.strip.fx.iter().map(|p| p.id).collect()
}

#[test]
fn a_new_project_has_nothing_on_its_master() {
    let doc = Document::default();
    assert!(doc.master.strip.fx.is_empty());
    assert!(doc.master.strip.lanes.is_empty());
}

#[test]
fn the_master_is_found_by_its_id_and_is_not_one_of_the_tracks() {
    let h = song();
    let doc = h.document();
    assert_eq!(doc.tracks.len(), 1);
    assert_eq!(doc.track(MASTER).unwrap().name, "Master");
    assert_eq!(doc.strips().count(), 2);
    assert_eq!(doc.strips().last().unwrap().id, MASTER, "after the tracks");
    assert_eq!(
        doc.processor(EQ).unwrap().id,
        EQ,
        "its plugins are found too"
    );
}

#[test]
fn its_chain_is_edited_and_undone_like_any_other() {
    let mut h = song();
    let whole = h.document().clone();
    done(&h.edit(PluginCommand::MoveFx {
        track: MASTER,
        from: 1,
        to: 0,
    }));
    assert_eq!(order(h.document()), [EQ, COMP]);
    done(&h.edit(PluginCommand::Remove {
        track: MASTER,
        slot: PluginSlot::Fx(0),
    }));
    assert_eq!(order(h.document()), [COMP]);
    assert!(
        h.document().master.strip.lanes.is_empty(),
        "a lane goes with the plugin it moved"
    );
    // The events of an undo are what everything else follows it by.
    let mut follower = h.document().clone();
    for _ in 0..2 {
        for event in h.undo() {
            follower.fold(&event);
        }
    }
    assert_eq!(h.document(), &whole);
    assert_eq!(follower, whole);
}

#[test]
fn a_track_that_goes_is_not_listened_to_from_the_master_any_more() {
    let mut h = song();
    let mut follower = h.document().clone();
    for event in h.edit(TrackCommand::Remove { id: KICK }) {
        follower.fold(&event);
    }
    assert_eq!(h.document().processor(COMP).unwrap().sidechain, None);
    assert_eq!(&follower, h.document());
}

#[test]
fn a_recording_a_plugin_on_the_master_plays_is_kept_and_packed_like_a_tracks() {
    let mut h = song();
    done(&h.edit(PluginCommand::SetPatch {
        track: MASTER,
        slot: PluginSlot::Fx(1),
        patch: Patch {
            sounds: vec![AudioSource::Take(31)],
            ..Patch::default()
        },
    }));
    assert_eq!(h.referenced_takes(), [31]);
    done(&h.edit(PluginCommand::Remove {
        track: MASTER,
        slot: PluginSlot::Fx(1),
    }));
    assert_eq!(h.referenced_takes(), [31], "an undo could bring it back");
}

#[test]
fn what_is_only_for_tracks_is_refused_of_the_master() {
    let h = song();
    let doc = h.document();
    refused(doc, add(MASTER, "another"));
    refused(doc, TrackCommand::Remove { id: MASTER });
    refused(doc, TrackCommand::Reorder { id: MASTER, to: 0 });
    refused(
        doc,
        TrackCommand::Rename {
            id: MASTER,
            name: "x".into(),
        },
    );
    refused(
        doc,
        TrackCommand::SetSolo {
            id: MASTER,
            solo: true,
        },
    );
    refused(
        doc,
        TrackCommand::SetArm {
            id: MASTER,
            arm: true,
        },
    );
    refused(
        doc,
        TrackCommand::AssignVca {
            id: KICK,
            vca: MASTER,
        },
    );
    refused(
        doc,
        RoutingCommand::SetRoute {
            id: KICK,
            route: Route::Track(MASTER),
        },
    );
    refused(
        doc,
        RoutingCommand::AddSend {
            id: KICK,
            dest: MASTER,
            level_db: 0.0,
            pre: false,
        },
    );
    refused(
        doc,
        ClipCommand::AddMidi {
            track: MASTER,
            clip: ClipId(70),
            start: MusicalTime::ZERO,
            len: MusicalTime::BEAT,
        },
    );
    refused(
        doc,
        PluginCommand::Insert {
            track: MASTER,
            slot: PluginSlot::Instrument,
            id: ProcessorId(70),
            plugin: PluginRef::Builtin(BuiltinId::PolySynth),
        },
    );
    refused(doc, lane(71, AutomationTarget::PitchBend));
    refused(doc, lane(71, AutomationTarget::SendLevel { dest: KICK }));
    // Nothing would read it: the mix is as wide as it is.
    refused(doc, lane(71, AutomationTarget::TrackWidth));
    // It hears the tracks; nothing in them can hear it.
    let mut with = doc.clone();
    done(&with.apply(insert(KICK, 0, ProcessorId(72), BuiltinId::Gate)));
    refused(
        &with,
        PluginCommand::SetSidechain {
            track: KICK,
            slot: PluginSlot::Fx(0),
            source: MASTER,
        },
    );
    // A whole track cannot come in under its name, nor pointing at it.
    let put = |track: Track| TrackCommand::Insert {
        track: Box::new(track),
        index: 0,
    };
    refused(doc, put(Track::new(MASTER, TrackKind::Bus, "x".into())));
    let mut keyed = Track::new(TrackId(8), TrackKind::Bus, "x".into());
    keyed.vca = Some(MASTER);
    refused(doc, put(keyed));
}

#[test]
fn its_effects_and_its_own_controls_can_be_automated_and_learnt() {
    let h = song();
    let mut doc = h.document().clone();
    let effects = [
        AutomationTarget::PluginBypass { processor: COMP },
        knob(COMP),
    ];
    for (k, target) in effects.into_iter().enumerate() {
        done(&doc.apply(lane(80 + k as u64, target)));
    }
    let own = [
        AutomationTarget::TrackGain,
        AutomationTarget::TrackPan,
        AutomationTarget::TrackMute,
        AutomationTarget::TrackShelf { shelf: applause_model::track::Shelf::High },
    ];
    for (k, target) in effects.into_iter().chain(own).enumerate() {
        if k >= effects.len() {
            done(&doc.apply(lane(90 + k as u64, target)));
        }
        done(&doc.apply(LearnCommand::SetCcBinding {
            cc: 20 + k as u8,
            track: MASTER,
            target,
            min: 0.0,
            max: 1.0,
        }));
    }
    // One fader, whichever verb moves it.
    done(&doc.apply(TrackCommand::SetGain {
        id: MASTER,
        db: -4.0,
    }));
    assert_eq!(doc.master.strip.gain_db, -4.0);
    done(&doc.apply(RoutingCommand::SetMasterGain { db: -5.0 }));
    assert_eq!(doc.track(MASTER).unwrap().gain_db, -5.0);
}

#[test]
fn a_saved_master_comes_back_whole() {
    let h = song();
    let json = to_json(h.document());
    let (back, _) = read_json(&json).unwrap();
    assert_eq!(&back, h.document());
    assert_eq!(to_json(&back), json);
}

#[test]
fn a_project_with_nothing_on_its_master_is_written_as_it_always_was() {
    // Written by the build before the master had slots, and frozen: see
    // `fixtures/1.0/README.md` for why such a file is never made again.
    let old = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/2.0/before-master-inserts.json");
    let old = std::fs::read_to_string(old).unwrap();
    let (doc, _) = read_json(&old).unwrap();
    assert_eq!(doc.master.strip.gain_db, -1.5);
    assert!(doc.master.strip.fx.is_empty());
    assert_eq!(to_json(&doc), old);
}

#[test]
fn nobody_is_ever_given_the_masters_id() {
    let mut ids = IdAlloc::new();
    let h = song();
    ids.observe(h.document());
    assert_eq!(ids.track(), TrackId(2), "it is not counted on from");
    assert_eq!(ids.processor(), ProcessorId(3), "its plugins are");
    assert_eq!(ids.lane(), LaneId(10), "and its lanes");

    // A number somebody wrote in by hand, just short of it.
    let mut odd = Document::default();
    done(&odd.apply(add(TrackId(u64::MAX - 1), "odd")));
    let mut ids = IdAlloc::new();
    ids.observe(&odd);
    assert_eq!(ids.track(), TrackId(1));
}

#[test]
fn a_file_with_a_track_in_the_masters_place_is_refused() {
    let mut doc = Document::default();
    done(&doc.apply(add(TrackId(77), "in the way")));
    let json = to_json(&doc).replace("\"id\": 77", &format!("\"id\": {}", u64::MAX));
    let why = read_json(&json).unwrap_err().to_string();
    assert!(why.contains("master"), "{why}");
}
