//! **The spectral synth's window, with a hand on the mouse**, and what it looks
//! like with a pad sounding.

use applause_studio_shared as _;

use std::sync::OnceLock;

use applause_model::ids::ProcessorId;
use applause_model::plugin::{
    BuiltinId, Patch, PluginCommand, PluginInstance, PluginRef, PluginSlot,
};
use applause_session::spectral::draw::Drawing;
use applause_session::spectral::params::{param as p, rest};
use applause_session::spectral::presets::PRESETS;
use applause_session::spectral::synth::watch as told;
use applause_session::spectral::voice::SHOWN;
use applause_studio::faces::spectral::Page;
use applause_studio::{app, App, Intent};
use eframe::egui_wgpu::{
    RenderState, RendererOptions, WgpuConfiguration, WgpuSetup, WgpuSetupExisting,
};
use egui::{vec2, PointerButton, Pos2};
use egui_kittest::{kittest::Queryable, Harness};

const ID: ProcessorId = ProcessorId(900);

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

fn window(preset: Option<&str>, pictures: bool) -> Harness<'static, App> {
    let mut app = App::new();
    app.dispatch(vec![Intent::act("track.add-midi")]);
    let track = app.session.document().tracks[0].id;
    app.session.edit(PluginCommand::Insert {
        track,
        slot: PluginSlot::Instrument,
        id: ID,
        plugin: PluginRef::Builtin(BuiltinId::Spectral),
    });
    if let Some(name) = preset {
        let sets = &PRESETS.iter().find(|p| p.name == name).unwrap().sets;
        app.session.edit(PluginCommand::SetPatch {
            track,
            slot: PluginSlot::Instrument,
            patch: Patch {
                params: sets.iter().map(|&(i, v)| (i, v.into())).collect(),
                ..Patch::default()
            },
        });
    }
    app.editors.push(ID);
    let builder = Harness::builder().with_size(vec2(900.0, 760.0));
    let builder = match pictures {
        true => builder.wgpu_setup(WgpuSetup::Existing(gpu())),
        false => builder,
    };
    let mut h = builder.build_ui_state(|ui, app: &mut App| app.frame(ui), app);
    app::setup(&h.ctx);
    h.run_steps(4);
    h
}

fn instance(h: &Harness<'static, App>) -> PluginInstance {
    let tracks = &h.state().session.document().tracks;
    tracks[0].instrument.clone().unwrap()
}

fn value(h: &Harness<'static, App>, id: u32) -> f32 {
    let i = instance(h);
    let set = i.params.iter().find(|(p, _)| *p == id);
    set.map_or_else(|| rest(id), |(_, v)| *v as f32)
}

fn undo(h: &mut Harness<'static, App>) {
    h.state_mut().dispatch(vec![Intent::act("edit.undo")]);
    h.run_steps(3);
}

fn button(h: &mut Harness<'static, App>, at: Pos2, pressed: bool) {
    h.event(egui::Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    });
    h.run_steps(2);
}

/// Press at `from`, go through `through`, and let go at the last.
fn stroke(h: &mut Harness<'static, App>, from: Pos2, through: &[Pos2]) {
    h.event(egui::Event::PointerMoved(from));
    h.run_steps(1);
    button(h, from, true);
    for &at in through {
        h.event(egui::Event::PointerMoved(at));
        h.run_steps(2);
    }
    button(h, *through.last().unwrap_or(&from), false);
}

#[test]
fn a_stroke_over_the_bars_draws_the_layer_and_is_one_thing_to_undo() {
    let mut h = window(None, false);
    assert_eq!(
        value(&h, p::layer(0, p::KIND)),
        0.0,
        "a formula to start with"
    );
    let bars = h.get_by_label("The partials").rect();
    // Across the first quarter of the bars, low, then high.
    let at = |x: f32, y: f32| bars.min + vec2(4.0 + x * (bars.width() - 8.0), y * bars.height());
    stroke(
        &mut h,
        at(0.01, 0.8),
        &[at(0.06, 0.8), at(0.12, 0.3), at(0.2, 0.3)],
    );
    assert_eq!(value(&h, p::layer(0, p::KIND)), 2.0, "drawn on, so drawn");
    let drawing = Drawing::from_bytes(instance(&h).state.as_deref().unwrap()).unwrap();
    let a = &drawing.spectra[0];
    assert!(
        a.len() >= SHOWN,
        "what the formula was is kept: {}",
        a.len()
    );
    // The first bars are low and those a little on are high.
    assert!(a[0] < -25.0, "{}", a[0]);
    assert!(a[10] > -25.0 && a[10] > a[0] + 10.0, "{} {}", a[10], a[0]);
    undo(&mut h);
    assert_eq!(value(&h, p::layer(0, p::KIND)), 0.0, "one stroke, one undo");
    assert!(instance(&h).state.is_none());
}

#[test]
fn the_pad_moves_the_morph_once_there_is_something_to_morph() {
    let mut h = window(Some("Slow Morph"), false);
    let pad = h.get_by_label("The morph").rect();
    let to = pad.min + vec2(0.8 * pad.width(), 0.2 * pad.height());
    stroke(&mut h, pad.center(), &[to]);
    let (x, y) = (value(&h, p::MORPH_X), value(&h, p::MORPH_Y));
    assert!(x > 0.7 && y > 0.7, "across {x}, up {y}");
    // With one layer there is nothing to morph and the pad does nothing.
    let mut h = window(None, false);
    let pad = h.get_by_label("The morph").rect();
    stroke(&mut h, pad.center(), &[pad.max]);
    assert_eq!(value(&h, p::MORPH_X), 0.0);
}

