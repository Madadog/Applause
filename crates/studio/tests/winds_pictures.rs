//! **What the winds' window looks like**: tubes of every kind in the middle of
//! something, every page once, and the light theme.

use applause_studio_shared as _;

use std::sync::OnceLock;

use applause_model::ids::ProcessorId;
use applause_model::plugin::{BuiltinId, Patch, PluginCommand, PluginRef, PluginSlot};
use applause_session::winds::instruments::Instrument;
use applause_session::winds::TOLD;
use applause_studio::faces::winds::Page;
use applause_studio::theme::Theme;
use applause_studio::{app, App, Intent};
use eframe::egui_wgpu::{
    RenderState, RendererOptions, WgpuConfiguration, WgpuSetup, WgpuSetupExisting,
};
use egui_kittest::kittest::Queryable as _;
use egui_kittest::Harness;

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

const ID: ProcessorId = ProcessorId(900);

/// Somebody who plays: the pitch, how loud and how hard, and which partial it
/// is of a tube of what pitch. The next one is the next player's.
type One = (f32, f32, f32, f32, f32);

fn window(theme: Theme, name: &str, page: Page, on: &[One]) -> Harness<'static, App> {
    let mut app = App::new();
    app.settings.theme = theme;
    app.dispatch(vec![Intent::act("track.add-midi")]);
    let track = app.session.document().tracks[0].id;
    app.session.edit(PluginCommand::Insert {
        track,
        slot: PluginSlot::Instrument,
        id: ID,
        plugin: PluginRef::Builtin(BuiltinId::Winds),
    });
    let params = Instrument::named(name).unwrap().params();
    app.session.edit(PluginCommand::SetPatch {
        track,
        slot: PluginSlot::Instrument,
        patch: Patch {
            params: params.into_iter().map(|(i, v)| (i, v.into())).collect(),
            ..Patch::default()
        },
    });
    app.editors.push(ID);
    let mut h = Harness::builder()
        .with_size(egui::vec2(900.0, 880.0))
        .wgpu_setup(WgpuSetup::Existing(gpu()))
        .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
    app::setup(&h.ctx);
    h.run_steps(4);
    let faces = &mut h.state_mut().faces;
    faces.state(ID).winds.page = page;
    // The way of playing comes first, and then everybody who plays.
    let mut rows = vec![0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    for (who, (pitch, loud, hard, partial, tube)) in on.iter().enumerate() {
        rows.extend([
            1.0, who as f32, *pitch, *loud, 0.9, *hard, *partial, *tube, 0.3,
        ]);
    }
    faces.live(ID).told.pretend(TOLD, rows);
    // Out of the way of whatever would light up under it.
    h.event(egui::Event::PointerMoved(egui::pos2(895.0, 875.0)));
    h.run_steps(8);
    h
}

#[test]
fn a_flute_in_the_dark() {
    let on = [(79.0, 0.4, 0.4, 2.0, 67.0)];
    window(Theme::Dark, "Flute", Page::Play, &on).snapshot("winds-flute-dark");
}

#[test]
fn a_clarinet_over_its_break_in_the_light() {
    let on = [(74.0, 0.5, 0.6, 3.0, 55.0)];
    window(Theme::Light, "Clarinet", Page::Play, &on).snapshot("winds-clarinet-light");
}

#[test]
fn a_saxophone_low_down() {
    let on = [(53.0, 0.6, 0.8, 1.0, 53.0)];
    window(Theme::Dark, "Tenor Saxophone", Page::Play, &on).snapshot("winds-saxophone-dark");
}

#[test]
fn a_trumpet_with_a_hand_over_its_bell() {
    let on = [(67.0, 0.6, 0.8, 4.0, 43.0)];
    window(Theme::Dark, "Trumpet, Wah", Page::Play, &on).snapshot("winds-trumpet-dark");
}

#[test]
fn a_trombone_with_its_slide_out() {
    let on = [(50.0, 0.7, 0.9, 3.0, 31.0)];
    window(Theme::Dark, "Trombone", Page::Play, &on).snapshot("winds-trombone-dark");
}

#[test]
fn a_whole_band_where_there_is_one() {
    let one = |n: usize, loud: f32| (50.0 + 3.0 * n as f32, loud, 0.5, 2.0, 40.0);
    let loud = [0.6, 0.4, 0.3, 0.2, 0.1, 0.05, 0.02, 0.01];
    let on: Vec<One> = loud
        .into_iter()
        .enumerate()
        .map(|(n, l)| one(n, l))
        .collect();
    window(Theme::Dark, "Wind Band", Page::Play, &on).snapshot("winds-band-dark");
}

#[test]
fn the_page_of_the_mouth() {
    window(Theme::Dark, "Oboe", Page::Mouth, &[]).snapshot("winds-mouth-dark");
}

#[test]
fn the_page_of_the_tube() {
    window(Theme::Dark, "Trumpet, Wah", Page::Tube, &[]).snapshot("winds-tube-dark");
}

#[test]
fn the_page_of_the_hands() {
    window(Theme::Dark, "Alto Saxophone", Page::Hands, &[]).snapshot("winds-hands-dark");
}

#[test]
fn the_page_of_the_players() {
    window(Theme::Light, "Brass Quintet", Page::Players, &[]).snapshot("winds-players-light");
}

#[test]
fn the_page_of_the_room() {
    window(Theme::Dark, "Pan Pipes", Page::Room, &[]).snapshot("winds-room-dark");
}

#[test]
fn every_instrument_in_its_family() {
    let mut h = window(Theme::Dark, "Ocarina", Page::Play, &[]);
    h.get_by_label("Which instrument").click();
    h.run_steps(6);
    h.snapshot("winds-families-dark");
}
