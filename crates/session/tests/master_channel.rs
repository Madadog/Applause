//! **The master channel's effects, heard**: that the whole mix goes through
//! them and nothing else does, and that a project with none is played as if
//! there were no such thing.

use applause_session_shared as _;

use std::sync::Arc;
use std::time::{Duration, Instant};

use applause_engine::{Config, NodeId, Program, Route, Source};
use applause_model::automation::{AutomationCommand, AutomationTarget};
use applause_model::clip::{AudioSource, ClipCommand};
use applause_model::curve::Interp;
use applause_model::ids::{ClipId, LaneId, ProcessorId, TrackId};
use applause_model::plugin::{Patch, PluginCommand, PluginRef, PluginSlot};
use applause_model::routing::{RoutingCommand, SoloMode};
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::{Command, Document, PrefsCommand, TransientCommand};
use applause_plugin::{BuiltinId, Scale};
use applause_session::{compile, Compile, Point, Printed, Resources, Session};
use applause_time::MusicalTime;

const MASTER: TrackId = TrackId::MASTER;
const BLOCK: usize = 64;
const BEAT: MusicalTime = MusicalTime::BEAT;
/// The gain on the master, and its one knob.
const GAIN: ProcessorId = ProcessorId(90);
const DB: u32 = 0;
/// Where the −3 dB pan law leaves a centred track.
const CENTRE: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// Tracks each playing a constant, so that a level is read off a sample.
fn steady(levels: &[f32]) -> Session {
    let mut s = Session::new(Config::default());
    for (id, level) in (1..).zip(levels) {
        s.adopt_take(id, vec![vec![*level; 96_000]; 2]);
        s.edit_all([
            Command::from(TrackCommand::Add {
                id: TrackId(id),
                kind: TrackKind::Audio,
                name: format!("t{id}"),
            }),
            ClipCommand::AddAudio {
                track: TrackId(id),
                clip: ClipId(100 + id),
                source: AudioSource::Take(id),
                start: MusicalTime::ZERO,
                len: BEAT * 4,
                offset_samples: 0,
            }
            .into(),
        ]);
    }
    s
}

fn insert(s: &mut Session, at: usize, id: ProcessorId, plugin: BuiltinId) {
    let events = s.edit(PluginCommand::Insert {
        track: MASTER,
        slot: PluginSlot::Fx(at),
        id,
        plugin: PluginRef::Builtin(plugin),
    });
    assert!(!events[0].is_rejection(), "{events:?}");
}

fn turn(s: &mut Session, slot: usize, param: u32, value: f64) {
    s.edit(PluginCommand::SetParam {
        track: MASTER,
        slot: PluginSlot::Fx(slot),
        param,
        value,
    });
}

/// A gain at `db` in the first slot.
fn with_gain(s: &mut Session, db: f64) {
    insert(s, 0, GAIN, BuiltinId::Gain);
    turn(s, 0, DB, db);
}

fn bypass(s: &mut Session, on: bool) {
    s.edit(PluginCommand::SetBypass {
        track: MASTER,
        slot: PluginSlot::Fx(0),
        bypass: on,
    });
}

fn listen(s: &mut Session, blocks: usize) -> Vec<f32> {
    let (mut l, mut r) = ([0.0f32; BLOCK], [0.0f32; BLOCK]);
    let mut out = Vec::with_capacity(blocks * BLOCK);
    for _ in 0..blocks {
        s.render(&mut l, &mut r);
        out.extend_from_slice(&l);
    }
    out
}

/// Where the level has settled, playing from the top.
fn level(s: &mut Session) -> f32 {
    s.transport(TransientCommand::Stop);
    s.transport(TransientCommand::Locate {
        at: MusicalTime::ZERO,
    });
    s.transport(TransientCommand::Play);
    *listen(s, 200).last().unwrap()
}

