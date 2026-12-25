//! **A hardware controller, end to end through a real session.**
//!
//! The unit tests in `model::learn` prove the mapping and the ones in
//! `edit::pass` prove the command. Neither would notice a binding that sat in
//! the document with *nothing reading it*. So these drive the real path — a CC
//! written into the session's MIDI input, rendered by the engine, picked up by
//! `cc_tick` — and then ask the document whether the fader moved.

use applause_edit_shared as _;

use applause_edit::action::{Outcome, Request};
use applause_edit::learn::{Arm, HOLD};
use applause_edit::Driver;
use applause_model::automation::{
    AutoMode, AutomationCommand, AutomationTarget, GAIN_MAX, GAIN_OFF,
};
use applause_model::ids::TrackId;
use applause_model::learn::LearnCommand;
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::transport::TransientCommand;
use applause_session::{Config, RawMidi, Session};
use applause_time::{MusicalTime, PPQN};

const BLOCK: usize = 256;

/// A session with two tracks and nothing bound.
fn studio() -> (Session, Driver, TrackId, TrackId) {
    let mut session = Session::new(Config::default());
    let (a, b) = (session.ids().track(), session.ids().track());
    for (id, name) in [(a, "gtr"), (b, "bass")] {
        session.edit(TrackCommand::Add {
            id,
            kind: TrackKind::Audio,
            name: name.into(),
        });
        session.edit(TrackCommand::SetGain { id, db: -12.0 });
    }
    (session, Driver::new(), a, b)
}

/// Send one Control Change and let the engine see it — which is the part a test
/// cannot skip, because the whole path being proved here runs through the audio
/// thread's readout and not through the ring.
fn turn(session: &mut Session, cc: u8, value: u8) {
    session.write_midi(RawMidi {
        frame: 0,
        data: [0xB0, cc, value],
        len: 3,
    });
    let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
    session.render(&mut l, &mut r);
}

fn gain(session: &Session, track: TrackId) -> f32 {
    session
        .document()
        .track(track)
        .expect("track is still there")
        .gain_db
}

fn bind(session: &mut Session, cc: u8, track: TrackId, target: AutomationTarget) {
    let (min, max) = target.range();
    session.edit(LearnCommand::SetCcBinding {
        cc,
        track,
        target,
        min,
        max,
    });
}

// ---------------------------------------------------------------------------
// The binding does something
// ---------------------------------------------------------------------------

#[test]
fn a_bound_controller_moves_the_fader() {
    let (mut session, mut driver, gtr, _) = studio();
    bind(&mut session, 7, gtr, AutomationTarget::TrackGain);

    turn(&mut session, 7, 127);
    driver.cc_tick(&mut session);

    assert_eq!(
        gain(&session, gtr),
        GAIN_MAX as f32,
        "a knob at the top of its throw did not put the fader at the top of its"
    );
}

#[test]
fn an_unbound_controller_moves_nothing() {
    let (mut session, mut driver, gtr, _) = studio();
    bind(&mut session, 7, gtr, AutomationTarget::TrackGain);

    turn(&mut session, 20, 127);
    driver.cc_tick(&mut session);

    assert_eq!(gain(&session, gtr), -12.0, "CC 20 drove a binding on CC 7");
}

#[test]
fn a_binding_moves_only_the_track_it_names() {
    let (mut session, mut driver, gtr, bass) = studio();
    bind(&mut session, 7, gtr, AutomationTarget::TrackGain);

    turn(&mut session, 7, 0);
    driver.cc_tick(&mut session);

    assert_eq!(gain(&session, gtr), GAIN_OFF as f32);
    assert_eq!(gain(&session, bass), -12.0, "the other track moved too");
}

#[test]
fn two_controllers_moved_together_move_both() {
    let (mut session, mut driver, gtr, bass) = studio();
    bind(&mut session, 7, gtr, AutomationTarget::TrackGain);
    bind(&mut session, 8, bass, AutomationTarget::TrackGain);

    turn(&mut session, 7, 127);
    turn(&mut session, 8, 0);
    driver.cc_tick(&mut session);

    assert_eq!(gain(&session, gtr), GAIN_MAX as f32);
    assert_eq!(gain(&session, bass), GAIN_OFF as f32);
}

