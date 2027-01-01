//! **A finished song to compare this one with**: the switch in the mixer, and where it says
//! that it is on.

use applause_studio_shared as _;

use applause_model::ids::TrackId;
use applause_model::track::{TrackCommand, TrackKind};
use applause_studio::fixture::Shape;
use applause_studio::App;
use egui::{vec2, Key, Modifiers};
use egui_kittest::{kittest::Queryable, Harness};

fn studio() -> (Harness<'static, App>, TrackId) {
    let app = App::demo(Shape::demo());
    let tracks = &app.session.document().tracks;
    let id = tracks.iter().find(|t| t.kind == TrackKind::Audio).expect("there is one").id;
    let mut h = Harness::builder()
        .with_size(vec2(1280.0, 720.0))
        .wgpu()
        .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
    h.run_steps(5);
    (h, id)
}

/// A switch beside the other three, which make room for it, a badge in the track's header
/// and a light at the top of the window.
#[test]
fn it_has_a_switch_and_says_what_it_is() {
    let (mut h, id) = studio();
    assert!(h.query_by_label("Monitor ref").is_none(), "there is nothing to switch to");
    h.state_mut().session.edit(TrackCommand::SetReference { id, on: true });
    h.run_steps(4);
    h.get_by_label("Monitor ref").click();
    h.run_steps(4);
    assert!(h.state().session.prefs().monitor_reference);
    h.snapshot("reference-track");

    h.key_press_modifiers(Modifiers::COMMAND, Key::R);
    h.run_steps(4);
    assert!(!h.state().session.prefs().monitor_reference, "and back with the key");
}