#[test]
fn every_page_turns_and_every_preset_can_be_picked_by_name() {
    let mut h = window(None, false);
    for page in ["Partials", "Noise", "Moves", "Play", "Sound"] {
        h.get_by_label(&format!("{page} page")).click();
        h.run_steps(3);
    }
    assert_eq!(h.state_mut().faces.state(ID).spectral.page, Page::Sound);
    h.get_by_label("Next sound").click();
    h.run_steps(4);
    assert_eq!(value(&h, p::VOLUME), {
        let first = &PRESETS[0].sets;
        first.iter().find(|(i, _)| *i == p::VOLUME).unwrap().1
    });
    h.get_by_label("Which sound").click();
    h.run_steps(6);
    h.get_by_label("Church Bell").click();
    h.run_steps(4);
    assert_eq!(value(&h, p::layer(0, p::FORMULA)), 8.0);
}

#[test]
fn a_pad_sounding_in_the_dark() {
    let mut h = window(Some("Warm Pad"), true);
    // What the synth says: a note sounding, half way across, its partials.
    let mut row = vec![0.0; told::LEVELS + SHOWN];
    row[told::SOUNDING] = 1.0;
    row[told::MORPH_X] = 0.55;
    row[told::CUTOFF_1] = 2400.0;
    row[told::PITCH] = 57.0;
    row[told::PARTIALS] = 64.0;
    for k in 0..SHOWN {
        let n = (k + 1) as f32;
        row[told::LEVELS + k] = 0.8 / n / (1.0 + (n * 220.0 / 2400.0).powi(4)).sqrt();
    }
    h.state_mut().faces.live(ID).told.pretend(row.len(), row);
    h.event(egui::Event::PointerMoved(egui::pos2(895.0, 755.0)));
    h.run_steps(6);
    h.snapshot("spectral-pad-dark");
}

/// Every page, for looking at: not a snapshot, so as not to hold the layout
/// down. `cargo test -p applause-studio --test spectral_face pages -- --ignored`
#[test]
#[ignore = "pictures to look at"]
fn pages() {
    let out = std::env::var("SPECTRAL_PAGES").unwrap_or_else(|_| "/tmp".into());
    for (page, name) in [
        (Page::Sound, "sound"),
        (Page::Partials, "partials"),
        (Page::Noise, "noise"),
        (Page::Moves, "moves"),
        (Page::Play, "play"),
    ] {
        let mut h = window(Some("Ah Choir"), true);
        h.state_mut().faces.state(ID).spectral.page = page;
        h.run_steps(4);
        let picture = h.render().unwrap();
        picture.save(format!("{out}/spectral-{name}.png")).unwrap();
    }
}

/// Sixteen bits, one channel.
fn write_wav(path: &std::path::Path, samples: &[f32], rate: u32) {
    let data = (samples.len() * 2) as u32;
    let mut out = Vec::new();
    out.extend(b"RIFF");
    out.extend((36 + data).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(rate.to_le_bytes());
    out.extend((rate * 2).to_le_bytes());
    out.extend(2u16.to_le_bytes());
    out.extend(16u16.to_le_bytes());
    out.extend(b"data");
    out.extend(data.to_le_bytes());
    for s in samples {
        out.extend(((s.clamp(-1.0, 1.0) * 32_767.0) as i16).to_le_bytes());
    }
    std::fs::write(path, out).unwrap();
}

#[test]
fn a_sound_taken_apart_is_what_the_first_layer_plays_and_one_undo_takes_it_back() {
    let mut h = window(None, false);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sung.wav");
    let rate = 44_100;
    let tone: Vec<f32> = (0..rate / 2)
        .map(|i| {
            let t = i as f32 / rate as f32;
            let k = |k: f32| (std::f32::consts::TAU * 196.0 * k * t).sin() / k;
            0.3 * (k(1.0) + k(2.0) + k(3.0) + k(4.0))
        })
        .collect();
    write_wav(&path, &tone, rate as u32);
    let track = h.state().session.document().tracks[0].id;
    let mut sel = applause_edit::Selection::new();
    sel.select_track(track);
    let text = applause_edit::action::Value::Text(path.display().to_string());
    h.state_mut().dispatch(vec![
        Intent::cursor(applause_edit::action::Edit::Selection(sel)),
        Intent::act_with("plugin.take-apart-sound", text),
    ]);
    h.run_steps(3);
    assert_eq!(
        value(&h, p::layer(0, p::KIND)),
        3.0,
        "the first layer plays it"
    );
    let drawing = Drawing::from_bytes(instance(&h).state.as_deref().unwrap()).unwrap();
    let sound = drawing.sound.expect("a sound");
    assert!((sound.pitch / 196.0 - 1.0).abs() < 0.01, "{}", sound.pitch);
    undo(&mut h);
    assert_eq!(value(&h, p::layer(0, p::KIND)), 0.0);
    assert!(instance(&h).state.is_none());
}
