//! **The node graph with a hand on the mouse**: a channel's chain changed in it,
//! the project's routing found in it, and pictures of both.

use applause_studio_shared as _;

use applause_model::document::Command;
use applause_model::ids::{ProcessorId, TrackId};
use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot, ShaperId};
use applause_model::routing::{Route, RoutingCommand};
use applause_model::split::Within;
use applause_model::track::{TrackCommand, TrackKind};
use applause_studio::graph::plan::What;
use applause_studio::graph::{gap_id, level_id, node_id, port_id, Scene};
use applause_studio::theme::Theme;
use applause_studio::{App, Intent};
use egui::{vec2, Event, Id, Key, Modifiers, PointerButton, Pos2, Vec2};
use egui_kittest::{kittest::Queryable, Harness};

type Win = Harness<'static, App>;

const T: TrackId = TrackId(1);
const DRUMS: TrackId = TrackId(5);
const SPLIT: u64 = 40;
const LOW: Within = Within { split: ProcessorId(SPLIT), part: 0 };
const HIGH: Within = Within { part: 1, ..LOW };

/// These on `track`, each at its end, and then in the part it says.
fn chain(track: TrackId, from: usize, all: &[(u64, BuiltinId, Option<Within>)]) -> Vec<Command> {
    let insert = all.iter().enumerate().map(|(n, (id, plugin, _))| {
        let (slot, id) = (PluginSlot::Fx(from + n), ProcessorId(*id));
        PluginCommand::Insert { track, slot, id, plugin: PluginRef::Builtin(*plugin) }.into()
    });
    let place = all.iter().enumerate().filter(|(_, p)| p.2.is_some()).map(|(n, p)| {
        PluginCommand::PlaceFx { track, from: from + n, within: p.2, to: 9 }.into()
    });
    insert.chain(place).collect()
}

fn window(app: App, size: Vec2) -> Win {
    let mut h = Harness::builder()
        .with_size(size)
        .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
    applause_studio::app::setup(&h.ctx);
    h.run();
    h
}

/// The graph of a track with a split that has a compressor on its low band and
/// a chorus on its high, and a gain after it.
fn app() -> Win {
    let mut a = App::new();
    a.mixer = false;
    let (kind, name) = (TrackKind::Audio, "drums".into());
    let mut cmds: Vec<Command> = vec![TrackCommand::Add { id: T, kind, name }.into()];
    cmds.extend(chain(T, 0, &[
        (SPLIT, BuiltinId::Split, None),
        (41, BuiltinId::Compressor, Some(LOW)),
        (42, BuiltinId::Chorus, Some(HIGH)),
        (43, BuiltinId::Gain, None),
    ]));
    a.session.edit_all(cmds);
    a.graphing.open = true;
    a.graph.look_at(Scene::Channel(T));
    window(a, vec2(1280.0, 800.0))
}

fn there(h: &Win) -> Vec<(u64, Option<u8>)> {
    let t = h.state().session.document().track(T).unwrap();
    t.fx.iter().map(|p| (p.id.0, p.within.map(|w| w.part))).collect()
}

fn at(h: &Win, id: Id) -> Pos2 {
    h.ctx.read_response(id).unwrap_or_else(|| panic!("no {id:?}")).rect.center()
}

fn fx(i: usize) -> Id {
    node_id(What::Plugin(PluginSlot::Fx(i)))
}

fn button(h: &mut Win, pos: Pos2, pressed: bool, modifiers: Modifiers) {
    let button = PointerButton::Primary;
    h.event(Event::PointerButton { pos, button, pressed, modifiers });
    h.step();
}

fn drag(h: &mut Win, from: Pos2, to: Pos2) {
    h.hover_at(from);
    h.step();
    button(h, from, true, Modifiers::NONE);
    for k in 1..=4 {
        h.hover_at(from + (to - from) * k as f32 / 4.0);
        h.step();
    }
    button(h, to, false, Modifiers::NONE);
    h.run();
}

fn click(h: &mut Win, pos: Pos2) {
    h.hover_at(pos);
    h.step();
    button(h, pos, true, Modifiers::NONE);
    button(h, pos, false, Modifiers::NONE);
    h.run();
}