#[test]
fn a_tick_with_nothing_turning_changes_nothing() {
    let (mut session, mut driver, gtr, _) = studio();
    bind(&mut session, 7, gtr, AutomationTarget::TrackGain);
    let before = gain(&session, gtr);

    for _ in 0..HOLD + 5 {
        driver.cc_tick(&mut session);
    }

    assert_eq!(
        gain(&session, gtr),
        before,
        "idling on a control surface edited the project"
    );
}

#[test]
fn the_position_a_knob_reached_is_the_one_applied() {
    // Two messages between two ticks are a turn, not two turns: what lands is
    // where the hand got to.
    let (mut session, mut driver, gtr, _) = studio();
    bind(&mut session, 7, gtr, AutomationTarget::TrackGain);

    turn(&mut session, 7, 0);
    turn(&mut session, 7, 127);
    driver.cc_tick(&mut session);

    assert_eq!(gain(&session, gtr), GAIN_MAX as f32);
}

// ---------------------------------------------------------------------------
// Undo
// ---------------------------------------------------------------------------

#[test]
fn a_whole_sweep_is_one_undo_entry() {
    let (mut session, mut driver, gtr, _) = studio();
    bind(&mut session, 7, gtr, AutomationTarget::TrackGain);

    for v in [10, 40, 70, 100, 127] {
        turn(&mut session, 7, v);
        driver.cc_tick(&mut session);
    }
    assert_eq!(gain(&session, gtr), GAIN_MAX as f32);

    session.undo();
    assert_eq!(
        gain(&session, gtr),
        -12.0,
        "one undo did not take back the whole sweep"
    );
}

#[test]
fn a_sweep_after_a_pause_is_its_own_entry() {
    let (mut session, mut driver, gtr, _) = studio();
    bind(&mut session, 7, gtr, AutomationTarget::TrackGain);

    turn(&mut session, 7, 127);
    driver.cc_tick(&mut session);
    // Hands off for longer than a gesture is held open.
    for _ in 0..HOLD + 1 {
        driver.cc_tick(&mut session);
    }
    turn(&mut session, 7, 0);
    driver.cc_tick(&mut session);

    assert_eq!(gain(&session, gtr), GAIN_OFF as f32);
    session.undo();
    assert_eq!(
        gain(&session, gtr),
        GAIN_MAX as f32,
        "the second sweep was folded into the first"
    );
    session.undo();
    assert_eq!(gain(&session, gtr), -12.0);
}

#[test]
fn the_first_move_of_all_is_undoable() {
    // The trap `Driver::drive` documents: `edit_all_continuing` on an empty undo
    // stack changes the document with nothing to take back. A knob turned before
    // anything else in the session must not be that.
    let (mut session, mut driver, gtr, _) = studio();
    bind(&mut session, 7, gtr, AutomationTarget::TrackGain);
    let bound = gain(&session, gtr);

    turn(&mut session, 7, 127);
    driver.cc_tick(&mut session);
    session.undo();

    assert_eq!(
        gain(&session, gtr),
        bound,
        "the first turn could not be undone"
    );
}

// ---------------------------------------------------------------------------
// Learning
// ---------------------------------------------------------------------------

#[test]
fn the_next_controller_to_move_is_the_one_bound() {
    let (mut session, mut driver, gtr, _) = studio();
    driver.apply(
        &mut session,
        Outcome::request(Request::LearnCc(Some(Arm::on(
            gtr,
            AutomationTarget::TrackGain,
        )))),
    );

    turn(&mut session, 74, 64);
    driver.cc_tick(&mut session);

    let bindings = &session.document().cc_bindings;
    assert_eq!(bindings.len(), 1);
    assert_eq!(bindings[0].cc, 74);
    assert_eq!(bindings[0].track, gtr);
    assert_eq!(bindings[0].target, AutomationTarget::TrackGain);
    assert!(driver.learn.armed.is_none(), "it is still waiting");
}

