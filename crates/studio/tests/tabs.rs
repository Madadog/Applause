//! **Several projects open at once**, driven the way a person drives them.
//!
//! What goes wrong with two projects in one window is always the same thing:
//! something about one of them lands on the other. Ids are handed out from 1 in
//! every project, so nothing is refused when it does — the wrong clip moves,
//! the wrong track opens, the wrong undo is undone. Each test here keeps two
//! projects side by side, does something to one, and asks both.

use applause_studio_shared as _;

use std::path::PathBuf;

use applause_edit::action::{Edit, Value};
use applause_model::ids::TrackId;
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::TransientCommand;
use applause_studio::fixture::Shape;
use applause_studio::guard::Pending;
use applause_studio::tabs::TabId;
use applause_studio::{App, Intent};
use egui::{Key, Modifiers};
use egui_kittest::{kittest::Queryable, Harness};

fn app(app: App) -> Harness<'static, App> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
    h.run();
    h
}

/// Go on until nothing is being written: a save is done beside the window, and
/// what waits for it comes after.
fn written(h: &mut Harness<'static, App>) {
    let begun = std::time::Instant::now();
    let busy = |app: &App| {
        let mut tabs = app.tabs().into_iter();
        tabs.any(|t| app.session_of(t.id).unwrap().writes_pending())
    };
    while busy(h.state()) || h.state().held.is_some() {
        assert!(begun.elapsed().as_secs() < 20, "it is never written");
        std::thread::sleep(std::time::Duration::from_millis(1));
        h.step();
    }
    h.run();
}

/// The demo project in one tab and a small one in the next, which is in front.
fn two() -> (Harness<'static, App>, TabId, TabId) {
    let mut h = app(App::demo(Shape::demo()));
    let first = h.state().front();
    h.key_press_modifiers(Modifiers::COMMAND, Key::T);
    h.run();
    let second = h.state().front();
    assert_ne!(first, second, "ctrl+T made no tab");
    add_track(&mut h, "Second");
    (h, first, second)
}

fn add_track(h: &mut Harness<'static, App>, name: &str) {
    let id = h.state_mut().session.ids().track();
    h.state_mut()
        .dispatch(vec![Intent::Command(vec![TrackCommand::Add {
            id,
            kind: TrackKind::Midi,
            name: name.into(),
        }
        .into()])]);
    h.run();
}

fn act(h: &mut Harness<'static, App>, id: &str) {
    h.state_mut().dispatch(vec![Intent::act(id)]);
    h.run();
}

fn names(h: &Harness<'static, App>) -> Vec<String> {
    h.state().tabs().into_iter().map(|t| t.name).collect()
}

fn tracks(h: &Harness<'static, App>, id: TabId) -> usize {
    let session = h.state().session_of(id).expect("it is open");
    session.document().tracks.len()
}

fn scratch(tag: &str) -> PathBuf {
    thread_local! {
        static ROOT: tempfile::TempDir = tempfile::Builder::new()
            .prefix("applause-tabs-")
            .tempdir()
            .expect("a scratch folder");
    }
    let dir = ROOT.with(|root| root.path().join(tag));
    std::fs::create_dir_all(&dir).expect("scratch dir");
    dir
}

/// A saved project with one track called `name`.
fn saved(dir: &std::path::Path, name: &str) -> PathBuf {
    let mut session = applause_session::Session::new(applause_session::Config::default());
    session.edit(TrackCommand::Add {
        id: TrackId(1),
        kind: TrackKind::Midi,
        name: name.into(),
    });
    let path = dir.join(format!("{name}.applause"));
    session.save(&path).expect("saves");
    path
}

fn open(h: &mut Harness<'static, App>, path: &std::path::Path) {
    h.state_mut().dispatch(vec![Intent::act_with(
        "project.open",
        Value::Text(path.display().to_string()),
    )]);
    h.run();
}

fn close_requested(h: &mut Harness<'static, App>) {
    h.input_mut()
        .viewports
        .entry(egui::ViewportId::ROOT)
        .or_default()
        .events
        .push(egui::ViewportEvent::Close);
}

// -- changing tabs -----------------------------------------------------------

#[test]
fn one_project_has_no_strip_and_a_second_brings_it() {
    let mut h = app(App::demo(Shape::demo()));
    assert!(h.query_by_label("New Tab").is_none());
    h.key_press_modifiers(Modifiers::COMMAND, Key::T);
    h.run();
    assert_eq!(names(&h), ["Untitled", "Untitled 2"]);
    h.get_by_label("New Tab").click();
    h.run();
    assert_eq!(names(&h).len(), 3);
}

