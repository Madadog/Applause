//! **A split with a hand on the mouse**: its parts in the mixer strip, and its
//! window.

mod rig;

use applause_studio_shared as _;

use applause_model::document::Command;
use applause_model::ids::{ProcessorId, TrackId};
use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
use applause_model::split::Within;
use applause_model::track::{TrackCommand, TrackKind};
use applause_session::effects::split::{param, Field, Split as S, Way};
use applause_session::Point;
use applause_studio::rack::slot_id;
use applause_studio::theme::Theme;
use applause_studio::{ears, App};
use egui::{vec2, Event, Key, Modifiers, PointerButton, Pos2};
use egui_kittest::{kittest::Queryable, Harness};
use rig::{Rig, CHORDS, DRUMS};

type Win = Harness<'static, App>;

const T: TrackId = TrackId(1);
const SPLIT: u64 = 40;

fn low() -> Within {
    Within { split: ProcessorId(SPLIT), part: 0 }
}

fn high() -> Within {
    Within { part: 1, ..low() }
}

/// These on `track`, each at its end, and then in the part it says.
fn chain(track: TrackId, from: usize, all: &[(u64, BuiltinId, Option<Within>)]) -> Vec<Command> {
    let insert = all.iter().enumerate().map(|(n, (id, plugin, _))| {
        let (slot, id) = (PluginSlot::Fx(from + n), ProcessorId(*id));
        PluginCommand::Insert { track, slot, id, plugin: PluginRef::Builtin(*plugin) }.into()
    });
    // In the order they are listed in, nothing moves in the list.
    let place = all.iter().enumerate().filter(|(_, p)| p.2.is_some()).map(|(n, p)| {
        PluginCommand::PlaceFx { track, from: from + n, within: p.2, to: 9 }.into()
    });
    insert.chain(place).collect()
}

/// A split with a compressor on its low band and a chorus on its high, and a
/// gain after it. The rows: split, low, compressor, high, chorus, gain, insert.
fn app() -> Win {
    let mut a = App::new();
    a.mixer = true;
    let (kind, name) = (TrackKind::Audio, "drums".into());
    let mut cmds: Vec<Command> = vec![TrackCommand::Add { id: T, kind, name }.into()];
    cmds.extend(chain(T, 0, &[
        (SPLIT, BuiltinId::Split, None),
        (41, BuiltinId::Compressor, Some(low())),
        (42, BuiltinId::Chorus, Some(high())),
        (43, BuiltinId::Gain, None),
    ]));
    a.session.edit_all(cmds);
    let size = vec2(1280.0, 900.0);
    let mut h = Harness::builder().with_size(size).build_ui_state(|ui, app: &mut App| app.frame(ui), a);
    applause_studio::app::setup(&h.ctx);
    h.run();
    h
}

fn there(h: &Win) -> Vec<(u64, Option<u8>)> {
    let t = h.state().session.document().track(T).unwrap();
    t.fx.iter().map(|p| (p.id.0, p.within.map(|w| w.part))).collect()
}

fn at(h: &Win, row: usize, down: f32) -> Pos2 {
    let r = h.ctx.read_response(slot_id(T, row)).unwrap_or_else(|| panic!("no row {row}")).rect;
    r.min + vec2(r.width() * 0.6, r.height() * down)
}

fn button(h: &mut Win, pos: Pos2, pressed: bool) {
    let button = PointerButton::Primary;
    h.event(Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE });
    h.step();
}

fn drag(h: &mut Win, from: Pos2, to: Pos2) {
    h.hover_at(from);
    h.step();
    button(h, from, true);
    for k in 1..=4 {
        h.hover_at(from + (to - from) * k as f32 / 4.0);
        h.step();
    }
    button(h, to, false);
    h.run();
}

fn click(h: &mut Win, pos: Pos2) {
    h.hover_at(pos);
    h.step();
    button(h, pos, true);
    button(h, pos, false);
    h.run();
}

fn choose(h: &mut Win, what: &str) {
    h.event(Event::Text(what.into()));
    h.run();
    h.key_press(Key::Enter);
    h.run();
}

const START: [(u64, Option<u8>); 4] = [(40, None), (41, Some(0)), (42, Some(1)), (43, None)];

#[test]
fn an_effect_is_dragged_into_a_part_and_out_again() {
    let mut h = app();
    assert_eq!(there(&h), START);
    // The gain onto the head of the high band, which is before the chorus.
    let (gain, head) = (at(&h, 5, 0.5), at(&h, 3, 0.5));
    drag(&mut h, gain, head);
    assert_eq!(there(&h), [(40, None), (41, Some(0)), (43, Some(1)), (42, Some(1))]);
    // Under the compressor, on the low band.
    let (gain, under) = (at(&h, 4, 0.5), at(&h, 2, 0.8));
    drag(&mut h, gain, under);
    assert_eq!(there(&h), [(40, None), (41, Some(0)), (43, Some(0)), (42, Some(1))]);
    // And to the end of the strip.
    let (gain, end) = (at(&h, 3, 0.5), at(&h, 6, 0.5));
    drag(&mut h, gain, end);
    assert_eq!(there(&h), START);
    // A split dropped among its own is where it was.
    let (split, own) = (at(&h, 0, 0.5), at(&h, 4, 0.2));
    drag(&mut h, split, own);
    assert_eq!(there(&h), START);
    let (split, end) = (at(&h, 0, 0.5), at(&h, 6, 0.5));
    drag(&mut h, split, end);
    assert_eq!(there(&h), [(43, None), (40, None), (41, Some(0)), (42, Some(1))]);
}

