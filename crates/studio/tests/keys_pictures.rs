//! **What the keyboards' windows look like**: the electric piano with a chord
//! in it, the organ with its rotary turning, and the other page of both.

use applause_studio_shared as _;

use std::sync::OnceLock;

use applause_model::ids::ProcessorId;
use applause_model::plugin::{BuiltinId, Patch, PluginCommand, PluginRef, PluginSlot};
use applause_session::keys::{electric, organ};
use applause_session::shelf;
use applause_studio::theme::Theme;
use applause_studio::{app, faces, App, Intent};
use eframe::egui_wgpu::{
    RenderState, RendererOptions, WgpuConfiguration, WgpuSetup, WgpuSetupExisting,
};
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

/// The window of one of them, with one of its sounds and what it says about
/// itself.
fn window(
    theme: Theme,
    id: BuiltinId,
    name: &str,
    page: impl Fn(&mut faces::State),
    row: Vec<f32>,
) -> Harness<'static, App> {
    let mut app = App::new();
    app.settings.theme = theme;
    app.dispatch(vec![Intent::act("track.add-midi")]);
    let track = app.session.document().tracks[0].id;
    app.session.edit(PluginCommand::Insert {
        track,
        slot: PluginSlot::Instrument,
        id: ID,
        plugin: PluginRef::Builtin(id),
    });
    let preset = shelf::presets(id).iter().find(|p| p.name == name);
    let sets = preset.unwrap_or_else(|| panic!("no {name}")).sets.iter();
    app.session.edit(PluginCommand::SetPatch {
        track,
        slot: PluginSlot::Instrument,
        patch: Patch {
            params: sets.map(|&(i, v)| (i, v.into())).collect(),
            ..Patch::default()
        },
    });
    app.editors.push(ID);
    let mut h = Harness::builder()
        .with_size(egui::vec2(900.0, 640.0))
        .wgpu_setup(WgpuSetup::Existing(gpu()))
        .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
    app::setup(&h.ctx);
    h.run_steps(4);
    let faces = &mut h.state_mut().faces;
    page(faces.state(ID));
    let width = row.len();
    faces.live(ID).told.pretend(width, row);
    // Out of the way of whatever would light up under it.
    h.event(egui::Event::PointerMoved(egui::pos2(895.0, 635.0)));
    h.run_steps(8);
    h
}

/// What the piano says with these keys ringing so far, the last of them first.
fn rings(keys: &[(f32, f32)], pieces: f32) -> Vec<f32> {
    use electric::watch as w;
    let mut row = vec![0.0; w::WIDTH];
    row[w::COUNT] = keys.len() as f32;
    (row[w::LEFT], row[w::RIGHT]) = (1.3, 0.55);
    if let Some(&(key, swing)) = keys.first() {
        row[w::KEY] = key;
        row[w::SWING] = swing;
        row[w::PIECES] = pieces;
        row[w::HARD] = 0.7;
        row[w::FREE] = 1.0;
    }
    for (k, &(key, swing)) in keys.iter().enumerate() {
        row[w::KEYS + 2 * k] = key;
        row[w::KEYS + 2 * k + 1] = swing;
    }
    row
}

fn turns(speed: f32) -> Vec<f32> {
    use organ::watch as w;
    let mut row = vec![0.0; w::WIDTH];
    (row[w::HORN], row[w::DRUM]) = (0.09, 0.7);
    (row[w::HORN_SPEED], row[w::DRUM_SPEED]) = (6.7 * speed, 5.7 * speed);
    (row[w::CHARGE], row[w::PEAK], row[w::SOUNDS]) = (0.7, 0.3, 1.0);
    row
}

/// Keys that ring, and how far each swings.
const CHORD: [(f32, f32); 5] = [
    (52.0, 0.9),
    (59.0, 0.4),
    (64.0, 0.3),
    (67.0, 0.22),
    (36.0, 0.05),
];

fn piano(theme: Theme, name: &str, page: faces::electric::Page) -> Harness<'static, App> {
    let turn = |s: &mut faces::State| s.electric.page = page;
    let row = rings(&CHORD, 0.05);
    window(theme, BuiltinId::ElectricPiano, name, turn, row)
}

fn organ(theme: Theme, name: &str, speed: f32, page: faces::organ::Page) -> Harness<'static, App> {
    let turn = |s: &mut faces::State| s.organ.page = page;
    window(theme, BuiltinId::Organ, name, turn, turns(speed))
}

#[test]
fn a_tine_and_its_pickup() {
    let page = faces::electric::Page::Piano;
    piano(Theme::Dark, "Barking tines", page).snapshot("keys-tine-dark");
}

#[test]
fn a_reed_in_its_slot() {
    let page = faces::electric::Page::Through;
    piano(Theme::Light, "Shaking reeds", page).snapshot("keys-reed-light");
}

#[test]
fn the_drawbars_and_the_rotary() {
    let page = faces::organ::Page::Organ;
    let name = "Trio, with a left hand and feet";
    organ(Theme::Dark, name, 1.0, page).snapshot("keys-organ-dark");
}

#[test]
fn what_turns() {
    let page = faces::organ::Page::Rotary;
    organ(Theme::Light, "Bright trio", 0.12, page).snapshot("keys-rotary-light");
}
