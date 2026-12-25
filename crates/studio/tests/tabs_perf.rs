//! **What several open projects cost**, measured on the whole window.
//!
//! The canvas tests in `perf.rs` hold each surface to what is on screen. These
//! hold the *app* to it: a project in a tab nobody is looking at is not on
//! screen, so it must cost about nothing however big it is, and two on screen
//! must cost two and no more.
//!
//! As there, the assertions are about the algorithm and loose enough for a
//! debug build on a busy machine, and the numbers are printed:
//! `cargo test -p applause-studio --test tabs_perf -- --nocapture --test-threads 1`.

use applause_studio_shared as _;

/// The time this thread was given, which a busy machine does not stretch.
#[path = "../../dsp/tests/measure/clock.rs"]
mod clock;

use std::time::Duration;

use egui::{pos2, vec2, Rect};

use applause_studio::app::App;
use applause_studio::fixture::{populate, Shape};
use applause_studio::theme;

/// Enough for the quickest of them to be a quiet one.
const FRAMES: usize = 40;

/// An app with `n` projects of `shape` open and the first in front, autosaving
/// as the real one does.
fn open(n: usize, shape: Shape, saves: &std::path::Path) -> App {
    let mut app = App::demo(shape);
    app.autosave_in(saves.to_path_buf());
    for _ in 1..n {
        let mut session = app.session.beside();
        populate(&mut session, shape);
        app.add_tab(session);
    }
    app
}

struct Cost {
    shapes: usize,
    /// The middle frame and the quickest one.
    median: Duration,
    best: Duration,
}

impl std::fmt::Display for Cost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (median, best, shapes) = (self.median, self.best, self.shapes);
        write!(
            f,
            "{median:>9.2?} median {best:>9.2?} best {shapes:>6} shapes"
        )
    }
}

fn one_frame(ctx: &egui::Context, app: &mut App) -> (Duration, usize) {
    let input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1600.0, 900.0))),
        ..Default::default()
    };
    let start = clock::now();
    let out = ctx.run_ui(input, |ui| app.frame(ui));
    let shapes = out.shapes.len();
    let prims = ctx.tessellate(out.shapes, out.pixels_per_point);
    let took = start.elapsed();
    assert!(!prims.is_empty());
    (took, shapes)
}

/// Frames of each app in turn, so that whatever else the machine is doing
/// falls on all of them alike.
fn frames(apps: &mut [App]) -> Vec<Cost> {
    let mut runs: Vec<_> = apps
        .iter_mut()
        .map(|app| {
            let ctx = egui::Context::default();
            theme::install(&ctx);
            // Fonts, first layouts and the first autosave are not a frame.
            for _ in 0..6 {
                one_frame(&ctx, app);
            }
            (ctx, app, Vec::new(), 0)
        })
        .collect();
    for _ in 0..FRAMES {
        for (ctx, app, costs, shapes) in &mut runs {
            let (took, n) = one_frame(ctx, app);
            costs.push(took);
            *shapes = n;
        }
    }
    runs.into_iter()
        .map(|(_, _, mut costs, shapes)| {
            costs.sort();
            Cost {
                shapes,
                median: costs[costs.len() / 2],
                best: costs[0],
            }
        })
        .collect()
}

/// The one that was silently wrong: each big project in the background was
/// compiled for the engine again on every frame — five milliseconds of it, in
/// a debug build, with nothing on screen to show for it.
///
/// `handover.rs` in the session holds the cause to it without a clock. This
/// holds the whole frame, whatever the cause is next time.
#[test]
fn a_big_project_in_the_background_costs_a_frame_nothing() {
    let saves = tempfile::tempdir().unwrap();
    let big = Shape::big();
    let mut apps = [open(1, big, saves.path()), open(10, big, saves.path())];
    let costs = frames(&mut apps);
    println!("big, 1 project: {}", costs[0]);
    println!("big,   10 tabs: {}", costs[1]);
    assert!(
        costs[1].best < costs[0].best * 3 / 2,
        "nine projects nobody is looking at took the frame from {:?} to {:?}",
        costs[0].best,
        costs[1].best
    );

    // What they add to the picture is their tabs, and not their size.
    let mut small = [
        open(1, Shape::demo(), saves.path()),
        open(10, Shape::demo(), saves.path()),
    ];
    let costs = frames(&mut small);
    println!("demo, 1 project: {}", costs[0]);
    println!("demo,   10 tabs: {}", costs[1]);
    let strip = costs[1].shapes - costs[0].shapes;
    assert!(strip <= 6 * 10, "ten tabs are {strip} shapes");
}

