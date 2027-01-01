//! **The master channel, picked**: the verbs about a chain and its lanes work
//! on it as on a track, and the ones about tracks do not see it.

use applause_edit_shared as _;

use applause_edit::action::{Outcome, Value};
use applause_edit::learn::Arm;
use applause_edit::ops::plugins::{carry, Dest};
use applause_edit::{Driver, Focus};
use applause_model::automation::{AutoMode, AutomationCommand, AutomationTarget, Scale};
use applause_model::clip::ClipCommand;
use applause_model::curve::Interp;
use applause_model::ids::{ClipId, LaneId, ProcessorId, TrackId};
use applause_model::learn::LearnCommand;
use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
use applause_model::routing::RoutingCommand;
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::transport::TransientCommand;
use applause_session::{Config, RawMidi, Session};
use applause_time::MusicalTime;

const MASTER: TrackId = TrackId::MASTER;
const KICK: TrackId = TrackId(1);
const BEAT: MusicalTime = MusicalTime::BEAT;
/// The gain on the master, and its knob in decibels.
const GAIN: ProcessorId = ProcessorId(50);

/// A track with a clip and a compressor, a gain on the master, and the master
/// picked after the clip was.
fn rig() -> (Driver, Session) {
    let mut s = Session::new(Config::default());
    s.edit(TrackCommand::Add {
        id: KICK,
        kind: TrackKind::Midi,
        name: "kick".into(),
    });
    s.edit(ClipCommand::AddMidi {
        track: KICK,
        clip: ClipId(9),
        start: MusicalTime::ZERO,
        len: BEAT * 4,
    });
    for (track, id, plugin) in [
        (KICK, ProcessorId(40), BuiltinId::Compressor),
        (MASTER, GAIN, BuiltinId::Gain),
    ] {
        s.edit(PluginCommand::Insert {
            track,
            slot: PluginSlot::Fx(0),
            id,
            plugin: PluginRef::Builtin(plugin),
        });
    }
    let doc = s.document().clone();
    s.ids().observe(&doc);
    let mut d = Driver::new();
    d.edit.selection.select_clip(KICK, ClipId(9));
    d.edit.selection.select_track(MASTER);
    d.edit.focus = Focus::Mixer;
    (d, s)
}

fn run(d: &mut Driver, s: &mut Session, id: &str, value: &str) -> Vec<String> {
    let done = d.run(s, id, Some(Value::Text(value.into())));
    let done = done.unwrap_or_else(|| panic!("no such verb as {id}"));
    let why = done.rejected();
    assert!(why.is_empty(), "{id}: {why:?}");
    done.status.into_iter().collect()
}

fn chain(s: &Session, track: TrackId) -> Vec<ProcessorId> {
    s.document()
        .track(track)
        .unwrap()
        .fx
        .iter()
        .map(|p| p.id)
        .collect()
}

#[test]
fn the_verbs_of_a_chain_work_on_it() {
    let (mut d, mut s) = rig();
    let on = |s: &Session| s.document().master.strip.fx.clone();
    run(&mut d, &mut s, "plugin.duplicate", "fx 1");
    assert_eq!(on(&s).len(), 2);
    assert_eq!(on(&s)[0].id, GAIN);
    run(&mut d, &mut s, "plugin.toggle-bypass", "fx 2");
    assert!(on(&s)[1].bypass && !on(&s)[0].bypass);
    run(
        &mut d,
        &mut s,
        "plugin.set-sidechain-selected",
        "fx 1, kick",
    );
    assert_eq!(on(&s)[0].sidechain, Some(KICK));
    run(&mut d, &mut s, "plugin.clear-sidechain-selected", "fx 1");
    assert_eq!(on(&s)[0].sidechain, None);
    run(&mut d, &mut s, "plugin.remove", "fx 1");
    assert_eq!(on(&s).len(), 1);
    assert_ne!(on(&s)[0].id, GAIN, "the copy is another plugin");
    assert_eq!(chain(&s, KICK), [ProcessorId(40)], "the track's is alone");
    s.undo();
    assert_eq!(on(&s).len(), 2);
}

/// The one thing picking it must never do is make a key do something to the
/// tracks, or to what was picked before.
#[test]
fn to_the_verbs_of_a_track_there_is_none_picked() {
    let (mut d, mut s) = rig();
    assert_eq!(d.edit.selection.strip(), Some(MASTER));
    assert_eq!(d.edit.selection.track(), None);
    assert!(d.edit.selection.tracks().is_empty());
    let before = s.document().clone();
    let every = d.registry.all().iter().map(|a| a.id);
    let on_a_track = |id: &&str| id.starts_with("track.") && id.ends_with("-selected");
    let mut verbs: Vec<&str> = every.filter(on_a_track).collect();
    assert!(verbs.len() > 15, "{verbs:?}");
    verbs.extend(["track.set-route", "edit.cut", "edit.copy"]);
    for id in verbs {
        d.run(&mut s, id, Some(Value::Text("1".into()))).unwrap();
        assert_eq!(s.document(), &before, "{id} did something");
    }
    assert!(
        matches!(d.edit.clipboard, applause_edit::Clipboard::Empty),
        "the clip picked before it was not what was meant"
    );
}

