//! **Moving the pointer costs nothing where it changes nothing**, and is never
//! kept from the app where it does.
//!
//! The event loop holds back a move that [`calm::same`] says would draw the same
//! picture again. Believing a wrong answer would leave something unlit under the
//! pointer, which nobody would report as what it is, so the answer is checked
//! here against the pictures themselves, over every surface that has said
//! anything about itself.

use applause_studio_shared as _;

use applause_studio::fixture::Shape;
use applause_studio::{app, calm, App, Intent};
use egui::epaint::ClippedShape;
use egui::{pos2, vec2, Context, CursorIcon, Event, FullOutput, Pos2, RawInput, Rect};

/// The app with no window, a pointer, and a clock of its own.
struct Screen {
    ctx: Context,
    app: App,
    time: f64,
    size: egui::Vec2,
}

impl Screen {
    fn new(app: App, verbs: &[&str]) -> Self {
        let ctx = Context::default();
        app::setup(&ctx);
        let size = vec2(1280.0, 800.0);
        let mut s = Screen {
            ctx,
            app,
            time: 0.0,
            size,
        };
        s.settle(Vec::new());
        for verb in verbs {
            s.app.dispatch(vec![Intent::act(*verb)]);
            s.settle(Vec::new());
        }
        s
    }

    fn frame(&mut self, events: Vec<Event>) -> FullOutput {
        self.time += 0.2;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let app = &mut self.app;
        self.ctx.run_ui(input, |ui| app.frame(ui))
    }

    /// Long enough for a tooltip to open and a highlight to fade in.
    fn settle(&mut self, events: Vec<Event>) -> (Vec<ClippedShape>, CursorIcon) {
        self.frame(events);
        for _ in 0..5 {
            self.frame(Vec::new());
        }
        let out = self.frame(Vec::new());
        (out.shapes, out.platform_output.cursor_icon)
    }

    fn point(&mut self, p: Pos2) -> (Vec<ClippedShape>, CursorIcon) {
        self.settle(vec![Event::PointerMoved(p)])
    }
}

/// The same numbers every time.
struct Dice(u64);

impl Dice {
    fn roll(&mut self) -> f32 {
        self.0 = (self.0.wrapping_mul(6364136223846793005)).wrapping_add(1442695040888963407);
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// Try `tries` moves about the window, long ones and short ones. Every one that
/// is called nothing must be nothing. Returns the share that was.
fn wander(what: &str, mut s: Screen, tries: usize) -> f32 {
    let mut dice = Dice(what.len() as u64 + 7);
    let mut calm = 0;
    for _ in 0..tries {
        let a = pos2(dice.roll() * s.size.x, dice.roll() * s.size.y);
        // What a hand does between two frames, mostly, and sometimes a throw.
        let far = [4.0, 20.0, 60.0, 400.0][(dice.roll() * 3.99) as usize];
        let b = a + vec2(dice.roll() - 0.5, dice.roll() - 0.5) * 2.0 * far;
        let here = s.point(a);
        if !calm::same(&s.ctx, b) {
            continue;
        }
        calm += 1;
        let there = s.point(b);
        assert_eq!(
            here.1, there.1,
            "{what}: the cursor changed from {a} to {b}"
        );
        let odd = here.0.iter().zip(&there.0).position(|(x, y)| x != y);
        assert!(
            odd.is_none() && here.0.len() == there.0.len(),
            "{what}: {a} to {b} was called nothing, and drew this instead of that:\n{:?}\n{:?}",
            odd.map(|i| &there.0[i]),
            odd.map(|i| &here.0[i]),
        );
    }
    let share = calm as f32 / tries as f32;
    println!("{what}: {:.0}% of moves change nothing", share * 100.0);
    share
}

#[test]
fn nothing_changes_under_a_pointer_where_nothing_is_said_to_in_the_arrangement() {
    let song = wander("song", Screen::new(App::song(), &[]), 100);
    let empty = wander("empty", Screen::new(App::new(), &[]), 60);
    // Or the frames are back.
    assert!(song > 0.2, "{song}");
    assert!(empty > 0.4, "{empty}");
}

#[test]
fn nor_among_audio_clips_and_automation_and_takes() {
    let verbs = ["view.toggle-automation", "view.toggle-takes"];
    wander("demo", Screen::new(App::demo(Shape::demo()), &verbs), 100);
}

#[test]
fn nor_on_track_names_tall_enough_for_a_fader_and_a_meter() {
    let mut app = App::song();
    app.view.row_h = 220.0;
    wander("tall", Screen::new(app, &[]), 100);
}

#[test]
fn nor_in_the_mixer() {
    wander("mix", Screen::new(App::mix(), &[]), 120);
    wander("big", Screen::new(App::demo(Shape::big()), &[]), 30);
}

#[test]
fn nor_in_the_looper() {
    let verbs = ["edit.select-all", "looper.send", "view.toggle-looper"];
    let share = wander("looper", Screen::new(App::mix(), &verbs), 120);
    assert!(share > 0.2, "{share}");
}

#[test]
fn nor_in_the_piano_roll() {
    for verb in ["view.editor-split", "view.editor-piano"] {
        let share = wander(verb, Screen::new(App::song(), &[verb]), 100);
        assert!(share > 0.1, "{verb}: {share}");
    }
}

#[test]
fn nor_with_the_knife_out() {
    wander(
        "knife",
        Screen::new(App::song(), &["view.toggle-knife"]),
        100,
    );
}

#[test]
fn nor_beside_the_browser_or_in_the_score() {
    wander(
        "sidebar",
        Screen::new(App::song(), &["view.toggle-sidebar"]),
        80,
    );
    wander(
        "score",
        Screen::new(App::song(), &["view.editor-score"]),
        80,
    );
}

/// egui lights a widget up when the pointer is close beside it, so leaving one
/// takes a little longer than its edge.
#[test]
fn a_fader_just_left_is_dark_again() {
    let mut app = App::song();
    app.view.row_h = 220.0;
    let mut s = Screen::new(app, &[]);
    let lit = |s: &mut Screen, p| s.point(p).0;
    let mut steps = 0;
    for y in 100..700 {
        let (a, b) = (pos2(200.0, y as f32), pos2(200.0, y as f32 + 4.0));
        let before = lit(&mut s, a);
        if calm::same(&s.ctx, b) {
            steps += 1;
            assert!(before == lit(&mut s, b), "from {a} to {b}");
        }
    }
    assert!(steps > 50, "{steps}");
}

#[test]
fn a_held_button_is_never_held_back() {
    // Nothing in it: under where the tracks would be.
    let mut s = Screen::new(App::new(), &[]);
    let (a, b) = (pos2(900.0, 380.0), pos2(930.0, 385.0));
    s.point(a);
    assert!(calm::same(&s.ctx, b));
    s.frame(vec![Event::PointerButton {
        pos: a,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: Default::default(),
    }]);
    assert!(!calm::same(&s.ctx, b));
}
