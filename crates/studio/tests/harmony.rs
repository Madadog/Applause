//! **The chords and the key, on screen**: the lane under the ruler, the roll's
//! rows, a track's say in it, and the corrections made by hand — over the one
//! fixture that is music ([`applause_studio::fixture::song`]).

use applause_studio_shared as _;

use applause_edit::action::Edit;
use applause_edit::harmony::Use;
use applause_edit::Selection;
use applause_model::prefs::{PrefsCommand, Scale, ScaleKind};
use applause_model::transport::TransportCommand;
use applause_studio::arrange::{HEADER_W, RULER_H};
use applause_studio::chord_lane::{CHORDS_H, KEYS_H};
use applause_studio::tempo_lane::TEMPO_H;
use applause_studio::theme::Theme;
use applause_studio::{App, Intent};
use applause_time::MusicalTime;
use egui::{pos2, vec2, Event, Key, Modifiers, PointerButton, Pos2, Shape};
use egui_kittest::{kittest::Queryable, Harness};

/// Where the arrangement's panel starts: under the menu and the transport.
const TOP: f32 = 61.0;

type H = Harness<'static, App>;

fn open(mut app: App) -> H {
    app.mixer = false;
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
    h.run();
    h
}

fn bar(n: i64) -> MusicalTime {
    MusicalTime::BEAT * 4 * (n - 1)
}

/// A point on the arrangement's chords (or its keys), a beat into bar `n`.
fn on_lane(h: &H, n: i64, keys: bool) -> Pos2 {
    let x = 16.0 + HEADER_W + h.state().view.x_of(bar(n) + MusicalTime::BEAT);
    let y = TOP + applause_studio::arrange::top_h(true, true, false);
    match keys {
        true => pos2(x, y + KEYS_H * 0.5),
        false => pos2(x, y + KEYS_H + CHORDS_H * 0.5),
    }
}

fn press(h: &mut H, pos: Pos2, button: PointerButton, times: usize) {
    h.hover_at(pos);
    h.step();
    for _ in 0..times {
        for pressed in [true, false] {
            h.input_mut().events.push(Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers: Modifiers::NONE,
            });
        }
    }
    h.run();
    // A popup is laid out once before it is placed.
    h.step();
}

fn right_click(h: &mut H, pos: Pos2) {
    press(h, pos, PointerButton::Secondary, 1);
}

/// Replace what the open field holds, and press Enter.
fn type_in(h: &mut H, text: &str) {
    h.input_mut().events.push(Event::Text(text.into()));
    h.run();
    h.key_press(Key::Enter);
    h.run();
}

/// The chord heard a beat into bar `n`, as the lane writes it.
fn chord(h: &H, n: i64) -> String {
    let here = h.state().harmony.heard().at(bar(n) + MusicalTime::BEAT);
    here.chord.map_or("none".into(), |c| c.name(here.key))
}

fn key(h: &H, n: i64) -> String {
    let here = h.state().harmony.heard().at(bar(n) + MusicalTime::BEAT);
    here.key.map_or("none".into(), |k| k.name())
}

/// Open the first clip of the track called `name` in the full roll, or split.
fn roll(h: &mut H, name: &str, verb: &str) {
    let doc = h.state().session.document();
    let t = doc.tracks.iter().find(|t| t.name == name).unwrap();
    let mut sel = Selection::default();
    sel.select_clip(t.id, t.clips[0].id);
    h.state_mut().dispatch(vec![
        Intent::cursor(Edit::Selection(sel)),
        Intent::act(verb.to_string()),
    ]);
    h.run();
}

#[test]
fn the_lane_says_what_the_song_is_doing_without_being_asked() {
    let h = open(App::song());
    let heard: Vec<String> = (1..=8).map(|n| chord(&h, n)).collect();
    let four = ["Cmaj7", "Am7", "Fmaj7", "Dm7"];
    assert_eq!(heard, [four, four].concat());
    assert_eq!([key(&h, 1), key(&h, 9)], ["C major", "Eb major"]);
    // The lane's own words for it, at the playhead.
    h.get_by_label("Chords: Cmaj7 in C major");
}

#[test]
fn a_chord_is_retyped_where_it_stands_and_one_undo_puts_it_back() {
    let mut h = open(App::song());
    let at = on_lane(&h, 2, false);
    press(&mut h, at, PointerButton::Primary, 2);
    h.get_by_label("Chord, bar 2");
    type_in(&mut h, "D7");
    assert_eq!(
        [chord(&h, 1), chord(&h, 2), chord(&h, 3)],
        ["Cmaj7", "D7", "Fmaj7"]
    );

    h.state_mut().dispatch(vec![Intent::act("edit.undo")]);
    h.run();
    assert_eq!(chord(&h, 2), "Am7");
}

#[test]
fn a_name_that_is_no_chord_stays_in_the_field_with_the_reason() {
    let mut h = open(App::song());
    let at = on_lane(&h, 2, false);
    press(&mut h, at, PointerButton::Primary, 2);
    type_in(&mut h, "Hm");
    assert!(h.state().session.document().harmony.is_empty());
    h.get_by_label_contains("`Hm` is not a chord");
    type_in(&mut h, "Bm7b5");
    assert_eq!(h.state().session.document().harmony.chords.len(), 1);
}