/// Two on screen share the window, so they cost about the window — not the
/// two projects.
#[test]
fn a_split_view_costs_a_windowful() {
    let saves = tempfile::tempdir().unwrap();
    let split = |shape| {
        let mut app = open(2, shape, saves.path());
        let other = app.tabs()[1].id;
        app.open_beside(other);
        app
    };
    let mut apps = [open(1, Shape::big(), saves.path()), split(Shape::big())];
    let costs = frames(&mut apps);
    println!("big, 1 project: {}", costs[0]);
    println!("big,     split: {}", costs[1]);
    let (one, two) = (costs[0].shapes, costs[1].shapes);
    assert!(two < one * 3 / 2, "{one} shapes for one, {two} for two");

    let longer = Shape {
        clips_per_track: 60,
        ..Shape::big()
    };
    let ctx = egui::Context::default();
    theme::install(&ctx);
    let mut app = split(longer);
    one_frame(&ctx, &mut app);
    let (_, longer) = one_frame(&ctx, &mut app);
    assert!(
        longer < two * 11 / 10,
        "four times the clips took a split view from {two} shapes to {longer}"
    );
}

/// Changing tabs is a click, with the soundcard handed over in it: both
/// projects are compiled already, so neither is again.
#[test]
fn changing_tabs_compiles_nothing() {
    let saves = tempfile::tempdir().unwrap();
    for (name, shape) in [("demo", Shape::demo()), ("big", Shape::big())] {
        let mut app = open(2, shape, saves.path());
        let pair = [app.tabs()[0].id, app.tabs()[1].id];
        for device in [false, true] {
            app.switch_to(pair[0]);
            let cfg = *app.session.config();
            let mut player = device.then(|| app.session.open_device_by_hand(cfg).0);
            let mut out = vec![0.0f32; 512];
            let (mut switch, mut block, mut next) = (Vec::new(), Vec::new(), Vec::new());
            for i in 0..40 {
                let start = clock::now();
                app.switch_to(pair[(i + 1) % 2]);
                switch.push(start.elapsed());
                if let Some(p) = &mut player {
                    // The block in which the callback changes engines.
                    let start = clock::now();
                    p.play(&mut out, 2, cfg.sample_rate as f32);
                    block.push(start.elapsed());
                    let start = clock::now();
                    p.play(&mut out, 2, cfg.sample_rate as f32);
                    next.push(start.elapsed());
                }
                app.session.poll();
            }
            switch.sort();
            block.sort();
            next.sort();
            println!(
                "{name}, device {device}: switch {:.2?} median {:.2?} worst, \
                 its block {:.2?}, the next {:.2?}",
                switch[20],
                switch[39],
                block.get(20),
                next.get(20)
            );
            // Less than one compile of the big project, which in a debug build
            // is five milliseconds.
            assert!(switch[20] < Duration::from_millis(4), "{:?}", switch[20]);
        }
    }
}

/// Printed and not asserted: the resident size of a test process is not a
/// thing to fail a build on.
#[test]
fn what_an_idle_project_holds() {
    let rss = || {
        let statm = std::fs::read_to_string("/proc/self/statm").ok()?;
        let pages: usize = statm.split(' ').nth(1)?.parse().ok()?;
        Some(pages * 4)
    };
    let saves = tempfile::tempdir().unwrap();
    let mut app = open(1, Shape::demo(), saves.path());
    let empty = Shape {
        tracks: 0,
        ..Shape::demo()
    };
    for (name, shape) in [
        ("empty", empty),
        ("demo", Shape::demo()),
        ("big", Shape::big()),
    ] {
        let before = rss();
        for _ in 0..20 {
            let mut session = app.session.beside();
            if shape.tracks > 0 {
                populate(&mut session, shape);
            }
            app.add_tab(session);
        }
        if let (Some(before), Some(after)) = (before, rss()) {
            println!("{name}: {} KiB each", after.saturating_sub(before) / 20);
        }
    }
    assert_eq!(app.tabs().len(), 61);
}
