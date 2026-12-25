//! **What the chip synth's window looks like**: every page in one theme, and
//! the first in another.

use applause_studio_shared as _;

use std::sync::OnceLock;

use applause_model::ids::ProcessorId;
use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
use applause_studio::faces::retro::Page;
use applause_studio::theme::Theme;
use applause_studio::{app, App, Intent};
use eframe::egui_wgpu::{
    RenderState, RendererOptions, WgpuConfiguration, WgpuSetup, WgpuSetupExisting,
};
use egui_kittest::{kittest::Queryable, Harness};

/// One device for every harness here: see `gpu` in `tests/snapshot.rs`.
fn gpu() -> WgpuSetupExisting {
    static GPU: OnceLock<WgpuSetupExisting> = OnceLock::new();
    GPU.get_or_init(|| {
        let mut setup = egui_kittest::wgpu::default_wgpu_setup();
        if let WgpuSetup::CreateNew(new) = &mut setup {
            let backends = &mut new.instance_descriptor.backends;
            backends.remove(eframe::wgpu::Backends::GL);
        }
        let instance = pollster::block_on(setup.new_instance());
        let cfg = WgpuConfiguration {
            wgpu_setup: setup,
            ..Default::default()
        };
        let options = RendererOptions::PREDICTABLE;
        let state = pollster::block_on(RenderState::create(&cfg, &instance, None, options));
        let state = state.expect("something to draw the snapshots with");
        WgpuSetupExisting {
            instance,
            adapter: state.adapter,
            device: state.device,
            queue: state.queue,
        }
    })
    .clone()
}

const SYNTH: ProcessorId = ProcessorId(900);

/// A track with the synth on it and its window open, at a sound and a page.
fn window(theme: Theme, sound: &str, page: Page) -> Harness<'static, App> {
    let mut app = App::new();
    app.settings.theme = theme;
    app.dispatch(vec![Intent::act("track.add-midi")]);
    let track = app.session.document().tracks[0].id;
    let id = SYNTH;
    app.session.edit(PluginCommand::Insert {
        track,
        slot: PluginSlot::Instrument,
        id,
        plugin: PluginRef::Builtin(BuiltinId::Retro),
    });
    app.editors.push(id);
    let mut h = Harness::builder()
        .with_size(egui::vec2(900.0, 720.0))
        .wgpu_setup(WgpuSetup::Existing(gpu()))
        .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
    app::setup(&h.ctx);
    h.run_steps(4);
    h.get_by_label("Which sound").click();
    h.run_steps(4);
    h.get_by_label(sound).scroll_to_me();
    h.run_steps(4);
    h.get_by_label(sound).click();
    h.run_steps(4);
    h.state_mut().faces.state(id).retro.page = page;
    // Out of the way of whatever would light up under it.
    h.event(egui::Event::PointerMoved(egui::pos2(895.0, 715.0)));
    h.run_steps(6);
    h
}

#[test]
fn the_first_page_in_the_dark() {
    window(Theme::Dark, "NES echo lead", Page::Sound).snapshot("chips-sound-dark");
}

#[test]
fn the_first_page_in_the_light() {
    window(Theme::Light, "SID filter bass", Page::Sound).snapshot("chips-sound-light");
}

#[test]
fn the_waves() {
    window(Theme::Dark, "Paula wave sequence", Page::Waves).snapshot("chips-waves-dark");
}

#[test]
fn the_waves_in_the_light() {
    window(Theme::Light, "Game Boy wave bass", Page::Waves).snapshot("chips-waves-light");
}

#[test]
fn the_sequences() {
    let mut h = window(Theme::Dark, "NES snare", Page::Sequences);
    // Four steps into the volume.
    let told = vec![4.0, 1.0, -1.0, -1.0, 1.0, 1.0, -1.0];
    h.state_mut().faces.live(SYNTH).told.pretend(7, told);
    h.run_steps(2);
    h.snapshot("chips-sequences-dark");
}

#[test]
fn the_chip() {
    window(Theme::Dark, "Game Boy 7-bit noise", Page::Chip).snapshot("chips-chip-dark");
}
