//! **The drums of a kit on tracks of their own**, from the instrument's window and the
//! track's menu, and what it looks like in the song, the mixer and the graph.

use applause_studio_shared as _;

use std::sync::OnceLock;

use applause_edit::action::Edit;
use applause_model::clip::ClipCommand;
use applause_model::ids::{ClipId, NoteId, ProcessorId, TrackId};
use applause_model::note::NoteCommand;
use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
use applause_model::track::{TrackCommand, TrackKind};
use applause_studio::theme::Theme;
use applause_studio::{app, App, Intent};
use applause_time::MusicalTime;
use eframe::egui_wgpu::{
    RenderState, RendererOptions, WgpuConfiguration, WgpuSetup, WgpuSetupExisting,
};
use egui_kittest::kittest::Queryable;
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

const KIT: TrackId = TrackId(900);
const PLAYS: ProcessorId = ProcessorId(50);

fn rig(mixer: bool) -> Harness<'static, App> {
    let mut a = App::new();
    a.settings.theme = Theme::Dark;
    a.mixer = mixer;
    a.freeze_meters = true;
    for (id, name) in [(KIT, "Drums"), (TrackId(901), "Bass")] {
        a.session.edit(TrackCommand::Add { id, kind: TrackKind::Midi, name: name.into() });
    }
    a.session.edit(PluginCommand::Insert {
        track: KIT,
        slot: PluginSlot::Instrument,
        id: PLAYS,
        plugin: PluginRef::Builtin(BuiltinId::DrumMachine),
    });
    let (clip, len) = (ClipId(7), MusicalTime::BEAT);
    a.session.edit(ClipCommand::AddMidi { track: KIT, clip, start: MusicalTime::ZERO, len: len * 4 });
    for (k, pitch) in [36u8, 42, 38, 46].into_iter().enumerate() {
        let (note, start) = (NoteId(k as u64 + 1), len * k as i64);
        a.session.edit(NoteCommand::Add { track: KIT, clip, note, pitch, start, len, velocity: 0.8 });
    }
    let mut sel = applause_edit::Selection::new();
    sel.select_track(KIT);
    a.dispatch(vec![Intent::cursor(Edit::Selection(sel))]);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1100.0, 760.0))
        .wgpu_setup(WgpuSetup::Existing(gpu()))
        .build_ui_state(|ui, app: &mut App| app.frame(ui), a);
    app::setup(&h.ctx);
    h.run_steps(3);
    h
}

fn names(h: &Harness<'static, App>) -> Vec<String> {
    h.state().session.document().tracks.iter().map(|t| t.name.to_string()).collect()
}

fn press(h: &mut Harness<'static, App>, label: &str) {
    h.get_by_label(label).click();
    h.run_steps(4);
}

#[test]
fn from_the_window_of_the_kit_one_and_all_and_one_back() {
    let mut h = rig(false);
    h.state_mut().open_editor(PLAYS);
    h.run_steps(4);
    press(&mut h, "outputs");
    press(&mut h, "Snare");
    assert_eq!(names(&h), ["Drums", "Snare", "Bass"]);
    press(&mut h, "outputs: 1");
    h.snapshot("outs-menu");
    press(&mut h, "Each Sound It Plays");
    assert_eq!(names(&h), ["Drums", "Snare", "Kick", "Closed Hat", "Open Hat", "Bass"]);
    press(&mut h, "outputs: 4");
    press(&mut h, "Kick");
    assert_eq!(names(&h), ["Drums", "Snare", "Closed Hat", "Open Hat", "Bass"]);
}

#[test]
fn in_the_song_and_the_mixer_and_the_graph() {
    let mut h = rig(true);
    h.state_mut().dispatch(vec![Intent::act("track.sounds-apart")]);
    h.run_steps(4);
    h.snapshot("outs-song");
    h.state_mut().dispatch(vec![Intent::act("view.toggle-graph")]);
    h.run_steps(4);
    h.snapshot("outs-graph");
}
