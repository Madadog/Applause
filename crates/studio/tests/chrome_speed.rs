//! **What the meters, headers and keyboards cost**: shapes and time a frame.
//!
//! Like `perf.rs`, what is asserted is counts and that the size of the project
//! does not matter; the times are printed:
//! `cargo test -p applause-studio --test chrome_speed -- --nocapture`.

use applause_studio_shared as _;

/// The time this thread was given, which a busy machine does not stretch.
#[path = "../../dsp/tests/measure/clock.rs"]
mod clock;

use std::time::Duration;

use applause_session::{Level, TrackLevels};
use applause_studio::fixture::Shape;
use applause_studio::header::{NARROW, WIDE};
use applause_studio::App;
use egui::{pos2, vec2, Rect};

const SCREEN: (f32, f32) = (1600.0, 900.0);
const FRAMES: usize = 80;

struct Run {
    median: Duration,
    shapes: usize,
}

/// The app over `tracks` tracks at this row height, `each` called on it before
/// every frame.
fn frames(tracks: usize, row_h: f32, width: f32, mut each: impl FnMut(&mut App, usize)) -> Run {
    let mut app = App::demo(Shape {
        tracks,
        clips_per_track: 4,
        notes_per_clip: 8,
    });
    app.mixer = false;
    app.view.row_h = row_h;
    app.settings.header_width = width;
    app.freeze_meters = true;
    let ctx = egui::Context::default();
    applause_studio::app::setup(&ctx);
    let (mut costs, mut shapes) = (Vec::new(), 0);
    for f in 0..FRAMES {
        each(&mut app, f);
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                pos2(0.0, 0.0),
                vec2(SCREEN.0, SCREEN.1),
            )),
            time: Some(f as f64 / 60.0),
            ..Default::default()
        };
        let from = clock::now();
        let out = ctx.run_ui(input, |ui| app.frame(ui));
        shapes = out.shapes.len();
        ctx.tessellate(out.shapes, out.pixels_per_point);
        costs.push(from.elapsed());
    }
    costs.sort();
    Run {
        median: costs[costs.len() / 2],
        shapes,
    }
}

/// Every track loud, and differently every frame.
fn loud(app: &mut App, f: usize) {
    let levels: Vec<_> = (app.session.document().tracks.iter().enumerate())
        .map(|(i, t)| {
            let x = 0.2 + 0.7 * ((f + i * 7) % 20) as f32 / 20.0;
            TrackLevels {
                track: t.id,
                out: Level {
                    peak: [x, x * 0.8],
                    rms: [x * 0.4, x * 0.3],
                    channels: 2,
                },
                input: Level::default(),
            }
        })
        .collect();
    app.meters
        .update(&levels, &[], Level::default(), f as f64 / 60.0);
}

#[test]
fn forty_tracks_with_a_meter_a_gain_and_a_pan_cost_what_is_on_screen() {
    let plain = frames(40, 74.0, NARROW, |_, _| {});
    println!(
        "headers with none: {:?} and {} shapes",
        plain.median, plain.shapes
    );
    for (what, row_h, width) in [
        ("a meter", 76.0, NARROW),
        ("all three", 88.0, NARROW),
        ("all three, wide", 64.0, WIDE),
    ] {
        let still = frames(40, row_h, width, |_, _| {});
        let moving = frames(40, row_h, width, loud);
        let few = frames(14, row_h, width, loud);
        println!(
            "headers with {what}: still {:?} and {} shapes, moving {:?} and {}; 14 tracks {:?} \
             and {}",
            still.median, still.shapes, moving.median, moving.shapes, few.median, few.shapes
        );
        // Off the bottom of the window is not drawn.
        assert!(moving.shapes < few.shapes + 40, "{what}");
        // Two columns of at most seven pieces each, over what is there still.
        let rows = (SCREEN.1 / row_h).ceil() as usize;
        assert!(
            moving.shapes <= still.shapes + rows * 16,
            "{what}: {} shapes became {}",
            still.shapes,
            moving.shapes
        );
        assert!(
            moving.median < plain.median * 3 + Duration::from_millis(20),
            "{what}"
        );
    }
}

/// The app with the windows of `open` instruments open, `each` called on it
/// before every frame.
fn windows(open: usize, keys: bool, mut each: impl FnMut(&mut App, usize)) -> Run {
    let mut app = App::demo(Shape {
        tracks: 24,
        clips_per_track: 2,
        notes_per_clip: 8,
    });
    app.mixer = false;
    app.settings.window_keys = keys;
    let tracks = app.session.document().tracks.iter();
    let instruments = tracks.filter_map(|t| t.instrument.as_ref().map(|i| i.id));
    app.editors = instruments.take(open).collect();
    assert_eq!(app.editors.len(), open);
    let ctx = egui::Context::default();
    applause_studio::app::setup(&ctx);
    let (mut costs, mut shapes) = (Vec::new(), 0);
    for f in 0..FRAMES {
        each(&mut app, f);
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                pos2(0.0, 0.0),
                vec2(SCREEN.0, SCREEN.1),
            )),
            time: Some(f as f64 / 60.0),
            ..Default::default()
        };
        let from = clock::now();
        let out = ctx.run_ui(input, |ui| app.frame(ui));
        shapes = out.shapes.len();
        ctx.tessellate(out.shapes, out.pixels_per_point);
        costs.push(from.elapsed());
    }
    costs.sort();
    Run {
        median: costs[costs.len() / 2],
        shapes,
    }
}

#[test]
fn a_keyboard_costs_its_keys_and_nothing_that_is_not_open_is_paid_for() {
    let none = windows(0, true, |_, _| {});
    for open in [1, 8] {
        let bare = windows(open, false, |_, _| {});
        let still = windows(open, true, |_, _| {});
        // A frame of sound, with a note of every instrument in it.
        let moving = windows(open, true, |app, f| {
            if f == 0 {
                app.dispatch(vec![applause_studio::Intent::act("transport.play")]);
            }
            app.session.render(&mut [0.0; 800], &mut [0.0; 800]);
        });
        println!(
            "{open} instrument windows: without keys {:?} and {} shapes, with {:?} and {}, playing \
             {:?} and {} (none open: {:?} and {})",
            bare.median,
            bare.shapes,
            still.median,
            still.shapes,
            moving.median,
            moving.shapes,
            none.median,
            none.shapes
        );
        // The window is as wide as the synth, so there is room for every key
        // there is and the names of the Cs.
        assert!(still.shapes <= bare.shapes + open * 140);
        assert!(moving.shapes <= still.shapes + open * 60 + 60);
    }
}