fn choose(h: &mut Win, what: &str) {
    h.event(Event::Text(what.into()));
    h.run();
    h.key_press(Key::Enter);
    h.run();
}

const START: [(u64, Option<u8>); 4] = [(40, None), (41, Some(0)), (42, Some(1)), (43, None)];

// The gaps, in the order of the drawing: before the split, low before and after
// the compressor, high before and after the chorus, before the gain, the end.

#[test]
fn a_box_is_dragged_to_any_gap_and_undone() {
    let mut h = app();
    assert_eq!(there(&h), START);
    let (gain, high) = (at(&h, fx(3)), at(&h, gap_id(3)));
    drag(&mut h, gain, high);
    assert_eq!(there(&h), [(40, None), (41, Some(0)), (43, Some(1)), (42, Some(1))]);
    // The drawing has moved with it.
    let (gain, first) = (at(&h, fx(2)), at(&h, gap_id(0)));
    drag(&mut h, gain, first);
    assert_eq!(there(&h), [(43, None), (40, None), (41, Some(0)), (42, Some(1))]);
    // Let go far from any gap, it is where it was.
    let gain = at(&h, fx(0));
    drag(&mut h, gain, gain + vec2(0.0, 150.0));
    assert_eq!(there(&h)[0], (43, None));
    for _ in 0..2 {
        h.state_mut().dispatch(vec![Intent::act("edit.undo")]);
    }
    h.run();
    assert_eq!(there(&h), START);
}

#[test]
fn one_is_added_in_the_gap_that_was_clicked() {
    let mut h = app();
    // Before the gain, on the strip.
    let gap = at(&h, gap_id(5));
    click(&mut h, gap);
    choose(&mut h, "reverb");
    let now = there(&h);
    assert_eq!(now.iter().map(|p| p.1).collect::<Vec<_>>(), [None, Some(0), Some(1), None, None]);
    assert_eq!(now[4].0, 43);
    // First on the low band.
    let gap = at(&h, gap_id(1));
    click(&mut h, gap);
    choose(&mut h, "delay");
    let now = there(&h);
    assert_eq!((now[1].1, now[2]), (Some(0), (41, Some(0))));
}

#[test]
fn a_click_opens_it_and_its_dot_switches_it_off() {
    let mut h = app();
    h.get_by_label("Compressor on, in the graph").click();
    h.run();
    assert!(h.state().session.document().track(T).unwrap().fx[1].bypass);
    assert!(!h.state().editors.contains(&ProcessorId(41)));
    let gain = at(&h, fx(3));
    click(&mut h, gain);
    assert!(h.state().editors.contains(&ProcessorId(43)));
}

#[test]
fn a_box_goes_to_another_track_in_the_mixer_under_it() {
    let mut h = app();
    h.state_mut().mixer = true;
    let id = TrackId(2);
    let (kind, name) = (TrackKind::Audio, "other".into());
    h.state_mut().session.edit(TrackCommand::Add { id, kind, name });
    h.set_size(vec2(1280.0, 1400.0));
    h.run();
    let slot = at(&h, applause_studio::rack::slot_id(id, 0));
    let gain = at(&h, fx(3));
    drag(&mut h, gain, slot);
    assert_eq!(there(&h), START[..3]);
    assert_eq!(h.state().session.document().track(id).unwrap().fx[0].id.0, 43);
}

#[test]
fn an_effect_for_notes_goes_only_among_the_notes() {
    let mut a = App::mix();
    a.mixer = false;
    let shaper = |id| (id, BuiltinId::Shaper(ShaperId::Chord), None);
    a.session.edit_all(chain(T, 2, &[shaper(50), shaper(51)]));
    a.graphing.open = true;
    a.graph.look_at(Scene::Channel(T));
    let mut h = window(a, vec2(1600.0, 800.0));
    let ids = |h: &Win| there(h).iter().map(|p| p.0).filter(|id| *id >= 50).collect::<Vec<_>>();
    let notes = |h: &Win, id: u64| {
        let t = h.state().session.document().track(T).unwrap();
        at(h, fx(t.fx.iter().position(|p| p.id.0 == id).unwrap()))
    };
    assert_eq!(ids(&h), [50, 51]);
    // Onto the end of the sound's chain there is no gap for it.
    let before = there(&h);
    let (from, end) = (notes(&h, 51), at(&h, gap_id(5)));
    drag(&mut h, from, end);
    assert_eq!(there(&h), before);
    let (from, first) = (notes(&h, 51), at(&h, gap_id(0)));
    drag(&mut h, from, first);
    assert_eq!(ids(&h), [51, 50]);
}

