//! **A live automation pass, end to end through a real session.**
//!
//! `pass.rs` proves the state machine in isolation: when a take begins, when it
//! ends, what it thins down to. None of that is worth anything if the take then
//! fails to reach the document, or reaches it as six undo entries, or leaves
//! the lane suppressed forever because an `end_write` went missing.
//!
//! So this drives the whole path the way a frontend does — arm a lane, roll the
//! transport, apply the same `SetGain` commands a dragged fader emits, tick
//! once a frame — and then asks the document what happened.

use applause_edit_shared as _;

use applause_edit::action::Outcome;
use applause_edit::Driver;
use applause_model::automation::{AutoMode, AutomationCommand, AutomationTarget};
use applause_model::ids::{LaneId, TrackId};
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::transport::TransientCommand;
use applause_session::{Config, Session};
use applause_time::{MusicalTime, PPQN};

/// A session with one track, a gain lane on it, and the transport at bar 1.
fn armed(mode: AutoMode) -> (Session, Driver, TrackId, LaneId) {
    let mut session = Session::new(Config::default());
    let track = session.ids().track();
    let lane = session.ids().lane();
    session.edit(TrackCommand::Add {
        id: track,
        kind: TrackKind::Audio,
        name: "gtr".into(),
    });
    session.edit(TrackCommand::SetGain {
        id: track,
        db: -12.0,
    });
    session.edit(AutomationCommand::AddLane {
        track,
        lane,
        target: AutomationTarget::TrackGain,
        default: -12.0,
        scale: None,
    });
    session.edit(AutomationCommand::SetLaneMode { track, lane, mode });
    (session, Driver::new(), track, lane)
}

/// One frame: put the playhead where the transport would have carried it, tick
/// the recorder, then apply whatever the surfaces said.
fn frame(session: &mut Session, driver: &mut Driver, at: MusicalTime, db: Option<f32>) {
    session.transport(TransientCommand::Locate { at });
    driver.pass_tick(session);
    if let Some(db) = db {
        let track = session.document().tracks[0].id;
        driver.apply(
            session,
            Outcome::command(TrackCommand::SetGain { id: track, db }),
        );
    }
}

fn beat(n: i64) -> MusicalTime {
    MusicalTime(n * PPQN)
}

/// The curve the lane ended up with, as `(tick, value)` in track time.
fn curve(session: &Session, track: TrackId, lane: LaneId) -> Vec<(i64, f64)> {
    session
        .document()
        .track(track)
        .into_iter()
        .flat_map(|t| t.lanes.iter().filter(|l| l.id == lane))
        .flat_map(|l| l.curve.points().iter().map(|p| (p.at.0, p.value)))
        .collect()
}

#[test]
fn a_fader_moved_while_a_latched_lane_rolls_is_written_onto_the_lane() {
    let (mut session, mut driver, track, lane) = armed(AutoMode::Latch);
    assert!(
        session.document().tracks[0].lanes[0].curve.points().is_empty(),
        "nothing recorded yet"
    );
    let rest = session.document().tracks[0].gain_db as f64;
    session.transport(TransientCommand::Play);

    // Eight beats of fader, one command a frame — exactly what `Mixer::drag`
    // emits, and exactly what a palette prompt would emit too.
    for i in 0..8 {
        frame(&mut session, &mut driver, beat(i), Some(-12.0 + i as f32));
    }
    // Stop. The take ends here, and this is the tick that writes it.
    session.transport(TransientCommand::Stop);
    driver.pass_tick(&mut session);

    let all = curve(&session, track, lane);
    let points: Vec<(i64, f64)> = all
        .iter()
        .copied()
        .filter(|p| p.0 >= beat(1).0 && p.0 <= beat(7).0)
        .collect();
    assert!(points.len() >= 2, "the pass left {all:?}");
    assert_eq!(
        points.first().unwrap().0,
        beat(1).0,
        "the take starts where the first value landed"
    );
    assert!(
        points.windows(2).all(|w| w[0].1 < w[1].1),
        "the recorded curve does not rise the way the fader did: {points:?}"
    );
    // The lane had nothing on it, so either side of the take it reads where
    // the fader was before a hand was put on it — not where the hand left it.
    let lane = &session.document().tracks[0].lanes[0];
    assert_eq!(lane.value_at(beat(0)), Some(rest));
    assert_eq!(lane.value_at(beat(30)), Some(rest));
}

