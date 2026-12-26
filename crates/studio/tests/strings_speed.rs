//! **What the strings' window costs the main thread**: a frame of the app with
//! it open, less the same frame with it shut, at rest and with as much swinging
//! as there ever is. Tessellation included, the GPU not.
//!
//! `cargo test -p applause-studio --test strings_speed -- --nocapture`, and
//! with `CARGO_PROFILE_TEST_OPT_LEVEL=3` for an optimised build's numbers.

use applause_studio_shared as _;

/// The time this thread was given, which a busy machine does not stretch.
#[path = "../../dsp/tests/measure/clock.rs"]
mod clock;

use std::time::Duration;

use applause_model::ids::ProcessorId;
use applause_model::plugin::{BuiltinId, Patch, PluginCommand, PluginRef, PluginSlot};
use applause_session::strings::instruments::Instrument;
use applause_session::strings::TOLD;
use applause_session::{Catalogue, Config, Session};
use applause_studio::faces::strings::Page;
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
            plugin: PluginRef::Builtin(BuiltinId::Strings),
        });
        let ctx = egui::Context::default();
        applause_studio::app::setup(&ctx);
        Self {
            app,
            ctx,
            time: 0.0,
        }
    }

    fn put(&mut self, name: &str) {
        let track = self.app.session.document().tracks[0].id;
        let sets = Instrument::named(name).unwrap().params();
        self.app.session.edit(PluginCommand::SetPatch {
            track,
            slot: PluginSlot::Instrument,
            patch: Patch {
                params: sets.into_iter().map(|(i, v)| (i, v.into())).collect(),
                ..Patch::default()
            },
        });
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
    fn typical(&mut self) -> Duration {
        for _ in 0..4 {
            self.frame();
        }
        let mut all: Vec<Duration> = (0..31).map(|_| self.frame()).collect();
        all.sort();
        all[all.len() / 2]
    }
}

#[test]
fn every_page_and_every_string_swinging_fit_in_a_frame() {
    let mut rig = Rig::new();
    let shut = rig.typical();
    println!("shut                    {shut:8.2?}");
    rig.app.editors.push(ID);
    let mut worst = Duration::ZERO;
    for page in [
        Page::Play,
        Page::Strings,
        Page::Hands,
        Page::Strum,
        Page::Players,
        Page::Body,
    ] {
        rig.app.faces.state(ID).strings.page = page;
        let open = rig.typical().saturating_sub(shut);
        println!("{page:23?} {open:8.2?} more");
        worst = worst.max(open);
    }
    rig.app.faces.state(ID).strings.page = Page::Play;
    for (name, low, step, along) in [
        ("Nylon Guitar", 0.0, 1.0, 6),
        ("Sitar", 0.0, 1.0, 4),
        ("Grand Piano", 30.0, 3.0, 24),
    ] {
        rig.put(name);
        let mut rows = vec![0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
        for n in 0..24 {
            let n = match n < along {
                true => low + step * n as f32,
                false => 128.0 + (n - along) as f32,
            };
            let open = if low > 0.0 { n } else { 45.0 };
            rows.extend([1.0, n, open, open + 2.0, 0.5, 0.15, 0.0, 0.0, 0.0]);
        }
        rig.app.faces.live(ID).told.pretend(TOLD, rows);
        let all = rig.typical().saturating_sub(shut);
        println!("{name:23} {all:8.2?} more, everything swinging");
        worst = worst.max(all);
    }
    // Everybody in an orchestra with every string, on either page.
    rig.put("String Orchestra");
    let mut rows = vec![0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    for n in 0..56 {
        let (who, n) = ((n / 4) as f32, (n % 4) as f32);
        rows.extend([
            1.0,
            n,
            55.0 + 7.0 * n,
            60.0 + 7.0 * n,
            0.5,
            0.1,
            0.2,
            0.0,
            who,
        ]);
    }
    for page in [Page::Play, Page::Players] {
        rig.app.faces.state(ID).strings.page = page;
        rig.app.faces.live(ID).told.pretend(TOLD, rows.clone());
        let all = rig.typical().saturating_sub(shut);
        println!("an orchestra, {page:9?} {all:8.2?} more");
        worst = worst.max(all);
    }
    // Loose: unoptimised, beside every other test there is.
    assert!(worst < Duration::from_millis(150), "{worst:?}");
}