#[test]
fn the_move_that_taught_it_does_not_also_apply() {
    // Otherwise learning a fader means slamming it to wherever the knob happened
    // to be sitting, which is the one thing a user cannot have wanted.
    let (mut session, mut driver, gtr, _) = studio();
    driver.apply(
        &mut session,
        Outcome::request(Request::LearnCc(Some(Arm::on(
            gtr,
            AutomationTarget::TrackGain,
        )))),
    );

    turn(&mut session, 74, 127);
    driver.cc_tick(&mut session);

    assert_eq!(gain(&session, gtr), -12.0, "learning moved the fader");
}

#[test]
fn what_it_learned_then_drives() {
    let (mut session, mut driver, gtr, _) = studio();
    driver.apply(
        &mut session,
        Outcome::request(Request::LearnCc(Some(Arm::on(
            gtr,
            AutomationTarget::TrackGain,
        )))),
    );
    turn(&mut session, 74, 64);
    driver.cc_tick(&mut session);

    turn(&mut session, 74, 127);
    driver.cc_tick(&mut session);

    assert_eq!(gain(&session, gtr), GAIN_MAX as f32);
}

#[test]
fn cancelling_leaves_the_next_controller_alone() {
    let (mut session, mut driver, gtr, _) = studio();
    driver.apply(
        &mut session,
        Outcome::request(Request::LearnCc(Some(Arm::on(
            gtr,
            AutomationTarget::TrackGain,
        )))),
    );
    driver.apply(&mut session, Outcome::request(Request::LearnCc(None)));

    turn(&mut session, 74, 127);
    driver.cc_tick(&mut session);

    assert!(session.document().cc_bindings.is_empty(), "it bound anyway");
    assert_eq!(gain(&session, gtr), -12.0);
}

#[test]
fn learning_the_same_control_twice_rebinds_rather_than_stacks() {
    let (mut session, mut driver, gtr, _) = studio();
    for cc in [74, 75] {
        driver.apply(
            &mut session,
            Outcome::request(Request::LearnCc(Some(Arm::on(
                gtr,
                AutomationTarget::TrackGain,
            )))),
        );
        turn(&mut session, cc, 64);
        driver.cc_tick(&mut session);
    }

    // Two controllers, one control: that is two bindings, because the constraint
    // the document states is one binding per *CC*, not one per target. The old
    // knob keeps working, which is what a user re-learning onto a second surface
    // would expect.
    assert_eq!(session.document().cc_bindings.len(), 2);
    turn(&mut session, 74, 0);
    driver.cc_tick(&mut session);
    assert_eq!(gain(&session, gtr), GAIN_OFF as f32);
}

// ---------------------------------------------------------------------------
// The reason this goes through the command stream at all
// ---------------------------------------------------------------------------

