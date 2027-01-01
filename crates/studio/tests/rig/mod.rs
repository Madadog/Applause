//! **A processor with the mix going through it and its window open**, to take a
//! picture of: what `faces_pictures.rs` and `instruments_pictures.rs` share.

#![allow(dead_code)]

use applause_model::ids::{ProcessorId, TrackId};
use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
use applause_model::TransientCommand;
use applause_session::Player;
use applause_studio::theme::Theme;
use applause_studio::{app, faces, App};
use egui_kittest::Harness;

pub const CHORDS: TrackId = TrackId(1);
pub const BASS: TrackId = TrackId(2);
pub const TUNE: TrackId = TrackId(3);
pub const DRUMS: TrackId = TrackId(5);

pub struct Rig {
    pub h: Harness<'static, App>,
    player: Player,
    pub processor: ProcessorId,
}

impl Rig {
    /// The mix with `id` at the end of `track`'s chain, set like this, and its
    /// window open.
    pub fn new(track: TrackId, id: BuiltinId, sets: &[(u32, f32)], theme: Theme) -> Self {
        Self::of(App::mix(), track, None, id, sets, theme)
    }

    /// The same in a song that is not the mix.
    pub fn within(song: App, track: TrackId, id: BuiltinId, sets: &[(u32, f32)], theme: Theme) -> Self {
        Self::of(song, track, None, id, sets, theme)
    }

    /// The mix with `id` playing the notes of `track`.
    pub fn playing(track: TrackId, id: BuiltinId, sets: &[(u32, f32)], theme: Theme) -> Self {
        let slot = Some(PluginSlot::Instrument);
        Self::of(App::mix(), track, slot, id, sets, theme)
    }

    fn of(
        mut a: App,
        track: TrackId,
        slot: Option<PluginSlot>,
        id: BuiltinId,
        sets: &[(u32, f32)],
        theme: Theme,
    ) -> Self {
        a.settings.theme = theme;
        a.mixer = false;
        let processor = a.session.ids().processor();
        let last = PluginSlot::Fx(a.session.document().track(track).unwrap().fx.len());
        let slot = slot.unwrap_or(last);
        let mut cmds = vec![PluginCommand::Insert {
            track,
            slot,
            id: processor,
            plugin: PluginRef::Builtin(id),
        }
        .into()];
        cmds.extend(sets.iter().map(|&(param, value)| {
            PluginCommand::SetParam {
                track,
                slot,
                param,
                value: value.into(),
            }
            .into()
        }));
        a.session.edit_all(cmds);
        a.editors.push(processor);
        let cfg = *a.session.config();
        let (player, _) = a.session.open_device_by_hand(cfg);
        let h = Harness::builder()
            .with_size(egui::vec2(1100.0, 760.0))
            .wgpu()
            .build_ui_state(draw, a);
        app::setup(&h.ctx);
        let mut rig = Self {
            h,
            player,
            processor,
        };
        rig.run(0.05);
        rig
    }

    pub fn run(&mut self, seconds: f32) {
        let mut out = [0.0f32; 1600];
        for _ in 0..(seconds * 60.0) as usize {
            self.player.play(&mut out, 2, 48_000.0);
            self.h.step();
        }
    }

    pub fn play(&mut self, seconds: f32) {
        self.h.state_mut().session.transport(TransientCommand::Play);
        // Drawn now and then on the way, and every frame at the end.
        const END: f32 = 0.3;
        let mut out = [0.0f32; 1600];
        for k in 0..((seconds - END) * 60.0) as usize {
            self.player.play(&mut out, 2, 48_000.0);
            if k % 4 == 0 {
                self.h.step();
            }
        }
        self.run(END);
    }

    /// Let another track work it.
    pub fn key(&mut self, source: TrackId) {
        let session = &mut self.h.state_mut().session;
        let (track, slot) = applause_studio::inspector::site(session.document(), self.processor)
            .expect("it is in the project");
        let key = PluginCommand::SetSidechain {
            track,
            slot,
            source,
        };
        session.edit_all([key.into()]);
    }

    /// Only the face: what is round it is somebody else's picture. The screen
    /// is made as small as the face, and the window is drawn shifted under it.
    pub fn picture(&mut self) {
        let rect = faces::place(&self.h.ctx, self.processor).expect("no face was drawn");
        let size = rect.expand(MARGIN).size() + egui::vec2(0.0, ROOM);
        self.h.set_size(size.round());
        self.run(0.07);
    }
}

const MARGIN: f32 = 5.0;
/// Left under the face, so that what is over it in the window has somewhere to
/// be: nothing outside the screen is drawn, shifted or not.
const ROOM: f32 = 110.0;

/// The app, with the open face in the corner when there is only room for it.
fn draw(ui: &mut egui::Ui, app: &mut App) {
    app.frame(ui);
    let ctx = ui.ctx().clone();
    let Some(face) = faces::place(&ctx, app.editors[0]) else {
        return;
    };
    let screen = ctx.content_rect();
    if screen.width() > face.width() + 4.0 * MARGIN {
        return;
    }
    let by = egui::Vec2::splat(MARGIN) - face.min.to_vec2();
    let windows: Vec<_> = ctx.memory(|m| m.layer_ids().collect());
    for layer in windows {
        if layer.order == egui::Order::Middle {
            ctx.set_transform_layer(layer, egui::emath::TSTransform::from_translation(by));
        }
    }
    let mut under = screen;
    under.min.y = MARGIN + face.height() + 3.0;
    let over = egui::LayerId::new(egui::Order::Foreground, egui::Id::new("under"));
    let fill = ctx.global_style().visuals.window_fill;
    ctx.layer_painter(over).rect_filled(under, 0.0, fill);
}
