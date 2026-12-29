//! **The machinery's window**: that all of it is there, that it moves while a
//! machine runs and is at rest when none does, and what it looks like.

use applause_studio_shared as _;

use std::sync::OnceLock;

use applause_model::ids::{ProcessorId, TrackId};
use applause_model::plugin::{BuiltinId, Patch, PluginCommand, PluginRef, PluginSlot};
use applause_model::TransientCommand;
use applause_session::machinery::params::{param as p, TABLE};
use applause_session::machinery::works::Kind;
use applause_session::machinery::{presets, watch};
use applause_session::Player;
use applause_studio::faces::machinery::Page;
use applause_studio::theme::Theme;
use applause_studio::{app, App, Intent};
use eframe::egui_wgpu::{
    RenderState, RendererOptions, WgpuConfiguration, WgpuSetup, WgpuSetupExisting,
};
use egui::{vec2, Pos2};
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

/// A song with one track, played by the machinery with these knobs, and its
/// window open.
fn with(theme: Theme, sets: &[(u32, f32)]) -> App {
    let mut app = App::new();
    app.settings.theme = theme;
    app.dispatch(vec![Intent::act("track.add-midi")]);
    let track = app.session.document().tracks[0].id;
    app.session.edit(PluginCommand::Insert {
        track,
        slot: PluginSlot::Instrument,
        id: ID,
        plugin: PluginRef::Builtin(BuiltinId::Machinery),
    });
    app.session.edit(PluginCommand::SetPatch {
        track,
        slot: PluginSlot::Instrument,
        patch: Patch {
            params: sets.iter().map(|&(i, v)| (i, v.into())).collect(),
            ..Patch::default()
        },
    });
    app.editors.push(ID);
    app
}

fn window(sets: &[(u32, f32)]) -> Harness<'static, App> {
    let mut h = Harness::builder()
        .with_size(vec2(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.frame(ui), with(Theme::Dark, sets));
    h.run_steps(4);
    h
}

#[test]
fn every_parameter_is_on_one_of_the_pages() {
    let mut h = window(&[]);
    let mut missing: Vec<&str> = TABLE.specs.iter().map(|s| s.name).collect();
    for page in ["Works page", "Shaft and housing page"] {
        h.get_by_label(page).click();
        h.run_steps(3);
        missing.retain(|name| h.query_all_by_label_contains(name).next().is_none());
    }
    assert_eq!(missing, [""; 0]);
}

#[test]
fn the_box_at_the_top_says_which_sound_it_is_and_whether_it_was_changed() {
    let mut h = window(&[]);
    let shows = |h: &Harness<'static, App>, text: &str| {
        let found = h.get_by_label("Which instrument");
        assert_eq!(found.value().as_deref(), Some(text));
    };
    for preset in &presets()[1..3] {
        h.get_by_label("Next instrument").click();
        h.run_steps(4);
        shows(&h, preset.name);
    }
    let session = &mut h.state_mut().session;
    let track = session.document().tracks[0].id;
    session.edit(PluginCommand::SetParam {
        track,
        slot: PluginSlot::Instrument,
        param: p::RATTLE,
        value: 71.0,
    });
    h.run_steps(3);
    shows(&h, &format!("{}, changed", presets()[2].name));
}

/// A song that plays it, a device and a clock.
struct Played {
    ctx: egui::Context,
    app: App,
    player: Player,
    time: f64,
}

impl Played {
    fn new() -> Self {
        let mut app = App::mix();
        // Somebody looks out for what is not drawn, as in the app itself.
        app.watched = true;
        app.mixer = false;
        app.session.edit(PluginCommand::Insert {
            track: TrackId(1),
            slot: PluginSlot::Instrument,
            id: ID,
            plugin: PluginRef::Builtin(BuiltinId::Machinery),
        });
        app.editors.push(ID);
        let ctx = egui::Context::default();
        applause_studio::app::setup(&ctx);
        let cfg = *app.session.config();
        let (player, _) = app.session.open_device_by_hand(cfg);
        Played {
            ctx,
            app,
            player,
            time: 0.0,
        }
    }

