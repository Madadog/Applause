//! **Several things listening at once**, with sound in them: the visualiser and
//! the processors' windows share the one ear the session has
//! ([`applause_studio::ears`]), and neither takes the other's points away.

use applause_studio_shared as _;

use applause_model::ids::{ProcessorId, TrackId};
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::TransientCommand;
use applause_session::{Player, Point, MAX_PROBES};
use applause_studio::ears::sides;
use applause_studio::{App, Intent};
use egui_kittest::{kittest::Queryable, Harness};

struct Rig {
    h: Harness<'static, App>,
    player: Player,
}

impl Rig {
    fn new() -> Self {
        let mut app = App::mix();
        let cfg = *app.session.config();
        let (player, _) = app.session.open_device_by_hand(cfg);
        let h = Harness::builder()
            .with_size(egui::vec2(1280.0, 800.0))
            .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
        let mut rig = Self { h, player };
        rig.h.state_mut().visualiser.analyst.budget = std::time::Duration::from_secs(1);
        rig.run(0.05);
        rig
    }

    fn act(&mut self, id: &str) {
        self.h.state_mut().dispatch(vec![Intent::act(id)]);
        self.h.run_steps(2);
    }

    fn run(&mut self, seconds: f32) {
        let mut out = [0.0f32; 1600];
        for _ in 0..(seconds * 60.0) as usize {
            self.player.play(&mut out, 2, 48_000.0);
            self.h.step();
        }
    }

    /// The first effect there is, and its track.
    fn effect(&self) -> (TrackId, ProcessorId) {
        let doc = self.h.state().session.document();
        let found = doc
            .tracks
            .iter()
            .find_map(|t| Some((t.id, t.fx.first()?.id)));
        found.expect("the mix has an effect on it")
    }

    fn probing(&self) -> Vec<Point> {
        self.h.state().session.probing().to_vec()
    }

    fn level(&self, p: Point) -> Option<f32> {
        let read = self.h.state().visualiser.analyst.get(p)?;
        Some(10.0 * read.level.power.max(1e-12).log10())
    }
}

#[test]
fn the_visualiser_and_a_processors_window_listen_side_by_side() {
    let (feeds, both) = (6, 8);
    for window_first in [true, false] {
        let mut rig = Rig::new();
        let (_, fx) = rig.effect();
        let window = sides(rig.h.state().session.document(), fx);
        assert_eq!(window.len(), 2);
        rig.act("view.toggle-visualiser");
        rig.h.state_mut().open_editor(fx);
        rig.h.state_mut().session.transport(TransientCommand::Play);
        rig.run(0.5);
        assert_eq!(rig.probing().len(), both, "{:?}", rig.probing());
        assert!(rig.level(Point::Master).unwrap() > -60.0);

        if window_first {
            // The window goes, and the visualiser hears what it did.
            rig.h.state_mut().editors.clear();
            let before = rig.h.state().visualiser.trails.now(&[Point::Master]);
            rig.run(0.3);
            assert_eq!(rig.probing().len(), feeds);
            assert!(window.iter().all(|p| !rig.probing().contains(p)));
            let app = rig.h.state();
            assert!(app.visualiser.trails.now(&[Point::Master]) > before);
            assert!(app.visualiser.trails.missed().is_none(), "with no hole");
            rig.act("view.toggle-visualiser");
        } else {
            // And the other way about: the visualiser must not say
            // "listen to nothing" on its way out.
            rig.act("view.toggle-visualiser");
            rig.run(0.1);
            assert_eq!(rig.probing(), window);
            rig.h.state_mut().editors.clear();
        }
        rig.run(0.05);
        assert!(rig.probing().is_empty(), "nobody is listening");
    }
}

#[test]
fn a_held_picture_stays_as_it_was_while_a_window_goes_on_listening() {
    let mut rig = Rig::new();
    let (track, fx) = rig.effect();
    rig.act("view.toggle-visualiser");
    // The same point in both.
    let chain =
        applause_studio::visualiser::Scene::Chain(applause_model::routing::Route::Track(track));
    rig.h.state_mut().visualiser.look_at(chain);
    rig.h.state_mut().open_editor(fx);
    rig.h.state_mut().session.transport(TransientCommand::Play);
    rig.run(0.5);
    rig.act("visualiser.freeze");
    let after = Point::After(track, fx);
    let now = |rig: &Rig| rig.h.state().visualiser.trails.now(&[after]);
    let held = now(&rig);
    rig.run(0.3);
    assert_eq!(now(&rig), held);
    let window = sides(rig.h.state().session.document(), fx);
    assert_eq!(rig.probing(), window, "only the window listens");
}

#[test]
fn what_there_is_no_room_to_hear_says_so_and_is_not_drawn_as_silence() {
    let mut rig = Rig::new();
    let (_, fx) = rig.effect();
    let more: Vec<_> = (0..MAX_PROBES)
        .map(|k| {
            let id = rig.h.state_mut().session.ids().track();
            let name = format!("Extra {k}");
            let kind = TrackKind::Audio;
            TrackCommand::Add { id, kind, name }.into()
        })
        .collect();
    rig.h.state_mut().session.edit_all(more);
    rig.act("view.toggle-visualiser");
    rig.h.state_mut().open_editor(fx);
    rig.run(0.1);
    assert_eq!(rig.probing().len(), MAX_PROBES);
    let app = rig.h.state();
    let window = sides(app.session.document(), fx);
    assert!(window.iter().all(|p| !app.ears.deaf(*p)));
    let last = app.session.document().tracks.last().unwrap().id;
    assert!(app.visualiser.deaf(Point::Output(last)));
    assert!(!app.visualiser.deaf(Point::Master));
    // Looked at on its own it matters most, and is heard.
    rig.h.state_mut().visualiser.lit = Some(Point::Output(last));
    rig.run(0.1);
    assert!(!rig.h.state().visualiser.deaf(Point::Output(last)));
    rig.h.get_by_label("Part Sum");
}

#[test]
fn the_sides_of_a_processor_are_the_stage_before_it_and_itself() {
    let app = App::mix();
    let doc = app.session.document();
    for t in &doc.tracks {
        let made = t.instrument.as_ref().map(|i| i.id);
        if let Some(i) = made {
            assert_eq!(sides(doc, i), [Point::After(t.id, i)]);
        }
        let mut before = made.map_or(Point::Input(t.id), |i| Point::After(t.id, i));
        for f in &t.fx {
            let after = Point::After(t.id, f.id);
            assert_eq!(sides(doc, f.id), [before, after]);
            before = after;
        }
    }
    assert!(sides(doc, ProcessorId(9_999_999)).is_empty());
}
