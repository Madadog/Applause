//! **What the strings' window looks like**: a guitar, a fiddle and a piano in
//! the middle of something, every page once, and the light theme.

use applause_studio_shared as _;

use std::sync::OnceLock;

use applause_model::ids::ProcessorId;
use applause_model::plugin::{BuiltinId, Patch, PluginCommand, PluginRef, PluginSlot};
use applause_session::strings::instruments::Instrument;
use applause_session::strings::TOLD;
use applause_studio::faces::strings::Page;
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

/// A string that sounds: which, open and as it sounds, how loud, where it is
/// played, how fast the bow goes, and whether it only rings along. If there are
/// several players the next string is the next one's.
type One = (f32, f32, f32, f32, f32, f32, bool);

fn window(theme: Theme, name: &str, page: Page, on: &[One]) -> Harness<'static, App> {
    window_set(theme, name, &[], page, on)
}

/// The same, with some of it set to something else than the instrument has.
fn window_set(
    theme: Theme,
    name: &str,
    more: &[(u32, f32)],
    page: Page,
    on: &[One],
) -> Harness<'static, App> {
    let mut app = App::new();
    app.settings.theme = theme;
    app.dispatch(vec![Intent::act("track.add-midi")]);
    let track = app.session.document().tracks[0].id;
    app.session.edit(PluginCommand::Insert {
        track,
        slot: PluginSlot::Instrument,
        id: ID,
        plugin: PluginRef::Builtin(BuiltinId::Strings),
    });
    let mut params = Instrument::named(name).unwrap().params();
    params.extend_from_slice(more);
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
    faces.state(ID).strings.page = page;
    // The way of playing comes first, and then every string that sounds.
    let mut rows = vec![0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    let several = page == Page::Players;
    for (who, (n, open, pitch, loud, place, bow, along)) in on.iter().enumerate() {
        let along = f32::from(u8::from(*along));
        let who = if several { who as f32 } else { 0.0 };
        rows.extend([1.0, *n, *open, *pitch, *loud, *place, *bow, along, who]);
    }
    faces.live(ID).told.pretend(TOLD, rows);
    // Out of the way of whatever would light up under it.
    h.event(egui::Event::PointerMoved(egui::pos2(895.0, 875.0)));
    h.run_steps(6);
    h
}

/// An open E, as it has rung for a while.
const CHORD: &[One] = &[
    (0.0, 40.0, 40.0, 0.50, 0.17, 0.0, false),
    (1.0, 45.0, 47.0, 0.35, 0.17, 0.0, false),
    (2.0, 50.0, 52.0, 0.30, 0.17, 0.0, false),
    (3.0, 55.0, 56.0, 0.12, 0.17, 0.0, false),
    (4.0, 59.0, 59.0, 0.05, 0.17, 0.0, false),
    (5.0, 64.0, 64.0, 0.02, 0.17, 0.0, true),
];

#[test]
fn a_chord_on_a_guitar_in_the_dark() {
    window(Theme::Dark, "Nylon Guitar", Page::Play, CHORD).snapshot("strings-guitar-dark");
}

#[test]
fn a_chord_on_an_electric_guitar_in_the_light() {
    window(Theme::Light, "Electric, Both", Page::Play, CHORD).snapshot("strings-electric-light");
}

#[test]
fn a_bowed_note_on_a_violin() {
    let on = [
        (1.0, 62.0, 67.0, 0.6, 0.11, 0.3, false),
        (2.0, 69.0, 69.0, 0.01, 0.11, 0.0, true),
    ];
    window(Theme::Dark, "Violin", Page::Play, &on).snapshot("strings-violin-dark");
}

#[test]
fn a_chord_on_a_piano() {
    let key = |k: f32, loud: f32, along| (k, k, k, loud, 0.12, 0.0, along);
    let on = [
        key(36.0, 0.5, false),
        key(43.0, 0.4, false),
        key(52.0, 0.4, false),
        key(60.0, 0.3, false),
        key(48.0, 0.03, true),
        key(72.0, 0.02, true),
    ];
    window(Theme::Dark, "Grand Piano", Page::Play, &on).snapshot("strings-piano-dark");
}

#[test]
fn the_page_of_the_strings() {
    window(Theme::Dark, "Sitar", Page::Strings, &[]).snapshot("strings-strings-dark");
}

#[test]
fn the_page_of_the_hands() {
    window(Theme::Dark, "Violin", Page::Hands, &[]).snapshot("strings-hands-dark");
}

#[test]
fn the_page_of_the_players() {
    let one = |loud: f32| (1.0, 62.0, 67.0, loud, 0.11, 0.3, false);
    let on = [0.6, 0.4, 0.3, 0.2, 0.1, 0.05, 0.02, 0.01].map(one);
    let page = Page::Players;
    window(Theme::Dark, "String Orchestra", page, &on).snapshot("strings-players-dark");
}

#[test]
fn the_page_of_the_body() {
    window(Theme::Dark, "Electric, Both", Page::Body, &[]).snapshot("strings-body-dark");
}

#[test]
fn the_page_of_the_amplifier() {
    window(Theme::Dark, "Death, Chainsaw", Page::Amp, &[]).snapshot("strings-amp-dark");
}

#[test]
fn the_page_for_riffs_and_leads() {
    window(Theme::Dark, "Harmony Leads, A Minor", Page::Riffs, &[]).snapshot("strings-riffs-dark");
}

#[test]
fn the_page_of_the_hand_that_strums() {
    use applause_session::strings::params::param as p;
    let set = [(p::HAND, 2.0), (p::HAND_PATTERN, 4.0)];
    window_set(Theme::Dark, "Steel Guitar", &set, Page::Strum, &[]).snapshot("strings-strum-dark");
}

#[test]
fn the_keys_that_are_strokes() {
    use applause_session::strings::params::param as p;
    let set = [(p::HAND, 3.0)];
    window_set(Theme::Light, "Ukulele", &set, Page::Strum, &[]).snapshot("strings-strum-keys-light");
}

#[test]
fn every_instrument_in_its_family() {
    let mut h = window(Theme::Dark, "Thrash, Two Takes", Page::Amp, &[]);
    h.get_by_label("Which instrument").click();
    h.run_steps(6);
    h.snapshot("strings-families-dark");
}