#[track_caller]
fn close(got: f32, want: f32) {
    assert!((got - want).abs() < 1e-3, "{got}, and it should be {want}");
}

#[test]
fn the_whole_mix_goes_through_it_and_a_bypass_takes_it_out() {
    let mut s = steady(&[0.4, 0.2]);
    let dry = 0.6 * CENTRE;
    close(level(&mut s), dry);
    with_gain(&mut s, -6.0206);
    close(level(&mut s), dry / 2.0);
    // What the meter says is what came out of it.
    s.master_level();
    listen(&mut s, 20);
    close(s.master_level().peak[0], dry / 2.0);
    bypass(&mut s, true);
    close(level(&mut s), dry);
    bypass(&mut s, false);
    close(level(&mut s), dry / 2.0);
    s.undo();
    s.undo();
    s.undo(); // the knob
    s.undo(); // the plugin
    assert!(s.document().master.strip.fx.is_empty());
    close(level(&mut s), dry);
}

/// With nothing on it there is nothing to go through; and to go through what
/// does nothing is to be left alone, to the last bit.
#[test]
fn a_mix_nothing_is_done_to_is_the_same_mix() {
    let mut s = steady(&[0.4, 0.2]);
    s.edit(TrackCommand::SetPan {
        id: TrackId(1),
        pan: 0.3,
    });
    let before = s.bounce(MusicalTime::ZERO, BEAT * 2);
    with_gain(&mut s, 12.0);
    bypass(&mut s, true);
    let after = s.bounce(MusicalTime::ZERO, BEAT * 2);
    assert!(before == after, "a bypassed effect changed a sample");
}

/// Its shelves need no effect on it to be heard, and come after one that is.
#[test]
fn its_shelves_are_heard_with_and_without_an_effect() {
    let shelf = |s: &mut Session, db| {
        s.edit(TrackCommand::SetShelf {
            id: TrackId::MASTER,
            shelf: applause_model::track::Shelf::Low,
            db,
        });
    };
    let mut s = steady(&[0.25]);
    let dry = level(&mut s);
    shelf(&mut s, 6.0206);
    close(level(&mut s), dry * 2.0);
    with_gain(&mut s, -6.0206);
    close(level(&mut s), dry);
    shelf(&mut s, 0.0);
    close(level(&mut s), dry / 2.0);
}

/// An insert put on while the song plays does not dip it.
#[test]
fn putting_the_first_effect_on_while_it_plays_is_not_heard_as_a_gap() {
    let mut s = steady(&[0.5]);
    let was = level(&mut s);
    insert(&mut s, 0, GAIN, BuiltinId::Gain);
    let around = listen(&mut s, 20);
    let least = around.iter().copied().fold(f32::MAX, f32::min);
    close(least, was);
}

#[test]
fn a_bounce_is_what_is_played() {
    let mut s = steady(&[0.4, 0.2]);
    insert(&mut s, 0, ProcessorId(91), BuiltinId::Saturator);
    insert(&mut s, 1, ProcessorId(92), BuiltinId::Reverb);
    let (l, _) = s.bounce(MusicalTime::ZERO, BEAT * 2);
    s.transport(TransientCommand::Locate {
        at: MusicalTime::ZERO,
    });
    s.transport(TransientCommand::Play);
    // The faders of a bounce start where they are; the live ones have to
    // arrive, so the live pass is played once before it is compared.
    listen(&mut s, 200);
    s.transport(TransientCommand::Stop);
    listen(&mut s, 1500);
    s.panic();
    s.transport(TransientCommand::Locate {
        at: MusicalTime::ZERO,
    });
    s.transport(TransientCommand::Play);
    let played = listen(&mut s, 700);
    let worst = (l.iter().zip(&played))
        .map(|(a, b)| (a - b).abs())
        .fold(0.0f32, f32::max);
    assert!(l[2_000].abs() > 0.1);
    assert!(worst < 2e-3, "{worst} apart");
}

