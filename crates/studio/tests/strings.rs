//! **The strings' window, with a hand on the mouse.**

use applause_studio_shared as _;

use applause_model::ids::ProcessorId;
use applause_model::plugin::{BuiltinId, PluginCommand, PluginInstance, PluginRef, PluginSlot};
use applause_session::strings::instruments::INSTRUMENTS;
use applause_session::strings::params::{param as p, rest, Values};
use applause_session::strings::{seats, TOLD};
use applause_studio::faces::people::place;
use applause_studio::faces::strings::{nearest, Page};
use applause_studio::{App, Intent};
use egui::{pos2, vec2, PointerButton, Pos2, Rect};
use egui_kittest::{kittest::Queryable, Harness};

const ID: ProcessorId = ProcessorId(900);

fn window() -> Harness<'static, App> {
    let mut app = App::new();
    app.dispatch(vec![Intent::act("track.add-midi")]);
    let track = app.session.document().tracks[0].id;
    app.session.edit(PluginCommand::Insert {
        track,
        slot: PluginSlot::Instrument,
        id: ID,
        plugin: PluginRef::Builtin(BuiltinId::Strings),
    });
    app.editors.push(ID);
    let mut h = Harness::builder()
        .with_size(vec2(1280.0, 800.0))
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
    set.map_or_else(|| rest(id), |(_, v)| *v as f32)
}

fn values(h: &Harness<'static, App>) -> Values {
    let mut v = Values::default();
    for (id, x) in &instance(h).params {
        v.set(*id, *x as f32);
    }
    v
}

fn undo(h: &mut Harness<'static, App>) {
    h.state_mut().dispatch(vec![Intent::act("edit.undo")]);
    h.run_steps(3);
}

