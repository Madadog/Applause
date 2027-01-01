//! **A mix for headphones**: the sound card is opened with the outputs that it needs, and the
//! mixer says where it goes.

use applause_studio_shared as _;

use applause_model::ids::TrackId;
use applause_model::routing::Route;
use applause_model::track::TrackCommand;
use applause_studio::fixture::Shape;
use applause_studio::App;
use egui::vec2;
use egui_kittest::{kittest::Queryable, Harness};

fn studio() -> Harness<'static, App> {
    let app = App::demo(Shape::demo());
    Harness::builder()
        .with_size(vec2(1280.0, 720.0))
        .wgpu()
        .build_ui_state(|ui, app: &mut App| app.frame(ui), app)
}

/// Adds the mix as the menu does, and answers with its track.
fn add(h: &mut Harness<'static, App>) -> TrackId {
    let menu = h.get_all_by_label("Mixer").find(|n| n.rect().max.y < 40.0).expect("its menu");
    menu.click();
    h.run_steps(3);
    for row in ["Outputs", "Add a Headphone Mix"] {
        h.get_by_label_contains(row).click();
        h.run_steps(4);
    }
    let mut all = h.state().session.document().tracks.iter();
    all.find(|t| t.outputs == Some(1)).expect("there is one").id
}

#[test]
fn the_card_is_opened_with_as_many_outputs_as_it_takes() {
    let mut h = studio();
    let desk = h.state_mut().enable_fake_audio(2);
    h.run_steps(3);
    let wide = |h: &Harness<'static, App>| h.state().session.device().map(|d| d.output_channels);
    assert_eq!(wide(&h), Some(2));
    let id = add(&mut h);
    assert_eq!(wide(&h), Some(4), "{}", h.state().status);

    h.state_mut().session.transport(applause_model::TransientCommand::Play);
    let heard = (0..600).any(|_| {
        h.step();
        std::thread::sleep(std::time::Duration::from_millis(5));
        desk.out(2) > 0.01 && desk.out(3) > 0.01
    });
    assert!(heard, "nothing came out of 3 and 4");

    // More than it has: it says so, once, and goes on.
    h.state_mut().session.edit(TrackCommand::SetOutputs { id, pair: Some(3) });
    h.run_steps(3);
    assert!(h.state().status.contains("has 4 outputs"), "{}", h.state().status);
    h.state_mut().status.clear();
    h.run_steps(5);
    assert!(h.state().status.is_empty(), "it was asked again: {}", h.state().status);
}

#[test]
fn the_mixer_says_where_it_goes_and_puts_it_elsewhere() {
    let mut h = studio();
    h.run_steps(3);
    let id = add(&mut h);
    h.run_steps(3);
    h.snapshot("headphone-mix");

    let track = |h: &Harness<'static, App>| h.state().session.document().track(id).unwrap().clone();
    h.get_by_label("Output Headphones").click();
    h.run_steps(3);
    h.get_by_label_contains("Straight to").click();
    h.run_steps(3);
    h.get_by_label("Outputs 5 and 6").click();
    h.run_steps(3);
    assert_eq!(track(&h).outputs, Some(2));

    h.get_by_label("Output Headphones").click();
    h.run_steps(3);
    h.get_all_by_label("Master").last().unwrap().click();
    h.run_steps(3);
    let t = track(&h);
    assert!(t.in_song() && t.route == Route::Master, "{t:?}");
}
