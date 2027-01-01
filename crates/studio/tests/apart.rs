//! **A plugin in a process of its own, seen from the window**: chosen in the menu
//! of its slot, gone red when its process is killed, and started again from the
//! same menu.
//!
//! The plugin is one of Applause's own under another name, in a process that is
//! this test program. It crashes because the test kills it.

use applause_studio_shared as _;

use std::time::{Duration, Instant};

use applause_model::ids::{ProcessorId, TrackId};
use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
use applause_model::track::{TrackCommand, TrackKind};
use applause_plugin::{NoteEvent, Out, Plugin, PluginKind};
use applause_session::apart::{made, run, Made, Program};
use applause_studio::{App, Intent};
use egui_kittest::{kittest::Queryable, Harness};

const AS_A_PROCESS: &str = "APPLAUSE_TEST_APART";

/// Not a test: what a plugin's process is here.
#[test]
fn be_a_process() {
    if std::env::var_os(AS_A_PROCESS).is_some() {
        run(&|plugin, rate, block, outs| match plugin {
            PluginRef::Vst3 { .. } => Ok(Made { plugin: Box::new(Kit), main: None }),
            _ => made(&PluginRef::Builtin(BuiltinId::Gain), rate, block, outs),
        });
    }
}

/// An instrument with three outputs and nothing in them.
struct Kit;

impl Plugin for Kit {
    fn kind(&self) -> PluginKind {
        PluginKind::Instrument
    }
    fn name(&self) -> &str {
        "Kit"
    }
    fn prepare(&mut self, _: f32, _: usize) {}
    fn process(&mut self, _: &mut [f32], _: &mut [f32], _: &[NoteEvent]) {}
    fn outs(&self) -> Vec<Out> {
        [(1, "Snare"), (2, "Toms")].map(|(id, name)| Out { id, name: name.into() }).into()
    }
}

fn fuzz() -> PluginRef {
    PluginRef::Clap {
        bundle: "/nowhere/to/be/Fuzz.clap".into(),
        id: "fuzz".into(),
    }
}

/// A track with two of them.
fn rig(settled: impl FnOnce(&mut App)) -> Harness<'static, App> {
    let mut app = App::new();
    app.session.set_plugin_program(Program {
        path: "/proc/self/exe".into(),
        args: ["be_a_process", "--exact", "--nocapture"]
            .map(Into::into)
            .into(),
        env: vec![(AS_A_PROCESS.into(), "1".into())],
    });
    let track = TrackId(1);
    let mut commands = vec![TrackCommand::Add {
        id: track,
        kind: TrackKind::Audio,
        name: "Guitar".into(),
    }
    .into()];
    commands.extend((0..2).map(|n| {
        PluginCommand::Insert {
            track,
            slot: PluginSlot::Fx(n),
            id: ProcessorId(n as u64 + 1),
            plugin: fuzz(),
        }
        .into()
    }));
    app.dispatch(vec![Intent::Command(commands)]);
    settled(&mut app);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_pixels_per_point(1.0)
        .wgpu()
        .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
    h.run();
    h
}

fn slot(h: &Harness<'static, App>, n: usize) -> egui::Rect {
    let id = applause_studio::rack::slot_id(TrackId(1), n);
    h.ctx.read_response(id).expect("the slot is drawn").rect
}

/// Open the menu of a slot and press something in it.
fn choose(h: &mut Harness<'static, App>, n: usize, what: &str) {
    menu(h, n);
    h.get_by_label(what).click();
    h.run();
}

fn menu(h: &mut Harness<'static, App>, n: usize) {
    let at = slot(h, n).center();
    h.hover_at(at);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: Default::default(),
        });
    }
    h.run();
}

/// Kill the process of the one plugin that has one.
fn kill(h: &mut Harness<'static, App>) {
    let processes = h.state().session.plugin_processes();
    let [(plugin, pid)] = &processes[..] else {
        panic!("not one process: {processes:?}");
    };
    assert_eq!(*plugin, fuzz());
    let killed = std::process::Command::new("kill")
        .args(["-ABRT", &pid.to_string()])
        .status();
    assert!(killed.unwrap().success());
    let given_up = Instant::now() + Duration::from_secs(20);
    while h.state().session.troubles().is_empty() {
        assert!(Instant::now() < given_up, "it did not end");
        std::thread::sleep(Duration::from_millis(5));
    }
    h.run();
}

const SWITCH: &str = "Run in a process of its own";

