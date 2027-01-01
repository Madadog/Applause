//! **What the project's LFOs and macros do to what is heard.**
//!
//! The source is a steady 1.0, so the level of the left channel is the gain there.

use applause_session_shared as _;

use std::sync::Arc;

use applause_engine::{value_at, Source};
use applause_model::automation::{AutomationCommand, AutomationTarget};
use applause_model::clip::{AudioSource, ClipCommand};
use applause_model::curve::Interp;
use applause_model::ids::{ClipId, LaneId, MoverId, TrackId};
use applause_model::movers::{Lfo, LfoShape, MoverCommand, MoverKind, Turn};
use applause_model::routing::{PanLaw, RoutingCommand};
use applause_model::tempo::TempoCommand;
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::Document;
use applause_session::moved::Moving;
use applause_session::{compile, Compile, Config, Resources, Session};
use applause_time::MusicalTime;

const B: MusicalTime = MusicalTime::BEAT;
const TRACK: TrackId = TrackId(1);
const LANE: LaneId = LaneId(5);
const MACRO: MoverId = MoverId(50);
const LFO: MoverId = MoverId(51);
const RATE: u32 = 48_000;
/// Frames in a beat at 120.
const BEAT: usize = 24_000;

struct Nothing;

impl Resources for Nothing {
    fn source(&self, _: &AudioSource) -> Option<Arc<Source>> {
        None
    }
}

fn add(s: &mut Session, id: MoverId, kind: MoverKind, value: f64) {
    s.edit(MoverCommand::Add { id, name: "m".into(), kind, value });
}

fn lane(s: &mut Session, track: TrackId, lane: LaneId, target: AutomationTarget) {
    s.edit(AutomationCommand::AddLane { track, lane, target, default: 0.0, scale: None });
}

fn moved(s: &mut Session, track: TrackId, lane: LaneId, by: MoverId, depth: f64) {
    s.edit(AutomationCommand::SetMove { track, lane, by, depth: Some(depth) });
}

/// A track of a steady 1.0 at unity, with a lane on its fader that has nothing on it.
fn song() -> Session {
    let mut s = Session::new(Config { sample_rate: RATE as f32, ..Config::default() });
    s.adopt_take(7, vec![vec![1.0; BEAT * 8]]);
    s.edit(TempoCommand::Set { bpm: 120.0 });
    s.edit(RoutingCommand::SetPanLaw { law: PanLaw::ZeroDb });
    s.edit(TrackCommand::Add { id: TRACK, kind: TrackKind::Audio, name: "dc".into() });
    s.edit(ClipCommand::AddAudio {
        track: TRACK,
        clip: ClipId(2),
        source: AudioSource::Take(7),
        start: MusicalTime::ZERO,
        len: B * 8,
        offset_samples: 0,
    });
    lane(&mut s, TRACK, LANE, AutomationTarget::TrackGain);
    s
}

fn levels(s: &mut Session, at: &[f64]) -> Vec<f32> {
    let (l, _) = s.bounce(MusicalTime::ZERO, B * 8);
    at.iter().map(|beat| (l[(beat * BEAT as f64) as usize] * 100.0).round() / 100.0).collect()
}

#[test]
fn a_square_lfo_gates_a_track_and_its_amount_is_how_far() {
    let mut s = song();
    assert_eq!(levels(&mut s, &[0.5, 1.5]), [1.0, 1.0], "a lane with nothing on it does nothing");
    let lfo = Lfo { shape: LfoShape::Square, turn: Turn::Beats(B * 2), ..Lfo::default() };
    add(&mut s, LFO, MoverKind::Lfo(lfo), 1.0);
    moved(&mut s, TRACK, LANE, LFO, 1.0);
    // Up a beat, where the fader is at its top, and off for a beat.
    assert_eq!(levels(&mut s, &[0.5, 1.5, 2.5, 3.5]), [2.0, 0.0, 2.0, 0.0]);
    s.edit(MoverCommand::SetValue { id: LFO, value: 0.0 });
    assert_eq!(levels(&mut s, &[0.5, 1.5]), [1.0, 1.0]);
    s.undo();

    // A hand on the fader moves what it swings about.
    moved(&mut s, TRACK, LANE, LFO, 0.3);
    let none = s.document().track(TRACK).unwrap().gain_db;
    s.edit(TrackCommand::SetGain { id: TRACK, db: none - 30.0 });
    let quiet = levels(&mut s, &[0.5, 1.5]);
    assert!(quiet[0] > 0.1 && quiet[0] < 1.0 && quiet[1] == 0.0, "{quiet:?}");

    s.edit(AutomationCommand::SetLaneBypass { track: TRACK, lane: LANE, bypass: true });
    assert_eq!(levels(&mut s, &[0.5, 1.5]), [0.03, 0.03]);
}