#[test]
fn a_soloed_track_is_heard_through_it() {
    let mut s = steady(&[0.4, 0.2]);
    with_gain(&mut s, -6.0206);
    s.edit(TrackCommand::SetSolo {
        id: TrackId(2),
        solo: true,
    });
    close(level(&mut s), 0.1 * CENTRE);
    // Listening to a strip is hearing the strip, not the mix.
    s.edit(RoutingCommand::SetSoloMode {
        mode: SoloMode::Afl,
    });
    close(level(&mut s), 0.2 * CENTRE);
    s.edit(TrackCommand::SetSolo {
        id: TrackId(2),
        solo: false,
    });
    s.edit(RoutingCommand::SetMasterMute { mute: true });
    close(level(&mut s), 0.0);
}

/// The click is for whoever plays and the cut is for the room: neither is
/// something the mix is made of.
#[test]
fn the_click_and_the_monitor_are_not_in_it() {
    let click = |with: bool| {
        let mut s = Session::new(Config::default());
        if with {
            with_gain(&mut s, -60.0);
        }
        s.prefer(PrefsCommand::SetMetronome { on: true });
        s.transport(TransientCommand::Play);
        listen(&mut s, 60)
    };
    let plain = click(false);
    assert!(plain.iter().any(|s| s.abs() > 0.05));
    assert!(
        click(true) == plain,
        "the click went through the master's effects"
    );
}

#[test]
fn an_effect_on_it_can_listen_to_a_track() {
    use applause_dsp::Compressor;
    let mut s = steady(&[0.9, 0.2]);
    insert(&mut s, 0, ProcessorId(91), BuiltinId::Compressor);
    turn(&mut s, 0, Compressor::THRESHOLD, -12.0);
    turn(&mut s, 0, Compressor::RATIO, 20.0);
    // How much of the mix is left, keyed by one track and then by the other.
    let from = |s: &mut Session, source| {
        s.edit(PluginCommand::SetSidechain {
            track: MASTER,
            slot: PluginSlot::Fx(0),
            source,
        });
        level(s) / ((0.9 + 0.2) * CENTRE)
    };
    let (loud, soft) = (from(&mut s, TrackId(1)), from(&mut s, TrackId(2)));
    assert!(loud < 0.5, "held down by the loud one: {loud}");
    assert!(soft > 0.95, "and not by the soft one: {soft}");
}

#[test]
fn its_effects_follow_their_lanes() {
    let mut s = steady(&[0.5]);
    with_gain(&mut s, 0.0);
    let lane = |s: &mut Session, id, target, scale, points: [(i64, f64); 2]| {
        s.edit(AutomationCommand::AddLane {
            track: MASTER,
            lane: LaneId(id),
            target,
            default: 0.0,
            scale,
        });
        for (beat, value) in points {
            s.edit(AutomationCommand::SetPoint {
                track: MASTER,
                lane: LaneId(id),
                at: BEAT * beat,
                value,
                interp: Interp::Hold,
                tension: 0.0,
            });
        }
    };
    let knob = AutomationTarget::PluginParam {
        processor: GAIN,
        param: DB,
    };
    let scale = Scale::new(-60.0, 24.0);
    lane(&mut s, 200, knob, Some(scale), [(0, 0.0), (1, -20.0)]);
    let switch = AutomationTarget::PluginBypass { processor: GAIN };
    lane(&mut s, 201, switch, None, [(0, 0.0), (2, 1.0)]);
    let (l, _) = s.bounce(MusicalTime::ZERO, BEAT * 3);
    let at = |beat: f64| l[(beat * 24_000.0) as usize];
    close(at(0.9), 0.5 * CENTRE);
    close(at(1.9), 0.05 * CENTRE);
    close(at(2.9), 0.5 * CENTRE);
    assert_eq!(s.end(), BEAT * 4, "the clip still ends the song");
}