#[test]
fn from_the_project_to_a_channel_and_on_along_its_wires() {
    let mut a = App::mix();
    a.mixer = false;
    let mut h = window(a, vec2(1280.0, 900.0));
    h.get_by_label("Graph").click();
    h.run();
    assert_eq!(h.state().graph.scene(), Scene::Project);
    let bus = h.state().session.document().tracks.iter().find(|t| t.name == "Keys bus").unwrap().id;
    let pos = at(&h, node_id(What::Channel(T)));
    click(&mut h, pos);
    assert!(h.state().driver.edit.selection.tracks().contains(T));
    // Twice, all in one frame, a while after the first.
    h.run_steps(8);
    for pressed in [true, false, true, false] {
        let button = PointerButton::Primary;
        h.input_mut().events.push(Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE });
    }
    h.run();
    assert_eq!(h.state().graph.scene(), Scene::Channel(T));
    let to = node_id(What::To(Route::Track(bus)));
    let pos = at(&h, to);
    click(&mut h, pos);
    assert_eq!(h.state().graph.scene(), Scene::Channel(bus));
    // The one it is of is taken away.
    h.state_mut().session.edit(TrackCommand::Remove { id: bus });
    h.run();
    assert_eq!(h.state().graph.scene(), Scene::Project);
}

#[test]
fn the_verb_is_about_the_selected_channel() {
    let mut a = App::mix();
    a.driver.edit.selection.select_track(TrackId::MASTER);
    a.dispatch(vec![Intent::act("graph.track")]);
    assert!(a.graphing.open);
    assert_eq!(a.graph.scene(), Scene::Channel(TrackId::MASTER));
}

#[test]
fn it_is_zoomed_about_the_pointer_and_moved_by_the_ground() {
    let mut h = app();
    let gain = at(&h, fx(3));
    h.hover_at(gain);
    h.step();
    h.event(Event::Zoom(1.25));
    h.run();
    assert!(at(&h, fx(3)).distance(gain) < 1.0);
    let ground = gain + vec2(0.0, 120.0);
    drag(&mut h, ground, ground + vec2(-80.0, 20.0));
    let now = at(&h, fx(3)) - gain;
    assert!((now - vec2(-80.0, 20.0)).length() < 8.0, "{now:?}");
    h.get_by_label("Fit").click();
    h.run();
    assert!(at(&h, fx(0)).x < gain.x);
}

/// The project of the mix: who goes where, and its sends.
fn project() -> Win {
    let mut a = App::mix();
    a.mixer = false;
    a.graphing.open = true;
    window(a, vec2(1280.0, 900.0))
}

fn track(h: &Win, id: TrackId) -> applause_model::track::Track {
    h.state().session.document().track(id).unwrap().clone()
}

fn named(h: &Win, name: &str) -> TrackId {
    let doc = h.state().session.document();
    doc.tracks.iter().find(|t| t.name == name).unwrap().id
}

fn sends(h: &Win, id: TrackId) -> Vec<(TrackId, f32, bool)> {
    track(h, id).sends.iter().map(|s| (s.dest, s.level_db, s.pre)).collect()
}

fn channel(h: &Win, id: TrackId) -> Pos2 {
    at(h, node_id(What::Channel(id)))
}

#[test]
fn an_output_and_a_new_send_are_dragged_from_the_dots() {
    let mut h = project();
    let (keys, verb) = (named(&h, "Keys bus"), named(&h, "Reverb"));
    let (from, to) = (at(&h, port_id(DRUMS, true)), channel(&h, keys));
    drag(&mut h, from, to);
    assert_eq!(track(&h, DRUMS).route, Route::Track(keys));
    h.state_mut().dispatch(vec![Intent::act("edit.undo")]);
    h.run();
    assert_eq!(track(&h, DRUMS).route, Route::Master);

    let (from, to) = (at(&h, port_id(DRUMS, false)), channel(&h, verb));
    drag(&mut h, from, to);
    assert_eq!(sends(&h, DRUMS), [(verb, 0.0, false)]);
    // Not to the master, not where it would feed back, not to itself.
    let refused = [(DRUMS, false, TrackId::MASTER), (keys, true, T), (keys, false, keys)];
    for (from, output, to) in refused {
        let (from, to) = (at(&h, port_id(from, output)), channel(&h, to));
        drag(&mut h, from, to);
    }
    assert_eq!((track(&h, keys).route, sends(&h, keys)), (Route::Master, vec![]));
    assert_eq!(sends(&h, DRUMS).len(), 1);
}

