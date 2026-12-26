//! **The visualiser, with sound in it**: the app over a mix
//! ([`applause_studio::fixture::mix`]) and a device that is this file, so
//! what is drawn is what was played.

use applause_studio_shared as _;

use applause_model::ids::{ProcessorId, TrackId};
use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
use applause_model::routing::Route;
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::transport::TransportCommand;
use applause_model::TransientCommand;
use applause_session::{Player, Point};
use applause_studio::visualiser::{chain, parts, plot, Picture, Scene};
use applause_studio::{App, Intent};
use applause_time::MusicalTime;
use egui::Modifiers;
use egui_kittest::{kittest::Queryable, Harness};

const CHORDS: TrackId = TrackId(1);
const BASS: TrackId = TrackId(2);
const KEYS: TrackId = TrackId(6);

struct Rig {
    h: Harness<'static, App>,
    player: Player,
}

impl Rig {
    /// The mix with a device, and the visualiser open on it.
    fn new() -> Self {
        let mut app = App::mix();
        let cfg = *app.session.config();
        let (player, _) = app.session.open_device_by_hand(cfg);
        let h = Harness::builder()
            .with_size(egui::vec2(1280.0, 800.0))
            .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
        let mut rig = Self { h, player };
        // Every point read every frame, however slow the machine.
        rig.h.state_mut().visualiser.analyst.budget = std::time::Duration::from_secs(1);
        // A device has been calling for a while before anybody presses play.
        rig.run(0.05);
        rig.act("view.toggle-visualiser");
        rig
    }

    fn act(&mut self, id: &str) {
        self.h.state_mut().dispatch(vec![Intent::act(id)]);
        self.h.run_steps(2);
    }

    /// Let `seconds` go by: the device's callbacks, and a frame for each.
    fn run(&mut self, seconds: f32) {
        let mut out = [0.0f32; 1600];
        for _ in 0..(seconds * 60.0) as usize {
            self.player.play(&mut out, 2, 48_000.0);
            self.h.step();
        }
    }

    fn play(&mut self, seconds: f32) {
        self.h.state_mut().session.transport(TransientCommand::Play);
        self.run(seconds);
    }

    fn click(&mut self, label: &str) {
        self.h.get_by_label(label).click();
        self.h.run_steps(2);
    }

    /// The last `n` samples at `p`, as far as every point on screen has got.
    fn heard(&self, p: Point, n: usize) -> Vec<f32> {
        let app = self.h.state();
        let points = app.visualiser.points(app.session.document());
        let trails = &app.visualiser.trails;
        let (mut l, mut r) = (Vec::new(), Vec::new());
        let trail = trails.get(p).expect("not listened to");
        trail.window(trails.now(&points), n, &mut l, &mut r);
        l.extend(r);
        l
    }

    fn level(&self, p: Point) -> f32 {
        let read = self.h.state().visualiser.analyst.get(p);
        10.0 * read.expect("not read").level.power.max(1e-12).log10()
    }
}

#[test]
fn it_listens_only_while_it_is_open() {
    let mut rig = Rig::new();
    rig.play(0.5);
    // The sum and the five things that feed the master.
    assert_eq!(rig.h.state().session.probing().len(), 6);
    assert!(rig.level(Point::Master) > -60.0);
    rig.act("view.toggle-visualiser");
    assert!(rig.h.state().session.probing().is_empty());
    assert!(rig.h.state().visualiser.trails.is_empty());
}

#[test]
fn what_feeds_the_master_adds_up_to_it_sample_for_sample() {
    let mut rig = Rig::new();
    rig.play(1.0);
    let parts = parts(rig.h.state().session.document(), Route::Master);
    let names: Vec<&str> = parts.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["Bass", "Tune", "Drums", "Keys bus", "Reverb"]);
    let mut sum = vec![0.0f32; 8192];
    for p in &parts {
        for (s, x) in sum.iter_mut().zip(rig.heard(p.point, 4096)) {
            *s += x;
        }
    }
    let master = rig.heard(Point::Master, 4096);
    assert!(master.iter().any(|x| x.abs() > 0.01));
    for (a, b) in sum.iter().zip(&master) {
        assert!((a - b).abs() < 1e-5, "{a} {b}");
    }
}