/// A stem is a track as it leaves for the master, as it always was: without
/// the master's fader, and so without what comes before that fader.
#[test]
fn stems_are_without_it_and_a_print_of_the_mix_is_with_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = steady(&[0.4]);
    with_gain(&mut s, -20.0);
    let paths = s.export_stems(dir.path(), MusicalTime::ZERO, BEAT).unwrap();
    assert_eq!(paths.len(), 1, "it is no track, and has no stem");
    let stem = applause_audio_file::read_channels(&paths[0]).unwrap().0;
    close(stem[0][5_000], 0.4 * CENTRE);

    s.edit_all([
        Command::from(TrackCommand::Add {
            id: TrackId(2),
            kind: TrackKind::Audio,
            name: "print".into(),
        }),
        TrackCommand::SetArm {
            id: TrackId(2),
            arm: true,
        }
        .into(),
    ]);
    s.set_track_input(TrackId(2), Some(Printed::Track(MASTER).channels()));
    assert_eq!(
        s.record_plan().printed_for(TrackId(2)),
        Some(Printed::Master)
    );
    s.transport(TransientCommand::SetRecording { recording: true });
    s.transport(TransientCommand::Play);
    listen(&mut s, 300);
    s.transport(TransientCommand::Stop);
    let give_up = Instant::now() + Duration::from_secs(3);
    while s.document().tracks[1].audio_clips.is_empty() && Instant::now() < give_up {
        listen(&mut s, 1);
        s.absorb_takes();
        std::thread::sleep(Duration::from_millis(1));
    }
    s.transport(TransientCommand::SetRecording { recording: false });
    s.edit(TrackCommand::SetMute {
        id: TrackId(1),
        mute: true,
    });
    bypass(&mut s, true);
    let (l, _) = s.bounce(MusicalTime::ZERO, BEAT / 2);
    // Played alone, a print is as loud as what it was printed from was heard.
    close(l[8_000], 0.04 * CENTRE);
}

/// What is measured before the master fader is the mix as its effects leave
/// it; what reaches them can be listened to as at any strip.
#[test]
fn it_can_be_measured_on_either_side_of_its_effects() {
    let mut s = steady(&[0.4]);
    with_gain(&mut s, -20.0);
    s.edit(RoutingCommand::SetMasterGain { db: -20.0 });
    let points = [
        Point::Arriving(MASTER),
        Point::After(MASTER, GAIN),
        Point::Master,
        Point::MasterOut,
    ];
    let heard = s.render_points(&points, MusicalTime::ZERO, BEAT);
    let mix = 0.4 * CENTRE;
    for (sampled, want) in heard.iter().zip([mix, mix / 10.0, mix / 10.0, mix / 100.0]) {
        close(sampled.l[10_000], want);
    }
}

#[test]
fn it_comes_back_from_a_file_with_everything_on_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Song.applause");
    let mut s = steady(&[0.4]);
    with_gain(&mut s, -20.0);
    // A recording only a plugin on the master plays: nothing else names it.
    s.adopt_take(7, vec![vec![0.25; 64]]);
    s.edit(PluginCommand::SetPatch {
        track: MASTER,
        slot: PluginSlot::Fx(0),
        patch: Patch {
            params: vec![(DB, -20.0)],
            sounds: vec![AudioSource::Take(7)],
            ..Patch::default()
        },
    });
    let report = s.save(&path).unwrap();
    assert!(report.is_complete(), "{:?}", report.unpackaged);

    let mut back = Session::new(Config::default());
    back.open(&path, &dir.path().join("work")).unwrap();
    let AudioSource::File(kept) = &back.document().master.strip.fx[0].sounds[0] else {
        panic!("the recording was not given a file");
    };
    assert!(applause_audio_file::read_channels(kept).is_ok());
    close(level(&mut back), 0.04 * CENTRE);
}