/// A fader let go of in Touch comes back to what the lane held over a moment,
/// rather than jumping there.
#[test]
fn a_fader_let_go_of_in_touch_glides_back() {
    let (mut session, mut driver, track, lane) = armed(AutoMode::Touch);
    for (at, value) in [(beat(0), -20.0), (beat(40), -20.0)] {
        session.edit(AutomationCommand::SetPoint {
            track,
            lane,
            at,
            value,
            interp: applause_model::curve::Interp::Linear,
            tension: 0.0,
        });
    }
    session.transport(TransientCommand::Play);
    // Held up at −6 for four frames, a sixteenth apart, then let go.
    let step = |i: i64| MusicalTime(beat(4).0 + i * PPQN / 4);
    for i in 0..4 {
        frame(&mut session, &mut driver, step(i), Some(-6.0));
    }
    // The first frame with no move behind it is still the hand's; the next is
    // the release.
    frame(&mut session, &mut driver, step(4), None);
    frame(&mut session, &mut driver, step(5), None);
    assert!(!driver.pass.is_recording(track, lane), "let go, so it ended");

    let l = &session.document().tracks[0].lanes[0];
    let read = |at: MusicalTime| l.value_at(at).unwrap();
    let last = step(4);
    assert_eq!(read(last), -6.0, "where the hand left it");
    // 300 ms at 120 to the minute is six tenths of a beat.
    let glide = PPQN * 6 / 10;
    let half = read(MusicalTime(last.0 + glide / 2));
    assert!((half - -13.0).abs() < 0.2, "half way back, half way down: {half}");
    assert_eq!(read(MusicalTime(last.0 + glide + 2)), -20.0, "and then home");
    assert_eq!(read(beat(2)), -20.0, "and before the ride nothing moved");
}

/// A mute pressed with its lane armed is written as steps, and a press in
/// Touch stays down until the transport stops: there is no holding a switch.
#[test]
fn a_mute_pressed_while_its_lane_is_armed_is_written_as_steps() {
    let (mut session, mut driver, track, _) = armed(AutoMode::Touch);
    let lane = session.ids().lane();
    session.edit(AutomationCommand::AddLane {
        track,
        lane,
        target: AutomationTarget::TrackMute,
        default: 0.0,
        scale: None,
    });
    session.edit(AutomationCommand::SetLaneMode {
        track,
        lane,
        mode: AutoMode::Touch,
    });
    session.transport(TransientCommand::Play);
    let press = |session: &mut Session, driver: &mut Driver, at: MusicalTime, mute: Option<bool>| {
        session.transport(TransientCommand::Locate { at });
        if let Some(mute) = mute {
            let cmd = TrackCommand::SetMute { id: track, mute };
            driver.apply(session, Outcome::command(cmd));
        }
        driver.pass_tick(session);
    };
    press(&mut session, &mut driver, beat(1), None);
    press(&mut session, &mut driver, beat(2), Some(true));
    press(&mut session, &mut driver, beat(3), None);
    press(&mut session, &mut driver, beat(4), None);
    press(&mut session, &mut driver, beat(5), Some(false));
    press(&mut session, &mut driver, beat(6), None);
    session.transport(TransientCommand::Stop);
    driver.pass_tick(&mut session);

    let l = session.document().tracks[0].lane(lane).unwrap();
    let read = |at: MusicalTime| l.value_at(at).unwrap();
    assert_eq!(read(beat(1)), 0.0, "not yet");
    assert_eq!(read(beat(2)), 1.0, "muted from the press");
    assert_eq!(read(MusicalTime(beat(5).0 - 1)), 1.0, "right up to the next");
    assert_eq!(read(beat(5)), 0.0);
    assert!(l
        .curve
        .points()
        .iter()
        .filter(|p| p.at >= beat(2) && p.at <= beat(6))
        .all(|p| p.interp == applause_model::curve::Interp::Hold));
}