fn pick(h: &mut Harness<'static, App>, list: &str, what: &str) {
    h.get_by_label(list).click();
    h.run_steps(4);
    h.get_by_label(what).scroll_to_me();
    h.run_steps(4);
    h.get_by_label(what).click();
    h.run_steps(4);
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

/// Take hold of what has that name and move it by so much.
fn drag(h: &mut Harness<'static, App>, what: &str, by: egui::Vec2) {
    let at = h.get_by_label(what).rect().center();
    h.event(egui::Event::PointerMoved(at));
    h.run_steps(1);
    button(h, at, true);
    for k in 1..=4 {
        h.event(egui::Event::PointerMoved(at + by * (k as f32 / 4.0)));
        h.run_steps(1);
    }
    button(h, at + by, false);
}

fn rect(h: &Harness<'static, App>, what: &str) -> Rect {
    h.get_by_label(what).rect()
}

fn sounding(h: &Harness<'static, App>) -> Option<u8> {
    h.state().session.auditioning().map(|a| a.pitch)
}

#[test]
fn an_instrument_is_picked_from_the_list_and_is_one_thing_to_undo() {
    let mut h = window();
    let before = instance(&h);
    pick(&mut h, "Which instrument", "Violin");
    let v = values(&h);
    assert_eq!(INSTRUMENTS[nearest(&v).0].name, "Violin");
    assert!(!nearest(&v).1);
    // A preset is the same thing the other way.
    let kept = INSTRUMENTS.iter().find(|i| i.name == "Violin").unwrap();
    assert_eq!(instance(&h).params.len(), kept.params().len());
    undo(&mut h);
    assert_eq!(instance(&h).params, before.params);
    h.get_by_label("Next instrument").click();
    h.run_steps(3);
    assert_eq!(nearest(&values(&h)), (1, false));
}

#[test]
fn where_it_is_plucked_is_taken_hold_of_in_the_picture() {
    let mut h = window();
    let before = value(&h, p::PLACE);
    // To the left is away from the bridge.
    drag(&mut h, "Where it is played", vec2(-76.0, 0.0));
    let after = value(&h, p::PLACE);
    assert!((after - before - 10.0).abs() < 2.0, "{before} to {after}");
    // It is the same instrument, and is not.
    assert_eq!(nearest(&values(&h)), (0, true));
    undo(&mut h);
    assert_eq!(value(&h, p::PLACE), before);
}

#[test]
fn a_pickup_is_moved_where_there_is_one() {
    let mut h = window();
    assert!(h.query_by_label("Pickup 1").is_none());
    pick(&mut h, "Which instrument", "Electric, Both");
    let (before, place) = (value(&h, p::PICKUP_1), value(&h, p::PLACE));
    drag(&mut h, "Pickup 1", vec2(-30.0, 0.0));
    assert!(value(&h, p::PICKUP_1) > before + 2.0);
    assert_eq!(value(&h, p::PLACE), place);
}

#[test]
fn a_string_that_is_pressed_sounds_the_note_under_the_finger() {
    let mut h = window();
    let r = rect(&h, "The strings");
    // The strings lie from 34 in from either side, the lowest at the bottom.
    let long = r.width() - 68.0;
    let at = |part: f32, string: f32| {
        let gap = (r.height() - 50.0) / 6.0;
        let middle = r.min.y + 20.0 + (r.height() - 50.0) / 2.0;
        pos2(r.max.x - 34.0 - part * long, middle + (2.5 - string) * gap)
    };
    for (part, string, note) in [
        // Plucked over the hole: open.
        (0.15, 0.0, 40),
        (0.15, 5.0, 64),
        // Just behind the first fret, and the twelfth.
        (0.96, 1.0, 46),
        (0.515, 2.0, 62),
    ] {
        let at = at(part, string);
        h.event(egui::Event::PointerMoved(at));
        button(&mut h, at, true);
        assert_eq!(sounding(&h), Some(note), "{part} of string {string}");
        button(&mut h, at, false);
        h.run_steps(2);
        assert_eq!(sounding(&h), None);
    }
}

#[test]
fn another_tuning_is_every_string_at_once() {
    let mut h = window();
    pick(&mut h, "Tuning", "DADGAD");
    let v = values(&h);
    assert_eq!(v.strings().open[..6], [38.0, 45.0, 50.0, 55.0, 57.0, 62.0]);
    undo(&mut h);
    assert_eq!(values(&h).strings().open[0], 40.0);
}

#[test]
fn the_keys_that_choose_how_it_is_played_say_what_they_do() {
    let mut h = window();
    let keys = h.get_by_label_contains("Keyboard").rect();
    // The second white key of octave 0, which is the third that chooses.
    let wide = keys.width() / 75.0;
    let at = pos2(keys.min.x + 8.5 * wide, keys.max.y - 6.0);
    h.event(egui::Event::PointerMoved(at));
    h.run_steps(40);
    let said = h.query_by_label_contains("dead: Only the knock");
    assert!(said.is_some());
    // And not when they are off.
    h.state_mut().faces.state(ID).strings.page = Page::Hands;
    h.run_steps(3);
    h.get_by_label("key switches").click();
    h.run_steps(3);
    assert_eq!(value(&h, p::SWITCHES), 0.0);
}

#[test]
fn every_page_fits_the_window_and_every_instrument_can_be_seen() {
    let mut h = window();
    for page in [
        Page::Play,
        Page::Strings,
        Page::Hands,
        Page::Players,
        Page::Body,
    ] {
        h.state_mut().faces.state(ID).strings.page = page;
        h.run_steps(2);
    }
    h.state_mut().faces.state(ID).strings.page = Page::Play;
    for _ in INSTRUMENTS {
        h.get_by_label("Next instrument").click();
        h.run_steps(2);
        // Every string there can be, and some there cannot.
        let mut rows = vec![0.0, 3.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
        for n in 0..30 {
            let n = n as f32 * 6.0;
            rows.extend([1.0, n, n, n + 1.0, 0.5, 0.1, 0.2, 0.0, n % 5.0]);
        }
        let live = h.state_mut().faces.live(ID);
        live.told.pretend(TOLD, rows);
        h.run_steps(2);
    }
}

#[test]
fn who_plays_is_chosen_on_a_page_of_its_own_and_is_seen_to_play() {
    let mut h = window();
    pick(&mut h, "Which instrument", "Violin Section");
    h.get_by_label("Players page").click();
    h.run_steps(3);
    // Nobody is lost who was on another page before.
    let many = |h: &Harness<'static, App>| seats(&values(h)).len();
    assert_eq!(many(&h), 8);
    drag(&mut h, "players", vec2(0.0, 60.0));
    assert!(value(&h, p::PLAYERS) < 8.0, "{}", value(&h, p::PLAYERS));
    undo(&mut h);
    pick(&mut h, "players sit", "left and right");
    assert_eq!(value(&h, p::SEATING), 1.0);
    pick(&mut h, "who plays what", "everybody plays it all");
    assert_eq!(value(&h, p::DIVIDE), 0.0);
    undo(&mut h);
    undo(&mut h);

    // The mouse over somebody says who it is and what they play.
    let mut rows = vec![0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    for who in 0..8 {
        rows.extend([1.0, 2.0, 69.0, 72.0, 0.6, 0.1, 0.2, 0.0, who as f32]);
    }
    h.state_mut().faces.live(ID).told.pretend(TOLD, rows);
    let picture = rect(&h, "Who sits where");
    let third = seats(&values(&h))[2];
    h.event(egui::Event::PointerMoved(place(picture, &third)));
    h.run_steps(60);
    let said = h.query_by_label_contains("number 3: C5");
    assert!(said.is_some());
}

#[test]
fn at_rest_it_asks_for_no_frames() {
    let mut h = window();
    h.run_steps(40);
    assert!(!h.state().faces.moving(), "silent, and still drawing");
}
