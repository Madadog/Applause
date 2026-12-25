//! **The winds' window, with a hand on the mouse.**

use applause_studio_shared as _;

use applause_model::ids::ProcessorId;
use applause_model::plugin::{BuiltinId, PluginCommand, PluginInstance, PluginRef, PluginSlot};
use applause_session::winds::instruments::INSTRUMENTS;
use applause_session::winds::params::{param as p, rest, Values};
use applause_session::winds::{seats, TOLD, WAYS};
use applause_studio::faces::people::place;
use applause_studio::faces::winds::{nearest, Page, PAGES};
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
        plugin: PluginRef::Builtin(BuiltinId::Winds),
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

/// Take hold of what has that name and move it by so much, in four steps. If
/// they are of less than six points the first is not a drag yet, and is lost.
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

/// The way of playing comes first, and then everybody who plays: how high, and
/// which partial of a tube of what pitch that is.
fn playing(h: &mut Harness<'static, App>, on: &[(f32, f32, f32)]) {
    let mut rows = vec![0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    for (who, (pitch, partial, tube)) in on.iter().enumerate() {
        rows.extend([1.0, who as f32, *pitch, 0.5, 0.9, 0.5, *partial, *tube, 0.5]);
    }
    h.state_mut().faces.live(ID).told.pretend(TOLD, rows);
    h.run_steps(2);
}

#[test]
fn an_instrument_is_picked_from_the_list_and_is_one_thing_to_undo() {
    let mut h = window();
    let before = instance(&h);
    pick(&mut h, "Which instrument", "Bassoon");
    let v = values(&h);
    assert_eq!(INSTRUMENTS[nearest(&v).0].name, "Bassoon");
    assert!(!nearest(&v).1);
    // A preset is the same thing the other way.
    let kept = INSTRUMENTS.iter().find(|i| i.name == "Bassoon").unwrap();
    assert_eq!(instance(&h).params.len(), kept.params().len());
    undo(&mut h);
    assert_eq!(instance(&h).params, before.params);
    h.get_by_label("Next instrument").click();
    h.run_steps(3);
    assert_eq!(nearest(&values(&h)), (1, false));
}

#[test]
fn how_hard_it_is_blown_and_how_open_the_mouth_is_are_one_ring() {
    let mut h = window();
    let (open, hard) = (value(&h, p::OPENING), value(&h, p::BLOWS));
    drag(&mut h, "The mouth", vec2(9.0, -28.5));
    let to = (value(&h, p::OPENING), value(&h, p::BLOWS));
    assert!((to.0 - open - 30.0).abs() < 3.0, "{open} to {}", to.0);
    assert!((to.1 - hard - 30.0).abs() < 3.0, "{hard} to {}", to.1);
    // It is the same instrument, and is not; and that was one thing to undo.
    assert_eq!(nearest(&values(&h)), (0, true));
    undo(&mut h);
    let back = (value(&h, p::OPENING), value(&h, p::BLOWS));
    assert_eq!(back, (open, hard));
}

#[test]
fn what_the_end_lets_out_is_higher_further_up() {
    let mut h = window();
    let before = value(&h, p::CUTOFF);
    drag(&mut h, "What the end lets out", vec2(0.0, -30.0));
    assert!(value(&h, p::CUTOFF) > 1.5 * before);
    undo(&mut h);
    assert_eq!(value(&h, p::CUTOFF), before);
}

#[test]
fn a_hand_is_taken_hold_of_where_there_is_one() {
    let mut h = window();
    assert!(h.query_by_label("The hand over the bell").is_none());
    pick(&mut h, "Which instrument", "Trumpet, Wah");
    let before = value(&h, p::HAND);
    drag(&mut h, "The hand over the bell", vec2(22.7, 0.0));
    let after = value(&h, p::HAND);
    assert!((after - before - 50.0).abs() < 4.0, "{before} to {after}");
}

#[test]
fn a_tube_that_is_pressed_sounds_the_note_it_has_there() {
    let mut h = window();
    let r = rect(&h, "The tube");
    // A flute is let out from its lowest note on, and is as long as this.
    let room = r.width() - 152.0;
    let long = room * (1.0 - 0.6 * (60.0 - 16.0) / 74.0);
    let from = r.min.x + 78.0 + 0.5 * (room - long);
    let at = |up: f32, high: f32| {
        let x = from + long * (-up / 12.0).exp2();
        pos2(x, r.max.y - high * r.height())
    };
    for (up, high, note) in [
        // At the end, and seven semitones shorter; and an octave up.
        (0.0, 0.05, 60),
        (7.0, 0.05, 67),
        (7.0, 0.20, 79),
    ] {
        let at = at(up, high);
        h.event(egui::Event::PointerMoved(at));
        button(&mut h, at, true);
        assert_eq!(sounding(&h), Some(note), "{up} up, {high} of the way");
        button(&mut h, at, false);
        h.run_steps(2);
        assert_eq!(sounding(&h), None);
    }
}

#[test]
fn a_way_of_playing_is_pressed_and_the_ones_there_are_not_are_not_there() {
    let mut h = window();
    assert!(h.query_by_label("Played: plunger").is_none());
    h.get_by_label("Played: flutter").click();
    h.run_steps(3);
    assert_eq!(WAYS[value(&h, p::WAY) as usize].word, "flutter");
    pick(&mut h, "Which instrument", "Trombone");
    assert!(h.query_by_label("Played: plunger").is_some());
    assert!(h.query_by_label("Played: subtone").is_none());
    // A band can do what anybody in it can.
    pick(&mut h, "Which instrument", "Wind Band");
    assert!(h.query_by_label("Played: plunger").is_some());
    assert!(h.query_by_label("Played: subtone").is_some());
}

#[test]
fn the_keys_that_choose_how_it_is_played_say_what_they_do() {
    let mut h = window();
    let keys = h.get_by_label_contains("Keyboard").rect();
    // The second white key there is, which is the third that chooses.
    let wide = keys.width() / 75.0;
    let at = pos2(keys.min.x + 1.5 * wide, keys.max.y - 6.0);
    h.event(egui::Event::PointerMoved(at));
    h.run_steps(40);
    let said = h.query_by_label_contains("tongue: Tongued, even where");
    assert!(said.is_some());
    // And not when they are off.
    h.state_mut().faces.state(ID).winds.page = Page::Hands;
    h.run_steps(3);
    h.get_by_label("key switches").click();
    h.run_steps(3);
    assert_eq!(value(&h, p::SWITCHES), 0.0);
}

#[test]
fn every_page_fits_the_window_and_every_instrument_can_be_seen() {
    let mut h = window();
    for (page, _) in PAGES {
        h.state_mut().faces.state(ID).winds.page = page;
        h.run_steps(2);
    }
    h.state_mut().faces.state(ID).winds.page = Page::Play;
    for _ in INSTRUMENTS {
        h.get_by_label("Next instrument").click();
        h.run_steps(2);
        // Every note there can be, and some there cannot.
        let all: Vec<_> = (0..16).map(|n| n as f32).collect();
        let on = all.iter().map(|n| (12.0 + 7.0 * n, n % 9.0, 6.0 * n));
        playing(&mut h, &on.collect::<Vec<_>>());
    }
}

#[test]
fn who_plays_is_chosen_on_a_page_of_its_own_and_is_seen_to_play() {
    let mut h = window();
    pick(&mut h, "Which instrument", "Brass Quintet");
    h.get_by_label("Players page").click();
    h.run_steps(3);
    assert_eq!(seats(&values(&h)).len(), 5);
    pick(&mut h, "players sit", "left and right");
    assert_eq!(value(&h, p::SEATING), 1.0);
    undo(&mut h);

    // The mouse over somebody says who it is and what they play.
    let on = [77.0, 72.0, 65.0, 57.0, 41.0].map(|k| (k, 2.0, k - 12.0));
    playing(&mut h, &on);
    let picture = rect(&h, "Who sits where");
    let all = seats(&values(&h));
    let tuba = all.iter().find(|s| s.part == "Tuba").unwrap();
    h.event(egui::Event::PointerMoved(place(picture, tuba)));
    h.run_steps(60);
    assert!(h.query_by_label_contains("Tuba, number 1: F2").is_some());
}

#[test]
fn at_rest_it_asks_for_no_frames() {
    let mut h = window();
    h.run_steps(40);
    assert!(!h.state().faces.moving(), "silent, and still drawing");
}