#[test]
fn a_whole_pass_is_one_undo_entry_and_undoing_it_leaves_the_lane_empty() {
    // Sixty samples a second is one thing the user did: the frame loop must
    // not turn one pass into many commands.
    let (mut session, mut driver, track, lane) = armed(AutoMode::Latch);
    session.transport(TransientCommand::Play);
    let before = session.history().depth().0;

    for i in 0..6 {
        frame(&mut session, &mut driver, beat(i), Some(-12.0 + i as f32));
    }
    session.transport(TransientCommand::Stop);
    driver.pass_tick(&mut session);

    // Six fader frames: one entry for the drag (the first `apply` opened it and
    // — in a real frontend — the rest amend it), and one for the pass. Here
    // each `apply` is its own gesture, so what is asserted is the *pass*: it
    // added exactly one.
    let after = session.history().depth().0;
    assert_eq!(after, before + 7, "six fader gestures and one pass");
    assert!(!curve(&session, track, lane).is_empty());

    session.undo();
    assert!(
        curve(&session, track, lane).is_empty(),
        "one undo did not take the whole take back off the lane"
    );
}

#[test]
fn the_lane_stops_being_driven_while_it_is_written_and_starts_again_after() {
    // While a pass runs the lane must not also be playing back, or the fader
    // fights the curve it is recording. `Session::begin_write` is how that is
    // said; this is the test that exactly one `end_write` follows it.
    let (mut session, mut driver, _, lane) = armed(AutoMode::Latch);
    session.transport(TransientCommand::Play);
    assert_eq!(
        driver.pass.writing(),
        Vec::<LaneId>::new(),
        "nothing is being written yet"
    );

    for i in 0..4 {
        frame(&mut session, &mut driver, beat(i), Some(-6.0));
    }
    assert_eq!(
        driver.pass.writing(),
        vec![lane],
        "the lane is being written"
    );
    // Asserted on the **session**, not only on the recorder: a `begin_write`
    // that never went out is a lane that plays back while it records, and a
    // missing `end_write` is a lane that never plays back again. Neither is
    // visible in the recorder's own state.
    assert!(session.is_writing(lane), "the session was never told");

    session.transport(TransientCommand::Stop);
    driver.pass_tick(&mut session);
    assert!(
        driver.pass.writing().is_empty(),
        "the recorder still thinks it is writing"
    );
    assert!(
        !session.is_writing(lane),
        "the lane never went back under the program"
    );
    assert!(session.republish().is_ok());
}

#[test]
fn a_write_lane_records_from_the_downbeat_without_being_touched_at_all() {
    // The difference between Write and Latch, at the level a user sees it: the
    // part of the take before your hand arrived is still overwritten.
    let (mut session, mut driver, track, lane) = armed(AutoMode::Write);
    session.transport(TransientCommand::Play);

    for i in 0..3 {
        frame(&mut session, &mut driver, beat(i), None); // hands off
    }
    for i in 3..6 {
        frame(&mut session, &mut driver, beat(i), Some(0.0));
    }
    session.transport(TransientCommand::Stop);
    driver.pass_tick(&mut session);

    let points = curve(&session, track, lane);
    assert_eq!(
        points.first().unwrap().0,
        0,
        "a Write take begins at the downbeat"
    );
    assert_eq!(
        points.first().unwrap().1,
        -12.0,
        "holding what the fader rested at"
    );
    let l = &session.document().tracks[0].lanes[0];
    assert_eq!(
        l.value_at(beat(5)),
        Some(0.0),
        "and ending where the hand left it"
    );
    // The take wrote its own span and nothing else: past it the lane comes
    // back, over a moment, to what it read before.
    assert_eq!(l.value_at(beat(7)), Some(-12.0));
    let half = l.value_at(MusicalTime(beat(5).0 + PPQN * 3 / 10)).unwrap();
    assert!((half - -6.0).abs() < 0.1, "half way back: {half}");
}

