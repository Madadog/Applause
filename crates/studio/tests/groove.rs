//! **The groove of a part, copied and put on another**: the panel in the piano roll, with
//! a picture of the groove and how much of it is put on.

use applause_studio_shared as _;

use applause_model::ids::{ClipId, TrackId};
use applause_studio::fixture::Shape;
use applause_studio::intent::Intent;
use applause_studio::App;
use applause_time::MusicalTime;
use egui::vec2;
use egui_kittest::{kittest::Queryable, Harness};

fn studio() -> (Harness<'static, App>, TrackId, ClipId) {
    let app = App::demo(Shape::demo());
    let mut h = Harness::builder()
        .with_size(vec2(1280.0, 720.0))
        .wgpu()
        .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
    h.run_steps(5);
    let tracks = &h.state().session.document().tracks;
    let t = tracks.iter().find(|t| t.clips.iter().any(|c| c.notes.len() > 3)).expect("one");
    let (track, clip) = (t.id, t.clips.iter().find(|c| c.notes.len() > 3).unwrap().id);
    let mut sel = applause_edit::Selection::new();
    sel.select_clip(track, clip);
    h.state_mut().driver.edit.selection = sel;
    h.state_mut().dispatch(vec![Intent::act("view.open-piano")]);
    h.run_steps(5);
    (h, track, clip)
}

fn notes(h: &Harness<'static, App>, track: TrackId, clip: ClipId) -> Vec<(MusicalTime, f32)> {
    let t = h.state().session.document().track(track).unwrap();
    let c = t.clips.iter().find(|c| c.id == clip).unwrap();
    c.notes.iter().map(|n| (n.start, n.velocity)).collect()
}

#[test]
fn the_panel_shows_the_groove_and_puts_on_as_much_as_is_asked_for() {
    let (mut h, track, clip) = studio();
    let was = notes(&h, track, clip);
    h.state_mut().dispatch(vec![Intent::act("roll.shape-groove")]);
    h.run_steps(3);
    assert!(h.query_by_label("Keep the reshaped notes").is_none(), "none was copied yet");
    assert!(h.state().status.contains("Copy the groove"), "{}", h.state().status);

    // Swung sixteenths with an accent on the beat.
    let hit = |k: i64| applause_edit::ops::groove::Hit {
        at: MusicalTime(k * 480 + k % 2 * 130),
        hard: [1.0, 0.4, 0.7, 0.4][k as usize % 4],
    };
    let hits: Vec<_> = (0..16).filter(|k| *k != 13).map(hit).collect();
    let tempo = h.state().session.document().tempo.clone();
    let groove = applause_edit::ops::groove::of(&tempo, &hits);
    h.state_mut().driver.edit.groove = groove;
    h.state_mut().dispatch(vec![Intent::act("roll.shape-groove")]);
    h.run_steps(5);
    h.get_by_label("Keep the reshaped notes");
    assert_ne!(notes(&h, track, clip), was);
    h.snapshot("groove-panel");
    h.get_by_label("Put the notes back").click();
    h.run_steps(5);
    assert_eq!(notes(&h, track, clip), was);
}
