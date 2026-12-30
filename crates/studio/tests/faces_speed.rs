//! **What a face costs the main thread**: a whole frame of the app with one
//! open and sound running through it, less the same frame with none.
//! Tessellation included, the GPU not — see `tests/perf.rs`.
//!
//! The numbers worth reading are an optimised build's:
//! `CARGO_PROFILE_TEST_OPT_LEVEL=3 cargo test -p applause-studio --test
//! faces_speed -- --nocapture`.

use applause_studio_shared as _;

use std::time::Duration;

#[path = "../../dsp/tests/measure/clock.rs"]
mod clock;

use applause_model::ids::{ProcessorId, TrackId};
use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
use applause_model::TransientCommand;
use applause_session::{Player, PluginKind};
use applause_studio::App;
use egui::{pos2, vec2, Rect};

const FRAMES: usize = 40;

struct Rig {
    app: App,
    player: Player,
    ctx: egui::Context,
    time: f64,
}

impl Rig {
    fn new() -> Self {
        let mut app = App::mix();
        app.mixer = false;
        let cfg = *app.session.config();
        let (player, _) = app.session.open_device_by_hand(cfg);
        let ctx = egui::Context::default();
        applause_studio::app::setup(&ctx);
        Self {
            app,
            player,
            ctx,
            time: 0.0,
        }
    }

    fn insert(&mut self, plugin: BuiltinId) -> ProcessorId {
        let track = TrackId(1);
        let id = self.app.session.ids().processor();
        let slot = match plugin.kind() == PluginKind::Instrument {
            true => PluginSlot::Instrument,
            false => PluginSlot::Fx(0),
        };
        let plugin = PluginRef::Builtin(plugin);
        self.app.session.edit_all([PluginCommand::Insert {
            track,
            slot,
            id,
            plugin,
        }
        .into()]);
        id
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

    /// The quickest frame, and the shapes in the last.
    fn frames(&mut self) -> (Duration, usize) {
        let (mut least, mut shapes) = (Duration::MAX, 0);
        for _ in 0..FRAMES {
            let (t, n) = self.frame();
            least = least.min(t);
            shapes = n;
        }
        (least, shapes)
    }
}

#[test]
fn every_face_is_drawn_in_a_fraction_of_a_frame() {
    // The first of them twice, and the second time counts: until the heap has
    // been large for a while it hands its pages back after every frame, and
    // getting them again is 0.4 ms that is no face's.
    let first = BuiltinId::ALL[0];
    for plugin in std::iter::once(first).chain(BuiltinId::ALL) {
        let mut rig = Rig::new();
        let id = rig.insert(plugin);
        rig.app.session.transport(TransientCommand::Play);
        let mut shapes = 0;
        let (cost, most) = clock::over(Duration::from_millis(14), || {
            rig.app.editors.retain(|_| false);
            rig.frames();
            let (closed, bare) = rig.frames();
            rig.app.editors.push(id);
            rig.app.settings.faces.show_sliders(plugin, true);
            rig.frames();
            let (sliders, rows) = rig.frames();
            rig.app.settings.faces.show_sliders(plugin, false);
            rig.frames();
            let (open, all) = rig.frames();
            shapes = all - bare;
            println!(
                "{plugin:?}: {:?} and {shapes} shapes more than none; as sliders {:?} and {}",
                open.saturating_sub(closed),
                sliders.saturating_sub(closed),
                rows - bare
            );
            (closed, open)
        });
        // The dearest of them, the strings', is 7.6 ms in a build as `cargo
        // test` makes one, on the machine this was written on: under twice
        // that. The frame is timed in what this thread was given and the
        // limit is as much longer as the machine is slow just now
        // (`dsp/tests/measure/clock.rs`), so a busy machine is not a slow face.
        // It is the frame that is guarded: a face whose own drawing took
        // twice as long was 9.9 ms here and not 7.6, for most of what an open
        // editor costs is its window and the shapes' triangles.
        assert!(cost < most, "{plugin:?}: {cost:?} of {most:?}");
        assert!(shapes < 700, "{plugin:?}: {shapes}");
    }
}