#[test]
fn a_lane_in_read_records_nothing_however_much_the_fader_moves() {
    let (mut session, mut driver, track, lane) = armed(AutoMode::Read);
    session.transport(TransientCommand::Play);
    for i in 0..8 {
        frame(&mut session, &mut driver, beat(i), Some(-12.0 + i as f32));
    }
    session.transport(TransientCommand::Stop);
    driver.pass_tick(&mut session);

    assert!(
        curve(&session, track, lane).is_empty(),
        "Read is the mode that plays back"
    );
    assert_eq!(
        session.document().tracks[0].gain_db,
        -5.0,
        "the fader still moved, though"
    );
}

#[test]
fn a_pass_that_writes_over_existing_automation_replaces_only_its_own_span() {
    // `WritePass` does the surgery; what this checks is that the frontend hands
    // it a span that means what it says. A take from bar 3 to bar 5 must not
    // disturb a curve drawn at bar 9.
    let (mut session, mut driver, track, lane) = armed(AutoMode::Latch);
    for (at, value) in [(beat(18), -3.0), (beat(20), -9.0)] {
        session.edit(AutomationCommand::SetPoint {
            track,
            lane,
            at,
            value,
            interp: applause_model::curve::Interp::Linear,
            tension: 0.0,
        });
    }
    let far = curve(&session, track, lane);
    assert!(
        !far.is_empty(),
        "the fixture needs something to leave alone"
    );

    session.transport(TransientCommand::Play);
    for i in 0..6 {
        frame(&mut session, &mut driver, beat(i), Some(-12.0 + i as f32));
    }
    session.transport(TransientCommand::Stop);
    driver.pass_tick(&mut session);

    let after = curve(&session, track, lane);
    for point in &far {
        assert!(
            after.contains(point),
            "the pass disturbed a point at {:?}",
            point.0
        );
    }
    assert!(
        after.len() > far.len(),
        "and it did write something of its own"
    );
}

/// The lane of [`armed`] with a ride on it: −12 dB at the start, −6 at beat 4.
fn ridden(mode: AutoMode) -> (Session, Driver, TrackId, LaneId) {
    let (mut session, driver, track, lane) = armed(mode);
    for (at, value) in [(beat(0), -12.0), (beat(4), -6.0)] {
        session.edit(AutomationCommand::SetPoint {
            track,
            lane,
            at,
            value,
            interp: applause_model::curve::Interp::Linear,
            tension: 0.0,
        });
    }
    (session, driver, track, lane)
}

#[test]
fn a_fader_moved_while_its_lane_plays_it_trims_the_ride_as_one_undo_step() {
    // The lane is what is heard, so a fader that only changed the track's own
    // gain would be a control that does nothing. It moves the ride instead:
    // the whole of it, by as far as the fader went.
    let (mut session, mut driver, track, lane) = ridden(AutoMode::Read);
    session.transport(TransientCommand::Locate { at: beat(2) });
    let depth = session.history().depth().0;
    // The fader shows what the lane reads there, −9, and is dragged up to −7:
    // the first frame its own step of undo, the rest continuing it.
    let fader = |db: f32| Outcome::command(TrackCommand::SetGain { id: track, db });
    driver.apply(&mut session, fader(-8.5));
    driver.amend(&mut session, fader(-8.0));
    let done = driver.amend(&mut session, fader(-7.0));
    assert_eq!(
        curve(&session, track, lane),
        vec![(0, -10.0), (beat(4).0, -4.0)],
        "two decibels up, the shape kept"
    );
    assert_eq!(session.document().tracks[0].gain_db, -12.0, "the fader's own rest is not what moved");
    assert_eq!(session.history().depth().0, depth + 1, "the drag is one step of undo");
    assert!(done.status.is_some_and(|s| s.contains("ride")), "and it says what it did");
    session.undo();
    assert_eq!(curve(&session, track, lane), vec![(0, -12.0), (beat(4).0, -6.0)]);

    // Bypassed, the lane hands the fader back, and the fader is the fader.
    session.edit(AutomationCommand::SetLaneBypass {
        track,
        lane,
        bypass: true,
    });
    driver.apply(&mut session, fader(-3.0));
    assert_eq!(session.document().tracks[0].gain_db, -3.0);
    assert_eq!(curve(&session, track, lane), vec![(0, -12.0), (beat(4).0, -6.0)]);
}