/// The parts add up to what goes *into* the effects on the master, and its
/// chain has a card for each of them.
#[test]
fn effects_on_the_master_are_its_chain_and_not_in_its_sum() {
    let mut rig = Rig::new();
    let track = TrackId::MASTER;
    let (id, slot) = (ProcessorId(900), PluginSlot::Fx(0));
    let plugin = PluginRef::Builtin(BuiltinId::Gain);
    let session = &mut rig.h.state_mut().session;
    session.edit(PluginCommand::Insert {
        track,
        slot,
        id,
        plugin,
    });
    session.edit(PluginCommand::SetParam {
        track,
        slot,
        param: 0,
        value: -12.0,
    });
    rig.play(1.0);
    let into = Point::Arriving(track);
    let mut sum = vec![0.0f32; 8192];
    for p in parts(rig.h.state().session.document(), Route::Master) {
        for (s, x) in sum.iter_mut().zip(rig.heard(p.point, 4096)) {
            *s += x;
        }
    }
    let whole = rig.heard(into, 4096);
    assert!(whole.iter().any(|x| x.abs() > 0.01));
    for (a, b) in sum.iter().zip(&whole) {
        assert!((a - b).abs() < 1e-5, "{a} {b}");
    }

    let sel = &mut rig.h.state_mut().driver.edit.selection;
    sel.select_track(track);
    rig.act("visualiser.track");
    rig.run(1.0);
    for stage in ["Sum", "Gain", "Master fader"] {
        rig.h.get_by_label(&format!("Stage {stage}"));
    }
    let db = rig.level(Point::After(track, id)) - rig.level(into);
    assert!((db + 12.0).abs() < 0.2, "{db}");
}

#[test]
fn a_send_is_a_part_of_the_bus_it_goes_to() {
    let mut rig = Rig::new();
    let verb = TrackId(7);
    let view = &mut rig.h.state_mut().visualiser;
    view.look_at(Scene::Mix(Route::Track(verb)));
    rig.play(0.5);
    rig.h.get_by_label("Part Tune (send)");
    rig.h.get_by_label("Part Chords (send)");
    let send = Point::Send {
        from: CHORDS,
        to: verb,
    };
    assert!(rig.level(send) > -80.0);
}

#[test]
fn a_part_is_lit_with_a_click_and_its_chain_opened_from_its_row() {
    let mut rig = Rig::new();
    rig.play(0.3);
    rig.click("Part Bass");
    assert_eq!(rig.h.state().visualiser.lit, Some(Point::Output(BASS)));
    rig.click("Part Bass");
    assert_eq!(rig.h.state().visualiser.lit, None, "again is all of them");
    rig.click("Chain of Bass");
    let view = &rig.h.state().visualiser;
    assert_eq!(view.scene, Scene::Chain(Route::Track(BASS)));
    for stage in ["PolySynth", "Saturator", "Compressor", "Fader"] {
        rig.h.get_by_label(&format!("Stage {stage}"));
    }
    // And back to where it was going.
    rig.click("Mix");
    let view = &rig.h.state().visualiser;
    assert_eq!(view.scene, Scene::Mix(Route::Master));
}

#[test]
fn the_difference_a_plugin_makes_is_the_one_it_makes() {
    let mut rig = Rig::new();
    let view = &mut rig.h.state_mut().visualiser;
    view.look_at(Scene::Chain(Route::Track(CHORDS)));
    rig.play(0.3);
    rig.click("Stage EQ");
    rig.run(1.5);
    let app = rig.h.state();
    let stages = chain::stages(app.session.document(), Route::Track(CHORDS));
    let after = app.visualiser.after.unwrap();
    assert_eq!(after, stages[1].point);
    assert_eq!(chain::before(&stages, after), Some(stages[0].point));
    let analyst = &app.visualiser.analyst;
    let read = |p| analyst.spectrum(p).unwrap();
    let db = plot::difference(read(stages[0].point), read(after));
    let at = |hz: f32| db[analyst.scale().column(hz) as usize].unwrap();
    // The fixture's: −8 dB at 900 Hz, +6 at the top.
    assert!((at(900.0) + 8.0).abs() < 1.5, "{}", at(900.0));
    assert!(at(9_000.0) > 3.0, "{}", at(9_000.0));
}

#[test]
fn a_stage_is_compared_from_wherever_is_shift_clicked() {
    let mut rig = Rig::new();
    let view = &mut rig.h.state_mut().visualiser;
    view.look_at(Scene::Chain(Route::Track(CHORDS)));
    rig.play(0.3);
    rig.click("Stage Fader");
    assert_eq!(rig.h.state().visualiser.after, Some(Point::Output(CHORDS)));
    assert_eq!(rig.h.state().visualiser.against, None, "the one before it");
    rig.h
        .get_by_label("Stage PolySynth")
        .click_modifiers(Modifiers::SHIFT);
    rig.h.run_steps(2);
    let app = rig.h.state();
    let stages = chain::stages(app.session.document(), Route::Track(CHORDS));
    assert_eq!(app.visualiser.after, Some(Point::Output(CHORDS)));
    assert_eq!(app.visualiser.against, Some(stages[0].point));
}