#[test]
fn an_edit_in_one_project_is_not_in_the_other_and_neither_is_its_undo() {
    let (mut h, first, second) = two();
    let before = tracks(&h, first);
    assert_eq!(tracks(&h, second), 1);

    // Back to the first by clicking its tab, and delete a track from it.
    h.get_by_label("Tab: Untitled").click();
    h.run();
    assert_eq!(h.state().front(), first);
    let gone = h.state().session.document().tracks[0].id;
    h.state_mut()
        .dispatch(vec![Intent::Command(vec![TrackCommand::Remove {
            id: gone,
        }
        .into()])]);
    h.run();
    assert_eq!(tracks(&h, first), before - 1);
    assert_eq!(tracks(&h, second), 1, "the other project lost a track");

    // Undo in the second undoes what was done in the second.
    h.key_press_modifiers(Modifiers::COMMAND, Key::Tab);
    h.run();
    assert_eq!(h.state().front(), second);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run();
    assert_eq!(tracks(&h, second), 0);
    assert_eq!(tracks(&h, first), before - 1);

    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::Tab);
    h.run();
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run();
    assert_eq!(
        tracks(&h, first),
        before,
        "and the first one's is still there"
    );
}

#[test]
fn each_project_keeps_its_own_selection_view_and_open_lanes() {
    let (mut h, first, second) = two();
    h.state_mut().switch_to(first);
    h.run();
    let clip = h.state().session.document().tracks[0].clips[0].id;
    let track = h.state().session.document().tracks[0].id;
    let mut sel = applause_edit::Selection::new();
    sel.select_clip(track, clip);
    h.state_mut().open.insert(track);
    h.state_mut().view.px_per_beat = 123.0;
    h.state_mut()
        .dispatch(vec![Intent::cursor(Edit::Selection(sel))]);
    h.run();
    assert!(!h.state().driver.edit.selection.is_empty());

    // Track 1 and clip 1 exist in the second project too, or could: what is
    // selected and open in the first must not be looked up there.
    h.state_mut().switch_to(second);
    h.run();
    assert!(h.state().driver.edit.selection.clips().is_empty());
    assert!(h.state().open.is_empty());
    assert_ne!(h.state().view.px_per_beat, 123.0);

    h.state_mut().switch_to(first);
    h.run();
    assert!(h.state().driver.edit.selection.clips().contains(clip));
    assert!(h.state().open.contains(&track));
    assert_eq!(h.state().view.px_per_beat, 123.0);
}

#[test]
fn leaving_a_project_stops_it() {
    let (mut h, first, second) = two();
    h.state_mut().session.transport(TransientCommand::Play);
    h.step();
    h.state_mut().switch_to(first);
    h.step();
    let left = h.state().session_of(second).unwrap();
    assert!(!left.transient().playing);
    assert!(!h.state().session.transient().playing, "and starts nothing");
}

// -- closing -----------------------------------------------------------------

#[test]
fn closing_a_saved_tab_is_immediate_and_an_unsaved_one_asks() {
    let (mut h, first, second) = two();
    // From the other project, by the button: the question is asked with the
    // project it is about on screen.
    h.state_mut().switch_to(first);
    h.run();
    h.get_by_label("Close Untitled 2").click();
    h.run();
    assert_eq!(h.state().guard, Some(Pending::CloseTab(second)));
    assert_eq!(h.state().front(), second);
    h.get_by_label_contains("Untitled 2 has changes");
    h.get_by_label("Cancel").click();
    h.run();
    assert_eq!(h.state().tabs().len(), 2, "cancel closes nothing");

    h.key_press_modifiers(Modifiers::COMMAND, Key::W);
    h.run();
    h.get_by_label("Discard").click();
    h.run();
    assert_eq!(h.state().tabs().len(), 1);
    assert_eq!(h.state().front(), first);

    // An empty one is nobody's loss.
    h.key_press_modifiers(Modifiers::COMMAND, Key::T);
    h.run();
    h.key_press_modifiers(Modifiers::COMMAND, Key::W);
    h.run();
    assert_eq!(h.state().guard, None);
    assert_eq!(h.state().front(), first);
}

