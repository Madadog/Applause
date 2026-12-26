//! **What the speech synth's window costs the main thread**: a frame of the app
//! with it open, less the same frame with it shut, while it speaks, while it
//! sings, and while somebody types a long phrase. Tessellation included, the GPU
//! not.
//!
//! The numbers worth reading are an optimised build's:
//! `CARGO_PROFILE_TEST_OPT_LEVEL=3 cargo test -p applause-studio --test
//! speech_speed -- --nocapture`.

use applause_studio_shared as _;

/// The time this thread was given, which a busy machine does not stretch.
#[path = "../../dsp/tests/measure/clock.rs"]
mod clock;

use std::time::Duration;

use applause_model::ids::ProcessorId;
use applause_model::plugin::{BuiltinId, Patch, PluginCommand, PluginRef, PluginSlot};
use applause_session::speech::params::param as p;
use applause_session::speech::script::Script;
use applause_session::speech::{told, TOLD};
use applause_session::{Catalogue, Config, Session};
use applause_studio::faces::speech::Page;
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
            plugin: PluginRef::Builtin(BuiltinId::Speech),
        });
        let ctx = egui::Context::default();
        applause_studio::app::setup(&ctx);
        let time = 0.0;
        Self { app, ctx, time }
    }

    fn put(&mut self, params: Vec<(u32, f64)>, script: &Script) {
        let track = self.app.session.document().tracks[0].id;
        let state = Some(script.to_bytes().into());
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

/// What the synth says while it sings, going by.
fn row(k: usize) -> [f32; TOLD] {
    let mut row = [0.0; TOLD];
    row[told::VOICES] = 1.0;
    row[told::SOUND] = (k / 12 % 40) as f32;
    (row[told::PLACE], row[told::KEY]) = ((k % 20) as f32 * 0.5, 60.0);
    row[told::HZ] = 200.0 + (k as f32 * 0.3).sin() * 20.0;
    let f = 400.0 + 200.0 * (k as f32 * 0.05).sin();
    let mouth = [0.8, f, 3.0 * f, 2500.0, 0.1, 0.1, 0.1, 0.5, 5000.0];
    row[told::MOUTH..told::MOUTH + 9].copy_from_slice(&mouth);
    row
}

#[test]
fn speaking_singing_and_typing_fit_in_a_frame() {
    let mut rig = Rig::new();
    let nothing = |_: &mut Rig, _: usize| Duration::ZERO;
    let shut = rig.typical(nothing);
    println!("shut              {shut:8.2?}");
    rig.app.editors.push(ID);
    let mut worst = Duration::ZERO;
    for (name, sings, page) in [
        ("Words", 0.0, Page::Words),
        ("Voice", 0.0, Page::Voice),
        ("Words, sung", 1.0, Page::Words),
    ] {
        rig.app.faces.state(ID).speech.page = page;
        rig.put(vec![(p::MODE, sings)], &Script::default());
        let still = rig.typical(nothing).saturating_sub(shut);
        let moving = rig.typical(|rig, k| {
            let rows = (k..k + 320).flat_map(row).collect();
            rig.app.faces.live(ID).told.pretend(TOLD, rows);
            Duration::ZERO
        });
        let moving = moving.saturating_sub(shut);
        println!("{name:17} {still:8.2?} more, {moving:8.2?} while it sounds");
        rig.app.faces.live(ID).told.pretend(TOLD, Vec::new());
        worst = worst.max(still).max(moving);
    }
    let mut script = Script::default();
    script.phrases[0].text = "She had your dark suit in greasy wash water all year. ".repeat(6);
    let typed = rig.typical(|rig, k| {
        script.phrases[0].text.push((b'a' + (k % 26) as u8) as char);
        let t = clock::now();
        rig.put(vec![(p::MODE, 0.0)], &script);
        t.elapsed()
    });
    let typed = typed.saturating_sub(shut);
    println!("typing 70 words   {typed:8.2?} more");
    worst = worst.max(typed);
    // Loose: unoptimised, beside every other test there is.
    assert!(worst < Duration::from_millis(150), "{worst:?}");
}