#[test]
fn a_fader_moved_while_an_armed_lane_rolls_is_a_pass_and_not_a_trim() {
    let (mut session, mut driver, track, lane) = ridden(AutoMode::Touch);
    session.transport(TransientCommand::Play);
    for i in 0..3 {
        frame(&mut session, &mut driver, beat(i), Some(-20.0));
    }
    assert!(driver.pass.is_recording(track, lane), "a pass is being written");
    session.transport(TransientCommand::Stop);
    driver.pass_tick(&mut session);
    let c = curve(&session, track, lane);
    assert!(
        c.iter().any(|p| p.1 == -20.0),
        "the hand's own value is on the lane: {c:?}"
    );
    // Stopped, the same lane is trimmed by the same fader.
    session.transport(TransientCommand::Locate { at: beat(8) });
    let before = curve(&session, track, lane);
    driver.apply(
        &mut session,
        Outcome::command(TrackCommand::SetGain { id: track, db: -5.0 }),
    );
    let after = curve(&session, track, lane);
    assert_eq!(after.len(), before.len());
    assert!(
        before.iter().zip(&after).all(|(a, b)| (b.1 - a.1 - 1.0).abs() < 1e-9),
        "every point a decibel up, from −6 where it was held: {before:?} → {after:?}"
    );
}

#[test]
fn a_clip_moved_takes_its_automation_with_it_when_the_project_says_so() {
    use applause_model::clip::ClipCommand;
    use applause_model::prefs::PrefsCommand;
    let mut session = Session::new(Config::default());
    let (track, lane, clip) = (session.ids().track(), session.ids().lane(), session.ids().clip());
    session.edit(TrackCommand::Add {
        id: track,
        kind: TrackKind::Midi,
        name: "keys".into(),
    });
    session.edit(AutomationCommand::AddLane {
        track,
        lane,
        target: AutomationTarget::TrackGain,
        default: -12.0,
        scale: None,
    });
    session.edit(ClipCommand::AddMidi {
        track,
        clip,
        start: beat(4),
        len: beat(4),
    });
    let mut driver = Driver::new();
    for (at, value) in [(beat(0), -12.0), (beat(4), -12.0), (beat(6), 0.0), (beat(8), -12.0)] {
        session.edit(AutomationCommand::SetPoint {
            track,
            lane,
            at,
            value,
            interp: applause_model::curve::Interp::Linear,
            tension: 0.0,
        });
    }
    let read = |s: &Session, at: MusicalTime| s.document().tracks[0].lanes[0].curve.value_at(at);
    let to = |start: MusicalTime| Outcome::command(ClipCommand::Move { track, clip, start });

    // As a project opens: the lane is the track's, and stays.
    driver.apply(&mut session, to(beat(12)));
    assert_eq!((read(&session, beat(6)), read(&session, beat(14))), (0.0, -12.0));
    session.undo();

    session.prefer(PrefsCommand::SetLanesFollow { on: true });
    let depth = session.history().depth().0;
    driver.apply(&mut session, to(beat(12)));
    assert_eq!((read(&session, beat(6)), read(&session, beat(14))), (-12.0, 0.0));
    assert_eq!(session.history().depth().0, depth + 1, "the clip and its automation are one step");
    session.undo();
    assert_eq!((read(&session, beat(6)), read(&session, beat(14))), (0.0, -12.0));
    assert_eq!(session.document().tracks[0].clips[0].start, beat(4));

    // A left side dragged moves the start and not what is in the clip.
    let before = curve(&session, track, lane);
    driver.apply(
        &mut session,
        Outcome::commands(vec![
            ClipCommand::Move { track, clip, start: beat(5) }.into(),
            ClipCommand::Resize { track, clip, len: beat(3) }.into(),
        ]),
    );
    assert_eq!(curve(&session, track, lane), before);
}