#[test]
fn a_frozen_picture_stands_still_and_costs_nothing() {
    let mut rig = Rig::new();
    rig.play(0.5);
    rig.click("Freeze");
    let seen = |rig: &Rig| {
        let view = &rig.h.state().visualiser;
        (
            view.analyst.spectrum(Point::Master).unwrap().to_vec(),
            view.trails.now(&[Point::Master]),
        )
    };
    let before = seen(&rig);
    rig.run(0.5);
    assert!(rig.h.state().session.probing().is_empty());
    assert!(seen(&rig) == before);
    rig.click("Freeze");
    rig.run(0.5);
    assert!(seen(&rig) != before);
}

#[test]
fn a_held_picture_can_still_be_looked_at_another_way() {
    let mut rig = Rig::new();
    rig.h.state_mut().visualising.picture = Picture::Waves;
    rig.play(1.0);
    rig.click("Freeze");
    let read = |rig: &Rig| {
        let analyst = &rig.h.state().visualiser.analyst;
        analyst.spectrum(Point::Master).is_some()
    };
    assert!(!read(&rig), "nobody was looking at spectra");
    rig.click("Spectrum");
    assert!(read(&rig));
    // The spectrogram catches up on what went by before it was asked for, and
    // then there is nothing more to draw.
    rig.click("Spectrogram");
    assert!(rig.h.state().visualiser.moving());
    rig.run(0.5);
    assert!(!rig.h.state().visualiser.moving());
}

#[test]
fn every_picture_can_be_drawn_and_hovered_of_either_scene() {
    let mut rig = Rig::new();
    rig.play(0.5);
    for scene in [
        Scene::Mix(Route::Master),
        Scene::Mix(Route::Track(KEYS)),
        Scene::Chain(Route::Track(BASS)),
        Scene::Chain(Route::Master),
    ] {
        for picture in [Picture::Spectrum, Picture::Waves, Picture::Spectrogram] {
            let app = rig.h.state_mut();
            app.visualiser.look_at(scene);
            app.visualising.picture = picture;
            rig.run(0.1);
            // Across the window, whatever is there.
            for x in 0..12 {
                rig.h.hover_at(egui::pos2(230.0 + 75.0 * x as f32, 460.0));
                rig.run(0.02);
            }
        }
    }
    assert!(rig.h.state().session.probing().len() == 2);
}

#[test]
fn the_window_fits_where_there_is_no_room() {
    let mut rig = Rig::new();
    rig.h.set_size(egui::vec2(900.0, 600.0));
    rig.play(0.2);
    let inside = |rig: &Rig, label: &str| {
        let r = rig.h.get_by_label(label).rect();
        assert!(
            r.min.x >= 0.0 && r.max.x <= 900.0 && r.max.y <= 600.0,
            "{label}: {r:?}"
        );
    };
    inside(&rig, "Pop out");
    inside(&rig, "Part Reverb");
    rig.act("view.detach-visualiser");
    rig.h.set_size(egui::vec2(420.0, 300.0));
    rig.run(0.2);
    for picture in [Picture::Spectrum, Picture::Waves, Picture::Spectrogram] {
        rig.h.state_mut().visualising.picture = picture;
        rig.run(0.1);
    }
}

#[test]
fn what_was_heard_is_sampled_onto_a_muted_track_where_it_was() {
    let mut rig = Rig::new();
    rig.play(1.0);
    rig.click("Part Bass");
    rig.run(1.0);
    let before = rig.h.state().session.document().tracks.len();
    rig.act("visualiser.sample");
    let app = rig.h.state();
    let doc = app.session.document();
    assert_eq!(doc.tracks.len(), before + 1, "{}", app.status);
    let made = &doc.tracks[2];
    assert_eq!((made.name.as_str(), made.mute), ("Bass", true));
    let clip = &made.audio_clips[0];
    // Two seconds of it, from the top: four beats at 120.
    assert!(clip.start < MusicalTime(40), "{:?}", clip.start);
    assert!((clip.len.beats() - 4.0).abs() < 0.3, "{:?}", clip.len);
    assert!(app.status.contains("muted"), "{}", app.status);
    rig.act("edit.undo");
    assert_eq!(rig.h.state().session.document().tracks.len(), before);
}

#[test]
fn the_loop_is_rendered_and_sampled_with_nothing_playing() {
    let mut rig = Rig::new();
    let bar = MusicalTime::BEAT * 4;
    rig.h
        .state_mut()
        .session
        .edit_all(vec![TransportCommand::SetLoop {
            start: bar,
            end: bar * 3,
        }
        .into()]);
    rig.h
        .state_mut()
        .visualiser
        .light(Some(Point::Output(BASS)));
    rig.run(0.05);
    rig.click("Render loop");
    let view = &rig.h.state().visualiser;
    assert_eq!(view.rendered, Some((bar, bar * 3)));
    assert!(view.analyst.spectrum(Point::Master).is_some());
    assert!(rig.level(Point::Output(BASS)) > -60.0);
    assert!(rig.h.state().session.probing().is_empty());

    rig.act("visualiser.sample-loop");
    let made = &rig.h.state().session.document().tracks[2];
    let clip = &made.audio_clips[0];
    assert_eq!((clip.start, clip.len), (bar, bar * 2));

    // The button again is back to what is playing.
    rig.click("Render loop");
    rig.play(0.3);
    assert_eq!(rig.h.state().visualiser.rendered, None);
    assert!(!rig.h.state().session.probing().is_empty());
}