#[test]
fn closing_the_last_tab_leaves_an_empty_project() {
    let mut h = app(App::demo(Shape::demo()));
    h.key_press_modifiers(Modifiers::COMMAND, Key::W);
    h.run();
    h.get_by_label("Discard").click();
    h.run();
    assert_eq!(h.state().tabs().len(), 1);
    assert!(h.state().untouched());
    act(&mut h, "project.close-tab");
    assert_eq!(h.state().tabs().len(), 1);
}

#[test]
fn quitting_asks_about_every_unsaved_project_by_name() {
    let (mut h, first, second) = two();
    close_requested(&mut h);
    h.run();
    assert_eq!(h.state().front(), second);
    h.get_by_label_contains("Untitled 2 has changes");
    h.get_by_label("Discard").click();
    h.run();
    assert!(
        !h.state().leaving(),
        "the first project was not asked about"
    );
    assert_eq!(h.state().front(), first);
    h.get_by_label("Untitled has changes you have not saved.");

    // Thinking better of it half way forgets what was agreed so far.
    h.get_by_label("Cancel").click();
    h.run();
    assert_eq!(h.state().tabs().len(), 2);
    close_requested(&mut h);
    h.run();
    for _ in 0..2 {
        assert!(!h.state().leaving());
        h.get_by_label("Discard").click();
        h.run();
    }
    assert!(h.state().leaving());
}

// -- new and open ------------------------------------------------------------

#[test]
fn opening_a_project_keeps_the_one_being_worked_on() {
    let dir = scratch("open");
    let (a, b) = (saved(&dir, "Ballad"), saved(&dir, "Waltz"));

    // Nothing to keep yet, so the first goes where the empty one was.
    let mut h = app(App::new());
    open(&mut h, &a);
    assert_eq!(names(&h), ["Ballad"]);
    open(&mut h, &b);
    assert_eq!(names(&h), ["Ballad", "Waltz"]);
    assert_eq!(h.state().session.document().tracks[0].name, "Waltz");

    // A file that is open already is gone to, not opened twice.
    open(&mut h, &a);
    assert_eq!(names(&h), ["Ballad", "Waltz"]);
    assert_eq!(h.state().project_name(), "Ballad");

    // And one that cannot be read changes nothing.
    let bad = dir.join("broken.applause");
    std::fs::write(&bad, "not a project").unwrap();
    open(&mut h, &bad);
    assert_eq!(names(&h), ["Ballad", "Waltz"]);
    assert!(
        h.state().status.contains("could not open"),
        "{}",
        h.state().status
    );
}

#[test]
fn with_the_preference_off_opening_replaces() {
    let dir = scratch("replace");
    let (a, b) = (saved(&dir, "Ballad"), saved(&dir, "Waltz"));
    let mut h = app(App::new());
    h.state_mut().settings.open_in_tabs = false;
    open(&mut h, &a);
    // Opening changes nothing in the song: not even a MIDI track that was
    // saved without an instrument gets one, as a new track would.
    assert!(!h.state().session.is_dirty());
    open(&mut h, &b);
    assert_eq!(names(&h), ["Waltz"]);
}

#[test]
fn a_project_is_not_saved_over_one_that_is_open() {
    let dir = scratch("save-over");
    let a = saved(&dir, "Ballad");
    let mut h = app(App::new());
    open(&mut h, &a);
    act(&mut h, "project.new-tab");
    add_track(&mut h, "x");
    h.state_mut().dispatch(vec![Intent::act_with(
        "project.save-as",
        Value::Text(a.display().to_string()),
    )]);
    h.run();
    assert!(h.state().session.path().is_none());
    assert!(
        h.state().status.contains("another tab"),
        "{}",
        h.state().status
    );
}

#[test]
fn every_open_project_is_autosaved() {
    let root = scratch("autosave");
    let mut start = App::demo(Shape::demo());
    start.autosave_in(root.clone());
    let mut h = app(start);
    act(&mut h, "project.new-tab");
    add_track(&mut h, "x");
    act(&mut h, "view.next-tab");
    written(&mut h);
    // The folders: beside them is what says that this window is there.
    let copies = || {
        let all = std::fs::read_dir(&root).unwrap().flatten();
        all.filter(|e| e.path().is_dir()).count()
    };
    assert_eq!(copies(), 2, "one copy for each project with unsaved work");

    // Throwing the second away throws its copy away.
    act(&mut h, "view.next-tab");
    act(&mut h, "project.close-tab");
    h.get_by_label("Discard").click();
    h.run();
    written(&mut h);
    assert_eq!(copies(), 1);
}