#[test]
fn the_value_at_the_playhead_is_written_over_the_loop_as_one_step() {
    use applause_model::transport::TransportCommand;
    let mut session = Session::new(Config::default());
    let mut driver = Driver::new();
    let track = TrackId(1);
    session.edit(TrackCommand::Add {
        id: track,
        kind: TrackKind::Audio,
        name: "Vox".into(),
    });
    let lane = LaneId(2);
    session.edit(AutomationCommand::AddLane {
        track,
        lane,
        target: AutomationTarget::TrackGain,
        default: 0.0,
        scale: None,
    });
    for (beat, value) in [(0, -12.0), (16, 0.0)] {
        session.edit(AutomationCommand::SetPoint {
            track,
            lane,
            at: MusicalTime::BEAT * beat,
            value,
            interp: applause_model::curve::Interp::Linear,
            tension: 0.0,
        });
    }
    session.edit(TransportCommand::SetLoop {
        start: MusicalTime::BEAT * 8,
        end: MusicalTime::BEAT * 12,
    });
    driver.edit.selection.select_track(track);
    // Parked at beat 4, where the ride reads −9.
    session.transport(TransientCommand::Locate { at: MusicalTime::BEAT * 4 });
    let before = session.history().depth().0;
    let done = driver.run(&mut session, "automation.write-current", None).unwrap();
    assert!(done.unavailable.is_empty(), "{:?}", done.status);
    assert_eq!(session.history().depth().0, before + 1, "one undo step");
    let read = |s: &Session, beat: i64| {
        let l = &s.document().track(track).unwrap().lanes[0];
        l.curve.value_at(MusicalTime::BEAT * beat)
    };
    assert!((read(&session, 8) - -9.0).abs() < 1e-9);
    assert!((read(&session, 10) - -9.0).abs() < 1e-9);
    assert!((read(&session, 12) - -9.0).abs() < 1e-9);
    // Outside the loop and its ramps the ride is as it was.
    assert!((read(&session, 4) - -9.0).abs() < 1e-9);
    assert!((read(&session, 2) - -10.5).abs() < 1e-9);
    assert!((read(&session, 14) - -1.5).abs() < 1e-9);
}

