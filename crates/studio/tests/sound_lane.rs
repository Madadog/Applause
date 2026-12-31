//! **The Follow a Sound window** ([`applause_studio::sound_lane`]): it listens by
//! itself, shows what would be written, and Write puts just that on the lane.

use applause_studio_shared as _;

use applause_model::automation::AutomationTarget;
use applause_model::ids::TrackId;
use applause_model::transport::{TransientCommand, TransportCommand};
use applause_studio::fixture::Shape;
use applause_studio::sound_lane::Part;
use applause_studio::{App, Intent};
use applause_time::MusicalTime;
use egui::vec2;
use egui_kittest::{kittest::Queryable, Harness};

type Rig = Harness<'static, App>;

fn app() -> Rig {
    let mut app = App::demo(Shape::demo());
    app.mixer = false;
    let mut h = Harness::builder()
        .with_size(vec2(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
    h.run();
    h
}

/// Go on until it has listened.
fn listened(h: &mut Rig) {
    let from = std::time::Instant::now();
    let takes = h.state().sound_lane.heard.clone();
    while h.state().sound_lane.heard == takes || h.state().session.hearing().is_some() {
        assert!(from.elapsed().as_secs() < 60, "it never listened");
        std::thread::sleep(std::time::Duration::from_millis(10));
        h.step();
    }
    // And has drawn it.
    while h.query_by_label_contains(" points").is_none() {
        assert!(from.elapsed().as_secs() < 60, "it was never drawn");
        std::thread::sleep(std::time::Duration::from_millis(5));
        h.step();
    }
    h.step();
}

fn press(h: &mut Rig, label: &str) {
    h.get_by_label(label).click();
    h.step();
    h.step();
}

fn track(h: &Rig, name: &str) -> TrackId {
    let doc = h.state().session.document();
    let t = doc.tracks.iter().find(|t| t.name == name);
    t.unwrap_or_else(|| panic!("no {name} among {:?}", doc.tracks.iter().map(|t| &t.name).collect::<Vec<_>>())).id
}

#[test]
fn a_fader_goes_down_where_another_track_is_loud_in_one_step_that_can_be_undone() {
    let mut h = app();
    let (keys, guitar) = (track(&h, "Keys 1"), track(&h, "Gtr 2"));
    h.state_mut()
        .dispatch(vec![Intent::Follow(guitar, AutomationTarget::TrackGain)]);
    h.step();
    h.state_mut().sound_lane.from = Some(keys);
    listened(&mut h);
    let was = h.state().session.document().clone();
    let heard = h.state().sound_lane.heard.clone().unwrap();
    h.get_by_label_contains(" points");
    h.snapshot("follow-a-sound");
    press(&mut h, "Write");
    let lane = |h: &Rig| {
        let doc = h.state().session.document();
        doc.track(guitar).unwrap().lanes.iter().find(|l| l.target == AutomationTarget::TrackGain).unwrap().clone()
    };
    let points = lane(&h).curve.points().to_vec();
    assert!(points.len() > 10, "{}", points.len());
    let lowest = points.iter().map(|p| p.value).fold(f64::MAX, f64::min);
    let highest = points.iter().map(|p| p.value).fold(f64::MIN, f64::max);
    assert!(highest - lowest > 8.0, "{lowest} to {highest}");
    // What was heard is as good as it was: it is neither said to be old nor
    // listened to again, though the lane ends a tick after the song.
    for _ in 0..5 {
        h.step();
    }
    assert!(h.state().session.hearing().is_none());
    let is = h.state().sound_lane.heard.clone().unwrap();
    assert!(std::sync::Arc::ptr_eq(&heard, &is));
    assert!(h.query_by_label_contains("changed since").is_none());
    h.state_mut().dispatch(vec![Intent::act("edit.undo")]);
    h.step();
    assert_eq!(h.state().session.document().tracks, was.tracks);
}

#[test]
fn it_waits_for_the_song_to_stop_and_only_does_the_part_that_was_chosen() {
    let mut h = app();
    let guitar = track(&h, "Gtr 2");
    let (from, until) = (MusicalTime::BEAT * 4, MusicalTime::BEAT * 12);
    h.state_mut().session.edit(TransportCommand::SetLoop {
        start: from,
        end: until,
    });
    h.state_mut().dispatch(vec![
        Intent::Live(TransientCommand::Play),
        Intent::Follow(guitar, AutomationTarget::TrackPan),
    ]);
    for _ in 0..5 {
        h.step();
    }
    assert_eq!(h.state().sound_lane.part, Part::Loop);
    assert!(h.state().session.hearing().is_none());
    press(&mut h, "Stop and Listen");
    listened(&mut h);
    press(&mut h, "Write");
    let doc = h.state().session.document();
    let points = doc.track(guitar).unwrap().lanes.iter().find(|l| l.target == AutomationTarget::TrackPan);
    let points = points.unwrap().curve.points().to_vec();
    assert!(points.first().unwrap().at.0 >= from.0 - 1);
    assert!(points.last().unwrap().at.0 <= until.0 + 1);
    // What is done to the song now makes what was heard old.
    h.state_mut().dispatch(vec![Intent::act("track.add-midi")]);
    h.step();
    h.get_by_label_contains("changed since");
}