#[test]
fn one_is_added_to_a_part_and_another_put_in_its_place() {
    let mut h = app();
    let head = at(&h, 1, 0.5);
    click(&mut h, head);
    choose(&mut h, "reverb");
    let now = there(&h);
    let new = now[2].0;
    assert_eq!(now, [(40, None), (41, Some(0)), (new, Some(0)), (42, Some(1)), (43, None)]);
    // Instead of the last on the low band, and not first on the next.
    h.state_mut().dispatch(vec![applause_studio::Intent::Fill(T, PluginSlot::Fx(2))]);
    h.run();
    choose(&mut h, "delay");
    let now = there(&h);
    assert_ne!(now[2].0, new);
    assert_eq!(now.iter().map(|p| p.1).collect::<Vec<_>>(), [None, Some(0), Some(0), Some(1), None]);
    let t = h.state().session.document().track(T).unwrap().clone();
    assert!(matches!(t.fx[2].plugin, PluginRef::Builtin(BuiltinId::Delay)));
}

#[test]
fn the_window_moves_the_crossover_and_has_the_effects_of_every_part() {
    let mut h = app();
    h.state_mut().editors.push(ProcessorId(SPLIT));
    h.run_steps(4);
    let value = |h: &Win, id: u32| {
        let t = h.state().session.document().track(T).unwrap();
        t.fx[0].params.iter().find(|(p, _)| *p == id).map(|(_, v)| *v)
    };
    let from = h.get_by_label("crossover 1 handle").rect().center();
    drag(&mut h, from, from + vec2(60.0, 0.0));
    assert!(value(&h, S::CROSS[0]).unwrap() > 250.0);
    h.get_by_label("High hear alone").click();
    h.run_steps(3);
    assert_eq!(value(&h, param(1, Field::Alone)), Some(1.0));
    h.get_by_label("Compressor on").click();
    h.run_steps(3);
    assert!(h.state().session.document().track(T).unwrap().fx[1].bypass);
    h.get_by_label("Add an effect to High").click();
    h.run_steps(3);
    choose(&mut h, "reverb");
    assert_eq!(there(&h)[3].1, Some(1));
    // As middle and sides there is nothing to drag, and the same are on them.
    let (track, slot, value) = (T, PluginSlot::Fx(0), Way::MidSide as u8 as f64);
    h.state_mut().session.edit(PluginCommand::SetParam { track, slot, param: S::WAY, value });
    h.run_steps(3);
    assert!(h.query_by_label("crossover 1 handle").is_none());
    h.get_by_label("Add an effect to Sides");
    h.get_by_label("Open Compressor").click();
    h.run_steps(3);
    assert!(h.state().editors.contains(&ProcessorId(41)));
}

#[test]
fn the_first_on_a_part_hears_that_part() {
    let mut h = app();
    let from = at(&h, 5, 0.5);
    let to = at(&h, 4, 0.8);
    drag(&mut h, from, to);
    let doc = h.state().session.document();
    let sides = |id: u64| ears::sides(doc, ProcessorId(id));
    let after = |id: u64| Point::After(T, ProcessorId(id));
    let split = ProcessorId(SPLIT);
    assert_eq!(sides(SPLIT), [Point::Input(T), after(SPLIT)]);
    assert_eq!(sides(42), [Point::Part(T, split, 1), after(42)]);
    assert_eq!(sides(43), [after(42), after(43)]);
}

#[test]
fn the_window_with_the_mix_going_through_it() {
    let mut seen = egui_kittest::SnapshotResults::new();
    let three = [(S::WAY, Way::Three as u8 as f32), (param(1, Field::Level), -4.0)];
    let sides = [(S::WAY, Way::MidSide as u8 as f32), (param(1, Field::Level), 3.0)];
    for (name, track, sets, theme) in [
        ("face-split-dark", DRUMS, &three, Theme::Dark),
        ("face-split-light", CHORDS, &sides, Theme::Light),
    ] {
        let mut rig = Rig::new(track, BuiltinId::Split, sets, theme);
        let split = rig.processor;
        let session = &mut rig.h.state_mut().session;
        let from = session.document().track(track).unwrap().fx.len();
        let on = |part| Some(Within { split, part });
        session.edit_all(chain(track, from, &[
            (901, BuiltinId::Saturator, on(0)),
            (902, BuiltinId::Compressor, on(1)),
            (903, BuiltinId::Reverb, on(1)),
        ]));
        rig.play(2.3);
        rig.picture();
        seen.add(rig.h.try_snapshot(name));
    }
}

#[test]
fn the_strip_with_a_split_on_it() {
    let mut a = App::mix();
    a.mixer = true;
    let from = a.session.document().track(DRUMS).unwrap().fx.len();
    a.session.edit_all(chain(DRUMS, from, &[
        (SPLIT, BuiltinId::Split, None),
        (41, BuiltinId::Saturator, Some(low())),
        (42, BuiltinId::Compressor, Some(high())),
        (43, BuiltinId::Reverb, Some(high())),
    ]));
    let size = vec2(1000.0, 520.0);
    let mut h = Harness::builder()
        .with_size(size)
        .with_pixels_per_point(2.0)
        .wgpu()
        .build_ui_state(|ui, app: &mut App| app.frame(ui), a);
    applause_studio::app::setup(&h.ctx);
    h.run_steps(4);
    h.snapshot("mixer-split");
}
