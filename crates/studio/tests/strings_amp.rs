//! **The pedals, the amplifier and the microphone, with a hand on the mouse**,
//! and the page for riffs.

use applause_studio_shared as _;

use applause_model::ids::ProcessorId;
use applause_model::plugin::{
    BuiltinId, Patch, PluginCommand, PluginInstance, PluginRef, PluginSlot,
};
use applause_session::strings::instruments::{Instrument, INSTRUMENTS};
use applause_session::strings::params::{param as p, rest, Values};
use applause_session::strings::ways::switches;
use applause_studio::faces::strings::Page;
use applause_studio::{App, Intent};
use egui::{vec2, PointerButton};
use egui_kittest::{kittest::Queryable, Harness};

const ID: ProcessorId = ProcessorId(900);

fn window(name: &str, page: Page) -> Harness<'static, App> {
    let mut app = App::new();
    app.dispatch(vec![Intent::act("track.add-midi")]);
    let track = app.session.document().tracks[0].id;
    app.session.edit(PluginCommand::Insert {
        track,
        slot: PluginSlot::Instrument,
        id: ID,
        plugin: PluginRef::Builtin(BuiltinId::Strings),
    });
    let params = Instrument::named(name).unwrap().params();
    app.session.edit(PluginCommand::SetPatch {
        track,
        slot: PluginSlot::Instrument,
        patch: Patch {
            params: params.into_iter().map(|(i, v)| (i, v.into())).collect(),
            ..Patch::default()
        },
    });
    app.editors.push(ID);
    let mut h = Harness::builder()
        .with_size(vec2(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
    h.run_steps(4);
    h.state_mut().faces.state(ID).strings.page = page;
    h.run_steps(3);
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

fn drag(h: &mut Harness<'static, App>, what: &str, by: egui::Vec2) {
    let at = h.get_by_label(what).rect().center();
    h.event(egui::Event::PointerMoved(at));
    h.run_steps(1);
    let button = |h: &mut Harness<'static, App>, pos, pressed| {
        h.event(egui::Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        });
        h.run_steps(2);
    };
    button(h, at, true);
    for k in 1..=4 {
        h.event(egui::Event::PointerMoved(at + by * (k as f32 / 4.0)));
        h.run_steps(1);
    }
    button(h, at + by, false);
}

#[test]
fn a_foot_on_a_pedal_turns_it_on_and_off() {
    let mut h = window("Hard Rock Crunch", Page::Amp);
    for (name, id) in [
        ("Gate pedal", p::GATE),
        ("Boost pedal", p::BOOST),
        ("Distortion pedal", p::DIRT),
        ("Octave pedal", p::UNDER),
        ("Wah pedal", p::WAH),
    ] {
        assert_eq!(value(&h, id), 0.0, "{name}");
        h.get_by_label(name).click();
        h.run_steps(3);
        assert!(value(&h, id) > 0.0, "{name} does nothing");
        h.get_by_label(name).click();
        h.run_steps(3);
        assert_eq!(value(&h, id), 0.0, "{name} stays on");
    }
    undo(&mut h);
    assert!(value(&h, p::WAH) > 0.0);
}

#[test]
fn the_microphone_is_put_where_it_is_to_stand_and_that_is_one_thing_to_undo() {
    let mut h = window("Hard Rock Crunch", Page::Amp);
    let (edge, far) = (value(&h, p::MIC_EDGE), value(&h, p::MIC_FAR));
    drag(&mut h, "Microphone", vec2(20.0, 30.0));
    assert!(value(&h, p::MIC_EDGE) > edge + 20.0);
    assert!(value(&h, p::MIC_FAR) > far + 20.0);
    undo(&mut h);
    assert_eq!((value(&h, p::MIC_EDGE), value(&h, p::MIC_FAR)), (edge, far));
    // There is nothing to put it before without a cabinet.
    let h = window("Nylon Guitar", Page::Amp);
    assert!(h.query_by_label("Microphone").is_none());
}

#[test]
fn both_pages_are_there_for_every_instrument() {
    let mut h = window("Nylon Guitar", Page::Amp);
    for page in [Page::Amp, Page::Riffs] {
        h.state_mut().faces.state(ID).strings.page = page;
        h.run_steps(2);
        for _ in INSTRUMENTS {
            h.get_by_label("Next instrument").click();
            h.run_steps(2);
        }
    }
    h.run_steps(40);
    assert!(!h.state().faces.moving(), "silent, and still drawing");
}

