//! **What the grids look like**: the panel their keys bring up, the menu of
//! sizes, what is said while something is dragged, and notes as short as they
//! come; in windows of several sizes.

use applause_studio_shared as _;

use applause_edit::focus::{Focus, PianoTarget};
use applause_model::ids::{ClipId, NoteId, TrackId};
use applause_model::note::NoteCommand;
use applause_studio::app::Layout;
use applause_studio::theme::Theme;
use applause_studio::{app, App, Intent};
use applause_time::MusicalTime;
use egui::{pos2, vec2, Key, Modifiers, Vec2};
use egui_kittest::{kittest::Queryable, Harness};

type H = Harness<'static, App>;

/// The song with the bass open in the split roll.
fn window(size: Vec2, theme: Theme, layout: Layout) -> (H, PianoTarget) {
    let mut a = App::song();
    a.settings.theme = theme;
    a.layout = layout;
    a.mixer = false;
    let doc = a.session.document();
    let t = (doc.tracks.iter())
        .find(|t| !t.clips.is_empty())
        .expect("a track with notes");
    let target = PianoTarget {
        track: t.id,
        clip: t.clips[0].id,
    };
    a.driver
        .edit
        .selection
        .select_clip(target.track, target.clip);
    if layout != Layout::Arrange {
        a.driver.edit.focus = Focus::Piano(target);
    }
    let mut h = Harness::builder()
        .with_size(size)
        .wgpu()
        .build_ui_state(|ui, app: &mut App| app.frame(ui), a);
    app::setup(&h.ctx);
    h.run_steps(6);
    // Out of the way of whatever would light up under it.
    h.event(egui::Event::PointerMoved(pos2(size.x - 4.0, 4.0)));
    h.run_steps(4);
    (h, target)
}

const LARGE: Vec2 = vec2(1280.0, 800.0);
const SMALL: Vec2 = vec2(800.0, 560.0);

fn press(h: &mut H, key: Key) {
    h.key_press(key);
    h.run_steps(3);
}

#[test]
fn the_panel_over_the_notes() {
    let (mut h, _) = window(LARGE, Theme::Dark, Layout::Split);
    press(&mut h, Key::G);
    h.snapshot("grid-panel-notes");
}

#[test]
fn the_panel_over_the_timeline() {
    let (mut h, _) = window(LARGE, Theme::Light, Layout::Arrange);
    press(&mut h, Key::T);
    h.snapshot("grid-panel-timeline-light");
}

#[test]
fn the_menu_of_the_timelines_grid_in_a_small_window() {
    let (mut h, _) = window(SMALL, Theme::Light, Layout::Arrange);
    h.get_by_label("Timeline grid: 1/16").click();
    h.run_steps(6);
    h.snapshot("grid-menu-small-light");
}

#[test]
fn a_clip_being_dragged_says_what_can_be_held() {
    let (mut h, _) = window(LARGE, Theme::Dark, Layout::Arrange);
    let from = pos2(360.0, 180.0);
    h.hover_at(from);
    h.step();
    h.drag_at(from);
    h.step();
    h.input_mut().modifiers = Modifiers::ALT;
    h.hover_at(from + vec2(37.0, 0.0));
    h.run_steps(3);
    h.snapshot("grid-dragging");
}

#[test]
fn notes_as_short_as_they_come() {
    let (mut h, target) = window(LARGE, Theme::Dark, Layout::Piano);
    short_notes(&mut h, target.track, target.clip);
    h.state_mut().dispatch(vec![Intent::act_with(
        "edit.set-quantize",
        applause_edit::action::Value::Text("1/128".into()),
    )]);
    h.state_mut().roll_view.px_per_beat = 700.0;
    h.run_steps(4);
    h.snapshot("grid-128ths");
}

/// A run of sixteen 1/128 notes up a scale from the start of the clip.
fn short_notes(h: &mut H, track: TrackId, clip: ClipId) {
    let step = MusicalTime::note(128);
    let notes = (0..16).map(|i| {
        let add = NoteCommand::Add {
            track,
            clip,
            note: NoteId(90_000 + i as u64),
            pitch: 40 + i as u8,
            start: MusicalTime(i * step.0),
            len: step,
            velocity: 0.8,
        };
        add.into()
    });
    let notes = notes.collect();
    h.state_mut().dispatch(vec![Intent::Command(notes)]);
}