#[test]
fn it_is_picked_by_itself() {
    let (mut d, _) = rig();
    let sel = &mut d.edit.selection;
    assert!(sel.has_strip(MASTER) && !sel.has_strip(KICK));
    sel.add_track(KICK);
    assert!(sel.has_strip(KICK) && !sel.has_strip(MASTER));
    sel.toggle_track(MASTER);
    assert_eq!(sel.strip(), Some(MASTER));
    assert!(sel.tracks().is_empty());
    sel.toggle_track(MASTER);
    assert_eq!(sel.strip(), None);
    sel.select_track(MASTER);
    sel.select_clip(KICK, ClipId(9));
    assert_eq!(sel.strip(), Some(KICK));
    sel.select_track(MASTER);
    sel.clear();
    assert!(sel.is_empty());
}

fn lane(s: &mut Session, id: u64, target: AutomationTarget) {
    let done = s.edit(AutomationCommand::AddLane {
        track: MASTER,
        lane: LaneId(id),
        target,
        default: 0.0,
        scale: target.needs_scale().then(|| Scale::new(-60.0, 24.0)),
    });
    assert!(!done[0].is_rejection(), "{done:?}");
}

fn point(s: &mut Session, lane: u64, at: MusicalTime, value: f64) {
    s.edit(AutomationCommand::SetPoint {
        track: MASTER,
        lane: LaneId(lane),
        at,
        value,
        interp: Interp::Linear,
        tension: 0.0,
    });
}

const KNOB: AutomationTarget = AutomationTarget::PluginParam {
    processor: GAIN,
    param: 0,
};

/// Dragged onto a track, a plugin takes its lanes along; and back again.
#[test]
fn an_effect_carried_to_a_track_and_back_takes_its_automation() {
    let (_, mut s) = rig();
    lane(&mut s, 60, KNOB);
    point(&mut s, 60, BEAT, -12.0);
    lane(
        &mut s,
        61,
        AutomationTarget::PluginBypass { processor: GAIN },
    );
    s.edit(LearnCommand::SetCcBinding {
        cc: 5,
        track: MASTER,
        target: KNOB,
        min: 0.0,
        max: 1.0,
    });
    let before = s.document().clone();
    let mut ids = s.ids().clone();
    let slot = PluginSlot::Fx(0);
    let go = |s: &Session, ids: &mut _, from, to| {
        carry(s.document(), ids, from, slot, to, Dest::Before(0), false).unwrap()
    };
    let cmds = go(&s, &mut ids, MASTER, KICK);
    assert!(!s.edit_all(cmds).iter().any(|e| e.is_rejection()));
    assert_eq!(chain(&s, KICK), [GAIN, ProcessorId(40)]);
    assert!(chain(&s, MASTER).is_empty());
    assert_eq!(s.document().track(KICK).unwrap().lanes.len(), 2);
    assert_eq!(s.document().cc_bindings[0].track, KICK);
    let cmds = go(&s, &mut ids, KICK, MASTER);
    assert!(!s.edit_all(cmds).iter().any(|e| e.is_rejection()));
    assert_eq!(s.document(), &before);

    // A synth has nowhere to go there.
    s.edit(PluginCommand::Insert {
        track: KICK,
        slot: PluginSlot::Instrument,
        id: ProcessorId(41),
        plugin: PluginRef::Builtin(BuiltinId::PolySynth),
    });
    let why = carry(
        s.document(),
        &mut ids,
        KICK,
        PluginSlot::Instrument,
        MASTER,
        Dest::Instrument,
        false,
    );
    assert_eq!(why.unwrap_err(), "Master cannot hold an instrument");
}

#[test]
fn its_lanes_are_picked_worked_on_and_moved_with_the_song() {
    let (mut d, mut s) = rig();
    lane(&mut s, 60, KNOB);
    point(&mut s, 60, BEAT * 4, -12.0);
    point(&mut s, 60, BEAT * 8, -6.0);
    d.edit.selection.select_point(LaneId(60), BEAT * 4);
    d.run(
        &mut s,
        "automation.set-point-value",
        Some(Value::Number(-20.0)),
    );
    let values = |s: &Session| -> Vec<(i64, f64)> {
        let points = s.document().master.strip.lanes[0].curve.points();
        points.iter().map(|p| (p.at.0 / BEAT.0, p.value)).collect()
    };
    assert_eq!(values(&s), [(4, -20.0), (8, -6.0)]);
    assert_eq!(d.edit.selection.point_count(), 1, "and it stays picked");
    // A bar put in at the front goes under everything there is.
    d.run(&mut s, "edit.insert-bars", Some(Value::Number(1.0)));
    assert_eq!(values(&s), [(8, -20.0), (12, -6.0)]);
    d.run(&mut s, "automation.toggle-bypass", None);
    assert!(s.document().master.strip.lanes[0].bypass);
    d.run(&mut s, "automation.clear-track", None);
    assert!(s.document().master.strip.lanes.is_empty());
}