#[test]
fn there_are_more_keys_that_choose_over_the_neck_of_an_electric_guitar() {
    let of = |name: &str| {
        let mut v = Values::default();
        for (id, x) in Instrument::named(name).unwrap().params() {
            v.set(id, x);
        }
        let top = v.highest();
        switches(&v).filter(|(key, ..)| *key > top).count()
    };
    assert_eq!(of("Nylon Guitar"), 0);
    assert!(of("Thrash Rhythm") > 4);
    // And the window says what they are. There is room for 74 white keys.
    let mut h = window("Thrash Rhythm", Page::Play);
    let keys = h.get_by_label_contains("Keyboard").rect();
    let wide = keys.width() / 74.0;
    let nth = 7.0 * 7.0;
    h.event(egui::Event::PointerMoved(egui::pos2(
        keys.min.x + (nth + 0.5) * wide,
        keys.max.y - 6.0,
    )));
    h.run_steps(40);
    let said = h.query_by_label_contains("sweep: One stroke over the strings");
    assert!(said.is_some(), "the first key over the neck, which is a C");
}

/// The ways of playing are on the Play page, each one press away, and say
/// what they are; the string that breaks and the one that is only pulled hard
/// are both there and are not one another.
#[test]
fn a_way_of_playing_is_chosen_by_pressing_it() {
    use applause_session::strings::ways::WAYS;
    let mut h = window("Steel Guitar", Page::Play);
    let at = |word: &str| WAYS.iter().position(|w| w.word == word).unwrap() as f32;
    assert_eq!(value(&h, p::WAY), 0.0);
    h.get_by_label("Played: break").click();
    h.run_steps(3);
    assert_eq!(value(&h, p::WAY), at("break"));
    h.get_by_label("Played: snap").click();
    h.run_steps(3);
    assert_eq!(value(&h, p::WAY), at("snap"));
    undo(&mut h);
    assert_eq!(value(&h, p::WAY), at("break"));
    // A bow's ways are not a guitar's.
    assert!(h.query_by_label("Played: spiccato").is_none());
    let h = window("Violin", Page::Play);
    assert!(h.query_by_label("Played: spiccato").is_some());
    assert!(h.query_by_label("Played: break").is_some());
    assert!(h.query_by_label("Played: rasgueado").is_none());
}

/// A string's name at the nut is its peg: pulled up, that string goes sharp,
/// and the others stay.
#[test]
fn a_string_is_tuned_by_itself_at_its_peg() {
    let mut h = window("Steel Guitar", Page::Play);
    assert_eq!(value(&h, p::STRING_CENTS + 2), 0.0);
    drag(&mut h, "String 3 cents", vec2(0.0, -24.0));
    let cents = value(&h, p::STRING_CENTS + 2);
    assert!((6.0..14.0).contains(&cents), "{cents}");
    for other in [0, 1, 3, 4, 5] {
        assert_eq!(value(&h, p::STRING_CENTS + other), 0.0);
    }
    undo(&mut h);
    assert_eq!(value(&h, p::STRING_CENTS + 2), 0.0);
    // A piano has no pegs to take hold of here.
    let h = window("Grand Piano", Page::Play);
    assert!(h.query_by_label("String 3 cents").is_none());
}

/// What a string has to itself is on the Strings page, one thing at a time.
#[test]
fn each_string_has_cents_a_level_an_age_and_a_side() {
    let mut h = window("Steel Guitar", Page::Strings);
    assert!(h.query_by_label("string 2 level").is_none());
    for (which, param) in [
        ("cents", "string 2 cents"),
        ("level", "string 2 level"),
        ("age", "string 2 age"),
        ("side", "string 2 side"),
    ] {
        h.get_by_label(&format!("Each string's {which}")).click();
        h.run_steps(3);
        assert!(h.query_by_label(param).is_some(), "{param}");
    }
    h.get_by_label("Each string's note").click();
    h.run_steps(3);
    assert!(h.query_by_label("string 2").is_some());
}

/// What makes a line of notes that overlap is where the left hand is, and a
/// piano has its pedals and its hammers there instead.
#[test]
fn the_left_hand_says_what_a_line_is_and_a_piano_has_pedals() {
    let h = window("Electric, Lead", Page::Play);
    assert!(h.query_by_label("a chord if within").is_some());
    assert!(h.query_by_label("slurred if softer than").is_some());
    assert_eq!(value(&h, p::SLUR_TOGETHER), 30.0);
    let h = window("Grand Piano", Page::Play);
    assert!(h.query_by_label("a chord if within").is_none());
    for name in [
        "strung as",
        "the pedal is",
        "knock of the hammer",
        "noise of the pedal",
    ] {
        assert!(h.query_by_label(name).is_some(), "{name}");
    }
    let h = window("Grand Piano", Page::Hands);
    assert!(h.query_by_label("the pedal is").is_some());
    assert!(h.query_by_label("slurred as far as").is_some());
}
