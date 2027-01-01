//! **A double lined up with another track**, from the menu of its clip.

use applause_studio_shared as _;

use applause_model::clip::ClipCommand;
use applause_model::track::{TrackCommand, TrackKind};
use applause_studio::fixture::Shape;
use applause_studio::App;
use egui::{pos2, vec2};
use egui_kittest::{kittest::Queryable, Harness};

#[test]
fn the_tracks_with_a_recording_at_the_same_time_are_offered() {
    let mut app = App::demo(Shape::demo());
    let doc = app.session.document().clone();
    let guitar = doc.tracks.iter().find(|t| t.kind == TrackKind::Audio).expect("one");
    let was = guitar.audio_clips[0].clone();
    app.session.ids().observe(&doc);
    let (track, clip) = (app.session.ids().track(), app.session.ids().clip());
    app.session.edit(TrackCommand::Add { id: track, kind: TrackKind::Audio, name: "Lead".into() });
    app.session.edit(ClipCommand::AddAudio {
        track,
        clip,
        source: was.source.clone(),
        start: was.start,
        len: was.len,
        offset_samples: 0,
    });
    let mut h = Harness::builder()
        .with_size(vec2(1280.0, 900.0))
        .wgpu()
        .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
    h.run_steps(5);
    let at = pos2(330.0, 262.0);
    h.input_mut().events.push(egui::Event::PointerMoved(at));
    h.run_steps(2);
    for pressed in [true, false] {
        h.input_mut().events.push(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: Default::default(),
        });
        h.run_steps(2);
    }
    h.get_by_label_contains("Timing").click();
    h.run_steps(4);
    h.get_by_label_contains("Line Up With").click();
    h.run_steps(4);
    h.snapshot("line-up");
    h.get_by_label("Lead").click();
    h.run_steps(4);
    assert!(h.state().status.contains("with Lead"), "{}", h.state().status);
}