// -- the sound ---------------------------------------------------------------

/// About a second of callbacks. The demo's first clip is half a second away.
const SECOND: usize = 190;

/// Play `blocks` callbacks of a device driven by hand and return the loudest
/// sample.
fn hear(player: &mut applause_session::Player, blocks: usize) -> f32 {
    let mut out = vec![0.0f32; 512];
    let mut peak = 0.0f32;
    for _ in 0..blocks {
        player.play(&mut out, 2, 48_000.0);
        peak = out.iter().fold(peak, |m, s| m.max(s.abs()));
    }
    peak
}

#[test]
fn the_device_follows_the_tab_and_is_never_reopened() {
    let mut h = app(App::demo(Shape::demo()));
    let first = h.state().front();
    let cfg = *h.state().session.config();
    let (mut player, _input) = h.state_mut().session.open_device_by_hand(cfg);
    h.state_mut().session.transport(TransientCommand::Play);
    h.step();
    assert!(hear(&mut player, SECOND) > 0.01);

    let second = h.state_mut().new_tab();
    h.step();
    assert!(h.state().session.device().is_some());
    assert!(h.state().session_of(first).unwrap().device().is_none());
    hear(&mut player, 1);
    assert_eq!(hear(&mut player, SECOND), 0.0, "an empty project is silent");

    // The same player all along: nothing was closed.
    h.state_mut().switch_to(first);
    h.step();
    h.state_mut().session.transport(TransientCommand::Play);
    assert!(hear(&mut player, SECOND) > 0.01);

    // Closing the project that is playing hands the device on too.
    // Steps and not `run`: with a device open and the mixer showing, the app
    // glances at the meters ten times a second and so never settles.
    h.state_mut().close_tab(first);
    h.run_steps(4);
    h.get_by_label("Discard").click();
    h.run_steps(4);
    assert_eq!(h.state().front(), second);
    assert!(h.state().session.device().is_some());
    hear(&mut player, 4);
    assert_eq!(hear(&mut player, SECOND), 0.0);
}

#[test]
fn a_take_being_recorded_stays_in_the_project_it_was_recorded_in() {
    let mut h = app(App::new());
    let first = h.state().front();
    let cfg = applause_session::Config {
        max_in_channels: 1,
        ..*h.state().session.config()
    };
    let (mut player, mut input) = h.state_mut().session.open_device_by_hand(cfg);
    h.state_mut().session.set_inputs(vec![0]);
    for id in [
        "track.add-audio",
        "track.toggle-arm-selected",
        "transport.record",
    ] {
        h.state_mut().dispatch(vec![Intent::act(id)]);
        h.step();
    }
    assert!(h.state().session.document().tracks[0].arm);
    hear(&mut player, 8);
    h.state_mut().session.transport(TransientCommand::Play);
    for _ in 0..100 {
        for _ in 0..256 {
            let _ = input.push(0.5);
        }
        hear(&mut player, 1);
    }
    h.step();

    h.state_mut().new_tab();
    h.step();
    let was = h.state().session_of(first).unwrap();
    assert_eq!(was.document().tracks[0].audio_clips.len(), 1);
    assert!(h.state().session.document().tracks.is_empty());
    assert!(
        h.state().status.contains("the take is in Untitled"),
        "{}",
        h.state().status
    );
}

// -- copying between them ----------------------------------------------------

fn select(h: &mut Harness<'static, App>, f: impl FnOnce(&mut applause_edit::Selection)) {
    let mut sel = applause_edit::Selection::new();
    f(&mut sel);
    h.state_mut().dispatch(vec![Intent::Cursor(vec![
        Edit::Selection(sel),
        Edit::Focus(applause_edit::Focus::Arrange),
    ])]);
    h.run();
}

fn loudness(h: &mut Harness<'static, App>) -> f32 {
    let beat = applause_time::MusicalTime::BEAT;
    let (l, _) = h
        .state_mut()
        .session
        .bounce(applause_time::MusicalTime::ZERO, beat * 8);
    l.iter().fold(0.0, |m, s| m.max(s.abs()))
}

/// Ctrl+C in one tab, Ctrl+T, Ctrl+V: the keys a person presses. egui-winit
/// turns the two clipboard chords into events, so those are what is sent.
fn copy_into_a_new_tab(h: &mut Harness<'static, App>) {
    h.input_mut().events.push(egui::Event::Copy);
    h.run();
    h.key_press_modifiers(Modifiers::COMMAND, Key::T);
    h.run();
    assert!(h.state().session.document().tracks.is_empty());
    h.input_mut().events.push(egui::Event::Paste("x".into()));
    h.run();
}