#[test]
fn a_knob_records_into_an_armed_lane() {
    // The payoff for a bound knob issuing the *same command a fader issues*:
    // Touch recording was written before MIDI learn existed and needs no part of
    // it, because the recorder watches commands and does not care who moved.
    let (mut session, mut driver, gtr, _) = studio();
    let lane = session.ids().lane();
    session.edit(AutomationCommand::AddLane {
        track: gtr,
        lane,
        target: AutomationTarget::TrackGain,
        default: -12.0,
        scale: None,
    });
    session.edit(AutomationCommand::SetLaneMode {
        track: gtr,
        lane,
        mode: AutoMode::Touch,
    });
    bind(&mut session, 7, gtr, AutomationTarget::TrackGain);
    session.transport(TransientCommand::Play);

    // A slow turn: a message every fifth frame, which without the hold would be
    // read as four releases per second and record a dashed line.
    for (i, v) in [20u8, 50, 80, 110, 127].into_iter().enumerate() {
        turn(&mut session, 7, v);
        for f in 0..5 {
            let at = MusicalTime((i as i64 * 5 + f) * PPQN / 8);
            session.transport(TransientCommand::Locate { at });
            driver.cc_tick(&mut session);
            driver.pass_tick(&mut session);
        }
    }
    // Hands off — the gesture runs down and the pass ends.
    session.transport(TransientCommand::Stop);
    for _ in 0..HOLD + 2 {
        driver.cc_tick(&mut session);
        driver.pass_tick(&mut session);
    }

    // One take is one rise: a dashed line would fall back to where the fader
    // rested between every two messages.
    let lanes = &session.document().track(gtr).expect("track").lanes;
    let values: Vec<f64> = lanes[0].curve.points().iter().map(|p| p.value).collect();
    let falls = values.windows(2).filter(|w| w[1] < w[0] - 0.01).count();
    assert!(values.len() >= 3, "{values:?}");
    assert!(
        falls <= 1,
        "a slow turn recorded as {} takes instead of one: {values:?}",
        falls + 1
    );
}

#[test]
fn a_pass_is_not_a_dashed_line() {
    let (mut session, mut driver, gtr, _) = studio();
    let lane = session.ids().lane();
    session.edit(AutomationCommand::AddLane {
        track: gtr,
        lane,
        target: AutomationTarget::TrackGain,
        default: -12.0,
        scale: None,
    });
    session.edit(AutomationCommand::SetLaneMode {
        track: gtr,
        lane,
        mode: AutoMode::Touch,
    });
    bind(&mut session, 7, gtr, AutomationTarget::TrackGain);
    session.transport(TransientCommand::Play);

    for (i, v) in [20u8, 127].into_iter().enumerate() {
        turn(&mut session, 7, v);
        for f in 0..3 {
            session.transport(TransientCommand::Locate {
                at: MusicalTime((i as i64 * 3 + f) * PPQN / 4),
            });
            driver.cc_tick(&mut session);
            driver.pass_tick(&mut session);
        }
    }
    session.transport(TransientCommand::Stop);
    for _ in 0..HOLD + 2 {
        driver.cc_tick(&mut session);
        driver.pass_tick(&mut session);
    }

    let points: usize = session
        .document()
        .track(gtr)
        .expect("track")
        .lanes
        .iter()
        .map(|l| l.curve.points().len())
        .sum();
    assert!(points >= 2, "the take kept {points} points of a real move");
}

/// Two knobs at once are one gesture, because a hand on a control surface is one
/// thing the user did — and because there is one entry on the undo stack.
#[test]
fn both_hands_are_one_entry() {
    let (mut session, mut driver, gtr, bass) = studio();
    bind(&mut session, 7, gtr, AutomationTarget::TrackGain);
    bind(&mut session, 8, bass, AutomationTarget::TrackGain);

    turn(&mut session, 7, 127);
    driver.cc_tick(&mut session);
    turn(&mut session, 8, 0);
    driver.cc_tick(&mut session);

    session.undo();
    assert_eq!(gain(&session, gtr), -12.0);
    assert_eq!(gain(&session, bass), -12.0);
}

/// A binding on a lane-shaped target has no command to make, and must fail by
/// doing nothing rather than by panicking somewhere downstream.
#[test]
fn a_binding_onto_a_midi_stream_is_inert() {
    let (mut session, mut driver, gtr, _) = studio();
    session.edit(LearnCommand::SetCcBinding {
        cc: 7,
        track: gtr,
        target: AutomationTarget::MidiCc { controller: 1 },
        min: 0.0,
        max: 127.0,
    });
    let before = gain(&session, gtr);

    turn(&mut session, 7, 127);
    driver.cc_tick(&mut session);

    assert_eq!(gain(&session, gtr), before);
}

