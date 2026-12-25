//! **What the library of loops costs the window**: to open, to look at, to
//! scroll all the way through, and to turn a knob of while it plays and while
//! it is in the song.
//!
//! The times are printed, and what is asserted is generous: that nothing is as
//! slow as it would be if every entry were worked out, or worked out every
//! frame. `cargo test -p applause-studio --test loops_speed -- --nocapture
//! --test-threads=1`.

use applause_studio_shared as _;

/// The time this thread was given, which a busy machine does not stretch.
#[path = "../../dsp/tests/measure/clock.rs"]
mod clock;

use std::time::{Duration, Instant};

use applause_session::Stage;
use applause_studio::fixture::Shape;
use applause_studio::gallery::View;
use applause_studio::intent::Intent;
use applause_studio::loops::Ask;
use applause_studio::sidebar::Tab;
use applause_studio::App;
use egui::{pos2, vec2, Event, Rect};

struct Window {
    ctx: egui::Context,
    app: App,
    time: f64,
}

impl Window {
    fn new(app: App) -> Self {
        let ctx = egui::Context::default();
        applause_studio::theme::install(&ctx);
        let mut w = Window {
            ctx,
            app,
            time: 0.0,
        };
        for _ in 0..5 {
            w.frame(vec![]);
        }
        w
    }

    /// One frame, and how long it took to say what is in it.
    fn frame(&mut self, events: Vec<Event>) -> Duration {
        self.time += 1.0 / 60.0;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1440.0, 900.0))),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let from = clock::now();
        let app = &mut self.app;
        let _ = self.ctx.run_ui(input, |ui| app.frame(ui));
        from.elapsed()
    }

    fn ask(&mut self, ask: Ask) {
        self.app.dispatch(vec![Intent::Loop(ask)]);
    }
}

fn median(mut all: Vec<Duration>) -> Duration {
    all.sort_unstable();
    all[all.len() / 2]
}

fn frames(w: &mut Window, n: usize) -> Duration {
    median((0..n).map(|_| w.frame(vec![])).collect())
}

#[test]
fn the_tab_opens_at_once_and_costs_a_frame_little() {
    let mut w = Window::new(App::demo(Shape::demo()));
    let shut = frames(&mut w, 30);
    w.app.sidebar.open = true;
    w.app.sidebar.turn_to(Tab::Files);
    frames(&mut w, 5);
    let files = frames(&mut w, 30);
    w.app.sidebar.turn_to(Tab::Loops);
    let first = w.frame(vec![]);
    let list = frames(&mut w, 30);
    w.app.settings.browsers.loops.view = View::Tiles;
    let pictures = w.frame(vec![]);
    let tiles = frames(&mut w, 30);
    println!("a frame: sidebar shut {shut:?}, on files {files:?}");
    println!("loops: first {first:?}, list {list:?}, first tiles {pictures:?}, tiles {tiles:?}");
    assert!(first < Duration::from_millis(250), "{first:?} to open");
    assert!(pictures < Duration::from_millis(250), "{pictures:?}");
    for (what, t) in [("list", list), ("tiles", tiles)] {
        assert!(t < files * 3 + Duration::from_millis(10), "{what}: {t:?}");
    }
}

#[test]
fn scrolling_through_all_of_them_never_stops_for_the_pictures() {
    for view in [View::Rows, View::Tiles, View::Large] {
        let mut w = Window::new(App::demo(Shape::demo()));
        w.app.sidebar.open = true;
        w.app.sidebar.turn_to(Tab::Loops);
        w.app.settings.browsers.loops.view = view;
        frames(&mut w, 5);
        let mut all = vec![];
        for _ in 0..240 {
            all.push(w.frame(vec![
                Event::PointerMoved(pos2(100.0, 400.0)),
                Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: vec2(0.0, -220.0),
                    modifiers: egui::Modifiers::NONE,
                    phase: egui::TouchPhase::Move,
                },
            ]));
        }
        let worst = *all.iter().max().unwrap();
        let mid = median(all);
        println!(
            "scrolling {}: {mid:?} a frame, {worst:?} the worst",
            view.name()
        );
        assert!(mid < Duration::from_millis(40), "{mid:?}");
        assert!(worst < Duration::from_millis(200), "{worst:?}");
    }
}

#[test]
fn a_knob_costs_a_frame_little_heard_or_in_the_song() {
    let mut w = Window::new(App::demo(Shape::demo()));
    let cfg = *w.app.session.config();
    let (mut player, _) = w.app.session.open_device_by_hand(cfg);
    let mut out = vec![0.0f32; 512];
    w.app.sidebar.open = true;
    w.app.sidebar.turn_to(Tab::Loops);
    let band =
        applause_edit::loops::catalogue::search(Some(applause_edit::loops::Kind::Section), "jazz")
            [0];
    w.ask(Ask::Edit(band.id.into()));
    frames(&mut w, 5);
    let still = frames(&mut w, 30);
    let begun = Instant::now();
    w.ask(Ask::HearEdited(true));
    while !matches!(
        w.app.session.previewing().map(|p| p.stage),
        Some(Stage::Playing)
    ) {
        player.play(&mut out, 2, 48_000.0);
        std::thread::sleep(Duration::from_micros(200));
        assert!(begun.elapsed() < Duration::from_secs(20));
    }
    let begun = begun.elapsed();
    let mut turn = |w: &mut Window, i: usize, player: &mut applause_session::Player| {
        let e = w.app.sidebar.loops.editing.as_mut().unwrap();
        e.recipe.knobs.all.set("swing", 50.0 + (i % 25) as f32);
        let from = clock::now();
        w.ask(Ask::Turned(i > 0));
        let asked = from.elapsed();
        let drawn = w.frame(vec![]);
        player.play(&mut out, 2, 48_000.0);
        (asked, drawn)
    };
    let heard: Vec<_> = (0..50).map(|i| turn(&mut w, i, &mut player)).collect();
    // The same, for a band of eight bars in the song.
    w.app.session.stop_preview();
    w.app.dispatch(vec![Intent::act("loops.insert")]);
    w.app.dispatch(vec![Intent::act("view.edit-loop")]);
    frames(&mut w, 3);
    assert!(w.app.sidebar.loops.editing.as_ref().unwrap().is_linked());
    let placed: Vec<_> = (0..50).map(|i| turn(&mut w, i, &mut player)).collect();
    let of = |all: &[(Duration, Duration)]| {
        (
            median(all.iter().map(|t| t.0).collect()),
            median(all.iter().map(|t| t.1).collect()),
        )
    };
    let (heard, placed) = (of(&heard), of(&placed));
    println!("the window open and still: {still:?} a frame; {begun:?} from Play to sound");
    println!("a knob, heard: {:?} and a frame of {:?}", heard.0, heard.1);
    println!(
        "a knob, in the song: {:?} and a frame of {:?}",
        placed.0, placed.1
    );
    assert!(heard.0 < Duration::from_millis(10), "{heard:?}");
    assert!(placed.0 < Duration::from_millis(100), "{placed:?}");
    assert!(heard.1 < Duration::from_millis(100), "{heard:?}");
}