#[test]
fn a_midi_clip_and_a_recording_are_copied_into_another_project() {
    let mut h = app(App::demo(Shape::demo()));
    // The demo's audio is takes held in memory, as a recording not saved yet
    // is.
    let (keys, gtr) = {
        let t = &h.state().session.document().tracks;
        (
            (t[0].id, t[0].clips[0].id),
            (t[1].id, t[1].audio_clips[0].id),
        )
    };
    select(&mut h, |s| s.select_clip(gtr.0, gtr.1));
    copy_into_a_new_tab(&mut h);
    let doc = h.state().session.document();
    assert_eq!(doc.tracks.len(), 1);
    assert_eq!(doc.tracks[0].name, "Gtr 2");
    assert_eq!(doc.tracks[0].audio_clips.len(), 1);
    assert!(loudness(&mut h) > 0.05, "the recording did not come along");

    // And a part, onto a track made for it, with an instrument to play it.
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::Tab);
    h.run();
    select(&mut h, |s| s.select_clip(keys.0, keys.1));
    copy_into_a_new_tab(&mut h);
    let doc = h.state().session.document();
    assert_eq!(doc.tracks[0].name, "Keys 1");
    assert!(!doc.tracks[0].clips[0].notes.is_empty());
    assert!(loudness(&mut h) > 0.001, "nothing plays it");
}

#[test]
fn a_track_is_copied_with_its_plugins_as_they_are_set() {
    use applause_model::plugin::{PluginCommand, PluginSlot};
    let mut h = app(App::demo(Shape::demo()));
    let track = h.state().session.document().tracks[0].id;
    h.state_mut()
        .dispatch(vec![Intent::Command(vec![PluginCommand::SetParam {
            track,
            slot: PluginSlot::Instrument,
            param: 0,
            value: 0.25,
        }
        .into()])]);
    select(&mut h, |s| s.select_track(track));
    let was = h.state().session.document().tracks[0].clone();
    copy_into_a_new_tab(&mut h);

    let now = h.state().session.document().tracks[0].clone();
    assert_eq!(now.name, was.name);
    let settings = |t: &applause_model::track::Track| -> Vec<_> {
        let all = t.instrument.iter().chain(&t.fx);
        all.map(|p| (p.plugin.clone(), p.params.clone(), p.bypass))
            .collect()
    };
    assert_eq!(settings(&now), settings(&was));
    assert!(settings(&now)[0].1.contains(&(0, 0.25)));
    assert_eq!(now.clips.len(), was.clips.len());
    // It went through a bus that is not here.
    assert_eq!(now.route, applause_model::routing::Route::Master);
    assert!(loudness(&mut h) > 0.001);
}

// -- two on screen -----------------------------------------------------------

/// Two demo projects side by side, the second in front, in the right pane.
fn side_by_side() -> (Harness<'static, App>, TabId, TabId) {
    let mut h = app(App::demo(Shape::demo()));
    let first = h.state().front();
    let mut session = h.state().session.beside();
    applause_studio::fixture::populate(&mut session, Shape::demo());
    let second = h.state_mut().add_tab(session);
    act(&mut h, "view.split-right");
    assert_eq!(h.state().beside(), Some(second));
    assert_eq!(
        h.state().front(),
        first,
        "splitting does not change projects"
    );
    h.run();
    (h, first, second)
}

/// Where a widget with an absolute id is, in a given project's pane.
fn in_pane(h: &Harness<'static, App>, project: TabId, id: impl Fn() -> egui::Id) -> egui::Pos2 {
    let id = applause_studio::pane::draw_as(Some(project), id);
    let found = h.ctx.read_response(id).expect("it is drawn in that pane");
    found.rect.center()
}

