//! **What the visualiser costs the main thread**, with eight and with forty
//! tracks playing into the master: a whole frame of the app with its window
//! open, less the same frame with it closed. Tessellation included, the GPU
//! not — see `tests/perf.rs`.
//!
//! The numbers worth reading are an optimised build's:
//! `CARGO_PROFILE_TEST_OPT_LEVEL=3 cargo test -p applause-studio --test
//! visualiser_speed -- --nocapture`.

use applause_studio_shared as _;

/// The time this thread was given, which a busy machine does not stretch.
#[path = "../../dsp/tests/measure/clock.rs"]
mod clock;

use std::time::Duration;

use applause_model::clip::{AudioSource, ClipCommand};
use applause_model::document::Command;
use applause_model::routing::Route;
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::TransientCommand;
use applause_session::{Catalogue, Config, Player, Session};
use applause_studio::visualiser::{Picture, Scene, Style};
use applause_studio::{App, Intent};
use applause_time::MusicalTime;
use egui::{pos2, vec2, Rect};

const FRAMES: usize = 20;

/// Different sounds among the tracks.
const TAKES: u64 = 4;

/// An app with `n` tracks of tones playing into the master, two seconds in.
struct Rig {
    app: App,
    player: Player,
    ctx: egui::Context,
    time: f64,
}

impl Rig {
    fn new(n: u64) -> Self {
        let mut session = Session::new(Config::default());
        session.set_catalogue(Catalogue::builtins_only());
        let rate = session.config().sample_rate;
        let mut ids = session.ids().clone();
        let mut cmds: Vec<Command> = Vec::new();
        for k in 0..n {
            let (track, clip) = (ids.track(), ids.clip());
            cmds.push(
                TrackCommand::Add {
                    id: track,
                    kind: TrackKind::Audio,
                    name: format!("Track {}", k + 1),
                }
                .into(),
            );
            cmds.push(
                ClipCommand::AddAudio {
                    track,
                    clip,
                    source: AudioSource::Take(k % TAKES),
                    start: MusicalTime::ZERO,
                    len: MusicalTime::BEAT * 24,
                    offset_samples: 0,
                }
                .into(),
            );
        }
        for k in 0..TAKES {
            // A buzz with partials all the way up, each at its own pitch.
            let hz = 55.0 * 2f32.powf(k as f32 / 3.0);
            let buzz = |i: usize| {
                let phase = (i as f32 / rate * hz).fract();
                (0.3 / n as f32) * (2.0 * phase - 1.0)
            };
            session.adopt_take(k, vec![(0..(rate * 12.0) as usize).map(buzz).collect()]);
        }
        *session.ids() = ids;
        session.edit_all(cmds);
        let cfg = *session.config();
        let (player, _) = session.open_device_by_hand(cfg);
        let mut app = App::with_session(session);
        app.mixer = false;
        let ctx = egui::Context::default();
        applause_studio::app::setup(&ctx);
        let mut rig = Self {
            app,
            player,
            ctx,
            time: 0.0,
        };
        rig.frame();
        rig.app.session.transport(TransientCommand::Play);
        rig
    }

    /// A sixtieth of a second: the device's callbacks, then a frame. How long
    /// the frame took, and how many shapes there were in it.
    fn frame(&mut self) -> (Duration, usize) {
        let mut out = [0.0f32; 1600];
        self.player.play(&mut out, 2, 48_000.0);
        self.time += 1.0 / 60.0;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1440.0, 900.0))),
            time: Some(self.time),
            ..Default::default()
        };
        let began = clock::now();
        let out = self.ctx.run_ui(input, |ui| self.app.frame(ui));
        let shapes = out.shapes.len();
        self.ctx.tessellate(out.shapes, out.pixels_per_point);
        (began.elapsed(), shapes)
    }

    /// The median frame, and the shapes in the last.
    fn frames(&mut self) -> (Duration, usize) {
        let mut took = Vec::new();
        let mut shapes = 0;
        for _ in 0..FRAMES {
            let (t, n) = self.frame();
            took.push(t);
            shapes = n;
        }
        took.sort();
        (took[FRAMES / 2], shapes)
    }
}

#[test]
fn a_big_mix_is_drawn_in_a_frame() {
    for n in [8, 40] {
        let mut rig = Rig::new(n);
        let (closed, bare) = rig.frames();
        rig.app
            .dispatch(vec![Intent::act("view.toggle-visualiser")]);
        println!("{n} tracks, closed: {closed:?}, {bare} shapes");
        for (name, picture, style, scene) in [
            ("shares", Picture::Spectrum, Style::Shares, None),
            ("curves", Picture::Spectrum, Style::Curves, None),
            ("waves", Picture::Waves, Style::Shares, None),
            ("spectrogram", Picture::Spectrogram, Style::Shares, None),
            ("chain", Picture::Spectrum, Style::Shares, Some(())),
        ] {
            rig.app.visualising.picture = picture;
            rig.app.visualising.style = style;
            let first = rig.app.session.document().tracks[0].id;
            rig.app.visualiser.look_at(match scene {
                Some(()) => Scene::Chain(Route::Track(first)),
                None => Scene::Mix(Route::Master),
            });
            let (open, all) = rig.frames();
            let (cost, shapes) = (open.saturating_sub(closed), all - bare);
            println!("{n} tracks, {name}: {cost:?} more, {shapes} shapes more");
            // Loosely, since this is a debug build on a busy machine: an
            // optimised one is some fifteen times quicker.
            assert!(cost < Duration::from_millis(60), "{name}: {cost:?}");
            // One mesh, one line or so a track, and its row in the list.
            assert!(shapes < 350 + 12 * n as usize, "{name}: {shapes} shapes");
        }
        assert_eq!(rig.app.visualiser.trails.missed(), None);

        // Closed again, it is as if it had never been open.
        rig.app
            .dispatch(vec![Intent::act("view.toggle-visualiser")]);
        rig.frame();
        assert!(rig.app.session.probing().is_empty());
        let (_, after) = rig.frames();
        assert!(after <= bare + 20, "{after} shapes, {bare} before");
    }
}
