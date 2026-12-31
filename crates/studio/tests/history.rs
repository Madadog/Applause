//! **The history of the song in its window.**

use applause_studio_shared as _;

use applause_studio::fixture::Shape;
use applause_studio::{App, Intent};
use egui_kittest::{kittest::Queryable, Harness};

#[test]
fn a_step_is_a_click_away_and_back_again() {
    let app = App::demo(Shape::demo());
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .wgpu()
        .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
    applause_studio::app::setup(&h.ctx);
    let track = h.state().session.document().tracks[0].id;
    h.state_mut().driver.edit.selection.select_track(track);
    let before = h.state().session.history().depth().0;
    h.state_mut().dispatch(vec![
        Intent::act("track.toggle-mute-selected"),
        Intent::act("track.duplicate-selected"),
        Intent::act("track.add-bus"),
        Intent::act("track.toggle-solo-selected"),
        Intent::act("view.toggle-history"),
    ]);
    h.run_steps(4);
    let made = h.state().session.document().tracks.len();
    h.get_by_label("Mute on: Keys 1").click();
    h.run_steps(4);
    let doc = h.state().session.document();
    assert_eq!(doc.tracks.len(), made - 2);
    assert!(doc.tracks[0].mute);
    assert_eq!(h.state().session.history().depth(), (before + 1, 3));
    h.snapshot("history");
    h.get_by_label_contains("Solo on").click();
    h.run_steps(4);
    assert_eq!(h.state().session.document().tracks.len(), made);
    assert_eq!(h.state().session.history().depth(), (before + 4, 0));
}