fn click(h: &mut Harness<'static, App>, at: egui::Pos2) {
    for pressed in [true, false] {
        h.input_mut().events.push(egui::Event::PointerMoved(at));
        h.input_mut().events.push(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        h.step();
    }
    h.run();
}

#[test]
fn a_press_in_the_other_pane_puts_it_in_front_and_is_still_the_press() {
    use applause_studio::arrange::chip_id;
    let (mut h, first, second) = side_by_side();
    let track = h.state().session.document().tracks[0].id;
    let muted = |h: &Harness<'static, App>, id: TabId| {
        h.state().session_of(id).unwrap().document().tracks[0].mute
    };

    // Both projects have a track 1 with a mute button on it. They are two
    // buttons.
    let left = in_pane(&h, first, || chip_id(track, 0));
    let right = in_pane(&h, second, || chip_id(track, 0));
    assert!(left.x < 640.0 && right.x > 640.0, "{left:?} {right:?}");

    click(&mut h, right);
    assert_eq!(h.state().front(), second, "the pane did not take the focus");
    assert!(muted(&h, second), "the click was spent on changing panes");
    assert!(!muted(&h, first));
    assert_eq!(h.state().beside(), Some(first), "and both stay on screen");

    click(&mut h, left);
    assert_eq!(h.state().front(), first);
    assert!(muted(&h, first));
}

#[test]
fn each_pane_zooms_and_scrolls_by_itself() {
    let (mut h, first, second) = side_by_side();
    let was = h.state().view.px_per_beat;
    // The wheel acts on what is under it, as everywhere, without a click.
    let over = in_pane(&h, second, || {
        applause_studio::arrange::chip_id(TrackId(1), 0)
    }) + egui::vec2(300.0, 0.0);
    h.input_mut().events.push(egui::Event::PointerMoved(over));
    h.step();
    h.input_mut().events.push(egui::Event::Zoom(1.5));
    h.step();
    h.run();
    assert_eq!(h.state().front(), first);
    assert_eq!(h.state().view.px_per_beat, was);
    act(&mut h, "view.next-tab");
    assert_eq!(h.state().front(), second);
    assert!(h.state().view.px_per_beat > was, "the zoom went nowhere");
}

#[test]
fn a_split_view_is_opened_from_a_tab_and_closed_from_a_pane() {
    let (mut h, first, second) = two();
    // `two` leaves the second in front.
    h.get_by_label("Tab: Untitled").click_secondary();
    h.run();
    h.get_by_label("Open in Split").click();
    h.run();
    assert_eq!(h.state().beside(), Some(first));

    // A third takes the place of the one in front, not of both.
    act(&mut h, "project.new-tab");
    let third = h.state().front();
    assert_eq!(h.state().split_view().unwrap().1, [third, first]);

    h.get_by_label("Hide Untitled").click();
    h.run();
    assert_eq!(h.state().split_view(), None);
    assert_eq!(h.state().front(), third);
    assert_eq!(h.state().tabs().len(), 3, "hidden is not closed");

    // With a project in the other pane closed, what is left has the window.
    h.state_mut().open_beside(second);
    h.run();
    h.state_mut().close_tab(third);
    h.run();
    assert_eq!(h.state().split_view(), None);
    assert_eq!(h.state().front(), second);
}

#[test]
fn both_panes_can_have_their_own_piano_roll() {
    use applause_studio::app::Layout;
    let (mut h, first, second) = side_by_side();
    for id in [first, second] {
        h.state_mut().switch_to(id);
        let (track, clip) = {
            let t = &h.state().session.document().tracks[0];
            (t.id, t.clips[0].id)
        };
        select(&mut h, |s| s.select_clip(track, clip));
        h.state_mut().layout = Layout::Split;
        h.run();
    }
    for id in [first, second] {
        let fit = in_pane(&h, id, || {
            applause_studio::piano::zoom_id(TrackId(1), "fit")
        });
        assert_eq!(fit.x < 640.0, id == first);
    }
}

#[test]
fn the_question_about_unsaved_work_is_not_waved_away_by_the_other_pane() {
    let (mut h, first, second) = side_by_side();
    h.state_mut().close_tab(first);
    h.run();
    let right = in_pane(&h, second, || {
        applause_studio::arrange::chip_id(TrackId(1), 0)
    });
    click(&mut h, right);
    assert_eq!(h.state().guard, Some(Pending::CloseTab(first)));
    assert_eq!(h.state().front(), first);
}

