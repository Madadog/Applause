//! **An app nobody is using asks for nothing**, and still notices what comes
//! from outside.
//!
//! An open soundcard, an armed track or a knob bound to a fader draws nothing by
//! itself: the event loop looks for what comes from them, and has a picture
//! drawn when there is something in it.

use applause_studio_shared as _;

use std::time::Duration;

use applause_model::automation::AutomationTarget;
use applause_model::learn::LearnCommand;
use applause_model::track::TrackCommand;
use applause_model::transport::TransientCommand;
use applause_session::{Audition, Player, RawMidi};
use applause_studio::fixture::Shape;
use applause_studio::{app, App};
use egui::{pos2, vec2, Context, Event, FullOutput, Pos2, RawInput, Rect, ViewportId};

struct Screen {
    ctx: Context,
    app: App,
    time: f64,
    player: Option<Player>,
}

impl Screen {
    /// The demo, with the mixer shown and an event loop that looks out for it.
    fn new() -> Self {
        let mut app = App::demo(Shape::demo());
        app.watched = true;
        app.mixer = true;
        let ctx = Context::default();
        app::setup(&ctx);
        Screen {
            ctx,
            app,
            time: 0.0,
            player: None,
        }
    }

    fn device(&mut self) {
        let cfg = *self.app.session.config();
        self.player = Some(self.app.session.open_device_by_hand(cfg).0);
        self.hear(20);
    }

    /// As many callbacks of the device, if there is one.
    fn hear(&mut self, blocks: usize) {
        let mut out = vec![0.0f32; 512];
        for _ in 0..blocks {
            if let Some(player) = &mut self.player {
                player.play(&mut out, 2, 48_000.0);
            }
        }
    }

    fn frame(&mut self, events: Vec<Event>) -> FullOutput {
        self.time += 1.0 / 60.0;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0))),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let app = &mut self.app;
        self.ctx.run_ui(input, |ui| app.frame(ui))
    }

    /// What the event loop asks when no frame is due.
    fn stirs(&mut self) -> bool {
        self.time += 1.0 / 60.0;
        self.app.stirring(self.time)
    }

    /// How long the app would leave its window alone, once it has drawn as long
    /// as it wanted to, or for ten seconds.
    fn rests(&mut self) -> Duration {
        let mut wait = Duration::ZERO;
        for _ in 0..600 {
            self.hear(3);
            wait = self.frame(Vec::new()).viewport_output[&ViewportId::ROOT].repaint_delay;
            if wait > Duration::from_millis(50) {
                break;
            }
        }
        wait
    }
}

#[test]
fn an_app_nobody_touches_draws_nothing() {
    let mut s = Screen::new();
    assert_eq!(s.rests(), Duration::MAX, "with no device");
    s.device();
    assert_eq!(s.rests(), Duration::MAX, "nor with one");
    assert!(s.app.watches() && !s.stirs());

    // Where nobody looks out for it, as in a script, frames have to.
    s.app.watched = false;
    assert!(s.rests() < Duration::from_millis(200));
}

#[test]
fn a_note_played_with_the_transport_stopped_moves_the_meters() {
    let mut s = Screen::new();
    s.device();
    s.rests();
    let synth = { s.app.session.document().tracks.iter() }
        .find(|t| t.instrument.is_some())
        .expect("the demo has an instrument")
        .id;
    for (mixer, visualiser) in [(true, false), (false, true)] {
        s.app.mixer = mixer;
        s.app.visualising.open = visualiser;
        s.rests();
        s.app.session.audition(Some(Audition {
            track: synth,
            pitch: 60,
            velocity: 1.0,
            channel: 0,
        }));
        s.hear(40);
        assert!(s.stirs(), "mixer {mixer}");
        s.frame(Vec::new());
        if mixer {
            assert!(s.app.wants_frames(), "until they have fallen again");
        }
        s.app.session.audition(None);
        s.hear(2000);
        // What was left to take, and then the fall.
        s.stirs();
        s.rests();
        assert!(!s.stirs(), "and then it is over, mixer {mixer}");
        assert_eq!(s.rests(), Duration::MAX, "mixer {mixer}");
    }
}