    /// A sixtieth of a second of it, and whether it wants another at once.
    fn frame(&mut self) -> bool {
        let mut out = [0.0f32; 1600];
        self.player.play(&mut out, 2, 48_000.0);
        self.time += 1.0 / 60.0;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0))),
            time: Some(self.time),
            ..Default::default()
        };
        let app = &mut self.app;
        let out = self.ctx.run_ui(input, |ui| app.frame(ui));
        let wait = out.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
        wait < std::time::Duration::from_millis(50)
    }

    /// How many frames until it wants no more.
    fn rests(&mut self) -> usize {
        (0..1_200).take_while(|_| self.frame()).count()
    }

    fn told(&mut self, which: usize) -> f32 {
        self.app.faces.live(ID).told.last().unwrap()[which]
    }
}

#[test]
fn it_moves_while_a_machine_runs_and_is_at_rest_when_none_does() {
    let mut w = Played::new();
    (0..10).for_each(|_| _ = w.frame());
    assert!(w.rests() < 300, "before anything was played");
    w.app.session.transport(TransientCommand::Play);
    let moved = (0..150).filter(|_| w.frame()).count();
    assert!(moved > 140, "{moved} of 150");
    assert!(w.told(watch::COUNT) > 0.0);
    w.app.session.transport(TransientCommand::Stop);
    let after = w.rests();
    println!("it is at rest {after} frames after the song stops");
    assert!(after < 1_000, "{after}");
    assert_eq!(w.told(watch::COUNT), 0.0);
}

/// What it looks like, with a machine running so far round.
fn picture(theme: Theme, sets: &[(u32, f32)], page: Page, at: f32) -> Harness<'static, App> {
    let mut h = Harness::builder()
        .with_size(vec2(900.0, 640.0))
        .wgpu_setup(WgpuSetup::Existing(gpu()))
        .build_ui_state(|ui, app: &mut App| app.frame(ui), with(theme, sets));
    app::setup(&h.ctx);
    h.run_steps(4);
    let mut row = vec![0.0; watch::WIDTH];
    (row[watch::COUNT], row[watch::KEY], row[watch::RUN]) = (1.0, 48.0, 1.0);
    (row[watch::FIRST], row[watch::SECOND]) = (at, 1.0 - at);
    (row[watch::TURNS], row[watch::TURNS + 1]) = (2.0, 1.5);
    (row[watch::SWINGS], row[watch::PEAK]) = (0.2, 0.5);
    let faces = &mut h.state_mut().faces;
    faces.state(ID).machinery.page = page;
    faces.live(ID).told.pretend(watch::WIDTH, row);
    // Out of the way of whatever would light up under it.
    h.event(egui::Event::PointerMoved(egui::pos2(895.0, 635.0)));
    h.run_steps(8);
    h
}

fn named(name: &str) -> &'static [(u32, f32)] {
    let preset = presets().iter().find(|p| p.name == name);
    &preset.unwrap_or_else(|| panic!("no {name}")).sets
}

#[test]
fn an_engine_and_its_gears() {
    let sets = [
        (p::FIRST + p::KIND, Kind::Engine as u8 as f32),
        (p::SECOND + p::KIND, Kind::Gears as u8 as f32),
    ];
    picture(Theme::Dark, &sets, Page::Works, 0.07).snapshot("machinery-works-dark");
}

#[test]
fn a_press_in_its_shaft_and_housing() {
    let sets = named(presets()[20].name);
    picture(Theme::Light, sets, Page::Shaft, 0.03).snapshot("machinery-shaft-light");
}

/// Each kind on a picture of its own in the folder that is named, to look at.
#[test]
fn every_kind_is_drawn() {
    let to = std::env::var("MACHINERY_PICTURES").ok();
    for pair in Kind::ALL.chunks(2) {
        for at in [0.02, 0.4] {
            let kind = |k: usize| pair.get(k).map_or(0.0, |k| *k as u8 as f32);
            let sets = [
                (p::FIRST + p::KIND, kind(0)),
                (p::SECOND + p::KIND, kind(1)),
                (p::HOUSING, 2.0 + kind(0) / 2.0),
            ];
            let mut h = picture(Theme::Dark, &sets, Page::Works, at);
            let drawn = h.render().unwrap();
            if let Some(to) = &to {
                let name = format!("{to}/{}-{at}.png", pair[0].name());
                drawn.save(name).unwrap();
            }
        }
    }
}