#[test]
fn a_drag_begun_in_the_other_pane_moves_that_panes_clip() {
    let (mut h, first, second) = side_by_side();
    let starts = |h: &Harness<'static, App>, id: TabId| {
        h.state().session_of(id).unwrap().document().tracks[0].clips[0].start
    };
    let was = starts(&h, first);
    // The first clip begins at bar 1, right of the headers; its middle is a
    // row's height down from the chips' own row top.
    let chip = in_pane(&h, second, || {
        applause_studio::arrange::chip_id(TrackId(1), 0)
    });
    let from = chip + egui::vec2(170.0 + 30.0, -16.0);
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    h.input_mut().events.push(egui::Event::PointerMoved(from));
    h.step();
    h.input_mut().events.push(button(from, true));
    h.step();
    let per_beat = h.state().view.px_per_beat;
    for beats in [0.5, 1.0, 2.0] {
        let at = from + egui::vec2(per_beat * beats, 0.0);
        h.input_mut().events.push(egui::Event::PointerMoved(at));
        h.step();
    }
    let to = from + egui::vec2(per_beat * 2.0, 0.0);
    h.input_mut().events.push(button(to, false));
    h.run();
    assert_eq!(h.state().front(), second);
    assert_eq!(starts(&h, first), was, "the other project's clip moved");
    assert_eq!(
        starts(&h, second),
        was + applause_time::MusicalTime::BEAT * 2
    );
}

/// What is heard of an input is the machine's: a project opened in a tab of
/// its own, or split beside this one, hears inputs as this one does — before
/// it has ever been in front, and after the setting changes while it is not.
#[test]
fn a_project_in_another_tab_hears_inputs_as_the_machine_is_set_to() {
    let mut h = app(App::demo(Shape::demo()));
    let first = h.state().front();
    assert!(!h.state().session.record_plan().monitor);
    act(&mut h, "audio.toggle-monitor");
    assert!(h.state().session.record_plan().monitor);

    // Made beside this one and not gone to.
    let beside = h.state().session.beside();
    let background = h.state_mut().add_tab(beside);
    h.step();
    assert!(
        h.state().session_of(background).unwrap().record_plan().monitor,
        "a tab that has never been in front"
    );
    // And one gone to.
    let second = h.state_mut().new_tab();
    h.step();
    assert!(h.state().session.record_plan().monitor);

    // Switched off here, it is off there, without going there.
    act(&mut h, "audio.toggle-monitor");
    h.step();
    for id in [first, background] {
        assert!(!h.state().session_of(id).unwrap().record_plan().monitor);
    }
    let _ = second;
}

#[test]
fn closing_the_window_while_recording_does_not_throw_the_take_away() {
    let dir = scratch("quit-recording");
    let mut h = app(App::new());
    let cfg = applause_session::Config {
        max_in_channels: 1,
        ..*h.state().session.config()
    };
    let (mut player, mut input) = h.state_mut().session.open_device_by_hand(cfg);
    h.state_mut().session.set_inputs(vec![0]);
    for id in ["track.add-audio", "track.toggle-arm-selected", "transport.record"] {
        h.state_mut().dispatch(vec![Intent::act(id)]);
        h.step();
    }
    h.state_mut().session.save(&dir.join("Take.applause")).expect("saves");
    assert!(!h.state().session.is_dirty());
    hear(&mut player, 8);
    h.state_mut().session.transport(TransientCommand::Play);
    for _ in 0..100 {
        for _ in 0..256 {
            let _ = input.push(0.5);
        }
        hear(&mut player, 1);
    }
    h.step();

    close_requested(&mut h);
    h.run_steps(4);
    assert!(!h.state().leaving(), "closed over a take still being recorded");
}

#[test]
fn saving_a_1_0_project_asks_where_and_leaves_the_original_alone() {
    let dir = scratch("import-save");
    let old =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../model/tests/fixtures/1.0/song.json");
    let song = dir.join("song.json");
    std::fs::copy(&old, &song).unwrap();
    let before = std::fs::read(&song).unwrap();

    let mut h = app(App::new());
    open(&mut h, &song);
    add_track(&mut h, "new");
    h.key_press_modifiers(Modifiers::COMMAND, Key::S);
    h.run();
    assert!(std::fs::read(&song).unwrap() == before, "the 1.0 file was overwritten");
    assert!(h.state().files.is_some(), "Save should have asked where");
}

// -- saving beside the window ------------------------------------------------