#[test]
fn a_send_is_taken_by_its_wire_to_another_channel_or_off() {
    let mut h = project();
    let (keys, verb) = (named(&h, "Keys bus"), named(&h, "Reverb"));
    let tune = TrackId(3);
    assert_eq!(sends(&h, tune), [(verb, -8.0, false)]);
    // Near its start, left of its level.
    let on_it = |h: &Win| at(h, port_id(tune, false)) + vec2(18.0, 0.0);
    let (from, to) = (on_it(&h), channel(&h, keys));
    drag(&mut h, from, to);
    assert_eq!(sends(&h, tune), [(keys, -8.0, false)]);
    // A little way is no way.
    let from = on_it(&h);
    drag(&mut h, from, from + vec2(12.0, 12.0));
    assert_eq!(sends(&h, tune).len(), 1);
    let from = on_it(&h);
    drag(&mut h, from, from + vec2(10.0, 160.0));
    assert_eq!(sends(&h, tune), []);
}

#[test]
fn the_level_of_a_send_is_dragged_on_its_wire_in_one_step() {
    let mut h = project();
    let (tune, verb) = (TrackId(3), named(&h, "Reverb"));
    let level = at(&h, level_id(tune, verb));
    drag(&mut h, level, level - vec2(0.0, 20.0));
    let now = sends(&h, tune)[0].1;
    assert!(now > -6.0 && now < 0.0, "{now}");
    h.state_mut().dispatch(vec![Intent::act("edit.undo")]);
    h.run();
    assert_eq!(sends(&h, tune)[0].1, -8.0);
}

fn picture(seen: &mut egui_kittest::SnapshotResults, name: &str, app: App) {
    let mut h = Harness::builder()
        .with_size(vec2(1200.0, 640.0))
        .with_pixels_per_point(2.0)
        .wgpu()
        .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
    applause_studio::app::setup(&h.ctx);
    h.run_steps(4);
    seen.add(h.try_snapshot(name));
}

fn mix(scene: Scene, theme: Theme) -> App {
    let mut a = App::mix();
    a.mixer = false;
    a.settings.theme = theme;
    let from = a.session.document().track(DRUMS).unwrap().fx.len();
    let mut cmds = chain(DRUMS, from, &[
        (SPLIT, BuiltinId::Split, None),
        (41, BuiltinId::Saturator, Some(LOW)),
        (42, BuiltinId::Compressor, Some(HIGH)),
        (43, BuiltinId::Reverb, Some(HIGH)),
        (44, BuiltinId::Limiter, None),
    ]);
    let doc = a.session.document();
    let verb = doc.tracks.iter().find(|t| t.name == "Reverb").unwrap().id;
    let bass = TrackId(2);
    cmds.push(RoutingCommand::AddSend { id: DRUMS, dest: verb, level_db: -14.0, pre: true }.into());
    let slot = PluginSlot::Fx(1);
    cmds.push(PluginCommand::SetSidechain { track: bass, slot, source: DRUMS }.into());
    let slot = PluginSlot::Fx(from + 2);
    cmds.push(PluginCommand::SetSidechain { track: DRUMS, slot, source: bass }.into());
    a.session.edit_all(cmds);
    a.graphing.open = true;
    a.graph.look_at(scene);
    a
}

#[test]
fn pictures_of_a_channel_and_of_the_project() {
    let mut seen = egui_kittest::SnapshotResults::new();
    picture(&mut seen, "graph-channel", mix(Scene::Channel(DRUMS), Theme::Dark));
    picture(&mut seen, "graph-project", mix(Scene::Project, Theme::Dark));
    picture(&mut seen, "graph-project-light", mix(Scene::Project, Theme::Light));
}
