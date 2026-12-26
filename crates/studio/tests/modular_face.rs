//! **The semi-modular's window, with a hand on the mouse**: patching, moving
//! and pulling out cables, picking models and sounds; what it costs a frame
//! with every cable in; and what it looks like.
//!
//! `cargo test -p applause-studio --test modular_face -- --nocapture` for the
//! frame times.

use applause_studio_shared as _;

/// The time this thread was given, which a busy machine does not stretch.
#[path = "../../dsp/tests/measure/clock.rs"]
mod clock;

use std::sync::OnceLock;
use std::time::Duration;

use applause_model::ids::ProcessorId;
use applause_model::plugin::{
    BuiltinId, Patch, PluginCommand, PluginInstance, PluginRef, PluginSlot,
};
use applause_session::modular::jacks::{inp, out, CABLES};
use applause_session::modular::params as p;
use applause_session::{Catalogue, Config, Session};
use applause_studio::faces::modular::{bay, Page};
use applause_studio::{app, App, Intent};
use eframe::egui_wgpu::{
    RenderState, RendererOptions, WgpuConfiguration, WgpuSetup, WgpuSetupExisting,
};
use egui::{pos2, vec2, PointerButton, Pos2, Rect};
use egui_kittest::{kittest::Queryable, Harness};

const ID: ProcessorId = ProcessorId(900);

fn app() -> App {
    let mut session = Session::new(Config::default());
    session.set_catalogue(Catalogue::builtins_only());
    let mut app = App::with_session(session);
    app.dispatch(vec![Intent::act("track.add-midi")]);
    let track = app.session.document().tracks[0].id;
    app.session.edit(PluginCommand::Insert {
        track,
        slot: PluginSlot::Instrument,
        id: ID,
        plugin: PluginRef::Builtin(BuiltinId::Modular),
    });
    app
}

fn window() -> Harness<'static, App> {
    let mut app = app();
    app.editors.push(ID);
    let mut h = Harness::builder()
        .with_size(vec2(1280.0, 860.0))
        .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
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
    set.map_or_else(|| p::defaults()[id as usize], |(_, v)| *v as f32)
}

