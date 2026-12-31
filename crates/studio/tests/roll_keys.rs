//! **The keys down the side of the roll, and the rows behind its notes**: that
//! they light with what is played, say what they are for, are shaded or not as
//! somebody says, and are not taken away for a drum roll unasked.

use applause_studio_shared as _;

use applause_edit::action::Edit;
use applause_edit::{Focus, PianoTarget, Selection};
use applause_model::clip::Clip;
use applause_model::ids::{ClipId, NoteId, ProcessorId, TrackId};
use applause_model::note::Note;
use applause_model::plugin::{BuiltinId, PluginInstance, PluginRef};
use applause_model::track::{Track, TrackCommand, TrackKind};
use applause_session::{Config, Player};
use applause_studio::{App, Intent};
use applause_time::MusicalTime;
use egui::{vec2, Color32, Key, Modifiers, Shape};
use egui_kittest::{kittest::Queryable, Harness};

type H = Harness<'static, App>;

const BEAT: MusicalTime = MusicalTime::BEAT;
const TRACK: TrackId = TrackId(1);
const CLIP: ClipId = ClipId(2);
const PLUGIN: ProcessorId = ProcessorId(3);

/// Two bars of `notes`, `(key, beat)`, on one track, open in the full roll.
fn song(name: &str, plugin: BuiltinId, notes: &[(u8, i64)]) -> App {
    let mut app = App::new();
    app.mixer = false;
    let mut t = Track::new(TRACK, TrackKind::Midi, name.into());
    t.instrument = Some(PluginInstance::new(PLUGIN, PluginRef::Builtin(plugin)));
    let mut c = Clip::new(CLIP, MusicalTime::ZERO, BEAT * 8);
    for (i, (key, at)) in notes.iter().enumerate() {
        let id = NoteId(10 + i as u64);
        c.notes.push(Note::plain(id, *key, BEAT * *at, BEAT, 0.8));
    }
    t.clips.push(c);
    app.session.edit(TrackCommand::Insert {
        track: Box::new(t),
        index: 0,
    });
    let mut sel = Selection::new();
    sel.select_clip(TRACK, CLIP);
    app.dispatch(vec![
        Intent::cursor(Edit::Selection(sel)),
        Intent::act("view.open-piano"),
    ]);
    app
}

fn open(name: &str, plugin: BuiltinId, notes: &[(u8, i64)]) -> H {
    let app = song(name, plugin, notes);
    let mut h = Harness::builder()
        .with_size(vec2(1280.0, 1000.0))
        .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
    h.run();
    h
}

/// What is written on screen, and every colour something is filled with.
fn drawn(h: &H) -> (Vec<String>, Vec<Color32>) {
    fn walk(s: &Shape, text: &mut Vec<String>, fill: &mut Vec<Color32>) {
        match s {
            Shape::Vec(v) => v.iter().for_each(|s| walk(s, text, fill)),
            Shape::Text(t) => text.push(t.galley.text().to_string()),
            Shape::Rect(r) => fill.push(r.fill),
            Shape::Mesh(m) => fill.extend(m.vertices.iter().map(|v| v.color)),
            _ => {}
        }
    }
    let (mut text, mut fill) = (Vec::new(), Vec::new());
    for s in &h.output().shapes {
        walk(&s.shape, &mut text, &mut fill);
    }
    (text, fill)
}

fn device(h: &mut H) -> Player {
    let session = &mut h.state_mut().session;
    session.open_device_by_hand(Config::default()).0
}

#[test]
fn writing_a_beat_does_not_turn_the_keyboard_into_drums() {
    // Everything that says drums: the instrument, the name and the notes.
    let beat = [(36, 0), (42, 1), (38, 2), (42, 3), (36, 4), (42, 5), (38, 6)];
    let mut h = open("Drums", BuiltinId::DrumMachine, &beat);
    h.get_by_label_contains("Roll keyboard");
    assert!(h.query_by_label("Lane Kick").is_none());
    // Its keys have the drums' names all the same.
    assert!(drawn(&h).0.iter().any(|t| t == "Closed Hat"));

    h.get_all_by_label("Drums").last().unwrap().click();
    h.run();
    h.get_by_label("Lane Kick");
    h.get_by_label("Keys").click();
    h.run();
    h.get_by_label_contains("Roll keyboard");
}