#[test]
fn a_macro_turns_several_and_goes_by_its_own_lane() {
    let mut s = song();
    add(&mut s, MACRO, MoverKind::Macro, 0.0);
    moved(&mut s, TRACK, LANE, MACRO, -1.0);
    lane(&mut s, TRACK, LaneId(6), AutomationTarget::TrackPan);
    moved(&mut s, TRACK, LaneId(6), MACRO, 0.5);
    assert_eq!(levels(&mut s, &[0.5]), [1.0]);
    s.edit(MoverCommand::SetValue { id: MACRO, value: 1.0 });
    assert_eq!(levels(&mut s, &[0.5]), [0.0]);

    // From nothing to all of it over four beats.
    let target = AutomationTarget::Mover { mover: MACRO };
    lane(&mut s, TrackId::MASTER, LaneId(7), target);
    for (beat, value) in [(0, 0.0), (4, 1.0)] {
        let (track, lane, at) = (TrackId::MASTER, LaneId(7), B * beat);
        let interp = Interp::Linear;
        s.edit(AutomationCommand::SetPoint { track, lane, at, value, interp, tension: 0.0 });
    }
    let fades = levels(&mut s, &[0.0, 1.0, 2.0, 5.0]);
    assert!(fades.windows(2).all(|w| w[1] < w[0]) && fades[0] == 1.0 && fades[3] == 0.0, "{fades:?}");
}

/// What the program plays is what the moves say, through a change of tempo, a curve
/// on the lane and one LFO that is how much there is of another.
#[test]
fn the_corners_follow_what_they_are_drawn_from() {
    for shape in LfoShape::ALL {
        for turn in [Turn::Beats(B * 3 / 2), Turn::Hz(3.7)] {
            let mut s = song();
            s.edit(TempoCommand::SetSegment { at: B * 4, bpm: 87.0 });
            for (beat, value, interp) in [(1, 0.0, Interp::Smooth), (3, -20.0, Interp::Hold), (5, -6.0, Interp::Linear)] {
                let (track, lane, at) = (TRACK, LANE, B * beat);
                s.edit(AutomationCommand::SetPoint { track, lane, at, value, interp, tension: 0.3 });
            }
            add(&mut s, LFO, MoverKind::Lfo(Lfo { shape, turn, phase: 0.3, one_way: false }), 0.5);
            add(&mut s, MACRO, MoverKind::Lfo(Lfo::default()), 1.0);
            moved(&mut s, TRACK, LANE, LFO, 0.4);
            lane(&mut s, TrackId::MASTER, LaneId(7), AutomationTarget::Mover { mover: LFO });
            moved(&mut s, TrackId::MASTER, LaneId(7), MACRO, 0.5);
            let doc: &Document = s.document();
            let program = compile(doc, &Compile::new(RATE, 1, &Nothing)).unwrap();
            let node = program.nodes().iter().find(|n| !n.automation.is_empty()).unwrap();
            let points = &node.automation[0].points;
            let (strip, moving) = (doc.track(TRACK).unwrap(), Moving::of(doc));
            let lane = &strip.lanes[0];
            let mut off = Vec::new();
            for k in 0..4000i64 {
                let at = MusicalTime(k * 97);
                let want = lane.travel(moving.value(strip, lane, at));
                let got = lane.travel(value_at(points, doc.tempo.ticks_to_samples(at, RATE)).unwrap());
                off.push((want - got).abs());
            }
            let wrong = off.iter().filter(|d| **d > 0.012).count();
            let most = off.iter().copied().fold(0.0, f64::max);
            println!("{shape:?} {turn:?}: {} corners, {most:.4} off at most, {wrong} beyond", points.len());
            // At a jump the line is a tick long.
            assert!(wrong <= 4, "{shape:?} {turn:?}: {wrong} of 4000, {most}");
        }
    }
}

/// Printed, for an eye on it: `cargo test --release ... -- --nocapture --ignored`.
#[test]
#[ignore]
fn what_drawing_one_costs() {
    for hz in [1.0, 20.0] {
        let mut s = song();
        let lfo = Lfo { turn: Turn::Hz(hz), ..Lfo::default() };
        add(&mut s, LFO, MoverKind::Lfo(lfo), 0.5);
        moved(&mut s, TRACK, LANE, LFO, 0.4);
        let t = std::time::Instant::now();
        compile(s.document(), &Compile::new(RATE, 1, &Nothing)).unwrap();
        println!("{hz} Hz: {:?}", t.elapsed());
    }
}
