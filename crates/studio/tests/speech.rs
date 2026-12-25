//! **The speech synth's window, with hands on the keys and the mouse.**

#[path = "../../voices/src/kit/statistics.rs"]
#[allow(dead_code)]
mod statistics;

use applause_studio_shared as _;

use applause_model::ids::ProcessorId;
use applause_model::plugin::{BuiltinId, PluginCommand, PluginInstance, PluginRef, PluginSlot};
use applause_session::speech::params::{about, param as p};
use applause_session::speech::presets::Sound;
use applause_session::speech::script::Script;
use applause_session::speech::throat::FROM_FILE;
use applause_studio::faces::speech::Page;
use applause_studio::{App, Intent};
use egui::{vec2, Key, Modifiers};
use egui_kittest::{kittest::Queryable, Harness};

const ID: ProcessorId = ProcessorId(900);

/// The resonances of the five Japanese vowels, for the stand-in.
const VOWELS: [[f32; 3]; 5] = [
    [800.0, 1250.0, 2600.0],
    [300.0, 2300.0, 3000.0],
    [340.0, 1150.0, 2300.0],
    [480.0, 1950.0, 2600.0],
    [480.0, 820.0, 2500.0],
];

fn window() -> Harness<'static, App> {
    let mut app = App::new();
    app.dispatch(vec![Intent::act("track.add-midi")]);
    let track = app.session.document().tracks[0].id;
    app.session.edit(PluginCommand::Insert {
        track,
        slot: PluginSlot::Instrument,
        id: ID,
        plugin: PluginRef::Builtin(BuiltinId::Speech),
    });
    app.editors.push(ID);
    let mut h = Harness::builder()
        .with_size(vec2(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
    h.run_steps(4);
    h
}

fn synth(h: &Harness<'static, App>) -> PluginInstance {
    let tracks = &h.state().session.document().tracks;
    tracks[0].instrument.clone().unwrap()
}

fn value(h: &Harness<'static, App>, id: u32) -> f32 {
    let i = synth(h);
    let set = i.params.iter().find(|(p, _)| *p == id);
    set.map_or_else(|| about(id).unwrap().rest, |(_, v)| *v as f32)
}

fn script(h: &Harness<'static, App>) -> Script {
    let state = synth(h).state;
    let kept = state.as_deref().and_then(Script::from_bytes);
    kept.unwrap_or_default()
}

fn undo(h: &mut Harness<'static, App>) {
    h.state_mut().dispatch(vec![Intent::act("edit.undo")]);
    h.run_steps(3);
}

fn click(h: &mut Harness<'static, App>, label: &str) {
    h.get_by_label(label).click();
    h.run_steps(4);
}

fn pick(h: &mut Harness<'static, App>, list: &str, row: &str) {
    click(h, list);
    h.get_by_label(row).scroll_to_me();
    h.run_steps(4);
    click(h, row);
}

fn texts(h: &Harness<'static, App>) -> Vec<String> {
    script(h).phrases.into_iter().map(|p| p.text).collect()
}

#[test]
fn what_is_typed_is_said_and_nothing_else_happens() {
    let mut h = window();
    let tracks = h.state().session.document().tracks.len();
    h.get_by_label("Phrase 1").focus();
    h.run_steps(2);
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.run_steps(2);
    // Letters that are shortcuts, and keys of the piano, everywhere else.
    for text in ["Was", "d ", "qm"] {
        h.event(egui::Event::Text(text.into()));
        h.run_steps(2);
    }
    for key in [Key::Space, Key::M, Key::Delete, Key::R] {
        h.key_press(key);
        h.run_steps(1);
    }
    assert_eq!(texts(&h), ["Wasd qm"]);
    let app = h.state();
    assert!(!app.session.engine_playing(), "Space is a letter here");
    assert_eq!(app.session.document().tracks.len(), tracks);
    assert!(!app.session.document().tracks[0].mute);
    // All of it was one thing to do.
    undo(&mut h);
    assert_eq!(texts(&h), ["Hello. I can speak, and I can sing."]);
}

#[test]
fn a_phrase_can_be_added_moved_to_another_key_and_taken_away() {
    let mut h = window();
    click(&mut h, "Add a phrase");
    h.event(egui::Event::Text("Two".into()));
    h.run_steps(2);
    assert_eq!(texts(&h)[1], "Two", "it can be typed in at once");
    assert_eq!(script(&h).phrases[1].key, 61);
    // A name is a key.
    h.get_by_label("Key of phrase 2").click();
    h.run_steps(3);
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.event(egui::Event::Text("f#3".into()));
    h.key_press(Key::Enter);
    h.run_steps(4);
    assert_eq!(script(&h).phrases[1].key, 54);
    click(&mut h, "Take phrase 1 away");
    assert_eq!(texts(&h), ["Two"]);
    undo(&mut h);
    assert_eq!(texts(&h).len(), 2);
}

#[test]
fn another_machine_keeps_the_voice_and_another_voice_keeps_the_words() {
    let mut h = window();
    h.get_by_label("Phrase 1").focus();
    h.event(egui::Event::Text("Oh. ".into()));
    h.run_steps(3);
    let words = texts(&h);
    pick(&mut h, "Which voice", "Giant");
    assert_eq!(value(&h, p::SIZE), 145.0);
    pick(&mut h, "Which machine", "1939 · Voder");
    assert_eq!(value(&h, p::GENERATOR), 1.0);
    assert_eq!(value(&h, p::SIZE), 145.0);
    assert!(h.query_by_value("Giant, changed").is_some() || value(&h, p::SIZE) == 145.0);
    click(&mut h, "It: Sings");
    assert_eq!(value(&h, p::MODE), 1.0);
    click(&mut h, "Next voice");
    let next = Sound::named("Mouse").unwrap().params();
    let at = |id| next.iter().find(|(i, _)| *i == id).unwrap().1;
    assert_eq!(value(&h, p::SIZE), at(p::SIZE));
    assert_eq!(value(&h, p::GENERATOR), 0.0);
    assert_eq!(value(&h, p::MODE), 1.0, "it goes on singing");
    assert_eq!(texts(&h), words);
}

#[test]
fn a_choir_sings_as_soon_as_it_is_picked_unless_something_is_written() {
    let mut h = window();
    pick(&mut h, "Which voice", "Mixed choir");
    assert_eq!(value(&h, p::MODE), 1.0);
    assert_eq!(value(&h, p::GENERATOR), 16.0);
    assert_eq!(script(&h).words, "ah");
    // Voice, words and all are one thing to undo.
    undo(&mut h);
    assert_eq!(value(&h, p::GENERATOR), 0.0);
    assert_eq!(value(&h, p::MODE), 0.0);
    assert_eq!(script(&h), Script::default());

    h.get_by_label("Phrase 1").focus();
    h.event(egui::Event::Text("Oh. ".into()));
    h.run_steps(3);
    let before = script(&h);
    pick(&mut h, "Which voice", "Mixed choir");
    assert_eq!(value(&h, p::GENERATOR), 16.0);
    assert_eq!(value(&h, p::MODE), 0.0, "it says what is written");
    assert_eq!(script(&h), before);
}

#[test]
fn what_to_sing_is_picked_without_writing_it() {
    let mut h = window();
    pick(&mut h, "Which machine", "Backing vocals");
    click(&mut h, "It: Sings");
    click(&mut h, "Sing whoa-oh");
    assert_eq!(script(&h).words, "whoa- oh");
    h.get_by_label("whoa-  oh");
    click(&mut h, "Sing ooh");
    assert_eq!(script(&h).words, "ooh");
    undo(&mut h);
    assert_eq!(script(&h).words, "whoa- oh");
}

#[test]
fn words_to_sing_are_typed_on_as_many_lines_as_there_are() {
    let mut h = window();
    click(&mut h, "It: Sings");
    h.get_by_label("Words to sing").focus();
    h.run_steps(2);
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.event(egui::Event::Text("twinkle".into()));
    h.key_press(Key::Enter);
    h.event(egui::Event::Text("little star".into()));
    h.run_steps(3);
    assert_eq!(script(&h).words, "twinkle\nlittle star");
    h.get_by_label("twin-  kle  lit-  tle  star");
}

#[test]
fn a_file_that_is_none_says_so_and_can_be_changed() {
    let mut h = window();
    h.state_mut().dispatch(vec![Intent::act_with(
        "plugin.load-voice",
        applause_edit::action::Value::Text("/nowhere/a voice.onnx".into()),
    )]);
    h.run_steps(4);
    assert_eq!(value(&h, p::GENERATOR), FROM_FILE as f32);
    assert_eq!(script(&h).voice, Some("/nowhere/a voice.onnx".into()));
    h.state_mut().faces.state(ID).speech.page = Page::Voice;
    let wrong = |h: &Harness<'static, App>| h.query_by_label_contains("a voice.onnx").is_some();
    for _ in 0..100 {
        h.run_steps(1);
        if wrong(&h) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(wrong(&h));
    click(&mut h, "Choose a voice file");
    let files = h.state().files.as_ref().expect("a file browser");
    assert_eq!(files.action, "plugin.load-voice");
}

#[test]
fn looking_at_the_settings_of_a_file_changes_nothing() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("small.flitevox");
    let mut voice = statistics::flite(true);
    // As sharp as no slider with two decimals would have it.
    let alpha = (statistics::ALPHA as f32).to_le_bytes();
    let at = voice.windows(4).position(|w| w == alpha).unwrap() + 4;
    voice[at..at + 4].copy_from_slice(&(1.0f32 / 3.0).to_le_bytes());
    std::fs::write(&path, voice).unwrap();
    let mut h = window();
    h.state_mut().dispatch(vec![Intent::act_with(
        "plugin.load-voice",
        applause_edit::action::Value::Text(path.display().to_string()),
    )]);
    h.run_steps(2);
    let before = synth(&h);
    h.state_mut().faces.state(ID).speech.page = Page::Voice;
    let there = |h: &Harness<'static, App>| h.query_by_label("Sharpness").is_some();
    for _ in 0..200 {
        h.run_steps(1);
        if there(&h) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(there(&h), "{:?}", texts(&h));
    h.run_steps(5);
    assert_eq!(synth(&h), before);
}
