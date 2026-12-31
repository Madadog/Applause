//! **The consonants and vowels under a sung note**: that they are there, that
//! dragging one's edge and picking another are written on the note, and that
//! nothing else is.

use applause_studio_shared as _;

use applause_edit::action::Edit;
use applause_edit::Selection;
use applause_model::clip::Clip;
use applause_model::ids::{ClipId, NoteId, ProcessorId, TrackId};
use applause_model::note::Note;
use applause_model::plugin::{BuiltinId, PluginInstance, PluginRef};
use applause_model::track::{Track, TrackCommand, TrackKind};
use applause_session::speech::params::param as p;
use applause_studio::settings::Tool;
use applause_studio::{App, Intent};
use applause_time::MusicalTime;
use egui::{pos2, vec2, Key, Pos2, Rect};
use egui_kittest::{kittest::Queryable, Harness};

type H = Harness<'static, App>;

const BEAT: MusicalTime = MusicalTime::BEAT;
const TRACK: TrackId = TrackId(1);
const CLIP: ClipId = ClipId(2);

/// Notes of a beat each, `(key, beat, what is written on it)`, for a voice that
/// is set like this.
fn sung(notes: &[(u8, i64, &str)], params: &[(u32, f64)]) -> H {
    let mut h = Harness::builder()
        .with_size(vec2(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.frame(ui), song(notes, params));
    h.run_steps(4);
    h
}

fn song(notes: &[(u8, i64, &str)], params: &[(u32, f64)]) -> App {
    let mut app = App::new();
    app.mixer = false;
    app.settings.roll_tools.tool = Tool::Cursor;
    let mut t = Track::new(TRACK, TrackKind::Midi, "Voice".into());
    let mut i = PluginInstance::new(ProcessorId(3), PluginRef::Builtin(BuiltinId::Speech));
    i.params = params.to_vec();
    t.instrument = Some(i);
    let mut c = Clip::new(CLIP, MusicalTime::ZERO, BEAT * 8);
    for (i, (key, at, mark)) in notes.iter().enumerate() {
        let mut n = Note::plain(NoteId(10 + i as u64), *key, BEAT * *at, BEAT, 0.8);
        n.expression.mark = mark.to_string();
        c.notes.push(n);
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

const SINGS: &[(u32, f64)] = &[(p::MODE, 1.0)];

fn marks(h: &H) -> Vec<String> {
    let clip = &h.state().session.document().tracks[0].clips[0];
    clip.notes
        .iter()
        .map(|n| n.expression.mark.clone())
        .collect()
}

fn place(h: &H, label: &str) -> Rect {
    h.get_by_label(label).rect()
}

fn there(h: &H, label: &str) -> bool {
    h.query_by_label(label).is_some()
}

fn drag(h: &mut H, from: Pos2, by: f32) {
    h.drag_at(from);
    h.run_steps(1);
    for k in 1..=4 {
        h.hover_at(from + vec2(by * k as f32 / 4.0, 0.0));
        h.run_steps(1);
    }
    h.drop_at(from + vec2(by, 0.0));
    h.run_steps(3);
}

fn pick(h: &mut H, sound: &str, row: &str) {
    h.get_by_label(sound).click();
    h.run_steps(4);
    h.get_by_label(row).click();
    h.run_steps(4);
}

#[test]
fn an_edge_is_dragged_and_the_vowel_stays_on_the_beat() {
    let mut h = sung(&[(64, 1, "sing"), (62, 2, "la")], SINGS);
    let (s, ih) = (place(&h, "S of sing on E4"), place(&h, "IH of sing on E4"));
    assert!(
        (s.max.x - ih.min.x).abs() < 1.0 && s.width() > 4.0,
        "{s:?} {ih:?}"
    );
    let before = h.state().session.revision();
    drag(&mut h, pos2(s.min.x, s.center().y), -30.0);
    let now = marks(&h);
    assert!(
        now[0].starts_with("sing[S=") && now[0].ends_with(" IH1 NG]"),
        "{now:?}"
    );
    assert_eq!(now[1], "la");
    assert_ne!(h.state().session.revision(), before);
    let (wide, ih2) = (place(&h, "S of sing on E4"), place(&h, "IH of sing on E4"));
    assert!(
        (wide.width() - s.width() - 30.0).abs() < 2.5,
        "{s:?} {wide:?}"
    );
    assert!((ih2.min.x - ih.min.x).abs() < 1.0);
    // All of the drag is one thing to undo.
    h.state_mut().dispatch(vec![Intent::act("edit.undo")]);
    h.run_steps(3);
    assert_eq!(marks(&h), ["sing", "la"]);
}

#[test]
fn the_end_of_a_syllable_grows_into_its_vowel() {
    let mut h = sung(&[(64, 1, "sing /soft")], SINGS);
    let ng = place(&h, "NG of sing on E4");
    drag(&mut h, pos2(ng.min.x, ng.center().y), -20.0);
    let now = marks(&h);
    assert!(
        now[0].starts_with("sing[S IH1 NG=") && now[0].ends_with("] /soft"),
        "{now:?}"
    );
    let wide = place(&h, "NG of sing on E4");
    assert!((wide.max.x - ng.max.x).abs() < 1.5 && wide.width() > ng.width() + 15.0);
    // And back to how long it usually is.
    let pos = pos2(wide.min.x, wide.center().y);
    // A step of the test is a quarter of a second, too slow for two clicks.
    let slowly = |o: &mut egui::Options| o.input_options.max_double_click_delay = 1.0;
    h.ctx.options_mut(slowly);
    h.hover_at(pos);
    h.run_steps(4);
    for pressed in [true, false, true, false] {
        // Not `drop_at`: it takes the pointer away, and with it the first click.
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        h.run_steps(1);
    }
    h.run_steps(2);
    assert_eq!(marks(&h), ["sing[S IH1 NG] /soft"]);
}

#[test]
fn a_sound_is_changed_for_another_on_every_note_of_the_chord() {
    let mut h = sung(
        &[
            (60, 1, "sing"),
            (64, 1, "sing"),
            (67, 1, "sing"),
            (64, 3, "sing"),
        ],
        SINGS,
    );
    assert!(!there(&h, "S of sing on G4"), "one strip for a chord");
    pick(&mut h, "S of sing on C4", "TH");
    let new = "sing[TH IH1 NG]";
    assert_eq!(marks(&h), [new, new, new, "sing"]);
    pick(&mut h, "IH of sing on C4", "AY");
    pick(&mut h, "AY of sing on C4", "Split into two vowels");
    assert_eq!(marks(&h)[0], "sing[TH AA1 IH0=120 NG]");
    pick(&mut h, "IH of sing on C4", "Hold this one");
    assert_eq!(marks(&h)[0], "sing[TH AA0 IH1 NG]");
    pick(&mut h, "TH of sing on C4", "As the word is read");
    assert_eq!(marks(&h)[0], "sing");
}

#[test]
fn words_of_the_instrument_stay_on_the_notes_that_sang_them() {
    let mut h = sung(
        &[(60, 1, ""), (62, 2, ""), (64, 3, "oh"), (65, 4, "")],
        SINGS,
    );
    pick(&mut h, "L on C4", "M");
    // They are all "la": there is nothing to keep apart.
    assert_eq!(marks(&h), ["la[M AA1]", "", "oh", ""]);

    use applause_session::speech::script::Script;
    let mut script = Script::default();
    script.words = "do re mi".into();
    let mut h = sung(
        &[(60, 1, ""), (62, 2, ""), (64, 3, "oh"), (65, 4, "")],
        SINGS,
    );
    let set = applause_model::plugin::PluginCommand::SetPatch {
        track: TRACK,
        slot: applause_model::plugin::PluginSlot::Instrument,
        patch: applause_model::plugin::Patch {
            params: SINGS.to_vec(),
            state: Some(script.to_bytes().into()),
            ..Default::default()
        },
    };
    h.state_mut()
        .dispatch(vec![Intent::Command(vec![set.into()])]);
    h.run_steps(4);
    pick(&mut h, "R on D4", "L");
    let now = marks(&h);
    assert_eq!((&*now[0], &*now[2], &*now[3]), ("", "oh", "mi"));
    assert!(now[1].starts_with("re[L "), "{now:?}");
}

#[test]
fn they_are_not_there_for_who_does_not_want_them() {
    let mut h = sung(&[(64, 1, "sing")], SINGS);
    assert!(there(&h, "S of sing on E4"));
    h.get_by_label("Sounds").click();
    h.run_steps(3);
    assert!(!there(&h, "S of sing on E4") && !h.state().settings.roll_tools.sounds);
    h.get_by_label("Sounds").click();
    h.run_steps(3);
    assert!(there(&h, "S of sing on E4"));
    // With a tool that draws on notes they are only looked at.
    h.state_mut().settings.roll_tools.tool = Tool::Bend;
    h.run_steps(3);
    assert!(!there(&h, "S of sing on E4"));
    // One that speaks has no notes to put sounds to.
    let h = sung(&[(64, 1, "sing")], &[]);
    assert!(!there(&h, "S of sing on E4"));
}

#[test]
fn a_menu_goes_away_with_escape_and_nothing_is_written() {
    let mut h = sung(&[(64, 1, "sing")], SINGS);
    h.get_by_label("S of sing on E4").click();
    h.run_steps(4);
    assert!(there(&h, "Take it out"));
    h.key_press(Key::Escape);
    h.run_steps(4);
    assert!(!there(&h, "Take it out"));
    assert_eq!(marks(&h), ["sing"]);
}

#[test]
fn a_line_that_is_sung_with_its_sounds() {
    let notes = [
        (64, 0, "twin-"),
        (64, 1, "kle"),
        (67, 2, "shine[SH=220 AA1 IH0=200 N]"),
        (65, 3, "-"),
        (60, 4, "bright"),
        (64, 4, "bright"),
        (65, 5, "star /breath"),
    ];
    let mut h = Harness::builder()
        .with_size(vec2(1280.0, 800.0))
        .wgpu()
        .build_ui_state(|ui, app: &mut App| app.frame(ui), song(&notes, SINGS));
    applause_studio::app::setup(&h.ctx);
    h.run_steps(6);
    h.snapshot("roll-note-sounds");
}