/// Cable `c`: where from, where to and how much.
fn cable(h: &Harness<'static, App>, c: usize) -> (u8, u8, f32) {
    let v = |id| value(h, id);
    (
        v(p::cable_from(c)) as u8,
        v(p::cable_to(c)) as u8,
        v(p::cable_amount(c)),
    )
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

fn centre(h: &Harness<'static, App>, what: &str) -> Pos2 {
    h.get_by_label(what).rect().center()
}

/// Take hold of what is at `from` and let go of it at `to`.
fn drag(h: &mut Harness<'static, App>, from: Pos2, to: Pos2) {
    h.event(egui::Event::PointerMoved(from));
    h.run_steps(1);
    button(h, from, true);
    for k in 1..=6 {
        h.event(egui::Event::PointerMoved(
            from + (to - from) * (k as f32 / 6.0),
        ));
        h.run_steps(1);
    }
    button(h, to, false);
}

fn click(h: &mut Harness<'static, App>, at: Pos2) {
    h.event(egui::Event::PointerMoved(at));
    h.run_steps(1);
    button(h, at, true);
    button(h, at, false);
}

#[test]
fn a_cable_is_dragged_from_an_output_to_an_input_and_is_one_thing_to_undo() {
    let mut h = window();
    let from = centre(&h, "LFO 2 Out output");
    let to = centre(&h, "Filter Cut 2 input");
    drag(&mut h, from, to);
    assert_eq!(cable(&h, 0), (out::LFO2, inp::CUTOFF + 1, 1.0));
    // The other way round is the same cable.
    let (a, b) = (
        centre(&h, "VCA CV input"),
        centre(&h, "Function Out output"),
    );
    drag(&mut h, a, b);
    assert_eq!(cable(&h, 1), (out::FUNC, inp::VCA_CV, 1.0));
    undo(&mut h);
    assert_eq!(cable(&h, 1).0, out::NONE);
    assert_eq!(cable(&h, 0).0, out::LFO2);
    // Output to output is nothing.
    let (a, b) = (centre(&h, "Noise Out output"), centre(&h, "VCA Out output"));
    drag(&mut h, a, b);
    assert_eq!(cable(&h, 1).0, out::NONE);
}

#[test]
fn a_plug_is_moved_to_another_input_or_pulled_out_into_nothing() {
    let mut h = window();
    let (a, b) = (
        centre(&h, "Env 1 Out output"),
        centre(&h, "Folder Fold input"),
    );
    drag(&mut h, a, b);
    assert_eq!(cable(&h, 0), (out::ENV1, inp::FOLD_CV, 1.0));
    let c = centre(&h, "Filter Res input");
    drag(&mut h, b, c);
    assert_eq!(cable(&h, 0), (out::ENV1, inp::RESONANCE, 1.0));
    // Away from every socket.
    drag(&mut h, c, c + vec2(0.0, -300.0));
    assert_eq!(cable(&h, 0).0, out::NONE);
}

#[test]
fn a_cable_clicked_says_where_it_goes_and_how_much_and_is_pulled_out() {
    let mut h = window();
    let (a, b) = (
        centre(&h, "LFO 1 Out output"),
        centre(&h, "VCO 1 PWM input"),
    );
    drag(&mut h, a, b);
    // Somewhere else first, to put the cable down, then on its middle.
    let away = centre(&h, "Jack field") + vec2(300.0, -150.0);
    click(&mut h, away);
    assert!(h.query_by_label("Pull out the cable").is_none());
    let [p0, p1, p2, p3] = bay::hang(a, b);
    let middle = pos2(
        (p0.x + 3.0 * p1.x + 3.0 * p2.x + p3.x) / 8.0,
        (p0.y + 3.0 * p1.y + 3.0 * p2.y + p3.y) / 8.0,
    );
    click(&mut h, middle);
    assert!(h.query_by_label("Pull out the cable").is_some());
    // Its amount is a knob like any other.
    let knob = h.get_by_label("cable 1 amount").rect().center();
    drag(&mut h, knob, knob + vec2(0.0, 60.0));
    let (_, _, amount) = cable(&h, 0);
    assert!(amount < 0.8, "{amount}");
    h.get_by_label("Pull out the cable").click();
    h.run_steps(3);
    assert_eq!(cable(&h, 0).0, out::NONE);
}

#[test]
fn every_jack_is_there_to_be_found_and_says_what_it_hears() {
    let h = window();
    for k in 1..inp::COUNT as u8 {
        h.get_by_label(&bay::Socket::input(k).name());
    }
    for k in 1..out::COUNT as u8 {
        h.get_by_label(&bay::Socket::output(k).name());
    }
}

#[test]
fn a_model_is_picked_by_name_and_its_own_knobs_come_with_it() {
    let mut h = window();
    assert!(h.query_by_label("vco 1 knob 1").is_none());
    h.get_by_label("vco 1 model").click();
    h.run_steps(4);
    h.get_by_label("Complex").click();
    h.run_steps(4);
    assert_eq!(value(&h, p::vco(0, p::MODEL)), 6.0);
    // The ratio knob rests at one.
    h.get_by_label("vco 1 knob 1");
    let place = value(&h, p::vco(0, p::OSC_KNOBS));
    let ratio = &applause_session::analog::osc::MODELS[6].knobs[0];
    assert!((p::knob_value(ratio, place) - 1.0).abs() < 1e-3);
    undo(&mut h);
    assert_eq!(value(&h, p::vco(0, p::MODEL)), 0.0);
}

#[test]
fn a_sound_is_picked_from_its_family_and_its_cables_hang() {
    let mut h = window();
    h.get_by_label("Which sound").click();
    h.run_steps(4);
    h.get_by_label("Random Steps").click();
    h.run_steps(4);
    let plugged = (0..CABLES).filter(|&c| cable(&h, c).0 != out::NONE).count();
    assert_eq!(plugged, 6);
    h.get_by_label("Next sound").click();
    h.run_steps(3);
    let after = applause_studio::faces::presets::current(&instance(&h));
    assert_eq!(after, Some("Fifth Arpeggio"));
}

#[test]
fn every_page_is_turned_to() {
    let mut h = window();
    for (name, knob) in [
        ("Filter page", "cutoff"),
        ("Modulation page", "lfo 2 rate"),
        ("Voices page", "voices"),
        ("Oscillators page", "vco 2 fine"),
    ] {
        h.get_by_label(name).click();
        h.run_steps(3);
        h.get_by_label(knob);
    }
}

// ---------------------------------------------------------------------------
// What it costs
// ---------------------------------------------------------------------------

struct Rig {
    app: App,
    ctx: egui::Context,
    time: f64,
}

impl Rig {
    fn frame(&mut self) -> (Duration, usize) {
        self.time += 1.0 / 60.0;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1600.0, 1000.0))),
            time: Some(self.time),
            ..Default::default()
        };
        let t = clock::now();
        let app = &mut self.app;
        let out = self.ctx.run_ui(input, |ui| app.frame(ui));
        let shapes = out.shapes.len();
        let meshes = self.ctx.tessellate(out.shapes, out.pixels_per_point);
        std::hint::black_box(meshes);
        (t.elapsed(), shapes)
    }

    fn typical(&mut self) -> (Duration, usize) {
        for _ in 0..4 {
            self.frame();
        }
        let mut all: Vec<(Duration, usize)> = (0..21).map(|_| self.frame()).collect();
        all.sort();
        all[all.len() / 2]
    }
}