#[test]
fn the_rolls_keys_light_with_what_is_played_and_go_dark_after() {
    let mut h = open("Lead", BuiltinId::PolySynth, &[(60, 0), (64, 1)]);
    let mut player = device(&mut h);
    let mut play = |h: &mut H, frames: usize| {
        for _ in 0..frames {
            player.play(&mut [0.0f32; 1600], 2, 48_000.0);
            h.step();
        }
    };
    h.state_mut()
        .dispatch(vec![Intent::act("transport.play-stop")]);
    let lit = |h: &H| h.query_by_label("Roll keyboard, playing C4").is_some();
    let mut seen = false;
    for _ in 0..12 {
        play(&mut h, 1);
        seen |= lit(&h);
    }
    assert!(seen, "the first note, by its key");
    h.state_mut()
        .dispatch(vec![Intent::act("transport.play-stop")]);
    play(&mut h, 40);
    h.get_by_label("Roll keyboard");
}

#[test]
fn the_rows_are_shaded_by_the_song_only_while_the_switch_is_on() {
    let mut h = open("Chords", BuiltinId::PolySynth, &[]);
    h.state_mut()
        .dispatch(vec![Intent::Prefs(applause_model::prefs::PrefsCommand::SetScale {
            scale: Some(applause_model::prefs::Scale {
                root: 2,
                kind: applause_model::prefs::ScaleKind::Minor,
            }),
        })]);
    h.run();
    let root = applause_studio::theme::roll_root();
    let shaded = |h: &H| drawn(h).1.contains(&root);
    assert!(shaded(&h));
    h.get_by_label("Show in the roll").click();
    h.run();
    h.run();
    h.get_by_label("Highlight the scale and chords").click();
    h.run();
    assert!(!shaded(&h));
    assert_eq!(h.state_mut().switch("roll.toggle-highlight"), Some(false));
    // The scale is still there, to hold notes to.
    assert!(h.state().session.prefs().scale.is_some());
    h.state_mut()
        .dispatch(vec![Intent::act("roll.toggle-highlight")]);
    h.run();
    assert!(shaded(&h));
}

#[test]
fn a_key_switch_is_named_on_its_key_and_on_the_notes_that_press_it() {
    let legend = applause_studio::faces::winds::keys::legend_for(&[]);
    let first = &legend.keys[0];
    let h = open("Flute", BuiltinId::Winds, &[(first.key, 0), (72, 1)]);
    let said = drawn(&h).0;
    let named = said.iter().filter(|t| *t == first.word).count();
    assert!(named >= 2, "{} on the key and the note: {named}", first.word);
}

#[test]
fn control_and_an_arrow_move_notes_a_bar_and_without_notes_go_to_a_marker() {
    let mut h = open("Lead", BuiltinId::PolySynth, &[(60, 1)]);
    let note = |h: &H| h.state().session.document().tracks[0].clips[0].notes[0].start;
    let mut sel = Selection::new();
    sel.select_clip(TRACK, CLIP);
    let clip = sel.clone();
    sel.select_note(CLIP, NoteId(10));
    let focus = Focus::Piano(PianoTarget {
        track: TRACK,
        clip: CLIP,
    });
    h.state_mut().dispatch(vec![
        Intent::cursor(Edit::Focus(focus)),
        Intent::cursor(Edit::Selection(sel)),
    ]);
    h.run();
    let press = |h: &mut H, key| {
        h.key_press_modifiers(Modifiers::COMMAND, key);
        h.run();
    };
    press(&mut h, Key::ArrowRight);
    assert_eq!(note(&h), BEAT * 5);
    press(&mut h, Key::ArrowLeft);
    assert_eq!(note(&h), BEAT);
    // There is no bar before this one, and part of one is not what was asked.
    press(&mut h, Key::ArrowLeft);
    assert_eq!(note(&h), BEAT);

    let id = h.state_mut().session.ids().marker();
    (h.state_mut().session).edit(applause_model::marker::MarkerCommand::Add {
        id,
        at: BEAT * 8,
        name: "Verse".into(),
    });
    h.state_mut().dispatch(vec![
        Intent::cursor(Edit::Selection(clip)),
        Intent::cursor(Edit::Focus(focus)),
    ]);
    h.run();
    press(&mut h, Key::ArrowRight);
    assert_eq!(h.state().session.transient().playhead, BEAT * 8);
}

#[test]
fn a_flute_with_its_key_switches_in_the_roll() {
    let app = song("Flute", BuiltinId::Winds, &[(24, 0), (31, 2), (48, 3)]);
    let mut h = Harness::builder()
        .with_size(vec2(1280.0, 800.0))
        .wgpu()
        .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
    applause_studio::app::setup(&h.ctx);
    h.run();
    h.snapshot("roll-key-switches");
}
