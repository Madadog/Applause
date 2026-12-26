//! **What the chip synth's window costs the main thread**: a frame of the app
//! with each page open, less the same frame with the window shut, and a frame
//! of drawing a wave, which plays the note again for its picture and puts the
//! drawing in the project. Tessellation included, the GPU not.
//!
//! The numbers worth reading are an optimised build's:
//! `CARGO_PROFILE_TEST_OPT_LEVEL=3 cargo test -p applause-studio --test
//! chips_speed -- --nocapture`.

use applause_studio_shared as _;

/// The time this thread was given, which a busy machine does not stretch.
#[path = "../../dsp/tests/measure/clock.rs"]
mod clock;

use std::time::Duration;

use applause_model::ids::ProcessorId;
use applause_model::plugin::{BuiltinId, Patch, PluginCommand, PluginRef, PluginSlot};
use applause_session::retro::draw::{Drawing, Tool};
use applause_session::retro::presets::Sound;
use applause_session::{Catalogue, Config, Session};
use applause_studio::faces::retro::Page;
use applause_studio::{App, Intent};
use egui::{pos2, vec2, Rect};

const ID: ProcessorId = ProcessorId(900);

struct Rig {
    app: App,
    ctx: egui::Context,
    time: f64,
}

impl Rig {
    fn new() -> Self {
        let mut session = Session::new(Config::default());
        session.set_catalogue(Catalogue::builtins_only());
        let mut app = App::with_session(session);
        app.dispatch(vec![Intent::act("track.add-midi")]);
        let track = app.session.document().tracks[0].id;
        app.session.edit(PluginCommand::Insert {
            track,
            slot: PluginSlot::Instrument,
            id: ID,
            plugin: PluginRef::Builtin(BuiltinId::Retro),
        });
        let ctx = egui::Context::default();
        applause_studio::app::setup(&ctx);
        let time = 0.0;
        Self { app, ctx, time }
    }

    fn put(&mut self, params: Vec<(u32, f64)>, drawing: &Drawing) {
        let track = self.app.session.document().tracks[0].id;
        let state = Some(drawing.to_bytes().into());
        let cmd = PluginCommand::SetPatch {
            track,
            slot: PluginSlot::Instrument,
            patch: Patch {
                params,
                state,
                ..Patch::default()
            },
        };
        self.app.dispatch(vec![Intent::Command(vec![cmd.into()])]);
    }

    fn frame(&mut self) -> Duration {
        self.time += 1.0 / 60.0;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1600.0, 1000.0))),
            time: Some(self.time),
            ..Default::default()
        };
        let t = clock::now();
        let app = &mut self.app;
        let out = self.ctx.run_ui(input, |ui| app.frame(ui));
        let shapes = self.ctx.tessellate(out.shapes, out.pixels_per_point);
        std::hint::black_box(shapes);
        t.elapsed()
    }

    /// The middle one of a good many, once things have settled.
    fn typical(&mut self, mut before: impl FnMut(&mut Self, usize) -> Duration) -> Duration {
        for _ in 0..4 {
            self.frame();
        }
        let mut all: Vec<Duration> = (0..21).map(|k| before(self, k) + self.frame()).collect();
        all.sort();
        all[all.len() / 2]
    }
}

#[test]
fn a_page_and_a_stroke_fit_in_a_frame() {
    let mut rig = Rig::new();
    let nothing = |_: &mut Rig, _: usize| Duration::ZERO;
    let shut = rig.typical(nothing);
    println!("shut              {shut:8.2?}");
    rig.app.editors.push(ID);
    let mut worst = Duration::ZERO;
    for page in [Page::Sound, Page::Waves, Page::Sequences, Page::Chip] {
        rig.app.faces.state(ID).retro.page = page;
        let open = rig.typical(nothing).saturating_sub(shut);
        println!("{page:17?} {open:8.2?} more");
        worst = worst.max(open);
    }
    // The dearest thing a hand can do: a sound of many voices on the first
    // page, changed on every frame.
    for name in ["Game Boy wave bass", "SID pulse pad", "Wide saws"] {
        let s = Sound::named(name).unwrap();
        let params: Vec<(u32, f64)> = s
            .params()
            .iter()
            .map(|(i, v)| (*i, f64::from(*v)))
            .collect();
        let mut drawing = s.drawing();
        rig.app.faces.state(ID).retro.page = Page::Sound;
        let stroke = rig.typical(|rig, k| {
            Tool::Random.on_wave(&mut drawing.waves[0], k as u32);
            let t = clock::now();
            rig.put(params.clone(), &drawing);
            t.elapsed()
        });
        let stroke = stroke.saturating_sub(shut);
        println!("{name:17} {stroke:8.2?} more, changing every frame");
        worst = worst.max(stroke);
    }
    // Loose: unoptimised, beside every other test there is.
    assert!(worst < Duration::from_millis(150), "{worst:?}");
}