#[test]
fn the_window_of_an_instrument_hears_it_when_nothing_else_does() {
    let mut s = Screen::new();
    s.app.mixer = false;
    s.device();
    let doc = s.app.session.document();
    let (track, instrument) = { doc.tracks.iter() }
        .find_map(|t| Some((t.id, t.instrument.as_ref()?.id)))
        .expect("the demo has an instrument");
    // Not in the mix: the meters of that have nothing to show.
    s.app.session.edit(TrackCommand::SetMute {
        id: track,
        mute: true,
    });
    s.app.open_editor(instrument);
    assert_eq!(s.rests(), Duration::MAX);
    assert!(s.app.watches() && !s.stirs());

    s.app.session.audition(Some(Audition {
        track,
        pitch: 60,
        velocity: 1.0,
        channel: 0,
    }));
    let stirred = (0..20).any(|_| {
        s.hear(3);
        s.stirs()
    });
    assert!(stirred);
}

/// Whoever listens says so as it is drawn, and looking between two frames is not
/// a frame in which it has gone.
#[test]
fn a_look_between_frames_takes_no_picture_its_sound_away() {
    let mut s = Screen::new();
    s.device();
    let (track, effects) = { s.app.session.document().tracks.iter() }
        .find(|t| t.instrument.is_some() && !t.fx.is_empty())
        .map(|t| (t.id, t.fx.iter().map(|i| i.id).collect::<Vec<_>>()))
        .expect("the demo has an instrument with effects");
    for effect in effects {
        s.app.open_editor(effect);
    }
    s.rests();
    s.app.session.audition(Some(Audition {
        track,
        pitch: 60,
        velocity: 1.0,
        channel: 0,
    }));
    for _ in 0..3 {
        s.hear(3);
        s.frame(Vec::new());
    }
    assert!(s.app.faces.moving(), "an effect's picture follows the note");
    for _ in 0..5 {
        s.hear(3);
        assert!(s.stirs());
    }
    assert!(s.app.faces.moving(), "and still does");
}

#[test]
fn a_knob_bound_to_a_fader_is_noticed_and_let_go_of() {
    let mut s = Screen::new();
    // The meters are not what notices it.
    s.app.mixer = false;
    s.device();
    let track = s.app.session.document().tracks[0].id;
    s.app.session.edit(LearnCommand::SetCcBinding {
        cc: 7,
        track,
        target: AutomationTarget::TrackGain,
        min: -60.0,
        max: 12.0,
    });
    let turn = |s: &mut Screen, value: u8| {
        s.app.session.write_midi(RawMidi {
            frame: 0,
            data: [0xB0, 7, value],
            len: 3,
        });
    };
    turn(&mut s, 10);
    s.hear(4);
    s.rests();
    let gain = |s: &Screen| s.app.session.document().tracks[0].gain_db;
    let before = gain(&s);
    assert!(s.app.watches() && !s.stirs());

    turn(&mut s, 100);
    s.hear(4);
    assert!(s.stirs());
    s.frame(Vec::new());
    assert!(gain(&s) > before + 20.0, "{} from {before}", gain(&s));
    assert!(s.app.wants_frames(), "the hand may still be on it");
    assert_eq!(s.rests(), Duration::MAX);
}

/// What a frame costs with the pointer moving over nothing, when one has to be
/// drawn for some other reason: what it costs with the pointer still.
#[test]
fn a_pointer_over_nothing_adds_nothing_to_a_frame() {
    let mut s = Screen::new();
    s.app.session.transport(TransientCommand::Stop);
    s.rests();
    let size = |out: FullOutput, ctx: &Context| {
        let shapes = out.shapes.len();
        let meshes = ctx.tessellate(out.shapes, 1.0);
        let vertices = meshes
            .iter()
            .map(|m| match &m.primitive {
                egui::epaint::Primitive::Mesh(m) => m.vertices.len(),
                egui::epaint::Primitive::Callback(_) => 0,
            })
            .sum::<usize>();
        (shapes, vertices)
    };
    s.frame(vec![Event::PointerMoved(pos2(900.0, 380.0))]);
    s.rests();
    let out = s.frame(Vec::new());
    let still = size(out, &s.ctx);
    for step in 1..=20 {
        let at = pos2(900.0 + step as f32, 380.0);
        let out = s.frame(vec![Event::PointerMoved(at)]);
        assert_eq!(size(out, &s.ctx), still, "at {at}");
    }
}