#[test]
fn every_cable_in_and_every_page_fit_in_a_frame() {
    let ctx = egui::Context::default();
    app::setup(&ctx);
    let mut rig = Rig {
        app: app(),
        ctx,
        time: 0.0,
    };
    let (shut, shut_shapes) = rig.typical();
    println!("shut          {shut:8.2?} {shut_shapes} shapes");
    rig.app.editors.push(ID);
    let mut worst = Duration::ZERO;
    for page in [
        Page::Oscillators,
        Page::Filter,
        Page::Modulation,
        Page::Voices,
    ] {
        rig.app.faces.state(ID).modular.page = page;
        let (open, shapes) = rig.typical();
        let more = open.saturating_sub(shut);
        println!(
            "{page:13?} {more:8.2?} more, {} shapes more",
            shapes - shut_shapes
        );
        worst = worst.max(more);
    }
    // Every cable in, from everywhere to everywhere.
    let track = rig.app.session.document().tracks[0].id;
    let mut params = Vec::new();
    for c in 0..CABLES {
        let from = 1 + (c * 7) % (out::COUNT - 1);
        let to = 1 + (c * 11) % (inp::COUNT - 1);
        params.push((p::cable_from(c), from as f64));
        params.push((p::cable_to(c), to as f64));
        params.push((p::cable_amount(c), 0.5));
    }
    rig.app.session.edit(PluginCommand::SetPatch {
        track,
        slot: PluginSlot::Instrument,
        patch: Patch {
            params,
            ..Patch::default()
        },
    });
    rig.app.faces.state(ID).modular.page = Page::Oscillators;
    let (open, shapes) = rig.typical();
    let more = open.saturating_sub(shut);
    println!(
        "32 cables     {more:8.2?} more, {} shapes more",
        shapes - shut_shapes
    );
    worst = worst.max(more);
    // A debug build on a busy machine: a frame is 16 ms.
    assert!(worst < Duration::from_millis(60), "{worst:?}");
}

#[test]
fn nothing_moves_so_nothing_is_drawn_again() {
    let mut h = window();
    h.run_steps(10);
    let moving = h.state().faces.moving();
    assert!(!moving);
}

// ---------------------------------------------------------------------------
// What it looks like
// ---------------------------------------------------------------------------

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

#[test]
fn a_patched_sound_on_the_filter_page() {
    let mut app = app();
    let track = app.session.document().tracks[0].id;
    let preset = applause_session::modular::presets::named("Bouncing Function").unwrap();
    app.session.edit(PluginCommand::SetPatch {
        track,
        slot: PluginSlot::Instrument,
        patch: Patch {
            params: preset.sets.iter().map(|&(i, v)| (i, v.into())).collect(),
            ..Patch::default()
        },
    });
    app.editors.push(ID);
    let mut h = Harness::builder()
        .with_size(vec2(920.0, 720.0))
        .wgpu_setup(WgpuSetup::Existing(gpu()))
        .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
    app::setup(&h.ctx);
    h.run_steps(4);
    h.state_mut().faces.state(ID).modular.page = Page::Filter;
    h.event(egui::Event::PointerMoved(pos2(915.0, 715.0)));
    h.run_steps(6);
    h.snapshot("modular-patched");
}
