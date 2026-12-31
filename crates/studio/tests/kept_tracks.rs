//! **Tracks saved for other songs, and templates**, from the menus they are in.

use applause_studio_shared as _;

use applause_studio::fixture::Shape;
use applause_studio::presets::Library;
use applause_studio::{App, Intent};
use egui_kittest::{kittest::Queryable, Harness};

fn window(dir: &std::path::Path) -> Harness<'static, App> {
    let mut app = App::demo(Shape::demo());
    app.presets = Some(Library::new(dir.join("presets")));
    let mut h = Harness::builder()
        // Tall enough for the row under the last track, beside the mixer.
        .with_size(egui::vec2(1280.0, 900.0))
        .wgpu()
        .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
    applause_studio::app::setup(&h.ctx);
    h.run_steps(3);
    h
}

fn act(h: &mut Harness<'static, App>, id: &'static str) {
    h.state_mut().dispatch(vec![Intent::act(id)]);
    h.run_steps(3);
}

#[test]
fn a_track_is_saved_by_name_and_added_from_the_add_button() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = window(dir.path());
    let track = h.state().session.document().tracks[0].clone();
    h.state_mut().driver.edit.selection.select_track(track.id);
    act(&mut h, "track.save-selected");
    h.get_by_label("Save Tracks").click();
    h.run_steps(3);
    let file = dir.path().join("tracks").join(format!("{}.applause", track.name));
    assert!(file.is_file(), "{:?}", h.state().status);

    let before = h.state().session.document().tracks.len();
    h.get_by_label("+ Add track").click();
    h.run_steps(3);
    h.snapshot("add-a-saved-track");
    h.get_by_role_and_label(egui::accesskit::Role::Button, &track.name).click();
    h.run_steps(3);
    let doc = h.state().session.document();
    assert_eq!(doc.tracks.len(), before + 1);
    let added = doc.tracks.iter().find(|t| t.name == track.name && t.id != track.id).unwrap();
    assert_eq!(added.instrument.as_ref().map(|i| &i.params), track.instrument.as_ref().map(|i| &i.params));
    assert!(added.clips.is_empty());

    // Thrown away; and nothing outside the folder is.
    let other = dir.path().join("mine.applause");
    std::fs::write(&other, "x").unwrap();
    h.state_mut().dispatch(vec![Intent::Forget(other.clone()), Intent::Forget(file.clone())]);
    assert!(other.exists() && !file.exists());
}

#[test]
fn a_template_begins_a_song_in_a_tab_of_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = window(dir.path());
    act(&mut h, "project.save-as-template");
    h.get_by_label("Save Template").click();
    h.run_steps(3);
    let made: Vec<_> = std::fs::read_dir(dir.path().join("templates")).unwrap().flatten().collect();
    assert_eq!(made.len(), 1);
    let tracks = h.state().session.document().tracks.len();
    let path = made[0].path().display().to_string();
    let value = applause_edit::action::Value::Text(path);
    let tabs = h.state().tabs().len();
    h.state_mut().settings.open_in_tabs = true;
    h.state_mut().dispatch(vec![Intent::act_with("project.new-from-template", value)]);
    h.run_steps(3);
    assert_eq!(h.state().tabs().len(), tabs + 1, "{}", h.state().status);
    assert_eq!(h.state().session.document().tracks.len(), tracks);
    assert!(h.state().session.path().is_none());
}