#[test]
fn nothing_heard_is_nothing_to_sample_and_it_says_so() {
    let mut rig = Rig::new();
    let before = rig.h.state().session.document().tracks.len();
    rig.act("visualiser.sample");
    assert_eq!(rig.h.state().session.document().tracks.len(), before);
    assert!(rig.h.state().status.contains("Nothing has been heard"));
    rig.act("visualiser.save");
    assert!(rig.h.state().files.is_none(), "asked where to put nothing");
}

#[test]
fn saving_writes_what_was_heard_when_it_was_asked_for() {
    let dir = std::env::temp_dir().join(format!("applause-visualiser-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("point.wav");
    let mut rig = Rig::new();
    rig.play(1.0);
    rig.act("visualiser.save");
    assert!(rig.h.state().files.is_some(), "a file is asked for");
    rig.run(1.0);
    let text = path.to_string_lossy().into_owned();
    let value = applause_edit::action::Value::Text(text);
    let save = Intent::Action("visualiser.save".into(), Some(value));
    rig.h.state_mut().dispatch(vec![save]);
    let len = std::fs::metadata(&path).unwrap().len() as f32;
    // A second of stereo floats, not the two that have gone by since.
    assert!((len / 8.0 / 48_000.0 - 1.0).abs() < 0.1, "{len}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn it_follows_the_project_in_front() {
    let mut rig = Rig::new();
    rig.play(0.3);
    rig.click("Chain of Bass");
    let first = rig.h.state().front();
    let second = rig.h.state_mut().new_tab();
    rig.run(0.1);
    let app = rig.h.state();
    assert!(app.session_of(first).unwrap().probing().is_empty());
    // The other project's, with ids of its own: not a chain of a track of the
    // first.
    assert_eq!(app.visualiser.scene, Scene::Mix(Route::Master));
    assert_eq!(app.session.probing(), [Point::Master]);
    rig.h.state_mut().switch_to(first);
    rig.play(0.5);
    let app = rig.h.state();
    assert!(app.session_of(second).unwrap().probing().is_empty());
    assert_eq!(app.visualiser.scene, Scene::Chain(Route::Track(BASS)));
    assert!(rig.level(Point::Output(BASS)) > -60.0);
}

#[test]
fn side_by_side_it_is_of_the_project_in_front() {
    let mut rig = Rig::new();
    let first = rig.h.state().front();
    let second = rig.h.state_mut().new_tab();
    rig.h.state_mut().switch_to(first);
    rig.h.state_mut().open_beside(second);
    rig.play(0.5);
    assert!(rig.h.state().split_view().is_some());
    // One window, with one list in it.
    rig.h.get_by_label("Part Bass");
    assert!(rig.level(Point::Master) > -60.0);
    let app = rig.h.state();
    assert!(app.session_of(second).unwrap().probing().is_empty());
}

#[test]
fn a_track_that_is_deleted_is_no_longer_looked_at() {
    let mut rig = Rig::new();
    rig.play(0.3);
    rig.click("Chain of Bass");
    rig.h
        .state_mut()
        .session
        .edit_all(vec![TrackCommand::Remove { id: BASS }.into()]);
    rig.run(0.1);
    let view = &rig.h.state().visualiser;
    assert_eq!(view.scene, Scene::Mix(Route::Master));
}

#[test]
fn a_new_track_is_heard_as_soon_as_it_is_there() {
    let mut rig = Rig::new();
    rig.play(0.3);
    let id = rig.h.state_mut().session.ids().track();
    rig.h.state_mut().session.edit_all(vec![TrackCommand::Add {
        id,
        kind: TrackKind::Audio,
        name: "Late".into(),
    }
    .into()]);
    rig.run(0.3);
    assert!(rig.h.state().session.probing().contains(&Point::Output(id)));
    let trail = rig.h.state().visualiser.trails.get(Point::Output(id));
    assert!(trail.unwrap().there());
}

#[test]
fn the_selected_tracks_chain_is_one_verb_away() {
    let mut rig = Rig::new();
    rig.act("view.toggle-visualiser");
    rig.h.state_mut().driver.edit.selection.select_track(KEYS);
    rig.act("visualiser.track");
    let app = rig.h.state();
    assert!(app.visualising.open);
    assert_eq!(app.visualiser.scene, Scene::Chain(Route::Track(KEYS)));
}
