//! **What the speech synth's window looks like**: saying something, singing,
//! and the voice.

use applause_studio_shared as _;

use std::sync::OnceLock;

use applause_model::ids::ProcessorId;
use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
use applause_session::speech::bands::voder;
use applause_session::speech::params::{own, param as p};
use applause_session::speech::{told, Phoneme, TOLD};
use applause_studio::faces::speech::Page;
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

/// A track with the synth on it and its window open, at a voice and a page.
fn window(theme: Theme, voice: &str, sings: bool, page: Page) -> Harness<'static, App> {
    let mut app = App::new();
    app.settings.theme = theme;
    app.dispatch(vec![Intent::act("track.add-midi")]);
    let track = app.session.document().tracks[0].id;
    let id = SYNTH;
    app.session.edit(PluginCommand::Insert {
        track,
        slot: PluginSlot::Instrument,
        id,
        plugin: PluginRef::Builtin(BuiltinId::Speech),
    });
    app.session.edit(PluginCommand::SetParam {
        track,
        slot: PluginSlot::Instrument,
        param: p::MODE,
        value: f64::from(u8::from(sings)),
    });
    app.editors.push(id);
    let mut h = Harness::builder()
        .with_size(egui::vec2(900.0, 720.0))
        .wgpu_setup(WgpuSetup::Existing(gpu()))
        .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
    app::setup(&h.ctx);
    h.run_steps(4);
    h.get_by_label("Which voice").click();
    h.run_steps(4);
    h.get_by_label(voice).scroll_to_me();
    h.run_steps(4);
    h.get_by_label(voice).click();
    h.run_steps(4);
    h.state_mut().faces.state(id).speech.page = page;
    // Out of the way of whatever would light up under it.
    h.event(egui::Event::PointerMoved(egui::pos2(895.0, 715.0)));
    h.run_steps(6);
    h
}

/// As if it had said so.
fn tell(h: &mut Harness<'static, App>, rows: Vec<[f32; TOLD]>) {
    let rows = rows.into_iter().flatten().collect();
    let told = &mut h.state_mut().faces.live(SYNTH).told;
    told.pretend(TOLD, rows);
    h.run_steps(2);
}

#[test]
fn a_phrase_being_said() {
    let mut h = window(Theme::Dark, "Man", false, Page::Words);
    let mut row = [0.0; TOLD];
    row[told::VOICES] = 1.0;
    row[told::SOUND] = Phoneme::AY.index() as f32;
    // The second sound of "I".
    (row[told::PLACE], row[told::HZ], row[told::KEY]) = (6.4, 118.0, 60.0);
    let mouth = [0.9, 690.0, 1250.0, 2500.0, 0.0, 0.05, 0.0, 0.85, 0.0];
    row[told::MOUTH..told::MOUTH + 9].copy_from_slice(&mouth);
    tell(&mut h, vec![row]);
    h.snapshot("speech-words-dark");
}

#[test]
fn a_song_going_by() {
    let mut h = window(Theme::Light, "Soprano", true, Page::Words);
    // "Sa-me-no": each a consonant and a vowel, higher every time.
    let sounds = [
        (
            Phoneme::S,
            30,
            [0.0, 320.0, 1500.0, 2500.0, 0.8, 0.0, 0.0, 0.2, 6000.0],
        ),
        (
            Phoneme::AA,
            80,
            [0.9, 800.0, 1250.0, 2700.0, 0.0, 0.05, 0.0, 0.9, 0.0],
        ),
        (
            Phoneme::M,
            20,
            [0.4, 280.0, 1000.0, 2400.0, 0.0, 0.0, 1.0, 0.0, 0.0],
        ),
        (
            Phoneme::EH,
            70,
            [0.9, 600.0, 2000.0, 2800.0, 0.0, 0.05, 0.1, 0.6, 0.0],
        ),
        (
            Phoneme::N,
            20,
            [0.4, 280.0, 1700.0, 2600.0, 0.0, 0.0, 1.0, 0.3, 0.0],
        ),
        (
            Phoneme::OW,
            70,
            [0.9, 520.0, 950.0, 2600.0, 0.0, 0.05, 0.1, 0.4, 0.0],
        ),
    ];
    let mut rows = vec![[0.0; TOLD]; 30];
    for (k, (what, long, mouth)) in sounds.into_iter().enumerate() {
        for i in 0..long {
            let mut row = [0.0; TOLD];
            row[told::VOICES] = 1.0;
            row[told::SOUND] = what.index() as f32;
            let shake = (i as f32 * 0.4).sin() * 0.02;
            row[told::HZ] = 330.0 * 1.12f32.powi(k as i32 / 2) * (1.0 + shake);
            row[told::MOUTH..told::MOUTH + 9].copy_from_slice(&mouth);
            rows.push(row);
        }
    }
    tell(&mut h, rows);
    h.snapshot("speech-sings-light");
}

#[test]
fn the_voice() {
    window(Theme::Dark, "Spelling toy", false, Page::Voice).snapshot("speech-voice-dark");
}

#[test]
fn ten_fingers_on_the_voder() {
    let mut h = window(Theme::Dark, "World's Fair", false, Page::Words);
    let track = h.state().session.document().tracks[0].id;
    h.state_mut().session.edit(PluginCommand::SetParam {
        track,
        slot: PluginSlot::Instrument,
        param: own(1, voder::HAND),
        value: 1.0,
    });
    let rows = (0..200).map(|k| {
        let mut row = [0.0; TOLD];
        row[told::VOICES] = 1.0;
        (row[told::SOUND], row[told::HZ]) = (0.0, 110.0 + 0.2 * k as f32);
        let second = if k < 90 { 1200.0 } else { 2350.0 };
        let mouth = [0.8, 575.0, second, 2500.0, 0.0, 0.0, 0.0, 0.7, 0.0];
        row[told::MOUTH..told::MOUTH + 9].copy_from_slice(&mouth);
        row[told::BANDS + 2] = 1.4;
        row[told::BANDS + 6] = 0.6;
        row
    });
    tell(&mut h, rows.collect());
    h.snapshot("speech-voder-dark");
}

#[test]
fn every_voice_in_its_family() {
    let mut h = window(Theme::Dark, "Girl group", true, Page::Voice);
    h.get_by_label("Which voice").click();
    h.run_steps(6);
    h.snapshot("speech-families-dark");
}