#[test]
fn a_clip_copied_or_sent_to_another_track_takes_its_automation_when_the_project_says_so() {
    use applause_edit::ops::clips;
    use applause_model::clip::ClipCommand;
    use applause_model::prefs::PrefsCommand;
    let mut session = Session::new(Config::default());
    let (keys, pad) = (session.ids().track(), session.ids().track());
    let (lane, clip) = (session.ids().lane(), session.ids().clip());
    for (id, name) in [(keys, "keys"), (pad, "pad")] {
        session.edit(TrackCommand::Add {
            id,
            kind: TrackKind::Midi,
            name: name.into(),
        });
    }
    session.edit(AutomationCommand::AddLane {
        track: keys,
        lane,
        target: AutomationTarget::TrackGain,
        default: -12.0,
        scale: None,
    });
    session.edit(ClipCommand::AddMidi {
        track: keys,
        clip,
        start: beat(4),
        len: beat(4),
    });
    for (at, value) in [(beat(0), -12.0), (beat(4), -12.0), (beat(6), 0.0), (beat(8), -12.0)] {
        session.edit(AutomationCommand::SetPoint {
            track: keys,
            lane,
            at,
            value,
            interp: applause_model::curve::Interp::Linear,
            tension: 0.0,
        });
    }
    let mut driver = Driver::new();
    driver.edit.selection.select_clip(keys, clip);
    let read = |s: &Session, track: usize, at: MusicalTime| {
        s.document().tracks[track].lanes.first().map(|l| l.curve.value_at(at))
    };

    // Off, a duplicate is a clip and nothing else.
    driver.run(&mut session, "edit.duplicate", None).unwrap();
    assert_eq!(read(&session, 0, beat(10)), Some(-12.0));
    session.undo();

    session.prefer(PrefsCommand::SetLanesFollow { on: true });
    driver.edit.selection.select_clip(keys, clip);
    let depth = session.history().depth().0;
    driver.run(&mut session, "edit.duplicate", None).unwrap();
    assert_eq!(session.document().tracks[0].clips.len(), 2);
    assert_eq!(read(&session, 0, beat(10)), Some(0.0), "the copy has the ride");
    assert_eq!(read(&session, 0, beat(6)), Some(0.0), "and the original keeps it");
    assert_eq!(session.history().depth().0, depth + 1, "one step");
    session.undo();
    assert_eq!(read(&session, 0, beat(10)), Some(-12.0));

    // Sent to the other track: the ride goes with it, onto a volume lane
    // made there, and is gone from where it was.
    driver.edit.selection.select_clip(keys, clip);
    let sel = clips::of(session.document(), &driver.edit.selection);
    let mut ids = session.ids().clone();
    let (cmds, _) = clips::move_across(session.document(), &sel, beat(4), 1, &mut ids).unwrap();
    *session.ids() = ids;
    let depth = session.history().depth().0;
    driver.apply(&mut session, Outcome::commands(cmds));
    assert_eq!(session.history().depth().0, depth + 1);
    assert!(session.document().tracks[0].clips.is_empty());
    assert_eq!(read(&session, 0, beat(6)), Some(-12.0), "lifted from where it was");
    assert_eq!(read(&session, 1, beat(10)), Some(0.0), "and put down on the other track");
    session.undo();
    assert_eq!(read(&session, 0, beat(6)), Some(0.0));
    assert!(session.document().tracks[1].lanes.is_empty(), "undo takes the new lane away too");
}

#[test]
fn an_audio_clip_moved_takes_its_automation_with_it_too() {
    use applause_model::clip::{AudioSource, ClipCommand};
    use applause_model::prefs::PrefsCommand;
    let mut session = Session::new(Config::default());
    let (track, lane, clip) = (session.ids().track(), session.ids().lane(), session.ids().clip());
    session.edit(TrackCommand::Add { id: track, kind: TrackKind::Audio, name: "gtr".into() });
    session.edit(AutomationCommand::AddLane {
        track,
        lane,
        target: AutomationTarget::TrackGain,
        default: -12.0,
        scale: None,
    });
    session.edit(ClipCommand::AddAudio {
        track,
        clip,
        source: AudioSource::Take(1),
        start: beat(4),
        len: beat(4),
        offset_samples: 0,
    });
    for (at, value) in [(beat(0), -12.0), (beat(4), -12.0), (beat(6), 0.0), (beat(8), -12.0)] {
        session.edit(AutomationCommand::SetPoint {
            track,
            lane,
            at,
            value,
            interp: applause_model::curve::Interp::Linear,
            tension: 0.0,
        });
    }
    session.prefer(PrefsCommand::SetLanesFollow { on: true });
    let mut driver = Driver::new();
    let to = Outcome::command(ClipCommand::Move { track, clip, start: beat(12) });
    driver.apply(&mut session, to);
    let read = |at| session.document().tracks[0].lanes[0].curve.value_at(at);
    assert_eq!((read(beat(6)), read(beat(14))), (-12.0, 0.0));
}