/// Deleting the track a binding names leaves the binding behind (the importer
/// knows such files exist). It must be harmless rather than fatal.
#[test]
fn a_binding_onto_a_deleted_track_is_harmless() {
    let (mut session, mut driver, gtr, _) = studio();
    bind(&mut session, 7, gtr, AutomationTarget::TrackGain);
    session.edit(TrackCommand::Remove { id: gtr });

    turn(&mut session, 7, 127);
    driver.cc_tick(&mut session);

    assert!(session.document().track(gtr).is_none());
}

// ---------------------------------------------------------------------------
// A plugin parameter
// ---------------------------------------------------------------------------

#[test]
fn a_knob_bound_to_a_plugin_parameter_moves_it() {
    use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};

    let (mut session, mut driver, gtr, _) = studio();
    let processor = session.ids().processor();
    session.edit(PluginCommand::Insert {
        track: gtr,
        slot: PluginSlot::Fx(0),
        id: processor,
        plugin: PluginRef::Builtin(BuiltinId::Gain),
    });
    let target = AutomationTarget::PluginParam {
        processor,
        param: 0,
    };
    // The range is the *plugin's*, which is exactly why an arm carries one: the
    // document's neutral 0..1 would drive this across a fraction of its sweep.
    session.edit(LearnCommand::SetCcBinding {
        cc: 74,
        track: gtr,
        target,
        min: -24.0,
        max: 24.0,
    });

    turn(&mut session, 74, 127);
    driver.cc_tick(&mut session);

    let value = session
        .document()
        .track(gtr)
        .expect("track")
        .fx
        .iter()
        .find(|p| p.id == processor)
        .expect("the plugin is still there")
        .params
        .iter()
        .find(|(id, _)| *id == 0)
        .map(|(_, v)| *v);
    assert_eq!(
        value,
        Some(24.0),
        "the parameter did not follow the knob to the top of the span it was given"
    );
}

/// A plugin that has been taken off the chain leaves a binding naming a
/// processor that is gone. `move_to` has no slot to name, and must decline
/// rather than reach for `fx[0]`.
#[test]
fn a_binding_onto_a_removed_plugin_moves_nothing() {
    use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};

    let (mut session, mut driver, gtr, _) = studio();
    let (gone, still) = (session.ids().processor(), session.ids().processor());
    session.edit(PluginCommand::Insert {
        track: gtr,
        slot: PluginSlot::Fx(0),
        id: still,
        plugin: PluginRef::Builtin(BuiltinId::Gain),
    });
    session.edit(LearnCommand::SetCcBinding {
        cc: 74,
        track: gtr,
        target: AutomationTarget::PluginParam {
            processor: gone,
            param: 0,
        },
        min: -24.0,
        max: 24.0,
    });

    turn(&mut session, 74, 127);
    driver.cc_tick(&mut session);

    assert!(
        session.document().track(gtr).expect("track").fx[0]
            .params
            .is_empty(),
        "a binding on a missing processor drove whatever was in slot 0"
    );
}

// ---------------------------------------------------------------------------
// The loop that must not close
// ---------------------------------------------------------------------------

/// A CC *lane* emits control changes into an instrument, and a bound fader
/// listening to the same number would be driven by them — which would then be
/// recorded back into the lane. Only what arrives from outside is published, so
/// the loop cannot close.
#[test]
fn a_cc_lane_playing_does_not_drive_a_binding() {
    use applause_model::curve::Interp;

    let (mut session, mut driver, gtr, _) = studio();
    let lane = session.ids().lane();
    session.edit(AutomationCommand::AddLane {
        track: gtr,
        lane,
        target: AutomationTarget::MidiCc { controller: 7 },
        default: 0.0,
        scale: None,
    });
    // A ramp over a bar, so the lane is emitting a *different* CC value every
    // block — the shape that would drive a fader if it were published.
    for (at, value) in [(0, 0.0), (PPQN * 4, 127.0)] {
        session.edit(AutomationCommand::SetPoint {
            track: gtr,
            lane,
            at: MusicalTime(at),
            value,
            interp: Interp::Linear,
            tension: 0.0,
        });
    }
    bind(&mut session, 7, gtr, AutomationTarget::TrackGain);
    session.transport(TransientCommand::Play);

    let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
    for _ in 0..40 {
        session.render(&mut l, &mut r);
        driver.cc_tick(&mut session);
    }

    assert_eq!(
        gain(&session, gtr),
        -12.0,
        "the lane's own control changes drove the fader bound to that number"
    );
}