#[test]
fn a_whole_progression_is_typed_into_one_bar_and_written_down() {
    let mut h = open(App::song());
    let at = on_lane(&h, 2, false);
    press(&mut h, at, PointerButton::Primary, 2);
    type_in(&mut h, "Em A7 D");
    assert_eq!([1, 2, 3, 4, 5].map(|n| chord(&h, n)), ["Cmaj7", "Em", "A7", "D", "Cmaj7"]);
    let tracks = h.state().session.document().tracks.len();
    right_click(&mut h, at);
    h.get_by_label("Write as Notes").click();
    h.run();
    let doc = h.state().session.document();
    assert_eq!(doc.tracks.len(), tracks + 1);
    assert_eq!(doc.tracks[tracks].clips.len(), 1);
}

#[test]
fn the_song_is_put_in_another_key_from_the_lane() {
    let mut h = open(App::song());
    assert_eq!(key(&h, 1), "C major");
    let at = on_lane(&h, 2, false);
    right_click(&mut h, at);
    h.get_by_label("Put the Song in Another Key…").click();
    h.run();
    type_in(&mut h, "D");
    assert_eq!([key(&h, 1), chord(&h, 1), chord(&h, 3)], ["D major", "Dmaj7", "Gmaj7"]);
}

#[test]
fn the_menu_sets_a_key_and_takes_it_back_out() {
    let mut h = open(App::song());
    let at = on_lane(&h, 3, true);
    right_click(&mut h, at);
    h.get_by_label("Set Key from This Bar…").click();
    h.run();
    h.get_by_label("Key, bars 3 to 8");
    type_in(&mut h, "A minor");
    assert_eq!(
        [key(&h, 2), key(&h, 3), key(&h, 8)],
        ["C major", "A minor", "A minor"]
    );

    right_click(&mut h, at);
    h.get_by_label("Back to Automatic").click();
    h.run();
    assert!(h.state().session.document().harmony.is_empty());
    assert_eq!(key(&h, 3), "C major");
}

#[test]
fn a_correction_made_in_the_loop_is_for_the_loop() {
    let mut h = open(App::song());
    let (start, end) = (bar(2), bar(4));
    h.state_mut()
        .session
        .edit(TransportCommand::SetLoop { start, end });
    h.run();
    let at = on_lane(&h, 3, false);
    right_click(&mut h, at);
    h.get_by_label("Set Chord in the Loop…").click();
    h.run();
    h.get_by_label("Chord, bars 2 to 3");
    type_in(&mut h, "none");
    assert_eq!(
        [chord(&h, 1), chord(&h, 2), chord(&h, 3)],
        ["Cmaj7", "none", "none"]
    );
}

#[test]
fn a_tracks_menu_says_what_was_made_of_it_and_takes_an_order() {
    let mut h = open(App::song());
    let drums = h.state().session.document().tracks[4].id;
    // Beside the name: in the middle is what plays it.
    let header = h.get_by_label("Track Drums").rect().right_top() + vec2(-60.0, 8.0);
    right_click(&mut h, header);
    h.get_by_label("Harmony ⏵").hover();
    h.run();
    h.get_by_label("Auto: ignored, it is named like drums");
    h.get_by_label("Always Use").click();
    h.run();
    let track = h.state().session.document().track(drums).unwrap();
    assert_eq!(track.harmony, Use::Always);

    // A single held note is used, because it fits what the others play.
    let header = h.get_by_label("Track Pad").rect().right_top() + vec2(-60.0, 8.0);
    right_click(&mut h, header);
    h.get_by_label("Harmony ⏵").hover();
    h.run();
    h.get_by_label_contains("Auto: used, its held note fits");
}

#[test]
fn a_verb_hides_the_lane_and_the_choice_is_kept() {
    let mut h = open(App::song());
    assert_eq!(h.state_mut().switch("view.toggle-harmony"), Some(true));
    let y = |h: &H| h.get_by_label("Track Chords").rect().min.y;
    let before = y(&h);
    h.state_mut()
        .dispatch(vec![Intent::act("view.toggle-harmony")]);
    h.run();
    h.step();
    assert_eq!(y(&h), before - KEYS_H - CHORDS_H);
    assert!(h.query_by_label_contains("Chords: ").is_none());
    assert!(!h.state().settings.harmony.lane);
}

#[test]
fn the_rolls_scale_menu_follows_the_song_or_one_scale_or_neither() {
    let mut h = open(App::song());
    roll(&mut h, "Tune", "view.open-piano");
    let follows = |h: &H| {
        let app = h.state();
        app.settings.harmony.follows(app.session.prefs())
    };
    assert!(follows(&h), "out of the box");
    h.state_mut()
        .dispatch(vec![Intent::Prefs(PrefsCommand::SetScale {
            scale: Some(Scale {
                root: 2,
                kind: ScaleKind::Minor,
            }),
        })]);
    h.run();
    assert!(!follows(&h), "one scale wins");

    let pick = |h: &mut H, showing: &str, row: &str| {
        h.get_by_label(showing).click();
        h.run();
        h.get_by_label(row).click();
        h.run();
    };
    pick(&mut h, "D minor", "Follow the Song");
    assert!(follows(&h));
    assert_eq!(h.state().session.prefs().scale, None);
    pick(&mut h, "Follow song", "None");
    assert!(!follows(&h));
    h.get_by_label("No scale");
}