#[test]
fn a_plugin_on_it_that_is_not_installed_is_reported() {
    let mut s = steady(&[0.4]);
    s.edit(PluginCommand::Insert {
        track: MASTER,
        slot: PluginSlot::Fx(0),
        id: GAIN,
        plugin: PluginRef::Clap {
            bundle: "/nowhere/at-all.clap".into(),
            id: "at.all".into(),
        },
    });
    let missing = s.missing_plugins();
    assert_eq!(missing.len(), 1);
    assert_eq!(missing[0].0, GAIN);
    close(level(&mut s), 0.4 * CENTRE);
}

#[test]
fn it_is_not_something_to_freeze() {
    let mut s = steady(&[0.4]);
    with_gain(&mut s, -20.0);
    let why = s.freeze(MASTER).unwrap_err();
    assert!(why.contains("fed by other tracks"), "{why}");
}

// ---------------------------------------------------------------------------
// The graph it compiles to
// ---------------------------------------------------------------------------

/// Plugins that are late, by how much.
struct Late(Vec<(ProcessorId, u32)>);

impl Resources for Late {
    fn source(&self, _: &AudioSource) -> Option<Arc<Source>> {
        None
    }
    fn latency(&self, id: ProcessorId) -> u32 {
        let of = self.0.iter().find(|(p, _)| *p == id);
        of.map_or(0, |(_, samples)| *samples)
    }
}

fn graph(doc: &Document, late: &Late) -> Arc<Program> {
    compile(doc, &Compile::new(48_000, 1, late)).unwrap()
}

#[test]
fn it_is_in_the_graph_only_while_there_is_something_on_it() {
    let mut s = steady(&[0.4, 0.2]);
    s.edit(TrackCommand::Add {
        id: TrackId(3),
        kind: TrackKind::Bus,
        name: "bus".into(),
    });
    s.edit(RoutingCommand::SetRoute {
        id: TrackId(1),
        route: applause_model::routing::Route::Track(TrackId(3)),
    });
    let none = Late(Vec::new());
    let before = graph(s.document(), &none);
    assert_eq!(before.nodes().len(), 3);
    let routes = |p: &Program| p.nodes().iter().map(|n| n.route).collect::<Vec<_>>();
    assert_eq!(
        routes(&before),
        [Route::Node(2), Route::Master, Route::Master]
    );

    insert(&mut s, 0, GAIN, BuiltinId::Gain);
    let with = graph(s.document(), &none);
    assert_eq!(with.nodes().len(), 4);
    assert_eq!(with.nodes()[3].id, NodeId(MASTER.get()));
    assert_eq!(
        routes(&with),
        [
            Route::Node(2),
            Route::Node(3),
            Route::Node(3),
            Route::Master
        ],
        "what went to the master goes to it, and what went to a bus still does"
    );
}

#[test]
fn the_tracks_stay_together_and_the_mix_is_as_late_as_all_of_it() {
    let mut s = steady(&[0.4, 0.2]);
    let ahead = ProcessorId(80);
    s.edit(PluginCommand::Insert {
        track: TrackId(1),
        slot: PluginSlot::Fx(0),
        id: ahead,
        plugin: PluginRef::Builtin(BuiltinId::Gain),
    });
    insert(&mut s, 0, GAIN, BuiltinId::Gain);
    let late = Late(vec![(ahead, 100), (GAIN, 64)]);
    let p = graph(s.document(), &late);
    let waits: Vec<u32> = p.nodes().iter().map(|n| n.delay).collect();
    assert_eq!(
        waits,
        [0, 100, 0],
        "the prompt track waits for the late one"
    );
    assert_eq!(p.nodes()[2].arrival, 100);
    assert_eq!(p.master_arrival(), 164);
}