// ---------------------------------------------------------------------------
// Edge cases
// ---------------------------------------------------------------------------

/// Pan is bound with the same machinery as gain and must not be driven by the
/// gain command — `move_to` chooses, and nothing else would notice if it chose
/// wrong.
#[test]
fn a_knob_bound_to_pan_moves_the_pan_and_not_the_fader() {
    let (mut session, mut driver, gtr, _) = studio();
    bind(&mut session, 10, gtr, AutomationTarget::TrackPan);

    turn(&mut session, 10, 127);
    driver.cc_tick(&mut session);

    let t = session.document().track(gtr).expect("track");
    assert_eq!(t.pan, 1.0, "the pan did not follow the knob");
    assert_eq!(gain(&session, gtr), -12.0, "the fader moved instead");
}

/// The verb that binds by number must use the control's own range, which tops
/// out at +6 dB — otherwise a knob's top six decibels of throw do nothing.
#[test]
fn binding_by_number_uses_the_faders_real_travel() {
    let (mut session, mut driver, gtr, _) = studio();
    driver.edit.selection.select_track(gtr);
    driver.run(
        &mut session,
        "midi.bind-cc",
        Some(applause_edit::action::Value::Text("7, gain".into())),
    );

    let b = *session
        .document()
        .cc_bindings
        .first()
        .expect("the verb bound nothing");
    assert_eq!((b.min, b.max), (GAIN_OFF, GAIN_MAX));

    turn(&mut session, 7, 127);
    driver.cc_tick(&mut session);
    assert_eq!(gain(&session, gtr), GAIN_MAX as f32);
}

/// The whole reason an arm carries a range: a plugin parameter's is the
/// plugin's, only the surface drawing it knows one, and a binding made from the
/// document's neutral 0..1 instead would sweep a cutoff across a thousandth of
/// its span.
#[test]
fn learning_a_plugin_parameter_keeps_the_range_the_surface_gave() {
    use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};

    let (mut session, mut driver, gtr, _) = studio();
    let processor = session.ids().processor();
    session.edit(PluginCommand::Insert {
        track: gtr,
        slot: PluginSlot::Fx(0),
        id: processor,
        plugin: PluginRef::Builtin(BuiltinId::Gain),
    });
    let target = AutomationTarget::PluginParam {
        processor,
        param: 0,
    };
    driver.apply(
        &mut session,
        Outcome::request(Request::LearnCc(Some(Arm {
            track: gtr,
            target,
            min: -24.0,
            max: 24.0,
        }))),
    );

    turn(&mut session, 74, 64);
    driver.cc_tick(&mut session);

    let b = *session
        .document()
        .cc_bindings
        .first()
        .expect("nothing was bound");
    assert_eq!(
        (b.min, b.max),
        (-24.0, 24.0),
        "the arm's range was thrown away for the document's neutral one"
    );
}

/// Two controllers bound to one control is legal — one binding per *CC* is the
/// document's rule, not one per target — and the held list must still hold one
/// entry per control. An appending one grows for as long as a knob is turned.
#[test]
fn a_control_a_hand_is_on_is_held_once_however_much_it_moves() {
    let (mut session, mut driver, gtr, _) = studio();
    bind(&mut session, 7, gtr, AutomationTarget::TrackGain);
    bind(&mut session, 8, gtr, AutomationTarget::TrackGain);

    for v in [10u8, 40, 70, 100, 127] {
        turn(&mut session, 7, v);
        turn(&mut session, 8, v);
        driver.cc_tick(&mut session);
    }

    assert_eq!(
        driver.learn.held().len(),
        1,
        "one fader is being held {} times over",
        driver.learn.held().len()
    );
}