#[test]
fn a_plugin_is_put_in_its_own_process_killed_and_restarted_from_its_slot() {
    let mut h = rig(|_| {});
    assert!(h.state().session.plugin_processes().is_empty());
    assert_eq!(h.state().session.troubles().len(), 2, "not installed");
    choose(&mut h, 1, SWITCH);
    assert!(h.state().session.troubles().is_empty());
    assert!(h.state().session.runs_apart(ProcessorId(1)));
    assert!(h.state().status.contains("process of its own"));

    kill(&mut h);
    let status = &h.state().status;
    assert!(status.starts_with("Fuzz stopped: it crashed"), "{status}");
    h.state_mut().status.clear();
    h.run();
    assert_eq!(h.state().status, "", "told once");

    // Both copies went. One button is for both.
    menu(&mut h, 0);
    let why = h.query_by_label_contains("stopped: it crashed");
    assert!(why.is_some(), "the menu says why");
    h.get_by_label("Restart").click();
    h.run();
    assert!(h.state().session.troubles().is_empty());
    let status = &h.state().status;
    assert!(status.contains("2 copies"), "{status}");
    menu(&mut h, 0);
    assert!(h.query_by_label("Restart").is_none());

    // And back into Applause, where there is none.
    h.get_by_label(SWITCH).click();
    h.run();
    assert!(!h.state().session.runs_apart(ProcessorId(1)));
    assert_eq!(h.state().session.missing_plugins().len(), 2);
}

#[test]
fn a_window_on_one_that_crashed_says_so_and_restarts_it() {
    let mut h = rig(|app| {
        app.session.set_every_plugin_apart(true);
    });
    h.state_mut().open_editor(ProcessorId(2));
    h.run();
    assert!(h.query_by_label("Restart").is_none());
    kill(&mut h);
    assert!(h.query_by_label_contains("Stopped: it crashed").is_some());
    h.get_by_label("Restart").click();
    h.run();
    assert!(h.state().session.troubles().is_empty());
    assert!(h.query_by_label("Restart").is_none());
}

#[test]
fn the_preferences_choose_for_every_plugin_and_let_go_of_one() {
    let mut h = rig(|app| {
        app.session.set_plugin_apart(&fuzz(), true);
        app.prefs_ui.open = true;
    });
    h.get_by_label("Every plugin").click();
    h.run();
    assert!(h.state().session.apart().every());
    h.get_by_label("Only the plugins I choose").click();
    h.run();
    assert!(!h.state().session.apart().every());
    assert!(
        h.state().session.troubles().is_empty(),
        "it is still chosen"
    );
    h.get_by_label_contains("Fuzz  ×").click();
    h.run();
    assert!(h.state().session.apart().chosen().is_empty());
    assert_eq!(h.state().session.missing_plugins().len(), 2);
}

#[test]
fn a_crashed_plugin_as_it_looks() {
    let mut h = rig(|app| {
        app.session.set_every_plugin_apart(true);
        app.mixer_zoom = 1.0;
    });
    h.state_mut().open_editor(ProcessorId(2));
    kill(&mut h);
    menu(&mut h, 0);
    h.snapshot("apart-crashed");
}

/// By the plugin's own names, from the menu of its track.
#[test]
fn the_outputs_of_a_plugin_get_tracks_of_their_own() {
    let kit = TrackId(2);
    let mut h = rig(|app| {
        app.session.set_every_plugin_apart(true);
        let plugin = PluginRef::Vst3 { module: "/nowhere/to/be/Kit.vst3".into(), uid: "k".into() };
        let (slot, id) = (PluginSlot::Instrument, ProcessorId(9));
        let add = TrackCommand::Add { id: kit, kind: TrackKind::Midi, name: "Drums".into() };
        let insert = PluginCommand::Insert { track: kit, slot, id, plugin };
        app.dispatch(vec![Intent::Command(vec![add.into(), insert.into()])]);
    });
    let names = |h: &Harness<'static, App>| -> Vec<String> {
        h.state().session.document().tracks.iter().map(|t| t.name.clone()).collect()
    };
    h.state_mut().open_editor(ProcessorId(9));
    h.run();
    // The ids above were made up here and not handed out.
    let used = h.state().session.document().clone();
    h.state_mut().session.ids().observe(&used);
    h.get_by_label("outputs").click();
    h.run();
    h.snapshot("plugin-outputs");
    h.get_by_label("Toms");
    h.get_by_label("Each Output").click();
    h.run();
    assert_eq!(names(&h), ["Guitar", "Drums", "Snare", "Toms"]);
}