/// A lane on one of the master's own controls.
fn lane(s: &mut Session, id: u64, target: AutomationTarget, points: &[(i64, f64)]) {
    let lane = LaneId(id);
    let events = s.edit(AutomationCommand::AddLane {
        track: MASTER,
        lane,
        target,
        default: 0.0,
        scale: None,
    });
    assert!(!events[0].is_rejection(), "{events:?}");
    for (beats, value) in points {
        s.edit(AutomationCommand::SetPoint {
            track: MASTER,
            lane,
            at: MusicalTime(BEAT.0 * beats),
            value: *value,
            interp: Interp::Hold,
            tension: 0.0,
        });
    }
}

/// The left and the right half way through each of the first three beats.
fn beats(s: &mut Session) -> [(f32, f32); 3] {
    let wav = s.bounce(MusicalTime::ZERO, BEAT * 3);
    let beat = wav.0.len() / 3;
    [0, 1, 2].map(|b| (wav.0[b * beat + beat / 2], wav.1[b * beat + beat / 2]))
}

/// Its fader, balance and mute go by their lanes, in a bounce as live, and the
/// fader's own value waits underneath.
#[test]
fn its_own_controls_follow_their_lanes() {
    let full = 0.4 * CENTRE;
    let mut s = steady(&[0.4]);
    s.edit(RoutingCommand::SetMasterGain { db: -20.0 });
    lane(&mut s, 1, AutomationTarget::TrackGain, &[(0, 0.0), (1, -6.0206), (2, -100.0)]);
    let [a, b, c] = beats(&mut s);
    close(a.0, full);
    close(b.0, full / 2.0);
    assert!(c.0.abs() < 1e-20 && c.1.abs() < 1e-20, "the foot of the fader is off: {c:?}");
    close(level(&mut s), full);

    let mut s = steady(&[0.4]);
    lane(&mut s, 2, AutomationTarget::TrackPan, &[(0, 0.0), (1, 1.0)]);
    let [a, b, _] = beats(&mut s);
    close(a.0, full);
    assert!(b.0.abs() < 1e-4 && b.1 > full - 1e-3, "all to the right: {b:?}");

    let mut s = steady(&[0.4]);
    s.edit(RoutingCommand::SetMasterMute { mute: true });
    lane(&mut s, 3, AutomationTarget::TrackMute, &[(0, 0.0), (1, 1.0), (2, 0.0)]);
    let heard = beats(&mut s).map(|b| b.0);
    close(heard[0], full);
    close(heard[1], 0.0);
    close(heard[2], full);
    s.edit(AutomationCommand::SetLaneBypass {
        track: MASTER,
        lane: LaneId(3),
        bypass: true,
    });
    assert_eq!(beats(&mut s)[0], (0.0, 0.0), "the button is back in charge");
}

/// A shelf with a lane is there for the lane alone.
#[test]
fn a_shelf_of_the_masters_follows_its_lane() {
    let full = 0.4 * CENTRE;
    let mut s = steady(&[0.4]);
    let low = AutomationTarget::TrackShelf { shelf: applause_model::track::Shelf::Low };
    lane(&mut s, 4, low, &[(0, 0.0), (1, -6.0206)]);
    let [a, b, _] = beats(&mut s);
    close(a.0, full);
    close(b.0, full / 2.0);
}

/// With effects that are late, a cut on the master is where it was drawn: what is
/// bounced has the lateness taken off it, and so has the lane.
#[test]
fn a_ride_on_the_master_allows_for_what_its_effects_are_late_by() {
    let at = |late: bool| {
        let mut s = steady(&[0.4]);
        if late {
            insert(&mut s, 0, GAIN, BuiltinId::Limiter);
        }
        lane(&mut s, 5, AutomationTarget::TrackGain, &[(0, 0.0), (1, -100.0)]);
        let wav = s.bounce(MusicalTime::ZERO, BEAT * 2);
        wav.0.iter().rposition(|x| x.abs() > 0.05).unwrap()
    };
    let (plain, late) = (at(false), at(true));
    assert!(plain.abs_diff(late) <= 64, "{plain} and {late}");
}
