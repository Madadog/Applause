//! **Two recordings crossfaded, on the timeline.**

use applause_studio_shared as _;

use applause_model::clip::ClipCommand;
use applause_studio::fixture::Shape;
use applause_studio::{App, Intent};
use applause_time::MusicalTime;
use egui_kittest::Harness;

#[test]
fn a_crossfade_shows_both_of_its_curves() {
    let app = App::demo(Shape::demo());
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .wgpu()
        .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
    applause_studio::app::setup(&h.ctx);
    let doc = h.state().session.document();
    let t = doc.tracks.iter().find(|t| t.audio_clips.len() > 1).unwrap();
    let mut clips: Vec<_> = t.audio_clips.iter().cloned().collect();
    clips.sort_by_key(|c| c.start);
    let (track, a, b) = (t.id, clips[0].clone(), clips[1].clone());
    let start = a.start + a.len - MusicalTime::BEAT;
    let clip = b.id;
    let app = h.state_mut();
    app.session.edit(ClipCommand::Move { track, clip, start });
    app.driver.edit.selection.add_clip(track, a.id);
    app.driver.edit.selection.add_clip(track, b.id);
    app.dispatch(vec![Intent::act("clip.crossfade-selected")]);
    h.run_steps(4);
    let doc = h.state().session.document();
    let now = doc.track(track).unwrap();
    let faded = |c: &&applause_model::clip::AudioClip| c.fade_in == MusicalTime::BEAT;
    assert_eq!(now.audio_clips.iter().filter(faded).count(), 1);
    h.snapshot("crossfade");
}