#[test]
fn a_note_under_the_pointer_says_what_it_is_in_its_chord() {
    let mut h = open(App::song());
    roll(&mut h, "Tune", "view.open-piano");
    let heard = h.state().harmony.heard();
    let doc = h.state().session.document().clone();
    let t = doc.tracks.iter().find(|t| t.name == "Tune").unwrap();
    let labels = h.state_mut().harmony.labels(&doc, t.id);
    let said = applause_studio::harmony::InRoll {
        heard,
        labels,
        showing: Default::default(),
    };
    let c = &t.clips[0];
    let of = |pitch: u8| {
        let n = c.notes.iter().find(|n| n.pitch == pitch).unwrap();
        said.describe(c.id, c.start, n).unwrap()
    };
    assert_eq!(of(76), "E, the 3rd of Cmaj7");
    assert_eq!(of(78), "F#, outside C major: a passing note");
}

/// How many shapes a frame of the app draws.
fn shapes(h: &H) -> usize {
    fn count(s: &Shape) -> usize {
        match s {
            Shape::Vec(v) => v.iter().map(count).sum(),
            Shape::Noop => 0,
            _ => 1,
        }
    }
    h.output().shapes.iter().map(|s| count(&s.shape)).sum()
}

#[test]
fn what_is_drawn_is_what_is_on_screen_and_not_the_song() {
    // The same eight bars in view, of a song of sixteen and of one of five
    // times that: the lane and the roll's rows may not cost a shape more.
    let frame = |bars: i64| {
        let mut h = open(App::song());
        let d = MusicalTime::BEAT * 4 * 16;
        for i in 1..bars / 16 {
            let doc = h.state().session.document().clone();
            let mut ids = h.state_mut().session.ids().clone();
            let mut cmds: Vec<applause_model::document::Command> = Vec::new();
            for t in &doc.tracks {
                for c in t.clips.iter().take(2) {
                    let clip = ids.clip();
                    cmds.push(
                        applause_model::clip::ClipCommand::AddMidi {
                            track: t.id,
                            clip,
                            start: c.start + d * i,
                            len: c.len,
                        }
                        .into(),
                    );
                    cmds.extend(c.notes.iter().map(|n| {
                        applause_model::note::NoteCommand::Add {
                            track: t.id,
                            clip,
                            note: ids.note(),
                            pitch: n.pitch,
                            start: n.start,
                            len: n.len,
                            velocity: n.velocity,
                        }
                        .into()
                    }));
                }
            }
            *h.state_mut().session.ids() = ids;
            h.state_mut().session.edit_all(cmds);
        }
        h.state_mut().view.px_per_beat = 34.0;
        // A long song is heard on a thread; wait for it.
        for _ in 0..400 {
            h.step();
            if h.state().harmony.heard().chords.len() as i64 >= bars {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(h.state().harmony.heard().chords.len() as i64 >= bars);
        roll(&mut h, "Tune", "view.editor-split");
        h.step();
        shapes(&h)
    };
    assert_eq!(frame(16), frame(80));
}

#[test]
fn a_song_with_its_chords_and_key_showing() {
    // The picture, in three themes: a quiet lane over the tracks, and a roll
    // whose rows change with the chord. One test for the three, not three:
    // each makes a GPU device, and two at once can crash the Vulkan loader
    // (see `tests/snapshot.rs`).
    let mut seen = egui_kittest::SnapshotResults::new();
    for theme in [Theme::Dark, Theme::Light, Theme::Midnight] {
        let mut app = App::song();
        app.mixer = false;
        app.settings.theme = theme;
        app.view.px_per_beat = 26.0;
        let mut h = Harness::builder()
            .with_size(egui::vec2(1280.0, 800.0))
            .wgpu()
            .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
        applause_studio::app::setup(&h.ctx);
        h.run();
        // One of each set by hand, which are drawn with an edge.
        h.state_mut().session.edit_all(vec![
            applause_model::harmony::HarmonyCommand::PinChord {
                at: bar(3),
                len: MusicalTime::BEAT * 4,
                chord: applause_edit::actions::harmony::chord("D/F#").unwrap(),
            }
            .into(),
            applause_model::harmony::HarmonyCommand::PinKey {
                at: bar(7),
                len: MusicalTime::BEAT * 8,
                key: applause_edit::actions::harmony::key("A minor").unwrap(),
            }
            .into(),
        ]);
        roll(&mut h, "Tune", "view.editor-split");
        h.run();
        h.step();
        h.snapshot(format!("harmony-{}", theme.name().to_lowercase()));
        seen.extend(h.take_snapshot_results());
    }
}