/// A knob turned while its lane records is recorded, on the master as anywhere.
#[test]
fn a_knob_on_it_records_onto_its_lane() {
    let (mut d, mut s) = rig();
    lane(&mut s, 60, KNOB);
    s.edit(AutomationCommand::SetLaneMode {
        track: MASTER,
        lane: LaneId(60),
        mode: AutoMode::Latch,
    });
    s.transport(TransientCommand::Play);
    for beat in 0..6 {
        s.transport(TransientCommand::Locate { at: BEAT * beat });
        d.pass_tick(&mut s);
        let turned = PluginCommand::SetParam {
            track: MASTER,
            slot: PluginSlot::Fx(0),
            param: 0,
            value: -(beat * beat) as f64,
        };
        d.apply(&mut s, Outcome::command(turned));
    }
    s.transport(TransientCommand::Stop);
    d.pass_tick(&mut s);
    let points = s.document().master.strip.lanes[0].curve.points();
    assert!(points.len() > 2, "{points:?}");
}

/// A knob on the desk in front of somebody can be taught the master's fader.
#[test]
fn a_controller_can_be_taught_its_fader_and_its_knobs() {
    let (mut d, mut s) = rig();
    let turn = |d: &mut Driver, s: &mut Session, cc, value| {
        s.write_midi(RawMidi {
            frame: 0,
            data: [0xB0, cc, value],
            len: 3,
        });
        let (mut l, mut r) = ([0.0; 256], [0.0; 256]);
        s.render(&mut l, &mut r);
        d.cc_tick(s)
    };
    d.learn.armed = Some(Arm::on(MASTER, AutomationTarget::TrackGain));
    let said = turn(&mut d, &mut s, 7, 64).status.unwrap();
    assert_eq!(said, "CC 7 now moves Master gain");
    turn(&mut d, &mut s, 7, 0);
    assert!(s.document().master.strip.gain_db < -50.0);
    d.learn.armed = Some(Arm {
        track: MASTER,
        target: KNOB,
        min: -24.0,
        max: 24.0,
    });
    turn(&mut d, &mut s, 8, 64);
    turn(&mut d, &mut s, 8, 127);
    assert_eq!(s.document().master.strip.fx[0].params, [(0, 24.0)]);
}

/// What the master's fader reads at a beat.
fn gain_at(s: &Session, beat: i64) -> f64 {
    let strip = &s.document().master.strip;
    strip.reads(AutomationTarget::TrackGain, BEAT * beat).unwrap().0
}

/// The end of the song fades out, from what the fader was at, and stays out.
#[test]
fn the_song_fades_out_and_in() {
    let (mut d, mut s) = rig();
    s.edit(RoutingCommand::SetMasterGain { db: -2.0 });
    let depth = s.history().depth().0;
    let number = |d: &mut Driver, s: &mut Session, id: &str, bars: f64| {
        let done = d.run(s, id, Some(Value::Number(bars))).unwrap();
        assert!(done.rejected().is_empty(), "{:?}", done.rejected());
    };
    number(&mut d, &mut s, "master.fade-out", 0.5);
    assert_eq!(s.history().depth().0, depth + 1, "one step to undo");
    assert_eq!(gain_at(&s, 2), -2.0);
    assert_eq!(gain_at(&s, 3), -11.0);
    assert_eq!(gain_at(&s, 4), -100.0);
    assert_eq!(gain_at(&s, 40), -100.0, "what rings on is not let back in");
    // Again, over more: it begins from the level before the first.
    number(&mut d, &mut s, "master.fade-out", 1.0);
    assert_eq!((gain_at(&s, 0), gain_at(&s, 2)), (-2.0, -11.0));
    s.undo();
    number(&mut d, &mut s, "master.fade-in", 0.25);
    assert_eq!((gain_at(&s, 0), gain_at(&s, 1)), (-100.0, -2.0));
    assert_eq!((gain_at(&s, 2), gain_at(&s, 4)), (-2.0, -100.0), "and the end still fades");
    assert_eq!(s.document().master.strip.lanes.len(), 1);
}

/// The fader dragged while its lane has it moves the ride, whichever of the two
/// words for it is used.
#[test]
fn the_masters_fader_moves_its_ride() {
    let (mut d, mut s) = rig();
    run(&mut d, &mut s, "automation.add-lane", "gain");
    let lane = s.document().master.strip.lanes[0].id;
    s.edit(AutomationCommand::SetPoint {
        track: MASTER,
        lane,
        at: BEAT,
        value: -6.0,
        interp: Interp::Linear,
        tension: 0.0,
    });
    d.run(&mut s, "master.set-gain", Some(Value::Number(-9.0)));
    assert_eq!(gain_at(&s, 1), -9.0);
}