/// A project with a sound in it that a save cannot read until it is given it:
/// see `applause-session`'s `tests/saving.rs`.
#[cfg(unix)]
fn held_up(dir: &std::path::Path) -> (Harness<'static, App>, impl FnOnce() + use<>) {
    use applause_model::clip::{AudioSource, ClipCommand};
    let sound = dir.join("vox.wav");
    let mut h = app(App::new());
    let session = &mut h.state_mut().session;
    let track = session.ids().track();
    session.edit(TrackCommand::Add {
        id: track,
        kind: TrackKind::Audio,
        name: "vox".into(),
    });
    session.edit(ClipCommand::AddAudio {
        track,
        clip: applause_model::ids::ClipId(2),
        source: AudioSource::File(sound.clone()),
        start: applause_time::MusicalTime::ZERO,
        len: applause_time::MusicalTime::BEAT,
        offset_samples: 0,
    });
    let made = std::process::Command::new("mkfifo").arg(&sound).status();
    assert!(made.expect("mkfifo").success());
    h.step();
    (h, move || std::fs::write(&sound, b"a sound").unwrap())
}

#[cfg(unix)]
#[test]
fn closing_the_window_waits_for_a_save() {
    let dir = scratch("close-saving");
    let (mut h, give) = held_up(&dir);
    let path = dir.join("Song.applause");
    h.state_mut().dispatch(vec![Intent::act_with(
        "project.save-as",
        Value::Text(path.display().to_string()),
    )]);
    h.step();
    assert_eq!(h.state().status, "Saving Song.applause…");
    // The window goes on meanwhile.
    assert!(h.state().session.writes_pending() && !path.exists());

    close_requested(&mut h);
    h.step();
    h.step();
    assert!(h.state().held.is_some() && h.state().guard.is_none());
    assert!(!h.state().leaving(), "it closed over the top of the save");

    give();
    written(&mut h);
    assert!(path.is_file());
    assert_eq!(h.state().status, "Saved Song.applause");
    assert!(h.state().leaving(), "and then it closes");
}

#[cfg(unix)]
#[test]
fn what_is_done_during_a_save_is_asked_about_after_it() {
    let dir = scratch("edited-saving");
    let (mut h, give) = held_up(&dir);
    h.state_mut().dispatch(vec![Intent::act_with(
        "project.save-as",
        Value::Text(dir.join("Song.applause").display().to_string()),
    )]);
    h.state_mut().dispatch(vec![Intent::act("track.add-midi")]);
    let front = h.state().front();
    h.state_mut().close_tab(front);
    h.step();
    assert!(h.state().held.is_some());
    give();
    written(&mut h);
    assert_eq!(h.state().guard, Some(applause_studio::guard::Pending::CloseTab(front)));
    assert_eq!(tracks(&h, front), 2);
}

#[test]
fn a_save_that_fails_on_the_way_out_keeps_the_project() {
    let dir = scratch("failed-saving").join("gone");
    std::fs::create_dir_all(&dir).unwrap();
    let path = saved(&dir, "Ballad");
    let mut h = app(App::new());
    open(&mut h, &path);
    add_track(&mut h, "more");
    std::fs::remove_dir_all(&dir).unwrap();
    close_requested(&mut h);
    h.run();
    h.get_by_label("Save").click();
    // It is written at once or takes a moment, and is drawn meanwhile.
    h.run_steps(4);
    written(&mut h);
    assert!(!h.state().leaving());
    assert!(h.state().session.is_dirty());
    assert!(
        h.state().status.contains("could not save"),
        "{}",
        h.state().status
    );
}

#[test]
fn the_strip_of_the_whole_song_is_of_the_one_in_front() {
    use applause_model::clip::ClipCommand;
    use applause_time::MusicalTime;
    let mut a = App::new();
    a.mixer = false;
    let mut h = app(a);
    // Both changed as often as each other: a long song, and a short one.
    let end = |h: &mut Harness<'static, App>, bars: i64| {
        let ids = h.state_mut().session.ids();
        let (track, clip) = (ids.track(), ids.clip());
        let (start, len) = (MusicalTime::note(1) * (bars - 1), MusicalTime::note(1));
        h.state_mut().dispatch(vec![Intent::Command(vec![
            TrackCommand::Add { id: track, kind: TrackKind::Midi, name: "One".into() }.into(),
            ClipCommand::AddMidi { track, clip, start, len }.into(),
        ])]);
        h.run();
        let strip = h.ctx.read_response(applause_studio::overview::strip_id());
        click(h, strip.expect("it is there").rect.center());
        h.state().view.origin.beats() / 4.0
    };
    assert!(end(&mut h, 400) > 100.0);
    h.key_press_modifiers(Modifiers::COMMAND, Key::T);
    h.run();
    let origin = end(&mut h, 8);
    assert!(origin < 20.0, "it was as long as the other: {origin}");
}
