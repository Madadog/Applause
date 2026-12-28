//! **What a step of a drag costs in a long song**: the edit, the song prepared
//! for playing, and the frame drawn after it. A hand moves something every
//! frame, so all of it has to fit in one.
//!
//! The numbers are a benchmark, run by hand:
//! `cargo test --release -p applause-studio --test drag_speed -- --ignored --nocapture`.
//! What makes them small is held by tests that count and do not time:
//! `applause-model`'s `sharing` and `applause-session`'s `compile_again`.

use applause_studio_shared as _;

/// The time this thread was given, which a busy machine does not stretch.
#[path = "../../dsp/tests/measure/clock.rs"]
mod clock;

use std::time::Duration;

use applause_model::automation::{AutomationCommand, AutomationTarget};
use applause_model::clip::ClipCommand;
use applause_model::curve::Interp;
use applause_model::document::Command;
use applause_model::note::NoteCommand;
use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
use applause_model::tempo::TempoCommand;
use applause_model::track::{TrackCommand, TrackKind};
use applause_session::{Config, Session};
use applause_studio::{theme, App, Intent};
use applause_time::MusicalTime;
use egui::{pos2, vec2, Rect};

const BEAT: MusicalTime = MusicalTime::BEAT;

/// `tracks` tracks of `bars` bars in clips of eight, sixteenths all through,
/// each with an instrument and a lane on its fader.
fn song(tracks: usize, bars: i64) -> App {
    let mut session = Session::new(Config::default());
    session.set_catalogue(applause_session::Catalogue::builtins_only());
    let mut ids = session.ids().clone();
    let mut cmds: Vec<Command> = Vec::new();
    for t in 0..tracks {
        let track = ids.track();
        let (kind, name) = (TrackKind::Midi, format!("Track {t}"));
        cmds.push(
            TrackCommand::Add {
                id: track,
                kind,
                name,
            }
            .into(),
        );
        let (slot, id) = (PluginSlot::Instrument, ids.processor());
        let plugin = PluginRef::Builtin(BuiltinId::PolySynth);
        cmds.push(
            PluginCommand::Insert {
                track,
                slot,
                id,
                plugin,
            }
            .into(),
        );
        let (lane, target) = (ids.lane(), AutomationTarget::TrackPan);
        let (default, scale) = (0.0, None);
        cmds.push(
            AutomationCommand::AddLane {
                track,
                lane,
                target,
                default,
                scale,
            }
            .into(),
        );
        for bar in 0..bars {
            let (at, value) = (BEAT * 4 * bar, (bar % 2) as f64);
            let (interp, tension) = (Interp::Linear, 0.0);
            let point = AutomationCommand::SetPoint {
                track,
                lane,
                at,
                value,
                interp,
                tension,
            };
            cmds.push(point.into());
        }
        for at in (0..bars).step_by(8) {
            let clip = ids.clip();
            let (start, len) = (BEAT * 4 * at, BEAT * 32);
            cmds.push(
                ClipCommand::AddMidi {
                    track,
                    clip,
                    start,
                    len,
                }
                .into(),
            );
            for i in 0..128i64 {
                let (note, pitch) = (ids.note(), 40 + (i * 7 % 36) as u8);
                let (len, start, velocity) = (BEAT / 4, BEAT / 4 * i, 0.8);
                cmds.push(
                    NoteCommand::Add {
                        track,
                        clip,
                        note,
                        pitch,
                        start,
                        len,
                        velocity,
                    }
                    .into(),
                );
            }
        }
    }
    *session.ids() = ids;
    session.edit_all(cmds);
    App::with_session(session)
}

/// Do `intents` and draw what comes of it. How long that was.
fn step(ctx: &egui::Context, app: &mut App, intents: Vec<Intent>) -> Duration {
    let input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1600.0, 900.0))),
        ..Default::default()
    };
    let from = clock::now();
    app.dispatch(intents);
    let out = ctx.run_ui(input, |ui| app.frame(ui));
    let _ = ctx.tessellate(out.shapes, out.pixels_per_point);
    from.elapsed()
}

/// Where something is at a step of its drag.
type Path = fn(i64) -> f64;

/// The middle and the longest of some steps.
fn say(mut d: Vec<Duration>) -> String {
    d.sort();
    format!(
        "{:?} a step, {:?} the longest",
        d[d.len() / 2],
        d[d.len() - 1]
    )
}

#[test]
#[ignore = "a benchmark: prints, proves nothing"]
fn what_a_step_costs() {
    for (name, tracks, bars) in [
        ("12 tracks, 120 bars", 12, 120),
        ("50 tracks, 300 bars", 50, 300),
    ] {
        let mut app = song(tracks, bars);
        let ctx = egui::Context::default();
        theme::install(&ctx);
        for _ in 0..10 {
            step(&ctx, &mut app, Vec::new());
        }
        let still = (0..30).map(|_| step(&ctx, &mut app, Vec::new())).collect();
        println!("{name}: at rest {}", say(still));

        let t = &app.session.document().tracks[1];
        let (track, lane, clip) = (t.id, t.lanes[0].id, t.clips[0].id);
        let note = t.clips[0].notes[0].id;
        let drags: [(&str, Path); 6] = [
            ("a fader", |i| i as f64 * -0.1),
            ("a note's loudness", |i| 0.2 + i as f64 * 0.01),
            ("a clip", |i| i as f64),
            ("a point on a lane", |i| i as f64 * 0.01),
            ("the tempo", |i| 120.0 + i as f64),
            ("the tempo of a ramp", |i| 120.0 + i as f64),
        ];
        for (what, to) in drags {
            if what == "the tempo of a ramp" {
                // From the first bar to the last.
                let (at, bpm) = (BEAT * 4 * bars, 200.0);
                let (start, on) = (MusicalTime::ZERO, true);
                app.session.edit_all([
                    TempoCommand::SetSegment { at, bpm }.into(),
                    TempoCommand::SetRamp { at: start, on }.into(),
                ]);
            }
            let of = |i: i64| -> Command {
                let v = to(i);
                match what {
                    "a fader" => TrackCommand::SetGain {
                        id: track,
                        db: v as f32,
                    }
                    .into(),
                    "the tempo" | "the tempo of a ramp" => {
                        let at = MusicalTime::ZERO;
                        TempoCommand::SetSegment { at, bpm: v }.into()
                    }
                    "a clip" => {
                        let start = MusicalTime::from_beats(v);
                        ClipCommand::Move { track, clip, start }.into()
                    }
                    "a point on a lane" => {
                        let (at, interp, tension) = (BEAT * 4, Interp::Linear, 0.0);
                        AutomationCommand::SetPoint {
                            track,
                            lane,
                            at,
                            value: v,
                            interp,
                            tension,
                        }
                        .into()
                    }
                    _ => NoteCommand::SetVelocity {
                        track,
                        clip,
                        note,
                        velocity: v as f32,
                    }
                    .into(),
                }
            };
            let first = step(&ctx, &mut app, vec![Intent::Command(vec![of(1)])]);
            let steps = (2..42)
                .map(|i| step(&ctx, &mut app, vec![Intent::Amend(vec![of(i)])]))
                .collect();
            println!("{name}: {what} {first:?} to take hold of, {}", say(steps));
        }
        let undone = (0..5)
            .map(|_| step(&ctx, &mut app, vec![Intent::act("edit.undo")]))
            .collect();
        println!("{name}: undo {}", say(undone));
    }
}
